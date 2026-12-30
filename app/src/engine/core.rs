//! The drawing core. For every frame it gets the list of drawing steps the composition needs (`FrameMsg`, made in
//! src/compose.rs) and a block of bytes the steps refer to by offset (uniform values and the corners of warped
//! slices), carries them out on the graphics card and shows the result in the output windows.
use crate::fetch::Fetch;
use super::media::{ahead::Ahead, dxv, mov, piped};
use super::shaders::Shader;
use std::collections::HashMap;
use std::sync::Mutex;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// The buffers of a composition with 16 bits per channel. Media stay as they are.
pub(crate) const DEEP: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Uniform blocks in a frame message start at multiples of this (the graphics card's rule for offsets).
const UNIFORM_ALIGN: u64 = 256;

#[derive(Default)]
pub(crate) struct TexRef {
    /// a named picture buffer drawn earlier
    pub(crate) f: Option<String>,
    /// a picture of a clip
    pub(crate) m: Option<String>,
}

#[derive(Default)]
pub(crate) struct Op {
    /// Draw: shader key, target buffer, its size, where the uniform block is, the textures in binding order.
    pub(crate) k: Option<String>,
    pub(crate) t: Option<String>,
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) u: u64,
    pub(crate) x: Vec<Option<TexRef>>,
    /// Draw over what the target already holds instead of starting from an empty picture.
    pub(crate) l: bool,
    /// A warped slice: its vertices (x, y, s, t as 32-bit floats) are at `at` in the block of bytes, `n` of them.
    pub(crate) mesh: Option<MeshRef>,
    /// Show buffer `f` in output window `out`.
    pub(crate) out: Option<String>,
    pub(crate) f: Option<String>,
}

#[derive(Default)]
pub(crate) struct MeshRef {
    pub(crate) at: usize,
    pub(crate) n: u32,
}

/// A video the engine plays itself: which picture id it feeds, the file, and the moment wanted (seconds).
#[derive(Default)]
pub(crate) struct VideoReq {
    pub(crate) m: String,
    pub(crate) path: String,
    pub(crate) t: f64,
}

/// A DXV file being played: each frame's texture data goes to the graphics card as it is.
pub(crate) struct Player {
    pub(crate) path: String,
    pub(crate) frames: Ahead,
    pub(crate) track: std::sync::Arc<mov::Track>,
    pub(crate) dec: dxv::Decoder,
    pub(crate) format: dxv::Format,
    pub(crate) tex: Target,
    /// High Quality: the colour, half the size.
    pub(crate) colour: Option<Target>,
    /// When the texture isn't the picture yet, the picture made of it: cut out where the texture is larger (sizes are
    /// rounded up for the blocks), and brightness and colour put together for High Quality.
    pub(crate) exact: Option<(Target, wgpu::BindGroup)>,
    pub(crate) last: usize,
}

/// A file decoded by the ffmpeg helper, and the picture its frames go into.
pub(crate) struct PipedPlayer {
    pub(crate) path: String,
    pub(crate) piped: piped::Piped,
    pub(crate) tex: Target,
}

#[derive(Default)]
pub(crate) struct FrameMsg {
    pub(crate) ops: Vec<Op>,
    /// The buffer whose pixels are wanted back (tests).
    pub(crate) grab: Option<String>,
    /// The uniform blocks are the first `ulen` bytes of the block of bytes; what else there is comes after.
    pub(crate) ulen: usize,
    /// 16 bits per channel
    pub(crate) deep: bool,
}

pub(crate) struct Target {
    pub(crate) tex: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
    pub(crate) w: u32,
    pub(crate) h: u32,
}

pub(crate) struct Program {
    pub(crate) meta: Shader,
    pub(crate) layout: wgpu::BindGroupLayout,
    module: wgpu::ShaderModule,
    /// Drawn through a mesh of vertices (warped slices) instead of over the whole target.
    meshed: bool,
    /// By the format of the buffer it draws into.
    pipes: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
}

/// What the engine needs from the window it shows a picture in.
pub trait OutputWindow: Send {
    fn size(&self) -> (u32, u32);
}

pub(crate) struct Output {
    pub(crate) window: Box<dyn OutputWindow>,
    pub(crate) surface: wgpu::Surface<'static>,
    pub(crate) config: wgpu::SurfaceConfiguration,
}

