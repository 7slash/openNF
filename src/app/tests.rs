//! Interaction tests run entirely on GPUI's simulated desktop and clipboard.
use super::{Cmd, Dialog, Library, Mode, Settings, Workspace};
use gpui::{Entity, Focusable, Modifiers, TestAppContext, VisualTestContext, px, size};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::SystemTime,
};

struct Sandbox(PathBuf);

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn workspace(cx: &mut TestAppContext) -> (Sandbox, Entity<Workspace>, &mut VisualTestContext) {
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("opennf-ui-{}-{stamp}-{seq}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let home = Sandbox(path);
    let source = home.0.join("source");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("alpha.txt"), b"one").unwrap();
    fs::write(source.join("first.txt"), b"two").unwrap();
    let data = home.0.join("db");
    let lib = Library::open(&data).unwrap();
    let settings = Settings::open(&data).unwrap();
    cx.update(crate::bindings);
    let (view, cx) = cx.add_window_view(|w, cx| Workspace::new(lib, settings, w, cx));
    cx.simulate_resize(size(px(1280.), px(800.)));
    cx.run_until_parked();

    cx.dispatch_action(crate::AddCatalog);
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files);
        Some(vec![source])
    });
    cx.run_until_parked();
    view.read_with(cx, |app, _| {
        assert!(matches!(app.dialog, Some(Dialog::Configure(..))))
    });
    cx.simulate_keystrokes("enter");
    view.read_with(cx, |app, _| {
        assert!(!app.loading && app.progress.is_none());
        assert_eq!(app.results.len(), 2);
    });
    (home, view, cx)
}

fn click(
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    selector: &'static str,
    command: Cmd,
) {
    if cfg!(debug_assertions) {
        let bounds = cx.debug_bounds(selector).expect(selector);
        cx.simulate_click(bounds.center(), Modifiers::none());
    } else {
        // GPUI only records selector bounds in debug builds.
        view.update_in(cx, |app, w, cx| app.command(command, w, cx));
    }
}

#[gpui::test]
fn switch_modes_and_search_without_invoking_shortcuts(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    let modifier = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    for (key, mode) in [
        (2, Mode::List),
        (3, Mode::Details),
        (4, Mode::Columns),
        (5, Mode::Gallery),
        (1, Mode::Grid),
    ] {
        cx.simulate_keystrokes(&format!("{modifier}-{key}"));
        view.read_with(cx, |app, _| assert_eq!(app.mode, mode));
    }
    cx.simulate_keystrokes("space escape");
    view.read_with(cx, |app, _| assert_eq!(app.mode, Mode::Grid));

    cx.simulate_keystrokes(&format!("{modifier}-f"));
    cx.simulate_input("first");
    view.read_with(cx, |app, _| {
        assert_eq!(app.loc.search, "first");
        assert_eq!(app.results.len(), 1);
        assert_eq!(app.current().unwrap().path, PathBuf::from("first.txt"));
        assert!(app.inspector);
        assert_eq!(app.index.favorites, 0);
    });
    click(&view, cx, "save-search", Cmd::Bookmark);
    cx.simulate_keystrokes("/");
    cx.update(|w, cx| assert!(view.read(cx).search.focus_handle(cx).is_focused(w)));
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |app, cx| {
        assert!(app.loc.search.is_empty());
        assert!(app.search.read(cx).text().is_empty());
        assert_eq!(app.results.len(), 2);
    });
    cx.simulate_keystrokes(&format!("{modifier}-2"));
    cx.update(|w, _| w.remove_window());
    drop(view);
    let prefs = Settings::open(&home.0.join("db")).unwrap();
    assert_eq!(prefs.get("mode"), "list");
    assert_eq!(prefs.saved, ["first"]);
}

