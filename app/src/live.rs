//! The engine with its own clock: a thread that moves the show forward, works out each frame and draws it, whatever
//! the interface is doing. The interface changes the show and puts the finished pictures on screen straight from the
//! graphics card.
use crate::camera::LINK;
use crate::compose::{Buf, View, Composer, Moment, Picture as Source, Pictures};
use crate::engine::core::{Core, OutputWindow, VideoReq};
use crate::engine::media::{video_info, VideoInfo};
use crate::engine::shaders::Shader;
use crate::control::Seen;
use crate::fetch::{fetch, Fetch};
use crate::record::{self, Order, Recorder, What};
use crate::rules::ltc::Clock;
use crate::rules::anim;
use crate::rules::model as M;
use crate::rules::schedule;
use crate::rules::shortcuts::{Selection, Session};
use crate::rules::types::{Clip, Effect};
use crate::sound::{self, Desk};
use crate::stock::Stock;
use crate::words::Words;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const THUMB: (u32, u32) = (320, 180);
/// A file that hasn't been needed for this long is closed.
const CLOSE_AFTER: Duration = Duration::from_secs(10);
/// How long a file gets to deliver the picture for the grid.
const THUMB_WAIT: Duration = Duration::from_secs(5);
/// The shaders: GLSL 450, each with the layout of its uniform block and its textures.
const SHADERS: &str = include_str!("engine/shaders.json");

/// What the engine plays, shared with the interface. Hold the lock briefly: the engine needs it for every frame.
pub struct Show {
    pub session: Session,
    /// What the Advanced Output editor looks at, while it is open.
    pub view: Option<View>,
    /// The moment the Preview Monitor shows of a clip that isn't playing.
    pub preview_at: Moment,
    /// The video files met so far, by path; none for a file that can't be played.
    pub files: HashMap<String, Option<VideoInfo>>,
    /// SMPTE timecode coming in.
    pub clock: Clock,
}

/// The clock everything that comes from outside is timed with: seconds since the app started.
pub fn seconds() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// A finished picture on the graphics card.
#[derive(Clone)]
pub struct Picture {
    pub view: wgpu::TextureView,
}

#[derive(Default)]
pub struct Stats {
    /// Milliseconds between frames, and spent on each before drawing (rules, drawing steps, video), newest last.
    pub gaps: Vec<f32>,
    pub work: Vec<f32>,
}

pub struct Shared {
    pub show: Mutex<Show>,
    pub pictures: Mutex<HashMap<String, Picture>>,
    pub stats: Mutex<Stats>,
    pub error: Mutex<Option<String>>,
    /// The grid has all its pictures; how long the shaders and the pictures took (seconds).
    pub ready: Mutex<Option<(f32, f32)>>,
    /// What came in from outside last.
    pub seen: Mutex<Seen>,
    /// The composition in small (`compose::LIGHTS`, RGBA), while there are lights to send it to.
    pub lights: Mutex<Option<Vec<u8>>>,
    pub sound: Arc<sound::Link>,
    pub record: Arc<record::Link>,
    /// Where the output windows are: pixels in a point, and the size of the display.
    pub places: Mutex<HashMap<String, (f64, (u32, u32))>>,
}

impl Shared {
    pub fn new(session: Session) -> Self {
        let show = Show { session, view: None, preview_at: Moment { pos: 0.0, t: 0.0 }, files: HashMap::new(), clock: Clock::default() };
        Shared { show: Mutex::new(show), pictures: Default::default(), stats: Default::default(), error: Default::default(), ready: Default::default(), seen: Default::default(), lights: Default::default(), sound: Default::default(), record: Default::default(), places: Default::default() }
    }
}

/// What an output window shows.
pub enum Output {
    Composition,
    /// A screen of Advanced Output, by id.
    Screen(String),
}

enum Cmd {
    Open(String, Output, Box<dyn OutputWindow>, wgpu::Surface<'static>),
    Close(String),
}

pub struct Live {
    pub shared: Arc<Shared>,
    tx: Sender<Cmd>,
}

impl Live {
    pub fn start(session: Session, adapter: wgpu::Adapter, device: wgpu::Device, queue: wgpu::Queue) -> Live {
        let shared = Arc::new(Shared::new(session));
        let (tx, rx) = mpsc::channel();
        let s = shared.clone();
        std::thread::Builder::new().name("engine".into()).spawn(move || Runner::new(s, Core::with(adapter, device, queue, crate::find_ffmpeg())).run(rx)).expect("the engine thread starts");
        Live { shared, tx }
    }

    pub fn open_output(&self, name: &str, what: Output, window: Box<dyn OutputWindow>, surface: wgpu::Surface<'static>) {
        let _ = self.tx.send(Cmd::Open(name.into(), what, window, surface));
    }

    pub fn close_output(&self, name: &str) {
        let _ = self.tx.send(Cmd::Close(name.into()));
    }
}

/// The picture the person chose for a clip in the grid.
fn chosen(clip: &Clip) -> Option<&str> {
    clip.thumb.as_ref()?.get("file")?.as_str()
}

/// What a clip looks like in the grid while it doesn't move.
fn in_grid(clip: &Clip) -> Clip {
    let mut own = match chosen(clip) {
        Some(file) => Clip::new(crate::rules::types::Source::new(serde_json::json!({ "type": "image", "path": file })), None),
        None => return Clip { id: thumb_key(clip), ..clip.clone() },
    };
    own.id = thumb_key(clip);
    own.transform.fit = "Fill".into();
    own
}

pub fn thumb_key(clip: &Clip) -> String {
    format!("thumb:{}", clip.id)
}

/// The frames of video files a picture needs.
struct Wanted<'a> {
    files: &'a HashMap<String, Option<VideoInfo>>,
    video: Vec<VideoReq>,
    /// Files that haven't been looked at yet.
    unknown: Vec<String>,
    stock: &'a mut Stock,
    /// The size of the composition, and beats a second.
    comp: (f64, f64),
    bps: f64,
}

impl Pictures for Wanted<'_> {
    fn clip(&mut self, clip: &Clip, at: Moment, beat: f64) -> Option<Source> {
        let path = clip.source.str("path");
        if !clip.source.is(&["video"]) {
            let (w, h) = (self.comp.0.max(1.0) as u32, self.comp.1.max(1.0) as u32);
            let words = || Words { source: clip.source.clone(), anims: clip.anims.clone().unwrap_or_default(), w, h, unit: 1.0, time: at.t, beat, bps: self.bps, pos: at.pos };
            let (id, w, h) = self.stock.clip(clip, at.pos, words, self.files)?;
            return Some(Source { id, w, h, premultiplied: clip.source.is(&["text"]) });
        }
        let Some(info) = self.files.get(path) else {
            self.unknown.push(path.into());
            return None;
        };
        let info = info.as_ref()?;
        // a clip has one picture: where it plays comes first, a transition it is also leaving after that
        if self.video.iter().all(|v| v.m != clip.id) {
            self.video.push(VideoReq { m: clip.id.clone(), path: path.into(), t: at.pos * info.duration });
        }
        Some(Source { id: clip.id.clone(), w: info.width.into(), h: info.height.into(), premultiplied: info.alpha })
    }

    fn words(&mut self, e: &Effect, values: [f64; 4], w: u32, h: u32) -> Option<String> {
        self.stock.effect(e, values, w, h)
    }
}

