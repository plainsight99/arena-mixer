//! An output that fills a display. macOS's own full screen makes a Space of it, and with "Displays have separate Spaces"
//! off that blanks every other display, the one with the controls too. So with more than one display the window is laid
//! over the display itself.
use objc2::rc::Retained;
use objc2_app_kit::{NSView, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask};
use objc2_foundation::NSRect;
use winit::monitor::MonitorHandle;
use winit::platform::macos::MonitorHandleExtMacOS;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// Over the menu bar and the Dock.
const LEVEL: isize = 25;

pub struct Cover {
    display: u32,
    /// What the window was like before; none while its display is gone.
    before: Option<(NSRect, NSWindowStyleMask, isize, NSWindowCollectionBehavior)>,
}

fn native(window: &Window) -> Option<(Retained<NSWindow>, Retained<NSView>)> {
    let RawWindowHandle::AppKit(h) = window.window_handle().ok()?.as_raw() else { return None };
    // SAFETY: winit's view lives as long as its window, and this is the main thread
    let view = unsafe { Retained::retain(h.ns_view.as_ptr().cast::<NSView>()) }?;
    Some((view.window()?, view))
}

impl Cover {
    pub fn new(display: &MonitorHandle) -> Cover {
        Cover { display: display.native_id(), before: None }
    }

    /// Fill the display. Also to be called now and then: a projector may be pulled out, come back or change its size.
    pub fn fit(&mut self, window: &Window, displays: &[MonitorHandle]) {
        let there = displays.iter().find(|d| d.native_id() == self.display);
        let screen = there.and_then(|d| d.ns_screen()).and_then(|s| unsafe { Retained::retain(s.cast::<objc2_app_kit::NSScreen>()) });
        let (Some(screen), true) = (screen, displays.len() > 1) else { return self.lift(window) };
        let Some((w, view)) = native(window) else { return };
        if self.before.is_none() {
            self.before = Some((w.frame(), w.styleMask(), w.level(), w.collectionBehavior()));
            w.setStyleMask(NSWindowStyleMask::Borderless);
            w.setLevel(LEVEL);
            w.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::Stationary | NSWindowCollectionBehavior::FullScreenAuxiliary);
            w.makeFirstResponder(Some(&view));
        }
        if w.frame() != screen.frame() {
            w.setFrame_display(screen.frame(), true);
        }
    }

    /// Make it a window again.
    pub fn lift(&mut self, window: &Window) {
        let (Some((frame, style, level, how)), Some((w, view))) = (self.before.take(), native(window)) else { return };
        w.setCollectionBehavior(how);
        w.setLevel(level);
        w.setStyleMask(style);
        w.setFrame_display(frame, true);
        w.makeFirstResponder(Some(&view));
    }
}
