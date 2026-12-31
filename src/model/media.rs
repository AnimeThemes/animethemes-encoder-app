use std::path::PathBuf;

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Stream {
    pub index: u32,
    #[serde(default)]
    pub codec_type: String,
    pub codec_name: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub channels: Option<u32>,
    pub channel_layout: Option<String>,
    pub sample_rate: Option<String>,
    pub bit_rate: Option<String>,
    pub color_space: Option<String>,
    pub color_primaries: Option<String>,
    pub color_transfer: Option<String>,
    pub pix_fmt: Option<String>,
    pub avg_frame_rate: Option<String>,
    pub start_time: Option<String>,
    pub duration: Option<String>,
    #[serde(skip)]
    pub(crate) packet_end: Option<f64>,
    #[serde(default)]
    pub tags: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub disposition: std::collections::HashMap<String, u32>,
}

impl Stream {
    pub fn label(&self) -> String {
        let codec = self.codec_name.as_deref().unwrap_or("?");
        let info = if self.codec_type == "video" {
            format!("{}×{}", self.width.unwrap_or(0), self.height.unwrap_or(0))
        } else {
            format!(
                "{} ch · {} Hz",
                self.channels.unwrap_or(0),
                self.sample_rate.as_deref().unwrap_or("?")
            )
        };
        let language = self.tags.get("language").map(|s| format!(" · {s}")).unwrap_or_default();
        format!("#{} · {codec} · {info}{language}", self.index)
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Format {
    pub start_time: Option<String>,
    pub duration: Option<String>,
    pub bit_rate: Option<String>,
    pub format_name: Option<String>,
    #[serde(default)]
    pub tags: std::collections::HashMap<String, String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Media {
    pub streams: Vec<Stream>,
    pub format: Format,
    #[serde(default)]
    pub chapters: Vec<serde_json::Value>,
}

impl Media {
    pub fn start_time(&self) -> f64 {
        self.format
            .start_time
            .as_deref()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|time| time.is_finite())
            .unwrap_or(0.)
    }

    /// End of the selected video stream on the source timeline.
    pub fn video_end(&self, index: u32) -> Option<f64> {
        let stream = self.videos().find(|stream| stream.index == index)?;
        if let Some(end) = stream.packet_end {
            return Some(end);
        }
        let origin = self.start_time();
        let start = stream
            .start_time
            .as_deref()
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(origin);
        let duration = stream.duration.as_deref().and_then(|v| v.parse::<f64>().ok());
        let end = if let Some(duration) = duration.filter(|duration| duration.is_finite() && *duration > 0.) {
            start + duration - origin
        } else {
            // Matroska stores track lengths as DURATION tags. Use packets when
            // the track or container starts off zero, where the tag's origin can vary.
            if origin.abs() > 0.0005 || start.abs() > 0.0005 {
                return None;
            }
            let (_, duration) = stream
                .tags
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case("duration"))?;
            super::parse_time(duration).ok()?
        };
        (end.is_finite() && end > 0.).then_some(end)
    }

    pub fn duration(&self) -> Option<f64> {
        self.format
            .duration
            .as_deref()?
            .parse::<f64>()
            .ok()
            .filter(|t| t.is_finite() && *t > 0.0)
    }

    pub fn videos(&self) -> impl Iterator<Item = &Stream> {
        self.streams
            .iter()
            .filter(|s| s.codec_type == "video" && s.disposition.get("attached_pic") != Some(&1))
    }

    pub fn audios(&self) -> impl Iterator<Item = &Stream> {
        self.streams.iter().filter(|s| s.codec_type == "audio")
    }
}

#[derive(Clone, Debug)]
pub struct Source {
    pub path: PathBuf,
    pub media: Media,
    pub video: u32,
    pub audio: u32,
}

impl Source {
    pub fn new(path: PathBuf, media: Media) -> Result<Self> {
        let video = media.videos().next().context("No video stream found.")?.index;
        let audio = media.audios().next().context("No audio stream found.")?.index;
        Ok(Self {
            path,
            media,
            video,
            audio,
        })
    }

    /// M2TS files are seeked after decoding, which keeps the filter clock
    /// relative to the source instead of the sequence.
    pub fn seeks_output(&self) -> bool {
        self.path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("m2ts"))
    }

    /// Source time at which the audio filter clock of a sequence is zero.
    pub fn filter_origin(&self, start: f64) -> f64 {
        if self.seeks_output() { 0. } else { start }
    }

    pub fn video_end(&self) -> Option<f64> {
        self.media.video_end(self.video)
    }

    pub fn validate_video_range(&self, start: f64, end: f64) -> Result<()> {
        ensure!(
            start.is_finite() && end.is_finite() && start >= 0. && end > start,
            "End time must be after start time."
        );
        let video_end = self.video_end().with_context(|| {
            format!(
                "Could not determine where video stream #{} ends in {}.",
                self.video,
                self.path.display()
            )
        })?;
        let limit = super::sequence_time(video_end);
        ensure!(
            start < video_end,
            "Start {} is at or after the end of video stream #{} ({}). Choose an earlier start.",
            super::sequence_time(start),
            self.video,
            limit
        );
        ensure!(
            end <= video_end + 0.0005,
            "End {} is past the end of video stream #{} ({}). Set End to {} or earlier.",
            super::sequence_time(end),
            self.video,
            limit,
            limit
        );
        Ok(())
    }
}
