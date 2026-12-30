//! The packing of DXV's High Quality kinds: brightness (and transparency) apart from colour, as BC4 and BC5 blocks.
//! Follows FFmpeg's decoder like `dxv.rs` does (libavcodec/dxv.c, LGPL 2.1 or later).
use super::dxv::{In, BAD};

type Res<T> = Result<T, String>;

fn bad<T>() -> Res<T> {
    Err(BAD.into())
}

/// How often each step occurs: the head of an entropy coded list of steps.
fn counts(g: &mut In) -> Res<Vec<u32>> {
    let (mut half, mut bits, mut left) = (512u32, 1023u32, 1024u32);
    let (mut rshift, mut lshift) = (10u32, 30u32);
    let mut mask = g.le32() >> 2;
    let mut table = Vec::with_capacity(256);
    while left > 0 {
        if table.len() >= 256 {
            return bad();
        }
        let value = bits & mask;
        left = left.checked_sub(value).ok_or(BAD)?;
        mask >>= rshift;
        lshift -= rshift;
        table.push(value);
        if lshift < 16 {
            if g.left() == 0 {
                return bad();
            }
            mask = mask.wrapping_add(g.le16() << lshift);
            lshift += 16;
        }
        if left < half {
            half >>= 1;
            bits >>= 1;
            rshift -= 1;
        }
    }
    while table.last() == Some(&0) {
        table.pop();
    }
    if lshift >= 16 {
        g.at -= 2;
    }
    if table.is_empty() { bad() } else { Ok(table) }
}

#[derive(Clone, Copy, Default)]
struct Code {
    next: usize,
    step: u8,
    bits: u32,
}

/// The states of the decoder (a "tANS" table).
fn codes(counts: &[u32]) -> Res<Vec<Code>> {
    let mut codes = vec![Code::default(); 1024];
    let mut sums = [0u32; 256];
    let mut sum = 0;
    for (s, c) in sums.iter_mut().zip(counts) {
        sum += c;
        *s = sum;
    }
    let mut k = sums.iter().position(|s| *s != 0).ok_or(BAD)?;
    let mut x = 0usize;
    for j in 2..1026u32 {
        codes[x].step = k as u8;
        while k < 256 && j > sums[k] {
            k += 1;
        }
        x = x.wrapping_sub(383) & 0x3FF;
    }
    let mut seen = [0u32; 256];
    seen[..counts.len()].copy_from_slice(counts);
    for c in &mut codes {
        let n = &mut seen[c.step as usize];
        if *n == 0 || n.ilog2() > 10 {
            return bad();
        }
        c.bits = 10 - n.ilog2();
        c.next = ((*n << c.bits) - 1024) as usize;
        *n += 1;
    }
    Ok(codes)
}

/// The list of steps for one stream of blocks.
fn steps(g: &mut In, out: &mut Vec<u8>, n: usize) -> Res<()> {
    out.clear();
    let kind = g.b.get(g.at).copied().unwrap_or(0) & 3;
    if kind < 2 {
        g.at += 1;
        if kind == 1 {
            let v = g.byte() as u8;
            out.resize(n, v);
        } else {
            out.extend_from_slice(g.b.get(g.at..g.at + n).ok_or(BAD)?);
            g.at += n;
        }
        return Ok(());
    }
    let codes = codes(&counts(g)?)?;
    let src = g.b.get(g.at..).ok_or(BAD)?;
    let word = |at: usize| Some(u32::from_le_bytes(src.get(at..at + 4)?.try_into().ok()?));
    // it is read from the end to the start
    let bits = word(0).ok_or(BAD)? as usize;
    let end = (bits.div_ceil(8)).checked_sub(4).filter(|e| *e > 0).ok_or(BAD)?;
    let mut at = end;
    let mut next = word(at).ok_or(BAD)?;
    let rshift = ((bits.wrapping_sub(1)) & 7) as u32 + 15;
    let mut lshift = 32 - rshift;
    let mut i = (next >> rshift) as usize & 0x3FF;
    out.reserve(n);
    for left in (0..n).rev() {
        let c = codes.get(i).ok_or(BAD)?;
        out.push(c.step);
        if left == 0 {
            break;
        }
        let sum = c.bits + lshift;
        i = ((next << lshift) >> 1 >> (31 - c.bits)) as usize + c.next;
        lshift = sum & 7;
        at = at.checked_sub((sum >> 3) as usize).ok_or(BAD)?;
        next = word(at).ok_or(BAD)?;
    }
    g.at += end + 4;
    Ok(())
}

/// Half blocks (8 bytes: two end points and sixteen 3-bit indices) of one kind, every `STRIDE` bytes.
struct Stream<'a> {
    steps: &'a [u8],
    at: usize,
    /// Blocks still to be repeated.
    run: usize,
    /// Where end points and indices like these were written last, by a hash of them.
    ends: [u32; 256],
    index: [u32; 256],
}

const NONE: u32 = u32::MAX;

fn hash(v: u32) -> usize {
    (v.wrapping_mul(0x9E37_79B1) >> 24) as usize
}

impl<'a> Stream<'a> {
    fn new(steps: &'a [u8]) -> Self {
        Stream { steps, at: 0, run: 0, ends: [NONE; 256], index: [NONE; 256] }
    }

