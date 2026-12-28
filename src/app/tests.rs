//! Interaction tests run entirely on GPUI's simulated desktop and clipboard.
use super::{Cmd, Dialog, Library, Mode, Settings, Workspace};
use gpui::{Entity, Focusable, Modifiers, TestAppContext, VisualTestContext, px, size};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::SystemTime,
};

pub(super) struct Sandbox(pub(super) PathBuf);

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn workspace(
    cx: &mut TestAppContext,
) -> (Sandbox, Entity<Workspace>, &mut VisualTestContext) {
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
    cx.simulate_keystrokes("enter");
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
    assert_eq!(prefs.saved[0].name, "first");
    assert_eq!(prefs.saved[0].location.search, "first");
}

#[gpui::test]
fn multiline_notes_survive_editing_search_and_reload(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    cx.simulate_resize(size(px(870.), px(560.)));
    view.update_in(cx, |s, w, cx| s.command(Cmd::Edit, w, cx));
    cx.simulate_keystrokes("tab");
    cx.simulate_input("Review 📷");
    cx.simulate_keystrokes("shift-enter");
    let modifier = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    cx.update(|_, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
            "Copper\r\nPrint\nKeep two".into(),
        ))
    });
    cx.simulate_keystrokes(&format!("{modifier}-v"));
    let note = "Review 📷\nCopper\nPrint\nKeep two";
    view.read_with(cx, |s, cx| {
        assert!(matches!(s.dialog, Some(Dialog::Annotate(_))));
        assert_eq!(s.note.read(cx).text(), note);
    });
    cx.simulate_keystrokes(&format!("up shift-up {modifier}-c"));
    assert!(
        cx.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap())
            .contains("Print")
    );
    cx.simulate_input("P");
    cx.simulate_keystrokes(&format!("{modifier}-z enter"));
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| {
        assert_eq!(s.current().unwrap().note, note);
        s.command(Cmd::Search("note:copper".into()), w, cx);
        assert_eq!(s.results.len(), 1);
        s.command(Cmd::Edit, w, cx);
        assert_eq!(s.note.read(cx).text(), note);
    });
    cx.simulate_input("Review");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(
        Library::open(&home.0.join("db"))
            .unwrap()
            .items()
            .unwrap()
            .iter()
            .any(|item| item.note == note && item.tags == "Review")
    );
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
        assert!(s.index.items.is_empty() && s.index.sources.is_empty() && s.index.online.is_empty())
    });
    assert_eq!(fs::read_dir(source).unwrap().count(), 102);
}

#[gpui::test]
fn gallery_scrolls_in_both_axes_without_changing_the_preview(cx: &mut TestAppContext) {
    use gpui::{ScrollDelta, ScrollEvent, point};
    let (home, view, cx) = workspace(cx);
    for n in 0..24 {
        fs::write(home.0.join(format!("source/new {n}.txt")), b"test").unwrap();
    }
    view.update_in(cx, |s, w, cx| s.command(Cmd::Refresh, w, cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| s.command(Cmd::Mode(Mode::Gallery), w, cx));
    cx.run_until_parked();
    let strip = view.read_with(cx, |s, _| s.viewport());
    let position = strip.bounds().center();
    assert!(strip.max_offset().x > px(600.));
    for (x, y) in [(0., -201.25), (-75., -2.)] {
        cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(x), px(y))),
            ..Default::default()
        });
        cx.run_until_parked();
    }
    assert_eq!(strip.offset(), point(px(-276.25), px(0.)));
    view.read_with(cx, |s, _| assert_eq!(s.selected, 0));
    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    assert_eq!(strip.offset().x, -strip.max_offset().x);
    view.read_with(cx, |s, _| assert_eq!(s.selected, 25));
    cx.simulate_keystrokes("home");
    cx.run_until_parked();
    assert_eq!(strip.offset().x, px(0.));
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
            super::export::write_csv(&file, &s.index, &s.results).unwrap(),
            1
        );
        assert!(super::export::write_csv(&file, &s.index, &[]).is_err());
    });
    let text = fs::read_to_string(file).unwrap();
    assert!(text.contains("alpha.txt") && !text.contains("first.txt"));
}

