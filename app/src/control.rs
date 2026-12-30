//! What plays the show from outside: MIDI, OSC, DMX (Art-Net) and SMPTE timecode. All of it arrives on one thread, so
//! a slow device or network never holds up the picture or the window.
use crate::live::{seconds, Shared};
use crate::osc::{self, OscOut};
use crate::rules::ltc::{self, Decoder};
use crate::rules::oscmap::{self, Arg};
use crate::rules::settings::{Dmx, Osc, Timecode};
use crate::rules::shortcuts::{is_toggle, Session};
use crate::rules::{model as M, round};
use crate::artnet::{self, DmxFrame};
use crate::compose::LIGHTS;
use crate::rules::dmx::build_universes;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The network is opened anew once its settings have been left alone for this long (seconds).
const SETTLE: f64 = 0.5;
/// OSC output, times a second.
const OSC_RATE: f64 = 10.0;

/// Seconds between two colours of the lights.
const LIGHTS_EVERY: f64 = 0.025;

/// The channels of all lights, from the small picture of the composition.
pub fn light(s: &Session, px: &[u8]) -> Vec<DmxFrame> {
    let (w, h) = (LIGHTS.0 as usize, LIGHTS.1 as usize);
    let at = |v: f64, all: f64, n: usize| ((v / all * n as f64).max(0.0) as usize).min(n - 1);
    let colour = |x: f64, y: f64| {
        let i = (at(y, s.comp.height, h) * w + at(x, s.comp.width, w)) * 4;
        [0, 1, 2].map(|k| f64::from(px[i + k]) / 255.0)
    };
    build_universes(&s.screens, &s.settings.fixture_types, colour).into_iter().map(|u| DmxFrame { universe: u.universe, data: u.data.to_vec() }).collect()
}

pub enum Input {
    /// When it came (`seconds`) and its bytes.
    Midi(f64, Vec<u8>),
    /// The names of the MIDI inputs; whether an output was added.
    Devices(Vec<String>, bool),
    Osc(String, Vec<Value>),
    Dmx(Vec<(u16, u8)>),
    Timecode(f64, ltc::Frame),
    Trouble(String),
}

/// What came in last, for the Preferences.
#[derive(Clone, Default)]
pub struct Seen {
    pub ports: Vec<String>,
    pub midi: String,
    pub osc: String,
    pub dmx: String,
    pub timecode: String,
}

type Outs = Arc<Mutex<Vec<(String, midir::MidiOutputConnection)>>>;

/// A setting that has come to rest.
struct Rest<T> {
    used: T,
    next: T,
    since: f64,
}

impl<T: Clone + PartialEq + Default> Rest<T> {
    fn new() -> Self {
        Rest { used: T::default(), next: T::default(), since: 0.0 }
    }
    /// The new setting, once it is no longer being changed.
    fn look(&mut self, now: f64, v: &T) -> Option<T> {
        if self.next != *v {
            (self.next, self.since) = (v.clone(), now);
        }
        (self.next != self.used && now - self.since >= SETTLE).then(|| {
            self.used = self.next.clone();
            self.used.clone()
        })
    }
}

pub struct Control {
    shared: Arc<Shared>,
    tx: Sender<Input>,
    rx: Receiver<Input>,
    outs: Outs,
    osc: Rest<Osc>,
    osc_in: Option<osc::Listener>,
    osc_out: Option<osc::Output>,
    /// What OSC output sent last.
    sent: HashMap<String, f64>,
    sent_at: f64,
    dmx: Rest<Dmx>,
    dmx_in: Option<artnet::Listener>,
    dmx_out: Option<artnet::Output>,
    lit_at: f64,
    /// The last trouble that was told: a cable that is out is told once.
    told: String,
    timecode: Rest<Timecode>,
    test: Option<Test>,
    /// Tells the thread that listens to the timecode to stop.
    listening: Option<Arc<AtomicBool>>,
}