struct Runner {
    shared: Arc<Shared>,
    core: Core,
    shaders: HashMap<String, Shader>,
    outputs: HashMap<String, Output>,
    /// The clips as they were when their picture in the grid was drawn.
    drawn: HashMap<String, Clip>,
    /// The clip whose picture is being waited for.
    waiting: Option<(String, Instant)>,
    /// When each open file was last needed.
    used: HashMap<String, Instant>,
    lights: Option<Fetch>,
    kit: record::Kit,
    /// Frames since when, and how many there were in the last second.
    count: (Instant, u32, u32),
    /// The text in the output windows as it is now, with its size.
    told: HashMap<String, (Vec<String>, u32)>,
    recorder: Option<Recorder>,
    /// A clip that is to be saved as a picture, and since when.
    snap: Option<((usize, usize), std::path::PathBuf, Instant)>,
    /// Pictures on their way to a file.
    shots: Vec<(What, Fetch, std::path::PathBuf)>,
    desk: Desk,
    stock: Stock,
    /// Files are looked at on a thread of their own: a slow drive doesn't hold up the output.
    looker: Sender<String>,
    looked: Receiver<(String, Result<VideoInfo, String>)>,
    looking: HashSet<String>,
}

/// What a file is. None is asked for twice at the same time.
fn look(ffmpeg: Option<std::path::PathBuf>, ask: Receiver<String>, tell: Sender<(String, Result<VideoInfo, String>)>) {
    for path in ask {
        let r = match (crate::files::kind(std::path::Path::new(&path)), &ffmpeg) {
            (Some("audio"), Some(f)) => sound::track::length(f, &path).map(|duration| VideoInfo { width: 0, height: 0, duration, fps: 0.0, frames: 0, alpha: false, how: "sound" }),
            (Some("audio"), None) => Err("sound needs the ffmpeg helper, which is missing from the app".into()),
            _ => video_info(&path, ffmpeg.is_some()),
        };
        if tell.send((path, r)).is_err() {
            return;
        }
    }
}

impl Runner {
    fn new(shared: Arc<Shared>, core: Core) -> Self {
        let shaders = serde_json::from_str(SHADERS).expect("shaders.json is valid");
        let desk = Desk::new(shared.sound.clone(), core.ffmpeg.clone());
        let ((looker, ask), (tell, looked)) = (mpsc::channel(), mpsc::channel());
        let ffmpeg = core.ffmpeg.clone();
        std::thread::Builder::new().name("files".into()).spawn(move || look(ffmpeg, ask, tell)).expect("a thread starts");
        let stock = Stock::new(core.ffmpeg.clone(), core.device.limits().max_texture_dimension_2d);
        let kit = record::Kit::new(&core.device);
        Runner { count: (Instant::now(), 0, 0), told: HashMap::new(), kit, desk, stock, looker, looked, looking: HashSet::new(), shared, core, shaders, outputs: HashMap::new(), drawn: HashMap::new(), waiting: None, used: HashMap::new(), lights: None, recorder: None, snap: None, shots: vec![] }
    }

    fn fail(&self, e: String) {
        *self.shared.error.lock().unwrap() = Some(e);
    }

    fn run(mut self, rx: Receiver<Cmd>) {
        let began = Instant::now();
        for (key, sh) in &self.shaders {
            self.core.add_shader(key, sh.clone());
        }
        self.core.cropper();
        let compiled = began.elapsed().as_secs_f32();
        let mut last = Instant::now();
        // when the last frame really began; `last` is where it belongs
        let mut woke = last;
        loop {
            while let Ok(cmd) = rx.try_recv() {
                match cmd {
                    Cmd::Open(name, what, window, surface) => match self.core.open_output(name.clone(), window, surface) {
                        Ok(()) => drop(self.outputs.insert(name, what)),
                        Err(e) => self.fail(e),
                    },
                    Cmd::Close(name) => {
                        self.core.close_output(&name);
                        self.outputs.remove(&name);
                    }
                }
            }
            // Composition > Frame Rate is a maximum. Without one, an open output window sets the pace (its display's
            // refresh), and otherwise the engine keeps 60 a second
            let cap = self.shared.show.lock().unwrap().session.comp.frame_rate.as_f64().filter(|f| *f > 0.0);
            let step = Duration::from_secs_f64(1.0 / cap.unwrap_or(60.0));
            let free = self.core.outputs.is_empty() || cap.is_some();
            let wait = (if free { step } else { step.mul_f64(0.8) }).saturating_sub(last.elapsed());
            if !wait.is_zero() {
                std::thread::sleep(wait);
            }
            let now = Instant::now();
            let gap = now - last;
            let since = now - std::mem::replace(&mut woke, now);
            // keep to the grid rather than adding up each sleep's delay
            let next = if free && gap < step * 2 { last + step } else { now };
            let dt = (next - last).as_secs_f64().min(0.1);
            last = next;

            let quiet = self.frame(dt, now);
            if quiet {
                self.shared.ready.lock().unwrap().get_or_insert_with(|| (compiled, began.elapsed().as_secs_f32() - compiled));
            }
            let mut s = self.shared.stats.lock().unwrap();
            s.gaps.push(since.as_secs_f32() * 1000.0);
            if s.gaps.len() > 7200 {
                s.gaps.drain(..3600);
                s.work.drain(..3600);
            }
        }
    }