#[cfg(debug_assertions)]
#[gpui::test]
fn moving_up_and_jumping_to_an_ancestor_preserve_the_child(cx: &mut TestAppContext) {
    use super::Scope;
    let (home, view, cx) = workspace(cx);
    for path in ["A", "Zed/A", "Zed/Work/Review"] {
        fs::create_dir_all(home.0.join("source").join(path)).unwrap();
    }
    view.update_in(cx, |s, w, cx| s.command(Cmd::Refresh, w, cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.simulate_resize(size(px(870.), px(560.)));
    view.update_in(cx, |s, w, cx| {
        s.command(
            Cmd::Scope(Scope::Folder(1, "Zed/Work/Review".into())),
            w,
            cx,
        );
        s.command(Cmd::Up, w, cx);
        assert_eq!(s.current().unwrap().path, PathBuf::from("Zed/Work/Review"));
        s.command(Cmd::Up, w, cx);
        assert_eq!(s.current().unwrap().path, PathBuf::from("Zed/Work"));
        s.command(Cmd::Back, w, cx);
    });
    cx.run_until_parked();
    for selector in ["scope-title", "ancestor-1"] {
        let hit = cx.debug_bounds(selector).expect(selector).center();
        cx.simulate_click(hit, Modifiers::none());
        cx.run_until_parked();
    }
    view.read_with(cx, |s, _| {
        assert_eq!(s.loc.scope, Scope::Folder(1, PathBuf::new()));
        assert_eq!(s.current().unwrap().path, PathBuf::from("Zed"));
    });
}

#[cfg(debug_assertions)]
#[gpui::test]
fn choosing_drives_keeps_checked_items_outside_the_filter(cx: &mut TestAppContext) {
    use super::{Scope, library::Card, searches::Action};
    let (home, view, cx) = workspace(cx);
    let sources = (2..=6)
        .map(|n| {
            let path = home.0.join(format!("drive-{n}"));
            fs::create_dir(&path).unwrap();
            fs::write(path.join("proof"), "x").unwrap();
            path
        })
        .collect::<Vec<_>>();
    view.update(cx, |s, cx| s.scan(sources, Default::default(), cx));
    cx.run_until_parked();
    cx.simulate_resize(size(px(870.), px(560.)));
    view.update_in(cx, |s, w, cx| {
        for id in [2, 5] {
            s.prefs.tree.cards.insert(
                id,
                Card {
                    folder: "Film".into(),
                    location: "Cabinet 12".into(),
                    ..Card::default()
                },
            );
        }
        s.command(Cmd::Scope(Scope::Folder(1, PathBuf::new())), w, cx);
        s.command(Cmd::Searches(Action::Choose), w, cx);
    });
    cx.simulate_input("cabinet FiLm");
    cx.run_until_parked();
    assert!(cx.debug_bounds("scope-0").is_none());
    assert!(cx.debug_bounds("scope-1").is_some());
    assert!(cx.debug_bounds("scope-4").is_some());
    let select = cx.debug_bounds("toggle-shown").unwrap().center();
    cx.simulate_click(select, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert_eq!(s.loc.scope, Scope::Catalogs(vec![1, 2, 5]));
        assert_eq!(s.results.len(), 4);
    });
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Show(Dialog::Remove(2)), w, cx);
        s.command(Cmd::Remove, w, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert_eq!(s.loc.scope, Scope::Catalogs(vec![1, 5]));
        assert_eq!(s.results.len(), 3);
    });
}

const PRIMARY: &str = if cfg!(target_os = "macos") {
    "cmd"
} else {
    "ctrl"
};

