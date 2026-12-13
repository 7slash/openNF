#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod input;
mod style;
use app::Workspace;
use gpui::{prelude::*, *};
use opennf::engine::Library;
use std::{env, path::PathBuf};

fn data_path() -> anyhow::Result<PathBuf> {
    if let Some(path) = env::var_os("OPENNF_DATA_DIR").filter(|p| !p.is_empty()) {
        return Ok(path.into());
    }
    #[cfg(target_os = "windows")]
    let dir = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let dir = env::home_dir().map(|p| p.join("Library/Application Support"));
    #[cfg(target_os = "linux")]
    let dir = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::home_dir().map(|p| p.join(".local/share")));
    Ok(dir
        .ok_or_else(|| anyhow::anyhow!("Set OPENNF_DATA_DIR to a writable library directory"))?
        .join("openNF"))
}

actions!(opennf, [Quit, CloseWindow, AddCatalog, Find]);
fn bindings(cx: &mut App) {
    input::bind(cx);
    let mac = cfg!(target_os = "macos");
    cx.bind_keys([
        KeyBinding::new(if mac { "cmd-q" } else { "ctrl-q" }, Quit, None),
        KeyBinding::new(if mac { "cmd-w" } else { "ctrl-w" }, CloseWindow, None),
        KeyBinding::new(if mac { "cmd-o" } else { "ctrl-o" }, AddCatalog, None),
        KeyBinding::new(if mac { "cmd-f" } else { "ctrl-f" }, Find, None),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.set_menus([
        Menu::new("openNF").items([MenuItem::action("Quit openNF", Quit)]),
        Menu::new("File").items([
            MenuItem::action("Add Catalog…", AddCatalog),
            MenuItem::action("Search", Find),
            MenuItem::separator(),
            MenuItem::action("Close Window", CloseWindow),
        ]),
    ]);
}
fn main() -> anyhow::Result<()> {
    let dir = data_path()?;
    let lib = Library::open(&dir)?;
    let prefs = app::Settings::open(&dir)?;
    #[cfg(all(feature = "visual-test", target_os = "macos"))]
    if let Some(out) = env::var_os("OPENNF_RENDER") {
        return app::render_test(lib, prefs, PathBuf::from(out));
    }
    gpui_platform::application()
        .with_assets(style::Assets)
        .run(move |cx| {
            bindings(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    app_owns_titlebar_drag: cfg!(target_os = "macos"),
                    window_decorations: Some(WindowDecorations::Server),
                    titlebar: Some(TitlebarOptions {
                        title: Some("openNF".into()),
                        appears_transparent: cfg!(target_os = "macos"),
                        traffic_light_position: Some(point(px(17.), px(19.))),
                    }),
                    window_min_size: Some(size(px(870.), px(560.))),
                    app_id: Some("local.opennf.desktop".to_string()),
                    ..Default::default()
                },
                move |window, cx| cx.new(|cx| Workspace::new(lib, prefs, window, cx)),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    Ok(())
}
