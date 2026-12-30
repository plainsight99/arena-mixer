//! The show as a movie, and single pictures of it. The engine only asks the graphics card for the picture; everything
//! that takes time (ffmpeg, the disk) happens on other threads, and a picture they are too slow for is left out.
use crate::engine::core::{submit, Core, Target};
use crate::fetch::Fetch;
use crate::sound::tap::{Sound, Tap};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Pictures a second in a movie.
pub const FPS: f64 = 30.0;
/// Pictures on their way at the same time.
const COMING: usize = 6;
/// Sound that is further off than this is put in its place at once; up to it, bit by bit (seconds).
const JUMP: f64 = 0.05;

pub struct Movie {
    pub path: PathBuf,
    /// Of the Preview Monitor instead of the composition.
    pub preview: bool,
    /// Bits a second.
    pub bits: u32,
    pub sound: bool,
}

pub enum Order {
    Start(Movie),
    Stop,
    /// A picture of the composition, or of the clip in a slot of the current deck.
    Shot(Option<(usize, usize)>, PathBuf),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Movie,
    Output,
    Clip,
}

pub struct News {
    pub what: What,
    pub file: Result<PathBuf, String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Off,
    On(Instant),
    /// The end of the movie is being written.
    Saving,
}

/// What the interface asks, and what came of it.
#[derive(Default)]
pub struct Link {
    pub orders: Mutex<Vec<Order>>,
    pub news: Mutex<Vec<News>>,
    pub state: Mutex<State>,
}

impl Link {
    pub fn tell(&self, what: What, file: Result<PathBuf, String>) {
        if what == What::Movie {
            *self.state.lock().unwrap() = State::Off;
        }
        self.news.lock().unwrap().push(News { what, file });
    }

    /// End the movie and wait until it is on the disk: the app closes.
    pub fn finish(&self) {
        if *self.state.lock().unwrap() == State::Off {
            return;
        }
        self.orders.lock().unwrap().push(Order::Stop);
        let began = Instant::now();
        while *self.state.lock().unwrap() != State::Off && began.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// A name nothing has yet, in a folder that is there.
fn free(p: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(p.parent().unwrap_or(Path::new("."))).map_err(|e| format!("{}: {e}", p.display()))?;
    let (stem, ext) = (p.file_stem().unwrap_or_default().to_string_lossy(), p.extension().unwrap_or_default().to_string_lossy());
    let names = (2..).map(|n| p.with_file_name(format!("{stem} {n}.{ext}")));
    Ok(std::iter::once(p.to_path_buf()).chain(names).find(|p| !p.exists()).unwrap_or_default())
}

/// Save a picture (colours multiplied by the alpha, as the engine has them) as a PNG file.
pub fn save(link: Arc<Link>, what: What, f: Fetch, path: PathBuf) {
    let work = move || {
        let file = f.pixels().ok_or("the picture didn't come back from the graphics card".to_string()).and_then(|mut px| {
            for p in px.chunks_exact_mut(4) {
                match p[3] {
                    // nothing behind the output is black
                    _ if what == What::Output => p[3] = 255,
                    0 | 255 => {}
                    a => p[..3].iter_mut().for_each(|c| *c = ((u32::from(*c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8),
                }
            }
            let path = free(&path)?;
            image::RgbaImage::from_raw(f.w, f.h, px).ok_or("the picture is incomplete")?.save(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(path)
        });
        link.tell(what, file);
    };
    let _ = std::thread::Builder::new().name("snapshot".into()).spawn(work);
}

// ---------- the engine's side ----------
/// Brightness and colour the way video files hold them (NV12, BT.709): the brightness, and under it the colour of
/// every two by two pixels.
const VIDEO: &str = r#"
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> size: vec4<f32>;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
  var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
  return vec4<f32>(p[i], 0.0, 1.0);
}
fn at(x: f32, y: f32) -> vec3<f32> { return textureSampleLevel(tex, samp, vec2<f32>(x, y) / size.xy, 0.0).rgb; }
fn light(c: vec3<f32>) -> f32 { return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)); }
@fragment fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) f32 {
  if (pos.y < size.y) { return (16.0 + 219.0 * light(at(pos.x, pos.y))) / 255.0; }
  let x = floor(pos.x * 0.5) * 2.0;
  let y = floor(pos.y - size.y) * 2.0 + 1.0;
  // the colour sits on the left one of two pixels
  let c = (at(x, y) + at(x + 1.0, y)) * 0.5;
  let first = floor(pos.x) == x;
  let v = select((c.r - light(c)) / 1.5748, (c.b - light(c)) / 1.8556, first);
  return (128.0 + 224.0 * v) / 255.0;
}
"#;

/// Made when the app starts: the card takes a tenth of a second to get it ready, and the show would stand still.
#[derive(Clone)]
pub struct Kit {
    layout: wgpu::BindGroupLayout,
    pipe: wgpu::RenderPipeline,
}

impl Kit {
    pub fn new(d: &wgpu::Device) -> Kit {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("recording"),
            entries: &[
                entry(0, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }),
                entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                entry(2, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
            ],
        });
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("recording"), source: wgpu::ShaderSource::Wgsl(VIDEO.into()) });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("recording"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipe = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("recording"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(wgpu::TextureFormat::R8Unorm.into())] }),
            multiview_mask: None,
            cache: None,
        });
        Kit { layout, pipe }
    }
}

