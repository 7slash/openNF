//! Desktop integrations. Keep filesystem I/O out of the interactive drag path.
use gpui::{
    App, AppContext, Context, ExternalDragPayload, FileDragPaths, IntoElement, ParentElement,
    Priority, Render, StatefulInteractiveElement, Styled, Task, Window, div, px, rgb,
};
#[cfg(not(target_os = "macos"))]
use std::path::Path;
use std::{
    cell::RefCell,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub(crate) use macos::finder_comment;
#[cfg(target_os = "macos")]
pub(crate) use macos::{
    ImageSource, content_type, decode_jpeg, decode_original, encode_rgb, image_thumbnail,
    jpeg_thumbnail, quick_look, svg_thumbnail, text_thumbnail, thumbnail,
};
#[cfg(target_os = "macos")]
pub use macos::{finder_tags, open_with, set_finder_tags, watch_volumes};

#[cfg(not(target_os = "macos"))]
pub fn finder_tags(_: &Path) -> anyhow::Result<(String, u8)> {
    anyhow::bail!("Finder tags require macOS.")
}

#[cfg(not(target_os = "macos"))]
pub fn set_finder_tags(_: &std::fs::File, _: &str, _: u8) -> anyhow::Result<(String, u8)> {
    anyhow::bail!("Finder tags require macOS.")
}

#[cfg(not(target_os = "macos"))]
pub async fn open_with(_: &Path) -> anyhow::Result<bool> {
    anyhow::bail!("The application picker requires macOS.")
}

// This must be distinct from ExternalPaths. GPUI restores the original drag
// type on reentry, so a drop back into our window won't add a new catalog.
pub struct FileDrag<T> {
    local: RefCell<Option<T>>,
    pending: RefCell<Option<PendingDrag>>,
}

impl<T> FileDrag<T> {
    /// Consume an in-app drop independently of the originals' availability.
    pub fn take_local(&self) -> Option<T> {
        self.pending.take();
        self.local.take()
    }
}

struct PendingDrag {
    job: Task<anyhow::Result<FileDragPaths>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for PendingDrag {
    fn drop(&mut self) {
        // Dropping a Task alone cannot interrupt an in-progress synchronous
        // filesystem loop, e.g. when a large drag ends inside our window.
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl PendingDrag {
    fn resolve(mut self, cx: &App) -> anyhow::Result<ExternalDragPayload> {
        // GPUI requests the payload only once, on the first move outside the
        // window. That move can also be the one that started the drag. Allow
        // up to one 120 Hz frame for the worker, never do file I/O here.
        let paths = cx
            .foreground_executor()
            .block_with_timeout(Duration::from_millis(8), &mut self.job)
            .map_err(|_| {
                anyhow::anyhow!(
                    "Could not verify originals in time. Drag more slowly or select fewer items."
                )
            })??;
        anyhow::ensure!(!paths.entries().is_empty(), "No originals selected.");
        Ok(ExternalDragPayload::Files(paths))
    }
}

struct DragLabel(String);
impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(5.))
            .bg(rgb(0x343844))
            .text_color(rgb(0xffffff))
            .text_size(px(12.))
            .child(self.0.clone())
    }
}

/// Snapshot the selection when the drag begins. Run original verification on
/// a worker while the user moves toward the edge of the window.
pub fn drag_files<E: StatefulInteractiveElement, F>(
    element: E,
    prepare: impl Fn(&App) -> Option<(String, F)> + 'static,
    report: impl Fn(String, &mut App) + 'static,
) -> E
where
    F: FnOnce(&AtomicBool) -> anyhow::Result<Vec<(PathBuf, bool)>> + Send + 'static,
{
    drag_items(
        element,
        move |cx| {
            let (label, verify) = prepare(cx)?;
            Some((label, (), Some(verify)))
        },
        report,
    )
}

/// One gesture can carry a catalog snapshot inside the app and optionally
/// offer verified originals to other apps. Capture both at drag start.
pub fn drag_items<E: StatefulInteractiveElement, T: 'static, F>(
    element: E,
    prepare: impl Fn(&App) -> Option<(String, T, Option<F>)> + 'static,
    report: impl Fn(String, &mut App) + 'static,
) -> E
where
    F: FnOnce(&AtomicBool) -> anyhow::Result<Vec<(PathBuf, bool)>> + Send + 'static,
{
    let drag = FileDrag {
        local: RefCell::new(None),
        pending: RefCell::new(None),
    };
    element
        .on_drag(drag, move |drag, _, _, cx| {
            // A cancelled gesture can leave the source element alive.
            drag.take_local();
            let Some((label, local, verify)) = prepare(cx) else {
                return cx.new(|_| DragLabel("Unavailable".into()));
            };
            drag.local.replace(Some(local));
            if let Some(verify) = verify {
                let cancel = Arc::new(AtomicBool::new(false));
                let cancelled = cancel.clone();
                let job = cx
                    .background_executor()
                    .spawn_with_priority(Priority::High, async move {
                        verify(&cancelled).map(FileDragPaths::new)
                    });
                drag.pending.replace(Some(PendingDrag { job, cancel }));
            }
            cx.new(|_| DragLabel(label))
        })
        .external_drag_payload(move |drag: &FileDrag<T>, _, cx| {
            let result = drag
                .pending
                .take()
                .ok_or_else(|| anyhow::anyhow!("Select online originals and try again."))
                .and_then(|pending| pending.resolve(cx));
            match result {
                Ok(payload) => Some(payload),
                Err(error) => {
                    report(format!("Cannot drag files. {error:#}"), cx);
                    None
                }
            }
        })
}

