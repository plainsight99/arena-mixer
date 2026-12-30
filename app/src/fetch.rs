//! Pictures back from the graphics card.
use crate::engine::core::{submit, Core, Target, DEEP};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

/// Pixels on their way back from the graphics card. Nothing waits for them.
pub struct Fetch {
    buf: wgpu::Buffer,
    pub w: u32,
    pub h: u32,
    /// Bytes in a row, and as they lie in the buffer.
    wide: u32,
    row: u32,
    /// Of the 16-bit buffers
    deep: bool,
    state: Arc<AtomicU8>,
}

const COMING: u8 = 0;
const THERE: u8 = 1;
const FAILED: u8 = 2;

impl Fetch {
    /// Ask for a picture as it is now.
    pub fn start(core: &Core, t: &Target) -> Fetch {
        let format = t.tex.format();
        let wide = t.w * format.block_copy_size(None).unwrap_or(4);
        let row = wide.div_ceil(256) * 256;
        let buf = core.device.create_buffer(&wgpu::BufferDescriptor { label: Some("fetch"), size: u64::from(row) * u64::from(t.h), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut enc = core.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(t.tex.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(t.h) } }, wgpu::Extent3d { width: t.w, height: t.h, depth_or_array_layers: 1 });
        submit(&core.queue, [enc.finish()]);
        let state = Arc::new(AtomicU8::new(COMING));
        let done = state.clone();
        buf.map_async(wgpu::MapMode::Read, .., move |r| done.store(if r.is_ok() { THERE } else { FAILED }, Ordering::Release));
        Fetch { buf, w: t.w, h: t.h, wide, row, deep: format == DEEP, state }
    }

    /// It has arrived, or never will.
    pub fn over(&self, core: &Core) -> bool {
        let _ = core.device.poll(wgpu::PollType::Poll);
        self.state.load(Ordering::Acquire) != COMING
    }

    /// The rows from the top; no gaps between them. None when it failed.
    pub fn rows<R>(&self, f: impl FnOnce(&mut dyn Iterator<Item = &[u8]>) -> R) -> Option<R> {
        if self.state.load(Ordering::Acquire) != THERE {
            return None;
        }
        let view = self.buf.get_mapped_range(..).ok()?;
        // one piece where the buffer has no gaps
        let piece = if self.wide == self.row { view.len() } else { self.row as usize };
        let keep = if self.wide == self.row { view.len() } else { self.wide as usize };
        Some(f(&mut view.chunks(piece).map(|r| &r[..keep])))
    }

    /// 8 bits per channel, whatever the buffer had.
    pub fn pixels(&self) -> Option<Vec<u8>> {
        self.rows(|rows| {
            let mut all = Vec::with_capacity(self.wide as usize * self.h as usize);
            rows.for_each(|r| match self.deep {
                true => all.extend(r.chunks_exact(2).map(|b| byte(u16::from_le_bytes([b[0], b[1]])))),
                false => all.extend_from_slice(r),
            });
            all
        })
    }
}

/// 0 to 1 as a 16-bit float, as 0 to 255; what is outside ends at the ends.
fn byte(half: u16) -> u8 {
    (half::f16::from_bits(half).to_f32() * 255.0).round() as u8
}

/// The pixels of a buffer (RGBA, rows from the top), as they were a frame or two ago. Call it every frame; none when
/// there is nothing new yet.
pub fn fetch(core: &Core, name: &str, coming: &mut Option<Fetch>) -> Option<Vec<u8>> {
    if coming.as_ref().is_some_and(|f| !f.over(core)) {
        return None;
    }
    let got = coming.take().and_then(|f| f.pixels());
    *coming = core.targets.get(name).map(|t| Fetch::start(core, t));
    got
}
