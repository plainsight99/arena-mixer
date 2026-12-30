//! The sound card: the one the computer plays everything on. It is followed when another one is chosen or plugged in.
use super::Player;
use crate::live::Shared;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::SampleFormat as F;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// `silent`: everything runs, but nothing is heard (measuring).
pub fn start(shared: Arc<Shared>, silent: bool) {
    let run = move || {
        let mut told = String::new();
        loop {
            let r = play(&shared, silent);
            let e = r.err().unwrap_or_default();
            // the same trouble is told once
            if e != told && !e.is_empty() {
                *shared.error.lock().unwrap() = Some(format!("Sound: {e}"));
            }
            told = e;
            std::thread::sleep(Duration::from_millis(500));
        }
    };
    let _ = std::thread::Builder::new().name("sound".into()).spawn(run);
}

/// Play until the sound card goes away or another one takes its place.
fn play(shared: &Arc<Shared>, silent: bool) -> Result<(), String> {
    let current = || cpal::default_host().default_output_device().ok_or("there is no sound output");
    let device = current()?;
    let id = device.id().map_err(|e| e.to_string())?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let gone = Arc::new(AtomicBool::new(false));
    let player = Player::new(shared.sound.clone());
    let stream = match config.sample_format() {
        F::F32 => stream::<f32>(&device, config.into(), player, &gone, silent),
        F::I16 => stream::<i16>(&device, config.into(), player, &gone, silent),
        F::I32 => stream::<i32>(&device, config.into(), player, &gone, silent),
        other => Err(format!("the format of the sound output ({other}) isn't known")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    while !gone.load(Relaxed) && current()?.id().is_ok_and(|now| now == id) {
        std::thread::sleep(Duration::from_secs(1));
    }
    Ok(())
}

fn stream<T: cpal::SizedSample + cpal::FromSample<f32>>(device: &cpal::Device, config: cpal::StreamConfig, mut player: Player, gone: &Arc<AtomicBool>, silent: bool) -> Result<cpal::Stream, String> {
    let (channels, rate, gone) = (usize::from(config.channels).max(1), f64::from(config.sample_rate), gone.clone());
    let fill = move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
        let t = info.timestamp();
        let at = Instant::now() + t.playback.saturating_duration_since(t.callback);
        let frames = data.len() / channels;
        let mut to = data.chunks_exact_mut(channels);
        let mut put = |f: [f32; 2]| {
            let f = if silent { [0.0; 2] } else { f };
            let Some(to) = to.next() else { return };
            to.fill(T::EQUILIBRIUM);
            match to {
                [one] => *one = T::from_sample((f[0] + f[1]) / 2.0),
                [l, r, ..] => (*l, *r) = (T::from_sample(f[0]), T::from_sample(f[1])),
                [] => {}
            }
        };
        player.play(&mut put, frames, at, rate);
    };
    device.build_output_stream(config, fill, move |e| {
        // a hiccup is not the end of it
        if !matches!(e.kind(), cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied) {
            gone.store(true, Relaxed);
        }
    }, None).map_err(|e| e.to_string())
}
