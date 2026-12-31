//! Pictures that don't come from video files: stills, image sequences, drawn text and cameras. They are made on threads
//! of their own and kept on the graphics card, so that neither a large photo nor a slow drive holds up the output.
use crate::camera::{Camera, Shot};
use crate::engine::core::Core;
use crate::engine::media::VideoInfo;
use crate::rules::types::{Clip, Effect, Source};
use crate::still::{self, Still};
use crate::words::{self, Pen, Words};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Bytes of pictures kept on the graphics card; the ones used longest ago go first.
const KEEP: usize = 768 << 20;
/// Bytes of an image sequence that are read ahead, and the most pictures.
const AHEAD: (usize, usize) = (256 << 20, 12);
/// Text and cameras that haven't been needed for this long go.
const DROP_AFTER: Duration = Duration::from_secs(10);
/// Pictures handed to the graphics card in one frame.
const UPLOADS: usize = 3;
const READERS: usize = 4;
const WRITERS: usize = 2;

// ---------- threads ----------
struct Queue<J> {
    todo: VecDeque<(String, J)>,
    busy: HashSet<String>,
}

/// Threads that carry out jobs with a name. The list of jobs is made anew every frame, most urgent first.
struct Pool<J, R> {
    queue: Arc<(Mutex<Queue<J>>, Condvar)>,
    done: Receiver<(String, R)>,
}

impl<J: Send + 'static, R: Send + 'static> Pool<J, R> {
    fn new<F: FnMut(J) -> R + Send + 'static>(name: &str, threads: usize, make: impl Fn() -> F) -> Self {
        let queue = Arc::new((Mutex::new(Queue::<J> { todo: VecDeque::new(), busy: HashSet::new() }), Condvar::new()));
        let (tx, done) = mpsc::channel();
        for _ in 0..threads {
            let (queue, tx, mut work) = (queue.clone(), tx.clone(), make());
            std::thread::Builder::new().name(name.into()).spawn(move || loop {
                let (name, job) = {
                    let mut q = queue.0.lock().unwrap();
                    loop {
                        if let Some(j) = q.todo.pop_front() {
                            q.busy.insert(j.0.clone());
                            break j;
                        }
                        q = queue.1.wait(q).unwrap();
                    }
                };
                if tx.send((name, work(job))).is_err() {
                    return;
                }
            }).expect("a thread starts");
        }
        Pool { queue, done }
    }

    /// Replaces what hasn't been started yet.
    fn ask(&self, jobs: Vec<(String, J)>) {
        let mut q = self.queue.0.lock().unwrap();
        if jobs.is_empty() && q.todo.is_empty() {
            return;
        }
        q.todo = jobs.into_iter().filter(|j| !q.busy.contains(&j.0)).collect();
        self.queue.1.notify_all();
    }

    fn take(&self) -> Option<(String, R)> {
        let r = self.done.try_recv().ok()?;
        self.queue.0.lock().unwrap().busy.remove(&r.0);
        Some(r)
    }
}

// ---------- the stock ----------
struct Held {
    w: f64,
    h: f64,
    bytes: usize,
    used: Instant,
}

struct Text {
    drawn: Option<Words>,
    used: Instant,
}

/// Where an image sequence is.
struct Place {
    index: usize,
    /// Pictures from one to the next; negative backwards.
    step: isize,
    shown: Option<String>,
    used: Instant,
}

struct Cut {
    size: Option<(f64, f64)>,
    /// It shows the newest picture.
    fresh: bool,
    used: Instant,
}

struct Live {
    camera: Camera,
    last: Option<Shot>,
    /// The pictures made of it, by how much is cut off at the top (thousandths).
    cuts: HashMap<u32, Cut>,
    used: Instant,
    told: Option<String>,
}

pub struct Stock {
    ffmpeg: Option<PathBuf>,
    files: Pool<String, Result<Still, String>>,
    text: Pool<Words, (Words, Vec<u8>)>,
    stills: HashMap<String, Held>,
    broken: HashSet<String>,
    texts: HashMap<String, Text>,
    places: HashMap<String, Place>,
    cameras: HashMap<String, Live>,
    /// Which folder a picture of a sequence belongs to.
    folder: HashMap<String, String>,
    now: Instant,
    /// What this frame needs: pictures by how urgent they are, and text.
    wanted: Vec<(usize, String)>,
    write: Vec<(String, Words)>,
}

