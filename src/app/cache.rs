//! Demand-driven thumbnail decoding for a single workspace.
use gpui::{
    App, AppContext, Bounds, ContentMask, Context, Entity, EntityId, IntoElement, ObjectFit,
    Pixels, Priority, RenderImage, Styled, Window, canvas, px, rgb, size,
};
use image::Frame;
use opennf::media::{Miniature, decode_preview};
use std::{
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

// Physical pixels. Keep list icons small even on Retina displays and avoid a new
// cache key for every pixel of a window resize. Only large views need the
// additional resolutions offered by the largest scan preset.
const EDGES: [u32; 10] = [
    48,
    96,
    176,
    256,
    320,
    416,
    512,
    640,
    960,
    opennf::media::PreviewMode::Large.edge(),
];
const WORKERS: usize = 4;
const QUEUE_LIMIT: usize = 32;
// A dense Retina grid can expose 17 new images every other frame.
// Allow a row to finish in two frames, still bounding large texture bursts.
const UPLOAD_LIMIT: usize = 12;
const UPLOAD_BYTES: usize = 2 * 1024 * 1024;
// During a fast grid jump, 96 px previews fit several rows in the same byte
// budget. Keep the ordinary caps for full-size textures and slower gestures.
const TRANSIT_LEVEL: usize = 1;
const TRANSIT_LIMIT: usize = 56;
const TRANSIT_QUEUE: usize = 64;
const CACHE_LIMIT: usize = 384;
const CACHE_BYTES: usize = 64 * 1024 * 1024;
const AHEAD_BYTES: usize = 8 * 1024 * 1024;

fn level_for(edge: Pixels, scale: f32) -> usize {
    let physical = f32::from(edge) * scale;
    EDGES
        .partition_point(|&n| (n as f32) < physical)
        .min(EDGES.len() - 1)
}

// A visible request always displaces speculation, even for the same key.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Demand {
    Visible(u32), // Distance from the viewport center.
    Ahead,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    path: Arc<Path>,
    level: usize,
}

struct Entry {
    // A decode failure is also cached, so corrupt files don't cause redraw loops.
    image: Option<Arc<RenderImage>>,
    seen: u64,
    painted: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PreviewState {
    Pending,
    Ready,
    Failed,
}

#[derive(Default)]
struct Uploads {
    count: usize,
    bytes: usize,
    deferred: bool,
    rapid_grid: bool,
}

impl Uploads {
    // GPUI can evict inactive atlas tiles independently of the decoded cache.
    // Charge all returning images, even when jumping back to a cached page.
    fn admit(&mut self, entry: &mut Entry, frame: u64) -> Option<Arc<RenderImage>> {
        entry.seen = frame;
        let image = entry.image.as_ref()?;
        if entry.painted == 0 || entry.painted + 1 < frame {
            let bytes = image_bytes(image);
            // A single full-size gallery image may exceed the byte budget.
            let limit = if self.rapid_grid && bytes <= (EDGES[TRANSIT_LEVEL] as usize).pow(2) * 4 {
                TRANSIT_LIMIT
            } else {
                UPLOAD_LIMIT
            };
            if self.count >= limit || (self.count > 0 && self.bytes + bytes > UPLOAD_BYTES) {
                self.deferred = true;
                return None;
            }
            self.count += 1;
            self.bytes += bytes;
        }
        entry.painted = frame;
        Some(image.clone())
    }
}

#[derive(Default)]
pub(super) struct Previews {
    frame: u64,
    ready: [HashMap<Arc<Path>, Entry>; EDGES.len()],
    // Only keep the tiny GPU images while they are in use. The compact
    // source pixels live with their catalog items, outside the LRU.
    miniatures: HashMap<Arc<Path>, (u64, Arc<RenderImage>)>,
    bytes: usize,
    pending: Vec<(Demand, Key)>,
    running: HashMap<Key, (u64, Demand)>,
    previous_offset: Pixels,
    rapid_ahead: usize,
    backwards: bool,
    notified: bool,
    completions: usize,
    uploads: Uploads,
    next_row: Vec<Key>,
    #[cfg(all(feature = "visual-test", target_os = "macos"))]
    unresolved: usize,
    #[cfg(all(feature = "visual-test", target_os = "macos"))]
    blurred: usize,
    #[cfg(all(feature = "visual-test", target_os = "macos"))]
    intermediate: usize,
    #[cfg(all(feature = "visual-test", target_os = "macos"))]
    started: usize,
}

impl Previews {
    #[cfg(all(feature = "visual-test", target_os = "macos"))]
    pub(super) fn stats(&self) -> (usize, usize, usize, usize) {
        (
            self.unresolved,
            self.blurred,
            self.started,
            self.intermediate,
        )
    }