pub struct Recorder {
    pub preview: bool,
    began: Instant,
    /// The newest picture asked for.
    last: Option<u64>,
    /// How many there are to be in all, once it is stopped.
    total: Option<u64>,
    coming: VecDeque<(u64, Fetch)>,
    to: SyncSender<Part>,
    video: Target,
    kit: Kit,
    size: wgpu::Buffer,
    /// The buffer it is taken from, as it was last.
    from: Option<(wgpu::TextureView, wgpu::BindGroup)>,
}

enum Part {
    Picture(u64, Fetch),
    End(u64),
}

impl Recorder {
    pub fn start(core: &Core, kit: Kit, m: Movie, (w, h): (u32, u32), link: Arc<Link>, tap: Arc<Tap>, now: Instant) -> Result<Recorder, String> {
        let ffmpeg = core.ffmpeg.clone().ok_or("recording needs the ffmpeg helper, which is missing from the app")?;
        // video has an even number of pixels
        let (w, h) = ((w & !1).max(16), (h & !1).max(16));
        let d = &core.device;
        let tex = d.create_texture(&wgpu::TextureDescriptor { label: Some("recording"), size: wgpu::Extent3d { width: w, height: h / 2 * 3, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::R8Unorm, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[] });
        let video = Target { view: tex.create_view(&Default::default()), tex, w, h: h / 2 * 3 };
        let size = d.create_buffer(&wgpu::BufferDescriptor { label: Some("recording"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        core.queue.write_buffer(&size, 0, bytemuck::cast_slice(&[w as f32, h as f32, 0.0, 0.0]));
        let (to, parts) = sync_channel(2);
        let preview = m.preview;
        if m.sound {
            tap.listen();
        }
        *link.state.lock().unwrap() = State::On(now);
        let told = link.clone();
        let work = move || {
            let file = movie(&ffmpeg, &m, (w, h), parts, &tap, now);
            tap.stop();
            link.tell(What::Movie, file);
        };
        if let Err(e) = std::thread::Builder::new().name("recording".into()).spawn(work) {
            *told.state.lock().unwrap() = State::Off;
            return Err(e.to_string());
        }
        Ok(Recorder { preview, began: now, last: None, total: None, coming: VecDeque::new(), to, video, kit, size, from: None })
    }

    /// Take the picture of this frame when one is due. False when the recording is over.
    pub fn frame(&mut self, core: &Core, now: Instant) -> bool {
        while self.coming.front().is_some_and(|f| f.1.over(core)) {
            let Some((n, f)) = self.coming.pop_front() else { break };
            match self.to.try_send(Part::Picture(n, f)) {
                Ok(()) => {}
                Err(TrySendError::Full(Part::Picture(n, f))) => {
                    self.coming.push_front((n, f));
                    break;
                }
                // it went wrong there, and has been told
                Err(_) => return false,
            }
        }
        if let Some(total) = self.total {
            return !self.coming.is_empty() || matches!(self.to.try_send(Part::End(total)), Err(TrySendError::Full(_)));
        }
        // a quarter off the grid: at 60 frames a second every second one is taken, however unevenly they come
        let n = (now.duration_since(self.began).as_secs_f64() * FPS + 0.25) as u64;
        if self.last.is_some_and(|l| n <= l) || self.coming.len() >= COMING {
            return true;
        }
        let Some(source) = core.targets.get(if self.preview { "preview" } else { "comp" }) else { return true };
        if self.from.as_ref().is_none_or(|f| f.0 != source.view) {
            let bind = core.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("recording"),
                layout: &self.kit.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&source.view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&core.sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: self.size.as_entire_binding() },
                ],
            });
            self.from = Some((source.view.clone(), bind));
        }
        let mut enc = core.device.create_command_encoder(&Default::default());
        if let Some((_, bind)) = &self.from {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("recording"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &self.video.view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.kit.pipe);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        }
        submit(&core.queue, [enc.finish()]);
        self.coming.push_back((n, Fetch::start(core, &self.video)));
        self.last = Some(n);
        true
    }

