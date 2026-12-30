//! Output > Identify Displays: for a moment every display shows its number, as the Output menu counts them.
use crate::engine::core::{configure, submit};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowId, WindowLevel};

const STAY: Duration = Duration::from_millis(3500);
const SIZE: (f64, f64) = (460.0, 280.0);

struct Sign {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    number: String,
    name: String,
}

#[derive(Default)]
pub struct Signs {
    list: Vec<Sign>,
    since: Option<Instant>,
}

impl Signs {
    pub fn show(&mut self, el: &ActiveEventLoop, instance: &wgpu::Instance, adapter: &wgpu::Adapter, device: &wgpu::Device, names: &[String]) -> Result<(), String> {
        self.list.clear();
        for (i, m) in el.available_monitors().enumerate() {
            let k = m.scale_factor();
            let (at, size) = (m.position().to_logical::<f64>(k), m.size().to_logical::<f64>(k));
            let place = winit::dpi::LogicalPosition::new(at.x + (size.width - SIZE.0) / 2.0, at.y + (size.height - SIZE.1) / 2.0);
            let look = Window::default_attributes().with_title("Display").with_inner_size(winit::dpi::LogicalSize::new(SIZE.0, SIZE.1)).with_position(place).with_decorations(false).with_resizable(false).with_window_level(WindowLevel::AlwaysOnTop).with_active(false);
            let window = Arc::new(el.create_window(look).map_err(|e| e.to_string())?);
            let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
            let px = window.inner_size();
            let mut config = surface.get_default_config(adapter, px.width.max(1), px.height.max(1)).ok_or("this display can't be drawn to by the graphics adapter")?;
            let formats = surface.get_capabilities(adapter).formats;
            config.format = formats.iter().copied().find(|f| !f.is_srgb()).unwrap_or(config.format);
            configure(&surface, device, &config);
            window.request_redraw();
            let name = format!("{}   {} × {}", names.get(i).map_or("", |n| n), m.size().width, m.size().height);
            self.list.push(Sign { window, surface, config, number: (i + 1).to_string(), name });
        }
        self.since = Some(Instant::now());
        Ok(())
    }

    /// Take them away when their time is over.
    pub fn tidy(&mut self) {
        if self.since.is_some_and(|t| t.elapsed() > STAY) {
            *self = Signs::default();
        }
    }

    /// Draw the one with this window; false when it isn't one of these.
    pub fn draw(&self, id: WindowId, device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
        let Some(s) = self.list.iter().find(|s| s.window.id() == id) else { return false };
        let ctx = egui::Context::default();
        crate::ui::style(&ctx);
        let k = s.window.scale_factor() as f32;
        let mut input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(s.config.width as f32, s.config.height as f32) / k)), ..Default::default() };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(k);
        let full = ctx.run_ui(input, |ui| crate::ui::identify(ui, &s.number, &s.name));
        let mut painter = egui_wgpu::Renderer::new(device, s.config.format, Default::default());
        let jobs = ctx.tessellate(full.shapes, full.pixels_per_point);
        for (id, deltas) in &full.textures_delta.set {
            deltas.iter().for_each(|d| painter.update_texture(device, queue, *id, d));
        }
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [s.config.width, s.config.height], pixels_per_point: full.pixels_per_point };
        let (wgpu::CurrentSurfaceTexture::Success(frame) | wgpu::CurrentSurfaceTexture::Suboptimal(frame)) = s.surface.get_current_texture() else {
            s.window.request_redraw();
            return true;
        };
        let mut enc = device.create_command_encoder(&Default::default());
        let extra = painter.update_buffers(device, queue, &mut enc, &jobs, &screen);
        {
            let view = frame.texture.create_view(&Default::default());
            let mut pass = enc
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("display number"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            painter.render(&mut pass, &jobs, &screen);
        }
        submit(queue, extra.into_iter().chain([enc.finish()]));
        queue.present(frame);
        true
    }
}
