//! A single selected original is shared by the large previews. Scrolling the
//! grid or filmstrip never schedules source reads for the surrounding tiles.
use super::*;
use image::Frame;
use opennf::media::decode_original;

#[derive(Default)]
pub(super) struct Photo {
    // Remember a failed attempt so incidental redraws do not retry the drive.
    id: Option<i64>,
    cancel: Option<Arc<AtomicBool>>,
    image: Option<Arc<RenderImage>>,
    running: usize,
}

impl Photo {
    pub(super) fn failed(&self, id: i64) -> bool {
        self.id == Some(id) && self.cancel.is_none() && self.image.is_none()
    }

    pub(super) fn clear(&mut self, cx: &mut App) {
        self.id = None;
        if let Some(cancel) = self.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        if let Some(image) = self.image.take() {
            cx.drop_image(image, None);
        }
    }
}

impl Workspace {
    pub(super) fn can_load_photo(&self, item: &Item) -> bool {
        item.kind == Kind::Image
            && !item.archived
            && self.index.online.contains(&item.catalog_id)
            && self
                .index
                .source(item.catalog_id)
                .is_some_and(|s| s.identity.is_some())
    }

    pub(super) fn prepare_photo(&mut self, cx: &mut Cx) {
        let visible = self.presentation.is_some()
            || matches!(self.mode, Mode::Gallery | Mode::Columns)
            || (self.inspector && self.selection_count() == 1);
        let requested = self
            .current()
            .filter(|item| visible && self.can_load_photo(item))
            .map(|item| item.id);
        if self.photo.id == requested {
            return;
        }
        self.photo.clear(cx);
        let Some(id) = requested else { return };
        // Leave room for a new selection while a previous drive is slow.
        // When both workers are busy, only retry the latest selection.
        if self.photo.running >= 2 || self.query.is_some() {
            return;
        }
        let item = self.current().unwrap();
        if let Some(path) = &item.thumbnail
            && self.cache.read(cx).state(path) == cache::PreviewState::Pending
        {
            return;
        }

        let lib = self.lib.clone();
        let expected = self.current_path();
        let cancel = Arc::new(AtomicBool::new(false));
        self.photo.id = Some(id);
        self.photo.cancel = Some(cancel.clone());
        self.photo.running += 1;
        let stop = cancel.clone();
        let job = cx.background_spawn(async move {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            let path = lib.checked_path(id).ok()?;
            if stop.load(Ordering::Relaxed) || Some(&path) != expected.as_ref() {
                return None;
            }
            let pixels = decode_original(&path).ok()?;
            (!stop.load(Ordering::Relaxed))
                .then(|| Arc::new(RenderImage::new([Frame::new(pixels)])))
        });
        cx.spawn(async move |this, cx| {
            let image = job.await;
            let _ = this.update(cx, |s, cx| {
                s.photo.running -= 1;
                if !cancel.load(Ordering::Relaxed) {
                    s.photo.cancel = None;
                    s.photo.image = image;
                }
                // A stale completion may have freed a slot for the current photo.
                cx.notify();
            });
        })
        .detach();
    }

    // With no icon, even the first frame of a presentation is image-only.
    pub(super) fn photo_preview(&self, item: &Item, icon: Option<f32>) -> Div {
        let full = self
            .photo
            .image
            .as_ref()
            .filter(|_| self.photo.id == Some(item.id))
            .cloned();
        if full.is_none()
            && let Some(size) = icon
        {
            return self.preview(item, size);
        }
        let cache = self.cache.clone();
        let thumbnail = item.thumbnail.clone();
        let miniature = item.miniature.clone();
        div().size_full().child(
            canvas(
                |_, _, _| (),
                move |bounds, _, w, cx| {
                    if bounds.is_empty() || !w.content_mask().bounds.intersects(&bounds) {
                        return;
                    }
                    if let Some(image) = full
                        && cache::Preview::Full(image).paint(bounds, ObjectFit::Contain, w)
                    {
                        return;
                    }
                    if let Some(path) = &thumbnail {
                        cache::paint(&cache, (path, miniature.as_ref()), bounds, w, cx);
                    }
                },
            )
            .size_full(),
        )
    }
}

#[cfg(all(test, feature = "visual-test"))]
mod tests;
