//! Live inputs: cameras and capture cards, read by the ffmpeg helper and handed on as plain RGBA pictures. Only the
//! newest picture is kept. A device that is pulled out is looked for again until it is back.
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long to wait before looking for a device again.
const AGAIN: Duration = Duration::from_secs(1);

pub struct Shot {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

#[derive(Default)]
struct State {
    newest: Mutex<Option<Shot>>,
    error: Mutex<Option<String>>,
    helper: Mutex<Option<Child>>,
    stop: AtomicBool,
}

pub struct Camera(Arc<State>);

/// A device: its name, and what ffmpeg calls it.
type Device = (String, String);

fn helper(ffmpeg: &Path, args: &[&str]) -> Command {
    let mut c = crate::helper(ffmpeg);
    c.args(["-hide_banner", "-nostdin"]).args(args).stdin(Stdio::null());
    c
}

/// What ffmpeg says about something it can't open.
fn told(ffmpeg: &Path, args: &[&str]) -> String {
    helper(ffmpeg, args).output().map(|o| String::from_utf8_lossy(&o.stderr).into_owned()).unwrap_or_default()
}

fn devices(ffmpeg: &Path) -> Vec<Device> {
    if cfg!(target_os = "macos") {
        mac_devices(&told(ffmpeg, &["-f", "avfoundation", "-list_devices", "true", "-i", ""]))
    } else if cfg!(windows) {
        windows_devices(&told(ffmpeg, &["-f", "dshow", "-list_devices", "true", "-i", "dummy"]))
    } else {
        let mut all: Vec<Device> = std::fs::read_dir("/sys/class/video4linux").into_iter().flatten().flatten().filter_map(|e| {
            let name = std::fs::read_to_string(e.path().join("name")).ok()?;
            Some((name.trim().into(), format!("/dev/{}", e.file_name().to_string_lossy())))
        }).collect();
        all.sort_by(|a, b| a.1.cmp(&b.1));
        all.dedup_by(|a, b| a.0 == b.0); // a camera's second entry only tells about the first
        all
    }
}

/// `[AVFoundation indev @ 0x…] [0] FaceTime HD Camera`, up to the list of sound devices.
fn mac_devices(text: &str) -> Vec<Device> {
    let lines = text.lines().skip_while(|l| !l.contains("AVFoundation video devices")).skip(1).take_while(|l| !l.contains("AVFoundation audio devices"));
    lines.filter_map(|l| {
        let (n, name) = l.split_once("] [")?.1.split_once("] ")?;
        n.parse::<u32>().ok()?;
        (!name.starts_with("Capture screen")).then(|| (name.to_string(), n.to_string()))
    }).collect()
}

/// `[dshow @ 0x…] "USB Camera" (video)`
fn windows_devices(text: &str) -> Vec<Device> {
    text.lines().filter(|l| l.trim_end().ends_with("(video)")).filter_map(|l| {
        let name = l.split('"').nth(1)?.to_string();
        Some((name.clone(), format!("video={name}")))
    }).collect()
}

/// The cameras of this computer. None of them is switched on.
pub fn names(ffmpeg: &Path) -> Vec<String> {
    devices(ffmpeg).into_iter().map(|d| d.0).collect()
}

/// The best way of running a camera, from `  1920x1080@[1.000000 30.000000]fps`: size and pictures a second.
/// The largest up to 1920 × 1080 that isn't slow, up to 60 a second.
fn best(text: &str) -> Option<(String, String)> {
    let modes = text.lines().filter_map(|l| {
        let l = l.split_once("] ").map_or(l, |x| x.1).trim();
        let (size, rates) = l.strip_suffix("]fps")?.split_once("@[")?;
        let (w, h) = size.split_once('x')?;
        let most = rates.split_whitespace().last()?;
        Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?, most.parse::<f64>().ok()?, most))
    });
    let worth = |m: &(u32, u32, f64, &str)| (m.2 >= 23.0, m.0 <= 1920 && m.1 <= 1080, if m.0 <= 1920 { i64::from(m.0 * m.1) } else { -i64::from(m.0 * m.1) }, (m.2.min(60.5) * 100.0) as i64);
    modes.max_by_key(worth).map(|m| (format!("{}x{}", m.0, m.1), m.3.to_string()))
}

/// How ffmpeg opens the device with this name; without a name the first one.
fn input(ffmpeg: &Path, name: &str) -> Result<Vec<String>, String> {
    #[cfg(test)]
    if let Some(made_up) = name.strip_prefix("test:") {
        return Ok(["-re", "-f", "lavfi", "-i", made_up].map(String::from).to_vec());
    }
    let all = devices(ffmpeg);
    let (_, id) = all.into_iter().find(|d| name.is_empty() || d.0 == name).ok_or_else(|| if name.is_empty() { "no camera is connected".to_string() } else { "it isn't connected".to_string() })?;
    let mut args: Vec<String> = vec![];
    if cfg!(target_os = "macos") {
        let id = format!("{id}:none");
        // asked for a size no camera has, it names the ones there are
        let said = told(ffmpeg, &["-f", "avfoundation", "-video_size", "2x2", "-framerate", "1", "-i", &id]);
        args.extend(["-f", "avfoundation"].map(String::from));
        if let Some((size, rate)) = best(&said) {
            args.extend(["-video_size".into(), size, "-framerate".into(), rate]);
        }
        args.extend(["-i".into(), id]);
    } else {
        args.extend(["-f", if cfg!(windows) { "dshow" } else { "v4l2" }, "-i", &id].map(String::from));
    }
    Ok(args)
}

