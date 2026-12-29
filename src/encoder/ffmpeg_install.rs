use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use tempfile::TempDir;

use super::Tools;
use super::tools::{FfmpegPin, app_root, ffmpeg_pin};
use crate::download::{curl, sha256, system_command};

const FILES: [&str; 4] = ["LICENSE", "README.txt", "bin/ffprobe.exe", "bin/ffmpeg.exe"];

pub fn download_supported() -> bool {
    cfg!(all(windows, target_arch = "x86_64"))
}

pub fn recommended_version() -> String {
    ffmpeg_pin().version
}

pub struct PreparedFfmpeg {
    root: PathBuf,
    stage: TempDir,
}

pub fn download_ffmpeg() -> Result<PreparedFfmpeg> {
    ensure!(
        download_supported(),
        "Install FFmpeg and FFprobe on PATH for this platform."
    );
    let pin = ffmpeg_pin();
    let root = app_root()?;
    let stage = tempfile::Builder::new()
        .prefix(".ffmpeg-install-")
        .tempdir_in(&root)
        .with_context(|| format!("Could not write to the app directory {}.", root.display()))?;
    let archive = stage.path().join("ffmpeg.7z");
    let output = curl()
        .args(["--max-time", "900", "--output"])
        .arg(&archive)
        .arg(&pin.url)
        .output()
        .context("Could not start the FFmpeg download.")?;
    ensure!(
        output.status.success(),
        "FFmpeg download failed. {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let prepared = prepare_archive(root, stage, &archive, &pin)?;
    fs::remove_file(archive)?;
    Ok(prepared)
}

fn prepare_archive(root: PathBuf, stage: TempDir, archive: &Path, pin: &FfmpegPin) -> Result<PreparedFfmpeg> {
    ensure!(
        sha256(archive)?.eq_ignore_ascii_case(&pin.sha256),
        "FFmpeg archive checksum mismatch."
    );
    let unpacked = stage.path().join("ffmpeg");
    fs::create_dir(&unpacked)?;
    let archive_root = format!("ffmpeg-{}-full_build", pin.version);
    let output = system_command("tar.exe")
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(&unpacked)
        .arg("--strip-components=1")
        .args(FILES.map(|file| format!("{archive_root}/{file}")))
        .output()
        .context("Could not start the Windows archive extractor.")?;
    ensure!(
        output.status.success(),
        "Could not extract FFmpeg. {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let version = Tools::in_directory(&unpacked.join("bin")).version()?;
    ensure!(
        version.matches_pin,
        "The downloaded FFmpeg and FFprobe versions do not match."
    );
    let prepared = PreparedFfmpeg { root, stage };
    prepared.prepare_files()?;
    Ok(prepared)
}

impl PreparedFfmpeg {
    fn prepare_files(&self) -> Result<()> {
        let ready = self.stage.path().join("ready");
        fs::create_dir_all(ready.join("bin"))?;
        for file in FILES {
            let destination = ready.join(file);
            if !destination.is_file() {
                // The Windows loader or antivirus can retain handles on executables
                // we ran during version verification. Publish fresh, unopened copies.
                let mut copy = tempfile::NamedTempFile::new_in(destination.parent().unwrap())?;
                std::io::copy(
                    &mut fs::File::open(self.stage.path().join("ffmpeg").join(file))?,
                    copy.as_file_mut(),
                )?;
                copy.persist(&destination)?;
            }
        }
        Ok(())
    }

    pub fn install(&self) -> Result<Tools> {
        let destination = self.root.join("ffmpeg");
        for directory in [&destination, &destination.join("bin")] {
            match fs::symlink_metadata(directory) {
                Ok(metadata) => ensure!(
                    metadata.file_type().is_dir(),
                    "Expected a directory at {}.",
                    directory.display()
                ),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    fs::create_dir(directory).with_context(|| format!("Could not create {}.", directory.display()))?
                }
                Err(error) => return Err(error).with_context(|| format!("Could not inspect {}.", directory.display())),
            }
        }
        self.prepare_files()?;
        let backup = tempfile::Builder::new()
            .prefix(".ffmpeg-backup-")
            .tempdir_in(&self.root)?;
        fs::create_dir(backup.path().join("bin"))?;
        for file in FILES {
            let target = destination.join(file);
            match fs::symlink_metadata(&target) {
                Ok(metadata) => {
                    ensure!(
                        metadata.file_type().is_file(),
                        "Expected a file at {}.",
                        target.display()
                    );
                    let previous = backup.path().join(file);
                    if fs::hard_link(&target, &previous).is_err() {
                        fs::copy(&target, &previous)
                            .with_context(|| format!("Could not back up {}.", target.display()))?;
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error).with_context(|| format!("Could not inspect {}.", target.display())),
            }
        }

        for (index, file) in FILES.iter().enumerate() {
            let target = destination.join(file);
            if let Err(error) = move_file(&self.stage.path().join("ready").join(file), &target) {
                let mut rollback_error = None;
                for installed in FILES[..index].iter().rev() {
                    let previous = backup.path().join(installed);
                    let installed = destination.join(installed);
                    let restored = if previous.is_file() {
                        move_file(&previous, &installed)
                    } else {
                        fs::remove_file(&installed)
                    };
                    if let Err(error) = restored {
                        rollback_error = Some(error);
                    }
                }
                if let Some(rollback) = rollback_error {
                    let recovery = backup.keep();
                    bail!(
                        "Could not install {} ({error}) or restore the previous files ({rollback}). Backups are in {}.",
                        target.display(),
                        recovery.display()
                    );
                }
                return Err(error).with_context(|| format!("Could not install {}.", target.display()));
            }
        }
        Ok(Tools::in_directory(&destination.join("bin")))
    }
}

fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    for _ in 0..3 {
        match fs::rename(from, to) {
            Err(error) if cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 33)) => {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            result => return result,
        }
    }
    fs::rename(from, to)
}