/// The whole target as a strip of four corners, as 0.4.1's WebGL renderer drew it, so that values worked out per
/// pixel from the position come out the same to the last bit.
const VERTEX: &str = r#"
struct V { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn main(@builtin(vertex_index) i: u32) -> V {
  var p = array<vec2<f32>, 4>(vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, 1.0));
  var o: V;
  o.pos = vec4<f32>(p[i], 0.0, 1.0);
  o.uv = p[i] * 0.5 + vec2<f32>(0.5, 0.5);
  return o;
}
"#;

/// Vertices of a warped slice: where on the screen (clip space) and which point of the slice (s, t).
const MESH_VERTEX: &str = r#"
struct V { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) st: vec2<f32> };
@vertex fn main(@location(0) pos: vec2<f32>, @location(1) st: vec2<f32>) -> V {
  var o: V;
  o.pos = vec4<f32>(pos, 0.0, 1.0);
  o.uv = pos * 0.5 + vec2<f32>(0.5, 0.5);
  o.st = st;
  return o;
}
"#;

/// How far text is from the corner of the window (pixels).
const LABEL_AT: f32 = 16.0;

/// Puts a picture buffer into a window, whole and undistorted.
const BLIT: &str = r#"
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
struct V { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs(@builtin(vertex_index) i: u32) -> V {
  var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
  var o: V;
  o.pos = vec4<f32>(p[i], 0.0, 1.0);
  o.uv = vec2<f32>((p[i].x + 1.0) * 0.5, 1.0 - (p[i].y + 1.0) * 0.5);
  return o;
}
@fragment fn fs(v: V) -> @location(0) vec4<f32> { return vec4<f32>(textureSample(tex, samp, v.uv).rgb, 1.0); }
@fragment fn over(v: V) -> @location(0) vec4<f32> { return textureSample(tex, samp, v.uv); }
"#;

/// Cuts the picture out of a texture that is a little larger than it (top-left part). `kind` 1: that one holds the
/// brightness (and the alpha when it is 2), and `colour` the colour as Co and Cg.
const CROP: &str = r#"
struct U { scale: vec2<f32>, kind: f32, pad: f32 };
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> u: U;
@group(0) @binding(3) var colour: texture_2d<f32>;
struct V { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs(@builtin(vertex_index) i: u32) -> V {
  var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
  var o: V;
  o.pos = vec4<f32>(p[i], 0.0, 1.0);
  o.uv = vec2<f32>((p[i].x + 1.0) * 0.5, 1.0 - (p[i].y + 1.0) * 0.5) * u.scale;
  return o;
}
@fragment fn fs(v: V) -> @location(0) vec4<f32> {
  let t = textureSample(tex, samp, v.uv);
  let c = textureSample(colour, samp, v.uv).rg - 128.0 / 255.0;
  if (u.kind == 0.0) { return t; }
  return vec4<f32>(clamp(vec3<f32>(t.r + c.r - c.g, t.r + c.g, t.r - c.r - c.g), vec3<f32>(0.0), vec3<f32>(1.0)), select(1.0, t.g, u.kind == 2.0));
}
"#;

/// The interface and the engine share the graphics card from two threads. Setting up a window's surface waits until
/// the card has nothing to do, and fails when the other thread hands it work just then: the two never overlap.
static CARD: Mutex<()> = Mutex::new(());

pub(crate) fn submit(queue: &wgpu::Queue, work: impl IntoIterator<Item = wgpu::CommandBuffer>) {
    let _card = CARD.lock().unwrap_or_else(|e| e.into_inner());
    queue.submit(work);
}

pub(crate) fn configure(surface: &wgpu::Surface, device: &wgpu::Device, config: &wgpu::SurfaceConfiguration) {
    let _card = CARD.lock().unwrap_or_else(|e| e.into_inner());
    surface.configure(device, config);
}

pub(crate) struct Core {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) adapter: wgpu::Adapter,
    pub(crate) vertex: wgpu::ShaderModule,
    pub(crate) sampler: wgpu::Sampler,
    pub(crate) blank: wgpu::TextureView,
    pub(crate) programs: HashMap<String, Program>,
    pub(crate) targets: HashMap<String, Target>,
    pub(crate) media: HashMap<String, Target>,
    pub(crate) videos: HashMap<String, Player>,
    pub(crate) pipes: HashMap<String, PipedPlayer>,
    pub(crate) ffmpeg: Option<std::path::PathBuf>,
    pub(crate) crop: Option<(wgpu::BindGroupLayout, wgpu::RenderPipeline)>,
    pub(crate) uniforms: Option<(wgpu::Buffer, u64)>,
    pub(crate) outputs: HashMap<String, Output>,
    /// How a picture gets into a window, and text over it.
    pub(crate) blit: Option<(wgpu::BindGroupLayout, HashMap<wgpu::TextureFormat, [wgpu::RenderPipeline; 2]>)>,
    /// Text in the corner of an output window, by the name of the window.
    pub(crate) labels: HashMap<String, Target>,
    pub(crate) errors: std::sync::Arc<Mutex<Vec<String>>>,
}

fn texture(device: &wgpu::Device, w: u32, h: u32, usage: wgpu::TextureUsages) -> Target {
    texture_as(device, w, h, usage, FORMAT)
}

fn texture_as(device: &wgpu::Device, w: u32, h: u32, usage: wgpu::TextureUsages, format: wgpu::TextureFormat) -> Target {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    Target { tex, view, w: w.max(1), h: h.max(1) }
}

impl Core {
    /// The core on a graphics device that is already open (shared with the interface).
    pub(crate) fn with(adapter: wgpu::Adapter, device: wgpu::Device, queue: wgpu::Queue, ffmpeg: Option<std::path::PathBuf>) -> Core {
        // a drawing mistake is reported, it doesn't take the app down
        let errors = std::sync::Arc::new(Mutex::new(Vec::new()));
        let sink = errors.clone();
        device.on_uncaptured_error(std::sync::Arc::new(move |e: wgpu::Error| {
            let mut list = sink.lock().unwrap();
            if list.len() < 20 {
                list.push(e.to_string());
            }
        }));
        let vertex = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("vertex"), source: wgpu::ShaderSource::Wgsl(VERTEX.into()) });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let blank = texture(&device, 1, 1, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &blank.tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &[0, 0, 0, 0],
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4), rows_per_image: Some(1) },
            wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        );
        Core { device, queue, adapter, vertex, sampler, blank: blank.view, programs: HashMap::new(), targets: HashMap::new(), media: HashMap::new(), videos: HashMap::new(), pipes: HashMap::new(), ffmpeg, crop: None, uniforms: None, outputs: HashMap::new(), blit: None, labels: HashMap::new(), errors }
    }

    pub(crate) fn add_shader(&mut self, key: &str, meta: Shader) {
        if self.programs.contains_key(key) {
            return;
        }
        let d = &self.device;
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(key), source: wgpu::ShaderSource::Glsl { shader: meta.source.clone().into(), stage: naga::ShaderStage::Fragment, defines: &[] } });
        let mut entries = vec![
            wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: None }, count: None },
        ];
        for i in 0..meta.textures.len() {
            entries.push(wgpu::BindGroupLayoutEntry { binding: 2 + i as u32, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None });
        }
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(key), entries: &entries });
        let meshed = meta.source.contains("in vec2 vSt");
        self.programs.insert(key.to_string(), Program { meta, layout, module, meshed, pipes: HashMap::new() });
        self.prepare(FORMAT);
    }

    /// Make every shader ready to draw into buffers of this format.
    fn prepare(&mut self, format: wgpu::TextureFormat) {
        let d = &self.device;
        for (key, p) in self.programs.iter_mut().filter(|p| !p.1.pipes.contains_key(&format)) {
            // a shader that takes (s, t) from its vertices is drawn as a mesh
            let mesh = p.meshed.then(|| d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("mesh vertex"), source: wgpu::ShaderSource::Wgsl(MESH_VERTEX.into()) }));
            let buffers = [Some(wgpu::VertexBufferLayout { array_stride: 16, step_mode: wgpu::VertexStepMode::Vertex, attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2] })];
            let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(key), bind_group_layouts: &[Some(&p.layout)], immediate_size: 0 });
            let pipe = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(key),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module: mesh.as_ref().unwrap_or(&self.vertex), entry_point: Some("main"), compilation_options: Default::default(), buffers: if p.meshed { &buffers } else { &[] } },
                primitive: wgpu::PrimitiveState { topology: if p.meshed { wgpu::PrimitiveTopology::TriangleList } else { wgpu::PrimitiveTopology::TriangleStrip }, ..Default::default() },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState { module: &p.module, entry_point: Some("main"), compilation_options: Default::default(), targets: &[Some(format.into())] }),
                multiview_mask: None,
                cache: None,
            });
            p.pipes.insert(format, pipe);
        }
    }

    /// Give the engine a picture under a name.
    pub(crate) fn put(&mut self, id: &str, w: u32, h: u32, data: &[u8]) {
        if !self.media.get(id).is_some_and(|t| t.w == w && t.h == h) {
            self.media.insert(id.into(), texture(&self.device, w, h, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST));
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.media[id].tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    }

    /// Forget the pictures that `needed` says no to.
    pub(crate) fn keep(&mut self, needed: impl Fn(&str) -> bool) {
        self.media.retain(|id, _| needed(id));
    }

    /// What makes the picture of a DXV frame where its texture isn't the picture yet.
    pub(crate) fn cropper(&mut self) {
        let device = &self.device;
        self.crop.get_or_insert_with(|| {
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("crop"),
                entries: &[
                    wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                    wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                    wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::VERTEX_FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
                    wgpu::BindGroupLayoutEntry { binding: 3, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                ],
            });
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("crop"), source: wgpu::ShaderSource::Wgsl(CROP.into()) });
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("crop"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
            let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("crop"),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(FORMAT.into())] }),
                multiview_mask: None,
                cache: None,
            });
            (layout, pipe)
        });
    }

    /// Bring a played video file to the frame shown at `req.t`.
    pub(crate) fn video(&mut self, req: &VideoReq) -> Result<(), String> {
        let (device, queue) = (self.device.clone(), self.queue.clone());
        // a file the ffmpeg helper decodes: take the newest frame that has arrived for this moment
        let known = self.pipes.get(&req.m).is_some_and(|p| p.path == req.path) || self.videos.get(&req.m).is_some_and(|p| p.path == req.path);
        if !known {
            let info = super::media::video_info(&req.path, self.ffmpeg.is_some())?;
            if info.how != "dxv" {
                self.videos.remove(&req.m);
                let ffmpeg = self.ffmpeg.clone().ok_or("the ffmpeg helper is missing")?;
                let tex = texture(&device, info.width, info.height, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
                self.pipes.insert(req.m.clone(), PipedPlayer { path: req.path.clone(), piped: piped::Piped::open(ffmpeg, &req.path, info.width, info.height, info.fps, info.frames), tex });
            } else {
                self.pipes.remove(&req.m);
            }
        }
        if let Some(p) = self.pipes.get_mut(&req.m) {
            if let Some(data) = p.piped.frame_for(req.t) {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo { texture: &p.tex.tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                    &data,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(p.piped.width * 4), rows_per_image: Some(p.piped.height) },
                    wgpu::Extent3d { width: p.piped.width, height: p.piped.height, depth_or_array_layers: 1 },
                );
            }
            return Ok(());
        }
        if !self.videos.get(&req.m).is_some_and(|p| p.path == req.path) {
            if !device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC) {
                return Err("this graphics adapter can't take DXT textures".into());
            }
            let mut file = std::fs::File::open(&req.path).map_err(|e| e.to_string())?;
            let track = mov::video_track(&mut file)?;
            let mut dec = dxv::Decoder::new(track.width, track.height);
            let mut packet = Vec::new();
            mov::read_sample(&mut file, &track, 0, &mut packet)?;
            let (format, _) = dec.decode(&packet)?;
            let tformat = match format {
                dxv::Format::Dxt1 => wgpu::TextureFormat::Bc1RgbaUnorm,
                dxv::Format::Dxt5 => wgpu::TextureFormat::Bc3RgbaUnorm,
                dxv::Format::Hq => wgpu::TextureFormat::Bc4RUnorm,
                dxv::Format::HqAlpha => wgpu::TextureFormat::Bc5RgUnorm,
            };
            let tex = texture_as(&device, dec.coded_width, dec.coded_height, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST, tformat);
            let colour = format.split().then(|| texture_as(&device, dec.coded_width / 2, dec.coded_height / 2, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST, wgpu::TextureFormat::Bc5RgUnorm));
            let exact = if format.split() || (dec.coded_width, dec.coded_height) != (track.width, track.height) {
                self.cropper();
                let Some((layout, _)) = &self.crop else { return Err("the graphics adapter isn't ready".into()) };
                let scale = [track.width as f32 / dec.coded_width as f32, track.height as f32 / dec.coded_height as f32, f32::from(u8::from(format.split()) + u8::from(format == dxv::Format::HqAlpha)), 0.0];
                let ubuf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("crop"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                queue.write_buffer(&ubuf, 0, bytemuck::cast_slice(&scale));
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("crop"),
                    layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&tex.view) },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                        wgpu::BindGroupEntry { binding: 2, resource: ubuf.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(colour.as_ref().map_or(&self.blank, |c| &c.view)) },
                    ],
                });
                Some((texture(&device, track.width, track.height, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING), bind))
            } else {
                None
            };
            let track = std::sync::Arc::new(track);
            let index = track.clone();
            let frames = Ahead::new(track.samples.len(), track.fps(), move |i| {
                let mut data = Vec::new();
                mov::read_sample(&mut file, &index, i, &mut data).map(|()| data)
            })?;
            self.videos.insert(req.m.clone(), Player { path: req.path.clone(), frames, track, dec, format, tex, colour, exact, last: usize::MAX });
        }
        let p = self.videos.get_mut(&req.m).unwrap();
        let frame = p.track.sample_at(req.t.min(p.track.seconds() - 1e-6));
        if frame == p.last {
            return Ok(());
        }
        let packet = match p.frames.take(frame) {
            Ok(Some(data)) => data,
            // the drive is slow: the last picture stays until the frame is there
            Ok(None) => return Ok(()),
            Err(e) => {
                self.videos.remove(&req.m); // opened anew when the file is back
                return Err(e);
            }
        };
        let (format, data) = p.dec.decode(&packet)?;
        if format != p.format {
            return Err("the file changes its picture format part way through".into());
        }
        let blocks = |t: &Target, data: &[u8], bytes: usize| {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &t.tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                data,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(t.w / 4 * bytes as u32), rows_per_image: Some(t.h / 4) },
                wgpu::Extent3d { width: t.w, height: t.h, depth_or_array_layers: 1 },
            );
        };
        let (main, rest) = data.split_at((p.tex.w / 4 * (p.tex.h / 4)) as usize * format.block_bytes());
        blocks(&p.tex, main, format.block_bytes());
        if let Some(c) = &p.colour {
            blocks(c, rest, 16);
        }
        p.last = frame;
        if let (Some((target, bind)), Some((_, pipe))) = (&p.exact, &self.crop) {
            let mut enc = device.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("crop"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &target.view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store } })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, bind, &[]);
                pass.draw(0..3, 0..1);
            }
            submit(&queue, [enc.finish()]);
        }
        Ok(())
    }

    fn target(&mut self, name: &str, w: u32, h: u32, format: wgpu::TextureFormat) {
        let fits = self.targets.get(name).is_some_and(|t| t.w == w.max(1) && t.h == h.max(1) && t.tex.format() == format);
        if !fits {
            self.targets.insert(name.to_string(), texture_as(&self.device, w, h, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC, format));
        }
    }

    /// Carry out the drawing steps. Returns the pixels of `msg.grab` if that was asked for.
    pub(crate) fn draw(&mut self, msg: &FrameMsg, blob: &[u8]) -> Result<Option<Vec<u8>>, String> {
        let format = if msg.deep { DEEP } else { FORMAT };
        self.prepare(format);
        // all uniform blocks of the frame go up in one buffer; each step points at its own part
        let ublock = &blob[..msg.ulen.min(blob.len()) / 4 * 4];
        let need = (ublock.len() as u64).max(UNIFORM_ALIGN) + UNIFORM_ALIGN;
        if self.uniforms.as_ref().is_none_or(|(_, size)| *size < need) {
            let size = need.next_power_of_two();
            self.uniforms = Some((self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("uniforms"), size, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }), size));
        }
        if !ublock.is_empty() {
            self.queue.write_buffer(&self.uniforms.as_ref().unwrap().0, 0, ublock);
        }
        let mut shows: Vec<(String, String)> = Vec::new();
        let mut enc = self.device.create_command_encoder(&Default::default());
        for op in &msg.ops {
            if let (Some(out), Some(f)) = (&op.out, &op.f) {
                shows.push((out.clone(), f.clone()));
                continue;
            }
            let (Some(key), Some(tname)) = (&op.k, &op.t) else { continue };
            // the target takes the size this step wants (a buffer can be used at another size later in the frame)
            self.target(tname, op.w, op.h, format);
            let Some(prog) = self.programs.get(key) else { continue };
            let vertices = op.mesh.as_ref().and_then(|m| {
                let bytes = blob.get(m.at..m.at + m.n as usize * 16)?;
                let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("mesh"), size: bytes.len().max(16) as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                self.queue.write_buffer(&buf, 0, bytes);
                Some((buf, m.n))
            });
            if op.mesh.is_some() && (vertices.is_none() || !prog.meshed) {
                continue;
            }
            let size = (prog.meta.size as u64).max(16);
            let ubuf = &self.uniforms.as_ref().unwrap().0;
            let mut entries = vec![
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: ubuf, offset: 0, size: wgpu::BufferSize::new(size) }) },
            ];
            for (i, _) in prog.meta.textures.iter().enumerate() {
                let view = match op.x.get(i).and_then(|r| r.as_ref()) {
                    // a step never reads the buffer it draws into; the blank picture stands in if asked to
                    Some(TexRef { f: Some(f), .. }) if f != tname => self.targets.get(f).map(|t| &t.view),
                    Some(TexRef { m: Some(m), .. }) => self.media.get(m).map(|t| &t.view).or_else(|| self.videos.get(m).map(|p| p.exact.as_ref().map(|e| &e.0.view).unwrap_or(&p.tex.view))).or_else(|| self.pipes.get(m).map(|p| &p.tex.view)),
                    _ => None,
                }
                .unwrap_or(&self.blank);
                entries.push(wgpu::BindGroupEntry { binding: 2 + i as u32, resource: wgpu::BindingResource::TextureView(view) });
            }
            let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &prog.layout, entries: &entries });
            let target = &self.targets[tname];
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &target.view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: if op.l { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) }, store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &bind, &[op.u as u32]);
            pass.set_pipeline(&prog.pipes[&format]);
            match &vertices {
                Some((buf, n)) => {
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw(0..*n, 0..1);
                }
                None if prog.meshed => {}
                None => pass.draw(0..4, 0..1),
            }
        }
        // output windows
        let mut frames = Vec::new();
        for (out, f) in &shows {
            self.ensure_blit(None);
            let (Some(o), Some(t)) = (self.outputs.get_mut(out), self.targets.get(f)) else { continue };
            let size = match o.window.size() {
                (0, _) | (_, 0) => (o.config.width, o.config.height),
                s => s,
            };
            if size != (o.config.width, o.config.height) {
                o.config.width = size.0;
                o.config.height = size.1;
                configure(&o.surface, &self.device, &o.config);
            }
            let frame = match o.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
                wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                    configure(&o.surface, &self.device, &o.config);
                    continue;
                }
                _ => continue,
            };
            let view = frame.texture.create_view(&Default::default());
            let (format, size) = (o.config.format, (o.config.width, o.config.height));
            self.fill_window(&mut enc, &view, format, size, t, self.labels.get(out));
            frames.push(frame);
        }
        submit(&self.queue, [enc.finish()]);
        for f in frames {
            self.queue.present(f);
        }
        // width and height (u32 each), then the pixels
        let mut grabbed = None;
        if let Some(t) = msg.grab.as_ref().and_then(|name| self.targets.get(name)) {
            let f = Fetch::start(self, t);
            self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
            let px = f.pixels().ok_or("the picture didn't come back from the graphics card")?;
            grabbed = Some([&t.w.to_le_bytes()[..], &t.h.to_le_bytes(), &px].concat());
        }
        let errs: Vec<String> = self.errors.lock().unwrap().drain(..).collect();
        if !errs.is_empty() {
            eprintln!("engine: {}", errs.join("\n"));
            if msg.grab.is_some() {
                return Err(errs.join("\n"));
            }
        }
        Ok(grabbed)
    }

    pub(crate) fn close_output(&mut self, label: &str) {
        self.labels.remove(label);
        if let Some(o) = self.outputs.remove(label) {
            drop(o.surface);
        }
    }

    /// The whole picture, as large as fits, centred, and the text in the corner.
    fn fill_window(&self, enc: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, format: wgpu::TextureFormat, (w, h): (u32, u32), t: &Target, label: Option<&Target>) {
        let Some((layout, pipes)) = &self.blit else { return };
        let Some(pipes) = pipes.get(&format) else { return };
        let (ww, wh) = (w as f32, h as f32);
        let k = (ww / t.w as f32).min(wh / t.h as f32);
        let (pw, ph) = (t.w as f32 * k, t.h as f32 * k);
        let mut parts = vec![(t, [(ww - pw) / 2.0, (wh - ph) / 2.0, pw, ph], &pipes[0])];
        if let Some(l) = label {
            // pixel for pixel, but smaller in a window it doesn't fit in
            let k = (ww / l.w as f32).min(wh / l.h as f32).min(1.0);
            let (lw, lh) = (l.w as f32 * k, l.h as f32 * k);
            parts.push((l, [LABEL_AT.min(ww - lw), LABEL_AT.min(wh - lh), lw, lh], &pipes[1]));
        }
        let binds: Vec<_> = parts.iter().map(|(t, ..)| self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&t.view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) }],
        })).collect();
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        for ((_, [x, y, w, h], pipe), bind) in parts.iter().zip(&binds) {
            pass.set_viewport(*x, *y, *w, *h, 0.0, 1.0);
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Text for the corner of an output window; none takes it away.
    pub(crate) fn label(&mut self, window: &str, text: Option<(u32, u32, Vec<u8>)>) {
        let Some((w, h, px)) = text else { return drop(self.labels.remove(window)) };
        self.put(window, w, h, &px);
        self.labels.extend(self.media.remove_entry(window));
    }

    /// `more`: a format besides those of the windows.
    fn ensure_blit(&mut self, more: Option<wgpu::TextureFormat>) {
        let d = &self.device;
        let (layout, pipes) = self.blit.get_or_insert_with(|| {
            let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("blit"),
                entries: &[
                    wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                    wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                ],
            });
            (layout, HashMap::new())
        });
        for format in self.outputs.values().map(|o| o.config.format).chain(more) {
            if pipes.contains_key(&format) {
                continue;
            }
            let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("blit"), source: wgpu::ShaderSource::Wgsl(BLIT.into()) });
            let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("blit"), bind_group_layouts: &[Some(layout)], immediate_size: 0 });
            let pipe = |main, blend| d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("blit"),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(main), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })] }),
                multiview_mask: None,
                cache: None,
            });
            pipes.insert(format, [pipe("fs", None), pipe("over", Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING))]);
        }
    }

    pub(crate) fn open_output(&mut self, label: String, window: Box<dyn OutputWindow>, surface: wgpu::Surface<'static>) -> Result<(), String> {
        let size = window.size();
        let caps = surface.get_capabilities(&self.adapter);
        if caps.formats.is_empty() {
            return Err("this window can't be drawn to by the graphics adapter".into());
        }
        // numbers go out as they are (no colour conversion)
        let format = caps.formats.iter().copied().find(|f| !f.is_srgb()).unwrap_or(caps.formats[0]);
        let mut config = surface.get_default_config(&self.adapter, size.0.max(1), size.1.max(1)).ok_or("this window can't be drawn to by the graphics adapter")?;
        config.format = format;
        config.present_mode = wgpu::PresentMode::Fifo;
        configure(&surface, &self.device, &config);
        self.outputs.insert(label, Output { window, surface, config });
        Ok(())
    }
}

#[cfg(test)]
impl Core {
    /// What a window of this size would show.
    pub(crate) fn window_picture(&mut self, name: &str, window: &str, w: u32, h: u32) {
        self.ensure_blit(Some(FORMAT));
        self.target("window", w, h, FORMAT);
        let mut enc = self.device.create_command_encoder(&Default::default());
        self.fill_window(&mut enc, &self.targets["window"].view, FORMAT, (w, h), &self.targets[name], self.labels.get(window));
        submit(&self.queue, [enc.finish()]);
    }
}
