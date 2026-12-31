use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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
        let mut source = Source::new(path, media)?;
        let missing: Vec<_> = source
            .media
            .videos()
            .map(|stream| stream.index)
            .filter(|index| source.media.video_end(*index).is_none())
            .collect();
        if !missing.is_empty() {
            let origin = source.media.start_time();
            let mut ends = HashMap::new();
            if let Some(duration) = source.media.duration().filter(|duration| *duration > 30.) {
                ends = self.video_packet_ends(&source.path, origin, Some(origin + duration - 30.))?;
            }
            if missing.iter().any(|index| !ends.contains_key(index)) {
                ends = self.video_packet_ends(&source.path, origin, None)?;
            }
            for stream in &mut source.media.streams {
                if missing.contains(&stream.index) {
                    stream.packet_end = ends.get(&stream.index).copied();
                }
            }
        }
        Ok(source)
    }

    fn video_packet_ends(&self, path: &Path, origin: f64, tail: Option<f64>) -> Result<HashMap<u32, f64>> {
        let mut probe = command(&self.ffprobe);
        probe.args([
            "-v",
            "error",
            "-select_streams",
            "v",
            "-show_packets",
            "-show_entries",
            "packet=stream_index,pts_time,dts_time,duration_time",
            "-of",
            "compact=p=0",
        ]);
        if let Some(tail) = tail {
            probe.args(["-read_intervals", &format!("{tail:.6}%")]);
        }
        let mut probe = probe
            .arg(path)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("Could not start FFprobe to find the end of the video.")?;
        let mut ends = HashMap::<u32, f64>::new();
        for line in BufReader::new(probe.stdout.take().unwrap())
            .lines()
            .map_while(Result::ok)
        {
            let mut index = None;
            let mut pts = None;
            let mut dts = None;
            let mut duration = None;
            for field in line.split('|') {
                if let Some((key, value)) = field.split_once('=') {
                    match key {
                        "stream_index" => index = value.parse::<u32>().ok(),
                        "pts_time" => pts = value.parse::<f64>().ok(),
                        "dts_time" => dts = value.parse::<f64>().ok(),
                        "duration_time" => duration = value.parse::<f64>().ok(),
                        _ => {}
                    }
                }
            }
            if let (Some(index), Some(time)) = (index, pts.or(dts)) {
                let end = time + duration.unwrap_or(0.).max(0.) - origin;
                if end.is_finite() && end > 0. {
                    let latest = ends.entry(index).or_default();
                    *latest = latest.max(end);
                }
            }
        }
        if !probe.wait()?.success() {
            ensure!(
                tail.is_some(),
                "FFprobe could not read the video packets in {}.",
                path.display()
            );
            ends.clear();
        }
        Ok(ends)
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
