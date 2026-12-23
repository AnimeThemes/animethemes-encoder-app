use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};

const DEFAULT_REPOSITORY: &str = "AnimeThemes/animethemes-encoder-app";

#[derive(Clone, Deserialize)]
pub struct ReleaseAsset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<ReleaseAsset>,
}

#[derive(Clone)]
pub struct Update {
    pub version: String,
    asset: ReleaseAsset,
}

pub struct PreparedUpdate {
    pub stage: PathBuf,
    pub package: PathBuf,
    pub root: PathBuf,
}

fn command(program: &str) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
}

fn curl() -> Command {
    let mut cmd = command(if cfg!(windows) { "curl.exe" } else { "curl" });
    cmd.args([
        "--fail",
        "--location",
        "--silent",
        "--show-error",
        "--proto",
        "=https",
        "--connect-timeout",
        "15",
        "--user-agent",
        "AnimeThemes-Encoder",
    ]);
    cmd
}

fn asset_name() -> String {
    let platform = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
    format!("AnimeThemes-Encoder-{platform}-{arch}.zip")
}

pub fn check() -> Result<Option<Update>> {
    let repo = option_env!("GITHUB_REPOSITORY").unwrap_or(DEFAULT_REPOSITORY);
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let output = curl()
        .args(["--max-time", "30", &url])
        .output()
        .context("Could not contact GitHub.")?;
    ensure!(
        output.status.success(),
        "Could not check releases for {repo}. {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let release: Release = serde_json::from_slice(&output.stdout)?;
    let version = release.tag_name.trim_start_matches('v');
    if Version::parse(version)? <= Version::parse(env!("CARGO_PKG_VERSION"))? {
        return Ok(None);
    }
    let asset = release
        .assets
        .into_iter()
        .find(|asset| asset.name == asset_name())
        .context("No package for this platform in the release.")?;
    ensure!(
        asset
            .browser_download_url
            .starts_with(&format!("https://github.com/{repo}/releases/download/")),
        "Invalid release download URL."
    );
    ensure!(
        asset.digest.as_deref().is_some_and(|s| s.starts_with("sha256:")),
        "The release has no SHA-256 digest."
    );
    Ok(Some(Update {
        version: version.to_owned(),
        asset,
    }))
}

pub fn prepare(update: Update) -> Result<PreparedUpdate> {
    let executable = std::env::current_exe()?;
    let root = executable.parent().context("Invalid app directory.")?.to_owned();
    ensure!(
        root.join("ffmpeg").join("bin").is_dir(),
        "Updates require a portable release package."
    );
    let stage = tempfile::Builder::new()
        .prefix(".animethemes-update-")
        .tempdir_in(root.parent().context("Missing application parent.")?)?;
    let archive = stage.path().join("update.zip");
    let status = curl()
        .args(["--max-time", "600", "--output"])
        .arg(&archive)
        .arg(&update.asset.browser_download_url)
        .status()?;
    ensure!(status.success(), "Update download failed.");
    let mut file = fs::File::open(&archive)?;
    let mut hasher = Sha256::new();
    let mut block = [0u8; 65536];
    loop {
        let count = file.read(&mut block)?;
        if count == 0 {
            break;
        }
        hasher.update(&block[..count]);
    }
    let digest = format!(
        "sha256:{}",
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    ensure!(
        update.asset.digest.as_deref() == Some(&digest),
        "Update checksum mismatch."
    );
    let tar = if cfg!(windows) { "tar.exe" } else { "tar" };
    let listing = command(tar).arg("-tf").arg(&archive).output()?;
    ensure!(listing.status.success(), "Invalid update ZIP.");
    for line in String::from_utf8_lossy(&listing.stdout).lines() {
        ensure!(
            !line.contains('\\')
                && Path::new(line)
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_))),
            "Unsafe archive entry."
        );
    }
    let unpacked = stage.path().join("unpacked");
    fs::create_dir(&unpacked)?;
    ensure!(
        command(tar)
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(&unpacked)
            .status()?
            .success(),
        "Update extraction failed."
    );
    let binary = format!("animethemes-encoder{}", std::env::consts::EXE_SUFFIX);
    let package = fs::read_dir(&unpacked)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.join(&binary).is_file())
        .context("Missing updated application.")?;
    for name in ["ffmpeg", "ffprobe"] {
        ensure!(
            package
                .join("ffmpeg/bin")
                .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
                .is_file(),
            "Missing bundled FFmpeg tools."
        );
    }
    Ok(PreparedUpdate {
        stage: stage.keep(),
        package,
        root,
    })
}

pub fn install(update: PreparedUpdate) -> Result<()> {
    #[cfg(windows)]
    {
        let script = update.stage.join("apply.ps1");
        fs::write(&script, include_str!("../scripts/apply-update.ps1"))?;
        command("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(script)
            .arg("-Root")
            .arg(update.root)
            .arg("-Package")
            .arg(update.package)
            .arg("-AppPid")
            .arg(std::process::id().to_string())
            .spawn()?;
    }
    #[cfg(unix)]
    {
        let script = update.stage.join("apply.sh");
        fs::write(&script, include_str!("../scripts/apply-update.sh"))?;
        command("sh")
            .arg(script)
            .arg(update.root)
            .arg(update.package)
            .arg(std::process::id().to_string())
            .spawn()?;
    }
    Ok(())
}
