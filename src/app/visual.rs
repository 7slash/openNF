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
            // Render the image-only layout without moving the offscreen
            // Metal window onto a real display.
            "fullscreen-gallery" => {
                s.presentation = Some(Default::default());
                cx.notify();
            }
            "finder" => s.command(Cmd::FinderTags, w, cx),
            "report" => {
                if let Some(c) = s.index.sources.first() {
                    s.command(Cmd::Scope(Scope::Folder(c.id, PathBuf::new())), w, cx);
                    s.command(Cmd::Verify, w, cx);
                }
            }
            "catalog" => {
                if let Some(c) = s.index.sources.first() {
                    s.command(Cmd::Scope(Scope::Folder(c.id, PathBuf::new())), w, cx);
                    s.command(Cmd::CatalogInfo, w, cx);
                }
            }
            "card" => {
                if let Some(c) = s.index.sources.first() {
                    s.command(Cmd::Scope(Scope::Folder(c.id, PathBuf::new())), w, cx);
                    s.command(Cmd::Library(library::Action::Card), w, cx);
                }
            }
            "scope" => s.command(Cmd::Searches(searches::Action::Choose), w, cx),
            "save" => s.command(Cmd::Bookmark, w, cx),
            "folder" => s.command(Cmd::Library(library::Action::New(String::new())), w, cx),
            "verified" => s.command(Cmd::Scope(Scope::VerifiedCopies), w, cx),
            "columns" => {
                s.command(Cmd::Mode(Mode::List), w, cx);
                s.list.choosing = true;
                cx.notify();
            }
            "metadata" => s.command(Cmd::Metadata, w, cx),
            "folder-more" => {
                if let Some(c) = s.index.sources.first() {
                    s.command(Cmd::Scope(Scope::Folder(c.id, PathBuf::new())), w, cx);
                    s.command(Cmd::Show(Dialog::More), w, cx);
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
    if std::env::var_os("OPENNF_SCROLL_COAST").is_some() {
        // Each rate visits a new stretch. Revisit the first stretch to
        // measure cache reuse, then approach a new set of rows from below.
        for (hz, start, direction, pass) in [
            (60, 1800., 1., "first"),
            (120, 2600., 1., "first"),
            (144, 3400., 1., "first"),
            (0, 4200., 1., "first"),
            (60, 1800., 1., "repeat"),
            (120, 6400., -1., "backward"),
        ] {
            handle.update(&mut cx, |s, _, cx| {
                let offset = if s.mode == Mode::Gallery {
                    point(px(-start), px(0.))
                } else {
                    point(px(0.), px(-start))
                };
                s.set_viewport(offset);
                cx.notify();
            })?;
            for _ in 0..12 {
                frame(&mut cx)?;
            }
            measure_coast(&mut cx, handle, hz, direction, pass)?;
        }
        return Ok(());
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
    let (mode, count, scroll, cache) = handle.update(cx, |s, _, _| {
        (s.mode, s.results.len(), s.viewport(), s.cache.clone())
    })?;
    let (misses, blurred, decodes) = cache.read_with(cx, |c, _| c.stats());
    cx.update_window(handle.into(), |_, w, _| {
        let viewport = w.viewport_size();
        println!(
            "Viewport {} × {} logical pixels, scale {}",
            f32::from(viewport.width),
            f32::from(viewport.height),
            w.scale_factor()
        );
    })?;
    let mut work = Duration::ZERO;
    let mut moved = 0;
    let mut previous = scroll.offset();
    for i in 0..frames {
        let start = Instant::now();
        cx.update_window(handle.into(), |_, w, cx| {
            w.simulate_next_frame(cx);
            let bounds = scroll.bounds();
            let event = ScrollEvent {
                position: bounds.center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(-delta))),
                touch_phase: if i == 0 {
                    TouchPhase::Started
                } else {
                    TouchPhase::Moved
                },
                ..Default::default()
            };
            w.dispatch_event(event.to_platform_input(), cx);
            w.draw(cx).clear(cx);
        })?;
        timings.push(start.elapsed().as_secs_f64() * 1000.);
        let now = scroll.offset();
        moved += usize::from(now != previous);
        previous = now;
        let begin = Instant::now();
        cx.run_until_parked();
        work += begin.elapsed();
    }
    println!("Background task drain: {work:.2?}");
    anyhow::ensure!(
        moved == frames,
        "Only {moved} of {frames} frames scrolled. Use more files or a smaller delta."
    );
    let (after, previews, started) = cache.read_with(cx, |c, _| c.stats());
    println!(
        "{} placeholder paints, {} blurred previews, {} decodes",
        after - misses,
        previews - blurred,
        started - decodes
    );
    anyhow::ensure!(after == misses, "Missing image content during scrolling");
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

/// Replay a one-second deceleration with a 60 Hz source that occasionally
/// batches two samples. Measure velocity as well as repeated pixel positions.
/// A variable schedule changes refresh intervals within the same gesture.
fn measure_coast(
    cx: &mut VisualTestAppContext,
    handle: WindowHandle<Workspace>,
    hz: u32,
    direction: f32,
    pass: &str,
) -> anyhow::Result<()> {
    let (mode, scroll, cache) =
        handle.update(cx, |s, _, _| (s.mode, s.viewport(), s.cache.clone()))?;
    let axis = |p: Point<Pixels>| if mode == Mode::Gallery { p.x } else { p.y };
    let start = axis(scroll.offset());
    let mut previous = start;
    let mut delivered = 0.;
    let mut stalled = 0;
    let mut measured = 0;
    let mut reverse = 0;
    let distance = |t: f64| 600. * t * (2. - t);
    let mut worst = Duration::ZERO;
    let mut previous_rate = None;
    let mut speedup = 0.0f64;
    let mut slowdown = 0.0f64;
    let (misses, blurred, decodes) = cache.read_with(cx, |c, _| c.stats());
    let mut time = 0.;
    let mut first = true;
    while time <= 1.15 {
        let rate = match hz {
            0 if time < 0.25 => 120,
            0 if time < 0.50 => 80,
            0 if time < 0.75 => 60,
            0 => 120,
            rate => rate,
        };
        let dt = 1. / rate as f64;
        if !first {
            time += dt;
        }
        first = false;
        cx.advance_clock(Duration::from_secs_f64(dt));
        let begin = std::time::Instant::now();
        cx.update_window(handle.into(), |_, w, cx| {
            let mut send = |touch_phase, delta| {
                w.dispatch_event(
                    ScrollEvent {
                        position: scroll.bounds().center(),
                        delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
                        touch_phase,
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            };
            if time == 0. {
                send(TouchPhase::Started, 0.);
                send(TouchPhase::Ended, 0.);
            } else {
                let mut sample = ((time * 60. + 1e-7) as u32).min(60);
                if sample % 7 == 3 {
                    sample -= 1;
                }
                let total = distance(sample as f64 / 60.).round() as f32;
                if total != delivered {
                    send(TouchPhase::Moved, (delivered - total) * direction);
                    delivered = total;
                }
            }
            w.simulate_next_frame(cx);
            w.draw(cx).clear(cx);
            let shown = axis(scroll.offset());
            let velocity = (previous - shown).to_f64() * direction as f64 / dt;
            if delivered > 0. && time <= 1.00001 {
                if (distance(time) - distance(time - dt)) * w.scale_factor() as f64 >= 1. {
                    measured += 1;
                    stalled += usize::from(w.pixel_snap(shown) == w.pixel_snap(previous));
                }
                // A decelerating fling should not suddenly regain speed.
                if let Some(last) = previous_rate
                    && time >= 0.10
                {
                    speedup = speedup.max(velocity - last);
                    slowdown = slowdown.max(last - velocity);
                }
                previous_rate = Some(velocity);
            }
            reverse += usize::from(velocity < 0.);
            previous = shown;
        })?;
        worst = worst.max(begin.elapsed());
        cx.run_until_parked();
    }
    let (after, previews, started) = cache.read_with(cx, |c, _| c.stats());
    let travel = f32::from(start - axis(scroll.offset())) * direction;
    let label = if hz == 0 {
        "variable".into()
    } else {
        format!("{hz} Hz")
    };
    println!(
        "{mode:?} coast {label} {pass}: {stalled}/{measured} stationary ticks, {reverse} reversals, {travel:.2} px, max speed increase {speedup:.1} px/s, max drop {slowdown:.1} px/s, {} placeholder paints, {} blurred previews, {} decodes, slowest draw {worst:.2?}",
        after - misses,
        previews - blurred,
        started - decodes
    );
    anyhow::ensure!(
        (travel - delivered).abs() < 0.02 && reverse == 0,
        "Unexpected coast distance or direction"
    );
    anyhow::ensure!(
        stalled <= 2,
        "Too many repeated positions during deceleration"
    );
    // The ideal 1,200 px/s fling loses at most 20 px/s per display
    // tick. Allow for uneven delivery while rejecting abrupt jumps.
    anyhow::ensure!(
        speedup < 120. && slowdown < 160.,
        "Uneven deceleration (+{speedup:.1}, -{slowdown:.1} px/s)"
    );
    Ok(())
}