#[gpui::test]
fn annotate_selected_item_and_reopen_offline(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    cx.simulate_keystrokes("end f 4");
    click(&view, cx, "edit-annotation", Cmd::Edit);
    cx.update(|w, cx| assert!(view.read(cx).tag.focus_handle(cx).is_focused(w)));
    cx.simulate_input("blue,blue,sky");
    cx.simulate_keystrokes("tab");
    cx.update(|w, cx| assert!(view.read(cx).note.focus_handle(cx).is_focused(w)));
    cx.simulate_input("draft");
    cx.simulate_keystrokes("enter");
    view.read_with(cx, |app, _| assert!(app.dialog.is_none()));
    click(&view, cx, "edit-annotation", Cmd::Edit);
    cx.simulate_input("discard");
    cx.simulate_keystrokes("escape");
    cx.update(|w, _| w.remove_window());
    drop(view);

    fs::rename(home.0.join("source"), home.0.join("disconnected")).unwrap();
    let items = Library::open(&home.0.join("db")).unwrap().items().unwrap();
    let item = items.iter().find(|i| i.favorite).unwrap();
    assert_eq!(item.path, PathBuf::from("first.txt"));
    assert_eq!(item.rating, 4);
    assert_eq!(item.tags, "blue, sky");
    assert_eq!(item.note, "draft");
    assert_eq!(items.iter().filter(|i| !i.note.is_empty()).count(), 1);
}

#[gpui::test]
fn changed_selection_cannot_receive_another_items_tags(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    click(&view, cx, "edit-annotation", Cmd::Edit);
    cx.simulate_input("draft");
    // A background reload can change the active result while the modal is open.
    view.update(cx, |app, cx| {
        app.step(1);
        cx.notify();
    });
    cx.simulate_keystrokes("enter");
    view.read_with(cx, |app, _| assert!(app.dialog.is_none()));
    cx.update(|w, _| w.remove_window());
    drop(view);
    let items = Library::open(&home.0.join("db")).unwrap().items().unwrap();
    assert!(items.iter().all(|item| item.tags.is_empty()));
}

#[gpui::test]
fn refresh_scroll_and_remove_without_touching_originals(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    let source = home.0.join("source");
    for n in 0..100 {
        fs::write(source.join(format!("new {n}.txt")), b"new").unwrap();
    }
    view.update_in(cx, |app, w, cx| app.command(Cmd::Refresh, w, cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let id = view.read_with(cx, |app, _| {
        assert_eq!(app.results.len(), 102);
        app.index.sources[0].id
    });
    view.update_in(cx, |app, w, cx| app.command(Cmd::Mode(Mode::List), w, cx));
    cx.run_until_parked();
    if cfg!(debug_assertions) {
        let bounds = cx
            .debug_bounds("scrollbar")
            .expect("Scrollbar for a long catalog");
        cx.simulate_click(bounds.center(), Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |app, _| {
            let state = app.scroll.0.borrow();
            let pos = f32::from(-state.base_handle.offset().y)
                / f32::from(state.base_handle.max_offset().y);
            assert!(
                (0.48..0.52).contains(&pos),
                "Unexpected scroll position {pos}"
            );
        });
    }
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Show(Dialog::Remove(id)), w, cx)
    });
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |s, _| assert_eq!(s.index.sources.len(), 1));
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Show(Dialog::Remove(id)), w, cx);
        s.command(Cmd::Remove, w, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert!(s.index.items.is_empty() && s.index.sources.is_empty())
    });
    assert_eq!(fs::read_dir(source).unwrap().count(), 102);
}

#[gpui::test]
fn batch_keeps_successful_catalogs_when_a_source_disappears(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    let additional = home.0.join("photos");
    fs::create_dir(&additional).unwrap();
    fs::write(additional.join("headshot.jpg"), b"file").unwrap();
    cx.dispatch_action(crate::AddCatalog);
    cx.simulate_path_prompt_response(|options| {
        assert!(options.multiple);
        Some(vec![additional, home.0.join("disconnected")])
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert_eq!(s.index.sources.len(), 2);
        assert_eq!(s.index.items.len(), 3);
        assert!(s.notice.as_ref().unwrap().contains("1 of 2"));
    });
}

#[gpui::test]
fn export_is_scoped_to_results_and_never_overwrites_a_file(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    let file = home.0.join("test.csv");
    view.update_in(cx, |s, w, cx| s.command(Cmd::Search("alpha".into()), w, cx));
    view.read_with(cx, |s, _| {
        assert_eq!(
            super::jobs::write_csv(&file, &s.index, &s.results).unwrap(),
            1
        );
        assert!(super::jobs::write_csv(&file, &s.index, &[]).is_err());
    });
    let text = fs::read_to_string(file).unwrap();
    assert!(text.contains("alpha.txt") && !text.contains("first.txt"));
}
