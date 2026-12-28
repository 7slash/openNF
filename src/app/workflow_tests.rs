//! Exercise the desktop workflows using GPUI's in-memory platform only.
use super::{Cmd, Dialog, PathBuf, Scope, Settings, library, searches, tests::workspace};
use gpui::TestAppContext;
use std::fs;

#[gpui::test]
fn nested_catalog_folders_survive_reopen_move_and_removal(cx: &mut TestAppContext) {
    use library::{Action as A, Panel};
    let (home, view, cx) = workspace(cx);
    let id = view.read_with(cx, |s, _| s.source().unwrap().id);
    view.update_in(cx, |s, w, cx| s.command(Cmd::Library(A::Card), w, cx));
    cx.simulate_input("Clients / 2026 / Studio");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("Shelf A3");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("Mirror of field drive");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("Check before refresh");
    cx.simulate_keystrokes("enter");
    let dir = home.0.join("db");
    let saved = Settings::open(&dir).unwrap();
    assert_eq!(saved.tree.folders.len(), 3);
    let card = &saved.tree.cards[&id];
    assert_eq!(card.folder, "Clients/2026/Studio");
    assert_eq!(card.location, "Shelf A3");
    assert_eq!(card.notes, "Mirror of field drive\nCheck before refresh");
    view.update_in(cx, |s, w, cx| {
        assert_eq!(s.prefs.tree.rows.len(), 4);
        s.command(Cmd::Library(A::Toggle("Clients".into())), w, cx);
        assert_eq!(s.prefs.tree.rows.len(), 1);
        s.command(Cmd::Library(A::Edit("Clients/2026".into())), w, cx);
        s.fields[0].update(cx, |f, cx| f.set_text("Archive/2026".into(), cx));
        s.command(Cmd::Library(A::Save), w, cx);
        assert_eq!(s.prefs.tree.cards[&id].folder, "Archive/2026/Studio");
        s.command(Cmd::Library(A::Browse("Archive".into())), w, cx);
        assert_eq!(s.loc.scope, Scope::Catalogs(vec![id]));
        assert_eq!(s.results.len(), 2);
        s.command(
            Cmd::Show(Dialog::Library(Panel::Delete("Archive/2026".into()))),
            w,
            cx,
        );
        s.command(Cmd::Library(A::Save), w, cx);
    });
    let saved = Settings::open(&dir).unwrap();
    assert_eq!(saved.tree.cards[&id].folder, "Archive/Studio");
    assert_eq!(saved.tree.cards[&id].location, "Shelf A3");
    assert!(home.0.join("source/alpha.txt").exists());
}

