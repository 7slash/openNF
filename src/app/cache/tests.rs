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
        cache.enqueue(key(i), Demand::Visible(i as u32));
        cache.enqueue(key(i), Demand::Visible(i as u32));
    }
    assert_eq!(cache.pending.len(), QUEUE_LIMIT);
    for (i, (_, k)) in cache.pending.iter().enumerate() {
        assert!(*k == key(i));
    }
    cache.begin_frame();
    assert!(cache.pending.is_empty());
}

#[test]
fn visible_requests_replace_speculation_and_promote_an_existing_job() {
    let mut cache = Previews::default();
    cache.begin_frame();
    for i in 0..QUEUE_LIMIT {
        cache.enqueue(key(i), Demand::Ahead);
    }
    cache.enqueue(key(3), Demand::Visible(50));
    cache.enqueue(key(3), Demand::Ahead);
    cache.enqueue(key(QUEUE_LIMIT + 1), Demand::Visible(1));
    assert_eq!(cache.pending.len(), QUEUE_LIMIT);
    assert!(cache.pending[0] == (Demand::Visible(1), key(QUEUE_LIMIT + 1)));
    assert!(cache.pending[1] == (Demand::Visible(50), key(3)));
    assert!(cache.pending[2..].iter().all(|(_, k)| *k != key(3)));
    assert!(
        cache
            .pending
            .iter()
            .all(|(_, k)| *k != key(QUEUE_LIMIT - 1))
    );

    cache.running.insert(key(99), (cache.frame, Demand::Ahead));
    cache.enqueue(key(99), Demand::Visible(5));
    cache.enqueue(key(99), Demand::Ahead);
    assert!(cache.running[&key(99)] == (cache.frame, Demand::Visible(5)));
    cache.begin_frame();
    cache.enqueue(key(99), Demand::Ahead);
    assert!(cache.running[&key(99)] == (cache.frame, Demand::Ahead));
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
    let mut entries = (0..4 * UPLOAD_LIMIT)
        .map(|_| image_entry(48))
        .collect::<Vec<_>>();
    for frame in 1..=4 {
        let mut uploads = Uploads::default();
        let painted = entries
            .iter_mut()
            .filter_map(|e| uploads.admit(e, frame))
            .count();
        assert_eq!(painted, UPLOAD_LIMIT * frame as usize);
        assert_eq!(uploads.deferred, frame != 4);
    }
    let mut jump = Uploads::default();
    assert_eq!(
        entries.iter_mut().filter_map(|e| jump.admit(e, 10)).count(),
        UPLOAD_LIMIT
    );
    assert!(jump.deferred);
    let mut large = Uploads::default();
    let mut gallery = image_entry(640);
    assert!(large.admit(&mut gallery, 1).is_some());
    assert!(large.admit(&mut gallery, 1).is_some());
    assert!(large.admit(&mut image_entry(512), 1).is_none());
}

#[test]
fn intermediate_grid_uploads_preserve_the_byte_and_full_texture_limits() {
    let mut uploads = Uploads {
        rapid_grid: true,
        ..Default::default()
    };
    for _ in 0..TRANSIT_LIMIT {
        assert!(uploads.admit(&mut image_entry(96), 1).is_some());
    }
    assert!(uploads.bytes <= UPLOAD_BYTES);
    assert!(uploads.admit(&mut image_entry(96), 1).is_none());
    let mut uploads = Uploads {
        rapid_grid: true,
        ..Default::default()
    };
    for _ in 0..UPLOAD_LIMIT {
        assert!(uploads.admit(&mut image_entry(176), 2).is_some());
    }
    assert!(uploads.admit(&mut image_entry(176), 2).is_none());
}

