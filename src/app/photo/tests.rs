//! Use only a simulated desktop and disposable images with distinct colors.
use crate::app::{
    Cmd, Dialog, Mode, ScanOptions, Workspace, cache, menus,
    tests::{Sandbox, workspace},
};
use gpui::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext,
    VisualTestContext, px, size,
};
use image::{Rgb, RgbImage};
use opennf::media::PreviewMode;
use std::{fs, path::Path, sync::Arc};

const TOGGLE: &str = if cfg!(target_os = "macos") {
    "cmd-enter"
} else {
    "ctrl-enter"
};

fn photos(
    cx: &mut TestAppContext,
    previews: bool,
) -> (Sandbox, Entity<Workspace>, &mut VisualTestContext) {
    let (home, view, cx) = workspace(cx);
    let source = home.0.join("source");
    RgbImage::from_pixel(1600, 160, Rgb([210, 40, 20]))
        .save(source.join("sample-a.png"))
        .unwrap();
    fs::write(source.join("sample-b.txt"), "skip me").unwrap();
    RgbImage::from_pixel(90, 900, Rgb([20, 40, 210]))
        .save(source.join("sample-c.png"))
        .unwrap();
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Refresh, w, cx);
        let Some(Dialog::Configure(_, opts)) = &mut s.dialog else {
            panic!()
        };
        opts.previews = previews;
        opts.preview_mode = PreviewMode::Small;
        s.command(Cmd::Scan, w, cx);
    });
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| {
        s.cache = cache::Previews::new(cx);
        s.command(Cmd::Search("name:sample".into()), w, cx);
        assert_eq!(s.results.len(), 3);
        assert_eq!(s.current().unwrap().path, Path::new("sample-a.png"));
        if previews {
            // With a cold cache the local preview gets the first paint.
            s.prepare_photo(cx);
            assert!(s.photo.id.is_none());
            assert_eq!(s.photo.running, 0);
        }
    });
    cx.run_until_parked();
    (home, view, cx)
}

#[gpui::test]
fn selected_image_upgrades_and_follows_the_source_offline_and_back(cx: &mut TestAppContext) {
    let (home, view, cx) = photos(cx, true);
    let (thumbnail, full) = view.update_in(cx, |s, w, cx| {
        let item = s.current().unwrap();
        let thumb = item.thumbnail.clone().unwrap();
        assert!(s.cache.read(cx).state(&thumb) == cache::PreviewState::Ready);
        assert_eq!(image::image_dimensions(&thumb).unwrap(), (256, 26));
        let full = s.photo.image.clone().unwrap();
        assert_eq!(full.size(0), size(1600.into(), 160.into()));
        assert!(w.has_image_atlas_entry(&full));
        assert!(full.as_bytes(0).unwrap()[2] > 190);
        (thumb, full)
    });
    let saved = fs::read(&thumbnail).unwrap();
    for mode in [Mode::Columns, Mode::Gallery] {
        view.update_in(cx, |s, w, cx| s.command(Cmd::Mode(mode), w, cx));
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            assert!(Arc::ptr_eq(s.photo.image.as_ref().unwrap(), &full));
        });
    }
    cx.simulate_keystrokes(TOGGLE);
    let source = home.0.join("source");
    let away = home.0.join("detached");
    fs::rename(&source, &away).unwrap();
    view.update(cx, |s, cx| s.check_sources(cx));
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| {
        assert!(s.presentation.is_some() && w.is_fullscreen());
        assert!(s.photo.id.is_none() && s.photo.image.is_none());
        assert!(!w.has_image_atlas_entry(&full));
        assert!(s.cache.read(cx).state(&thumbnail) == cache::PreviewState::Ready);
    });
    // The shortcut can also open the viewer directly from an offline catalog.
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes(TOGGLE);
    cx.update(|w, cx| assert!(w.is_fullscreen() && view.read(cx).presentation.is_some()));
    fs::rename(&away, &source).unwrap();
    view.update(cx, |s, cx| s.check_sources(cx));
    cx.run_until_parked();
    view.update_in(cx, |s, w, _| {
        let reloaded = s.photo.image.as_ref().unwrap();
        assert_eq!(reloaded.size(0), full.size(0));
        assert!(!Arc::ptr_eq(reloaded, &full));
        assert!(w.has_image_atlas_entry(reloaded));
    });
    assert_eq!(fs::read(&thumbnail).unwrap(), saved);
}

