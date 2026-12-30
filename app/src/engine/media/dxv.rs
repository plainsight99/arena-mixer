//! Resolume DXV video frames -> block-compressed texture data that goes straight to the graphics card.
//!
//! A DXV frame is a DXT (BC) texture, squeezed a little further with a simple back-reference scheme. This
//! undoes that second step only; the result is uploaded as a BC1 or BC3 texture without ever becoming
//! plain pixels. The layout follows FFmpeg's decoder (libavcodec/dxv.c, LGPL 2.1 or later), which this file
//! is derived from.

use super::dxv_hq;

/// What the texture data is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// BC1 (DXT1): no transparency. 8 bytes per 4 x 4 block.
    Dxt1,
    /// BC3 (DXT5) with the colour already multiplied by the alpha. 16 bytes per block.
    Dxt5,
    /// High Quality: a BC4 texture with the brightness, then a BC5 one of half the size with the colour (Co, Cg).
    Hq,
    /// High Quality with transparency: BC5 with brightness and alpha, then the colour as above.
    HqAlpha,
}

impl Format {
    pub fn block_bytes(self) -> usize {
        match self {
            Format::Dxt1 | Format::Hq => 8,
            Format::Dxt5 | Format::HqAlpha => 16,
        }
    }

    pub fn alpha(self) -> bool {
        matches!(self, Format::Dxt5 | Format::HqAlpha)
    }

    /// The colour comes as a second texture.
    pub fn split(self) -> bool {
        matches!(self, Format::Hq | Format::HqAlpha)
    }
}

pub struct Decoder {
    /// Size of the texture: the picture size rounded up (width to 16; height to 4, or to 16 for High Quality).
    pub coded_width: u32,
    pub coded_height: u32,
    height: u32,
    tex: Vec<u8>,
    /// High Quality: the steps of the two halves of a block.
    steps: [Vec<u8>; 2],
}

/// Input bytes. Like FFmpeg's reader, reading past the end gives zeros; the places where that would hide
/// a broken frame check `left()` first.
pub(super) struct In<'a> {
    pub(super) b: &'a [u8],
    pub(super) at: usize,
}
impl<'a> In<'a> {
    pub(super) fn left(&self) -> usize {
        self.b.len().saturating_sub(self.at)
    }
    pub(super) fn byte(&mut self) -> u32 {
        let v = self.b.get(self.at).copied().unwrap_or(0) as u32;
        self.at += 1;
        v
    }
    pub(super) fn le16(&mut self) -> u32 {
        let v = if self.left() >= 2 { u16::from_le_bytes([self.b[self.at], self.b[self.at + 1]]) as u32 } else { 0 };
        self.at += 2;
        v
    }
    pub(super) fn le32(&mut self) -> u32 {
        let v = if self.left() >= 4 { u32::from_le_bytes(self.b[self.at..self.at + 4].try_into().unwrap()) } else { 0 };
        self.at += 4;
        v
    }
}

pub(super) const BAD: &str = "damaged DXV frame";

#[inline]
fn rd(tex: &[u8], word: usize) -> u32 {
    u32::from_le_bytes(tex[word * 4..word * 4 + 4].try_into().unwrap())
}
#[inline]
fn wr(tex: &mut [u8], word: usize, v: u32) {
    tex[word * 4..word * 4 + 4].copy_from_slice(&v.to_le_bytes());
}

/// The 2-bit codes that say where the next element comes from: 0 = new from the input, 1 = from `x` back,
/// 2 = from (byte + 2) * x back, 3 = from (16-bit + 0x102) * x back. x is 2 for DXT1 and 4 for DXT5.
struct Ops {
    value: u32,
    state: u32,
    op: u32,
    idx: usize,
}
impl Ops {
    fn next(&mut self, g: &mut In, x: usize, pos: usize) -> Result<(), String> {
        if self.state == 0 {
            if g.left() < 4 {
                return Err(BAD.into());
            }
            self.value = g.le32();
            self.state = 16;
        }
        self.op = self.value & 3;
        self.value >>= 2;
        self.state -= 1;
        match self.op {
            1 => self.idx = x,
            2 => self.idx = (g.byte() as usize + 2) * x,
            3 => self.idx = (g.le16() as usize + 0x102) * x,
            _ => {}
        }
        if self.op != 0 && self.idx > pos {
            return Err(BAD.into());
        }
        Ok(())
    }
}

