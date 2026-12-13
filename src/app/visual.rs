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
        cx.update_window(handle.into(), |_, w, cx| {
            w.simulate_next_frame(cx);
            w.draw(cx).clear(cx)
        })?;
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
            "catalog" => {
                if let Some(c) = s.index.sources.first() {
                    s.command(Cmd::Scope(Scope::Folder(c.id, PathBuf::new())), w, cx);
                    s.command(Cmd::CatalogInfo, w, cx);
                }
            }
            "filter" => s.command(Cmd::Show(Dialog::Filter), w, cx),
            "settings" => s.command(Cmd::Settings, w, cx),
            "browsing" => s.command(
                Cmd::Show(Dialog::Settings(settings::Section::Browsing)),
                w,
                cx,
            ),
            "scanning" => s.command(
                Cmd::Show(Dialog::Settings(settings::Section::Scanning)),
                w,
                cx,
            ),
            "more" => s.command(Cmd::Show(Dialog::More), w, cx),
            "about" => s.command(Cmd::Show(Dialog::About), w, cx),
            "actions" => s.command(Cmd::Show(Dialog::Actions), w, cx),
            "collection" => s.command(Cmd::Organize, w, cx),
            "context" => s.command(Cmd::Show(Dialog::Context(point(px(400.), px(247.)))), w, cx),
            "help" => s.command(Cmd::Show(Dialog::Help), w, cx),
            "edit" => s.command(Cmd::Edit, w, cx),
            "scan" => s.configure(vec!["Example".into()], cx),
            "sort" => s.command(Cmd::Show(Dialog::Sort), w, cx),
            _ => {}
        })?;
    }
    for _ in 0..24 {
        frame(&mut cx)?;
    }
    if let Ok(value) = std::env::var("OPENNF_SCROLL_FRAMES") {
        let frames = value.parse::<usize>()?.clamp(1, 100_000);
        measure_scroll(&mut cx, handle, frames, dimension("OPENNF_SCROLL_PX", 40.))?;
    }
    let pixels = cx.capture_screenshot(handle.into())?;
    pixels.save(output)?;
    Ok(())
}

/// Time real GPUI input, layout, paint, and texture admission.
/// The test executor drains background tasks *between* frames. OS scheduling,
/// compositing and physical refresh timing are outside this measurement.
fn measure_scroll(
    cx: &mut VisualTestAppContext,
    handle: WindowHandle<Workspace>,
    frames: usize,
    delta: f32,
) -> anyhow::Result<()> {
    use std::time::Instant;
    let mut timings = Vec::with_capacity(frames);
    let (mode, count, scroll) =
        handle.update(cx, |s, _, _| (s.mode, s.results.len(), s.viewport()))?;
    cx.update_window(handle.into(), |_, w, _| {
        let viewport = w.viewport_size();
        println!(
            "Viewport {} × {} logical pixels, scale {}",
            f32::from(viewport.width),
            f32::from(viewport.height),
            w.scale_factor()
        );
    })?;
    let mut moved = 0;
    let mut previous = scroll.offset();
    for _ in 0..frames {
        let start = Instant::now();
        cx.update_window(handle.into(), |_, w, cx| {
            w.simulate_next_frame(cx);
            let bounds = scroll.bounds();
            let event = ScrollEvent {
                position: bounds.center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(-delta))),
                ..Default::default()
            };
            w.dispatch_event(event.to_platform_input(), cx);
            w.draw(cx).clear(cx);
        })?;
        timings.push(start.elapsed().as_secs_f64() * 1000.);
        let now = scroll.offset();
        moved += usize::from(now != previous);
        previous = now;
        cx.run_until_parked();
    }
    anyhow::ensure!(
        moved == frames,
        "Only {moved} of {frames} frames scrolled. Use more files or a smaller delta."
    );
    timings.sort_by(f64::total_cmp);
    let p = |percent: usize| timings[(frames * percent).div_ceil(100) - 1];
    let over = |hz: f64| timings.iter().filter(|&&ms| ms > 1000. / hz).count();
    println!(
        "{mode:?} {count} items, {frames} frames at {delta}px: median {:.3} ms, p95 {:.3}, p99 {:.3}, max {:.3}, over 144 Hz budget {}, over 60 Hz budget {}",
        p(50),
        p(95),
        p(99),
        p(100),
        over(144.),
        over(60.)
    );
    Ok(())
}
