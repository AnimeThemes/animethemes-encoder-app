use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::process::Command;

use anyhow::Result;
use sha2::{Digest, Sha256};

pub fn system_command(program: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let path = std::env::var_os("SystemRoot")
            .map(|root| std::path::PathBuf::from(root).join("System32").join(program))
            .filter(|path| path.is_file());
        let mut command = Command::new(path.as_deref().unwrap_or_else(|| Path::new(program)));
        command.creation_flags(0x08000000);
        command
    }
    #[cfg(not(windows))]
    Command::new(program)
}

pub fn curl() -> Command {
    let mut cmd = system_command(if cfg!(windows) { "curl.exe" } else { "curl" });
    cmd.args([
        "--disable",
        "--fail",
        "--location",
        "--silent",
        "--show-error",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        "15",
        "--user-agent",
        "AnimeThemes-Encoder",
    ]);
    cmd
}

pub fn sha256(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut block = [0u8; 65536];
    loop {
        let count = file.read(&mut block)?;
        if count == 0 {
            break;
        }
        hasher.update(&block[..count]);
    }
    Ok(hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}