#[gpui::test]
fn online_images_need_no_saved_thumbnail_and_old_workers_cannot_publish(cx: &mut TestAppContext) {
    let (_home, view, cx) = photos(cx, false);
    view.update_in(cx, |s, w, cx| {
        assert!(s.current().unwrap().thumbnail.is_none());
        assert!(w.has_image_atlas_entry(s.photo.image.as_ref().unwrap()));
        // Change selections before any source workers run. Two cancelled
        // reads must yield to the last request, even when its ID is reused.
        for pos in [2, 0, 2] {
            s.step(pos);
            s.prepare_photo(cx);
        }
        assert!(s.photo.image.is_none());
        assert_eq!(s.photo.running, 2);
        cx.notify();
    });
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| {
        assert_eq!(s.photo.running, 0);
        assert_eq!(s.photo.id, s.current().map(|i| i.id));
        let full = s.photo.image.as_ref().unwrap();
        assert_eq!(full.size(0), size(90.into(), 900.into()));
        assert!(full.as_bytes(0).unwrap()[0] > 190);
        assert!(w.has_image_atlas_entry(full));
        s.command(Cmd::Inspector, w, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |s, _| assert!(s.photo.image.is_none()));
    cx.simulate_keystrokes(TOGGLE);
    view.read_with(cx, |s, _| {
        assert!(s.photo.image.is_some() && s.presentation.is_some())
    });
}

#[gpui::test]
fn replaced_original_keeps_the_catalog_preview_until_refresh(cx: &mut TestAppContext) {
    let (home, view, cx) = photos(cx, true);
    let source = home.0.join("source");
    let path = source.join("sample-a.png");
    fs::rename(&path, home.0.join("saved.png")).unwrap();
    RgbImage::new(64, 32).save(&path).unwrap();
    cx.simulate_keystrokes("right left");
    cx.run_until_parked();
    view.update_in(cx, |s, _, cx| {
        let item = s.current().unwrap();
        assert!(s.photo.failed(item.id));
        assert!(
            s.cache.read(cx).state(item.thumbnail.as_ref().unwrap()) == cache::PreviewState::Ready
        );
        s.prepare_photo(cx);
        assert_eq!(s.photo.running, 0);
        s.scan(vec![source], ScanOptions::default(), cx);
    });
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Search("name:sample-a".into()), w, cx)
    });
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert_eq!(
            s.photo.image.as_ref().unwrap().size(0),
            size(64.into(), 32.into())
        );
    });
}

#[gpui::test]
fn fullscreen_retries_a_temporary_read_failure(cx: &mut TestAppContext) {
    let (home, view, cx) = photos(cx, true);
    let path = home.0.join("source/sample-a.png");
    let away = home.0.join("away.png");
    fs::rename(&path, &away).unwrap();
    cx.simulate_keystrokes("right left");
    view.read_with(cx, |s, _| assert!(s.photo.failed(s.current().unwrap().id)));
    fs::rename(&away, &path).unwrap();
    cx.simulate_keystrokes(TOGGLE);
    view.read_with(cx, |s, _| {
        assert!(s.presentation.is_some());
        assert_eq!(
            s.photo.image.as_ref().unwrap().size(0),
            size(1600.into(), 160.into())
        );
    });
    cx.simulate_keystrokes(TOGGLE);
    cx.update(|w, cx| assert!(!w.is_fullscreen() && view.read(cx).presentation.is_none()));
}

