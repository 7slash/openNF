use super::*;
use image::{Rgb, RgbImage, RgbaImage};

fn key(index: usize) -> Key {
    Key {
        path: PathBuf::from(format!("{index}.jpg")).into(),
        level: 0,
    }
}

#[test]
fn center_first_queue_is_bounded_and_replaced_each_frame() {
    let mut cache = Previews::default();
    cache.begin_frame();
    for i in (0..100).rev() {
        cache.enqueue(key(i), i as u32);
        cache.enqueue(key(i), i as u32);
    }
    assert_eq!(cache.pending.len(), QUEUE_LIMIT);
    for (i, (_, k)) in cache.pending.iter().enumerate() {
        assert!(*k == key(i));
    }
    cache.begin_frame();
    assert!(cache.pending.is_empty());
}

fn image_entry(size: u32) -> Entry {
    let frame = Frame::new(RgbaImage::new(size, size));
    Entry {
        image: Some(Arc::new(RenderImage::new([frame]))),
        seen: 0,
        painted: 0,
    }
}

#[test]
fn jumps_throttle_even_cached_images_without_starving_visible_rows() {
    let mut entries = (0..24).map(|_| image_entry(48)).collect::<Vec<_>>();
    for frame in 1..=4 {
        let mut uploads = Uploads::default();
        let painted = entries
            .iter_mut()
            .filter_map(|e| uploads.admit(e, frame))
            .count();
        assert_eq!(painted, 6 * frame as usize);
        assert_eq!(uploads.deferred, frame != 4);
    }
    let mut jump = Uploads::default();
    assert_eq!(
        entries.iter_mut().filter_map(|e| jump.admit(e, 10)).count(),
        6
    );
    assert!(jump.deferred);
    let mut large = Uploads::default();
    let mut gallery = image_entry(640);
    assert!(large.admit(&mut gallery, 1).is_some());
    assert!(large.admit(&mut gallery, 1).is_some());
    assert!(large.admit(&mut image_entry(512), 1).is_none());
}

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        use std::{
            sync::atomic::{AtomicUsize, Ordering},
            time::SystemTime,
        };
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("opennf-cache-{}-{stamp}-{seq}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn decoder_scales_to_physical_pixels_and_converts_to_bgra() {
    let dir = Fixture::new();
    let path = dir.0.join("thumb.jpg");
    RgbImage::from_pixel(320, 160, Rgb([255, 0, 0]))
        .save(&path)
        .unwrap();
    let mut key = Key {
        path: path.into(),
        level: 0,
    };
    let icon = decode(&key).unwrap();
    assert_eq!(icon.size(0), size(48.into(), 24.into()));
    let pixel = icon.as_bytes(0).unwrap();
    assert!(pixel[0] < 5 && pixel[1] < 5 && pixel[2] > 250 && pixel[3] == 255);
    key.level = EDGES.len() - 1;
    assert_eq!(decode(&key).unwrap().size(0), size(320.into(), 160.into()));
    std::fs::write(&key.path, b"invalid").unwrap();
    assert!(decode(&key).is_err());
}

#[cfg(feature = "visual-test")]
#[gpui::test]
fn stale_workers_yield_to_the_new_viewport_and_cache_errors(cx: &mut gpui::TestAppContext) {
    let fixture = Fixture::new();
    let cache = cx.update(Previews::new);
    let path = |name: &str| Key {
        path: fixture.0.join(name).into(),
        level: 0,
    };
    cache.update(cx, |cache, cx| {
        cache.begin_frame();
        for i in 0..WORKERS {
            cache.enqueue(path(&i.to_string()), i as u32);
        }
        let view = cx.entity_id();
        cache.pump(view, cx);
        assert_eq!(cache.running.len(), WORKERS);
        cache.begin_frame();
        cache.enqueue(path("new"), 0);
        cache.pump(view, cx);
    });
    cx.run_until_parked();
    cache.read_with(cx, |cache, _| {
        assert!(cache.pending.is_empty() && cache.running.is_empty());
        assert!(cache.notified);
        assert_eq!(cache.ready[0].len(), 1);
        assert!(cache.ready[0][&path("new").path].image.is_none());
    });
}

#[cfg(feature = "visual-test")]
#[gpui::test]
fn all_visible_images_reach_the_atlas_and_redraws_stop(cx: &mut gpui::TestAppContext) {
    const N: usize = 2 * QUEUE_LIMIT + 1;
    struct Icons(Entity<Previews>, PathBuf);
    impl gpui::Render for Icons {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            use gpui::ParentElement;
            self.0.update(cx, |cache, _| cache.begin_frame());
            gpui::div().flex().children((0..N).map(|i| {
                let path = self.1.join(format!("{i}.jpg"));
                gpui::div()
                    .size(px(20.))
                    .child(thumbnail(&self.0, path, "image", 16., 0xffffff))
            }))
        }
    }

    let fixture = Fixture::new();
    for i in 0..N {
        RgbImage::new(8, 8)
            .save(fixture.0.join(format!("{i}.jpg")))
            .unwrap();
    }
    let cache = cx.update(Previews::new);
    let (_, cx) = cx.add_window_view(|_, _| Icons(cache.clone(), fixture.0.clone()));
    cx.simulate_resize(size(px(800.), px(600.)));
    for _ in 0..8 {
        cx.run_until_parked();
        cx.update(|w, cx| {
            w.simulate_next_frame(cx);
            w.draw(cx).clear(cx);
        });
    }
    cx.update(|w, cx| {
        assert_eq!(w.simulate_next_frame(cx), 0);
        let cache = cache.read(cx);
        assert_eq!(cache.ready[0].len(), N);
        for entry in cache.ready[0].values() {
            assert!(w.has_image_atlas_entry(entry.image.as_ref().unwrap()));
        }
    });
}
