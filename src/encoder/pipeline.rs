use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::thread;

use anyhow::{Context, Result, bail, ensure};

use super::arguments::{args, input_args, pair, video_args};
use super::process::{LOUDNESS, NULL, loudness_json, report, run};
use super::{Control, Event, Progress, Tools};
use crate::model::Encode;

pub(super) fn audio_chain(encode: &Encode) -> String {
    let mut filters = Vec::new();
    if let Some(s) = encode.source.media.audios().find(|s| s.index == encode.source.audio) {
        if s.channels != Some(2) || s.channel_layout.as_deref() != Some("stereo") {
            filters.push("aresample=ochl=stereo".to_owned());
        }
    }
    if !encode.audio_filter.trim().is_empty() {
        filters.push(encode.audio_filter.clone());
    }
    filters.join(",")
}

pub(crate) fn join_filter(base: &str, filter: &str) -> String {
    if base.is_empty() {
        filter.to_owned()
    } else {
        format!("{base},{filter}")
    }
}

pub(super) fn measure_audio(
    tools: &Tools,
    encode: &Encode,
    control: &Control,
    events: Option<(u64, &Sender<Event>)>,
    progress: impl Fn(Progress) + Send + 'static,
) -> Result<String> {
    let filters = audio_chain(encode);
    let mut analysis = input_args(encode);
    pair(&mut analysis, "-map", format!("0:{}", encode.source.audio));
    pair(
        &mut analysis,
        "-af",
        join_filter(&filters, &format!("{LOUDNESS}:print_format=json")),
    );
    analysis.extend(args(&["-vn", "-sn", "-dn", "-f", "null", NULL]));
    let log = run(tools, analysis, control, events, progress)?;
    let measured = loudness_json(&log)?;
    let mut normalization = LOUDNESS.to_owned();
    let keys = [
        ("input_i", "measured_I"),
        ("input_lra", "measured_LRA"),
        ("input_tp", "measured_TP"),
        ("input_thresh", "measured_thresh"),
        ("target_offset", "offset"),
    ];
    if keys.iter().all(|(key, _)| {
        measured[*key]
            .as_str()
            .and_then(|v| v.parse::<f64>().ok())
            .is_some_and(f64::is_finite)
    }) {
        for (key, option) in keys {
            normalization.push_str(&format!(":{option}={}", measured[key].as_str().unwrap()));
        }
    }
    Ok(join_filter(&filters, &normalization))
}

pub(super) fn first_pass_args(encode: &Encode, passlog: &Path) -> Vec<OsString> {
    let mut first = video_args(encode, 1, passlog);
    first.extend(args(&["-an", "-f", "null", NULL]));
    first
}

pub(super) fn second_pass_args(encode: &Encode, passlog: &Path, output: &Path, audio_filter: &str) -> Vec<OsString> {
    let mut second = video_args(encode, 2, passlog);
    pair(&mut second, "-map", format!("0:{}", encode.source.audio));
    pair(&mut second, "-af", audio_filter);
    let audio_rate = encode
        .source
        .media
        .audios()
        .find(|s| s.index == encode.source.audio)
        .and_then(|s| s.bit_rate.as_deref())
        .or(encode.source.media.format.bit_rate.as_deref())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    second.extend(args(&[
        "-c:a",
        "libopus",
        "-b:a",
        if audio_rate >= 320_000 { "320k" } else { "192k" },
        "-ac",
        "2",
        "-ar",
        "48000",
    ]));
    if let Some(limit) = size_limit(encode) {
        pair(&mut second, "-fs", limit.to_string());
    }
    second.extend(args(&["-f", "webm"]));
    second.push(output.as_os_str().to_owned());
    second
}

fn size_limit(encode: &Encode) -> Option<u64> {
    encode.limit_size.then(|| {
        let height = encode
            .source
            .media
            .videos()
            .find(|s| s.index == encode.source.video)
            .and_then(|s| s.height)
            .unwrap_or(1080);
        let scaled_height = encode
            .filter
            .graph
            .split(',')
            .find_map(|f| {
                let scale = f.trim().strip_prefix("scale=")?;
                scale.split(':').nth(1)?.parse::<u32>().ok().filter(|h| *h > 0)
            })
            .unwrap_or(height);
        (((scaled_height as f64 * 6500.0 + 475000.0) * encode.duration()) / 8.0).round() as u64
    })
}