    #[cfg(all(feature = "visual-test", target_os = "macos"))]
    pub(super) fn draw_count(&self) -> u64 {
        self.frame
    }

    pub(super) fn begin_frame(&mut self) {
        self.miniatures.retain(|_, (seen, _)| *seen == self.frame);
        self.frame += 1;
        self.pending.clear();
        self.next_row.clear();
        self.notified = false;
        self.completions = 0;
        self.uploads = Uploads::default();
    }

    // A failed local decode also completes the thumbnail stage. A damaged
    // catalog preview must not prevent loading a good original.
    pub(super) fn state(&self, path: &Path) -> PreviewState {
        let mut state = PreviewState::Pending;
        for entry in self.ready.iter().filter_map(|entries| entries.get(path)) {
            if entry.image.is_some() {
                return PreviewState::Ready;
            }
            state = PreviewState::Failed;
        }
        state
    }

    pub(super) fn new(cx: &mut App) -> Entity<Self> {
        let entity = cx.new(|_| Self::default());
        cx.observe_release(&entity, |cache, cx| {
            for level in &mut cache.ready {
                for (_, entry) in level.drain() {
                    if entry.painted != 0
                        && let Some(image) = entry.image
                    {
                        cx.drop_image(image, None);
                    }
                }
            }
        })
        .detach();
        entity
    }

