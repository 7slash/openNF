// Compiled into a temporary copy of the app by scroll-window.py.
fn main() -> anyhow::Result<()> {
    use std::time::{Duration, Instant};
    let dir = data_path()?;
    let lib = Library::open(&dir)?;
    let prefs = app::Settings::open(&dir)?;
    let source: u32 = env::var("PROBE_SOURCE")?.parse()?;
    let slow = env::var_os("PROBE_SLOW_DISPLAY").is_some();
    let exponential = env::var_os("PROBE_EXPONENTIAL").is_some();
    gpui_platform::application()
        .with_assets(style::Assets)
        .run(move |cx| {
            bindings(cx);
            let mut displays = cx.displays();
            displays.sort_by_key(|d| d.refresh_interval().unwrap_or(Duration::MAX));
            let display = if slow {
                displays.last()
            } else {
                displays.first()
            }
            .unwrap();
            let area = display.bounds().size;
            let bounds = Bounds::new(
                point(
                    ((area.width - px(1280.)) / 2.).floor(),
                    ((area.height - px(800.)) / 2.).floor(),
                ),
                size(px(1280.), px(800.)),
            );
            let window = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    display_id: Some(display.id()),
                    app_owns_titlebar_drag: true,
                    window_decorations: Some(WindowDecorations::Server),
                    titlebar: Some(TitlebarOptions {
                        title: Some("openNF · Scroll measurement".into()),
                        appears_transparent: true,
                        traffic_light_position: Some(point(px(17.), px(19.))),
                    }),
                    inactive_frame_interval: None,
                    low_power_frame_interval: None,
                    ..Default::default()
                },
                move |w, cx| cx.new(|cx| Workspace::new(lib, prefs, w, cx)),
            );
            cx.spawn(async move |cx| {
                let handle = window.await.unwrap();
                cx.update(|cx| cx.activate(true));
                cx.background_executor()
                    .timer(Duration::from_millis(650))
                    .await;
                let scroll = handle
                    .update(cx, |s, w, cx| {
                        eprintln!(
                            "WINDOW {} {} {} {} {} {:?}",
                            w.refresh_interval(cx).unwrap().as_nanos(),
                            w.scale_factor(),
                            w.is_window_active(),
                            f32::from(w.bounds().size.width),
                            f32::from(w.bounds().size.height),
                            w.display(cx).map(|d| d.id())
                        );
                        s.viewport()
                    })
                    .unwrap();
                let start = Instant::now();
                let mut previous = 0.;
                let seconds = if exponential { 4 } else { 2 };
                for n in 0..=source * seconds {
                    let t = n as f64 / source as f64;
                    let at = start + Duration::from_secs_f64(t);
                    cx.background_executor()
                        .timer(at.saturating_duration_since(Instant::now()))
                        .await;
                    cx.update_window(handle.into(), |_, w, cx| {
                        let mut send = |dy: f32, phase| {
                            w.dispatch_event(
                                ScrollEvent {
                                    position: scroll.bounds().center(),
                                    delta: ScrollDelta::Pixels(point(px(0.), px(-dy))),
                                    touch_phase: phase,
                                    ..Default::default()
                                }
                                .to_platform_input(),
                                cx,
                            );
                        };
                        // Integrate a cosine ramp, constant speed through lift,
                        // then either linear braking or a long exponential tail.
                        let u = t - 1.;
                        let distance = 4800.
                            * if t < 0.25 {
                                let a = 4. * std::f64::consts::PI;
                                (t - (a * t).sin() / a) / 2.
                            } else if t <= 1. {
                                t - 0.125
                            } else if exponential {
                                0.875 + (1. - (-4. * u).exp()) / 4.
                            } else {
                                0.875 + u * (1. - u / 2.)
                            };
                        let distance = distance.round();
                        eprintln!(
                            "INPUT {t:.6} {:.6} {distance}",
                            start.elapsed().as_secs_f64()
                        );
                        if n == 0 {
                            send(0., TouchPhase::Started);
                        }
                        if distance != previous {
                            send((distance - previous) as f32, TouchPhase::Moved);
                        }
                        if n == source {
                            send(0., TouchPhase::Ended);
                        }
                        previous = distance;
                    })
                    .unwrap();
                }
                cx.background_executor()
                    .timer(Duration::from_millis(450))
                    .await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    Ok(())
}
