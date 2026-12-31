//! Arena Mixer: the main window, drawn with egui on the same graphics device as the engine, and the output windows
//! the engine draws into by itself. How the parts fit together: docs/ARCHITECTURE.md.
//!
//! arena_mixer [--clips <folder> | --comp <composition file>] [--screenshot <file.png>] [--bench <seconds>] [--stall]
//!   [--data <folder>]: preferences and shows are kept there. Check runs without it neither read nor write any.
//!   [--do "click deck:1" --do "right clip:0:0" ...]: worked by itself before the screenshot, by the names in src/ui
#![cfg_attr(windows, windows_subsystem = "windows")] // no black text window beside the app

mod artnet;
mod camera;
mod compose;
mod control;
#[cfg(target_os = "macos")]
mod cover;
mod engine;
mod fetch;
mod files;
mod identify;
mod label;
mod live;
mod osc;
mod record;
mod rules;
mod sound;
mod still;
mod stock;
mod ui;
mod words;

use engine::core::{configure, submit, OutputWindow};
use live::{Live, Output};
use rules::types::{Clip, Comp, Defaults, Layer, Source};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Fullscreen, Window, WindowId};

/// The ffmpeg helper: next to the program, or else one that is installed.
pub(crate) fn find_ffmpeg() -> Option<PathBuf> {
    let name = format!("ffmpeg{}", std::env::consts::EXE_SUFFIX);
    let beside = std::env::current_exe().ok()?.parent()?.join(&name);
    if beside.is_file() {
        return Some(beside);
    }
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(&name)).find(|p| p.is_file())
}

/// Start the helper with this; on Windows it would otherwise open a text window every time.
pub(crate) fn helper(ffmpeg: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut c = std::process::Command::new(ffmpeg);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // CREATE_NO_WINDOW
    c
}

/// The output window's size, kept up to date by the window events so the engine never has to ask the window.
struct Sized(Arc<AtomicU64>);

impl OutputWindow for Sized {
    fn size(&self) -> (u32, u32) {
        let v = self.0.load(Ordering::Relaxed);
        ((v >> 32) as u32, v as u32)
    }
}

fn pack(s: winit::dpi::PhysicalSize<u32>) -> u64 {
    (s.width as u64) << 32 | s.height as u64
}

struct Args {
    clips: Option<PathBuf>,
    comp: Option<PathBuf>,
    screenshot: Option<PathBuf>,
    bench: Option<f64>,
    stall: bool,
    steps: Vec<String>,
    data: Option<PathBuf>,
}

/// Keeps the computer and its displays awake while there is an output or a clip is to start by itself.
#[derive(Default)]
struct Awake(Option<std::process::Child>);