    pub(super) fn get(
        &mut self,
        source: (&Path, Option<&Miniature>),
        bounds: Bounds<Pixels>,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Preview> {
        self.image_for(source, bounds, false, w, cx)
    }

    fn image_for(
        &mut self,
        (path, miniature): (&Path, Option<&Miniature>),
        bounds: Bounds<Pixels>,
        grid: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Preview> {
        let target = level_for(bounds.size.width.max(bounds.size.height), w.scale_factor());
        let level = if grid
            && self.uploads.rapid_grid
            && target > TRANSIT_LEVEL
            && !self.ready[target]
                .get(path)
                .is_some_and(|e| e.painted != 0 && e.painted + 1 >= self.frame)
        {
            TRANSIT_LEVEL
        } else {
            target
        };
        if let Some(entry) = self.ready[level].get_mut(path) {
            let deferred = self.uploads.deferred;
            if let Some(image) = self.uploads.admit(entry, self.frame) {
                #[cfg(all(feature = "visual-test", target_os = "macos"))]
                {
                    self.intermediate += usize::from(level < target);
                }
                return Some(Preview::Full(image));
            }
            if !deferred && self.uploads.deferred {
                w.request_animation_frame();
            }
        } else {
            let distance = f32::from(bounds.center().y - w.viewport_size().height / 2.).abs();
            self.request(path, level, Demand::Visible(distance as u32), w, cx);
        }

        // A size or view change can leave an already resident version. Keep
        // using it until the requested level is ready, without another upload.
        for (_alternate, entries) in self.ready.iter_mut().enumerate().rev() {
            if let Some(entry) = entries.get_mut(path)
                && entry.painted != 0
                && entry.painted + 1 >= self.frame
                && let Some(image) = &entry.image
            {
                entry.seen = self.frame;
                entry.painted = self.frame;
                #[cfg(all(feature = "visual-test", target_os = "macos"))]
                {
                    self.intermediate += usize::from(_alternate < target);
                }
                return Some(Preview::Full(image.clone()));
            }
        }

        let Some(mini) = miniature else {
            #[cfg(all(feature = "visual-test", target_os = "macos"))]
            {
                self.unresolved += 1;
            }
            return None;
        };
        #[cfg(all(feature = "visual-test", target_os = "macos"))]
        {
            self.blurred += 1;
        }
        // A maximum of 14x14 BGRA pixels including padding. These tiny
        // uploads never compete with the full-size per-frame budget.
        let image = if let Some((seen, image)) = self.miniatures.get_mut(path) {
            *seen = self.frame;
            image.clone()
        } else {
            let pixels = mini.bgra_pixels();
            let (w, h) = pixels.dimensions();
            // GPUI samples linearly right up to the atlas tile boundary.
            // Duplicate the edges so adjacent tiles cannot bleed into it.
            let padded = image::RgbaImage::from_fn(w + 2, h + 2, |x, y| {
                *pixels.get_pixel(x.clamp(1, w) - 1, y.clamp(1, h) - 1)
            });
            let image = Arc::new(RenderImage::new([Frame::new(padded)]));
            self.miniatures
                .insert(path.into(), (self.frame, image.clone()));
            image
        };
        Some(Preview::Blurred(image, mini.dimensions()))
    }

    pub(super) fn look_ahead<'a>(
        &mut self,
        (visible, columns): (Range<usize>, usize),
        offset: Pixels,
        edge: Pixels,
        path_at: impl Fn(usize) -> Option<&'a Path>,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let distance = f32::from(offset - self.previous_offset).abs();
        if offset != self.previous_offset {
            self.backwards = offset < px(0.) && offset > self.previous_offset;
            self.previous_offset = offset;
        }
        let mut level = level_for(w.pixel_snap(edge), w.scale_factor());
        let mut queue_limit = QUEUE_LIMIT;
        let mut ahead = 2 * columns;
        // Estimate arrivals per display tick. Decode completions may cause
        // additional paints before that tick, even while the gesture continues.
        let incoming = distance * columns as f32 / (f32::from(edge) * 0.71 + 64.);
        if columns > 1
            && level > TRANSIT_LEVEL
            && distance >= 100.
            && incoming > UPLOAD_LIMIT as f32
            && incoming < visible.len() as f32
        {
            if self.rapid_ahead == 0 {
                let cache = cx.weak_entity();
                let view = w.current_view();
                w.on_next_frame(move |_, cx| {
                    let _ = cache.update(cx, |s, cx| {
                        s.rapid_ahead = 0;
                        App::notify(cx, view);
                    });
                });
            }
            self.rapid_ahead = (incoming.ceil() as usize)
                .saturating_add(columns)
                .min(TRANSIT_QUEUE);
        } else if distance > 0. || columns <= 1 {
            // A reversal, a slower step or a full viewport jump can occur
            // before the scheduled tick. Let that new position take priority.
            self.rapid_ahead = 0;
        }
        if columns > 1 && self.rapid_ahead != 0 && level > TRANSIT_LEVEL {
            self.uploads.rapid_grid = true;
            level = TRANSIT_LEVEL;
            queue_limit = TRANSIT_QUEUE;
            ahead = ahead.max(self.rapid_ahead);
        }
        // Include the edge row of a grid. Its labels or padding can enter
        // the viewport before the images, especially on a direction change.
        // Visible paints promote requests and take first claim on uploads.
        let edge_row = if columns > 1 { columns } else { 0 };
        let count = ahead
            .clamp(12, queue_limit)
            .min(AHEAD_BYTES / (4 * (EDGES[level] as usize).pow(2)));
        for n in 0..edge_row + count {
            let i = if self.backwards {
                let Some(i) = (visible.start + edge_row).checked_sub(n + 1) else {
                    break;
                };
                i
            } else {
                visible.end.saturating_sub(edge_row) + n
            };
            let Some(path) = path_at(i) else { continue };
            if let Some((path, entry)) = self.ready[level].get_key_value(path) {
                // A narrow Retina grid can exceed the byte budget before
                // it hits the count limit. Warm the oversized images first
                // so the remaining row fits in one visible paint.
                if columns > 1
                    && n < edge_row + columns
                    && let Some(image) = &entry.image
                    && (columns > UPLOAD_LIMIT || image_bytes(image) > UPLOAD_BYTES / columns)
                {
                    self.next_row.push(Key {
                        path: path.clone(),
                        level,
                    });
                }
            } else {
                self.request(path, level, Demand::Ahead, w, cx);
            }
        }
    }

    // GPUI 0.3 admits a texture in paint_image before clipping the sprite.
    // Use a fully clipped pass after visible content, sharing its upload
    // budget. Never schedule another frame just to prepare the next row.
    fn warm_row(&mut self, w: &mut Window) {
        if self.next_row.is_empty() || self.uploads.deferred {
            return;
        }
        let bounds = Bounds::new(Default::default(), size(px(1.), px(1.)));
        w.with_content_mask(Some(ContentMask::default()), |w| {
            for key in &self.next_row {
                let Some(entry) = self.ready[key.level].get_mut(&key.path) else {
                    continue;
                };
                if entry.painted == self.frame {
                    continue;
                }
                let Some(image) = self.uploads.admit(entry, self.frame) else {
                    break;
                };
                if w.paint_image(bounds, bounds, Default::default(), image, 0, false)
                    .is_err()
                {
                    entry.painted = 0;
                }
            }
        });
    }

    fn request(
        &mut self,
        path: &Path,
        level: usize,
        demand: Demand,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let was_empty = self.pending.is_empty();
        self.enqueue(
            Key {
                path: path.into(),
                level,
            },
            demand,
        );
        // Wait for all paints before choosing work. The visible thumbnails can
        // promote or displace any requests made while laying out the view.
        if was_empty && !self.pending.is_empty() {
            let this = cx.weak_entity();
            let view = w.current_view();
            cx.defer(move |cx| {
                let _ = this.update(cx, |cache, cx| cache.pump(view, cx));
            });
        }
    }

    fn enqueue(&mut self, key: Key, demand: Demand) {
        if let Some((frame, requested)) = self.running.get_mut(&key) {
            if *frame != self.frame || demand < *requested {
                *frame = self.frame;
                *requested = demand;
            }
            return;
        }
        if let Some(i) = self.pending.iter().position(|(_, k)| *k == key) {
            if self.pending[i].0 <= demand {
                return;
            }
            self.pending.remove(i);
        }
        let i = self.pending.partition_point(|&(d, _)| d <= demand);
        let limit = if self.uploads.rapid_grid {
            TRANSIT_QUEUE
        } else {
            QUEUE_LIMIT
        };
        if i < limit {
            self.pending.insert(i, (demand, key));
            self.pending.truncate(limit);
        }
    }

    fn pump(&mut self, view: EntityId, cx: &mut Context<Self>) {
        while self.running.len() < WORKERS && !self.pending.is_empty() {
            // Leave a worker available when a new viewport needs a visible image.
            if self.pending[0].0 == Demand::Ahead && self.running.len() >= WORKERS - 1 {
                break;
            }
            let (demand, key) = self.pending.remove(0);
            self.running.insert(key.clone(), (self.frame, demand));
            #[cfg(all(feature = "visual-test", target_os = "macos"))]
            {
                self.started += 1;
            }
            let priority = match demand {
                Demand::Visible(_) => Priority::High,
                Demand::Ahead => Priority::Low,
            };
            let job = cx
                .background_executor()
                .spawn_with_priority(priority, async move {
                    let image = decode(&key).ok();
                    (key, image)
                });
            cx.spawn(async move |this, cx| {
                let (key, image) = job.await;
                let _ = this.update(cx, |cache, cx| {
                    // Even if every worker was busy with an old viewport, always
                    // give the newest requests a chance when a slot opens up.
                    if let Some((frame, demand)) = cache.running.remove(&key)
                        && frame == cache.frame
                    {
                        cache.remember(key, image, cx);
                        // A rapid grid already has a redraw scheduled. In a
                        // stationary view, group nearby completions while
                        // visible work is still waiting to be dispatched.
                        if demand != Demand::Ahead && !cache.notified && cache.rapid_ahead == 0 {
                            cache.completions += 1;
                            if cache.completions >= WORKERS * 2
                                || !matches!(cache.pending.first(), Some((Demand::Visible(_), _)))
                            {
                                cache.notified = true;
                                App::notify(cx, view);
                            }
                        }
                    }
                    cache.pump(view, cx);
                });
            })
            .detach();
        }
    }

    fn remember(&mut self, key: Key, image: Option<Arc<RenderImage>>, cx: &mut App) {
        self.bytes += image.as_deref().map_or(0, image_bytes);
        self.ready[key.level].insert(
            key.path,
            Entry {
                image,
                seen: self.frame,
                painted: 0,
            },
        );
        // Keep the current viewport even when an unusually large display needs
        // more than the normal budget. Only trim on insertion, never on a hit.
        while self.bytes > CACHE_BYTES
            || self.ready.iter().map(HashMap::len).sum::<usize>() > CACHE_LIMIT
        {
            let Some((level, path, _)) = self
                .ready
                .iter()
                .enumerate()
                .flat_map(|(level, entries)| entries.iter().map(move |(p, e)| (level, p, e.seen)))
                .filter(|(_, _, seen)| *seen != self.frame)
                .min_by_key(|(_, _, seen)| *seen)
            else {
                break;
            };
            let entry = self.ready[level].remove(&path.clone()).unwrap();
            if let Some(image) = entry.image {
                self.bytes -= image_bytes(&image);
                if entry.painted != 0 {
                    cx.drop_image(image, None);
                }
            }
        }
    }
}

fn image_bytes(image: &RenderImage) -> usize {
    image.as_bytes(0).unwrap().len()
}

fn decode(key: &Key) -> anyhow::Result<Arc<RenderImage>> {
    let pixels = decode_preview(&key.path, EDGES[key.level])?;
    Ok(Arc::new(RenderImage::new([Frame::new(pixels)])))
}

pub(super) enum Preview {
    Full(Arc<RenderImage>),
    Blurred(Arc<RenderImage>, (u32, u32)),
}

impl Preview {
    pub(super) fn paint(self, bounds: Bounds<Pixels>, fit: ObjectFit, w: &mut Window) -> bool {
        let (image, clip, rect) = match self {
            Self::Full(image) => {
                let rect = fit.get_bounds(bounds, image.size(0));
                (image, bounds, rect)
            }
            Self::Blurred(image, (width, height)) => {
                let rect = fit.get_bounds(bounds, size(width.into(), height.into()));
                let pixels = image.size(0);
                let dx = rect.size.width / (u32::from(pixels.width) - 2) as f32;
                let dy = rect.size.height / (u32::from(pixels.height) - 2) as f32;
                let padded = Bounds::centered_at(
                    rect.center(),
                    size(rect.size.width + dx * 2., rect.size.height + dy * 2.),
                );
                (image, rect.intersect(&bounds), padded)
            }
        };
        w.paint_image(clip, rect, Default::default(), image, 0, false)
            .is_ok()
    }
}

pub(super) fn grid_uploads(cache: Entity<Previews>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, w, cx| cache.update(cx, |cache, _| cache.warm_row(w)),
    )
    .absolute()
}

pub(super) fn paint(
    cache: &Entity<Previews>,
    source: (&Path, Option<&Miniature>),
    bounds: Bounds<Pixels>,
    grid: bool,
    w: &mut Window,
    cx: &mut App,
) -> bool {
    if bounds.is_empty() || !w.content_mask().bounds.intersects(&bounds) {
        return true;
    }
    let Some(image) = cache.update(cx, |cache, cx| cache.image_for(source, bounds, grid, w, cx))
    else {
        return false;
    };
    image.paint(bounds, ObjectFit::Contain, w)
}

pub(super) fn thumbnail(
    cache: &Entity<Previews>,
    path: PathBuf,
    miniature: Option<Miniature>,
    icon: &'static str,
    icon_size: f32,
    color: u32,
) -> impl IntoElement {
    let cache = cache.clone();
    canvas(
        |_, _, _| (),
        move |bounds, _, w, cx| {
            if !paint(&cache, (&path, miniature.as_ref()), bounds, false, w, cx) {
                let icon_bounds =
                    Bounds::centered_at(bounds.center(), size(px(icon_size), px(icon_size)));
                let _ = w.paint_svg(
                    icon_bounds,
                    icon.into(),
                    None,
                    Default::default(),
                    rgb(color).into(),
                    cx,
                );
            }
        },
    )
    .size_full()
}

#[cfg(test)]
mod tests;