#[cfg(feature = "visual-test")]
#[gpui::test]
fn rapid_grid_waits_for_a_display_tick_and_then_restores_normal_detail(
    cx: &mut gpui::TestAppContext,
) {
    struct Grid(Entity<Previews>, Pixels);
    impl gpui::Render for Grid {
        fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.0.update(cx, |cache, cx| {
                cache.begin_frame();
                cache.look_ahead((0..170, 17), self.1, px(154.), |_| None, w, cx);
            });
            gpui::div()
        }
    }
    let cache = cx.update(Previews::new);
    let (view, cx) = cx.add_window_view(|_, _| Grid(cache.clone(), px(0.)));
    view.update(cx, |grid, cx| {
        grid.1 = px(-360.);
        cx.notify();
    });
    cx.update(|w, cx| {
        for _ in 0..2 {
            w.refresh();
            w.draw(cx).clear(cx);
            assert!(cache.read(cx).uploads.rapid_grid);
        }
        w.simulate_next_frame(cx);
        w.draw(cx).clear(cx);
        assert!(!cache.read(cx).uploads.rapid_grid);
        assert_eq!(cache.read(cx).rapid_ahead, 0);
    });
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

#[test]
fn gallery_accepts_large_previews_and_list_icons_stay_small() {
    let dir = Fixture::new();
    for name in ["large.jpg", "excerpt.png"] {
        let path = dir.0.join(name);
        RgbImage::new(1280, 640).save(&path).unwrap();
        let mut key = Key {
            path: path.into(),
            level: level_for(px(700.), 2.),
        };
        assert_eq!(decode(&key).unwrap().size(0), size(1280.into(), 640.into()));
        key.level = level_for(px(23.), 2.);
        assert_eq!(decode(&key).unwrap().size(0), size(48.into(), 24.into()));
    }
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
            cache.enqueue(path(&i.to_string()), Demand::Visible(i as u32));
        }
        let view = cx.entity_id();
        cache.pump(view, cx);
        assert_eq!(cache.running.len(), WORKERS);
        cache.begin_frame();
        cache.enqueue(path("new"), Demand::Visible(0));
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
fn decoding_ahead_reserves_a_worker_and_does_not_trigger_a_redraw(cx: &mut gpui::TestAppContext) {
    let fixture = Fixture::new();
    let cache = cx.update(Previews::new);
    cache.update(cx, |cache, cx| {
        cache.begin_frame();
        for i in 0..WORKERS {
            let path = fixture.0.join(format!("{i}.jpg"));
            RgbImage::new(8, 8).save(&path).unwrap();
            cache.enqueue(
                Key {
                    path: path.into(),
                    level: 0,
                },
                Demand::Ahead,
            );
        }
        cache.pump(cx.entity_id(), cx);
        assert_eq!(cache.running.len(), WORKERS - 1);
        assert_eq!(cache.pending.len(), 1);
    });
    cx.run_until_parked();
    cache.read_with(cx, |cache, _| {
        assert!(!cache.notified);
        assert!(cache.pending.is_empty() && cache.running.is_empty());
        assert_eq!(cache.ready[0].len(), WORKERS);
        assert!(
            cache.ready[0]
                .values()
                .all(|e| e.image.is_some() && e.painted == 0)
        );
    });
}