#[gpui::test]
fn saved_search_remembers_multiple_catalogs_and_native_folder_scope(cx: &mut TestAppContext) {
    use searches::Action as A;
    let (home, view, cx) = workspace(cx);
    let mut paths = vec![];
    for name in ["studio", "archive"] {
        let p = home.0.join(name);
        fs::create_dir_all(&p).unwrap();
        fs::write(p.join("new.txt"), b"catalog").unwrap();
        paths.push(p);
    }
    view.update_in(cx, |s, _, cx| s.scan(paths, Default::default(), cx));
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Search("name:alpha OR name:new".into()), w, cx);
        assert_eq!(s.results.len(), 3);
        s.command(Cmd::Searches(A::Choose), w, cx);
    });
    cx.run_until_parked();
    if cfg!(debug_assertions) {
        for selector in ["scope-0", "scope-2"] {
            let bounds = cx.debug_bounds(selector).expect(selector);
            cx.simulate_click(bounds.center(), gpui::Modifiers::none());
        }
    } else {
        view.update_in(cx, |s, _, _| s.scope_choice.selected.extend([1, 3]));
    }
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Searches(A::Save), w, cx);
        assert_eq!(s.results.len(), 2);
        s.command(Cmd::Bookmark, w, cx);
    });
    cx.simulate_input("Field selects");
    cx.simulate_keystrokes("enter");
    view.update_in(cx, |s, w, cx| {
        let id = s.prefs.saved[0].id;
        s.command(Cmd::Scope(Scope::All), w, cx);
        s.command(Cmd::Searches(A::Recall(id)), w, cx);
        assert_eq!(s.results.len(), 2);
        assert_eq!(s.loc.scope, Scope::Catalogs(vec![1, 3]));
        s.command(Cmd::Scope(Scope::Folder(1, PathBuf::new())), w, cx);
    });
    cx.simulate_keystrokes("/");
    cx.simulate_input("alpha");
    view.update_in(cx, |s, w, cx| s.command(Cmd::Bookmark, w, cx));
    cx.simulate_input("This drive only");
    cx.simulate_keystrokes("enter");
    let saved = Settings::open(&home.0.join("db")).unwrap().saved;
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[0].name, "Field selects");
    assert_eq!(saved[0].location.scope, Scope::Catalogs(vec![1, 3]));
    assert_eq!(saved[1].location.scope, Scope::Folder(1, PathBuf::new()));
    view.update_in(cx, |s, w, cx| {
        let id = s.prefs.saved[0].id;
        s.command(Cmd::Searches(A::Edit(id)), w, cx);
        s.fields[1].update(cx, |f, cx| f.set_text("name:alpha".into(), cx));
        s.command(Cmd::Searches(A::Save), w, cx);
        assert_eq!(s.results.len(), 1);
        s.command(Cmd::Searches(A::Delete(id)), w, cx);
    });
    assert_eq!(Settings::open(&home.0.join("db")).unwrap().saved.len(), 1);
}

