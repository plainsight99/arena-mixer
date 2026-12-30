//! A small QuickTime (.mov) / MP4 reader: just enough to find a track's samples (where each frame's bytes
//! are in the file, and how long each lasts). Decoding is done elsewhere.
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

#[derive(Debug, Clone)]
pub struct Track {
    /// 'vide' or 'soun'
    pub kind: [u8; 4],
    /// Codec four-character code from the sample description, e.g. "DXD3", "avc1", "hvc1", "apch".
    pub codec: [u8; 4],
    pub width: u32,
    pub height: u32,
    /// Time units per second for `durations` and `duration`.
    pub timescale: u32,
    pub duration: u64,
    /// (offset in the file, size in bytes) per sample, in decode order.
    pub samples: Vec<(u64, u32)>,
    /// Start time of each sample in `timescale` units.
    pub times: Vec<u64>,
}

impl Track {
    pub fn codec_str(&self) -> String {
        String::from_utf8_lossy(&self.codec).into_owned()
    }
    pub fn seconds(&self) -> f64 {
        if self.timescale == 0 { 0.0 } else { self.duration as f64 / self.timescale as f64 }
    }
    /// Frames per second, from the sample count and the track length.
    pub fn fps(&self) -> f64 {
        let s = self.seconds();
        if s > 0.0 { self.samples.len() as f64 / s } else { 0.0 }
    }
    /// The sample shown at `t` seconds (the last one that starts at or before it).
    pub fn sample_at(&self, t: f64) -> usize {
        if self.times.is_empty() {
            return 0;
        }
        let want = (t.max(0.0) * self.timescale as f64) as u64;
        match self.times.binary_search(&want) {
            Ok(i) => i,
            Err(0) => 0,
            Err(i) => i - 1,
        }
    }
}

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn be64(b: &[u8], at: usize) -> u64 {
    u64::from_be_bytes(b[at..at + 8].try_into().unwrap())
}

/// The child atoms of `data`: (type, body).
fn atoms(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at + 8 <= data.len() {
        let mut size = be32(data, at) as u64;
        let kind: [u8; 4] = data[at + 4..at + 8].try_into().unwrap();
        let mut head = 8usize;
        if size == 1 {
            if at + 16 > data.len() {
                break;
            }
            size = be64(data, at + 8);
            head = 16;
        } else if size == 0 {
            size = (data.len() - at) as u64;
        }
        let end = at.saturating_add(size as usize);
        if size < head as u64 || end > data.len() {
            break;
        }
        out.push((kind, &data[at + head..end]));
        at = end;
    }
    out
}
fn child<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    atoms(data).into_iter().find(|(k, _)| k == kind).map(|(_, b)| b)
}

/// Read the `moov` atom of a file (it can sit at the start or at the end).
fn read_moov(file: &mut File) -> Result<Vec<u8>, String> {
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    let mut at = 0u64;
    let mut head = [0u8; 16];
    while at + 8 <= len {
        file.seek(SeekFrom::Start(at)).map_err(|e| e.to_string())?;
        file.read_exact(&mut head[..8]).map_err(|e| e.to_string())?;
        let mut size = be32(&head, 0) as u64;
        let mut hl = 8u64;
        if size == 1 {
            file.read_exact(&mut head[8..16]).map_err(|e| e.to_string())?;
            size = be64(&head, 8);
            hl = 16;
        } else if size == 0 {
            size = len - at;
        }
        if size < hl || at + size > len {
            return Err("the file is cut off or not a QuickTime / MP4 file".into());
        }
        if &head[4..8] == b"moov" {
            let mut body = vec![0u8; (size - hl) as usize];
            file.read_exact(&mut body).map_err(|e| e.to_string())?;
            return Ok(body);
        }
        at += size;
    }
    Err("no movie header (moov) in this file".into())
}