impl Awake {
    fn set(&mut self, on: bool) {
        // caffeinate comes with macOS; it ends by itself with this app
        #[cfg(target_os = "macos")]
        if on && self.0.is_none() {
            self.0 = std::process::Command::new("/usr/bin/caffeinate").args(["-d", "-i", "-w", &std::process::id().to_string()]).spawn().ok();
        }
        if !on {
            if let Some(mut c) = self.0.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }
}

struct Gui {
    awake: Awake,
    /// Outputs that fill a display.
    #[cfg(target_os = "macos")]
    covers: HashMap<String, cover::Cover>,
    signs: identify::Signs,
    adapter: wgpu::Adapter,
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    instance: wgpu::Instance,
    device: wgpu::Device,
    queue: wgpu::Queue,
    ctx: egui::Context,
    input: egui_winit::State,
    painter: egui_wgpu::Renderer,
    live: Live,
    ui: ui::State,
    keys: winit::keyboard::ModifiersState,
    /// When the displays were last looked for.
    displays_at: Option<Instant>,
    /// Mouse events of a check run, one frame each.
    script: Vec<egui::Event>,
    textures: HashMap<String, (wgpu::TextureView, egui::TextureId)>,
    outputs: HashMap<String, (Arc<Window>, Arc<AtomicU64>)>,
    /// When everything was loaded (measuring starts then).
    ready: Option<Instant>,
    last: Instant,
    gaps: Vec<f32>,
}

struct App {
    args: Args,
    gui: Option<Gui>,
}

/// DXV clips of a folder spread over four layers (only DXV: it plays without the ffmpeg helper).
fn show_from(dir: &Path) -> Comp {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    files.sort();
    let mut clips = files.iter().filter_map(|p| {
        let name = p.file_stem()?.to_string_lossy().to_string();
        let path = p.to_string_lossy().to_string();
        if p.extension()? != "mov" || name.starts_with("._") || !engine::media::video_info(&path, false).is_ok_and(|i| i.how == "dxv") {
            return None;
        }
        let name = name.replace("_DXV Normal Quality No Alpha", "").replace("_Custom", "").replace('_', " ");
        Some(Clip::new(Source::new(serde_json::json!({ "type": "video", "path": path })), Some(&name)))
    });
    let d = Defaults::default();
    let mut comp = Comp { width: 1920.0, height: 1080.0, ..Comp::empty(&d) };
    comp.layers = (0..4).map(|i| Layer { opacity: if i == 0 { 1.0 } else { 0.5 }, blend: if i == 0 { "Alpha" } else { "Add" }.into(), ..Layer::new(i, &d) }).collect();
    comp.decks[0].clips = vec![vec![None; comp.columns.len()]; 4];
    for row in &mut comp.decks[0].clips {
        row.iter_mut().take(7).for_each(|slot| *slot = clips.next());
    }
    comp
}

impl Gui {
    fn new(el: &ActiveEventLoop, args: &Args) -> Result<Gui, String> {
        let window = Arc::new(el.create_window(Window::default_attributes().with_title("Arena Mixer").with_inner_size(winit::dpi::LogicalSize::new(1440.0, 868.0)).with_min_inner_size(winit::dpi::LogicalSize::new(1100.0, 700.0))).map_err(|e| e.to_string())?);
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: Some(&surface), ..Default::default() })).map_err(|e| e.to_string())?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { label: Some("arena"), required_features: wgpu::Features::TEXTURE_COMPRESSION_BC & adapter.features(), ..Default::default() })).map_err(|e| e.to_string())?;
        let size = window.inner_size();
        let caps = surface.get_capabilities(&adapter);
        let mut config = surface.get_default_config(&adapter, size.width.max(1), size.height.max(1)).ok_or("this window can't be drawn to by the graphics adapter")?;
        config.format = caps.formats.iter().copied().find(|f| !f.is_srgb()).unwrap_or(caps.formats[0]);
        config.present_mode = wgpu::PresentMode::Fifo;
        configure(&surface, &device, &config);
        let ctx = egui::Context::default();
        ui::style(&ctx);
        let input = egui_winit::State::new(ctx.clone(), egui::ViewportId::ROOT, &window, Some(window.scale_factor() as f32), None, Some(device.limits().max_texture_dimension_2d as usize));
        let painter = egui_wgpu::Renderer::new(&device, config.format, Default::default());
        let check = args.bench.is_some() || args.screenshot.is_some();
        let store = match &args.data {
            Some(dir) => files::Store { dir: Some(dir.clone()) },
            None if check => files::Store::default(),
            None => files::Store::user(),
        };
        let given = match &args.comp {
            Some(p) => {
                let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
                Some(rules::model::open(serde_json::from_str(&text).map_err(|e| e.to_string())?, &Defaults::default())?)
            }
            None => args.clips.as_deref().map(show_from),
        };
        let (mut show, mut state) = ui::start(store, given);
        let card = adapter.get_info();
        state.graphics = format!("{} ({:?}, {} {})", card.name, card.backend, card.driver, card.driver_info).trim().into();
        // measuring needs clips that play
        if args.bench.is_some() || (check && args.data.is_none()) {
            for i in 0..show.comp.layers.len() {
                rules::model::trigger(&show.comp, &mut show.rt, i, i);
            }
            show.select(rules::shortcuts::Selection::Clip(0, 0));
        }
        let live = Live::start(show, adapter.clone(), device.clone(), queue.clone());
        // check runs leave devices and the network alone
        if !check || args.data.is_some() {
            control::start(live.shared.clone());
            // measuring is done without a sound
            sound::start(live.shared.clone(), check);
        }
        let now = Instant::now();
        Ok(Gui {
            awake: Default::default(),
            #[cfg(target_os = "macos")]
            covers: HashMap::new(),
            signs: Default::default(), adapter, window, surface, config, instance, device, queue, ctx, input, painter, live, ui: state, displays_at: None, keys: Default::default(), script: vec![], textures: HashMap::new(), outputs: HashMap::new(), ready: None, last: now, gaps: Vec::new() })
    }

    /// Open, move or close an output window: "output" is the composition, "screen:<id>" a screen of Advanced Output.
    fn output(&mut self, el: &ActiveEventLoop, name: &str, to: ui::Out) {
        if to == ui::Out::Closed {
            self.ui.open.remove(name);
            #[cfg(target_os = "macos")]
            self.covers.remove(name);
            if self.outputs.remove(name).is_some() {
                self.live.close_output(name);
            }
            return;
        }
        let full = match to {
            ui::Out::Display(i) => el.available_monitors().nth(i),
            _ => None,
        };
        if self.outputs.contains_key(name) {
            return self.fill(el, name, full);
        }
        let (title, shape, what) = {
            let show = self.live.shared.show.lock().unwrap();
            let (s, id) = (&show.session, name.strip_prefix("screen:"));
            match id.and_then(|id| s.screens.iter().find(|x| x.id == id)) {
                Some(x) => (x.name.clone(), (x.width, x.height), Output::Screen(x.id.clone())),
                None if id.is_some() => return,
                None => ("Arena Mixer output".into(), (s.comp.width, s.comp.height), Output::Composition),
            }
        };
        let k = (960.0 / shape.0).min(720.0 / shape.1);
        let look = Window::default_attributes().with_title(title).with_inner_size(winit::dpi::LogicalSize::new((shape.0 * k).max(160.0), (shape.1 * k).max(90.0)));
        let made = el.create_window(look).map_err(|e| e.to_string()).and_then(|w| {
            let w = Arc::new(w);
            self.instance.create_surface(w.clone()).map(|s| (w, s)).map_err(|e| e.to_string())
        });
        match made {
            Ok((window, surface)) => {
                let size = Arc::new(AtomicU64::new(pack(window.inner_size())));
                self.live.open_output(name, what, Box::new(Sized(size.clone())), surface);
                place(&self.live, name, &window);
                self.outputs.insert(name.into(), (window, size));
                self.ui.open.insert(name.into());
                if full.is_some() {
                    self.fill(el, name, full);
                }
            }
            Err(e) => *self.live.shared.error.lock().unwrap() = Some(e),
        }
    }

    /// Let an output fill a display, or make it a window again.
    fn fill(&mut self, el: &ActiveEventLoop, name: &str, display: Option<winit::monitor::MonitorHandle>) {
        let Some((window, _)) = self.outputs.get(name) else { return };
        #[cfg(target_os = "macos")]
        {
            let all: Vec<_> = el.available_monitors().collect();
            if let Some(mut c) = self.covers.remove(name) {
                c.lift(window);
            }
            if let (Some(d), true) = (&display, all.len() > 1) {
                window.set_fullscreen(None);
                // the controls don't stay behind it
                if self.window.current_monitor().as_ref() == Some(d) {
                    if let Some(other) = all.iter().find(|m| *m != d) {
                        self.window.set_fullscreen(None);
                        self.window.set_outer_position(other.position());
                    }
                }
                let mut c = cover::Cover::new(d);
                c.fit(window, &all);
                self.covers.insert(name.into(), c);
                return place(&self.live, name, window);
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = el;
        window.set_fullscreen(display.map(|d| Fullscreen::Borderless(Some(d))));
    }

    /// Every display shows its number.
    fn identify(&mut self, el: &ActiveEventLoop) {
        let names: Vec<String> = self.ui.displays.iter().map(|d| d.name.clone()).collect();
        if let Err(e) = self.signs.show(el, &self.instance, &self.adapter, &self.device, &names) {
            *self.live.shared.error.lock().unwrap() = Some(format!("Identify Displays: {e}"));
        }
    }

    /// The Output menu lists the displays; a projector can be plugged in at any time.
    fn displays(&mut self, el: &ActiveEventLoop) {
        if self.displays_at.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
            self.displays_at = Some(Instant::now());
            let waits = !rules::schedule::coming(&self.live.shared.show.lock().unwrap().session.comp, rules::schedule::now()).is_empty();
            self.awake.set(waits || !self.outputs.is_empty());
            #[cfg(target_os = "macos")]
            {
                let all: Vec<_> = el.available_monitors().collect();
                for (name, c) in &mut self.covers {
                    if let Some((window, _)) = self.outputs.get(name) {
                        c.fit(window, &all);
                    }
                }
            }
            self.ui.displays.clear();
            for (i, m) in el.available_monitors().enumerate() {
                let name = m.name().unwrap_or_else(|| format!("Display {}", i + 1));
                // two projectors of one kind have the same name
                let same = self.ui.displays.iter().filter(|d| d.name == name || d.name.starts_with(&format!("{name} #"))).count();
                self.ui.displays.push(ui::Display { name: if same > 0 { format!("{name} #{}", same + 1) } else { name }, size: m.size().into() });
            }
        }
    }

    /// The engine's pictures as egui textures: the same memory on the graphics card, nothing is copied.
    fn textures(&mut self) -> HashMap<String, egui::TextureId> {
        let pictures = self.live.shared.pictures.lock().unwrap().clone();
        self.textures.retain(|name, (_, id)| pictures.contains_key(name) || {
            self.painter.free_texture(id);
            false
        });
        for (name, p) in pictures {
            match self.textures.get_mut(&name) {
                Some((view, _)) if *view == p.view => {}
                Some((view, id)) => {
                    self.painter.update_egui_texture_from_wgpu_texture(&self.device, &p.view, wgpu::FilterMode::Linear, *id);
                    *view = p.view;
                }
                None => {
                    let id = self.painter.register_native_texture(&self.device, &p.view, wgpu::FilterMode::Linear);
                    self.textures.insert(name, (p.view, id));
                }
            }
        }
        self.textures.iter().map(|(n, (_, id))| (n.clone(), *id)).collect()
    }

    /// Draw the interface. With `shot`, into a picture file instead of the window.
    fn frame(&mut self, shot: Option<&Path>) -> Result<ui::Asked, String> {
        let textures = self.textures();
        let mut raw = self.input.take_egui_input(&self.window);
        raw.time = Some(live::seconds());
        // Tab would move from button to button, and the space bar would then press one
        if !self.ctx.text_edit_focused() {
            raw.events.retain(|e| !matches!(e, egui::Event::Key { key: egui::Key::Tab, .. }));
        }
        // the window isn't told where the pointer is while another app drags files over it
        if self.ui.hovering || !self.ui.dropped.is_empty() {
            raw.events.extend(pointer(&self.window).map(|(x, y)| egui::Event::PointerMoved(egui::pos2(x, y) / self.ctx.zoom_factor())));
        }
        if !self.script.is_empty() {
            raw.events = vec![self.script.remove(0)];
        }
        let fps = 1000.0 * self.gaps.len().min(60) as f32 / self.gaps.iter().rev().take(60).sum::<f32>().max(1.0);
        let ctx = self.ctx.clone();
        let full = ctx.run_ui(raw, |ui| ui::draw(ui, &mut self.ui, &self.live.shared, &textures, fps));
        let asked = self.ui.asked();
        self.input.handle_platform_output(&self.window, full.platform_output);
        let jobs = ctx.tessellate(full.shapes, full.pixels_per_point);
        for (id, deltas) in &full.textures_delta.set {
            for d in deltas {
                self.painter.update_texture(&self.device, &self.queue, *id, d);
            }
        }
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [self.config.width, self.config.height], pixels_per_point: full.pixels_per_point };
        let mut enc = self.device.create_command_encoder(&Default::default());
        let extra = self.painter.update_buffers(&self.device, &self.queue, &mut enc, &jobs, &screen);
        let (w, h) = (self.config.width, self.config.height);
        let (frame, held) = if shot.is_some() {
            let t = self.device.create_texture(&wgpu::TextureDescriptor { label: Some("shot"), size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: self.config.format, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[] });
            (None, Some(t))
        } else {
            match self.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => (Some(t), None),
                wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                    configure(&self.surface, &self.device, &self.config);
                    (None, None)
                }
                _ => {
                    // hidden behind another window: nothing to draw into, so don't spin
                    std::thread::sleep(Duration::from_millis(15));
                    (None, None)
                }
            }
        };
        if let Some(t) = frame.as_ref().map(|f| &f.texture).or(held.as_ref()) {
            let view = t.create_view(&Default::default());
            let mut pass = enc
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("interface"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            self.painter.render(&mut pass, &jobs, &screen);
        }
        let row = (w * 4).div_ceil(256) * 256;
        let read = held.map(|t| {
            let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("shot"), size: (row * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
            enc.copy_texture_to_buffer(t.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } }, wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
            buf
        });
        submit(&self.queue, extra.into_iter().chain([enc.finish()]));
        if let Some(f) = frame {
            self.queue.present(f);
        }
        for id in &full.textures_delta.free {
            self.painter.free_texture(id);
        }
        if let (Some(path), Some(buf)) = (shot, read) {
            buf.map_async(wgpu::MapMode::Read, .., |_| {});
            self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
            let data = buf.get_mapped_range(..).map_err(|e| format!("{e:?}"))?;
            let swap = matches!(self.config.format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
            let mut px = Vec::with_capacity((w * h * 3) as usize);
            for y in 0..h as usize {
                for c in data[y * row as usize..][..w as usize * 4].chunks_exact(4) {
                    px.extend_from_slice(&if swap { [c[2], c[1], c[0]] } else { [c[0], c[1], c[2]] });
                }
            }
            let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path).map_err(|e| e.to_string())?), w, h);
            e.set_color(png::ColorType::Rgb);
            e.write_header().and_then(|mut wr| wr.write_image_data(&px)).map_err(|e| e.to_string())?;
        }
        Ok(asked)
    }
}