#[gpui::test]
fn refresh_all_preserves_per_source_settings_and_verification_baselines(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    let source = home.0.join("source");
    let second = home.0.join("studio");
    fs::create_dir_all(&second).unwrap();
    fs::write(second.join("new.bin"), b"one").unwrap();
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Refresh, w, cx);
        if let Some(Dialog::Configure(_, ref mut o)) = s.dialog {
            o.checksums = true;
            o.previews = false;
        } else {
            panic!("Missing scan dialog")
        }
    });
    view.update_in(cx, |s, w, cx| {
        s.fields[0].update(cx, |f, cx| f.set_text("*.tmp, cache".into(), cx));
        s.command(Cmd::Scan, w, cx);
    });
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| {
        s.configure(vec![second.clone()], cx);
        if let Some(Dialog::Configure(_, ref mut o)) = s.dialog {
            o.checksums = true
        }
        s.command(Cmd::Scan, w, cx);
    });
    cx.run_until_parked();
    fs::write(source.join("test.tmp"), b"filtered").unwrap();
    fs::write(second.join("test.tmp"), b"new file").unwrap();
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Scope(Scope::All), w, cx);
        s.command(Cmd::RefreshAll, w, cx);
    });
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| {
        assert_eq!(s.loc.scope, Scope::All);
        assert_eq!(s.index.items.len(), 4);
        assert_eq!(s.index.sources[0].exclusions, "*.tmp, cache");
        assert!(!s.index.sources[0].options.previews);
        assert!(s.index.sources[1].options.previews);
        s.command(Cmd::Scope(Scope::VerifiedCopies), w, cx);
        assert_eq!(s.results.len(), 2);
        s.command(Cmd::Scope(Scope::Folder(1, PathBuf::new())), w, cx);
        fs::write(source.join("alpha.txt"), b"new").unwrap();
        fs::remove_file(source.join("first.txt")).unwrap();
        s.command(Cmd::Verify, w, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        let report = &s.verification.as_ref().unwrap().result;
        assert_eq!((report.matched, report.changed, report.missing), (0, 1, 1));
        assert_eq!(s.index.verified.len(), 2);
        assert!(matches!(s.dialog, Some(Dialog::Verification)));
    });
    if cfg!(debug_assertions) {
        let bounds = cx.debug_bounds("copy-report").unwrap();
        cx.simulate_click(bounds.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        let report = cx.read_from_clipboard().unwrap().text().unwrap();
        assert!(report.contains("Checksum changed\talpha.txt"));
        assert!(report.contains("Missing\tfirst.txt"));
    }
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn remount_refreshes_once_and_refuses_an_imposter_at_the_same_path(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    let root = home.0.join("source").canonicalize().unwrap();
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Refresh, w, cx);
        if let Some(Dialog::Configure(_, ref mut o)) = s.dialog {
            o.auto_refresh = true;
        }
        s.command(Cmd::Scan, w, cx);
    });
    cx.run_until_parked();
    let revision = || {
        rusqlite::Connection::open(home.0.join("db/catalog.sqlite3"))
            .unwrap()
            .query_row("SELECT revision FROM catalogs", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let rev = view.read_with(cx, |s, _| {
        let source = s.source().unwrap();
        assert!(source.can_auto_refresh());
        revision()
    });
    let saved = home.0.join("original");
    fs::rename(&root, &saved).unwrap();
    fs::create_dir(&root).unwrap();
    fs::write(root.join("alpha.txt"), b"one").unwrap();
    let changes = [(root.clone(), false), (root.clone(), true)];
    view.update_in(cx, |s, _, cx| s.volume_changes(&changes, cx));
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert!(s.index.online.is_empty());
        assert_eq!(revision(), rev);
        assert_eq!(s.results.len(), 2);
    });
    fs::remove_file(root.join("alpha.txt")).unwrap();
    fs::remove_dir(&root).unwrap();
    fs::rename(&saved, &root).unwrap();
    fs::write(root.join("new.txt"), b"three").unwrap();
    view.update_in(cx, |s, _, cx| s.volume_changes(&changes, cx));
    cx.run_until_parked();
    view.update_in(cx, |s, _, cx| s.check_sources(cx));
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert_eq!(revision(), rev + 1);
        assert_eq!(s.results.len(), 3);
        assert!(s.pending_mounts.is_empty());
    });
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn preview_drag_and_finder_tags_use_verified_originals(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    let original = home.0.join("source/alpha.txt").canonicalize().unwrap();
    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    let (preview, keys) = cx.previewed_file().unwrap();
    assert_eq!(preview, original);
    assert!(!keys.is_empty());
    view.update_in(cx, |s, w, cx| {
        s.select_all();
        let first = s.index.items[s.results[0]].id;
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let drag = s.drag_selection(0, first).unwrap();
        assert!(s.drag_selection(0, first + 1).is_none());
        s.command(Cmd::ClearSelection, w, cx);
        let ids = drag.ids(&cancel).unwrap();
        assert_eq!(ids.len(), 2);
        let paths = s.lib.checked_drag_paths(&ids, &cancel).unwrap();
        assert_eq!(paths.len(), 2);
        assert!(paths.contains(&(original.clone(), false)));
        s.command(Cmd::FinderTags, w, cx);
    });
    cx.run_until_parked();
    cx.simulate_input("Field review");
    view.update_in(cx, |s, w, cx| {
        let Some(Dialog::FinderTags(_, ref mut color, _)) = s.dialog else {
            panic!("No Finder editor")
        };
        *color = 4;
        s.command(Cmd::SaveFinderTags, w, cx);
    });
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| {
        s.command(
            Cmd::Search("finder:\"Field review\" label:blue".into()),
            w,
            cx,
        );
        assert_eq!(s.results.len(), 1, "{:?}", s.notice);
        assert_eq!(fs::read(&original).unwrap(), b"one");
    });
    fs::rename(home.0.join("source"), home.0.join("unmounted")).unwrap();
    view.update_in(cx, |s, _, cx| s.check_sources(cx));
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        let drag = s.drag_selection(0, s.index.items[s.results[0]].id).unwrap();
        assert!(
            drag.ids(&std::sync::atomic::AtomicBool::new(false))
                .is_err()
        );
        assert_eq!(s.results.len(), 1);
    });
}

