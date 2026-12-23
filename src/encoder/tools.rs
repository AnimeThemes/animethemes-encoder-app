use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};

use crate::model::{Media, Source};

#[derive(Clone)]
pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

/// FFmpeg version shipped with this version of the application.
pub fn pinned_version() -> String {
    let pin: serde_json::Value = serde_json::from_str(include_str!("../../ffmpeg.json")).expect("ffmpeg.json is valid");
    pin["version"].as_str().expect("ffmpeg.json has a version").to_owned()
}

impl Tools {
    /// Uses the bundled FFmpeg, then the one downloaded for development by
    /// `scripts/fetch-ffmpeg.ps1`, then the one in PATH.
    pub fn discover() -> Self {
        let exe = std::env::current_exe().unwrap_or_default();
        let cached = format!(".ffmpeg-cache/ffmpeg-{}/bin", pinned_version());
        let directory = exe
            .parent()
            .map(|parent| parent.join("ffmpeg").join("bin"))
            .into_iter()
            .chain(exe.ancestors().skip(1).map(|parent| parent.join(&cached)))
            .find(|directory| {
                ["ffmpeg", "ffprobe"].iter().all(|name| {
                    directory
                        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
                        .is_file()
                })
            })
            .unwrap_or_default();
        let binary = |name: &str| directory.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        Self {
            ffmpeg: binary("ffmpeg"),
            ffprobe: binary("ffprobe"),
        }
    }

    pub fn version(&self) -> Result<String> {
        let output = command(&self.ffmpeg)
            .arg("-version")
            .output()
            .context("FFmpeg is unavailable.")?;
        ensure!(output.status.success(), "FFmpeg failed to start.");
        let version = String::from_utf8_lossy(&output.stdout);
        let version = version
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(2))
            .context("Could not determine FFmpeg version.")?;
        let version = version.split("-full_build").next().unwrap_or(version);
        let pinned = pinned_version();
        if version.trim_start_matches('n') == pinned {
            Ok(format!("FFmpeg {version}"))
        } else {
            Ok(format!("Using FFmpeg {version} instead of {pinned}"))
        }
    }

    pub fn probe(&self, path: &Path) -> Result<Media> {
        let output = command(&self.ffprobe)
            .args([
                "-v",
                "error",
                "-print_format",
                "json",
                "-show_streams",
                "-show_format",
                "-show_chapters",
            ])
            .arg(path)
            .output()
            .context("Could not start FFprobe.")?;
        ensure!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        serde_json::from_slice(&output.stdout).context("Invalid media metadata.")
    }

    pub fn source(&self, path: PathBuf) -> Result<Source> {
        let media = self.probe(&path)?;
        Source::new(path, media)
    }
}

pub(super) fn command(path: &Path) -> Command {
    let mut command = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    command
}
