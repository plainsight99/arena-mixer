use super::*;
use crate::rules::types::Source;

/// A sound card on paper: it runs at its own speed, and is asked for `SIZE` frames at a time.
struct Card {
    player: Player,
    link: Arc<Link>,
    /// Seconds by the clock on the wall, and how much faster the card is than it should be.
    time: f64,
    fast: f64,
    zero: Instant,
}

const SIZE: usize = 512;

impl Card {
    fn new(fast: f64) -> Card {
        let link = Arc::new(Link::default());
        Card { player: Player::new(link.clone()), link, time: 0.0, fast, zero: Instant::now() }
    }

    fn at(&self, t: f64) -> Instant {
        self.zero + Duration::from_secs_f64(t)
    }

    fn block(&mut self) -> Vec<[f32; 2]> {
        let mut out = vec![];
        let at = self.at(self.time);
        self.player.play(&mut |f| out.push(f), SIZE, at, RATE);
        self.time += SIZE as f64 / RATE / (1.0 + self.fast);
        drop(self.link.done.lock().unwrap().take());
        out
    }

    /// Play for so many seconds; `now` says what is wanted at a time, 60 times a second.
    fn run(&mut self, seconds: f64, now: impl Fn(f64) -> Now) -> Vec<[f32; 2]> {
        let (mut out, mut frame) = (vec![], -1.0);
        let end = self.time + seconds;
        while self.time < end {
            let f = (self.time * 60.0).floor();
            if f != frame {
                frame = f;
                let when = self.at(f / 60.0);
                *self.link.next.lock().unwrap() = Some(Box::new(Mix { when, voices: vec![now(f / 60.0)], fx: vec![] }));
            }
            out.extend(self.block());
        }
        out
    }
}

fn tone(hz: f64, seconds: f64) -> Arc<Track> {
    Track::made((seconds * RATE) as usize, |i| [((i as f64 / RATE * hz * std::f64::consts::TAU).sin() * 0.5) as f32; 2])
}

fn now(head: &Arc<Mutex<Head>>, track: &Arc<Track>, at: f64, speed: f64) -> Now {
    Now { head: head.clone(), track: track.clone(), at: Some(at), speed, lap: None, gain: 1.0, pan: 0.0, fx: vec![] }
}

/// The largest step from one frame to the next.
fn step(s: &[[f32; 2]]) -> f32 {
    s.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max)
}

#[test]
fn a_sound_is_played_as_it_is_and_goes_round_without_a_gap() {
    let track = Track::made(48000, |i| [(i % 1000) as f32 / 1000.0, i as f32 / 48000.0]);
    let (head, mut card) = (Default::default(), Card::new(0.0));
    let out = card.run(2.5, |t| Now { lap: Some((0.0, 1.0)), ..now(&head, &track, t % 1.0, 1.0) });
    for (i, f) in out.iter().enumerate().skip(FADE as usize) {
        assert_eq!(*f, track.frame(i as i64 % 48000), "frame {i}");
    }
    let s = *card.link.stats.lock().unwrap();
    assert!(s.jumps == 0 && s.blocks > 200 && s.longest < 0.0001, "{s:?}");
}

#[test]
fn a_card_that_runs_fast_or_slow_is_kept_in_step() {
    // far worse than real ones, which are off by about 0.00005
    for fast in [0.001, -0.001] {
        let track = tone(440.0, 61.0);
        let (head, mut card) = (Default::default(), Card::new(fast));
        let out = card.run(60.0, |t| now(&head, &track, t, 1.0));
        let s = *card.link.stats.lock().unwrap();
        assert!(s.jumps == 0 && s.longest < 0.016, "{s:?}");
        assert!(step(&out) < 0.03, "no clicks: {}", step(&out));
    }
}

#[test]
fn jumps_and_other_speeds_land_in_the_right_place() {
    let track = Track::made(48000 * 20, |i| [i as f32 / 960000.0; 2]);
    let (head, mut card) = (Default::default(), Card::new(0.0));
    let heard = |f: &[f32; 2]| f64::from(f[0]) * 20.0;
    // to 10 s after one second, then twice as fast, then backwards
    card.run(1.0, |t| now(&head, &track, t, 1.0));
    let t0 = card.time;
    let out = card.run(1.0, |t| now(&head, &track, 10.0 + t - t0, 1.0));
    assert!((heard(out.last().unwrap()) - 11.0).abs() < 0.03 && card.link.stats.lock().unwrap().jumps == 1);
    let t0 = card.time;
    let out = card.run(1.0, |t| now(&head, &track, 11.0 + (t - t0) * 2.0, 2.0));
    assert!((heard(out.last().unwrap()) - 13.0).abs() < 0.05, "{}", heard(out.last().unwrap()));
    let t0 = card.time;
    let out = card.run(1.0, |t| now(&head, &track, 13.0 - (t - t0), -1.0));
    assert!((heard(out.last().unwrap()) - 12.0).abs() < 0.05, "{}", heard(out.last().unwrap()));

    // a jump in the middle of a tone doesn't click
    let (track, head) = (tone(200.0, 20.0), Default::default());
    let mut card = Card::new(0.0);
    let mut out = card.run(1.0, |t| now(&head, &track, t, 1.0));
    out.extend(card.run(0.5, |t| now(&head, &track, t + 7.0013, 1.0)));
    out.extend(card.run(0.5, |t| Now { gain: 0.0, ..now(&head, &track, t + 7.0013, 1.0) }));
    assert!(step(&out) < 0.025 && *out.last().unwrap() == [0.0; 2], "{}", step(&out));
}

