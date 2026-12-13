// openNF modification to gpui_platform_macos 0.3.0.
use super::*;
use std::cell::RefCell;

/// One clock at a time. Keep the view link paused unless Core Video is
/// unavailable. GPUI can wake us from inside a window update, so waking
/// must never take the MacWindowState lock.
pub(super) struct PacedFrames {
    pub(super) fallback: DisplayLinkFrames,
    source: RefCell<Option<WindowFrameSource>>,
    display: Cell<Option<CGDirectDisplayID>>,
    running: Cell<bool>,
    presented: Cell<bool>,
}

impl PacedFrames {
    pub(super) fn new(view: NonNull<AnyObject>, fallback: DisplayLinkFrames) -> Self {
        Self {
            fallback,
            source: RefCell::new(Some(WindowFrameSource::new(view.as_ptr().cast(), step))),
            display: Cell::new(None),
            running: Cell::new(false),
            presented: Cell::new(false),
        }
    }

    pub(super) fn resume(&self, screen: Option<CGDirectDisplayID>) {
        self.stop();
        self.display.set(screen);
        if screen.is_some() {
            self.wake();
        } else {
            self.fallback.resume();
        }
    }

    pub(super) fn wake(&self) {
        // Reuse GPUI's frame demand accounting. While the view link is
        // stopped this only marks demand, without starting a second clock.
        self.fallback.wake();
        if let Some(display) = self.display.get()
            && !self.running.get()
            && let Some(source) = self.source.borrow_mut().as_mut()
        {
            if source.start(display).log_err().is_some() {
                self.running.set(true);
            } else {
                self.display.set(None);
                self.fallback.resume();
            }
        }
    }

    fn pause(&self) {
        if self.running.replace(false)
            && let Some(source) = self.source.borrow_mut().as_mut()
        {
            source.stop();
        }
    }

    pub(super) fn stop(&self) {
        self.display.set(None);
        self.pause();
        self.presented.set(false);
        self.fallback.stop();
    }

    pub(super) fn invalidate(&self) {
        self.stop();
        // Cancel the dispatch source before GPUIView can be released.
        // The event handler uses the view pointer as its context.
        self.source.borrow_mut().take();
        self.fallback.invalidate();
    }

    pub(super) fn begin_frame(&self) {
        self.presented.set(false);
        self.fallback.begin_frame();
    }

    pub(super) fn end_frame(&self) {
        if self.fallback.end_frame() {
            self.pause();
        }
    }

    pub(super) fn did_present(&self) {
        self.presented.set(true);
        self.fallback.did_present();
    }

    pub(super) fn has_pending_wake(&self) -> bool {
        self.fallback.has_pending_wake()
    }

    pub(super) fn clear_pending_wake(&self) {
        self.fallback.clear_pending_wake();
    }

    pub(super) fn can_draw_early(&self) -> bool {
        if self.display.get().is_some() {
            !self.presented.get()
        } else {
            self.fallback.can_draw_early()
        }
    }

    pub(super) fn is_running(&self) -> bool {
        self.running.get()
    }

    pub(super) fn debug_state(&self) -> serde_json::Value {
        if let Some(display) = self.display.get() {
            serde_json::json!({
                "kind": "CVDisplayLink",
                "display_id": display,
                "paused": !self.running.get(),
                "woken": self.fallback.has_pending_wake(),
            })
        } else {
            let debug = self.fallback.debug_state();
            serde_json::json!({
                "kind": "CADisplayLink",
                "attached": debug.attached,
                "active": debug.active,
                "paused": debug.paused,
                "woken": debug.woken,
            })
        }
    }
}
