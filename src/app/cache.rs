//! Demand-driven thumbnail decoding for a single workspace.
use gpui::{
    App, AppContext, Bounds, ContentMask, Context, Entity, EntityId, IntoElement, ObjectFit,
    Pixels, Priority, RenderImage, Styled, Window, canvas, px, rgb, size,
};
use image::{Frame, ImageFormat, ImageReader, Limits};
use std::{
    collections::HashMap,
    fs::File,
    io::BufReader,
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
const WORKERS: usize = 2;
const QUEUE_LIMIT: usize = 12;
const UPLOAD_LIMIT: usize = 6;
const UPLOAD_BYTES: usize = 1024 * 1024;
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

#[derive(Default)]
struct Uploads {
    count: usize,
    bytes: usize,
    deferred: bool,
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
            if self.count >= UPLOAD_LIMIT || (self.count > 0 && self.bytes + bytes > UPLOAD_BYTES) {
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
    bytes: usize,
    pending: Vec<(Demand, Key)>,
    running: HashMap<Key, (u64, Demand)>,
    previous_offset: Pixels,
    backwards: bool,
    notified: bool,
    uploads: Uploads,
    next_row: Vec<Key>,
    #[cfg(all(feature = "visual-test", target_os = "macos"))]
    unresolved: usize,
    #[cfg(all(feature = "visual-test", target_os = "macos"))]
    started: usize,
}

impl Previews {
    #[cfg(all(feature = "visual-test", target_os = "macos"))]
    pub(super) fn stats(&self) -> (usize, usize) {
        (self.unresolved, self.started)
    }

    pub(super) fn begin_frame(&mut self) {
        self.frame += 1;
        self.pending.clear();
        self.next_row.clear();
        self.notified = false;
        self.uploads = Uploads::default();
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
        path: &Path,
        bounds: Bounds<Pixels>,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        let level = level_for(bounds.size.width.max(bounds.size.height), w.scale_factor());
        if let Some(entry) = self.ready[level].get_mut(path) {
            let deferred = self.uploads.deferred;
            let result = self.uploads.admit(entry, self.frame);
            #[cfg(all(feature = "visual-test", target_os = "macos"))]
            if result.is_none() && entry.image.is_some() {
                self.unresolved += 1;
            }
            if !deferred && self.uploads.deferred {
                w.request_animation_frame();
            }
            return result;
        }

        #[cfg(all(feature = "visual-test", target_os = "macos"))]
        {
            self.unresolved += 1;
        }
        let distance = f32::from(bounds.center().y - w.viewport_size().height / 2.).abs();
        self.request(path, level, Demand::Visible(distance as u32), w, cx);
        None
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
        if offset != self.previous_offset {
            self.backwards = offset < px(0.) && offset > self.previous_offset;
            self.previous_offset = offset;
        }
        let level = level_for(w.pixel_snap(edge), w.scale_factor());
        // Include the edge row of a grid. Its labels or padding can enter
        // the viewport before the images, especially on a direction change.
        // Visible paints promote requests and take first claim on uploads.
        let edge_row = if columns > 1 { columns } else { 0 };
        let count = columns
            .max(QUEUE_LIMIT)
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
        if i < QUEUE_LIMIT {
            self.pending.insert(i, (demand, key));
            self.pending.truncate(QUEUE_LIMIT);
        }
    }

    fn pump(&mut self, view: EntityId, cx: &mut Context<Self>) {
        while self.running.len() < WORKERS && !self.pending.is_empty() {
            // Leave a worker available when a new viewport needs a visible image.
            if self.pending[0].0 == Demand::Ahead && !self.running.is_empty() {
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
                        if demand != Demand::Ahead && !cache.notified {
                            cache.notified = true;
                            App::notify(cx, view);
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
    let file = File::open(&key.path)?;
    let meta = file.metadata()?;
    anyhow::ensure!(meta.is_file() && meta.len() <= 4 * 1024 * 1024);
    let format = match key.path.extension().and_then(|ext| ext.to_str()) {
        Some("jpg") => ImageFormat::Jpeg,
        Some("png") => ImageFormat::Png,
        _ => anyhow::bail!("Unknown catalog preview format"),
    };
    let mut reader = ImageReader::with_format(BufReader::new(file), format);
    let mut limits = Limits::default();
    limits.max_image_width = EDGES.last().copied();
    limits.max_image_height = EDGES.last().copied();
    reader.limits(limits);
    let image = reader.decode()?;
    let edge = EDGES[key.level];
    let mut pixels = if image.width().max(image.height()) > edge {
        image.thumbnail(edge, edge)
    } else {
        image
    }
    .into_rgba8();
    // GPUI RenderImage takes BGRA frames.
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Arc::new(RenderImage::new([Frame::new(pixels)])))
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
    path: &Path,
    bounds: Bounds<Pixels>,
    w: &mut Window,
    cx: &mut App,
) -> bool {
    if bounds.is_empty() || !w.content_mask().bounds.intersects(&bounds) {
        return true;
    }
    let Some(image) = cache.update(cx, |cache, cx| cache.get(path, bounds, w, cx)) else {
        return false;
    };
    let fit = ObjectFit::Contain.get_bounds(bounds, image.size(0));
    w.paint_image(bounds, fit, Default::default(), image, 0, false)
        .is_ok()
}

pub(super) fn thumbnail(
    cache: &Entity<Previews>,
    path: PathBuf,
    icon: &'static str,
    icon_size: f32,
    color: u32,
) -> impl IntoElement {
    let cache = cache.clone();
    canvas(
        |_, _, _| (),
        move |bounds, _, w, cx| {
            if !paint(&cache, &path, bounds, w, cx) {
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