/// What became of a file: its name in the list of files.
pub type News = (String, Result<VideoInfo, String>);
type Files = HashMap<String, Option<VideoInfo>>;

const GRID: &str = "thumb:";

fn still_id(path: &str) -> String {
    format!("still:{path}")
}

fn camera_id(name: &str, cut: u32) -> String {
    format!("camera:{name}\u{1}{cut}")
}

fn files_of(s: &Source) -> &[Value] {
    s.0.get("files").and_then(Value::as_array).map_or(&[], |v| v)
}

fn index(count: usize, pos: f64) -> usize {
    ((pos.max(0.0) * count as f64) as usize).min(count.saturating_sub(1))
}

impl Stock {
    pub fn new(ffmpeg: Option<PathBuf>, max: u32) -> Stock {
        Stock {
            ffmpeg,
            files: Pool::new("pictures", READERS, || move |path: String| still::read(&path, max)),
            text: Pool::new("text", WRITERS, || {
                let mut pen = Pen::default();
                move |job: Words| {
                    let px = words::draw(&mut pen, &job);
                    (job, px)
                }
            }),
            stills: HashMap::new(),
            broken: HashSet::new(),
            texts: HashMap::new(),
            places: HashMap::new(),
            cameras: HashMap::new(),
            folder: HashMap::new(),
            now: Instant::now(),
            wanted: vec![],
            write: vec![],
        }
    }

    /// Begin a frame: hand what is finished to the graphics card.
    pub fn arrive(&mut self, core: &mut Core, now: Instant) -> Vec<News> {
        self.now = now;
        let mut news = vec![];
        while let Some((id, (job, px))) = self.text.take() {
            core.put(&id, job.w, job.h, &px);
            self.texts.entry(id).or_insert(Text { drawn: None, used: now }).drawn = Some(job);
        }
        for _ in 0..UPLOADS {
            let Some((path, r)) = self.files.take() else { break };
            let name = self.folder.get(&path).unwrap_or(&path).clone();
            match r {
                Ok(s) => {
                    core.put(&still_id(&path), s.w, s.h, &s.data);
                    self.stills.insert(path, Held { w: s.width.into(), h: s.height.into(), bytes: s.data.len(), used: now });
                    news.push((name, Ok(VideoInfo { width: s.width, height: s.height, duration: 0.0, fps: 0.0, frames: 0, alpha: false, how: "picture" })));
                }
                Err(e) => {
                    self.broken.insert(path);
                    news.push((name, Err(e)));
                }
            }
        }
        for (name, live) in &mut self.cameras {
            if let Some(s) = live.camera.take() {
                live.last = Some(s);
                live.cuts.values_mut().for_each(|c| c.fresh = false);
            }
            let Some(s) = &live.last else { continue };
            for (cut, c) in live.cuts.iter_mut().filter(|c| !c.1.fresh) {
                let off = s.h * cut / 1000;
                core.put(&camera_id(name, *cut), s.w, s.h - off, &s.data[(off * s.w * 4) as usize..]);
                (c.size, c.fresh) = (Some((s.w.into(), (s.h - off).into())), true);
            }
        }
        news
    }

    /// The page of a link clip stays open: it takes a while to load. `plays` with its volume while the clip is running.
    pub fn page(&mut self, label: &str, plays: Option<f64>) {
        if !self.cameras.contains_key(label) {
            let Some(ffmpeg) = self.ffmpeg.clone() else { return };
            self.cameras.insert(label.into(), Live { camera: Camera::open(ffmpeg, label), last: None, cuts: HashMap::new(), used: self.now, told: None });
        }
        let live = self.cameras.get_mut(label).expect("it is there");
        live.used = self.now;
        live.camera.page(plays.is_some(), plays.unwrap_or(0.0));
    }

    /// Cameras that have something to complain about, each complaint once.
    pub fn trouble(&mut self) -> Option<String> {
        self.cameras.iter_mut().find_map(|(name, live)| {
            let e = live.camera.error();
            let new = e != live.told;
            live.told.clone_from(&e);
            e.filter(|_| new).map(|e| format!("{}: {e}", if name.is_empty() { "Camera" } else { name }))
        })
    }

