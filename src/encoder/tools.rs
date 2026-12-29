use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};

use crate::model::{Media, Source};

#[derive(Clone)]
pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

pub struct ToolVersion {
    pub version: String,
    pub matches_pin: bool,
    pub app_local: bool,
}

#[derive(serde::Deserialize)]
pub(super) struct FfmpegPin {
    pub version: String,
    pub url: String,
    pub sha256: String,
}

pub(super) fn ffmpeg_pin() -> FfmpegPin {
    serde_json::from_str(include_str!("../../ffmpeg.json")).expect("ffmpeg.json is valid")
}

pub(super) fn app_root() -> Result<PathBuf> {
    Ok(std::env::current_exe()?
        .parent()
        .context("Invalid app directory.")?
        .to_owned())
}

impl Tools {
    /// Prefer the app-local installation, then the development cache in debug builds, then PATH.
    pub fn discover() -> Self {
        let exe = std::env::current_exe().unwrap_or_default();
        let cached = format!(".ffmpeg-cache/ffmpeg-{}/bin", ffmpeg_pin().version);
        let directory = exe
            .parent()
            .map(|parent| parent.join("ffmpeg").join("bin"))
            .into_iter()
            .chain(
                exe.ancestors()
                    .skip(1)
                    .filter(|_| cfg!(debug_assertions))
                    .map(|parent| parent.join(&cached)),
            )
            .find(|directory| {
                ["ffmpeg", "ffprobe"].iter().all(|name| {
                    directory
                        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
                        .is_file()
                })
            })
            .unwrap_or_default();
        Self::in_directory(&directory)
    }

    pub(super) fn in_directory(directory: &Path) -> Self {
        let binary = |name: &str| directory.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        Self {
            ffmpeg: binary("ffmpeg"),
            ffprobe: binary("ffprobe"),
        }
    }

    pub fn version(&self) -> Result<ToolVersion> {
        let version = binary_version(&self.ffmpeg, "FFmpeg")?;
        let probe = binary_version(&self.ffprobe, "FFprobe")?;
        let pinned = ffmpeg_pin().version;
        Ok(ToolVersion {
            matches_pin: version.trim_start_matches('n') == pinned && probe.trim_start_matches('n') == pinned,
            app_local: app_root().is_ok_and(|root| self.ffmpeg == Self::in_directory(&root.join("ffmpeg/bin")).ffmpeg),
            version,
        })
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

fn binary_version(path: &Path, name: &str) -> Result<String> {
    let output = command(path)
        .arg("-version")
        .output()
        .with_context(|| format!("{name} is unavailable."))?;
    ensure!(output.status.success(), "{name} failed to start.");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let version = stdout
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(2))
        .with_context(|| format!("Could not determine {name} version."))?;
    Ok(version.split("-full_build").next().unwrap_or(version).to_owned())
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