/// Tell the engine which display an output window is on.
fn place(live: &Live, name: &str, window: &Window) {
    let display = window.current_monitor().map_or((0, 0), |m| m.size().into());
    live.shared.places.lock().unwrap().insert(name.into(), (window.scale_factor(), display));
}

/// Where the pointer is in the window, asked from the system.
#[cfg(target_os = "macos")]
fn pointer(window: &Window) -> Option<(f32, f32)> {
    // counted from the bottom left of the main display
    let p = objc2_app_kit::NSEvent::mouseLocation();
    let main = window.primary_monitor()?;
    let high = f64::from(main.size().height) / main.scale_factor();
    let at = window.inner_position().ok()?.to_logical::<f64>(window.scale_factor());
    Some(((p.x - at.x) as f32, (high - p.y - at.y) as f32))
}

/// Not known here: files go to the selected slot.
#[cfg(not(target_os = "macos"))]
fn pointer(_: &Window) -> Option<(f32, f32)> {
    None
}

fn report(name: &str, list: &[f32]) {
    if list.is_empty() {
        return println!("{name}: nothing measured");
    }
    let mut s = list.to_vec();
    s.sort_by(f32::total_cmp);
    let at = |q: f32| s[((s.len() - 1) as f32 * q) as usize];
    let mean = s.iter().sum::<f32>() / s.len() as f32;
    println!("{name}: {} frames, mean {mean:.2} ms ({:.1}/s), median {:.2}, 99% {:.2}, longest {:.2}, over 25 ms: {}", s.len(), 1000.0 / mean, at(0.5), at(0.99), at(1.0), s.iter().filter(|x| **x > 25.0).count());
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gui.is_some() {
            return;
        }
        match Gui::new(el, &self.args) {
            Ok(mut g) => {
                if self.args.bench.is_some() {
                    g.output(el, "output", ui::Out::Window);
                }
                g.window.request_redraw();
                self.gui = Some(g);
            }
            Err(e) => {
                eprintln!("Arena Mixer can't start: {e}");
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(g) = &mut self.gui else { return };
        if id != g.window.id() {
            if matches!(event, WindowEvent::RedrawRequested) && g.signs.draw(id, &g.device, &g.queue) {
                return;
            }
            let Some((name, (window, size))) = g.outputs.iter().find(|o| o.1 .0.id() == id) else { return };
            if matches!(event, WindowEvent::Resized(_) | WindowEvent::Moved(_) | WindowEvent::ScaleFactorChanged { .. }) {
                place(&g.live, name, window);
            }
            match event {
                WindowEvent::Resized(s) => size.store(pack(s), Ordering::Relaxed),
                WindowEvent::CloseRequested => {
                    let name = name.clone();
                    g.output(el, &name, ui::Out::Closed);
                }
                WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed && !event.repeat => match event.logical_key.to_text() {
                    Some(k @ ("f" | "F" | "\u{1b}")) => {
                        #[cfg(target_os = "macos")]
                        let full = window.fullscreen().is_some() || g.covers.contains_key(name);
                        #[cfg(not(target_os = "macos"))]
                        let full = window.fullscreen().is_some();
                        let to = if full || k == "\u{1b}" { None } else { window.current_monitor() };
                        let name = name.clone();
                        g.fill(el, &name, to);
                    }
                    _ => {}
                },
                _ => {}
            }
            return;
        }
        if let WindowEvent::KeyboardInput { event: k, .. } = &event {
            if let winit::keyboard::PhysicalKey::Code(code) = k.physical_key {
                g.ui.keys.push(ui::Key { code: format!("{code:?}"), down: k.state == ElementState::Pressed, shift: g.keys.shift_key(), alt: g.keys.alt_key(), command: g.keys.super_key() || g.keys.control_key() });
            }
        }
        // ⌘V: egui only passes on text to paste, and a clip is pasted without any
        if let WindowEvent::KeyboardInput { event: k, .. } = &event {
            let command = if cfg!(target_os = "macos") { g.keys.super_key() } else { g.keys.control_key() };
            if command && k.state == ElementState::Pressed && !k.repeat {
                match k.logical_key.to_text().map(str::to_lowercase).as_deref() {
                    Some("v") => g.ui.paste = true,
                    // there is no menu at the top of the screen that does these
                    #[cfg(target_os = "macos")]
                    Some("h") => winit::platform::macos::ActiveEventLoopExtMacOS::hide_application(el),
                    #[cfg(target_os = "macos")]
                    Some("m") => g.window.set_minimized(true),
                    _ => {}
                }
            }
        }
        let _ = g.input.on_window_event(&g.window, &event);
        match event {
            WindowEvent::CloseRequested => g.ui.close = true,
            WindowEvent::HoveredFile(_) => g.ui.hovering = true,
            WindowEvent::HoveredFileCancelled => g.ui.hovering = false,
            WindowEvent::DroppedFile(p) => {
                g.ui.hovering = false;
                g.ui.dropped.push(p);
            }
            WindowEvent::Focused(false) => g.live.shared.show.lock().unwrap().session.release_keys(live::seconds()),
            WindowEvent::ModifiersChanged(m) => g.keys = m.state(),
            WindowEvent::Resized(s) if s.width > 0 && s.height > 0 => {
                g.config.width = s.width;
                g.config.height = s.height;
                configure(&g.surface, &g.device, &g.config);
            }
            WindowEvent::RedrawRequested => {
                g.displays(el);
                match g.frame(None) {
                    Ok(asked) => {
                        for (name, to) in asked.outputs {
                            g.output(el, &name, to);
                        }
                        if asked.identify {
                            g.identify(el);
                        }
                        g.signs.tidy();
                        if asked.quit {
                            return el.exit();
                        }
                    }
                    Err(e) => eprintln!("interface: {e}"),
                }
                let gap = g.last.elapsed().as_secs_f32() * 1000.0;
                g.last = Instant::now();
                g.gaps.push(gap);
                if g.gaps.len() > 7200 {
                    g.gaps.drain(..3600);
                }
                if g.ready.is_none() {
                    if let Some((shaders, clips)) = *g.live.shared.ready.lock().unwrap() {
                        g.ready = Some(Instant::now());
                        if self.args.bench.is_some() {
                            println!("start: shaders {shaders:.2} s, pictures in the grid {clips:.2} s");
                            g.gaps.clear();
                            *g.live.shared.stats.lock().unwrap() = Default::default();
                        }
                    }
                }
                if g.ready.is_some() && g.script.is_empty() && !self.args.steps.is_empty() {
                    let step = self.args.steps.remove(0);
                    let (how, name) = step.split_once(' ').unwrap_or(("click", &step));
                    match g.ui.place(name) {
                        Some(pos) => {
                            let button = if how == "right" { egui::PointerButton::Secondary } else { egui::PointerButton::Primary };
                            let press = |pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() };
                            g.script = std::iter::once(egui::Event::PointerMoved(pos)).chain((how != "over").then(|| [press(true), press(false)]).into_iter().flatten()).chain(vec![egui::Event::PointerMoved(pos); 12]).collect();
                        }
                        None => println!("{name} isn't on screen"),
                    }
                }
                let run = g.ready.map_or(-1.0, |t| t.elapsed().as_secs_f64());
                if self.args.stall && run > 0.0 && g.gaps.len() % 60 == 59 {
                    std::thread::sleep(Duration::from_millis(400));
                }
                if run > self.args.bench.unwrap_or(1.0) && g.script.is_empty() && self.args.steps.is_empty() && (self.args.bench.is_some() || self.args.screenshot.is_some()) {
                    if self.args.bench.is_some() {
                        let s = g.live.shared.stats.lock().unwrap();
                        report("interface", &g.gaps);
                        report("engine   ", &s.gaps);
                        report("  before drawing", &s.work);
                        let a = *g.live.shared.sound.stats.lock().unwrap();
                        if a.blocks > 0 {
                            println!("sound    : off the playhead by {:.2} ms on average, {:.2} ms at most, {} jumps", a.sum / a.blocks as f64 * 1000.0, a.longest * 1000.0, a.jumps);
                        }
                    }
                    if let Some(p) = &self.args.screenshot {
                        if let Err(e) = g.frame(Some(p)) {
                            eprintln!("screenshot: {e}");
                        }
                    }
                    if let Some(e) = g.live.shared.error.lock().unwrap().as_ref() {
                        println!("error: {e}");
                    }
                    el.exit();
                    return;
                }
                g.window.request_redraw();
            }
            _ => {}
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(g) = &mut self.gui {
            g.live.shared.record.finish();
            ui::finish(&g.live.shared.show.lock().unwrap().session, &mut g.ui);
        }
    }
}

fn main() {
    let mut args = Args { clips: None, comp: None, screenshot: None, bench: None, stall: false, steps: vec![], data: None };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--comp" => args.comp = it.next().map(Into::into),
            "--clips" => args.clips = it.next().map(Into::into),
            "--screenshot" => args.screenshot = it.next().map(Into::into),
            "--bench" => args.bench = it.next().and_then(|s| s.parse().ok()),
            "--do" => args.steps.extend(it.next()),
            "--data" => args.data = it.next().map(Into::into),
            "--stall" => args.stall = true,
            other => return eprintln!("unknown option {other}"),
        }
    }
    let mut el = EventLoop::builder();
    // the Quit of the usual menu ends the app without asking about unsaved changes
    #[cfg(target_os = "macos")]
    winit::platform::macos::EventLoopBuilderExtMacOS::with_default_menu(&mut el, false);
    let el = el.build().expect("a display is available");
    if let Err(e) = el.run_app(&mut App { args, gui: None }) {
        eprintln!("Arena Mixer stopped: {e}");
    }
}
