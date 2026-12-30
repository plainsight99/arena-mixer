//! Readers for video files.
pub mod ahead;
pub mod dxv;
mod dxv_hq;
pub mod mov;
pub mod piped;

/// What there is to know about a video file.
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub fps: f64,
    pub frames: usize,
    /// The picture has transparency (and its colour is already multiplied by it).
    pub alpha: bool,
    /// "dxv": straight from the file's texture data. "ffmpeg": decoded by the helper process.
    pub how: &'static str,
}

/// Can the engine play this file, and how? A DXV file whose first frame unpacks is played straight from its
/// texture data; any other QuickTime / MP4 file is decoded by the ffmpeg helper when `ffmpeg` is there.
pub fn video_info(path: &str, ffmpeg: bool) -> Result<VideoInfo, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let track = mov::video_track(&mut file)?;
    if track.samples.is_empty() || track.seconds() <= 0.0 || track.width == 0 || track.height == 0 {
        return Err("the file has no frames".into());
    }
    let mut info = VideoInfo { width: track.width, height: track.height, duration: track.seconds(), fps: track.fps(), frames: track.samples.len(), alpha: false, how: "ffmpeg" };
    if &track.codec == b"DXD3" || &track.codec == b"DXDI" {
        let mut packet = Vec::new();
        mov::read_sample(&mut file, &track, 0, &mut packet)?;
        // a DXV kind this reader doesn't know goes to the helper like any other file
        if let Ok((format, _)) = dxv::Decoder::new(track.width, track.height).decode(&packet) {
            info.alpha = format.alpha();
            info.how = "dxv";
            return Ok(info);
        }
    }
    if !ffmpeg {
        return Err(format!("{} video needs the ffmpeg helper, which is missing from the app", track.codec_str()));
    }
    Ok(info)
}
