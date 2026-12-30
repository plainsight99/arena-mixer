//! Reads the frames of a playing file before they are needed, on a thread of its own: a drive that pauses for a moment
//! must not hold up the output.
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// How far to read ahead: this many seconds, but no more than this many bytes.
const SECONDS: f64 = 1.5;
const BYTES: usize = 64 << 20;
/// After a jump the frame is not there yet. A drive usually has it within this time, and nothing is seen of it.
const PATIENCE: Duration = Duration::from_millis(4);

struct State {
    /// The frame that is needed next, and which way the clip plays.
    next: usize,
    back: bool,
    ready: HashMap<usize, Vec<u8>>,
    error: Option<String>,
    closed: bool,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    /// Frames in the file, and how many of them to have ready.
    count: usize,
    ahead: usize,
}

impl Shared {
    fn step(&self, from: usize, by: usize, back: bool) -> usize {
        (from + if back { self.count - by % self.count } else { by }) % self.count
    }

    /// How many frames after the next one `i` comes.
    fn distance(&self, s: &State, i: usize) -> usize {
        (if s.back { s.next + self.count - i } else { i + self.count - s.next }) % self.count
    }

    /// The next frame to read; None when there is enough.
    fn missing(&self, s: &State) -> Option<usize> {
        let i = (0..self.ahead).map(|n| self.step(s.next, n, s.back)).find(|i| !s.ready.contains_key(i))?;
        (i == s.next || s.ready.values().map(Vec::len).sum::<usize>() < BYTES).then_some(i)
    }
}

pub struct Ahead {
    shared: Arc<Shared>,
    /// The last frame wasn't there in time: don't wait again until one is.
    late: bool,
}

impl Ahead {
    /// `read` gets the bytes of one of the `count` frames.
    pub fn new(count: usize, fps: f64, mut read: impl FnMut(usize) -> Result<Vec<u8>, String> + Send + 'static) -> Result<Self, String> {
        let count = count.max(1);
        let ahead = ((fps * SECONDS).ceil() as usize).clamp(1, count);
        let shared = Arc::new(Shared { state: Mutex::new(State { next: 0, back: false, ready: HashMap::new(), error: None, closed: false }), changed: Condvar::new(), count, ahead });
        let mine = shared.clone();
        let work = move || {
            let mut s = mine.state.lock().unwrap();
            while !s.closed {
                let Some(i) = mine.missing(&s) else {
                    s = mine.changed.wait(s).unwrap();
                    continue;
                };
                drop(s);
                let got = read(i);
                s = mine.state.lock().unwrap();
                match got {
                    Ok(data) => drop(s.ready.insert(i, data)),
                    Err(e) => {
                        s.error = Some(e);
                        s.closed = true;
                    }
                }
                mine.changed.notify_all();
            }
        };
        std::thread::Builder::new().name("read ahead".into()).spawn(work).map_err(|e| e.to_string())?;
        Ok(Ahead { shared, late: false })
    }

    /// The bytes of a frame; None when they aren't there yet.
    pub fn take(&mut self, frame: usize) -> Result<Option<Vec<u8>>, String> {
        let sh = &self.shared;
        let mut s = sh.state.lock().unwrap();
        // a small step back is playing backwards; from the last frame to the first is a loop
        if frame != s.next {
            let on = sh.distance(&s, frame);
            if on > sh.count / 2 {
                s.back = !s.back;
            }
            s.next = frame;
        }
        let State { ready, next, back, .. } = &mut *s;
        let (next, back) = (*next, *back);
        ready.retain(|i, _| (if back { next + sh.count - i } else { i + sh.count - next }) % sh.count < sh.ahead);
        sh.changed.notify_all();
        if !self.late {
            s = sh.changed.wait_timeout_while(s, PATIENCE, |s| !s.ready.contains_key(&frame) && s.error.is_none()).unwrap().0;
        }
        let got = s.ready.remove(&frame);
        self.late = got.is_none();
        if got.is_some() {
            s.next = sh.step(frame, 1, s.back);
            sh.changed.notify_all();
        } else if let Some(e) = &s.error {
            return Err(e.clone());
        }
        Ok(got)
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        self.shared.state.lock().unwrap().closed = true;
        self.shared.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Play these frames, 200 a second; which came, and the longest wait.
    fn play(a: &mut Ahead, frames: impl Iterator<Item = usize>) -> (Vec<usize>, Duration) {
        let (mut got, mut longest) = (vec![], Duration::ZERO);
        for f in frames {
            let t = Instant::now();
            let data = a.take(f).unwrap();
            longest = longest.max(t.elapsed());
            if let Some(d) = data {
                assert_eq!(d, [f as u8]);
                got.push(f);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        (got, longest)
    }

    #[test]
    fn a_drive_that_pauses_is_not_seen() {
        let mut a = Ahead::new(200, 100.0, |i| {
            std::thread::sleep(Duration::from_millis(if i == 120 { 300 } else { 0 }));
            Ok(vec![i as u8])
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let (got, _) = play(&mut a, 0..200);
        assert_eq!(got, (0..200).collect::<Vec<_>>(), "every frame, in time");
    }

    #[test]
    fn a_long_pause_keeps_the_picture_and_never_waits() {
        let mut a = Ahead::new(200, 20.0, |i| {
            std::thread::sleep(Duration::from_millis(if i == 40 { 400 } else { 0 }));
            Ok(vec![i as u8])
        })
        .unwrap();
        let (got, longest) = play(&mut a, 0..200);
        assert!(got.len() < 200 && got.contains(&199), "{got:?}");
        assert!(longest < Duration::from_millis(100), "{longest:?}");
    }

    #[test]
    fn loops_jumps_and_playing_backwards() {
        let mut a = Ahead::new(50, 10.0, |i| {
            std::thread::sleep(Duration::from_micros(200));
            Ok(vec![i as u8])
        })
        .unwrap();
        let way: Vec<usize> = (40..50).chain(0..10).chain((0..9).rev()).chain((30..50).rev()).chain([5, 25, 7]).collect();
        assert_eq!(play(&mut a, way.iter().copied()).0, way);
    }

    #[test]
    fn a_file_that_is_gone_is_told() {
        let mut a = Ahead::new(50, 1.0, |i| if i < 3 { Ok(vec![i as u8]) } else { Err("gone".into()) }).unwrap();
        assert_eq!(play(&mut a, 0..3).0, [0, 1, 2]);
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(a.take(3), Err("gone".into()));
    }
}
