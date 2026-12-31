//! A link as a live input: a page of its own behind the other windows, in the web view that comes with macOS. Its
//! picture is taken like that of any window; its sound goes straight to the Mac's output.
use super::{window, State};
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSBackingStoreType, NSWindow, NSWindowStyleMask};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSString, NSURLRequest, NSURL};
use objc2_web_kit::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

define_class!(
    // SAFETY: NSWindow has no rules for subclasses that these methods could break
    #[unsafe(super(NSWindow))]
    #[thread_kind = MainThreadOnly]
    struct Sheet;

    impl Sheet {
        /// A window without a frame doesn't take the keyboard otherwise.
        #[unsafe(method(canBecomeKeyWindow))]
        fn key(&self) -> bool {
            true
        }
    }
);

thread_local! {
    /// The pages that are open; only the main thread has any.
    static PAGES: RefCell<HashMap<String, (Retained<Sheet>, Retained<WKWebView>)>> = RefCell::default();
}

/// Open a page behind everything. Returns the number of its window.
fn open(link: &str) -> Option<u32> {
    let mtm = MainThreadMarker::new()?;
    let url = NSURL::URLWithString(&NSString::from_str(link))?;
    let zero = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(1920.0, 1080.0));
    let sheet: Retained<Sheet> = unsafe { msg_send![Sheet::alloc(mtm), initWithContentRect: zero, styleMask: NSWindowStyleMask::Borderless, backing: NSBackingStoreType::Buffered, defer: false] };
    let k = sheet.backingScaleFactor().max(1.0);
    let size = CGSize::new(1920.0 / k, 1080.0 / k);
    let view = unsafe {
        sheet.setReleasedWhenClosed(false);
        let c = WKWebViewConfiguration::new(mtm);
        c.setMediaTypesRequiringUserActionForPlayback(WKAudiovisualMediaTypes::None);
        c.setApplicationNameForUserAgent(Some(&NSString::from_str("Version/26.0 Safari/605.1.15")));
        let script = WKUserScript::initWithSource_injectionTime_forMainFrameOnly(WKUserScript::alloc(mtm), &NSString::from_str(include_str!("page.js")), WKUserScriptInjectionTime::AtDocumentStart, true);
        c.userContentController().addUserScript(&script);
        let view = WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), CGRect::new(zero.origin, size), &c);
        // it goes on drawing while it is covered
        if view.respondsToSelector(sel!(_setWindowOcclusionDetectionEnabled:)) {
            let _: () = msg_send![&view, _setWindowOcclusionDetectionEnabled: false];
        }
        view.loadRequest(&NSURLRequest::requestWithURL(&url));
        view
    };
    sheet.setContentSize(size);
    sheet.setContentView(Some(&view));
    sheet.setExcludedFromWindowsMenu(true);
    sheet.orderBack(None);
    let id = sheet.windowNumber() as u32;
    PAGES.with_borrow_mut(|p| p.insert(link.into(), (sheet, view))).inspect(|old| old.0.close());
    Some(id)
}

/// Bring a page to the front, to sign in or to answer what it asks, or put it back. Only from the main thread.
pub fn show(link: &str, front: bool) {
    PAGES.with_borrow(|p| match p.get(link) {
        Some((sheet, _)) if front => sheet.makeKeyAndOrderFront(None),
        Some((sheet, _)) => sheet.orderBack(None),
        None => {}
    });
}

pub fn watch(link: &str, state: &Arc<State>) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    let name = link.to_string();
    DispatchQueue::main().exec_async(move || {
        let _ = tx.send(open(&name));
    });
    let id = rx.recv_timeout(Duration::from_secs(20)).map_err(|_| "the page doesn't open".to_string())?.ok_or("this isn't a link")?;
    let (mut told, mut when) = (None, Instant::now());
    let mut each = || {
        let now = *state.page.lock().unwrap();
        // again now and then: the page may have been loaded anew
        if told != Some(now) || when.elapsed() > Duration::from_millis(500) {
            (told, when) = (Some(now), Instant::now());
            let (name, code) = (link.to_string(), format!("window.arenaMixer&&arenaMixer({},{:.3})", now.0, now.1));
            DispatchQueue::main().exec_async(move || {
                PAGES.with_borrow(|p| {
                    if let Some((_, view)) = p.get(&name) {
                        unsafe { view.evaluateJavaScript_completionHandler(&NSString::from_str(&code), None) };
                    }
                });
            });
        }
    };
    // the page stays when taking its picture fails: loading it again takes long. A new window has no size at first
    let mut well = Instant::now();
    while !state.stop.load(Relaxed) {
        let begun = Instant::now();
        let r = window::follow(window::own, |w| w.id() == id && w.size.0 > 100.0, state, &mut each);
        if r.is_ok() || begun.elapsed() > Duration::from_secs(5) {
            well = Instant::now();
        } else if well.elapsed() > Duration::from_secs(5) {
            *state.error.lock().unwrap() = r.err();
        }
        each();
        std::thread::sleep(Duration::from_millis(200));
    }
    let name = link.to_string();
    DispatchQueue::main().exec_async(move || {
        // a newer page of the same link stays
        let mine = PAGES.with_borrow_mut(|p| if p.get(&name).is_some_and(|s| s.0.windowNumber() as u32 == id) { p.remove(&name) } else { None });
        if let Some((sheet, view)) = mine {
            unsafe { view.loadHTMLString_baseURL(&NSString::from_str(""), None) }; // its sound ends right away
            sheet.close();
        }
    });
    Ok(())
}