/// Share of the total time spent in each stage. The second pass uses the
/// slowest encoder speed and takes nearly all of it.
const AUDIO_SHARE: f64 = 0.01;
const FIRST_PASS_SHARE: f64 = 0.05;

/// The output being written, removed again unless the encode is completed.
struct PartialOutput {
    path: PathBuf,
    completed: bool,
}

impl PartialOutput {
    fn create(path: &Path) -> Result<Self> {
        std::fs::File::create_new(path).with_context(|| format!("Could not create {}.", path.display()))?;
        Ok(Self {
            path: path.to_owned(),
            completed: false,
        })
    }
}

impl Drop for PartialOutput {
    fn drop(&mut self) {
        if !self.completed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn encode(tools: &Tools, encode: &Encode, id: u64, control: &Control, tx: &Sender<Event>) -> Result<()> {
    encode.validate_video_range()?;
    ensure!(!encode.output.exists(), "The output file already exists.");
    let parent = encode.output.parent().context("Invalid output directory.")?;
    let work = tempfile::tempdir_in(parent)?;
    let passlog = work.path().join("pass");
    let mut output = PartialOutput::create(&encode.output)?;
    let duration = encode.duration();
    let audio_filter = measure_audio(
        tools,
        encode,
        control,
        Some((id, tx)),
        report(id, tx, "Analyzing audio", 0.0, AUDIO_SHARE, duration),
    )
    .context("Audio analysis failed")?;
    super::export::write_output_commands(encode, &audio_filter)?;
    let first = first_pass_args(encode, &passlog);
    run(
        tools,
        first,
        control,
        Some((id, tx)),
        report(id, tx, "Pass 1 of 2", AUDIO_SHARE, FIRST_PASS_SHARE, duration),
    )
    .context("Video pass 1 of 2 failed")?;
    let second = second_pass_args(encode, &passlog, &output.path, &audio_filter);
    run(
        tools,
        second,
        control,
        Some((id, tx)),
        report(
            id,
            tx,
            "Pass 2 of 2",
            AUDIO_SHARE + FIRST_PASS_SHARE,
            1.0 - AUDIO_SHARE - FIRST_PASS_SHARE,
            duration,
        ),
    )
    .context("Video pass 2 of 2 failed")?;
    control.checkpoint(Some((id, tx)))?;
    let media = tools.probe(&output.path).context("Could not verify the encoded WebM")?;
    let video = media
        .videos()
        .next()
        .context("Pass 2 finished without writing a video stream.")?;
    let actual = media
        .video_end(video.index)
        .or_else(|| media.duration())
        .context("Pass 2 finished, but the output video has no readable duration.")?;
    if actual + 0.5 < duration {
        let bytes = std::fs::metadata(&output.path)?.len();
        let mib = |bytes: u64| bytes as f64 / 1_048_576.;
        if let Some(limit) = size_limit(encode).filter(|limit| bytes >= *limit) {
            bail!(
                "Pass 2 reached the file size limit ({:.2} MiB, limit {:.2} MiB) after {actual:.2}s of {duration:.2}s. Increase CRF, reduce bitrate, or disable the size limit.",
                mib(bytes),
                mib(limit)
            );
        }
        let size = size_limit(encode).map_or_else(
            || format!("{:.2} MiB with no size limit enabled", mib(bytes)),
            |limit| format!("{:.2} MiB of a {:.2} MiB limit", mib(bytes), mib(limit)),
        );
        bail!(
            "Pass 2 wrote {actual:.2}s of video for a {duration:.2}s sequence ({size}). Check whether the source has missing frames or a video filter shortens the output."
        );
    }
    control.checkpoint(Some((id, tx)))?;
    output.completed = true;
    Ok(())
}

pub fn launch(
    tools: Tools,
    encode_job: Encode,
    id: u64,
    control: Arc<Control>,
    tx: Sender<Event>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let result = encode(&tools, &encode_job, id, &control, &tx).map_err(|e| format!("{e:#}"));
        let _ = tx.send(Event::Finished(id, result));
    })
}