    fn note_ends(&mut self, tex: &[u8], d: usize) {
        self.ends[hash(u32::from(u16::from_le_bytes([tex[d], tex[d + 1]])))] = d as u32;
    }

    fn note_index(&mut self, tex: &[u8], d: usize) {
        self.index[hash(u32::from_le_bytes([tex[d + 2], tex[d + 3], tex[d + 4], 0]))] = d as u32 + 2;
    }

    /// The next half block, at `d`. A block is the two end points, and the indices in two parts of three bytes.
    fn block<const STRIDE: usize>(&mut self, g: &mut In, tex: &mut [u8], d: usize) -> Res<()> {
        let before = d - STRIDE;
        if self.run > 0 {
            self.run -= 1;
            tex.copy_within(before..before + 8, d);
            return Ok(());
        }
        let step = *self.steps.get(self.at).ok_or(BAD)?;
        self.at += 1;
        let back = |g: &mut In| d.checked_sub(STRIDE * (g.le16() as usize + 1)).ok_or(BAD);
        let known = |table: &[u32; 256], g: &mut In| Some(table[g.byte() as usize]).filter(|p| *p != NONE).map(|p| p as usize).ok_or(BAD);
        fn fresh<const N: usize>(g: &mut In, tex: &mut [u8], to: usize) {
            for b in &mut tex[to..to + N] {
                *b = g.byte() as u8;
            }
        }
        match step {
            0 => {
                let mut run = g.byte() as usize;
                if run == 255 {
                    loop {
                        if g.left() == 0 {
                            return bad();
                        }
                        let more = g.le16() as usize;
                        run += more;
                        if more != 0xFFFF {
                            break;
                        }
                    }
                }
                self.run = run + 3;
                tex.copy_within(before..before + 8, d);
            }
            1 => tex.copy_within(before..before + 8, d),
            2 => {
                let from = back(g)?;
                tex.copy_within(from..from + 8, d);
                self.note_ends(tex, d);
                self.note_index(tex, d);
            }
            3 => {
                fresh::<8>(g, tex, d);
                self.note_ends(tex, d);
                self.note_index(tex, d);
            }
            4..=17 => {
                // where things come from is read first, in this order; then what is new
                let old_ends = match step {
                    8..=12 => Some(known(&self.ends, g)?),
                    13..=17 => Some(before),
                    _ => None,
                };
                let (mut first, mut second) = (None, None);
                match step {
                    4 | 9 | 14 => first = Some(known(&self.index, g)?),
                    5 | 10 | 15 => second = Some(known(&self.index, g)?),
                    6 | 11 | 16 => (first, second) = (Some(known(&self.index, g)?), Some(known(&self.index, g)?)),
                    7 | 12 | 17 => {
                        let from = back(g)?;
                        (first, second) = (Some(from + 2), Some(from + 5));
                    }
                    _ => {}
                }
                match old_ends {
                    Some(p) => tex.copy_within(p..p + 2, d),
                    None => fresh::<2>(g, tex, d),
                }
                match first {
                    Some(p) => tex.copy_within(p..p + 3, d + 2),
                    None => fresh::<3>(g, tex, d + 2),
                }
                match second {
                    Some(p) => tex.copy_within(p..p + 3, d + 5),
                    None => fresh::<3>(g, tex, d + 5),
                }
                if old_ends.is_none() {
                    self.note_ends(tex, d);
                }
                // both parts from the tables: nothing new to remember
                if !matches!(step, 4 | 6 | 11 | 16) {
                    self.note_index(tex, d);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// A plane of 8-byte blocks (brightness alone).
pub(super) fn one(g: &mut In, tex: &mut [u8], list: &mut [Vec<u8>; 2]) -> Res<()> {
    plane::<8, 1>(g, tex, list)
}

/// A plane of 16-byte blocks, each half packed by itself (two colour values, or brightness and transparency).
pub(super) fn two(g: &mut In, tex: &mut [u8], list: &mut [Vec<u8>; 2]) -> Res<()> {
    plane::<16, 2>(g, tex, list)
}

fn plane<const STRIDE: usize, const HALVES: usize>(g: &mut In, tex: &mut [u8], list: &mut [Vec<u8>; 2]) -> Res<()> {
    let start = g.at;
    let offset = g.le32() as usize;
    let mut sizes = [0; HALVES];
    sizes.iter_mut().for_each(|s| *s = g.le32() as usize);
    let data = g.at;
    if offset < data - start || sizes.iter().any(|s| *s > tex.len() / STRIDE) {
        return bad();
    }
    g.at = start.checked_add(offset).filter(|a| *a <= g.b.len()).ok_or(BAD)?;
    for (steps_, n) in list.iter_mut().zip(sizes) {
        steps(g, steps_, n)?;
    }
    let end = std::mem::replace(&mut g.at, data);
    let mut streams: [Stream; HALVES] = std::array::from_fn(|i| Stream::new(&list[i]));
    for (i, s) in streams.iter_mut().enumerate() {
        let d = i * 8;
        for b in &mut tex[d..d + 8] {
            *b = g.byte() as u8;
        }
        s.note_ends(tex, d);
        s.note_index(tex, d);
    }
    for d in (STRIDE..tex.len()).step_by(STRIDE) {
        for (i, s) in streams.iter_mut().enumerate() {
            s.block::<STRIDE>(g, tex, d + i * 8)?;
        }
    }
    g.at = end;
    Ok(())
}