#[cfg(not(target_os = "macos"))]
pub fn watch_volumes() -> std::sync::mpsc::Receiver<(PathBuf, bool)> {
    std::sync::mpsc::channel().1
}

#[cfg(all(test, feature = "visual-test"))]
mod tests {
    use super::*;
    use gpui::{ExternalPaths, InteractiveElement, Modifiers, MouseButton, TestAppContext, point};
    use std::{cell::Cell, rc::Rc};

    #[derive(Clone, Default)]
    struct Draggable {
        prepared: Rc<Cell<usize>>,
        verified: Arc<AtomicBool>,
        failures: Rc<RefCell<Vec<String>>>,
        fail_verification: bool,
        id: u64,
    }

    impl Render for Draggable {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let count = self.prepared.clone();
            let failures = self.failures.clone();
            let verified = self.verified.clone();
            let fail = self.fail_verification;
            drag_files(
                div().id(("row", self.id)).size_full(),
                move |_| {
                    count.set(count.get() + 1);
                    let verified = verified.clone();
                    Some(("example".into(), move |_: &AtomicBool| {
                        verified.store(true, Ordering::Relaxed);
                        anyhow::ensure!(!fail, "Replaced original");
                        Ok(vec![("/Volumes/Media/example".into(), true)])
                    }))
                },
                move |message, _| failures.borrow_mut().push(message),
            )
            .on_drop(|_: &ExternalPaths, _, _| panic!("Outbound file mistaken for an import"))
        }
    }

    #[gpui::test]
    fn resolves_files_only_when_dragging(cx: &mut TestAppContext) {
        let state = Draggable::default();
        let (view, cx) = cx.add_window_view(|_, _| state.clone());
        cx.run_until_parked();
        let start = point(px(40.), px(30.));
        let end = point(px(60.), px(30.));
        let left = MouseButton::Left;
        cx.simulate_click(start, Modifiers::none());
        assert_eq!(state.prepared.get(), 0);
        cx.simulate_mouse_down(start, left, Modifiers::none());
        view.update(cx, |s, cx| {
            s.id += 1;
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_mouse_move(end, left, Modifiers::none());
        cx.simulate_mouse_up(end, left, Modifiers::none());
        assert_eq!(state.prepared.get(), 0, "a new item inherited the gesture");
        cx.simulate_mouse_down(start, left, Modifiers::none());
        cx.simulate_mouse_move(end, left, Modifiers::none());
        cx.update(|_, app| assert!(app.has_active_drag()));
        cx.simulate_mouse_up(end, left, Modifiers::none());
        assert_eq!(state.prepared.get(), 1);
        assert!(state.verified.load(Ordering::Relaxed));
        assert!(state.failures.borrow().is_empty());
    }

    #[gpui::test]
    fn first_drag_move_can_cross_the_window_edge(cx: &mut TestAppContext) {
        // GPUI asks for the payload on the very same event as on_drag.
        cx.background_executor.set_block_on_ticks(100..=100);
        let state = Draggable::default();
        let (view, cx) = cx.add_window_view(|_, _| state.clone());
        cx.run_until_parked();
        let inside = point(px(5.), px(30.));
        let outside = point(px(-12.), px(30.));
        let left = MouseButton::Left;
        let rapid_drag = |cx: &mut gpui::VisualTestContext| {
            cx.simulate_mouse_down(inside, left, Modifiers::none());
            cx.simulate_mouse_move(outside, left, Modifiers::none());
            cx.simulate_mouse_move(outside, left, Modifiers::none());
            cx.simulate_mouse_up(inside, left, Modifiers::none());
        };
        rapid_drag(cx);
        assert!(state.verified.load(Ordering::Relaxed));
        assert!(state.failures.borrow().is_empty());

        view.update(cx, |s, cx| {
            s.fail_verification = true;
            cx.notify();
        });
        cx.run_until_parked();
        rapid_drag(cx);
        assert_eq!(state.failures.borrow().len(), 1);
        assert!(state.failures.borrow()[0].contains("Replaced original"));

        // Simulate a worker still waiting on a slow share at handoff.
        cx.background_executor.set_block_on_ticks(0..=0);
        rapid_drag(cx);
        assert_eq!(state.failures.borrow().len(), 2);
        assert!(state.failures.borrow()[1].contains("verify originals in time"));
        assert_eq!(state.prepared.get(), 3);
    }
}
