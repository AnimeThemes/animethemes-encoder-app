use std::process::Command;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use gpui_kit::RenderImage;
use image::Frame;

use super::Tools;
use super::tools::command;
use crate::model::Source;

#[derive(Clone)]
pub struct PreviewFrame {
    pub image: Arc<RenderImage>,
    pub paired: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewSize {
    pub(super) width: u32,
    pub(super) height: u32,
}

impl Default for PreviewSize {
    fn default() -> Self {
        Self {
            width: 960,
            height: 540,
        }
    }
}

impl PreviewSize {
    pub fn for_view(width: f32, height: f32, playing: bool) -> Self {
        let (limit_width, limit_height) = if playing { (1920., 1080.) } else { (3840., 2160.) };
        // Use a small set of sizes so a few pixels of window movement do not restart playback.
        let bucket = |value: f32| (value / 64.).ceil() * 64.;
        Self {
            width: bucket(width).clamp(960., limit_width) as u32,
            height: bucket(height).clamp(540., limit_height) as u32,
        }
    }

    pub(super) fn fit(self, pad: bool) -> String {
        let Self { width, height } = self;
        let scale =
            format!("scale={width}:{height}:force_original_aspect_ratio=decrease:force_divisible_by=2:flags=lanczos");
        if pad {
            format!("{scale},pad={width}:{height}:(ow-iw)/2:(oh-ih)/2,setsar=1")
        } else {
            scale
        }
    }
}

/// Decode both sides of a comparison from the same input frames. The sides
/// share a raster so the player can reveal either half without seeking.
pub(super) fn preview_graph(effects: &str, fit: &str, compare: bool) -> String {
    if compare && !effects.is_empty() {
        format!(
            "split[compare_original][compare_effects];[compare_original]{fit}[compare_left];\
                 [compare_effects]{effects},{fit}[compare_right];[compare_left][compare_right]hstack=shortest=1"
        )
    } else {
        super::pipeline::join_filter(effects, fit)
    }
}

/// M2TS output seeking uses the source clock. Seek near the target first,
/// retaining timestamps, then trim exactly on that clock before preview filters.
pub(super) fn seek_input(process: &mut Command, source: &Source, time: f64) {
    if source.seeks_output() {
        const PREROLL: f64 = 8.;
        process.args(["-copyts", "-start_at_zero"]);
        if time > PREROLL {
            process.args(["-ss", &format!("{:.6}", time - PREROLL)]);
        }
    } else {
        process.args(["-ss", &format!("{time:.6}")]);
    }
    process.arg("-i").arg(&source.path);
}

pub(super) fn seek_filters(source: &Source, time: f64, audio: bool, graph: &str) -> String {
    if !source.seeks_output() {
        return graph.to_owned();
    }
    let position = crate::model::command_milliseconds(time) as f64 / 1000.;
    let prefix = if audio { "a" } else { "" };
    let seek = format!("{prefix}trim=start={position:.3},{prefix}setpts=PTS-({position:.3})/TB");
    if graph.is_empty() {
        seek
    } else {
        format!("{seek},{graph}")
    }
}

/// Discard frames used to initialize temporal filters only after they have
/// passed through the graph, so the displayed frame retains their history.
pub(super) fn finish_preroll(source: &Source, graph: &str, decode_start: f64, position: f64) -> String {
    if decode_start >= position {
        return graph.to_owned();
    }
    let offset = if source.seeks_output() {
        let timestamp = crate::model::command_milliseconds;
        timestamp(position).saturating_sub(timestamp(decode_start)) as f64 / 1000.
    } else {
        (position - decode_start - 0.000001).max(0.)
    };
    format!("{graph},trim=start={offset:.6},setpts=PTS-STARTPTS")
}

pub fn frame_times(tools: &Tools, source: &Source) -> Result<Vec<f64>> {
    let output = command(&tools.ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            &source.video.to_string(),
            "-show_entries",
            "packet=pts_time",
            "-of",
            "csv=p=0",
        ])
        .arg(&source.path)
        .output()?;
    ensure!(output.status.success(), "Could not read video timestamps.");
    let start = source.media.start_time();
    let mut times = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split(',').next()?.trim().parse::<f64>().ok())
        .map(|pts| (pts - start).max(0.))
        .filter(|pts| pts.is_finite())
        .collect::<Vec<_>>();
    times.sort_by(f64::total_cmp);
    times.dedup_by(|a, b| (*a - *b).abs() < 0.000001);
    ensure!(!times.is_empty(), "No video timestamps found.");
    Ok(times)
}

pub fn frame(
    tools: &Tools,
    source: &Source,
    time: f64,
    effects: &str,
    compare: bool,
    size: PreviewSize,
    history_start: Option<f64>,
) -> Result<PreviewFrame> {
    let paired = compare && !effects.is_empty();
    let graph = preview_graph(effects, &size.fit(paired), paired);
    let decode_start = history_start.unwrap_or(time);
    let graph = finish_preroll(source, &graph, decode_start, time);
    let image = decode_frame(tools, source, decode_start, &graph, false)?;
    Ok(PreviewFrame { image, paired })
}

pub fn thumbnail(tools: &Tools, source: &Source, time: f64) -> Result<Arc<RenderImage>> {
    decode_frame(
        tools,
        source,
        time,
        "scale=176:99:force_original_aspect_ratio=decrease",
        true,
    )
}

fn decode_frame(tools: &Tools, source: &Source, time: f64, graph: &str, thumbnail: bool) -> Result<Arc<RenderImage>> {
    let mut process = command(&tools.ffmpeg);
    if thumbnail {
        process.args(["-threads", "2", "-filter_threads", "1"]);
    }
    process.args(["-hide_banner", "-loglevel", "error"]);
    let start = if source.seeks_output() {
        time
    } else {
        (time - 0.000001).max(0.)
    };
    seek_input(&mut process, source, start);
    let graph = seek_filters(source, start, false, graph);
    let output = process
        .args([
            "-map",
            &format!("0:{}", source.video),
            "-frames:v",
            "1",
            "-vf",
            &graph,
            "-fps_mode",
            "passthrough",
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "pipe:1",
        ])
        .output()?;
    ensure!(output.status.success(), "Could not decode preview frame.");
    let mut pixels = image::load_from_memory(&output.stdout)
        .context("No preview frame available.")?
        .to_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Arc::new(RenderImage::new(smallvec::smallvec![Frame::new(pixels)])))
}