fn dxt1(g: &mut In, tex: &mut [u8]) -> Result<(), String> {
    let n = tex.len() / 4;
    let mut ops = Ops { value: 0, state: 0, op: 0, idx: 0 };
    let mut pos = 2usize;
    wr(tex, 0, g.le32());
    wr(tex, 1, g.le32());
    while pos + 2 <= n {
        ops.next(g, 2, pos)?;
        if ops.op != 0 {
            for _ in 0..2 {
                let v = rd(tex, pos - ops.idx);
                wr(tex, pos, v);
                pos += 1;
            }
        } else {
            for _ in 0..2 {
                ops.next(g, 2, pos)?;
                let v = if ops.op != 0 { rd(tex, pos - ops.idx) } else { g.le32() };
                wr(tex, pos, v);
                pos += 1;
            }
        }
    }
    Ok(())
}

fn dxt5(g: &mut In, tex: &mut [u8]) -> Result<(), String> {
    let n = tex.len() / 4;
    let mut ops = Ops { value: 0, state: 0, op: 0, idx: 0 };
    let mut pos = 4usize;
    let mut run = 0u64;
    for i in 0..4 {
        wr(tex, i, g.le32());
    }
    let back4 = |tex: &mut [u8], pos: &mut usize| {
        let v = rd(tex, *pos - 4);
        wr(tex, *pos, v);
        *pos += 1;
    };
    while pos + 2 <= n {
        if run > 0 {
            run -= 1;
            back4(tex, &mut pos);
            back4(tex, &mut pos);
        } else {
            if g.left() < 1 {
                return Err(BAD.into());
            }
            // the alpha half of the block; its codes come from the same stream of 2-bit codes as the colour half
            if ops.state == 0 {
                ops.value = g.le32();
                ops.state = 16;
            }
            let op = ops.value & 3;
            ops.value >>= 2;
            ops.state -= 1;
            match op {
                0 => {
                    // long copy: whole blocks repeated from the block before
                    let mut check = g.byte() as u64 + 1;
                    if check == 256 {
                        loop {
                            let probe = g.le16() as u64;
                            check += probe;
                            if probe != 0xFFFF {
                                break;
                            }
                        }
                    }
                    while check > 0 && pos + 4 <= n {
                        for _ in 0..4 {
                            back4(tex, &mut pos);
                        }
                        check -= 1;
                    }
                    continue;
                }
                1 => {
                    run = g.byte() as u64;
                    if run == 255 {
                        loop {
                            let probe = g.le16() as u64;
                            run += probe;
                            if probe != 0xFFFF {
                                break;
                            }
                        }
                    }
                    back4(tex, &mut pos);
                    back4(tex, &mut pos);
                }
                2 => {
                    let idx = 8 + 4 * g.le16() as usize;
                    if idx > pos {
                        return Err(BAD.into());
                    }
                    for _ in 0..2 {
                        let v = rd(tex, pos - idx);
                        wr(tex, pos, v);
                        pos += 1;
                    }
                }
                _ => {
                    for _ in 0..2 {
                        let v = g.le32();
                        wr(tex, pos, v);
                        pos += 1;
                    }
                }
            }
        }
        // the colour half of the block
        ops.next(g, 4, pos)?;
        if pos + 2 > n {
            return Err(BAD.into());
        }
        if ops.op != 0 {
            for _ in 0..2 {
                let v = rd(tex, pos - ops.idx);
                wr(tex, pos, v);
                pos += 1;
            }
        } else {
            for _ in 0..2 {
                ops.next(g, 4, pos)?;
                let v = if ops.op != 0 { rd(tex, pos - ops.idx) } else { g.le32() };
                wr(tex, pos, v);
                pos += 1;
            }
        }
    }
    Ok(())
}