#[gpui::test]
fn bulk_changes_preserve_notes_and_round_trip_through_history(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    view.update_in(cx, |s, w, cx| s.command(Cmd::Edit, w, cx));
    cx.simulate_input("travel");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("First copy");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.simulate_keystrokes("shift-right");
    view.read_with(cx, |s, _| assert_eq!(s.selection_count(), 2));
    // Queue the next write before the previous one completes.
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Rate(4), w, cx);
        s.command(Cmd::Favorite, w, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert_eq!(s.index.favorites, 2);
        assert!(s.index.items.iter().all(|i| i.rating == 4));
        assert_eq!(s.selection_count(), 2);
    });
    cx.simulate_keystrokes(&format!("{PRIMARY}-t"));
    cx.simulate_input("sky, SKY, travel");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert_eq!(s.index.tags["sky"], 2);
        assert_eq!(s.index.tags["travel"], 2);
        assert_eq!(
            s.index
                .items
                .iter()
                .filter(|i| i.note == "First copy")
                .count(),
            1
        );
    });
    cx.simulate_keystrokes(&format!("{PRIMARY}-z"));
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert_eq!(s.index.tag_count(), 1);
        assert_eq!(s.index.tags["travel"], 1);
    });
    cx.simulate_keystrokes(&format!("{PRIMARY}-shift-z"));
    cx.run_until_parked();
    cx.simulate_keystrokes(&format!("{PRIMARY}-c"));
    cx.run_until_parked();
    let copied = cx.read_from_clipboard().unwrap().text().unwrap();
    assert!(copied.contains("alpha.txt") && copied.contains("first.txt"));
    let lib = Library::open(&home.0.join("db")).unwrap();
    let items = lib.items().unwrap();
    assert!(
        items
            .iter()
            .all(|i| i.tags.contains("sky") && i.favorite && i.rating == 4)
    );
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |s, _| assert_eq!(s.selection_count(), 1));
}

#[gpui::test]
fn copy_details_includes_drive_and_collection_for_each_selected_item(cx: &mut TestAppContext) {
    use super::selection::CopyFormat;
    let (_home, view, cx) = workspace(cx);
    cx.simulate_keystrokes(&format!("{PRIMARY}-a {PRIMARY}-shift-n"));
    cx.simulate_input("Client proofs");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    for count in [1, 2] {
        view.update_in(cx, |s, w, cx| {
            s.prefs.tree.cards.entry(1).or_default().location = "Shelf 22".into();
            s.command(Cmd::Scope(super::Scope::All), w, cx);
            if count == 2 {
                s.command(Cmd::SelectAll, w, cx);
            }
            s.command(Cmd::CopyAs(CopyFormat::Details), w, cx);
        });
        cx.run_until_parked();
        let text = cx.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap());
        for detail in [
            "Availability: Online",
            "Last scan:",
            "Physical location: Shelf 22",
            "Collections: Client proofs",
        ] {
            assert_eq!(text.matches(detail).count(), count, "{text}");
        }
    }
}

#[gpui::test]
fn collections_across_search_and_navigation(cx: &mut TestAppContext) {
    let (_home, view, cx) = workspace(cx);
    cx.simulate_keystrokes(&format!("{PRIMARY}-a {PRIMARY}-shift-n"));
    cx.simulate_input("Later");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let id = view.read_with(cx, |s, _| {
        let c = &s.index.collections[0];
        assert_eq!(c.name, "Later");
        assert_eq!(c.members.len(), 2);
        c.id
    });
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Scope(super::Scope::Collection(id)), w, cx)
    });
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| {
        assert_eq!(s.results.len(), 2);
        s.command(Cmd::Membership(id, false), w, cx);
    });
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| {
        assert_eq!(s.current().unwrap().path, PathBuf::from("first.txt"));
        assert_eq!(s.results.len(), 1);
        s.command(Cmd::Locate, w, cx);
        assert!(s.source().is_some());
        assert_eq!(s.current().unwrap().path, PathBuf::from("first.txt"));
        s.command(Cmd::Back, w, cx);
        s.command(Cmd::Show(Dialog::DeleteCollection(id)), w, cx);
        s.command(Cmd::DeleteCollection, w, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert!(s.index.collections.is_empty());
        assert_eq!(s.results.len(), 2);
        assert!(
            s.next
                .iter()
                .chain(&s.past)
                .all(|l| l.location.scope != super::Scope::Collection(id))
        );
    });
}