/// Start listening, for as long as the app runs.
pub fn start(shared: Arc<Shared>) {
    let mut c = Control::new(shared);
    let (tx, outs) = (c.tx.clone(), c.outs.clone());
    std::thread::spawn(move || watch_midi(tx, outs));
    std::thread::spawn(move || loop {
        c.step(Duration::from_millis(10));
    });
}

impl Control {
    pub fn new(shared: Arc<Shared>) -> Self {
        let (tx, rx) = channel();
        Control { shared, tx, rx, outs: Outs::default(), osc: Rest::new(), osc_in: None, osc_out: None, sent: HashMap::new(), sent_at: 0.0, dmx: Rest::new(), dmx_in: None, dmx_out: None, lit_at: 0.0, told: String::new(), timecode: Rest::new(), test: None, listening: None }
    }

    /// Wait for input, but no longer than `wait`, and carry it out.
    pub fn step(&mut self, wait: Duration) {
        let mut inputs: Vec<Input> = self.rx.recv_timeout(wait).into_iter().collect();
        inputs.extend(self.rx.try_iter());
        let now = seconds();
        if let Some(t) = &mut self.test {
            inputs.extend(t.frames(now).into_iter().map(|f| Input::Timecode(now, f)));
        }

        let shared = self.shared.clone();
        let mut show = shared.show.lock().unwrap();
        for i in inputs {
            self.take(&mut show, i, now);
        }
        let s = &mut show.session;
        let pads = s.pad_lights();
        let messages = if self.osc_out.is_some() && now - self.sent_at >= 1.0 / OSC_RATE {
            self.sent_at = now;
            self.changes(s)
        } else {
            vec![]
        };
        let lights = if self.dmx_out.is_some() && now - self.lit_at >= LIGHTS_EVERY {
            self.lit_at = now;
            shared.lights.lock().unwrap().as_ref().map_or(vec![], |px| light(s, px))
        } else {
            vec![]
        };
        let set = &s.settings;
        let (osc, dmx, timecode) = (self.osc.look(now, &set.osc), self.dmx.look(now, &set.dmx), self.timecode.look(now, &set.timecode));
        drop(show); // devices and the network can be slow

        if !pads.is_empty() {
            for (_, out) in self.outs.lock().unwrap().iter_mut() {
                for m in &pads {
                    let _ = out.send(m); // a device that was pulled out is let go by watch_midi
                }
            }
        }
        let mut trouble = vec![];
        if let Some(o) = self.osc_out.as_ref().filter(|_| !messages.is_empty()) {
            trouble.extend(o.send(&messages).err());
        }
        if let Some(o) = self.dmx_out.as_mut().filter(|_| !lights.is_empty()) {
            trouble.extend(o.send(&lights).err());
        }
        if let Some(o) = osc {
            trouble.extend(self.open_osc(&o).err());
        }
        if let Some(d) = dmx {
            trouble.extend(self.open_dmx(&d).err());
        }
        if let Some(t) = timecode {
            self.open_timecode(&t);
        }
        if let Some(e) = trouble.pop().filter(|e| *e != self.told) {
            self.told.clone_from(&e);
            shared.show.lock().unwrap().session.status = e;
        }
    }