#[test]
fn panning_keeps_both_sides() {
    let turn = |p| {
        let mut s = [[0.5, 0.25]];
        pan(&mut s, p);
        s[0].map(|v| (v * 1000.0).round() / 1000.0)
    };
    assert_eq!((turn(0.0), turn(-1.0), turn(1.0)), ([0.5, 0.25], [0.75, 0.0], [0.0, 0.75]));
}

/// A show with a sound of two seconds in its first two slots, and the engine's side of it.
fn show() -> (Comp, M::Runtime, Desk, HashMap<String, Option<VideoInfo>>) {
    let mut comp = Comp::empty(&Default::default());
    let mut desk = Desk::new(Default::default(), None);
    let mut files = HashMap::new();
    for (i, path) in ["/a.wav", "/b.wav"].into_iter().enumerate() {
        comp.decks[0].clips[0][i] = Some(Clip::new(Source::new(serde_json::json!({ "type": "audio", "path": path })), None));
        desk.tracks.insert(path.into(), (tone(100.0, 2.0), Instant::now()));
        files.insert(path.to_string(), Some(VideoInfo { width: 0, height: 0, duration: 2.0, fps: 0.0, frames: 0, alpha: false, how: "sound" }));
    }
    let rt = M::Runtime::new(&comp);
    (comp, rt, desk, files)
}