#[gpui::test]
fn relinking_requires_confirmation_and_preserves_cached_annotations(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    cx.simulate_keystrokes("f");
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| s.command(Cmd::RenameCatalog, w, cx));
    cx.simulate_keystrokes(&format!("{PRIMARY}-a"));
    cx.simulate_input("Travel archive");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let original = view.read_with(cx, |s, _| {
        assert_eq!(s.source().unwrap().name, "Travel archive");
        s.source().unwrap().root.clone()
    });
    let dest = home.0.join("new-location");
    fs::rename(&original, &dest).unwrap();
    for confirm in [false, true] {
        view.update_in(cx, |s, w, cx| s.command(Cmd::RelinkCatalog, w, cx));
        cx.simulate_path_prompt_response(|_| Some(vec![dest.clone()]));
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            assert!(matches!(s.dialog, Some(Dialog::Relink(_))));
            assert_eq!(s.source().unwrap().root, original);
            s.command(
                if confirm {
                    Cmd::ApplyRelink
                } else {
                    Cmd::Dismiss
                },
                w,
                cx,
            );
        });
        cx.run_until_parked();
    }
    view.read_with(cx, |s, _| {
        assert_eq!(s.source().unwrap().root, dest.canonicalize().unwrap());
        assert_eq!(s.source().unwrap().name, "Travel archive");
        assert!(s.current().unwrap().favorite);
    });
}

#[gpui::test]
fn active_import_does_not_override_browsing(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    let other = home.0.join("new");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("bill.txt"), "invoice").unwrap();
    view.update_in(cx, |s, w, cx| {
        s.scan(vec![other], Default::default(), cx);
        s.command(Cmd::Search("alpha".into()), w, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert_eq!(s.index.sources.len(), 2);
        assert_eq!(s.loc.search, "alpha");
        assert_eq!(s.results.len(), 1);
    });
}

#[gpui::test]
fn browsing_history_restores_viewport_independently_of_selection(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    for n in 0..80 {
        fs::write(home.0.join("source").join(format!("pic-{n}.txt")), "photo").unwrap();
    }
    view.update_in(cx, |s, w, cx| s.command(Cmd::Refresh, w, cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.simulate_keystrokes(&format!("{PRIMARY}-2 down"));
    view.update(cx, |s, cx| {
        s.set_viewport(gpui::point(px(0.), px(-691.5)));
        cx.notify();
    });
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Scope(super::Scope::Favorites), w, cx)
    });
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| s.command(Cmd::Back, w, cx));
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert_eq!(s.selected, 1);
        assert_eq!(s.scroll.0.borrow().base_handle.offset().y, px(-691.5));
    });
}

#[gpui::test]
fn refresh_waits_for_the_open_editor_and_disarms_the_old_context_menu(cx: &mut TestAppContext) {
    let (_home, view, cx) = workspace(cx);
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Edit, w, cx);
        s.reload(None, cx);
        assert!(s.deferred_reload.is_some());
    });
    cx.simulate_input("Milky Way");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| {
        assert_eq!(s.current().unwrap().tags, "Milky Way");
        assert!(!s.loading && s.deferred_reload.is_none());
        s.command(Cmd::Show(Dialog::Context(Default::default())), w, cx);
        s.reload(None, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |s, _| assert!(s.dialog.is_none()));
}

#[gpui::test]
fn selection_made_during_reload_tracks_ids_even_when_order_changes(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    let source = home.0.join("source");
    fs::write(source.join("000-first.txt"), "new").unwrap();
    let lib = Library::open(&home.0.join("db")).unwrap();
    lib.scan(
        &source,
        Default::default(),
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    view.update(cx, |s, cx| {
        s.reload(None, cx);
        s.extend_selection(1);
    });
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert_eq!(s.selection_count(), 2);
        assert!(!s.is_selected(0));
        assert!(s.is_selected(1) && s.is_selected(2));
        assert_eq!(s.current().unwrap().path, PathBuf::from("first.txt"));
    });
}