/// LZF, used by the first DXV version.
fn lzf(g: &mut In, tex: &mut [u8]) -> Result<(), String> {
    let mut len = 0usize;
    while g.left() > 2 {
        let s = g.byte() as usize;
        if s < 32 {
            let s = s + 1;
            if g.left() < s || len + s > tex.len() {
                return Err(BAD.into());
            }
            tex[len..len + s].copy_from_slice(&g.b[g.at..g.at + s]);
            g.at += s;
            len += s;
        } else {
            let mut l = 2 + (s >> 5);
            let mut off = ((s & 0x1f) << 8) + 1;
            if l == 9 {
                l += g.byte() as usize;
            }
            off += g.byte() as usize;
            if off > len || len + l > tex.len() {
                return Err(BAD.into());
            }
            for i in 0..l {
                tex[len + i] = tex[len + i - off];
            }
            len += l;
        }
    }
    Ok(())
}

const TAG_DXT1: u32 = u32::from_be_bytes(*b"DXT1");
const TAG_DXT5: u32 = u32::from_be_bytes(*b"DXT5");
const TAG_YCG6: u32 = u32::from_be_bytes(*b"YCG6");
const TAG_YG10: u32 = u32::from_be_bytes(*b"YG10");

impl Decoder {
    pub fn new(width: u32, height: u32) -> Self {
        Decoder { coded_width: width.div_ceil(16) * 16, coded_height: height.div_ceil(4) * 4, height, tex: Vec::new(), steps: Default::default() }
    }

    /// Undo the packing of one frame. Returns the texture format and its block data, ready to upload at
    /// `coded_width` x `coded_height`. For High Quality the block data of the colour comes right after.
    pub fn decode(&mut self, packet: &[u8]) -> Result<(Format, &[u8]), String> {
        let mut g = In { b: packet, at: 0 };
        let tag = g.le32();
        enum Pack {
            Codes,
            Lzf,
            Raw,
        }
        let (format, mut pack, old) = match tag {
            TAG_DXT1 => (Format::Dxt1, Pack::Codes, false),
            TAG_DXT5 => (Format::Dxt5, Pack::Codes, false),
            TAG_YCG6 => (Format::Hq, Pack::Codes, false),
            TAG_YG10 => (Format::HqAlpha, Pack::Codes, false),
            _ => {
                // the first DXV version has no real header, just a size and a type byte
                let kind = tag >> 24;
                let pack = if kind & 0x80 != 0 { Pack::Raw } else { Pack::Lzf };
                let format = if kind & 0x40 != 0 {
                    Format::Dxt5
                } else if kind & 0x20 != 0 || (kind & 0x0f) == 2 {
                    Format::Dxt1
                } else {
                    return Err(format!("not a DXV frame this reader knows (header {tag:#010x})"));
                };
                (format, pack, true)
            }
        };
        let size = if old {
            (tag & 0x00FF_FFFF) as usize
        } else {
            g.at += 2; // version
            if g.byte() != 0 {
                pack = Pack::Raw; // the encoder stores the texture as it is when packing wouldn't help
            }
            g.at += 1;
            g.le32() as usize
        };
        if size != g.left() {
            return Err("incomplete DXV frame".into());
        }
        if format.split() {
            self.coded_height = self.height.div_ceil(16) * 16;
        }
        let blocks = (self.coded_width / 4 * (self.coded_height / 4)) as usize;
        let main = blocks * format.block_bytes();
        let n = main + if format.split() { blocks / 4 * 16 } else { 0 };
        self.tex.clear();
        self.tex.resize(n, 0);
        match pack {
            Pack::Raw => {
                if g.left() < n {
                    return Err(BAD.into());
                }
                self.tex.copy_from_slice(&g.b[g.at..g.at + n]);
            }
            Pack::Lzf => lzf(&mut g, &mut self.tex)?,
            Pack::Codes => match format {
                Format::Dxt1 => dxt1(&mut g, &mut self.tex)?,
                Format::Dxt5 => dxt5(&mut g, &mut self.tex)?,
                Format::Hq | Format::HqAlpha => {
                    let (light, colour) = self.tex.split_at_mut(main);
                    let plane = if format == Format::Hq { dxv_hq::one } else { dxv_hq::two };
                    plane(&mut g, light, &mut self.steps)?;
                    dxv_hq::two(&mut g, colour, &mut self.steps)?;
                }
            },
        }
        Ok((format, &self.tex))
    }
}