#[gpui::test]
fn metadata_editor_groups_an_existing_or_expression(cx: &mut TestAppContext) {
    let (_home, view, cx) = workspace(cx);
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Search("alpha OR first".into()), w, cx);
        s.command(Cmd::Metadata, w, cx);
    });
    cx.simulate_input("Test camera");
    cx.simulate_keystrokes("enter");
    view.read_with(cx, |s, _| {
        assert_eq!(s.loc.search, r#"(alpha OR first) camera:"Test camera""#);
        assert!(s.results.is_empty());
    });
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn finder_changes_during_editing_are_preserved(cx: &mut TestAppContext) {
    use opennf::platform;
    let (home, view, cx) = workspace(cx);
    let file = home.0.join("source/alpha.txt");
    view.update_in(cx, |s, w, cx| s.command(Cmd::FinderTags, w, cx));
    cx.run_until_parked();
    cx.simulate_input("Stale edit");
    let saved =
        platform::set_finder_tags(&fs::File::open(&file).unwrap(), "Fresh edit", 2).unwrap();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(platform::finder_tags(&file).unwrap(), saved);
    view.read_with(cx, |s, _| {
        assert!(s.progress.is_none());
        assert!(
            s.notice
                .as_ref()
                .is_some_and(|message| message.contains("changed during editing"))
        );
    });
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn quick_look_uses_cached_image_offline(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    let root = home.0.join("source");
    fs::write(root.join("test.ppm"), b"P6\n1 1\n255\n\xff\x80\x42").unwrap();
    view.update_in(cx, |s, w, cx| s.command(Cmd::RefreshAll, w, cx));
    cx.run_until_parked();
    fs::rename(&root, home.0.join("disconnected")).unwrap();
    view.update_in(cx, |s, _, cx| s.check_sources(cx));
    cx.run_until_parked();
    let cached = view.update_in(cx, |s, w, cx| {
        assert!(s.index.online.is_empty());
        s.command(Cmd::Search("ext:ppm".into()), w, cx);
        s.current().unwrap().thumbnail.clone().unwrap()
    });
    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    assert_eq!(cx.previewed_file().unwrap().0, cached);
}

#[gpui::test]
fn refresh_follows_folder_renames_and_never_widens_an_active_search(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    let root = home.0.join("source");
    fs::create_dir(root.join("A")).unwrap();
    fs::write(root.join("A/inside.txt"), b"in scope").unwrap();
    view.update_in(cx, |s, w, cx| s.command(Cmd::RefreshAll, w, cx));
    cx.run_until_parked();
    view.update_in(cx, |s, _, cx| {
        s.go(
            super::Location {
                scope: Scope::Folder(1, "A".into()),
                search: "ext:txt".into(),
                recursive: true,
            },
            cx,
        );
        assert_eq!(s.results.len(), 1);
    });
    fs::rename(root.join("A"), root.join("B")).unwrap();
    view.update_in(cx, |s, w, cx| s.command(Cmd::RefreshAll, w, cx));
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert_eq!(s.loc.scope, Scope::Folder(1, "B".into()));
        assert_eq!(s.results.len(), 1);
    });
    fs::remove_dir_all(root.join("B")).unwrap();
    view.update_in(cx, |s, w, cx| s.command(Cmd::RefreshAll, w, cx));
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert_eq!(s.loc.scope, Scope::Folder(1, "B".into()));
        assert!(s.results.is_empty());
        assert_eq!(s.loc.search, "ext:txt");
    });
}