    /// The picture of a clip: its name in the engine and its size.
    pub fn clip(&mut self, clip: &Clip, pos: f64, words: impl FnOnce() -> Words, files: &Files) -> Option<(String, f64, f64)> {
        let s = &clip.source;
        match s.str("type") {
            "image" => {
                let path = s.str("path");
                self.fresh(path, [path], files);
                self.still(path, 0)
            }
            "sequence" => self.sequence(clip, pos, files),
            "text" => {
                let words = words();
                let (w, h) = (words.w.into(), words.h.into());
                self.words(&clip.id, words).then(|| (clip.id.clone(), w, h))
            }
            "camera" => {
                let name = s.str("label");
                if !self.cameras.contains_key(name) {
                    // a camera isn't switched on for its picture in the grid
                    let ffmpeg = self.ffmpeg.clone().filter(|_| !clip.id.starts_with(GRID))?;
                    self.cameras.insert(name.into(), Live { camera: Camera::open(ffmpeg, name), last: None, cuts: HashMap::new(), used: self.now, told: None });
                }
                let live = self.cameras.get_mut(name)?;
                let cut = (s.num("top").unwrap_or(0.0).clamp(0.0, 0.9) * 1000.0) as u32;
                if !clip.id.starts_with(GRID) {
                    live.used = self.now;
                    live.cuts.entry(cut).or_insert(Cut { size: None, fresh: false, used: self.now }).used = self.now;
                }
                // while it is being changed: the one before, until the new one is there
                let there = |c: &u32| live.cuts.get(c)?.size.map(|(w, h)| (camera_id(name, *c), w, h));
                there(&cut).or_else(|| there(live.cuts.iter().filter(|c| c.1.size.is_some()).max_by_key(|c| c.1.used)?.0))
            }
            _ => None,
        }
    }

