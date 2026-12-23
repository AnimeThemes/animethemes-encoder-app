use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, ensure};

use super::Tools;
use super::playback::{Decoder, input};
use crate::model::Source;

const SAMPLE_RATE: usize = 8_000;
const PEAK_RATE: usize = 200;
const CHANNELS: usize = 2;

/// Absolute audio peaks of a complete source stream, from 0 to 1.
pub struct Waveform {
    peaks: Vec<f32>,
}

impl Waveform {
    /// The loudest peak between two source times.
    pub fn peak(&self, start: f64, end: f64) -> f32 {
        let first = (start.max(0.) * PEAK_RATE as f64) as usize;
        let last = ((end * PEAK_RATE as f64).ceil().max(0.) as usize).max(first + 1);
        self.peaks
            .get(first..last.min(self.peaks.len()))
            .unwrap_or_default()
            .iter()
            .copied()
            .fold(0., f32::max)
    }
}

/// Decodes the selected audio stream. Returns `None` when it was stopped.
pub fn waveform(tools: &Tools, source: &Source, stopped: &Arc<AtomicBool>) -> Result<Option<Waveform>> {
    let mut command = input(tools, source, 0.);
    command.args([
        "-map",
        &format!("0:{}", source.audio),
        "-vn",
        "-sn",
        "-dn",
        // Keep the peaks aligned with the video when the audio starts later.
        "-af",
        "aresample=async=1:first_pts=0",
        "-ac",
        &CHANNELS.to_string(),
        "-ar",
        &SAMPLE_RATE.to_string(),
        "-f",
        "s16le",
        "pipe:1",
    ]);
    let mut decoder = Decoder::spawn(command)?;
    let mut peaks = Vec::new();
    let mut bytes = Vec::new();
    let size = (SAMPLE_RATE / PEAK_RATE * CHANNELS * 2) as u64;
    loop {
        if stopped.load(Ordering::Relaxed) {
            return Ok(None);
        }
        bytes.clear();
        if decoder.stdout.by_ref().take(size).read_to_end(&mut bytes)? == 0 {
            break;
        }
        let peak = bytes
            .chunks_exact(2)
            .map(|sample| i16::from_le_bytes([sample[0], sample[1]]).unsigned_abs())
            .max()
            .unwrap_or(0);
        peaks.push(peak as f32 / 32768.);
    }
    ensure!(
        decoder.child.wait()?.success() && !peaks.is_empty(),
        "Could not decode the audio waveform."
    );
    Ok(Some(Waveform { peaks }))
}
