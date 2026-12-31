//! A window of another app as a live input, by macOS's own ScreenCaptureKit. It comes through while other windows
//! cover it, but not while it is minimised.
use super::{Shot, State};
use block2::RcBlock;
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass};
use objc2_core_graphics::{kCGColorSpaceSRGB, CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::*;
use objc2_foundation::NSError;
use objc2_screen_capture_kit::*;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// The largest picture that is asked for: a wall is seldom finer, and every one goes over to the graphics card.
const MOST: (f64, f64) = (1920.0, 1200.0);
const WAIT: Duration = Duration::from_secs(5);
/// How often to look whether the window is still there and has the same size.
const LOOK: Duration = Duration::from_secs(2);
const DENIED: &str = "macOS doesn't let Arena Mixer see other windows. Allow it in System Settings › Privacy & Security › Screen & System Audio Recording, then start Arena Mixer again";

/// Handed from the system's thread to the one that waits for it.
struct Over<T>(T);
unsafe impl<T> Send for Over<T> {}

fn said(e: *mut NSError) -> Option<String> {
    unsafe { e.as_ref() }.map(|e| e.localizedDescription().to_string())
}

pub struct Found {
    window: Retained<SCWindow>,
    app: String,
    title: String,
    pub size: (f64, f64),
    seen: bool,
}

impl Found {
    pub fn id(&self) -> u32 {
        unsafe { self.window.windowID() }
    }
}

/// The windows of this app. macOS 14.4 and later need no permission for them.
pub fn own() -> Result<Vec<Found>, String> {
    use objc2::ClassType;
    let content = if SCShareableContent::class().class_method(sel!(getCurrentProcessShareableContentWithCompletionHandler:)).is_some() {
        content(|done| unsafe { SCShareableContent::getCurrentProcessShareableContentWithCompletionHandler(done) })?
    } else if CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess() {
        content(|done| unsafe { SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(true, false, done) })?
    } else {
        return Err(DENIED.into());
    };
    Ok(unsafe { content.windows() }.iter().map(|w| {
        let f = unsafe { w.frame() };
        Found { app: String::new(), title: String::new(), size: (f.size.width, f.size.height), seen: true, window: w.clone() }
    }).collect())
}

type Told<'a> = &'a block2::DynBlock<dyn Fn(*mut SCShareableContent, *mut NSError)>;

fn content(ask: impl FnOnce(Told)) -> Result<Retained<SCShareableContent>, String> {
    let (tx, rx) = mpsc::channel();
    let done = RcBlock::new(move |c: *mut SCShareableContent, e: *mut NSError| {
        let r = unsafe { Retained::retain(c) }.ok_or_else(|| said(e).unwrap_or_else(|| "macOS lists no windows".into()));
        let _ = tx.send(Over(r));
    });
    ask(&done);
    rx.recv_timeout(WAIT).map_err(|_| "macOS doesn't answer".to_string())?.0
}

/// The windows of other apps, the ones in front first.
fn all() -> Result<Vec<Found>, String> {
    if !CGPreflightScreenCaptureAccess() {
        return Err(DENIED.into());
    }
    let content = content(|done| unsafe { SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(true, false, done) })?;
    let me = std::process::id() as i32;
    let list = unsafe { content.windows() };
    Ok(list.iter().filter_map(|w| unsafe {
        let app = w.owningApplication()?;
        let (title, f) = (w.title()?.to_string(), w.frame());
        let ok = w.windowLayer() == 0 && app.processID() != me && !title.is_empty() && f.size.width >= 200.0 && f.size.height >= 150.0;
        ok.then(|| Found { app: app.applicationName().to_string(), title, size: (f.size.width, f.size.height), seen: w.isOnScreen(), window: w.clone() })
    }).collect())
}

fn name(app: &str, title: &str) -> String {
    format!("{app} – {title}")
}

/// The windows that can be seen now. Asks for the permission when it isn't there yet.
pub fn names() -> Result<Vec<String>, String> {
    autoreleasepool(|_| {
        if !CGPreflightScreenCaptureAccess() {
            CGRequestScreenCaptureAccess();
        }
        let mut list: Vec<String> = all()?.into_iter().filter(|w| w.seen).map(|w| name(&w.app, &w.title)).collect();
        list.sort();
        list.dedup();
        Ok(list)
    })
}

/// Which window is meant. The title of a browser window changes with the page: then it is the app's largest window.
fn pick<'a>(list: impl Iterator<Item = (&'a str, &'a str, bool, (f64, f64))>, wanted: &str) -> Option<usize> {
    let worth = |(app, title, seen, size): (&str, &str, bool, (f64, f64))| {
        let same = name(app, title) == wanted;
        (same || wanted.starts_with(&name(app, ""))).then_some((same, seen, (size.0 * size.1) as i64))
    };
    list.enumerate().filter_map(|(i, w)| Some((worth(w)?, i))).max_by_key(|w| (w.0, std::cmp::Reverse(w.1))).map(|w| w.1)
}

struct Ears {
    state: Arc<State>,
    over: AtomicBool,
}

define_class!(
    // SAFETY: NSObject has no rules for its subclasses
    #[unsafe(super(NSObject))]
    #[ivars = Ears]
    struct Taker;

    unsafe impl NSObjectProtocol for Taker {}

    unsafe impl SCStreamOutput for Taker {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        unsafe fn picture(&self, _: &SCStream, buffer: &CMSampleBuffer, _: SCStreamOutputType) {
            // there is none when nothing has changed
            let Some(image) = (unsafe { buffer.image_buffer() }) else { return };
            if let Some(shot) = copy(&image) {
                let state = &self.ivars().state;
                *state.error.lock().unwrap() = None;
                *state.newest.lock().unwrap() = Some(shot);
            }
        }
    }

    unsafe impl SCStreamDelegate for Taker {
        #[unsafe(method(stream:didStopWithError:))]
        unsafe fn stopped(&self, _: &SCStream, _: &NSError) {
            self.ivars().over.store(true, Relaxed);
        }
    }
);