#[gpui::test]
fn partial_saved_scope_counts_only_live_catalogs_and_keeps_the_bookmark(cx: &mut TestAppContext) {
    let (_home, view, cx) = workspace(cx);
    view.update_in(cx, |s, w, cx| {
        let name = s.index.sources[0].name.clone();
        let location = super::Location {
            scope: Scope::Catalogs(vec![1, 8, 9]),
            search: "alpha".into(),
            recursive: false,
        };
        s.prefs.saved.push(searches::Saved {
            name: "Saved drives".into(),
            id: 45,
            location: location.clone(),
        });
        s.command(Cmd::Searches(searches::Action::Recall(45)), w, cx);
        assert_eq!(s.scope_title(&s.loc.scope), name);
        assert_eq!(s.results.len(), 1);
        assert_eq!(s.prefs.saved_here(&s.loc).unwrap().id, 45);
        assert_eq!(s.loc.scope, location.scope);
        assert!(s.notice.as_ref().unwrap().contains("removed"));
        s.prefs.saved[0].location.scope = Scope::Tag("No longer used".into());
        s.command(Cmd::Searches(searches::Action::Recall(45)), w, cx);
        assert!(s.notice.as_ref().unwrap().contains("missing"));
        assert_eq!(s.loc.scope, location.scope);
    });
}

#[gpui::test]
fn old_bookmarks_migrate_once_and_removed_scopes_do_not_become_global(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    let dir = home.0.join("db");
    let conn = rusqlite::Connection::open(dir.join("preferences.sqlite3")).unwrap();
    conn.execute("INSERT INTO searches(query) VALUES('tag:ToDo')", [])
        .unwrap();
    for _ in 0..2 {
        let prefs = Settings::open(&dir).unwrap();
        assert_eq!(prefs.saved.len(), 1);
        assert_eq!(prefs.saved[0].name, "tag:ToDo");
        assert_eq!(prefs.saved[0].location.scope, Scope::All);
        assert_eq!(prefs.saved[0].location.search, "tag:ToDo");
    }
    view.update_in(cx, |s, w, cx| {
        s.go(
            super::Location {
                scope: Scope::Catalogs(vec![1]),
                search: "alpha".into(),
                recursive: false,
            },
            cx,
        );
        s.command(Cmd::Bookmark, w, cx);
    });
    cx.simulate_input("Only this drive");
    cx.simulate_keystrokes("enter");
    let saved = view.update_in(cx, |s, _, cx| {
        let id = s
            .prefs
            .saved
            .iter()
            .find(|q| q.name == "Only this drive")
            .unwrap()
            .id;
        s.remove(1, cx);
        id
    });
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Searches(searches::Action::Recall(saved)), w, cx);
        assert!(s.loc.search.is_empty());
        assert!(s.notice.as_ref().unwrap().contains("missing"));
    });
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn deliberate_reconnect_waits_for_manual_refresh(cx: &mut TestAppContext) {
    let (home, view, cx) = workspace(cx);
    view.update_in(cx, |s, w, cx| {
        s.command(Cmd::Refresh, w, cx);
        let Some(Dialog::Configure(_, ref mut opts)) = s.dialog else {
            panic!("Missing options")
        };
        opts.auto_refresh = true;
        s.command(Cmd::Scan, w, cx);
    });
    cx.run_until_parked();
    let dest = home.0.join("moved");
    fs::rename(home.0.join("source"), &dest).unwrap();
    fs::write(dest.join("changed.txt"), b"changed").unwrap();
    view.update_in(cx, |s, _, cx| s.check_sources(cx));
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| {
        assert!(s.index.online.is_empty());
        s.command(Cmd::RelinkCatalog, w, cx)
    });
    cx.simulate_path_prompt_response(|_| Some(vec![dest]));
    cx.run_until_parked();
    view.update_in(cx, |s, w, cx| s.command(Cmd::ApplyRelink, w, cx));
    cx.run_until_parked();
    view.read_with(cx, |s, _| {
        assert!(s.index.online.contains(&1));
        assert_eq!(s.results.len(), 2);
        assert!(s.pending_mounts.is_empty());
    });
}