fn wishes(desk: &Desk) -> Vec<(String, f32, bool)> {
    let next = desk.link.next.lock().unwrap();
    let name = |n: &Now| desk.tracks.iter().find(|t| Arc::ptr_eq(&t.1 .0, &n.track)).unwrap().0.clone();
    let mut v: Vec<_> = next.as_ref().unwrap().voices.iter().map(|n| (name(n), n.gain, n.at.is_some())).collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

fn clip(comp: &mut Comp, col: usize) -> &mut Clip {
    comp.decks[0].clips[0][col].as_mut().unwrap()
}

#[test]
fn faders_buttons_and_transitions_reach_the_sound() {
    let (mut comp, mut rt, mut desk, files) = show();
    let mut t = Instant::now();
    let mut hear = |comp: &mut Comp, rt: &mut M::Runtime, desk: &mut Desk, on: bool| {
        t += Duration::from_millis(100);
        M::update(comp, rt, 0.1, 0.0, &|_| Some(2.0));
        desk.play(comp, rt, &files, on, t);
        wishes(desk)
    };
    let one = |path: &str, gain: f32| vec![(path.to_string(), gain, true)];
    assert!(hear(&mut comp, &mut rt, &mut desk, true).is_empty());
    M::trigger(&comp, &mut rt, 0, 0);
    assert_eq!(hear(&mut comp, &mut rt, &mut desk, true), one("/a.wav", 1.0));
    (comp.volume, comp.layers[0].volume, comp.layers[0].master) = (0.5, 0.5, 0.5);
    assert_eq!(hear(&mut comp, &mut rt, &mut desk, true), one("/a.wav", 0.125));
    (comp.volume, comp.layers[0].volume, comp.layers[0].master) = (1.0, 1.0, 1.0);
    // black output is about the picture
    comp.master = 0.0;
    assert_eq!(hear(&mut comp, &mut rt, &mut desk, true), one("/a.wav", 1.0));
    comp.layers[0].bypass = true;
    assert_eq!(hear(&mut comp, &mut rt, &mut desk, true), [("/a.wav".to_string(), 0.0, false)]);
    comp.layers[0].bypass = false;
    assert_eq!(hear(&mut comp, &mut rt, &mut desk, false)[0].1, 0.0, "switched off in the preferences");

    // the old one fades while the new one is there at once
    comp.layers[0].transition.duration = 1.0;
    hear(&mut comp, &mut rt, &mut desk, true);
    M::trigger(&comp, &mut rt, 0, 1);
    let v = hear(&mut comp, &mut rt, &mut desk, true);
    assert!((v[0].1 - 0.9).abs() < 0.01 && !v[0].2 && (v[1].1, v[1].2) == (1.0, true), "{v:?}");
    (0..14).for_each(|_| drop(hear(&mut comp, &mut rt, &mut desk, true)));
    assert_eq!(hear(&mut comp, &mut rt, &mut desk, true), one("/b.wav", 1.0), "and is gone afterwards");

    // an effect goes on for a while
    clip(&mut comp, 1).audio_effects.push(AudioEffect::new("Delay"));
    comp.layers[0].transition.duration = 0.0;
    hear(&mut comp, &mut rt, &mut desk, true);
    M::clear_layer(&comp, &mut rt, 0);
    (0..15).for_each(|_| drop(hear(&mut comp, &mut rt, &mut desk, true)));
    assert_eq!(hear(&mut comp, &mut rt, &mut desk, true), [("/b.wav".to_string(), 0.0, false)]);
    (0..60).for_each(|_| drop(hear(&mut comp, &mut rt, &mut desk, true)));
    assert!(hear(&mut comp, &mut rt, &mut desk, true).is_empty());
}

#[test]
fn where_the_sound_is_follows_the_clip() {
    let (mut comp, mut rt, ..) = show();
    M::trigger(&comp, &mut rt, 0, 0);
    let ask = |comp: &Comp, rt: &M::Runtime, media| {
        let p = rt.layers[0].playing.as_ref().unwrap();
        M::sounding(M::play_clip(comp, p).unwrap(), comp, rt, 0, p, media)
    };
    let is = |s: Sounding, at: f64, speed: f64| assert!((s.at - at).abs() < 1e-9 && (s.speed - speed).abs() < 1e-9, "{s:?}");
    rt.layers[0].playing.as_mut().unwrap().pos = 0.5;
    is(ask(&comp, &rt, Some(8.0)), 4.0, 1.0);
    assert_eq!(ask(&comp, &rt, Some(8.0)).lap, Some((0.0, 8.0)));
    comp.speed = 2.0;
    is(ask(&comp, &rt, Some(8.0)), 4.0, 2.0);
    // eight beats at 120 are four seconds: the file of eight is played twice as fast
    let c = clip(&mut comp, 0);
    (c.transport, c.beats) = ("BPM Sync".into(), 8.0);
    comp.tempo.bpm = 120.0;
    is(ask(&comp, &rt, Some(8.0)), 4.0, 2.0);
    let c = clip(&mut comp, 0);
    (c.transport, c.play_mode, c.direction) = ("Timeline".into(), "Bounce".into(), 0);
    is(ask(&comp, &rt, Some(8.0)), 4.0, 0.0);
    assert_eq!(ask(&comp, &rt, Some(8.0)).lap, None);
    // a sound that was added to a generator runs in its own time
    let c = clip(&mut comp, 0);
    (c.source, c.direction, c.duration) = (Source::generator("Plasma", 0.0), 1, 10.0);
    comp.speed = 1.0;
    is(ask(&comp, &rt, None), 5.0, 1.0);
}

#[test]
fn the_levels_tell_low_from_high() {
    let hear = |hz: f64| {
        let (head, track) = (Default::default(), tone(hz, 3.0));
        let mut card = Card::new(0.0);
        card.run(1.0, |t| now(&head, &track, t, 1.0));
        let mut desk = Desk::new(card.link.clone(), None);
        for _ in 0..30 {
            desk.levels();
        }
        desk.levels()
    };
    let (low, high) = (hear(100.0), hear(5000.0));
    assert!(low.low > 0.6 && low.high < 0.05 && low.low > low.mid, "{low:?}");
    assert!(high.high > 0.03 && high.low < 0.05 && high.high > high.low, "{high:?}");
    assert_eq!(Desk::new(Default::default(), None).levels(), Levels::default());
}

/// A sound file of 16 bits, left and right, 48000 a second.
fn wav(sound: &[i16]) -> Vec<u8> {
    let (size, rate) = (sound.len() as u32 * 2, 48000u32);
    let mut w = b"RIFF".to_vec();
    w.extend((size + 36).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    [1u16, 2].iter().for_each(|v| w.extend(v.to_le_bytes()));
    [rate, rate * 4].iter().for_each(|v| w.extend(v.to_le_bytes()));
    [4u16, 16].iter().for_each(|v| w.extend(v.to_le_bytes()));
    w.extend(b"data");
    w.extend(size.to_le_bytes());
    sound.iter().for_each(|v| w.extend(v.to_le_bytes()));
    w
}

#[test]
fn a_real_file_comes_out_as_it_went_in() {
    let ffmpeg = crate::find_ffmpeg().expect("ffmpeg is installed or beside the app");
    let path = std::env::temp_dir().join(format!("arena-sound-{}.wav", std::process::id()));
    let sound: Vec<i16> = (0..96000 * 2).map(|i| ((i * 7919) % 60000 - 30000) as i16).collect();
    std::fs::write(&path, wav(&sound)).unwrap();
    let name = path.to_str().unwrap();
    let length = track::length(&ffmpeg, name);
    let t = Track::open(ffmpeg.clone(), name);
    let began = Instant::now();
    while t.reading() && began.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(2));
    }
    std::fs::remove_file(&path).unwrap();
    assert_eq!((length, t.seconds()), (Ok(2.0), Some(2.0)));
    let same = |i: usize| t.frame(i as i64).map(|v| (v * 32768.0) as i16) == [sound[i * 2], sound[i * 2 + 1]];
    assert!((0..96000).all(same));
    assert!(track::length(&ffmpeg, "/not/there.wav").is_err());
}