fn read_track(trak: &[u8]) -> Option<Track> {
    let mdia = child(trak, b"mdia")?;
    let hdlr = child(mdia, b"hdlr")?;
    if hdlr.len() < 12 {
        return None;
    }
    let kind: [u8; 4] = hdlr[8..12].try_into().ok()?;
    let mdhd = child(mdia, b"mdhd")?;
    let (timescale, duration) = if mdhd.first() == Some(&1) && mdhd.len() >= 32 {
        (be32(mdhd, 20), be64(mdhd, 24))
    } else if mdhd.len() >= 20 {
        (be32(mdhd, 12), be32(mdhd, 16) as u64)
    } else {
        return None;
    };
    let stbl = child(child(mdia, b"minf")?, b"stbl")?;
    // sample description: the codec and, for video, the picture size
    let stsd = child(stbl, b"stsd")?;
    if stsd.len() < 16 {
        return None;
    }
    let codec: [u8; 4] = stsd[12..16].try_into().ok()?;
    let (mut width, mut height) = (0, 0);
    if &kind == b"vide" && stsd.len() >= 8 + 36 {
        width = u16::from_be_bytes([stsd[8 + 32], stsd[8 + 33]]) as u32;
        height = u16::from_be_bytes([stsd[8 + 34], stsd[8 + 35]]) as u32;
    }
    // sizes
    let stsz = child(stbl, b"stsz")?;
    if stsz.len() < 12 {
        return None;
    }
    let fixed = be32(stsz, 4);
    let count = be32(stsz, 8) as usize;
    let sizes: Vec<u32> = if fixed != 0 {
        vec![fixed; count]
    } else {
        if stsz.len() < 12 + count * 4 {
            return None;
        }
        (0..count).map(|i| be32(stsz, 12 + i * 4)).collect()
    };
    // chunk offsets
    let chunks: Vec<u64> = if let Some(co) = child(stbl, b"stco") {
        let n = be32(co, 4) as usize;
        if co.len() < 8 + n * 4 {
            return None;
        }
        (0..n).map(|i| be32(co, 8 + i * 4) as u64).collect()
    } else {
        let co = child(stbl, b"co64")?;
        let n = be32(co, 4) as usize;
        if co.len() < 8 + n * 8 {
            return None;
        }
        (0..n).map(|i| be64(co, 8 + i * 8)).collect()
    };
    // samples per chunk: runs of (first chunk, samples per chunk)
    let stsc = child(stbl, b"stsc")?;
    let n = be32(stsc, 4) as usize;
    if stsc.len() < 8 + n * 12 {
        return None;
    }
    let runs: Vec<(usize, usize)> = (0..n).map(|i| (be32(stsc, 8 + i * 12) as usize, be32(stsc, 12 + i * 12) as usize)).collect();
    let mut samples = Vec::with_capacity(count);
    let mut si = 0usize;
    for (ci, &base) in chunks.iter().enumerate() {
        let chunk_no = ci + 1;
        let per = runs.iter().rev().find(|(first, _)| *first <= chunk_no).map(|r| r.1).unwrap_or(0);
        let mut off = base;
        for _ in 0..per {
            if si >= sizes.len() {
                break;
            }
            samples.push((off, sizes[si]));
            off += sizes[si] as u64;
            si += 1;
        }
    }
    // durations: runs of (count, duration)
    let stts = child(stbl, b"stts")?;
    let n = be32(stts, 4) as usize;
    if stts.len() < 8 + n * 8 {
        return None;
    }
    let mut times = Vec::with_capacity(samples.len());
    let mut t = 0u64;
    for i in 0..n {
        let (c, d) = (be32(stts, 8 + i * 8), be32(stts, 12 + i * 8) as u64);
        for _ in 0..c {
            if times.len() < samples.len() {
                times.push(t);
            }
            t += d;
        }
    }
    while times.len() < samples.len() {
        times.push(t);
    }
    Some(Track { kind, codec, width, height, timescale, duration, samples, times })
}

/// All tracks of a QuickTime / MP4 file.
pub fn tracks(file: &mut File) -> Result<Vec<Track>, String> {
    let moov = read_moov(file)?;
    Ok(atoms(&moov).into_iter().filter(|(k, _)| k == b"trak").filter_map(|(_, b)| read_track(b)).collect())
}

/// The first video track.
pub fn video_track(file: &mut File) -> Result<Track, String> {
    tracks(file)?.into_iter().find(|t| &t.kind == b"vide").ok_or_else(|| "no video track in this file".to_string())
}

/// The bytes of one sample.
pub fn read_sample(file: &mut File, track: &Track, index: usize, buf: &mut Vec<u8>) -> Result<(), String> {
    let (off, size) = *track.samples.get(index).ok_or("frame number past the end of the clip")?;
    buf.resize(size as usize, 0);
    file.seek(SeekFrom::Start(off)).map_err(|e| e.to_string())?;
    file.read_exact(buf).map_err(|e| e.to_string())
}
