//! Keep a bounded working set while scrolling through a large image catalog.
use gpui::{
    App, AppContext, Entity, ImageCache, ImageCacheError, ImageCacheItem, RenderImage, Resource,
    Window,
};
use std::{collections::HashMap, sync::Arc};

#[derive(Default)]
pub(super) struct Previews {
    clock: u64,
    entries: HashMap<Resource, (u64, ImageCacheItem)>,
}

impl Previews {
    pub(super) fn begin_frame(&mut self) {
        self.clock += 1;
    }
    pub(super) fn new(cx: &mut App) -> Entity<Self> {
        let entity = cx.new(|_| Self::default());
        cx.observe_release(&entity, |cache, cx| {
            for (_, (_, entry)) in cache.entries.drain() {
                if let Some(Ok(image)) = entry.get() {
                    cx.drop_image(image, None);
                }
            }
        })
        .detach();
        entity
    }
}

impl ImageCache for Previews {
    fn load(
        &mut self,
        resource: &Resource,
        w: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        // Keep at least the current frame when a large display shows more than the limit.
        if self.entries.len() >= 192 && !self.entries.contains_key(resource) {
            let oldest = self
                .entries
                .iter()
                .filter(|(_, v)| v.0 < self.clock)
                .min_by_key(|(_, v)| v.0)
                .map(|(k, _)| k.clone());
            if let Some(old) = oldest
                && let Some((_, entry)) = self.entries.remove(&old)
                && let Some(Ok(image)) = entry.get()
            {
                cx.drop_image(image, Some(w));
            }
        }
        let (time, entry) = self
            .entries
            .entry(resource.clone())
            .or_insert_with(|| (0, ImageCacheItem::new(resource, cx)));
        *time = self.clock;
        entry.use_image(w)
    }
}