/// Plain RGBA pixels from BC1 / BC3 block data. Only for the tests: playback uploads the blocks.
#[cfg(test)]
pub fn blocks_to_rgba(format: Format, data: &[u8], coded_width: u32, coded_height: u32) -> Vec<u8> {
    let (w, h) = (coded_width as usize, coded_height as usize);
    let mut out = vec![0u8; w * h * 4];
    let bb = format.block_bytes();
    for by in 0..h / 4 {
        for bx in 0..w / 4 {
            let blk = &data[(by * (w / 4) + bx) * bb..][..bb];
            let col = &blk[bb - 8..];
            let c0 = u16::from_le_bytes([col[0], col[1]]);
            let c1 = u16::from_le_bytes([col[2], col[3]]);
            let rgb = |c: u16| {
                let (r, g, b) = ((c >> 11) & 31, (c >> 5) & 63, c & 31);
                [((r << 3) | (r >> 2)) as i32, ((g << 2) | (g >> 4)) as i32, ((b << 3) | (b >> 2)) as i32]
            };
            let (a, b) = (rgb(c0), rgb(c1));
            let mut pal = [[0i32; 4]; 4];
            for k in 0..3 {
                pal[0][k] = a[k];
                pal[1][k] = b[k];
                if c0 > c1 || format == Format::Dxt5 {
                    pal[2][k] = (2 * a[k] + b[k] + 1) / 3;
                    pal[3][k] = (a[k] + 2 * b[k] + 1) / 3;
                } else {
                    pal[2][k] = (a[k] + b[k]) / 2;
                }
            }
            for p in pal.iter_mut() {
                p[3] = 255;
            }
            if !(c0 > c1 || format == Format::Dxt5) {
                pal[3] = [0, 0, 0, 0];
            }
            // BC3 alpha: two end points and 3-bit indices
            let mut alpha = [255u8; 16];
            if format == Format::Dxt5 {
                let (a0, a1) = (blk[0] as i32, blk[1] as i32);
                let bits = u64::from_le_bytes([blk[2], blk[3], blk[4], blk[5], blk[6], blk[7], 0, 0]);
                for (i, al) in alpha.iter_mut().enumerate() {
                    let ix = ((bits >> (3 * i)) & 7) as i32;
                    *al = match ix {
                        0 => a0,
                        1 => a1,
                        _ if a0 > a1 => ((8 - ix) * a0 + (ix - 1) * a1) / 7,
                        6 => 0,
                        7 => 255,
                        _ => ((6 - ix) * a0 + (ix - 1) * a1) / 5,
                    } as u8;
                }
            }
            let idx = u32::from_le_bytes([col[4], col[5], col[6], col[7]]);
            for py in 0..4 {
                for px in 0..4 {
                    let i = py * 4 + px;
                    let p = pal[((idx >> (2 * i)) & 3) as usize];
                    let o = ((by * 4 + py) * w + bx * 4 + px) * 4;
                    out[o] = p[0] as u8;
                    out[o + 1] = p[1] as u8;
                    out[o + 2] = p[2] as u8;
                    out[o + 3] = if format == Format::Dxt5 { alpha[i] } else { p[3] as u8 };
                }
            }
        }
    }
    out
}