    /// Move the show forward by `dt` seconds and draw it. True when no picture in the grid is waiting.
    fn frame(&mut self, dt: f64, now: Instant) -> bool {
        let shared = self.shared.clone();
        let news = self.stock.arrive(&mut self.core, now);
        if let Some(e) = self.stock.trouble() {
            self.fail(e);
        }
        let (mut movie, mut shots) = (None, vec![]);
        for order in std::mem::take(&mut *shared.record.orders.lock().unwrap()) {
            match order {
                Order::Start(m) if self.recorder.is_none() => movie = Some(m),
                Order::Start(_) => {}
                Order::Stop => {
                    if let Some(r) = &mut self.recorder {
                        r.stop(now);
                        let mut state = shared.record.state.lock().unwrap();
                        if matches!(*state, record::State::On(_)) {
                            *state = record::State::Saving;
                        }
                    }
                }
                Order::Shot(None, path) => shots.push(path),
                Order::Shot(Some(slot), path) => self.snap = Some((slot, path, now)),
            }
        }
        let mut guard = shared.show.lock().unwrap();
        let Show { session, view, preview_at, files, clock } = &mut *guard;
        let Session { comp, rt, preview, settings, screens, .. } = session;
        rt.timecode = Some(clock.read(seconds()));
        while let Ok((path, r)) = self.looked.try_recv() {
            self.looking.remove(&path);
            files.insert(path.clone(), r.map_err(|e| self.fail(format!("{path}: {e}"))).ok());
            // the file may be there again: its clips get their picture and sound anew
            self.drawn.retain(|_, c| c.source.str("path") != path);
            self.desk.reload(&path);
        }
        for (path, r) in news {
            files.insert(path.clone(), r.map_err(|e| self.fail(format!("{path}: {e}"))).ok());
        }
        // a sound file is as long as what came out of it, but for the bit of silence some kinds are filled up with
        for (path, f) in files.iter_mut().filter_map(|(p, f)| Some((p, f.as_mut().filter(|f| f.how == "sound")?))) {
            f.duration = self.desk.length(path).filter(|d| *d < f.duration || *d > f.duration + 0.1).unwrap_or(f.duration);
        }
        let length = |c: &Clip| files.get(c.source.str("path"))?.as_ref().map(|i| i.duration);
        M::update(comp, rt, dt, settings.nudge_range, &length);
        let wall = schedule::now();
        if let Some(e) = schedule::start(comp, rt, wall, &length).pop() {
            self.fail(e);
        }
        preview_at.t += dt;

        // the pictures in the grid: playing clips move, one other clip that is new or has changed gets its picture
        let playing: Vec<(Clip, Moment)> = rt.layers.iter().filter_map(|s| s.playing.as_ref()).filter(|p| p.deck == comp.deck).filter_map(|p| Some((M::play_clip(comp, p)?.clone(), p.into()))).collect();
        let still = (0..comp.layers.len()).flat_map(|l| (0..comp.columns.len()).map(move |c| (l, c))).filter_map(|(l, c)| M::clip_at(comp, comp.deck, l, c)).find(|c| self.drawn.get(&c.id) != Some(c) && (chosen(c).is_some() || playing.iter().all(|p| p.0.id != c.id))).cloned();
        for (clip, _) in playing.iter().filter(|p| chosen(&p.0).is_none()) {
            self.drawn.remove(&clip.id); // drawn as it is again when it stops
        }

        // animated values hold for this frame only
        let slot = match preview {
            Some(Selection::Clip(l, c)) => M::slot_at(comp, comp.deck, *l, *c),
            _ => None,
        };
        anim::apply(comp, rt, self.desk.levels(), dt, slot.map(|s| (s, preview_at.pos)));
        self.desk.play(comp, rt, files, settings.audio, now);
        let sounds = playing.iter().map(|p| &p.0).chain(&still).filter(|c| c.source.is(&["audio"])).map(|c| c.source.str("path"));
        let unknown = sounds.filter(|p| !files.contains_key(*p)).map(String::from).collect();
        let mut wanted = Wanted { files, video: vec![], unknown, stock: &mut self.stock, comp: (comp.width, comp.height), bps: comp.tempo.bpm / 60.0 };
        // links: the pages of this deck are kept open, and play while their clip does
        let mut pages: HashMap<&str, Option<f64>> = HashMap::new();
        let page = |c: &Clip| c.source.is(&["camera"]) && c.source.str("label").starts_with(LINK);
        let deck = comp.decks.get(comp.deck).into_iter().flat_map(|d| d.clips.iter().flatten().flatten());
        for c in deck.chain(comp.persistent.iter().map(|p| &p.clip)).filter(|c| page(c)) {
            pages.entry(c.source.str("label")).or_default();
        }
        for (li, state) in rt.layers.iter().enumerate().filter(|(li, _)| *li < comp.layers.len()) {
            let lay = &comp.layers[li];
            let loud = if M::layer_on(comp, li) { lay.volume * lay.master * comp.volume * M::group_of(comp, li).map_or(1.0, |g| g.master * g.volume) } else { 0.0 };
            let leaving = state.leaving.as_ref().map(|l| (&l.play, 1.0 - l.progress));
            for (p, part) in state.playing.as_ref().map(|p| (p, 1.0)).into_iter().chain(leaving) {
                let Some(c) = M::play_clip(comp, p).filter(|c| page(c)) else { continue };
                let v = pages.entry(c.source.str("label")).or_default();
                if p.dir != 0 {
                    let loud = if c.source.0.get("muted").and_then(|m| m.as_bool()) == Some(true) { 0.0 } else { loud };
                    *v = Some(v.unwrap_or(0.0).max((loud * c.volume * part).clamp(0.0, 1.0)));
                }
            }
        }
        for (label, plays) in pages {
            wanted.stock.page(label, plays);
        }
        // clips that start at a set moment: their files are looked at right away and opened shortly before, so the start
        // doesn't wait for a drive
        for (at, _, clip) in schedule::coming(comp, wall) {
            let path = clip.source.str("path");
            if clip.source.is(&["video", "audio"]) && !wanted.files.contains_key(path) {
                wanted.unknown.push(path.into());
            }
            let busy = rt.layers.iter().any(|l| l.playing.iter().chain(l.leaving.iter().map(|l| &l.play)).any(|p| p.clip_id == clip.id));
            if at - wall < schedule::AHEAD && !busy {
                wanted.clip(clip, Moment { pos: M::start_of(clip), t: 0.0 }, rt.beat);
                self.desk.ready(clip, now);
            }
        }
        let (w, h) = ((comp.width * settings.size()).round() as u32, (comp.height * settings.size()).round() as u32);
        let mut c = Composer::new(comp, rt, screens, &self.shaders, &mut wanted);
        let whole = c.composition(w, h);
        c.preview(preview.as_ref().unwrap_or(&Selection::Comp), *preview_at, &whole);
        for (clip, at) in playing.iter().filter(|p| chosen(&p.0).is_none()) {
            c.thumbnail(clip, thumb_key(clip), Some(*at), THUMB.0, THUMB.1);
        }
        // a file is opened a second time for its picture in the grid, so that playing it isn't disturbed
        let own = still.as_ref().map(in_grid);
        if let Some(clip) = &own {
            c.thumbnail(clip, clip.id.clone(), None, THUMB.0, THUMB.1);
        }
        // where the clip is that is to be saved: on the output, in the preview, or in the grid
        let snap = self.snap.as_ref().and_then(|((l, c), ..)| {
            let clip = M::clip_at(comp, comp.deck, *l, *c)?;
            let live = playing.iter().find(|p| p.0.id == clip.id).map(|p| p.1);
            let shown = (*preview == Some(Selection::Clip(*l, *c))).then_some(*preview_at);
            let thumb = clip.thumb.as_ref().and_then(|t| t.get("pos")).and_then(serde_json::Value::as_f64).unwrap_or(0.2);
            let at = live.or(shown).unwrap_or(Moment { pos: thumb, t: 1.3 });
            Some((Clip { thumb: Some(serde_json::json!({ "pos": at.pos })), ..clip.clone() }, at, live.is_some()))
        });
        if let Some((clip, at, _)) = &snap {
            c.snapshot(clip, *at, w, h);
        }
        // each screen once a frame, however many show it
        let mut finished: HashMap<usize, Buf> = HashMap::new();
        let test_card = settings.output.test_card;
        let screen = |c: &mut Composer, i: usize| c.screen(i, &whole, (screens[i].width as u32).max(1), (screens[i].height as u32).max(1), test_card);
        for (name, what) in &self.outputs {
            match what {
                Output::Composition => {
                    let b = if test_card { c.card(&whole) } else { whole.clone() };
                    c.show(name, &b);
                }
                Output::Screen(id) => {
                    if let Some(i) = screens.iter().position(|s| s.id == *id) {
                        let b = finished.entry(i).or_insert_with(|| screen(&mut c, i)).clone();
                        c.show(name, &b);
                    }
                }
            }
        }
        let view = view.as_ref().filter(|v| v.screen < screens.len());
        if let Some(v) = view {
            c.editor(v, &whole, |c| finished.get(&v.screen).cloned().unwrap_or_else(|| screen(c, v.screen)));
        }
        let (editing, lit) = (view.is_some(), settings.dmx.output && screens.iter().any(|s| s.kind == "DMX" && s.enabled && !s.fixtures.is_empty()));
        if lit {
            c.lights(&whole);
        }
        // Show FPS and Show Display Info
        let marks = &settings.output;
        let texts: Vec<(String, Vec<String>)> = self.outputs.iter().map(|(name, what)| {
            let mut lines: Vec<String> = marks.fps.then(|| format!("{} fps", self.count.2)).into_iter().collect();
            if marks.info {
                let (what, w, h) = match what {
                    Output::Composition => ("Composition", comp.width, comp.height),
                    Output::Screen(id) => screens.iter().find(|s| s.id == *id).map_or(("", 0.0, 0.0), |s| (&*s.name, s.width, s.height)),
                };
                lines.push(format!("{what}  {w} × {h}"));
                let display = shared.places.lock().unwrap().get(name).map_or((0, 0), |p| p.1);
                let window = self.core.outputs.get(name).map_or((0, 0), |o| o.window.size());
                lines.push(format!("Display {} × {}  (window {} × {})", display.0, display.1, window.0, window.1));
            }
            (name.clone(), lines)
        }).collect();
        let (msg, blob) = c.finish();
        let Wanted { video, unknown, .. } = wanted;
        anim::restore(comp, rt);
        let alive: HashSet<String> = comp.decks.iter().flat_map(|d| d.clips.iter().flatten().flatten()).chain(comp.persistent.iter().map(|p| &p.clip)).map(|c| c.id.clone()).collect();
        // from here on files are read: the interface can have the show
        drop(guard);

        for path in &unknown {
            if self.looking.insert(path.clone()) {
                let _ = self.looker.send(path.clone());
            }
        }
        for req in &video {
            match self.core.video(req) {
                Ok(()) => drop(self.used.insert(req.m.clone(), now)),
                Err(e) => {
                    self.fail(format!("{}: {e}", req.path));
                    shared.show.lock().unwrap().files.insert(req.path.clone(), None);
                }
            }
        }
        self.label(texts, now);
        shared.stats.lock().unwrap().work.push(now.elapsed().as_secs_f32() * 1000.0);
        if let Err(e) = self.core.draw(&msg, &blob) {
            self.fail(e);
        }

        if let Some(m) = movie {
            match Recorder::start(&self.core, self.kit.clone(), m, (w, h), shared.record.clone(), shared.sound.tap.clone(), now) {
                Ok(r) => self.recorder = Some(r),
                Err(e) => shared.record.tell(What::Movie, Err(e)),
            }
        }
        if self.recorder.as_mut().is_some_and(|r| !r.frame(&self.core, now)) {
            self.recorder = None;
        }
        self.pictures(shots, snap, &video, &unknown);

        if !lit {
            self.lights = None;
            *shared.lights.lock().unwrap() = None;
        } else if let Some(px) = fetch(&self.core, "lights", &mut self.lights) {
            *shared.lights.lock().unwrap() = Some(px);
        }

        if let (Some(clip), Some(own)) = (&still, &own) {
            let since = match &self.waiting {
                Some((id, since)) if *id == clip.id => *since,
                _ => self.waiting.insert((clip.id.clone(), now)).1,
            };
            let there = self.stock.there(own) && video.iter().find(|v| v.m == own.id).and_then(|v| Some(self.core.pipes.get(&v.m)?.piped.shows(v.t))).unwrap_or(true);
            let looked_at = !unknown.iter().any(|p| p == own.source.str("path"));
            if (there && looked_at) || since.elapsed() > THUMB_WAIT {
                self.drawn.insert(clip.id.clone(), clip.clone());
                self.used.remove(&own.id);
            }
        }
        self.stock.work(&mut self.core);
        // close what isn't needed any more
        let used = &mut self.used;
        used.retain(|_, at| now.duration_since(*at) < CLOSE_AFTER);
        self.core.videos.retain(|id, _| used.contains_key(id));
        self.core.pipes.retain(|id, _| used.contains_key(id));
        self.drawn.retain(|id, _| alive.contains(id));
        let snapping = self.snap.is_some();
        let gone = |name: &String| (name == "edit" && !editing) || (name.starts_with("snap") && !snapping) || name.strip_prefix("thumb:").is_some_and(|id| !alive.contains(id));
        self.core.targets.retain(|name, _| !gone(name));

        let mut out = shared.pictures.lock().unwrap();
        out.retain(|name, _| !gone(name));
        for (name, t) in self.core.targets.iter().filter(|(n, _)| matches!(n.as_str(), "comp" | "preview" | "edit") || n.starts_with("thumb:")) {
            if out.get(name).is_none_or(|p| p.view != t.view) {
                out.insert(name.clone(), Picture { view: t.view.clone() });
            }
        }
        still.is_none()
    }