    fn take(&mut self, show: &mut crate::live::Show, i: Input, now: f64) {
        let s = &mut show.session;
        let mut seen = self.shared.seen.lock().unwrap();
        match i {
            Input::Midi(at, bytes) => {
                s.on_midi(&bytes, at);
                // the clock ticks all the time
                if bytes.first().is_some_and(|b| *b < 0xf8) {
                    seen.midi = bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ");
                }
            }
            Input::Devices(ports, added) => {
                seen.ports = ports;
                if added {
                    s.forget_lights(); // the new device doesn't know them
                }
            }
            Input::Osc(address, args) => {
                seen.osc = format!("{address} {}", args.iter().map(Value::to_string).collect::<Vec<_>>().join(" "));
                let first = args.first();
                let value = match first {
                    Some(Value::Bool(false)) => 0.0,
                    Some(v) => v.as_f64().unwrap_or(1.0),
                    None => 1.0,
                };
                // a learned address first, then Arena's own
                if !s.on_osc(&address, value, first.is_some_and(Value::is_f64), now) {
                    let arg = first.map(|v| match v {
                        Value::Bool(b) => Arg::Bool(*b),
                        v => v.as_f64().map_or(Arg::Other, Arg::Number),
                    });
                    if let Some((target, ev)) = oscmap::to_target(&address, arg) {
                        s.perform(&target, ev, now);
                    }
                }
            }
            Input::Dmx(changes) => {
                for (channel, value) in changes {
                    seen.dmx = format!("channel {} = {value}", channel + 1);
                    s.on_dmx(channel.into(), value, now);
                }
            }
            Input::Timecode(at, frame) => {
                seen.timecode.clear();
                show.clock.got(frame, at);
            }
            Input::Trouble(e) => {
                seen.timecode.clone_from(&e);
                s.status = e;
            }
        }
    }

    /// The main controls and the clips whose state is not what was sent last.
    fn changes(&mut self, s: &mut Session) -> Vec<OscOut> {
        let mut targets: Vec<String> = ["comp:master", "comp:speed", "comp:bypass", "xf:phase", "tempo:bpm"].map(Into::into).into();
        for l in 0..s.comp.layers.len() {
            targets.extend(["opacity", "master", "volume", "bypass", "solo"].map(|w| format!("layer:{l}:{w}")));
        }
        targets.extend((0..s.comp.dashboard.len()).map(|i| format!("dash:{i}")));
        let mut out = vec![];
        for t in targets {
            let Some(address) = oscmap::from_target(&t) else { continue };
            let button = is_toggle(&t);
            let v = if button { f64::from(u8::from(s.is_on(&t))) } else { round(s.read(&t) * 10000.0) / 10000.0 };
            if self.sent.insert(address.clone(), v) != Some(v) {
                out.push(OscOut { address, args: vec![if button { Value::from(v as i64) } else { Value::from(v) }] });
            }
        }
        for l in 0..s.comp.layers.len() {
            for c in 0..s.comp.columns.len() {
                let address = format!("/composition/layers/{}/clips/{}/connected", l + 1, c + 1);
                let v = i64::from(M::playing_layer(&s.rt, s.comp.deck, l, c).is_some());
                if self.sent.insert(address.clone(), v as f64) != Some(v as f64) && M::clip_at(&s.comp, s.comp.deck, l, c).is_some() {
                    out.push(OscOut { address, args: vec![v.into()] });
                }
            }
        }
        out
    }

    fn open_osc(&mut self, o: &Osc) -> Result<(), String> {
        (self.osc_in, self.osc_out) = (None, None); // frees the port before it is opened again
        self.sent.clear();
        if o.output {
            self.osc_out = Some(osc::Output::new(&o.out_host, o.out_port)?);
        }
        if o.input {
            let tx = self.tx.clone();
            self.osc_in = Some(osc::start_listener(o.in_port, move |a, v| drop(tx.send(Input::Osc(a, v))))?);
        }
        Ok(())
    }

    fn open_dmx(&mut self, d: &Dmx) -> Result<(), String> {
        (self.dmx_in, self.dmx_out) = (None, None);
        self.told.clear();
        if d.output {
            self.dmx_out = Some(artnet::Output::new(&d.host, artnet::ARTNET_PORT)?);
        }
        if d.input {
            let tx = self.tx.clone();
            self.dmx_in = Some(artnet::start_listener(artnet::ARTNET_PORT, d.universe, move |_, changes| drop(tx.send(Input::Dmx(changes))))?);
        }
        Ok(())
    }

