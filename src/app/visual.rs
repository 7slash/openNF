use super::*;
// Native Metal rendering in a GPUI offscreen test window. Never activates the app.
pub fn render_test(lib: Library, prefs: Settings, output: PathBuf) -> anyhow::Result<()> {
    let mut cx = VisualTestAppContext::with_asset_source(
        gpui_platform::current_platform(false),
        Arc::new(Assets),
    );
    cx.update(crate::bindings);
    let dimension = |var: &str, fallback: f32| {
        std::env::var(var)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(fallback)
    };
    let size = size(
        px(dimension("OPENNF_WIDTH", 1280.)),
        px(dimension("OPENNF_HEIGHT", 800.)),
    );
    let handle = cx.open_offscreen_window(size, move |w, cx| {
        cx.new(|cx| Workspace::new(lib, prefs, w, cx))
    })?;
    let frame = |cx: &mut VisualTestAppContext| -> anyhow::Result<()> {
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
        Ok(())
    };
    frame(&mut cx)?;
    if let Ok(folder) = std::env::var("OPENNF_TEST_FOLDER") {
        handle.update(&mut cx, |s, _, cx| {
            s.scan(vec![folder.into()], ScanOptions::default(), cx)
        })?;
        frame(&mut cx)?;
        cx.advance_clock(Duration::from_secs(7));
    }
    if let Ok(keys) = std::env::var("OPENNF_KEYS") {
        cx.simulate_keystrokes(handle.into(), &keys);
    }
    if let Ok(q) = std::env::var("OPENNF_QUERY") {
        cx.simulate_keystrokes(handle.into(), "cmd-f");
        cx.simulate_input(handle.into(), &q);
    }
    if let Ok(menu) = std::env::var("OPENNF_DIALOG") {
        handle.update(&mut cx, |s, w, cx| match menu.as_str() {
            "help" => s.command(Cmd::Show(Dialog::Help), w, cx),
            "edit" => s.command(Cmd::Edit, w, cx),
            "scan" => s.configure(vec!["Example".into()], cx),
            "sort" => s.command(Cmd::Show(Dialog::Sort), w, cx),
            _ => {}
        })?;
    }
    for _ in 0..3 {
        frame(&mut cx)?;
    }
    let pixels = cx.capture_screenshot(handle.into())?;
    pixels.save(output)?;
    Ok(())
}
