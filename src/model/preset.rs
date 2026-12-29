use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use super::validate_name;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    Vbr,
    Cbr,
    Cq,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Vbr => "VBR",
            Self::Cbr => "CBR",
            Self::Cq => "CQ",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoFilter {
    pub name: String,
    pub graph: String,
}

impl VideoFilter {
    pub fn suffix(&self) -> &str {
        if self.graph.is_empty() && self.name == "Original" {
            ""
        } else {
            &self.name
        }
    }
}

pub(super) const STANDARD_VIDEO_FILTERS: [(&str, &str); 7] = [
    ("Original", ""),
    ("720p", "scale=-1:720"),
    ("nuked-720p", "scale=-1:720,hqdn3d=0:0:3:3,gradfun,unsharp"),
    ("nuked", "hqdn3d=0:0:3:3,gradfun,unsharp"),
    ("lightdenoise", "hqdn3d=0:0:3:3"),
    ("heavydenoise", "hqdn3d=1.5:1.5:6:6"),
    ("unsharp", "unsharp"),
];

pub fn video_filters() -> Vec<VideoFilter> {
    STANDARD_VIDEO_FILTERS
        .into_iter()
        .map(|(name, graph)| VideoFilter {
            name: name.into(),
            graph: graph.into(),
        })
        .collect()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub modes: Vec<Mode>,
    pub crfs: Vec<u32>,
    pub bitrates: Vec<u32>,
    pub max_bitrates: Vec<u32>,
    pub threads: u32,
    pub limit_size: bool,
    pub filters: Vec<VideoFilter>,
    pub audio_filter: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuiltinPreset {
    #[default]
    Standard,
    Seasonal,
    Bd,
}

impl BuiltinPreset {
    pub const ALL: [Self; 3] = [Self::Standard, Self::Seasonal, Self::Bd];

    pub fn name(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::Seasonal => "Seasonal",
            Self::Bd => "BD",
        }
    }

    pub fn settings(self) -> Preset {
        let filter_names: &[&str] = match self {
            Self::Standard => return Preset::default(),
            Self::Seasonal => &["nuked-720p", "720p"],
            Self::Bd => &["nuked", "Original"],
        };
        let available = video_filters();
        let filters = filter_names
            .iter()
            .map(|name| {
                available
                    .iter()
                    .find(|filter| filter.name == *name)
                    .expect("Built-in filter exists")
                    .clone()
            })
            .collect();
        Preset {
            name: self.name().into(),
            modes: vec![Mode::Vbr],
            crfs: vec![15],
            threads: 4,
            filters,
            ..Preset::default()
        }
    }
}

impl Default for Preset {
    fn default() -> Self {
        Self {
            name: BuiltinPreset::Standard.name().into(),
            modes: vec![Mode::Vbr, Mode::Cbr, Mode::Cq],
            crfs: vec![12, 15, 18, 21, 24],
            bitrates: vec![5600],
            max_bitrates: vec![6400],
            threads: 4,
            limit_size: true,
            filters: video_filters(),
            audio_filter: String::new(),
        }
    }
}

impl Preset {
    pub fn validate(&self) -> Result<()> {
        ensure!(!self.modes.is_empty(), "Select at least one bitrate mode.");
        ensure!(!self.filters.is_empty(), "Select at least one video filter.");
        ensure!(
            (1..=256).contains(&self.threads),
            "Thread count must be between 1 and 256."
        );
        if self.modes.iter().any(|m| *m != Mode::Cbr) {
            ensure!(
                !self.crfs.is_empty() && self.crfs.iter().all(|v| *v <= 63),
                "CRF must be between 0 and 63."
            );
        }
        if self.modes.iter().any(|m| *m != Mode::Vbr) {
            ensure!(
                !self.bitrates.is_empty() && self.bitrates.iter().all(|v| *v > 0),
                "Enter positive bitrates."
            );
        }
        if self.modes.contains(&Mode::Cbr) {
            ensure!(
                !self.max_bitrates.is_empty() && self.max_bitrates.iter().all(|v| *v > 0),
                "Enter positive maximum bitrates."
            );
            ensure!(
                self.bitrates.iter().max() <= self.max_bitrates.iter().min(),
                "Maximum bitrate must be at least the target bitrate."
            );
        }
        let mut suffixes = std::collections::HashSet::new();
        for filter in &self.filters {
            let suffix = filter.suffix();
            if !suffix.is_empty() {
                validate_name(suffix)?;
            }
            ensure!(
                suffixes.insert(suffix.to_ascii_lowercase()),
                "Use a unique filename suffix for each video filter."
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_presets_have_the_requested_variants() -> Result<()> {
        let [standard, seasonal, bd] = BuiltinPreset::ALL.map(BuiltinPreset::settings);
        assert_eq!(standard.name, "Standard");
        assert_eq!(standard.crfs, [12, 15, 18, 21, 24]);
        assert_eq!(standard.modes, [Mode::Vbr, Mode::Cbr, Mode::Cq]);
        for (preset, name, suffixes) in [
            (seasonal, "Seasonal", ["nuked-720p", "720p"]),
            (bd, "BD", ["nuked", ""]),
        ] {
            preset.validate()?;
            assert_eq!(preset.name, name);
            assert_eq!(preset.crfs, [15]);
            assert_eq!(preset.threads, 4);
            assert_eq!(preset.modes, [Mode::Vbr]);
            assert_eq!(
                preset.filters.iter().map(VideoFilter::suffix).collect::<Vec<_>>(),
                suffixes
            );
        }
        Ok(())
    }

    #[test]
    fn downscale_and_suffix_match_batch_encoder() {
        let filters = video_filters();
        assert_eq!(filters[0].suffix(), "");
        assert_eq!(filters[1].graph, "scale=-1:720");
        assert_eq!(filters[1].suffix(), "720p");
        assert!(filters[2].graph.starts_with("scale=-1:720,"));
    }
}
