use std::path::Path;

use anyhow::Result;

use super::arguments::args;
use super::process::{LOUDNESS, NULL, loudness_json, run};
use super::{Control, Tools};

pub fn validate(tools: &Tools, path: &Path) -> Result<Vec<String>> {
    let media = tools.probe(path)?;
    let mut issues = Vec::new();
    let mut check = |passed: bool, label: &str| {
        if !passed {
            issues.push(label.to_owned());
        }
    };
    check(
        path.extension().is_some_and(|e| e.eq_ignore_ascii_case("webm"))
            && media.format.format_name.as_deref() == Some("matroska,webm"),
        "WebM container",
    );
    check(
        media.streams.len() == 2 && media.videos().count() == 1 && media.audios().count() == 1,
        "One video and one audio stream",
    );
    check(media.chapters.is_empty(), "No chapters");
    check(
        media.format.tags.keys().all(|k| k.eq_ignore_ascii_case("encoder")),
        "No source metadata",
    );
    check(
        media.format.tags.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("encoder")
                && v.strip_prefix("Lavf")
                    .and_then(|v| v.split('.').next())
                    .and_then(|v| v.parse::<u32>().ok())
                    .is_some_and(|v| v >= 61)
        }),
        "Compatible FFmpeg version",
    );
    if let Some(video) = media.videos().next() {
        let spaces = ["bt709", "smpte170m", "bt470bg", "gamma28"];
        check(video.codec_name.as_deref() == Some("vp9"), "VP9 codec");
        check(video.pix_fmt.as_deref() == Some("yuv420p"), "yuv420p pixel format");
        check(
            [&video.color_space, &video.color_primaries, &video.color_transfer]
                .iter()
                .all(|c| c.as_deref().is_some_and(|c| spaces.contains(&c))),
            "Specified color space",
        );
        check(
            video.avg_frame_rate.as_deref().is_some_and(|s| {
                [
                    "24000/1001",
                    "2997/125",
                    "23976/1000",
                    "24/1",
                    "30000/1001",
                    "19001/634",
                    "1990/83",
                    "2997/100",
                    "30/1",
                ]
                .contains(&s)
            }),
            "Supported frame rate",
        );
        let rate = media.format.bit_rate.as_deref().and_then(|v| v.parse::<u64>().ok());
        check(
            rate.is_some_and(|v| v < u64::from(video.height.unwrap_or(0)) * 5000 + 683300),
            "File size limit",
        );
    }
    if let Some(audio) = media.audios().next() {
        check(audio.codec_name.as_deref() == Some("opus"), "Opus codec");
        check(
            audio.channels == Some(2) && audio.channel_layout.as_deref() == Some("stereo"),
            "Stereo audio",
        );
        check(audio.sample_rate.as_deref() == Some("48000"), "48 kHz sample rate");
        let temp = tempfile::Builder::new().suffix(".ogg").tempfile()?;
        let mut extract = args(&["-i"]);
        extract.push(path.as_os_str().to_owned());
        extract.extend(args(&[
            "-map",
            &format!("0:{}", audio.index),
            "-vn",
            "-c:a",
            "copy",
            "-f",
            "ogg",
        ]));
        extract.push(temp.path().as_os_str().to_owned());
        let control = Control::default();
        run(tools, extract, &control, None, |_| {})?;
        let audio_meta = tools.probe(temp.path())?;
        let rate = audio_meta
            .format
            .bit_rate
            .as_deref()
            .and_then(|v| v.parse::<u32>().ok());
        check(
            rate.is_some_and(|v| (167000..=217000).contains(&v) || (295000..=345000).contains(&v)),
            "192 or 320 kbps audio bitrate",
        );
        let mut analysis = args(&["-i"]);
        analysis.push(path.as_os_str().to_owned());
        analysis.extend(args(&[
            "-map",
            &format!("0:{}", audio.index),
            "-vn",
            "-sn",
            "-dn",
            "-af",
            &format!("{LOUDNESS}:print_format=json"),
            "-f",
            "null",
            NULL,
        ]));
        let log = run(tools, analysis, &control, None, |_| {})?;
        let values = loudness_json(&log)?;
        let metric = |key: &str| values[key].as_str().and_then(|v| v.parse::<f64>().ok());
        check(
            metric("input_i").is_some_and(|v| (-16.25..=-15.75).contains(&v)),
            "-16 LUFS loudness",
        );
        check(metric("input_tp").is_some_and(|v| v <= -1.0), "True peak ≤ -1 dBTP");
    }
    Ok(issues)
}
