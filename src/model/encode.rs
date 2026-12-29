use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};

use super::{Mode, Preset, Source, VideoFilter, VideoRegion};

#[derive(Clone, Debug)]
pub struct Encode {
    pub source: Source,
    pub output: PathBuf,
    pub base_name: String,
    pub clean_commands: bool,
    pub command_file: Option<PathBuf>,
    pub renamed_commands: Option<PathBuf>,
    pub start: f64,
    pub end: f64,
    pub mode: Mode,
    pub crf: u32,
    pub bitrate: u32,
    pub max_bitrate: u32,
    pub threads: u32,
    pub filter: VideoFilter,
    pub video_regions: Vec<VideoRegion>,
    pub audio_filter: String,
    pub limit_size: bool,
}

impl Encode {
    pub fn duration(&self) -> f64 {
        self.end - self.start
    }

    fn stem(&self) -> &str {
        self.output
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default()
    }

    /// Output filename for this encode after its base name and settings changed.
    /// Suffixes that the original filename leaves out are not added.
    pub fn renamed_output(&self, edited: &Self) -> PathBuf {
        let stem = self.stem();
        let same_filter = self.filter.name == edited.filter.name && self.filter.graph == edited.filter.graph;
        let name = if stem == self.base_name {
            edited.base_name.clone()
        } else if same_filter && stem == format!("{}-{}", self.base_name, self.rate_suffix()) {
            format!("{}-{}", edited.base_name, edited.rate_suffix())
        } else {
            return edited.output.clone();
        };
        edited.output.with_file_name(format!("{name}.webm"))
    }

    fn rate_suffix(&self) -> String {
        rate_suffix(self.mode, self.crf, self.bitrate, self.max_bitrate)
    }

    pub fn preset(&self) -> Preset {
        Preset {
            name: String::new(),
            modes: vec![self.mode],
            crfs: vec![if self.mode == Mode::Cbr { 18 } else { self.crf }],
            bitrates: vec![if self.bitrate == 0 { 5600 } else { self.bitrate }],
            max_bitrates: vec![if self.max_bitrate == 0 {
                self.bitrate.max(6400)
            } else {
                self.max_bitrate
            }],
            threads: self.threads,
            limit_size: self.limit_size,
            filters: vec![self.filter.clone()],
            audio_filter: self.audio_filter.clone(),
        }
    }
}

fn rate_suffix(mode: Mode, crf: u32, bitrate: u32, max_bitrate: u32) -> String {
    match mode {
        Mode::Vbr => format!("{crf}"),
        Mode::Cbr => format!("{bitrate}-{max_bitrate}"),
        Mode::Cq => format!("cq-{crf}-{bitrate}"),
    }
}

pub fn validate_name(name: &str) -> Result<()> {
    let stem = name.split('.').next().unwrap_or_default().to_ascii_uppercase();
    ensure!(
        !name.trim().is_empty()
            && !name.ends_with(['.', ' '])
            && !name.chars().any(|c| c.is_control() || "<>:\"/\\|?*".contains(c)),
        "Invalid filename: {name}"
    );
    ensure!(
        !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            && !(stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.as_bytes()[3].is_ascii_digit()),
        "Reserved filename: {name}"
    );
    Ok(())
}

pub fn expand_sequence(
    source: &Source,
    output_dir: &Path,
    base: &str,
    start: f64,
    end: f64,
    preset: &Preset,
    video_regions: &[VideoRegion],
) -> Result<Vec<Encode>> {
    ensure!(output_dir.is_dir(), "Select a valid output directory.");
    ensure!(
        start.is_finite() && end.is_finite() && start >= 0.0 && end > start,
        "End time must be after start time."
    );
    if let Some(duration) = source.media.duration() {
        ensure!(
            end <= duration + 0.05,
            "The sequence exceeds the duration of {}.",
            source.path.display()
        );
    }
    let base = base.trim_end_matches(".webm");
    validate_name(base)?;
    preset.validate()?;

    let mut encodes = Vec::new();

    for &mode in &preset.modes {
        let crfs = if mode == Mode::Cbr { &[0][..] } else { &preset.crfs };
        let bitrates = if mode == Mode::Vbr { &[0][..] } else { &preset.bitrates };
        let max_bitrates = if mode == Mode::Cbr {
            &preset.max_bitrates[..]
        } else {
            &[0][..]
        };

        for &crf in crfs {
            for &bitrate in bitrates {
                for &max_bitrate in max_bitrates {
                    for filter in &preset.filters {
                        let settings = rate_suffix(mode, crf, bitrate, max_bitrate);

                        let suffix = if filter.suffix().is_empty() {
                            String::new()
                        } else {
                            format!("-{}", filter.suffix())
                        };

                        let output = output_dir.join(format!("{base}-{settings}{suffix}.webm"));
                        if encodes.iter().any(|e: &Encode| e.output == output) {
                            continue;
                        }

                        encodes.push(Encode {
                            source: source.clone(),
                            output,
                            base_name: base.to_owned(),
                            clean_commands: false,
                            command_file: None,
                            renamed_commands: None,
                            start,
                            end,
                            mode,
                            crf,
                            bitrate,
                            max_bitrate,
                            threads: preset.threads,
                            filter: filter.clone(),
                            video_regions: video_regions.to_vec(),
                            audio_filter: preset.audio_filter.clone(),
                            limit_size: preset.limit_size,
                        });
                    }
                }
            }
        }
    }

    Ok(encodes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edited_settings_update_the_filename() -> Result<()> {
        let source = Source {
            path: "video.mkv".into(),
            media: super::super::Media {
                streams: Vec::new(),
                format: Default::default(),
                chapters: Vec::new(),
            },
            video: 0,
            audio: 1,
        };
        let encode = |base: &str, mode, crf, filter: usize| -> Result<Encode> {
            let preset = Preset {
                modes: vec![mode],
                crfs: vec![crf],
                filters: vec![super::super::video_filters().remove(filter)],
                ..Preset::default()
            };
            let directory = std::env::temp_dir();
            Ok(expand_sequence(&source, &directory, base, 0.0, 1.0, &preset, &[])?.remove(0))
        };
        let renamed = |original: &Encode, edited: &Encode| {
            let output = original.renamed_output(edited);
            output.file_name().unwrap().to_string_lossy().into_owned()
        };
        let original = encode("OP1", Mode::Vbr, 18, 0)?;
        assert_eq!(
            renamed(&original, &encode("OP1", Mode::Vbr, 24, 1)?),
            "OP1-24-720p.webm"
        );
        assert_eq!(
            renamed(&original, &encode("OP2", Mode::Cq, 15, 0)?),
            "OP2-cq-15-5600.webm"
        );

        // Names from imported commands may leave out some suffixes.
        let mut imported = encode("OP1", Mode::Vbr, 18, 1)?;
        imported.output.set_file_name("OP1-18.webm");
        let edited = encode("OP1", Mode::Vbr, 21, 1)?;
        assert_eq!(renamed(&imported, &edited), "OP1-21.webm");
        imported.output.set_file_name("OP1.webm");
        assert_eq!(renamed(&imported, &edited), "OP1.webm");
        Ok(())
    }
}