#[cfg(feature = "visual-test")]
#[gpui::test]
fn browser_prepares_the_next_row_at_paint_size_in_both_directions(cx: &mut gpui::TestAppContext) {
    use crate::app::{Cmd, Mode, tests::workspace};

    let (home, view, cx) = workspace(cx);
    let source = home.0.join("source");
    let image = home.0.join("photo.jpg");
    RgbImage::new(16, 8).save(&image).unwrap();
    for i in 0..100 {
        std::fs::copy(&image, source.join(format!("photo-{i}.jpg"))).unwrap();
    }
    view.update_in(cx, |s, w, cx| s.command(Cmd::Refresh, w, cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    for mode in [Mode::Grid, Mode::List, Mode::Details, Mode::Columns] {
        view.update_in(cx, |s, w, cx| {
            s.cache = Previews::new(cx);
            s.command(Cmd::Mode(mode), w, cx);
            s.set_viewport(gpui::point(px(0.), px(0.)));
        });
        cx.run_until_parked();
        let (row_height, key) = view.read_with(cx, |s, cx| {
            let bounds = s.scroll.0.borrow().last_item_size.unwrap();
            let rows = s.results.len().div_ceil(s.columns);
            let height = bounds.contents.height / rows as f32;
            let next = (bounds.item.height / height).ceil() as usize * s.columns;
            let path = s.index.items[s.results[next]].thumbnail.as_deref().unwrap();
            let cache = s.cache.read(cx);
            let level = cache
                .ready
                .iter()
                .position(|entries| entries.contains_key(path))
                .unwrap();
            let entry = &cache.ready[level][path];
            assert!(entry.image.is_some() && entry.painted == 0);
            (
                height,
                Key {
                    path: path.into(),
                    level,
                },
            )
        });
        let scroll = |row: usize, cx: &mut gpui::VisualTestContext| {
            view.update(cx, |s, cx| {
                s.set_viewport(gpui::point(px(0.), -row_height * row));
                cx.notify();
            });
            cx.run_until_parked();
        };
        scroll(2, cx);
        view.read_with(cx, |s, cx| {
            let cache = s.cache.read(cx);
            assert_eq!(cache.ready[key.level][&key.path].painted, cache.frame);
        });
        let middle = view.read_with(cx, |s, _| 60 / s.columns);
        scroll(middle + 1, cx);
        scroll(middle, cx);
        view.read_with(cx, |s, cx| {
            let cache = s.cache.read(cx);
            let pos = middle * s.columns - 1;
            let path = s.index.items[s.results[pos]].thumbnail.as_deref().unwrap();
            let entry = &cache.ready[key.level][path];
            assert!(entry.image.is_some() && entry.painted == 0);
        });
    }

    view.update_in(cx, |s, w, cx| {
        s.cache = Previews::new(cx);
        s.command(Cmd::Mode(Mode::Gallery), w, cx);
        s.set_viewport(gpui::point(px(0.), px(0.)));
    });
    cx.run_until_parked();
    let (path, level) = view.read_with(cx, |s, cx| {
        let next = (f32::from(s.viewport().bounds().size.width) / 92.).ceil() as usize;
        let path = s.index.items[s.results[next]].thumbnail.clone().unwrap();
        let cache = s.cache.read(cx);
        let level = cache
            .ready
            .iter()
            .position(|set| set.contains_key(path.as_path()))
            .unwrap();
        assert_eq!(cache.ready[level][path.as_path()].painted, 0);
        (path, level)
    });
    view.update(cx, |s, cx| {
        s.set_viewport(gpui::point(px(-200.), px(0.)));
        cx.notify();
    });
    cx.run_until_parked();
    view.read_with(cx, |s, cx| {
        let cache = s.cache.read(cx);
        assert_eq!(cache.ready[level][path.as_path()].painted, cache.frame);
    });
}

#[cfg(feature = "visual-test")]
#[gpui::test]
fn a_wide_row_uses_only_spare_uploads_and_never_requests_a_frame(cx: &mut gpui::TestAppContext) {
    use gpui::ParentElement;
    const N: usize = UPLOAD_LIMIT * 2;

    struct Grid(Entity<Previews>);
    impl gpui::Render for Grid {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.0.update(cx, |cache, _| {
                cache.begin_frame();
                cache.next_row.extend((1..N).map(key));
            });
            gpui::div()
                .size(px(16.))
                .child(thumbnail(
                    &self.0,
                    "0.jpg".into(),
                    None,
                    "image",
                    12.,
                    0xffffff,
                ))
                .child(grid_uploads(self.0.clone()))
        }
    }

    let cache = cx.update(Previews::new);
    cache.update(cx, |cache, _| {
        for i in 0..N {
            cache.ready[0].insert(key(i).path, image_entry(16));
        }
    });
    let (_, cx) = cx.add_window_view(|_, _| Grid(cache.clone()));
    cx.update(|w, cx| {
        // Reset the frame markers after any initial platform draws.
        cache.update(cx, |cache, _| {
            for entry in cache.ready[0].values_mut() {
                entry.painted = 0;
            }
        });
        w.refresh();
        w.draw(cx).clear(cx);
        {
            let cache = cache.read(cx);
            assert_eq!(cache.uploads.count, UPLOAD_LIMIT);
            for i in 0..N {
                let entry = &cache.ready[0][&key(i).path];
                assert_eq!(entry.painted == cache.frame, i < UPLOAD_LIMIT);
                if i < UPLOAD_LIMIT {
                    assert!(w.has_image_atlas_entry(entry.image.as_ref().unwrap()));
                }
            }
        }
        assert_eq!(w.simulate_next_frame(cx), 0);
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
                    .child(thumbnail(&self.0, path, None, "image", 16., 0xffffff))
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

#[cfg(feature = "visual-test")]
#[gpui::test]
fn five_column_grid_prepares_uploads_over_the_byte_budget(cx: &mut gpui::TestAppContext) {
    let cache = cx.update(Previews::new);
    let paths: [PathBuf; 5] = std::array::from_fn(|i| format!("{i}.jpg").into());
    cx.add_empty_window().update(|w, cx| {
        cache.update(cx, |cache, cx| {
            let edge = px(416.) / w.scale_factor();
            let level = level_for(w.pixel_snap(edge), w.scale_factor());
            for path in &paths {
                let frame = Frame::new(image::RgbaImage::new(416, 277));
                let image = Arc::new(RenderImage::new([frame]));
                cache.remember(
                    Key {
                        path: path.as_path().into(),
                        level,
                    },
                    Some(image),
                    cx,
                );
            }
            cache.begin_frame();
            cache.look_ahead(
                (0..5, 5),
                px(0.),
                edge,
                |i| paths.get(i.checked_sub(5)?).map(PathBuf::as_path),
                w,
                cx,
            );
            assert_eq!(cache.next_row.len(), 5);
            assert_eq!(cache.uploads.count, 0);
        });
    });
}

#[cfg(feature = "visual-test")]
#[gpui::test]
fn cold_and_upload_deferred_tiles_paint_their_own_pixels(cx: &mut gpui::TestAppContext) {
    use gpui::ParentElement;
    use opennf::engine::{Library, ScanOptions};

    struct Strip(Entity<Previews>, Miniature);
    impl gpui::Render for Strip {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.0.update(cx, |cache, _| cache.begin_frame());
            gpui::div().flex().children((0..=UPLOAD_LIMIT).map(|i| {
                gpui::div().size(px(20.)).child(thumbnail(
                    &self.0,
                    key(i).path.to_path_buf(),
                    Some(self.1.clone()),
                    "image",
                    16.,
                    0xffffff,
                ))
            }))
        }
    }

    let fixture = Fixture::new();
    let source = fixture.0.join("source");
    std::fs::create_dir(&source).unwrap();
    RgbImage::from_pixel(90, 60, Rgb([255, 0, 0]))
        .save(source.join("red.png"))
        .unwrap();
    let lib = Library::open(&fixture.0.join("db")).unwrap();
    lib.scan(&source, ScanOptions::default(), &false.into(), |_, _| {})
        .unwrap();
    let mini = lib.items().unwrap().pop().unwrap().miniature.unwrap();
    let cache = cx.update(Previews::new);
    let (_, cx) = cx.add_window_view(|_, _| Strip(cache.clone(), mini));
    cx.update(|w, cx| {
        // Force a cold jump and inspect the scene before workers can run.
        cache.update(cx, |c, _| *c = Previews::default());
        w.refresh();
        w.draw(cx).clear(cx);
        let c = cache.read(cx);
        assert_eq!(c.miniatures.len(), UPLOAD_LIMIT + 1);
        for (_, image) in c.miniatures.values() {
            assert!(w.has_image_atlas_entry(image));
            assert!(image.as_bytes(0).unwrap()[2] > 240);
        }
        let last = key(UPLOAD_LIMIT).path;
        let blurred = c.miniatures[&last].1.clone();
        cache.update(cx, |c, _| {
            for i in 0..=UPLOAD_LIMIT {
                c.ready[0].insert(key(i).path, image_entry(16));
            }
        });
        w.refresh();
        w.draw(cx).clear(cx);
        let c = cache.read(cx);
        assert!(c.uploads.deferred);
        assert_eq!(c.miniatures[&last].0, c.frame);
        assert_eq!(c.miniatures[&last].1.id, blurred.id);
        assert_eq!(c.ready[0][&last].painted, 0);
        w.simulate_next_frame(cx);
        w.draw(cx).clear(cx);
        let c = cache.read(cx);
        assert_eq!(c.ready[0][&last].painted, c.frame);
        assert!(w.has_image_atlas_entry(c.ready[0][&last].image.as_ref().unwrap()));
        w.refresh();
        w.draw(cx).clear(cx);
        assert!(cache.read(cx).miniatures.is_empty());
    });
}