    fn open_timecode(&mut self, t: &Timecode) {
        if let Some(stop) = self.listening.take() {
            stop.store(true, Ordering::Relaxed);
        }
        self.test = t.test.then(|| Test::new(seconds(), t.fps));
        self.shared.show.lock().unwrap().clock = ltc::Clock::default();
        self.shared.seen.lock().unwrap().timecode.clear();
        if t.on && !t.test {
            let stop = Arc::new(AtomicBool::new(false));
            self.listening = Some(stop.clone());
            let (tx, fps) = (self.tx.clone(), t.fps);
            // the system may ask for the microphone and wait for the answer
            std::thread::spawn(move || {
                if let Err(e) = listen(&tx, fps, &stop) {
                    let _ = tx.send(Input::Trouble(format!("Timecode input can't be opened: {e}")));
                }
            });
        }
    }
}

// ---------- MIDI ----------
/// Every two seconds: connect what was plugged in, let go of what is gone.
fn watch_midi(tx: Sender<Input>, outs: Outs) {
    use midir::{Ignore, MidiInput, MidiOutput};
    let mut ins: Vec<(String, midir::MidiInputConnection<()>)> = vec![];
    let mut known = None;
    loop {
        let mut added = false;
        let mut names = vec![];
        if let Ok(probe) = MidiInput::new("Arena Mixer") {
            let ports = probe.ports();
            names = ports.iter().map(|p| probe.port_name(p).unwrap_or_default()).collect();
            ins.retain(|(n, _)| names.contains(n));
            for (port, name) in ports.iter().zip(&names) {
                if name.is_empty() || ins.iter().any(|(n, _)| n == name) {
                    continue;
                }
                let Ok(mut input) = MidiInput::new("Arena Mixer") else { continue };
                input.ignore(Ignore::None); // MIDI Clock sets the BPM
                let tx = tx.clone();
                ins.extend(input.connect(port, "in", move |_, bytes, ()| drop(tx.send(Input::Midi(seconds(), bytes.to_vec()))), ()).ok().map(|c| (name.clone(), c)));
            }
        }
        if let Ok(probe) = MidiOutput::new("Arena Mixer") {
            let ports = probe.ports();
            let names: Vec<String> = ports.iter().map(|p| probe.port_name(p).unwrap_or_default()).collect();
            let mut outs = outs.lock().unwrap();
            outs.retain(|(n, _)| names.contains(n));
            for (port, name) in ports.iter().zip(names) {
                if name.is_empty() || outs.iter().any(|(n, _)| *n == name) {
                    continue;
                }
                if let Some(c) = MidiOutput::new("Arena Mixer").ok().and_then(|o| o.connect(port, "out").ok()) {
                    outs.push((name, c));
                    added = true;
                }
            }
        }
        if added || known.as_ref() != Some(&names) {
            known = Some(names.clone());
            if tx.send(Input::Devices(names, added)).is_err() {
                return;
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

// ---------- timecode ----------
/// Read timecode from the sound input until told to stop.
fn listen(tx: &Sender<Input>, fps: f64, stop: &AtomicBool) -> Result<(), String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::SampleFormat as F;
    let device = cpal::default_host().default_input_device().ok_or("there is no sound input")?;
    let config = device.default_input_config().map_err(|e| e.to_string())?;
    let stream = match config.sample_format() {
        F::F32 => stream::<f32>(&device, config.into(), fps, tx),
        F::I16 => stream::<i16>(&device, config.into(), fps, tx),
        F::I32 => stream::<i32>(&device, config.into(), fps, tx),
        other => Err(format!("its sound format ({other}) isn't known")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

fn stream<T: cpal::SizedSample>(device: &cpal::Device, config: cpal::StreamConfig, fps: f64, tx: &Sender<Input>) -> Result<cpal::Stream, String>
where
    f32: cpal::FromSample<T>,
{
    use cpal::traits::DeviceTrait;
    let mut decoder = Decoder::new(f64::from(config.sample_rate), fps);
    let channels = usize::from(config.channels).max(1);
    let (tx, trouble) = (tx.clone(), tx.clone());
    let hear = move |data: &[T], _: &cpal::InputCallbackInfo| {
        let first: Vec<f32> = data.iter().step_by(channels).map(|s| s.to_sample::<f32>()).collect();
        for f in decoder.push(&first) {
            let _ = tx.send(Input::Timecode(seconds(), f));
        }
    };
    device.build_input_stream(config, hear, move |e| drop(trouble.send(Input::Trouble(format!("Timecode input: {e}")))), None).map_err(|e| e.to_string())
}

/// A timecode made here, from 01:00:00:00, that goes through the same decoder as one from outside.
struct Test {
    began: f64,
    fps: f64,
    made: usize,
    decoder: Decoder,
}

const RATE: f64 = 48000.0;

impl Test {
    fn new(now: f64, fps: f64) -> Self {
        Test { began: now, fps, made: 0, decoder: Decoder::new(RATE, fps) }
    }

    /// The frames that have been heard by now.
    fn frames(&mut self, now: f64) -> Vec<ltc::Frame> {
        let n = (((now - self.began) * self.fps) as usize + 2).saturating_sub(self.made).min(60);
        if n == 0 {
            return vec![];
        }
        let base = self.fps.round() as usize;
        let s = 3600 + self.made / base;
        let at = ((s / 3600 % 24) as u32, (s / 60 % 60) as u32, (s % 60) as u32, (self.made % base) as u32);
        self.made += n;
        self.decoder.push(&ltc::encode(at, n, RATE, self.fps, 0.5, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::constants as K;
    use crate::rules::shortcuts::{Binding, Kind};
    use std::net::UdpSocket;

    fn control() -> Control {
        let s = Session::new(crate::rules::types::Comp::example(&Default::default()));
        Control::new(Arc::new(Shared::new(s)))
    }

    /// Run until `f` is true.
    fn until(c: &mut Control, what: &str, mut f: impl FnMut(&mut Session) -> bool) {
        for _ in 0..500 {
            c.step(Duration::from_millis(5));
            if f(&mut c.shared.show.lock().unwrap().session) {
                return;
            }
        }
        panic!("{what} doesn't happen");
    }

    fn free_port() -> u16 {
        UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    #[test]
    fn osc_plays_the_show_and_hears_back() {
        let mut c = control();
        let desk = UdpSocket::bind("127.0.0.1:0").unwrap();
        desk.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let port = free_port();
        {
            let mut show = c.shared.show.lock().unwrap();
            let s = &mut show.session.settings;
            s.osc = Osc { input: true, in_port: port, output: true, out_host: "127.0.0.1".into(), out_port: desk.local_addr().unwrap().port() };
            s.shortcuts.osc = vec![Binding::new("osc:/my/fader", "layer:1:opacity")];
        }
        for _ in 0..300 {
            c.step(Duration::from_millis(5));
            if c.osc_in.is_some() && !c.sent.is_empty() {
                break;
            }
        }
        let app = osc::Output::new("127.0.0.1", port).unwrap();
        let say = |a: &str, v: Value| app.send(&[OscOut { address: a.into(), args: vec![v] }]).unwrap();
        say("/composition/master", 0.25.into());
        until(&mut c, "the master", |s| s.comp.master == 0.25);
        say("/my/fader", 0.5.into());
        until(&mut c, "the learned fader", |s| s.comp.layers[1].opacity == 0.5);
        say("/composition/layers/2/clips/3/connect", 1.into());
        until(&mut c, "the clip", |s| M::playing_layer(&s.rt, 0, 1, 2) == Some(1));
        for _ in 0..30 {
            c.step(Duration::from_millis(5));
        }
        // everything once at first, then only what changed
        let mut got = HashMap::<String, Vec<f64>>::new();
        desk.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let mut buf = [0; 2048];
        while let Ok(n) = desk.recv(&mut buf) {
            let Ok((_, rosc::OscPacket::Message(m))) = rosc::decoder::decode_udp(&buf[..n]) else { panic!("no message") };
            got.entry(m.addr).or_default().push(match m.args[0] {
                rosc::OscType::Float(f) => f.into(),
                rosc::OscType::Int(i) => i.into(),
                _ => panic!("{:?}", m.args),
            });
        }
        assert_eq!(got["/composition/master"], [1.0, 0.25]);
        assert_eq!(got["/composition/layers/2/clips/3/connected"], [0.0, 1.0]);
        assert_eq!(got["/composition/layers/1/solo"], [0.0]);
    }

    #[test]
    fn midi_and_dmx_play_and_are_learned() {
        let mut c = control();
        c.tx.send(Input::Midi(0.0, vec![0x90, 5, 100])).unwrap();
        c.shared.show.lock().unwrap().session.start_learning(Kind::Midi);
        c.shared.show.lock().unwrap().session.learn_target("clip:0:1");
        until(&mut c, "learning", |s| s.settings.shortcuts.midi.len() == 1);
        c.shared.show.lock().unwrap().session.stop_learning();
        c.tx.send(Input::Midi(0.0, vec![0x90, 5, 100])).unwrap();
        until(&mut c, "the clip", |s| M::playing_layer(&s.rt, 0, 0, 1) == Some(0));
        c.shared.show.lock().unwrap().session.settings.shortcuts.dmx = vec![Binding::new("dmx:9", "comp:master")];
        c.tx.send(Input::Dmx(vec![(9, 51)])).unwrap();
        until(&mut c, "the desk", |s| s.comp.master == 0.2);
        let seen = c.shared.seen.lock().unwrap();
        assert_eq!((seen.midi.as_str(), seen.dmx.as_str()), ("90 05 64", "channel 10 = 51"));
    }

    #[test]
    fn colours_go_out_as_art_net() {
        let mut c = control();
        let desk = UdpSocket::bind("127.0.0.1:0").unwrap();
        desk.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        c.dmx_out = Some(artnet::Output::new("127.0.0.1", desk.local_addr().unwrap().port()).unwrap());
        {
            let mut show = c.shared.show.lock().unwrap();
            let s = &mut show.session;
            let mut l = crate::rules::output::Screen::new(0, &s.comp, "DMX");
            l.universe = 3;
            l.fixtures = vec![crate::rules::dmx::new_fixture(&s.settings.fixture_types[0], 1, s.comp.width, s.comp.height)];
            s.screens = vec![l];
        }
        *c.shared.lights.lock().unwrap() = Some([255, 0, 255, 255].repeat((LIGHTS.0 * LIGHTS.1) as usize));
        for _ in 0..20 {
            c.step(Duration::from_millis(5));
        }
        let mut buf = [0; 1024];
        let mut n = 0;
        desk.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        while let Ok(len) = desk.recv(&mut buf) {
            assert_eq!((len, &buf[..8], buf[14], &buf[18..22]), (530, &b"Art-Net\0"[..], 3, &[255, 0, 255, 0][..]));
            n += 1;
        }
        assert!((2..=5).contains(&n), "{n} in a tenth of a second");
    }

    #[test]
    fn the_test_timecode_runs() {
        let mut t = Test::new(100.0, 25.0);
        let mut last = None;
        for i in 0..200 {
            last = t.frames(100.0 + f64::from(i) * 0.01).pop().or(last);
        }
        let f = last.expect("frames come");
        assert!((3601.8..3602.2).contains(&f.time), "{f:?}");
    }

    #[test]
    fn a_port_that_is_taken_is_told() {
        let mut c = control();
        let other = UdpSocket::bind("0.0.0.0:0").unwrap();
        let port = other.local_addr().unwrap().port();
        c.shared.show.lock().unwrap().session.settings.osc = Osc { input: true, in_port: port, ..Osc::default() };
        until(&mut c, "the message", |s| s.status.contains(&port.to_string()));
    }

    #[test]
    fn osc_ports_are_those_of_arena() {
        assert_eq!((Osc::default().in_port, Osc::default().out_port), (K::OSC_IN_PORT, K::OSC_OUT_PORT));
    }
}