    pub fn stop(&mut self, now: Instant) {
        let n = (now.duration_since(self.began).as_secs_f64() * FPS).round() as u64;
        self.total.get_or_insert(n.max(self.last.map_or(1, |l| l + 1)));
    }
}

// ---------- the movie ----------
fn movie(ffmpeg: &Path, m: &Movie, (w, h): (u32, u32), parts: Receiver<Part>, tap: &Tap, began: Instant) -> Result<PathBuf, String> {
    let path = free(&m.path)?;
    let mut c = crate::helper(ffmpeg);
    // said of what goes in and of what comes out: newer versions of ffmpeg convert the colours otherwise
    let colours = ["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"];
    c.args(["-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "nv12"]).args(colours).args(["-s", &format!("{w}x{h}"), "-framerate", &FPS.to_string(), "-i", "pipe:0"]);
    // the sound comes to ffmpeg by a connection inside this computer
    let rate = tap.rate();
    let door = if m.sound { Some(TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?) } else { None };
    if let Some(d) = &door {
        d.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = d.local_addr().map_err(|e| e.to_string())?.port();
        c.args(["-f", "f32le", "-ar", &rate.to_string(), "-ac", "2", "-i", &format!("tcp://127.0.0.1:{port}"), "-map", "0:v", "-map", "1:a", "-c:a", "aac", "-b:a", "192k"]);
    }
    // the Mac's own encoder has a largest size
    if cfg!(target_os = "macos") && w.max(h) <= 4096 && w.min(h) <= 2304 {
        c.args(["-c:v", "h264_videotoolbox", "-allow_sw", "1", "-profile:v", "high"]);
    } else {
        c.args(["-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p"]);
    }
    c.args(["-b:v", &m.bits.to_string(), "-g", "30"]).args(colours).arg(&path);
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("ffmpeg: {e}"))?;
    let (pipe, errors) = (child.stdin.take(), child.stderr.take());
    // how many pictures there are in all; 0 while that isn't known, and `u64::MAX` when it went wrong
    let total = AtomicU64::new(0);
    let whole = std::thread::scope(|s| {
        let trouble = s.spawn(move || {
            let mut t = String::new();
            errors.and_then(|mut e| e.read_to_string(&mut t).ok());
            t
        });
        if let Some(d) = &door {
            s.spawn(|| hear(d, tap, began, f64::from(rate), &total));
        }
        let whole = pipe.is_some_and(|p| pictures(p, (w as usize) * (h as usize) / 2 * 3, parts, &total).is_some());
        if !whole {
            total.store(u64::MAX, Release);
        }
        let ok = child.wait().is_ok_and(|s| s.success());
        // ffmpeg may be gone before it ever asked for the sound
        total.store(u64::MAX, Release);
        if ok && whole { Ok(()) } else { Err(trouble.join().unwrap_or_default()) }
    });
    whole.map_err(|e| e.lines().last().filter(|l| !l.is_empty()).unwrap_or("ffmpeg stopped").to_string())?;
    Ok(path)
}

/// Write the pictures, one for every thirtieth of a second. Where one is missing the one before stays.
fn pictures(mut out: impl Write, size: usize, parts: Receiver<Part>, total: &AtomicU64) -> Option<()> {
    let mut now: Option<Fetch> = None;
    let mut written = 0;
    let mut put = |f: &Option<Fetch>, times: u64| {
        for _ in 0..times {
            match f.as_ref().and_then(|f| f.rows(|mut rows| Iterator::try_for_each(&mut rows, |r| out.write_all(r)))) {
                Some(r) => r.ok()?,
                // nothing to show yet: black
                None => out.write_all(&[vec![16; size / 3 * 2], vec![128; size / 3]].concat()).ok()?,
            }
        }
        Some(())
    };
    for p in parts {
        match p {
            Part::Picture(n, f) => {
                put(&now, n - written)?;
                written = n;
                now = Some(f);
            }
            Part::End(n) => {
                total.store(n, Release);
                return put(&now, n - written);
            }
        }
    }
    // the engine is gone: what there is, is kept
    total.store(written + 1, Release);
    put(&now, 1)
}

/// Pass the sound on to ffmpeg, each bit at its own time from the start of the movie.
fn hear(door: &TcpListener, tap: &Tap, began: Instant, rate: f64, total: &AtomicU64) {
    let mut to = loop {
        match door.accept() {
            Ok((to, _)) => break to,
            Err(_) if total.load(Acquire) == u64::MAX => return,
            Err(_) => std::thread::sleep(Duration::from_millis(2)),
        }
    };
    if to.set_nonblocking(false).is_err() {
        return;
    }
    let mut track = Placed::new(rate);
    let mut ended: Option<Instant> = None;
    loop {
        let end = match total.load(Acquire) {
            0 => None,
            u64::MAX => return,
            n => Some((n as f64 / FPS * rate).round() as u64),
        };
        let mut bytes = Vec::new();
        while let Some(s) = tap.next() {
            track.add(&s, s.at.checked_duration_since(began).map_or_else(|| -began.duration_since(s.at).as_secs_f64(), |d| d.as_secs_f64()), &mut bytes);
        }
        // without a sound card the movie goes on in silence
        let past = began.elapsed().as_secs_f64() - 1.0;
        if past * rate > track.at as f64 {
            track.silence((past * rate) as u64 + (rate * 0.5) as u64, &mut bytes);
        }
        if let Some(end) = end {
            let waited = ended.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(500);
            if waited || track.at >= end {
                track.silence(end, &mut bytes);
                let over = (track.at - end) as usize * 8;
                let _ = to.write_all(&bytes[..bytes.len().saturating_sub(over)]);
                return;
            }
        }
        if to.write_all(&bytes).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A sound track that is written from start to end.
struct Placed {
    rate: f64,
    /// Frames so far.
    at: u64,
    /// Frames it is behind (or ahead, below zero), evened out.
    late: f64,
}

impl Placed {
    fn new(rate: f64) -> Placed {
        Placed { rate, at: 0, late: 0.0 }
    }

    fn silence(&mut self, until: u64, out: &mut Vec<u8>) {
        let n = until.saturating_sub(self.at);
        out.resize(out.len() + n as usize * 8, 0);
        self.at += n;
    }

    /// `at`: where the sound belongs, in seconds.
    fn add(&mut self, s: &Sound, at: f64, out: &mut Vec<u8>) {
        let mut frames = s.frames.clone();
        if s.rate != self.rate && s.rate > 0.0 && !frames.is_empty() {
            // another sound card took over during the recording
            let n = (frames.len() as f64 * self.rate / s.rate).round() as usize;
            frames = (0..n).map(|i| {
                let p = i as f64 * s.rate / self.rate;
                let (a, k) = (s.frames[(p as usize).min(s.frames.len() - 1)], p.fract() as f32);
                let b = s.frames[(p as usize + 1).min(s.frames.len() - 1)];
                [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k]
            }).collect();
        }
        let behind = at * self.rate - self.at as f64;
        let mut from = 0;
        if behind.abs() > JUMP * self.rate || self.at == 0 {
            self.late = 0.0;
            if behind > 0.0 {
                self.silence(self.at + behind.round() as u64, out);
            } else {
                from = (-behind.round() as usize).min(frames.len());
            }
        } else {
            // the sound card's clock isn't quite ours: a frame more or less now and then keeps them together
            self.late += (behind - self.late) * 0.05;
            if self.late > 0.002 * self.rate {
                frames.extend(frames.last().copied());
                self.late -= 1.0;
            } else if self.late < -0.002 * self.rate {
                frames.pop();
                self.late += 1.0;
            }
        }
        out.extend(frames[from..].iter().flatten().flat_map(|v| v.to_le_bytes()));
        self.at += (frames.len() - from) as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_lands_where_it_belongs() {
        let sound = |rate: f64, n: usize, v: f32| Sound { at: Instant::now(), rate, frames: vec![[v; 2]; n] };
        let (mut t, mut out) = (Placed::new(1000.0), vec![]);
        // half of the first part is from before the movie
        t.add(&sound(1000.0, 100, 1.0), -0.05, &mut out);
        assert_eq!((t.at, out.len()), (50, 400));
        t.add(&sound(1000.0, 100, 1.0), 0.05, &mut out);
        assert_eq!(t.at, 150);
        // a gap is silent
        t.add(&sound(1000.0, 100, 1.0), 0.4, &mut out);
        assert_eq!((t.at, out.len()), (500, 4000));
        let at = |i: usize| f32::from_le_bytes(out[i * 8..i * 8 + 4].try_into().unwrap());
        assert_eq!([at(149), at(150), at(399), at(400), at(499)], [1.0, 0.0, 0.0, 1.0, 1.0]);
        // another card with half the rate
        t.add(&sound(500.0, 100, 1.0), 0.5, &mut out);
        assert_eq!(t.at, 700);

        // a card that is 0.1% slow and tells the time unevenly stays within a few milliseconds for ten minutes
        let (mut t, mut worst) = (Placed::new(48000.0), 0f64);
        for i in 0..(48000 * 600 / 512) {
            let at = i as f64 * 512.0 / 48000.0 * 1.001 + if i % 2 == 0 { 0.002 } else { -0.002 };
            worst = worst.max((at - t.at as f64 / 48000.0).abs());
            out.clear();
            t.add(&sound(48000.0, 512, 0.0), at.max(0.0), &mut out);
            assert_eq!(out.len() / 8, if i == 0 { 512 + 96 } else { out.len() / 8 });
        }
        assert!(worst < 0.006, "{worst}");
    }

    #[test]
    fn nothing_is_written_over() {
        let dir = std::env::temp_dir().join(format!("arena-free-{}", std::process::id()));
        let p = dir.join("a.png");
        assert_eq!(free(&p).unwrap(), p);
        std::fs::write(&p, "x").unwrap();
        assert_eq!(free(&p).unwrap(), dir.join("a 2.png"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