#[cfg(all(test, windows, target_arch = "x86_64"))]
mod tests {
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;

    #[test]
    #[ignore = "requires the pinned FFmpeg archive"]
    fn installs_verified_tools_in_the_selected_app_folder() -> Result<()> {
        let archive = PathBuf::from(
            std::env::var_os("ANIMETHEMES_TEST_FFMPEG_ARCHIVE")
                .context("Set ANIMETHEMES_TEST_FFMPEG_ARCHIVE to the pinned archive.")?,
        );
        let root = match std::env::var_os("ANIMETHEMES_TEST_APP_DIR") {
            Some(path) => tempfile::tempdir_in(path)?,
            None => tempfile::tempdir()?,
        };
        fs::create_dir_all(root.path().join("ffmpeg/bin"))?;
        fs::write(root.path().join("ffmpeg/previous-version.txt"), "old")?;
        let ffmpeg = root.path().join("ffmpeg/bin/ffmpeg.exe");
        let ffprobe = root.path().join("ffmpeg/bin/ffprobe.exe");
        fs::write(&ffmpeg, "old ffmpeg")?;
        fs::write(&ffprobe, "old ffprobe")?;
        let prepared = prepare_archive(
            root.path().to_owned(),
            tempfile::tempdir_in(root.path())?,
            &archive,
            &ffmpeg_pin(),
        )?;
        assert!(root.path().join("ffmpeg/previous-version.txt").exists());

        let lock = fs::OpenOptions::new().read(true).share_mode(1).open(&ffmpeg)?;
        assert!(prepared.install().is_err());
        assert_eq!(fs::read_to_string(&ffprobe)?, "old ffprobe");
        drop(lock);

        let installed = prepared.install()?;
        assert_eq!(installed.ffmpeg, ffmpeg);
        assert_eq!(installed.ffprobe, ffprobe);
        assert!(installed.version()?.matches_pin);
        assert!(root.path().join("ffmpeg/LICENSE").is_file());
        assert!(root.path().join("ffmpeg/previous-version.txt").exists());
        Ok(())
    }
}
