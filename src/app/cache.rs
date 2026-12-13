//! Demand-driven thumbnail decoding for a single workspace.
use gpui::{
    App, AppContext, Bounds, Context, Entity, EntityId, IntoElement, ObjectFit, Pixels, Priority,
    RenderImage, Styled, Window, canvas, px, rgb, size,
};
use image::{Frame, ImageFormat, ImageReader, Limits};
use std::{
    collections::HashMap,
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
    sync::Arc,
};

// Physical pixels. Keep list icons small even on Retina displays and avoid a new
// cache key for every pixel of a window resize. The scanner writes 640px JPEGs.
const EDGES: [u32; 8] = [48, 96, 176, 256, 320, 416, 512, 640];
const WORKERS: usize = 2;
const QUEUE_LIMIT: usize = 12;
const CACHE_LIMIT: usize = 384;
const CACHE_BYTES: usize = 64 * 1024 * 1024;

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
            if self.count >= 6 || (self.count > 0 && self.bytes + bytes > 1024 * 1024) {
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
    pending: Vec<(u32, Key)>,
    running: HashMap<Key, u64>,
    notified: bool,
    uploads: Uploads,
}

impl Previews {
    pub(super) fn begin_frame(&mut self) {
        self.frame += 1;
        self.pending.clear();
        self.notified = false;
        self.uploads = Uploads::default();
    }

    pub(super) fn new(cx: &mut App) -> Entity<Self> {
        let entity = cx.new(|_| Self::default());
        cx.observe_release(&entity, |cache, cx| {
            for level in &mut cache.ready {
                for (_, entry) in level.drain() {
                    if let Some(image) = entry.image {
                        cx.drop_image(image, None);
                    }
                }
            }
        })
        .detach();
        entity
    }

    fn get(
        &mut self,
        path: &Path,
        bounds: Bounds<Pixels>,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        let edge = f32::from(bounds.size.width.max(bounds.size.height)) * w.scale_factor();
        let level = EDGES
            .partition_point(|&n| (n as f32) < edge)
            .min(EDGES.len() - 1);
        if let Some(entry) = self.ready[level].get_mut(path) {
            let deferred = self.uploads.deferred;
            let result = self.uploads.admit(entry, self.frame);
            if !deferred && self.uploads.deferred {
                w.request_animation_frame();
            }
            return result;
        }

        let key = Key {
            path: path.into(),
            level,
        };
        if let Some(seen) = self.running.get_mut(&key) {
            *seen = self.frame;
            return None;
        }

        // Collect actual painted rows before starting work. Measurements and
        // clipped rows never enter the queue. Prefer the center on a large jump.
        if self.pending.is_empty() {
            let this = cx.weak_entity();
            let view = w.current_view();
            cx.defer(move |cx| {
                let _ = this.update(cx, |cache, cx| cache.pump(view, cx));
            });
        }
        let distance = f32::from(bounds.center().y - w.viewport_size().height / 2.).abs();
        self.enqueue(key, distance as u32);
        None
    }

    fn enqueue(&mut self, key: Key, distance: u32) {
        if self.pending.iter().any(|(_, k)| *k == key) {
            return;
        }
        let i = self.pending.partition_point(|&(d, _)| d <= distance);
        if i < QUEUE_LIMIT {
            self.pending.insert(i, (distance, key));
            self.pending.truncate(QUEUE_LIMIT);
        }
    }

    fn pump(&mut self, view: EntityId, cx: &mut Context<Self>) {
        while self.running.len() < WORKERS && !self.pending.is_empty() {
            let (_, key) = self.pending.remove(0);
            self.running.insert(key.clone(), self.frame);
            let job = cx
                .background_executor()
                .spawn_with_priority(Priority::High, async move {
                    let image = decode(&key).ok();
                    (key, image)
                });
            cx.spawn(async move |this, cx| {
                let (key, image) = job.await;
                let _ = this.update(cx, |cache, cx| {
                    // Even if every worker was busy with an old viewport, always
                    // give the newest requests a chance when a slot opens up.
                    if cache.running.remove(&key) == Some(cache.frame) {
                        cache.remember(key, image, cx);
                        if !cache.notified {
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
                cx.drop_image(image, None);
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
    let mut reader = ImageReader::with_format(BufReader::new(file), ImageFormat::Jpeg);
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