#[gpui::test]
fn missing_previews_still_upgrade_online_and_are_skipped_offline(cx: &mut TestAppContext) {
    let (home, view, cx) = photos(cx, true);
    view.update(cx, |s, cx| {
        fs::remove_file(s.current().unwrap().thumbnail.as_ref().unwrap()).unwrap();
        s.cache = cache::Previews::new(cx);
        s.photo.clear(cx);
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes(TOGGLE);
    view.read_with(cx, |s, cx| {
        let item = s.current().unwrap();
        assert!(
            s.cache.read(cx).state(item.thumbnail.as_ref().unwrap()) == cache::PreviewState::Failed
        );
        assert_eq!(
            s.photo.image.as_ref().unwrap().size(0),
            size(1600.into(), 160.into())
        );
    });
    fs::rename(home.0.join("source"), home.0.join("away")).unwrap();
    view.update(cx, |s, cx| s.check_sources(cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("left");
    view.read_with(cx, |s, _| {
        assert!(s.presentation.is_some());
        assert_eq!(s.selected, 2);
        assert!(s.photo.image.is_none());
    });
}

#[gpui::test]
fn unreadable_original_does_not_interrupt_navigation(cx: &mut TestAppContext) {
    let (home, view, cx) = photos(cx, false);
    fs::remove_file(home.0.join("source/sample-c.png")).unwrap();
    cx.simulate_keystrokes(TOGGLE);
    cx.simulate_keystrokes("right end");
    view.read_with(cx, |s, _| {
        assert!(s.presentation.is_some());
        assert_eq!(s.selected, 0);
        assert_eq!(
            s.photo.image.as_ref().unwrap().size(0),
            size(1600.into(), 160.into())
        );
    });
}

#[gpui::test]
fn gallery_is_image_only_and_returns_to_the_same_workspace(cx: &mut TestAppContext) {
    let (_home, view, cx) = photos(cx, true);
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Mode(Mode::Gallery), w, cx);
        s.flash("Must stay out of the image", cx);
    });
    cx.run_until_parked();
    if cfg!(debug_assertions) {
        let button = cx.debug_bounds("present-photo").unwrap();
        cx.simulate_click(button.center(), Modifiers::none());
    } else {
        cx.simulate_keystrokes(TOGGLE);
    }
    cx.run_until_parked();
    cx.update(|w, cx| {
        assert!(w.is_fullscreen() && view.read(cx).presentation.is_some());
        assert!(!w.is_action_available(&crate::Find, cx));
        assert!(!w.is_action_available(&crate::AddCatalog, cx));
        assert!(w.is_action_available(&menus::FullScreenGallery, cx));
    });
    if cfg!(debug_assertions) {
        let bounds = cx.debug_bounds("fullscreen-gallery").unwrap();
        assert_eq!(bounds.size, size(px(1280.), px(800.)));
        assert!(cx.debug_bounds("sidebar-toggle").is_none());
        assert!(cx.debug_bounds("present-photo").is_none());
    }
    cx.simulate_keystrokes("i f 5 / right right");
    view.read_with(cx, |s, _| {
        assert_eq!(s.selected, 2);
        assert_eq!(s.current().unwrap().path, Path::new("sample-c.png"));
        assert_eq!(s.index.items[s.results[0]].rating, 0);
        assert_eq!(s.index.favorites, 0);
        assert!(s.dialog.is_none());
        assert!(s.sidebar && s.inspector);
    });
    cx.simulate_keystrokes("left");
    view.read_with(cx, |s, _| assert_eq!(s.selected, 0));
    cx.simulate_keystrokes("end home space escape");
    cx.update(|w, cx| {
        let s = view.read(cx);
        assert!(!w.is_fullscreen() && s.presentation.is_none());
        assert_eq!(s.mode, Mode::Gallery);
        assert_eq!(s.prefs.get("mode"), "gallery");
        assert_eq!(s.loc.search, "name:sample");
        assert_eq!(s.selected, 2);
        assert!(s.sidebar && s.inspector);
        assert!(w.is_action_available(&crate::Find, cx));
    });
}

#[gpui::test]
fn gallery_respects_existing_fullscreen_and_external_window_changes(cx: &mut TestAppContext) {
    let (_home, view, cx) = photos(cx, true);
    cx.update(|w, _| w.toggle_fullscreen());
    cx.run_until_parked();
    cx.simulate_keystrokes(TOGGLE);
    cx.simulate_keystrokes("escape");
    cx.update(|w, cx| {
        assert!(w.is_fullscreen());
        assert!(view.read(cx).presentation.is_none());
        assert_eq!(view.read(cx).mode, Mode::Grid);
    });
    cx.simulate_keystrokes(TOGGLE);
    cx.update(|w, cx| {
        assert!(view.read(cx).presentation.is_some());
        w.toggle_fullscreen();
    });
    cx.run_until_parked();
    cx.update(|w, cx| {
        assert!(!w.is_fullscreen());
        assert!(view.read(cx).presentation.is_none());
    });
}

#[gpui::test]
fn double_click_toggles_the_large_photo_without_changing_the_view(cx: &mut TestAppContext) {
    let (_home, view, cx) = photos(cx, true);
    view.update_in(cx, |s, w, cx| s.command(Cmd::Mode(Mode::Gallery), w, cx));
    cx.run_until_parked();
    for fullscreen in [true, false] {
        let position = cx.update(|w, _| w.bounds().size.center());
        let modifiers = Modifiers::none();
        let button = MouseButton::Left;
        cx.simulate_click(position, modifiers);
        cx.update(|w, _| assert_ne!(w.is_fullscreen(), fullscreen));
        cx.simulate_event(MouseDownEvent {
            position,
            modifiers,
            button,
            click_count: 2,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            position,
            modifiers,
            button,
            click_count: 2,
        });
        cx.update(|w, cx| {
            assert_eq!(w.is_fullscreen(), fullscreen);
            assert_eq!(view.read(cx).presentation.is_some(), fullscreen);
            assert_eq!(view.read(cx).mode, Mode::Gallery);
        });
    }
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn pointer_hides_only_after_idle_time_in_the_active_gallery(cx: &mut TestAppContext) {
    use std::{cell::Cell, rc::Rc, time::Duration};
    let (_home, _view, cx) = photos(cx, true);
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    cx.update(|w, cx| {
        cx.set_global(crate::HideCursor(Box::new(move || {
            count.set(count.get() + 1)
        })));
        w.activate_window();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes(TOGGLE);
    let tick = Duration::from_millis(1250);
    cx.simulate_mouse_move(gpui::point(px(100.), px(300.)), None, Modifiers::none());
    cx.executor().advance_clock(tick);
    assert_eq!(calls.get(), 0);
    cx.executor().advance_clock(tick);
    assert_eq!(calls.get(), 1);
    cx.simulate_mouse_move(gpui::point(px(200.), px(300.)), None, Modifiers::none());
    cx.executor().advance_clock(tick);
    assert_eq!(calls.get(), 2);
    cx.simulate_mouse_move(gpui::point(px(300.), px(300.)), None, Modifiers::none());
    cx.deactivate_window();
    cx.executor().advance_clock(tick);
    assert_eq!(calls.get(), 2);
    cx.update(|w, _| w.activate_window());
    cx.simulate_mouse_move(gpui::point(px(400.), px(300.)), None, Modifiers::none());
    cx.simulate_keystrokes("escape");
    cx.executor().advance_clock(tick);
    assert_eq!(calls.get(), 2);
}

#[gpui::test]
fn unusable_images_do_not_leave_an_empty_fullscreen_window(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    cx.simulate_keystrokes(TOGGLE);
    cx.update(|w, cx| {
        assert!(!w.is_fullscreen() && view.read(cx).presentation.is_none());
    });
    fs::write(home.0.join("source/broken.jpg"), b"no photo").unwrap();
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Inspector, w, cx);
        s.command(Cmd::Refresh, w, cx);
        s.command(Cmd::Scan, w, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes(TOGGLE);
    cx.run_until_parked();
    cx.update(|w, cx| {
        let s = view.read(cx);
        assert!(!w.is_fullscreen() && s.presentation.is_none());
        assert_eq!(s.current().unwrap().path, Path::new("broken.jpg"));
        assert_eq!(s.notice.as_deref(), Some("This image is unavailable."));
    });
}