/// BGRA rows with room at their ends to RGBA without.
fn copy(image: &CVPixelBuffer) -> Option<Shot> {
    let how = CVPixelBufferLockFlags::ReadOnly;
    if unsafe { CVPixelBufferLockBaseAddress(image, how) } != 0 {
        return None;
    }
    let (w, h, row) = (CVPixelBufferGetWidth(image), CVPixelBufferGetHeight(image), CVPixelBufferGetBytesPerRow(image));
    let from = CVPixelBufferGetBaseAddress(image).cast::<u8>();
    let shot = (!from.is_null() && w > 0 && h > 0).then(|| {
        // SAFETY: it stays locked while it is read
        let from = unsafe { std::slice::from_raw_parts(from, row * h) };
        let mut data = vec![0; w * h * 4];
        for (to, from) in data.chunks_exact_mut(w * 4).zip(from.chunks_exact(row)) {
            for (t, f) in to.chunks_exact_mut(4).zip(from.chunks_exact(4)) {
                t.copy_from_slice(&[f[2], f[1], f[0], f[3]]);
            }
        }
        Shot { w: w as u32, h: h as u32, data }
    });
    unsafe { CVPixelBufferUnlockBaseAddress(image, how) };
    shot
}

/// Wait for what the system says about starting or stopping.
fn answer(ask: impl FnOnce(&block2::DynBlock<dyn Fn(*mut NSError)>)) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    let done = RcBlock::new(move |e: *mut NSError| {
        let _ = tx.send(said(e));
    });
    ask(&done);
    rx.recv_timeout(WAIT).map_err(|_| "macOS doesn't answer".to_string())?.map_or(Ok(()), Err)
}

pub fn watch(wanted: &str, state: &Arc<State>) -> Result<(), String> {
    let id = autoreleasepool(|_| {
        let list = all()?;
        let i = pick(list.iter().map(|w| (&*w.app, &*w.title, w.seen, w.size)), wanted).ok_or("the window isn't open")?;
        Ok::<_, String>(list[i].id())
    })?;
    follow(all, |w| w.id() == id, state, || ())
}

/// Take pictures of a window until it closes, changes its size or isn't wanted any more.
pub fn follow(list: fn() -> Result<Vec<Found>, String>, this: impl Fn(&Found) -> bool, state: &Arc<State>, mut each: impl FnMut()) -> Result<(), String> {
    autoreleasepool(|_| {
        let Found { window, size, .. } = list()?.into_iter().find(&this).ok_or("the window isn't open")?;
        let stream = unsafe {
            let filter = SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window);
            // macOS 14 says how fine the window's display is
            let fine = if filter.respondsToSelector(sel!(pointPixelScale)) { f64::from(filter.pointPixelScale()) } else { 2.0 };
            let k = fine.min(MOST.0 / size.0).min(MOST.1 / size.1);
            let c = SCStreamConfiguration::new();
            c.setWidth((size.0 * k).round() as usize);
            c.setHeight((size.1 * k).round() as usize);
            c.setMinimumFrameInterval(CMTime::new(1, 60));
            c.setPixelFormat(kCVPixelFormatType_32BGRA);
            c.setShowsCursor(false);
            c.setColorSpaceName(kCGColorSpaceSRGB);
            if c.respondsToSelector(sel!(setIgnoreShadowsSingleWindow:)) {
                c.setIgnoreShadowsSingleWindow(true);
            }
            let taker = Taker::alloc().set_ivars(Ears { state: state.clone(), over: AtomicBool::new(false) });
            let taker: Retained<Taker> = msg_send![super(taker), init];
            let s = SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), &filter, &c, Some(ProtocolObject::from_ref(&*taker)));
            s.addStreamOutput_type_sampleHandlerQueue_error(ProtocolObject::from_ref(&*taker), SCStreamOutputType::Screen, None).map_err(|e| e.localizedDescription().to_string())?;
            (s, taker)
        };
        let (stream, taker) = stream;
        answer(|done| unsafe { stream.startCaptureWithCompletionHandler(Some(done)) })?;
        let mut looked = Instant::now();
        let r = loop {
            if state.stop.load(Relaxed) {
                break Ok(());
            }
            if taker.ivars().over.load(Relaxed) {
                break Err("the window was closed".into());
            }
            if looked.elapsed() > LOOK {
                looked = Instant::now();
                match autoreleasepool(|_| list().map(|l| l.into_iter().find(&this).map(|w| w.size))) {
                    Ok(None) => break Err("the window was closed".into()),
                    Ok(Some(now)) if now != size => break Ok(()),
                    _ => {}
                }
            }
            each();
            std::thread::sleep(Duration::from_millis(20));
        };
        let _ = answer(|done| unsafe { stream.stopCaptureWithCompletionHandler(Some(done)) });
        r
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_found_again() {
        let list = [("Safari", "News", true, (800.0, 600.0)), ("Safari", "Countdown", true, (400.0, 300.0)), ("Safari Preview", "Big", true, (3000.0, 2000.0)), ("Safari", "Hidden", false, (2000.0, 900.0))];
        let find = |name: &str| pick(list.into_iter(), name);
        assert_eq!(find("Safari – Countdown"), Some(1));
        assert_eq!(find("Safari – Countdown 00:59"), Some(0), "the page has another title now");
        assert_eq!(find("Chrome – Countdown"), None);
    }
}
