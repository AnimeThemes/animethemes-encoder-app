use std::path::PathBuf;

use anyhow::{Context, Result};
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
}