    /// Put the text into the output windows, where it has changed.
    fn label(&mut self, texts: Vec<(String, Vec<String>)>, now: Instant) {
        self.count.1 += 1;
        let since = now.duration_since(self.count.0).as_secs_f64();
        if since >= 1.0 {
            self.count = (now, 0, (f64::from(self.count.1) / since).round() as u32);
        }
        self.told.retain(|name, _| texts.iter().any(|t| t.0 == *name));
        for (name, lines) in texts {
            let scale = self.shared.places.lock().unwrap().get(&name).map_or(1.0, |p| p.0);
            let text = (lines, (18.0 * scale).round() as u32);
            if self.told.get(&name) != Some(&text) {
                let picture = if text.0.is_empty() { None } else { crate::label::draw(&text.0, text.1 as f32) };
                self.core.label(&name, picture);
                self.told.insert(name, text);
            }
        }
    }

    /// Snapshots: ask for those that can be taken, and save those that have arrived.
    fn pictures(&mut self, outputs: Vec<std::path::PathBuf>, snap: Option<(Clip, Moment, bool)>, video: &[VideoReq], unknown: &[String]) {
        let (core, record) = (&self.core, &self.shared.record);
        if let Some(t) = core.targets.get("comp") {
            self.shots.extend(outputs.into_iter().map(|path| (What::Output, Fetch::start(core, t), path)));
        }
        if let Some((slot, path, since)) = self.snap.take() {
            // a clip that plays is taken as it is; for one that stands still its picture has to be there first
            let there = snap.as_ref().is_some_and(|(clip, _, live)| {
                let file = clip.source.str("path");
                let shows = |v: &VideoReq| match (core.videos.get(&v.m), core.pipes.get(&v.m)) {
                    (Some(p), _) => p.last != usize::MAX && (*live || p.last == p.track.sample_at(v.t.min(p.track.seconds() - 1e-6))),
                    (_, Some(p)) => *live || p.piped.shows(v.t),
                    _ => false,
                };
                !unknown.iter().any(|u| u == file) && self.stock.there(clip) && (!clip.source.is(&["video"]) || video.iter().any(|v| v.m == clip.id)) && video.iter().filter(|v| v.m == clip.id).all(shows)
            });
            match core.targets.get("snap").filter(|_| there) {
                Some(t) => self.shots.push((What::Clip, Fetch::start(core, t), path)),
                None if snap.is_none() || since.elapsed() > THUMB_WAIT => record.tell(What::Clip, Err("the clip has no picture".into())),
                None => self.snap = Some((slot, path, since)),
            }
        }
        let (over, coming): (Vec<_>, _) = std::mem::take(&mut self.shots).into_iter().partition(|s| s.1.over(core));
        self.shots = coming;
        for (what, f, path) in over {
            record::save(record.clone(), what, f, path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::output::Screen;
    use crate::rules::types::Source as From;

    fn runner(session: Session) -> Runner {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).expect("a graphics card");
        let features = wgpu::Features::TEXTURE_COMPRESSION_BC & adapter.features();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_features: features, ..Default::default() })).unwrap();
        let shared = Arc::new(Shared::new(session));
        let ffmpeg = std::env::var_os("ARENA_FFMPEG").map(Into::into).or_else(|| crate::find_ffmpeg());
        let mut r = Runner::new(shared, Core::with(adapter, device, queue, ffmpeg));
        r.shaders.iter().for_each(|(k, s)| r.core.add_shader(k, s.clone()));
        r
    }

    #[test]
    fn the_show_runs_by_itself_and_is_left_as_it_was() {
        let mut s = Session::new(crate::rules::types::Comp::default());
        s.comp.layers[1].anims = serde_json::from_value(serde_json::json!({ "opacity": { "mode": "bpm", "beats": 4 } })).unwrap();
        s.trigger_cell(0, 0);
        s.trigger_cell(1, 0);
        let before = serde_json::to_value(&s.comp).unwrap();
        let clips = s.comp.decks[0].clips.iter().flatten().flatten().count();
        let mut r = runner(s);
        let quiet = (0..60).filter(|_| r.frame(1.0 / 60.0, Instant::now())).count();
        assert!(quiet > 30, "the grid is still busy: {quiet}");
        let shared = r.shared.clone();
        let show = shared.show.lock().unwrap();
        assert_eq!(serde_json::to_value(&show.session.comp).unwrap(), before);
        assert!((show.session.rt.clock - 1.0).abs() < 1e-9);
        assert!((show.session.rt.beat - show.session.comp.tempo.bpm / 60.0).abs() < 1e-6);
        assert_eq!(shared.pictures.lock().unwrap().len(), clips + 2);
        assert_eq!(*shared.error.lock().unwrap(), None);
    }

    fn light(r: &mut Runner, name: &str) -> f64 {
        let msg = crate::engine::core::FrameMsg { grab: Some(name.into()), ..Default::default() };
        let px = r.core.draw(&msg, &[]).unwrap().unwrap();
        px[8..].chunks(4).map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2])).sum::<u64>() as f64 / (px.len() as f64 / 4.0)
    }

    /// How red a buffer is at a place (0..1 from the top left).
    fn red(r: &mut Runner, name: &str, x: f64, y: f64) -> u8 {
        let msg = crate::engine::core::FrameMsg { grab: Some(name.into()), ..Default::default() };
        let px = r.core.draw(&msg, &[]).unwrap().unwrap();
        let size = |at: usize| u32::from_le_bytes(px[at..at + 4].try_into().unwrap()) as usize;
        let (w, h) = (size(0), size(4));
        px[8 + ((y * h as f64) as usize * w + (x * w as f64) as usize) * 4]
    }

    /// A red picture in the top left quarter of the composition.
    fn red_corner() -> Session {
        let mut s = Session::new(crate::rules::types::Comp::empty(&Default::default()));
        let mut clip = Clip::new(From::generator("Solid Color", 0.0), None);
        (clip.transform.scale, clip.transform.x, clip.transform.y) = (0.5, -s.comp.width / 4.0, -s.comp.height / 4.0);
        s.comp.decks[0].clips[0][0] = Some(clip);
        s.trigger_cell(0, 0);
        s
    }

    /// Run until `done` says so; whether it did within five seconds.
    fn until(r: &mut Runner, mut done: impl FnMut(&mut Runner) -> bool) -> bool {
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(5) {
            r.frame(1.0 / 60.0, Instant::now());
            if done(r) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        false
    }

    fn with(source: serde_json::Value) -> Session {
        let mut s = Session::new(crate::rules::types::Comp::empty(&Default::default()));
        s.comp.decks[0].clips[0][0] = Some(Clip::new(From::new(source), None));
        s
    }

    #[test]
    fn a_chosen_picture_stays_in_the_grid() {
        let dir = std::env::temp_dir().join(format!("arena-chosen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("tall.png").to_string_lossy().to_string();
        image::RgbaImage::from_pixel(90, 160, image::Rgba([77, 0, 0, 255])).save(&file).unwrap();
        let mut s = red_corner();
        let clip = s.comp.decks[0].clips[0][0].as_mut().unwrap();
        clip.thumb = Some(serde_json::json!({ "file": file }));
        let id = thumb_key(clip);
        let mut r = runner(s);
        // while the clip plays, and out to the edges
        assert!(until(&mut r, |r| r.core.targets.contains_key(&id) && red(r, &id, 0.02, 0.02) == 77 && red(r, &id, 0.98, 0.98) == 77));
        assert_eq!(red(&mut r, "comp", 0.25, 0.25), 255);
        assert!(until(&mut r, |r| r.frame(1.0 / 60.0, Instant::now())), "the grid never gets quiet");
        assert_eq!(red(&mut r, &id, 0.5, 0.5), 77);
        // and its own again
        r.shared.show.lock().unwrap().session.comp.decks[0].clips[0][0].as_mut().unwrap().thumb = None;
        assert!(until(&mut r, |r| red(r, &id, 0.5, 0.5) != 77));
        // one that isn't there is told, and doesn't hold up the others
        r.shared.show.lock().unwrap().session.comp.decks[0].clips[0][0].as_mut().unwrap().thumb = Some(serde_json::json!({ "file": "/not/there.png" }));
        assert!(until(&mut r, |r| r.frame(1.0 / 60.0, Instant::now()) && r.shared.error.lock().unwrap().is_some()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sixteen_bits_keep_what_a_dark_layer_has() {
        let dir = std::env::temp_dir().join(format!("arena-deep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ramp.png").to_string_lossy().to_string();
        image::RgbaImage::from_fn(1920, 1080, |x, _| image::Rgba([(x * 256 / 1920) as u8, 0, 0, 255])).save(&file).unwrap();
        // a layer at 4 %, made bright again by the composition's effects
        let mut s = with(serde_json::json!({ "type": "image", "path": file }));
        s.comp.layers[0].opacity = 0.04;
        s.comp.effects = (0..3).map(|_| crate::rules::types::Effect { values: vec![1.0], ..crate::rules::types::Effect::new("Exposure") }).collect();
        s.trigger_cell(0, 0);
        let mut r = runner(s);
        let steps = |r: &mut Runner| (0..256).map(|x| red(r, "comp", (f64::from(x) + 0.5) / 256.0, 0.5)).collect::<HashSet<u8>>().len();
        assert!(until(&mut r, |r| red(r, "comp", 0.99, 0.5) > red(r, "comp", 0.01, 0.5)));
        let flat = steps(&mut r);
        // switched while it runs, there and back
        r.shared.show.lock().unwrap().session.comp.bit_depth = 16;
        r.frame(1.0 / 60.0, Instant::now());
        let deep = steps(&mut r);
        r.shared.show.lock().unwrap().session.comp.bit_depth = 8;
        r.frame(1.0 / 60.0, Instant::now());
        assert_eq!(steps(&mut r), flat);
        assert!(flat < 20 && deep > 100, "{flat} steps with 8 bits, {deep} with 16");
        assert_eq!(*r.shared.error.lock().unwrap(), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stills_and_sequences_are_seen() {
        let dir = std::env::temp_dir().join(format!("arena-stock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // twenty pictures, each redder than the one before
        let files: Vec<String> = (0..20u8).map(|i| {
            let p = dir.join(format!("{i:02}.png")).to_string_lossy().to_string();
            image::RgbaImage::from_pixel(1280, 720, image::Rgba([20 + i * 10, 0, 0, 255])).save(&p).unwrap();
            p
        }).collect();

        let mut s = with(serde_json::json!({ "type": "image", "path": files[19] }));
        let id = s.comp.decks[0].clips[0][0].as_ref().unwrap().id.clone();
        s.trigger_cell(0, 0);
        let mut r = runner(s);
        assert!(until(&mut r, |r| red(r, "comp", 0.5, 0.5) == 210));
        assert_eq!(red(&mut r, &format!("thumb:{id}"), 0.5, 0.5), 210);

        let s = with(serde_json::json!({ "type": "image", "path": "/not/there.png" }));
        let mut r = runner(s);
        assert!(until(&mut r, |r| r.shared.show.lock().unwrap().files.get("/not/there.png").is_some_and(Option::is_none)));
        // the picture is there later on, and is asked for again
        let new = dir.join("late.png").to_string_lossy().to_string();
        r.shared.show.lock().unwrap().session.comp.decks[0].clips[0][0].as_mut().unwrap().source.set("path", new.clone());
        assert!(until(&mut r, |r| r.shared.show.lock().unwrap().files.contains_key(&new)));
        std::fs::copy(&files[9], &new).unwrap();
        r.shared.show.lock().unwrap().files.remove(&new);
        r.shared.show.lock().unwrap().session.trigger_cell(0, 0);
        assert!(until(&mut r, |r| red(r, "comp", 0.5, 0.5) == 110));

        let mut s = with(serde_json::json!({ "type": "sequence", "dir": dir.to_string_lossy(), "files": files, "fps": 10 }));
        s.trigger_cell(0, 0);
        let mut r = runner(s);
        assert!(until(&mut r, |r| red(r, "comp", 0.5, 0.5) > 0));
        // in order, none left out, and round again
        let mut seen: Vec<u8> = vec![];
        for _ in 0..150 {
            r.frame(1.0 / 60.0, Instant::now());
            let v = (red(&mut r, "comp", 0.5, 0.5) - 20) / 10;
            if seen.last() != Some(&v) {
                seen.push(v);
            }
        }
        assert!(seen.len() >= 24 && seen.windows(2).all(|w| w[1] == (w[0] + 1) % 20), "{seen:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn text_and_cameras_are_seen() {
        let mut s = with(serde_json::to_value(crate::rules::text::new_source("block")).unwrap());
        s.trigger_cell(0, 0);
        let mut r = runner(s);
        assert!(until(&mut r, |r| light(r, "comp") > 3.0));
        let before = light(&mut r, "comp");
        r.shared.show.lock().unwrap().session.comp.decks[0].clips[0][0].as_mut().unwrap().source.set("size", 3);
        assert!(until(&mut r, |r| light(r, "comp") > before * 3.0));

        // the Text Block effect lays words over a black picture
        let mut s = with(serde_json::json!({ "type": "gen", "gen": "Solid Color", "hue": 0, "scale": 1 }));
        s.comp.decks[0].clips[0][0].as_mut().unwrap().effects = vec![Effect::new("Text Block")];
        s.trigger_cell(0, 0);
        let mut r = runner(s);
        r.frame(1.0 / 60.0, Instant::now());
        let before = light(&mut r, "comp");
        assert!(until(&mut r, |r| light(r, "comp") > before + 3.0));

        // a camera: only when it plays, not for the grid
        let s = with(serde_json::json!({ "type": "camera", "label": "test:color=red:s=1280x720:r=30" }));
        let mut r = runner(s);
        for _ in 0..60 {
            r.frame(1.0 / 60.0, Instant::now());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!r.core.media.keys().any(|k| k.starts_with("camera:")), "it stays off");
        r.shared.show.lock().unwrap().session.trigger_cell(0, 0);
        assert!(until(&mut r, |r| red(r, "comp", 0.5, 0.5) > 200));
        assert_eq!(*r.shared.error.lock().unwrap(), None);

        // the bar at the top of a browser window can be cut off
        let mut s = with(serde_json::json!({ "type": "camera", "label": "test:color=red:s=1280x720:r=30,drawbox=y=0:w=1280:h=72:color=blue:t=fill" }));
        s.comp.decks[0].clips[0][0].as_mut().unwrap().transform.fit = "Stretch".into();
        s.trigger_cell(0, 0);
        let mut r = runner(s);
        assert!(until(&mut r, |r| red(r, "comp", 0.5, 0.5) > 200) && red(&mut r, "comp", 0.5, 0.05) < 60);
        r.shared.show.lock().unwrap().session.comp.decks[0].clips[0][0].as_mut().unwrap().source.set("top", 0.11);
        assert!(until(&mut r, |r| red(r, "comp", 0.5, 0.05) > 200));
    }

    #[test]
    fn the_editor_shows_the_finished_screen_and_the_input() {
        use crate::rules::output::{Slice, SliceSource};
        let mut s = red_corner();
        let mut wall = Screen::new(0, &s.comp, "Output");
        // the red quarter goes to the bottom right of a screen of another shape
        (wall.width, wall.height) = (1000.0, 3000.0);
        wall.slices[0] = Slice { input: [0.0, 0.0, s.comp.width / 2.0, s.comp.height / 2.0], corners: [[500.0, 1500.0], [1000.0, 1500.0], [1000.0, 3000.0], [500.0, 3000.0]], ..Slice::default() };
        let mut other = Screen::new(1, &s.comp, "Output");
        other.slices[0].source = SliceSource { kind: "screen".into(), id: Some(wall.id.clone()) };
        s.screens = vec![wall, other];
        let mut r = runner(s);
        let mut look = |view: Option<View>| {
            r.shared.show.lock().unwrap().view = view;
            r.frame(1.0 / 60.0, Instant::now());
            let there = r.shared.pictures.lock().unwrap().contains_key("edit");
            there.then(|| [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)].map(|(x, y)| red(&mut r, "edit", x, y) > 60))
        };
        let (top, bottom) = ([true, false, false, false], [false, false, false, true]);
        assert_eq!(look(Some(View { screen: 0, slice: Some(0), input: true })), Some(top));
        assert_eq!(look(Some(View { screen: 0, slice: Some(0), input: false })), Some(bottom));
        assert_eq!(look(Some(View { screen: 1, slice: Some(0), input: true })), Some(bottom), "the input is the other screen");
        assert_eq!(look(Some(View { screen: 1, slice: Some(0), input: false })), Some(bottom));
        assert_eq!(look(Some(View { screen: 9, slice: None, input: false })), None);
        assert_eq!(look(None), None, "nothing is drawn for a closed editor");
    }

    #[test]
    fn the_lights_get_the_colours_under_them() {
        let mut s = red_corner();
        let mut l = Screen::new(0, &s.comp, "DMX");
        let par = s.settings.fixture_types[0].clone();
        let (w, h) = (s.comp.width, s.comp.height);
        l.fixtures = [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75)].iter().enumerate().map(|(i, (x, y))| crate::rules::output::Fixture { x: w * x - 10.0, y: h * y - 10.0, w: 20.0, h: 20.0, address: 1 + i * 3, ..crate::rules::dmx::new_fixture(&par, i, w, h) }).collect();
        s.screens = vec![l];
        let mut r = runner(s);
        let shared = r.shared.clone();
        let mut run = |on: bool| {
            shared.show.lock().unwrap().session.settings.dmx.output = on;
            for _ in 0..30 {
                r.frame(1.0 / 60.0, Instant::now());
                std::thread::sleep(Duration::from_millis(5));
            }
            shared.lights.lock().unwrap().clone()
        };
        assert_eq!(run(false), None);
        let px = run(true).expect("the picture comes back");
        let dmx = crate::control::light(&shared.show.lock().unwrap().session, &px);
        let d = &dmx[0].data;
        assert!(d[0] > 20 && d[1] == 0 && d[3..9].iter().all(|v| *v == 0), "{:?}", &d[..9]);
        assert_eq!(run(false), None);
    }

    fn news(r: &mut Runner) -> crate::record::News {
        assert!(until(r, |r| !r.shared.record.news.lock().unwrap().is_empty()), "nothing came of it");
        r.shared.record.news.lock().unwrap().remove(0)
    }

    fn order(r: &Runner, o: Order) {
        r.shared.record.orders.lock().unwrap().push(o);
    }

    #[test]
    fn the_output_window_shows_the_marks() {
        let mut r = runner(red_corner());
        r.shared.show.lock().unwrap().session.settings.output = crate::rules::settings::Marks { fps: true, info: true, ..Default::default() };
        r.frame(1.0 / 60.0, Instant::now());
        let texts = vec!["60 fps".to_string(), "Composition  1280 × 720".into(), "Display 2560 × 1440  (window 960 × 540)".into()];
        r.shared.places.lock().unwrap().insert("w".into(), (1.0, (2560, 1440)));
        r.label(vec![("w".into(), texts)], Instant::now());
        r.core.window_picture("comp", "w", 960, 540);
        let msg = crate::engine::core::FrameMsg { grab: Some("window".into()), ..Default::default() };
        let px = r.core.draw(&msg, &[]).unwrap().unwrap()[8..].to_vec();
        if let Some(p) = std::env::var_os("ARENA_MARKS_OUT") {
            image::RgbaImage::from_raw(960, 540, px.clone()).unwrap().save(p).unwrap();
        }
        let mint = |y: usize| (0..960).filter(|x| px[(y * 960 + x) * 4..][..3] == [0x81, 0xfe, 0xd2]).count();
        assert!((16..92).filter(|y| mint(*y) > 0).count() > 30, "three lines of text");
        assert_eq!((92..540).chain(0..16).map(mint).sum::<usize>(), 0);
        // none any more
        r.label(vec![("w".into(), vec![])], Instant::now());
        assert!(r.core.labels.is_empty());
        // the test card also goes over the composition itself
        let card = |r: &mut Runner| {
            let show = r.shared.show.lock().unwrap();
            let Session { comp, rt, screens, .. } = &show.session;
            let mut wanted = Wanted { files: &show.files, video: vec![], unknown: vec![], stock: &mut r.stock, comp: (1280.0, 720.0), bps: 2.0 };
            let mut c = Composer::new(comp, rt, screens, &r.shaders, &mut wanted);
            let whole = c.composition(1280, 720);
            c.card(&whole);
            let (msg, blob) = c.finish();
            r.core.draw(&msg, &blob).unwrap();
        };
        card(&mut r);
        assert!(light(&mut r, "card") > light(&mut r, "comp") + 5.0);
    }

    fn unpacked(file: &std::path::Path, how: &[&str]) -> Vec<u8> {
        let out = std::process::Command::new(crate::find_ffmpeg().unwrap()).args(["-loglevel", "error", "-i"]).arg(file).args(how).arg("-").output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        out.stdout
    }

    /// A clip with a flash and a click at every whole second is played and recorded as in the app, at real speed.
    #[test]
    fn a_recording_has_picture_and_sound_together() {
        let ffmpeg = crate::find_ffmpeg().expect("the ffmpeg helper");
        let dir = std::env::temp_dir().join(format!("arena-record-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("clip.mov");
        let made = crate::helper(ffmpeg).args(["-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=black:s=320x180:r=60:d=8,drawbox=t=fill:color=white:enable='lt(mod(t,1),0.2)'", "-f", "lavfi", "-i", "aevalsrc='if(lt(mod(t,1),0.05),0.8*sin(6283*t),0)':s=48000:d=8", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "pcm_s16le"]).arg(&clip).status().unwrap();
        assert!(made.success());
        let mut s = with(serde_json::json!({ "type": "video", "path": clip.to_string_lossy() }));
        (s.comp.width, s.comp.height) = (320.0, 180.0);
        s.trigger_cell(0, 0);
        let mut r = runner(s);

        // a sound card that nobody hears, 12 ms behind
        let (link, off) = (r.shared.sound.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let stop = off.clone();
        let card = std::thread::spawn(move || {
            let (mut p, began, mut n) = (sound::Player::new(link), Instant::now(), 0u32);
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                let at = began + Duration::from_secs_f64(f64::from(n) * 480.0 / 48000.0);
                std::thread::sleep(at.saturating_duration_since(Instant::now()));
                p.play(&mut |_| (), 480, at + Duration::from_millis(12), 48000.0);
                n += 1;
            }
        });
        let run = |r: &mut Runner, seconds: f64| {
            let (began, mut last) = (Instant::now(), Instant::now());
            while began.elapsed().as_secs_f64() < seconds {
                std::thread::sleep(Duration::from_millis(16).saturating_sub(last.elapsed()));
                let now = Instant::now();
                r.frame((now - last).as_secs_f64(), now);
                last = now;
            }
        };
        run(&mut r, 0.6);
        order(&r, Order::Start(record::Movie { path: dir.join("out.mp4"), preview: false, bits: 4_000_000, sound: true }));
        let from = Instant::now();
        run(&mut r, 3.5);
        order(&r, Order::Stop);
        let long = from.elapsed().as_secs_f64();
        run(&mut r, 0.1);
        let n = news(&mut r);
        off.store(true, std::sync::atomic::Ordering::Relaxed);
        card.join().unwrap();
        let file = n.file.unwrap();
        assert_eq!(*r.shared.record.state.lock().unwrap(), record::State::Off);

        let grey = unpacked(&file, &["-f", "rawvideo", "-pix_fmt", "gray"]);
        let white: Vec<bool> = grey.chunks(320 * 180).map(|f| f[90 * 320 + 160] > 128).collect();
        let flashes: Vec<f64> = white.windows(2).enumerate().filter(|(_, w)| !w[0] && w[1]).map(|(i, _)| (i + 1) as f64 / record::FPS).collect();
        let sound: Vec<f32> = unpacked(&file, &["-f", "f32le", "-ac", "1", "-ar", "48000"]).chunks(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
        let mut clicks: Vec<f64> = vec![];
        for t in sound.iter().enumerate().filter(|(_, v)| v.abs() > 0.2).map(|(i, _)| i as f64 / 48000.0) {
            if clicks.last().is_none_or(|l| t - l > 0.5) {
                clicks.push(t);
            }
        }
        println!("{long:.3} s: {} pictures, {:.3} s of sound; flashes {flashes:.3?}, clicks {clicks:.4?}", white.len(), sound.len() as f64 / 48000.0);
        assert!((white.len() as f64 / record::FPS - long).abs() < 0.1 && (sound.len() as f64 / 48000.0 - long).abs() < 0.1);
        assert!(flashes.len() >= 3 && flashes.len() == clicks.len());
        assert!(flashes.iter().zip(&clicks).all(|(f, c)| (f - c).abs() < 0.04));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_recording_and_the_snapshots_have_the_right_colours() {
        right_colours(8);
        right_colours(16);
    }

    fn right_colours(bits: u32) {
        let dir = std::env::temp_dir().join(format!("arena-shots-{}", std::process::id()));
        // an orange picture that lets half of the black behind it through, in the left half
        let path = dir.join("half.png");
        std::fs::create_dir_all(&dir).unwrap();
        image::RgbaImage::from_fn(640, 360, |x, _| image::Rgba(if x < 320 { [240, 120, 40, 128] } else { [0, 0, 0, 0] })).save(&path).unwrap();
        let mut s = with(serde_json::json!({ "type": "image", "path": path.to_string_lossy() }));
        (s.comp.width, s.comp.height) = (642.0, 361.0); // not a size a video can have
        s.comp.bit_depth = bits;
        s.trigger_cell(0, 0);
        let mut r = runner(s);
        assert!(until(&mut r, |r| red(r, "comp", 0.25, 0.5) == 120));
        order(&r, Order::Start(record::Movie { path: dir.join("a.mp4"), preview: false, bits: 24_000_000, sound: false }));
        let began = Instant::now();
        until(&mut r, |_| began.elapsed() > Duration::from_millis(400));
        order(&r, Order::Stop);
        let n = news(&mut r);
        assert_eq!(n.what, What::Movie);
        let px = unpacked(&n.file.unwrap(), &["-vf", "scale=in_color_matrix=bt709", "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24"]);
        assert_eq!(px.len(), 642 * 360 * 3);
        let at = |x: usize| px[(180 * 642 + x) * 3..][..3].to_vec();
        let near = |a: &[u8], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3);
        assert!(near(&at(160), [120, 60, 20]) && near(&at(500), [0; 3]), "{:?} {:?}", at(160), at(500));

        order(&r, Order::Shot(None, dir.join("out.png")));
        order(&r, Order::Shot(Some((0, 0)), dir.join("clip.png")));
        for _ in 0..2 {
            let n = news(&mut r);
            let img = image::open(n.file.unwrap()).unwrap().to_rgba8();
            assert_eq!(img.dimensions(), (642, 361));
            let (left, right) = (img.get_pixel(160, 180).0, img.get_pixel(500, 180).0);
            if n.what == What::Output {
                assert_eq!((left, right), ([120, 60, 20, 255], [0, 0, 0, 255]));
            } else {
                assert!(near(&left[..3], [240, 120, 40]) && left[3] == 128 && right[3] == 0, "{left:?} {right:?}");
            }
        }
        // no clip there, and a folder that can't be
        order(&r, Order::Shot(Some((1, 1)), dir.join("none.png")));
        assert!(news(&mut r).file.is_err());
        order(&r, Order::Start(record::Movie { path: path.join("no/a.mp4"), preview: false, bits: 4_000_000, sound: true }));
        assert!(news(&mut r).file.is_err());
        assert_eq!(*r.shared.record.state.lock().unwrap(), record::State::Off);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// ARENA_HQ_FILES="a.mov:b.mov" ARENA_FFMPEG=/path/to/ffmpeg: High Quality DXV on the graphics card against the colours
    /// worked out here from ffmpeg's brightness and colour planes.
    #[test]
    #[ignore = "needs High Quality DXV files: see above"]
    fn high_quality_dxv_has_its_colours() {
        for f in std::env::var("ARENA_HQ_FILES").unwrap().split(':') {
            let info = video_info(f, true).unwrap();
            assert_eq!(info.how, "dxv");
            let (w, h) = (info.width as usize, info.height as usize);
            let mut s = with(serde_json::json!({ "type": "video", "path": f }));
            (s.comp.width, s.comp.height) = (w as f64, h as f64);
            s.trigger_cell(0, 0);
            s.comp.decks[0].clips[0][0].as_mut().unwrap().direction = 0;
            let mut r = runner(s);
            assert!(until(&mut r, |r| r.core.videos.values().any(|p| p.last == 0) && light(r, "comp") > 0.0));
            let msg = crate::engine::core::FrameMsg { grab: Some("comp".into()), ..Default::default() };
            let ours = r.core.draw(&msg, &[]).unwrap().unwrap()[8..].to_vec();
            let read = |kind: &str| std::process::Command::new(std::env::var("ARENA_FFMPEG").unwrap()).args(["-loglevel", "error", "-i", f, "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", kind, "-"]).output().unwrap().stdout;
            let (yuv, rgba) = (read(if info.alpha { "yuva420p" } else { "yuv420p" }), read("rgba"));
            let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
            let (mut diff, mut old, mut brighter) = (0, 0, 0);
            for (y, x) in (0..h).flat_map(|y| (0..w).map(move |x| (y, x))) {
                let i = y * w + x;
                let c = |plane: usize| i32::from(yuv[w * h + plane * cw * ch + y / 2 * cw + x / 2]) - 128;
                let (l, cg, co) = (i32::from(yuv[i]), c(0), c(1));
                let a = if info.alpha { i32::from(yuv[w * h + 2 * cw * ch + i]) } else { 255 };
                let right = [l + co - cg, l + cg, l - co - cg].map(|v| v.clamp(0, 255));
                brighter += i32::from(right.iter().any(|v| *v > a + 3));
                for (k, v) in right.iter().enumerate() {
                    diff += (i32::from(ours[i * 4 + k]) - v).abs();
                    old += (i32::from(rgba[i * 4 + k]) - v).abs();
                }
            }
            let n = (w * h * 3) as f64;
            println!("{f}: off by {:.2} on average; the same picture by way of ffmpeg's RGB: {:.2}; brighter than its alpha: {:.2}%", f64::from(diff) / n, f64::from(old) / n, f64::from(brighter) / n * 300.0);
            if let Ok(dir) = std::env::var("ARENA_HQ_OUT") {
                let name = std::path::Path::new(f).file_stem().unwrap().to_string_lossy().to_string();
                for (k, px) in [("ours", ours), ("ffmpeg", rgba)] {
                    image::RgbaImage::from_raw(w as u32, h as u32, px).unwrap().save(format!("{dir}/{name}-{k}.png")).unwrap();
                }
            }
            // hard edges of the test card are softer: the colour has half the size
            assert!(f64::from(diff) / n < 4.0, "{f}");
        }
    }

    /// ARENA_VIDEO_FILES="a.mp4:b.mov": the preview of a clip that isn't playing, for each file.
    #[test]
    #[ignore = "needs video files: see above"]
    fn a_clip_that_is_not_playing_shows_in_the_preview() {
        let files = std::env::var("ARENA_VIDEO_FILES").unwrap();
        for f in files.split(':') {
            let mut s = Session::new(crate::rules::types::Comp::empty(&Default::default()));
            s.comp.decks[0].clips[0][0] = Some(Clip::new(From::new(serde_json::json!({ "type": "video", "path": f })), None));
            s.select(Selection::Clip(0, 0));
            let mut r = runner(s);
            let seen: Vec<String> = (0..40).map(|_| {
                r.frame(1.0 / 60.0, Instant::now());
                std::thread::sleep(Duration::from_millis(10));
                format!("{:.0}", light(&mut r, "preview"))
            }).collect();
            println!("{f}: {}", seen.join(" "));
            assert!(light(&mut r, "preview") > 1.0, "{f} is black");
        }
    }

    /// ARENA_VIDEO_FILES="a.mp4:b.mov" ARENA_FFMPEG=/path/to/ffmpeg: every file gets its picture in the grid and is
    /// closed again; a file that isn't there is told and doesn't stop the others.
    #[test]
    #[ignore = "needs video files: see above"]
    fn video_files_get_their_picture() {
        let mut s = Session::new(crate::rules::types::Comp::empty(&Default::default()));
        let files = std::env::var("ARENA_VIDEO_FILES").unwrap();
        let names: Vec<&str> = std::iter::once("/not/there.mov").chain(files.split(':')).collect();
        for (i, f) in names.iter().enumerate() {
            s.comp.decks[0].clips[0][i] = Some(Clip::new(From::new(serde_json::json!({ "type": "video", "path": f })), None));
        }
        let mut r = runner(s);
        let began = Instant::now();
        let mut longest = Duration::ZERO;
        loop {
            let start = Instant::now();
            let quiet = r.frame(1.0 / 60.0, start);
            longest = longest.max(start.elapsed());
            if quiet || began.elapsed() > Duration::from_secs(30) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("all pictures after {:.2} s, longest frame {:.1} ms", began.elapsed().as_secs_f32(), longest.as_secs_f32() * 1000.0);
        assert!(began.elapsed() < THUMB_WAIT, "a picture never came");
        r.frame(1.0 / 60.0, Instant::now());
        assert!(r.core.videos.is_empty() && r.core.pipes.is_empty());
        assert!(r.shared.error.lock().unwrap().as_ref().unwrap().contains("/not/there.mov"));
        let shared = r.shared.clone();
        let show = shared.show.lock().unwrap();
        for c in show.session.comp.decks[0].clips[0].iter().flatten().skip(1) {
            let light = light(&mut r, &thumb_key(c));
            println!("{}: mean light {light:.1}", c.name);
            assert!(light > 1.0, "{} is black", c.name);
        }
    }
}