/// The size in `Stream #0:0: Video: rawvideo (RGBA / 0x41424752), rgba, 1280x720 [SAR 1:1 DAR 16:9], …`.
fn size_of(line: &str) -> Option<(u32, u32)> {
    line.split_once("Video: rawvideo")?.1.split([' ', ',']).find_map(|w| {
        let (a, b) = w.split_once('x')?;
        Some((a.parse().ok()?, b.parse().ok()?))
    })
}

/// Read pictures until the device or the helper stops.
fn watch(ffmpeg: &Path, name: &str, state: &State) -> Result<(), String> {
    let from = input(ffmpeg, name)?;
    let mut args = vec!["-loglevel", "info", "-nostats", "-fflags", "nobuffer"];
    args.extend(from.iter().map(|s| &**s));
    args.extend(["-an", "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "rgba", "-"]);
    let mut child = helper(ffmpeg, &args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let (mut out, err) = (child.stdout.take().expect("piped"), child.stderr.take().expect("piped"));
    *state.helper.lock().unwrap() = Some(child);
    if state.stop.load(Relaxed) {
        return Ok(()); // closed while it started; `run` ends the helper
    }
    // the size stands in what it says about its output, before the first picture
    let mut said = BufReader::new(err).lines().map_while(Result::ok);
    let (mut last, mut ours, mut size) = (String::new(), false, None);
    for l in said.by_ref() {
        ours |= l.starts_with("Output #0");
        size = size_of(&l).filter(|_| ours);
        if size.is_some() {
            break;
        }
        if !l.trim().is_empty() {
            last = l;
        }
    }
    let (w, h) = size.ok_or(last)?;
    std::thread::spawn(move || said.for_each(drop));
    let mut data = vec![0; w as usize * h as usize * 4];
    while !state.stop.load(Relaxed) && out.read_exact(&mut data).is_ok() {
        *state.error.lock().unwrap() = None;
        let new = std::mem::replace(&mut data, vec![0; w as usize * h as usize * 4]);
        *state.newest.lock().unwrap() = Some(Shot { w, h, data: new });
    }
    Err("it stopped sending pictures".into())
}

fn run(ffmpeg: PathBuf, name: String, state: Arc<State>) {
    while !state.stop.load(Relaxed) {
        let r = watch(&ffmpeg, &name, &state);
        if let Some(mut c) = state.helper.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if state.stop.load(Relaxed) {
            return;
        }
        *state.error.lock().unwrap() = r.err();
        std::thread::sleep(AGAIN);
    }
}

impl Camera {
    pub fn open(ffmpeg: PathBuf, name: &str) -> Camera {
        let state = Arc::new(State::default());
        let (s, name) = (state.clone(), name.to_string());
        let _ = std::thread::Builder::new().name("camera".into()).spawn(move || run(ffmpeg, name, s));
        Camera(state)
    }

    /// The newest picture, once.
    pub fn take(&self) -> Option<Shot> {
        self.0.newest.lock().unwrap().take()
    }

    /// Why there is no picture.
    pub fn error(&self) -> Option<String> {
        self.0.error.lock().unwrap().clone()
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.0.stop.store(true, Relaxed);
        // it may be waiting for a picture that never comes
        if let Some(c) = self.0.helper.lock().unwrap().as_mut() {
            let _ = c.kill();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn the_lists_of_ffmpeg_are_understood() {
        let mac = "[AVFoundation indev @ 0x1] AVFoundation video devices:\n[AVFoundation indev @ 0x1] [0] FaceTime HD Camera\n[AVFoundation indev @ 0x1] [1] Card [HDMI] 2\n[AVFoundation indev @ 0x1] [2] Capture screen 0\n[AVFoundation indev @ 0x1] AVFoundation audio devices:\n[AVFoundation indev @ 0x1] [0] Microphone\n: Input/output error";
        let named = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<Device>>();
        assert_eq!(mac_devices(mac), named(&[("FaceTime HD Camera", "0"), ("Card [HDMI] 2", "1")]));
        let win = "[dshow @ 01] \"USB Camera\" (video)\n[dshow @ 01]   Alternative name \"@device_pnp\"\n[dshow @ 01] \"Mic\" (audio)";
        assert_eq!(windows_devices(win), named(&[("USB Camera", "video=USB Camera")]));
        let modes = "[avfoundation @ 0x1] Supported modes:\n[avfoundation @ 0x1]   640x480@[1.000000 60.000000]fps\n[avfoundation @ 0x1]   1920x1080@[1.000000 30.000030]fps\n[avfoundation @ 0x1]   1920x1080@[5.000000 5.000000]fps\n[avfoundation @ 0x1]   3840x2160@[1.000000 30.000000]fps";
        assert_eq!(best(modes), Some(("1920x1080".into(), "30.000030".into())));
        assert_eq!(best("nothing"), None);
        assert_eq!(size_of("  Stream #0:0: Video: rawvideo (RGBA / 0x41424752), rgba(pc), 1280x720 [SAR 1:1 DAR 16:9], q=2-31"), Some((1280, 720)));
    }

    #[test]
    fn a_live_picture_arrives_and_the_helper_goes_away() {
        let ffmpeg = crate::find_ffmpeg().expect("ffmpeg is installed or beside the app");
        let c = Camera::open(ffmpeg.clone(), "test:testsrc2=s=320x180:r=30");
        let (began, mut shots) = (Instant::now(), 0);
        while shots < 10 && began.elapsed() < Duration::from_secs(10) {
            if let Some(s) = c.take() {
                assert_eq!((s.w, s.h, s.data.len()), (320, 180, 320 * 180 * 4));
                shots += 1;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!((shots, c.error()), (10, None));
        let state = c.0.clone();
        drop(c);
        while state.helper.lock().unwrap().is_some() && began.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(state.helper.lock().unwrap().is_none());

        let none = Camera::open(ffmpeg, "test:nonsense");
        while none.error().is_none() && began.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(none.error().is_some());
    }
}