#[cfg(debug_assertions)]
#[gpui::test]
fn sidebar_tracks_the_toolbar_divider_and_remembers_dragged_width(cx: &mut TestAppContext) {
    use gpui::{MouseButton, point};

    let (home, view, cx) = workspace(cx);
    let check = |cx: &mut VisualTestContext, width| {
        cx.run_until_parked();
        let side = cx.debug_bounds("sidebar").unwrap();
        let divider = cx.debug_bounds("sidebar-divider").unwrap();
        let toggle = cx.debug_bounds("sidebar-toggle").unwrap();
        let handle = cx.debug_bounds("sidebar-resize").unwrap();
        assert_eq!(side.right(), px(width));
        assert_eq!(divider.right(), side.right());
        assert_eq!(divider.left() - toggle.right(), px(8.));
        assert_eq!(handle.center().x, side.right());
        assert!(handle.contains(&divider.center()));
        handle.center()
    };
    let origin = check(cx, 212.) + point(px(2.), px(0.));
    cx.simulate_mouse_down(origin, MouseButton::Left, Modifiers::none());
    for (dx, width) in [(8., 220.), (-100., 180.), (500., 480.), (100., 312.)] {
        cx.simulate_mouse_move(
            origin + point(px(dx), px(0.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        check(cx, width);
    }
    view.read_with(cx, |s, _| assert_eq!(s.prefs.get("sidebar_width"), ""));
    // Release outside the handle and use the final pointer position.
    cx.simulate_mouse_up(
        origin + point(px(120.), px(0.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    check(cx, 332.);
    let prefs = Settings::open(&home.0.join("db")).unwrap();
    assert_eq!(prefs.get("sidebar_width"), "332");
    click(&view, cx, "sidebar-toggle", Cmd::Sidebar);
    cx.run_until_parked();
    assert!(cx.debug_bounds("sidebar-resize").is_none());
    click(&view, cx, "sidebar-toggle", Cmd::Sidebar);
    check(cx, 332.);
    cx.simulate_resize(size(px(870.), px(560.)));
    check(cx, 212.);
    cx.simulate_resize(size(px(1280.), px(800.)));
    check(cx, 332.);
}

#[gpui::test]
fn sidebar_sections_persist_and_coexist_with_saved_searches(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Search("first".into()), w, cx);
        s.command(Cmd::Bookmark, w, cx);
    });
    cx.simulate_keystrokes("enter");
    if cfg!(debug_assertions) {
        for heading in ["CATALOGS", "COLLECTIONS", "FILE TYPES", "SAVED SEARCHES"] {
            let pos = cx.debug_bounds(heading).unwrap().center();
            cx.simulate_click(pos, Modifiers::none());
            cx.run_until_parked();
        }
        let p = Settings::open(&home.0.join("db")).unwrap();
        assert_eq!(p.get("sections"), "15");
        assert_eq!(p.saved.len(), 1);
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn field_context_menu_cut_undo_and_escape_keep_the_editor_open(cx: &mut TestAppContext) {
    let (_home, view, cx) = workspace(cx);
    view.update_in(cx, |s, w, cx| s.command(Cmd::Edit, w, cx));
    cx.simulate_input("Review, Café");
    cx.simulate_keystrokes(&format!("{PRIMARY}-a"));
    let tags = cx.debug_bounds("field-Tags").unwrap().center();
    cx.simulate_mouse_down(tags, gpui::MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(tags, gpui::MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    let cut = cx.debug_bounds("text-Cut").unwrap().center();
    cx.simulate_click(cut, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        cx.read_from_clipboard().unwrap().text().unwrap(),
        "Review, Café"
    );
    view.read_with(cx, |s, cx| {
        assert!(matches!(s.dialog, Some(Dialog::Annotate(_))));
        assert_eq!(s.tag.read(cx).text(), "");
    });
    cx.simulate_keystrokes("shift-f10 enter");
    cx.run_until_parked();
    view.read_with(cx, |s, cx| {
        assert!(matches!(s.dialog, Some(Dialog::Annotate(_))));
        assert_eq!(s.tag.read(cx).text(), "Review, Café");
        assert!(!s.history.can_undo());
    });
    cx.simulate_keystrokes("shift-f10 escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("text-Paste").is_none());
    view.read_with(cx, |s, _| {
        assert!(matches!(s.dialog, Some(Dialog::Annotate(_))))
    });
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |s, _| assert!(s.dialog.is_none()));
}