    /// Forget pictures whose file isn't in the list: it is new, or to be read again.
    fn fresh<'a>(&mut self, name: &str, paths: impl IntoIterator<Item = &'a str>, files: &Files) {
        if !files.contains_key(name) {
            for p in paths {
                self.stills.remove(p);
                self.broken.remove(p);
            }
        }
    }

    fn still(&mut self, path: &str, urgent: usize) -> Option<(String, f64, f64)> {
        if let Some(s) = self.stills.get_mut(path) {
            s.used = self.now;
            return Some((still_id(path), s.w, s.h));
        }
        if !self.broken.contains(path) && !path.is_empty() {
            self.wanted.push((urgent, path.into()));
        }
        None
    }

    fn sequence(&mut self, clip: &Clip, pos: f64, files: &Files) -> Option<(String, f64, f64)> {
        let (list, dir) = (files_of(&clip.source), clip.source.str("dir"));
        let n = list.len();
        let path = |i: usize| list[i].as_str().unwrap_or("");
        if n == 0 {
            return None;
        }
        self.fresh(dir, (0..n).map(path), files);
        let i = index(n, pos);
        let (now, still) = (self.now, clip.id.starts_with(GRID));
        let p = self.places.entry(clip.id.clone()).or_insert(Place { index: i, step: 1, shown: None, used: now });
        p.used = now;
        if p.index != i {
            // the shorter way round
            let (n, d) = (n as isize, i as isize - p.index as isize);
            let d = (d + n / 2).rem_euclid(n) - n / 2;
            p.step = if d == 0 { 1 } else { d.clamp(-4, 4) };
            p.index = i;
        }
        let (step, shown) = (p.step, p.shown.clone());
        let found = self.still(path(i), 0);
        self.folder.insert(path(i).into(), dir.into());
        if !still {
            let size = self.stills.get(path(i)).or_else(|| self.stills.get(shown.as_deref()?)).map_or(8 << 20, |s| s.bytes.max(1));
            for k in 1..=(AHEAD.0 / size).clamp(1, AHEAD.1).min(n - 1) {
                let j = (i as isize + step * k as isize).rem_euclid(n as isize) as usize;
                self.still(path(j), k);
                self.folder.insert(path(j).into(), dir.into());
            }
        }
        if found.is_some() {
            self.places.get_mut(&clip.id)?.shown = Some(path(i).into());
            return found;
        }
        // not there yet, or broken: the one before stays
        let shown = shown?;
        let s = self.stills.get_mut(&shown)?;
        s.used = now;
        Some((still_id(&shown), s.w, s.h))
    }

    /// Text into a picture of its own. False while there is none.
    fn words(&mut self, id: &str, want: Words) -> bool {
        let t = self.texts.entry(id.into()).or_insert(Text { drawn: None, used: self.now });
        t.used = self.now;
        let same = t.drawn.as_ref().is_some_and(|d| {
            let still = Words { time: d.time, beat: d.beat, bps: d.bps, pos: d.pos, ..want.clone() };
            if want.moves() { *d == want } else { *d == still }
        });
        if !same && self.write.iter().all(|w| w.0 != id) {
            self.write.push((id.into(), want));
        }
        t.drawn.is_some()
    }

    /// The words of a Text Block effect: size, x, y and opacity.
    pub fn effect(&mut self, e: &Effect, v: [f64; 4], w: u32, h: u32) -> Option<String> {
        let get = |k: &str| e.extra.get(k).cloned().unwrap_or(Value::Null);
        let source = Source::new(json!({
            "type": "text", "kind": "block", "text": get("text"), "font": get("font"), "style": get("style"), "color": get("color"), "align": get("align"),
            "size": v[0], "posX": v[1], "posY": v[2], "opacity": v[3],
        }));
        let id = format!("fx:{}:{w}", e.id);
        let words = Words { source, anims: Default::default(), w, h, unit: f64::from(h) / 720.0, time: 0.0, beat: 0.0, bps: 0.0, pos: 0.0 };
        self.words(&id, words).then_some(id)
    }

    /// Whether the picture of a clip that isn't playing is as good as it gets.
    pub fn there(&self, clip: &Clip) -> bool {
        let known = |p: &str| p.is_empty() || self.stills.contains_key(p) || self.broken.contains(p);
        let s = &clip.source;
        let text = |id: &str| self.texts.get(id).is_none_or(|t| t.drawn.is_some()) && self.write.iter().all(|w| w.0 != id);
        let own = match s.str("type") {
            "image" => known(s.str("path")),
            "sequence" => {
                let list = files_of(s);
                let at = clip.thumb.as_ref().and_then(|t| t.get("pos")).and_then(Value::as_f64).unwrap_or(0.2);
                list.get(index(list.len(), at)).and_then(Value::as_str).is_none_or(known)
            }
            "text" => text(&clip.id),
            _ => true,
        };
        own && self.write.iter().all(|w| !clip.effects.iter().any(|e| w.0.starts_with(&format!("fx:{}:", e.id))))
    }

    /// End a frame: put the threads to work and clear away what isn't needed.
    pub fn work(&mut self, core: &mut Core) {
        let mut list = std::mem::take(&mut self.wanted);
        list.sort_by_key(|w| w.0);
        let mut seen = HashSet::new();
        self.files.ask(list.into_iter().filter(|w| seen.insert(w.1.clone())).map(|w| (w.1.clone(), w.1)).collect());
        self.text.ask(std::mem::take(&mut self.write));

        let now = self.now;
        let old = |used: Instant| now.duration_since(used) > DROP_AFTER;
        self.texts.retain(|_, t| !old(t.used));
        self.places.retain(|_, p| !old(p.used));
        self.cameras.retain(|_, c| !old(c.used));
        for c in self.cameras.values_mut() {
            c.cuts.retain(|_, c| self.now.duration_since(c.used) < Duration::from_secs(1));
        }
        let mut bytes: usize = self.stills.values().map(|s| s.bytes).sum();
        if bytes > KEEP {
            let mut by_age: Vec<_> = self.stills.iter().filter(|s| s.1.used != now).map(|(p, s)| (s.used, s.bytes, p.clone())).collect();
            by_age.sort();
            for (_, size, path) in by_age {
                if bytes <= KEEP {
                    break;
                }
                bytes -= size;
                self.stills.remove(&path);
                self.folder.remove(&path);
            }
        }
        core.keep(|id| match id.split_once(':') {
            Some(("still", path)) => self.stills.contains_key(path),
            Some(("camera", name)) => name.rsplit_once('\u{1}').is_some_and(|(n, cut)| self.cameras.get(n).is_some_and(|l| cut.parse().is_ok_and(|c| l.cuts.contains_key(&c)))),
            _ => self.texts.contains_key(id),
        });
    }
}