/// One value of BC4 block data (a half of BC5): the pixels of a w x h plane. `step`: bytes from block to block.
#[cfg(test)]
fn plane(data: &[u8], step: usize, half: usize, w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h];
    for (i, b) in data.chunks_exact(step).enumerate() {
        let b = &b[half * 8..][..8];
        let (a0, a1) = (i32::from(b[0]), i32::from(b[1]));
        let bits = u64::from_le_bytes([b[2], b[3], b[4], b[5], b[6], b[7], 0, 0]);
        for p in 0..16 {
            let ix = ((bits >> (3 * p)) & 7) as i32;
            let v = match ix {
                0 => a0,
                1 => a1,
                _ if a0 > a1 => ((8 - ix) * a0 + (ix - 1) * a1) / 7,
                // where both ends are the same FFmpeg gives that value for every index
                _ if a0 == a1 => a0,
                6 => 0,
                7 => 255,
                _ => ((6 - ix) * a0 + (ix - 1) * a1) / 5,
            };
            out[(i / (w / 4) * 4 + p / 4) * w + i % (w / 4) * 4 + p % 4] = v as u8;
        }
    }
    out
}

/// High Quality block data as FFmpeg gives it out: brightness, Cg, Co and alpha, cut to the size of the picture.
#[cfg(test)]
fn planes(format: Format, data: &[u8], cw: usize, ch: usize, w: usize, h: usize) -> Vec<u8> {
    let step = format.block_bytes();
    let (main, colour) = data.split_at(cw * ch / 16 * step);
    let cut = |p: Vec<u8>, pw: usize, w: usize, h: usize| p.chunks_exact(pw).take(h).flat_map(|r| r[..w].to_vec()).collect::<Vec<u8>>();
    let mut out = cut(plane(main, step, 0, cw, ch), cw, w, h);
    for half in [1, 0] {
        out.extend(cut(plane(colour, 16, half, cw / 2, ch / 2), cw / 2, w.div_ceil(2), h.div_ceil(2)));
    }
    if format == Format::HqAlpha {
        out.extend(cut(plane(main, step, 1, cw, ch), cw, w, h));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::media::mov;

    #[test]
    fn raw_frame_passes_through() {
        // 16 x 4 picture = four DXT1 blocks stored without packing
        let blocks: Vec<u8> = (0..32).collect();
        let mut pkt = Vec::new();
        pkt.extend_from_slice(&TAG_DXT1.to_le_bytes());
        pkt.extend_from_slice(&[4, 0, 1, 0]);
        pkt.extend_from_slice(&(blocks.len() as u32).to_le_bytes());
        pkt.extend_from_slice(&blocks);
        let mut d = Decoder::new(16, 4);
        let (f, tex) = d.decode(&pkt).unwrap();
        assert_eq!(f, Format::Dxt1);
        assert_eq!(tex, &blocks[..]);
        pkt.pop();
        assert!(d.decode(&pkt).is_err(), "a cut-off frame is refused");
    }

    #[test]
    fn dxt1_block_colours() {
        // one block: c0 = pure red, c1 = pure blue, every pixel index 0 except the last (index 1)
        let mut blk = Vec::new();
        blk.extend_from_slice(&0xF800u16.to_le_bytes());
        blk.extend_from_slice(&0x001Fu16.to_le_bytes());
        blk.extend_from_slice(&(1u32 << 30).to_le_bytes());
        let mut data = blk.clone();
        data.extend_from_slice(&blk);
        data.extend_from_slice(&blk);
        data.extend_from_slice(&blk);
        let px = blocks_to_rgba(Format::Dxt1, &data, 16, 4);
        assert_eq!(&px[0..4], &[255, 0, 0, 255]);
        assert_eq!(&px[(3 * 16 + 3) * 4..][..4], &[0, 0, 255, 255]);
    }

    /// Real files: ARENA_DXV_FILES="a.mov:b.mov" ARENA_FFMPEG=/path/to/ffmpeg cargo test --release dxv_matches_ffmpeg -- --ignored --nocapture
    /// Frames decoded here are compared with FFmpeg's decoding of the same frames.
    #[test]
    #[ignore = "needs DXV files: set ARENA_DXV_FILES and ARENA_FFMPEG"]
    fn dxv_matches_ffmpeg() {
        let files = std::env::var("ARENA_DXV_FILES").unwrap();
        let ffmpeg = std::env::var("ARENA_FFMPEG").expect("ARENA_FFMPEG");
        for path in files.split(':').filter(|p| !p.is_empty()) {
            let mut file = std::fs::File::open(path).unwrap();
            let track = mov::video_track(&mut file).unwrap();
            println!("{path}\n  codec {} {}x{} {} frames {:.2} fps {:.2} s", track.codec_str(), track.width, track.height, track.samples.len(), track.fps(), track.seconds());
            let mut dec = Decoder::new(track.width, track.height);
            let (cw, ch) = (dec.coded_width, dec.coded_height);
            let mut buf = Vec::new();
            for &frame in &[0usize, track.samples.len() / 3, track.samples.len() - 1] {
                mov::read_sample(&mut file, &track, frame, &mut buf).unwrap();
                let t = std::time::Instant::now();
                let (format, tex) = match dec.decode(&buf) {
                    Ok(v) => v,
                    Err(e) => {
                        println!("  frame {frame}: {e}");
                        continue;
                    }
                };
                let unpack = t.elapsed();
                if format.split() {
                    // before the colour step: FFmpeg's planes and ours are the same to the last bit
                    let len = tex.len();
                    let ours = planes(format, tex, cw as usize, track.height.div_ceil(16) as usize * 16, track.width as usize, track.height as usize);
                    let kind = if format == Format::Hq { "yuv420p" } else { "yuva420p" };
                    let out = crate::helper(&ffmpeg).args(["-loglevel", "error", "-i", path, "-vf", &format!("select=eq(n\\,{frame})"), "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", kind, "-"]).output().unwrap();
                    println!("  frame {frame}: {format:?}, packet {} KB -> {} KB in {:.2} ms", buf.len() / 1024, len / 1024, unpack.as_secs_f64() * 1000.0);
                    assert_eq!(ours.len(), out.stdout.len());
                    let wrong = ours.iter().zip(&out.stdout).filter(|(a, b)| a != b).count();
                    assert_eq!(wrong, 0, "bytes that differ from ffmpeg's");
                    continue;
                }
                let ours = blocks_to_rgba(format, tex, cw, ch);
                let out = crate::helper(&ffmpeg)
                    .args(["-loglevel", "error", "-i", path, "-vf", &format!("select=eq(n\\,{frame})"), "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
                    .output()
                    .unwrap();
                let theirs = out.stdout;
                let (w, h) = (track.width as usize, track.height as usize);
                assert_eq!(theirs.len(), w * h * 4, "ffmpeg gave a frame of another size");
                let (mut sum, mut worst) = (0u64, 0u32);
                for y in 0..h {
                    for x in 0..w {
                        let a = &ours[(y * cw as usize + x) * 4..][..4];
                        let b = &theirs[(y * w + x) * 4..][..4];
                        // FFmpeg gives straight colour for the alpha format; ours is as stored (premultiplied)
                        for k in 0..3 {
                            let bv = if format == Format::Dxt5 { b[k] as u32 * b[3] as u32 / 255 } else { b[k] as u32 };
                            let d = (a[k] as i32 - bv as i32).unsigned_abs();
                            sum += d as u64;
                            worst = worst.max(d);
                        }
                    }
                }
                let mean = sum as f64 / (w * h * 3) as f64;
                println!("  frame {frame}: {format:?}, packet {} KB -> texture {} KB in {:.2} ms; against ffmpeg: mean difference {mean:.3}, largest {worst} (of 255)", buf.len() / 1024, tex.len() / 1024, unpack.as_secs_f64() * 1000.0);
                assert!(mean < 1.0, "frame differs from ffmpeg's");
            }
        }
    }
}
