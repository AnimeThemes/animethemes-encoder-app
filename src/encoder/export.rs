use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

#[cfg(test)]
use anyhow::ensure;
use anyhow::{Context, Result};

use super::pipeline::{first_pass_args, measure_audio, second_pass_args};
use super::{Control, Tools};
use crate::model::Encode;

/// Exports ordinary FFmpeg command pairs with the current native job settings.
/// Loudness is measured again so edited sequences and audio filters are represented
/// in both the saved TXT and the native encoder.
#[cfg(test)]
pub fn export_commands(tools: &Tools, jobs: &[Encode], destination: &Path) -> Result<()> {
    ensure!(!jobs.is_empty(), "No encodes to export.");
    let directory = destination.parent().context("Missing command file directory.")?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;

    for job in jobs {
        let (encode, passlog) = command_paths(job)?;
        let audio = measure_audio(tools, job, &Control::default(), None, |_| {})?;
        let first = first_pass_args(&encode, &passlog);
        let second = second_pass_args(&encode, &passlog, &encode.output, &audio);

        writeln!(file, "{}", command_line(&first, "-y"))?;
        writeln!(file, "{}", command_line(&second, "-n"))?;
    }

    file.persist(destination).context("Could not save the command file.")?;
    Ok(())
}

fn same_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

pub fn output_command_path(job: &Encode) -> PathBuf {
    if let Some(path) = &job.renamed_commands {
        return path.clone();
    }
    let destination = job.output.with_extension("txt");
    // Preserve an imported batch or incomplete command file if its filename
    // happens to match an output. Every generated sidecar still has both passes.
    if let Some(original) = job.command_file.as_ref().filter(|path| same_path(path, &destination)) {
        if let Ok(contents) = std::fs::read_to_string(original) {
            let mut counts = [0; 2];
            for args in contents.lines().filter_map(|line| super::import::tokenize(line).ok()) {
                if let Some(pass) = args
                    .windows(2)
                    .find(|pair| pair[0] == "-pass")
                    .and_then(|pair| pair[1].parse::<usize>().ok())
                    .filter(|pass| (1..=2).contains(pass))
                {
                    counts[pass - 1] += 1;
                }
            }
            if counts != [1, 1] {
                return job.output.with_extension("commands.txt");
            }
        }
    }
    destination
}

pub fn prepare_commands(job: &Encode) -> Result<()> {
    let destination = output_command_path(job);
    if job
        .command_file
        .as_ref()
        .is_some_and(|path| same_path(path, &destination) && destination.is_file())
    {
        return Ok(());
    }
    write_initial_commands(job)
}

pub fn write_initial_commands(job: &Encode) -> Result<()> {
    let audio = super::pipeline::join_filter(&super::pipeline::audio_chain(job), super::process::LOUDNESS);
    write_output_commands(job, &audio)
}

pub(super) fn write_output_commands(job: &Encode, audio: &str) -> Result<()> {
    job.validate_video_range()?;
    let destination = output_command_path(job);
    let (encode, passlog) = command_paths(job)?;
    let mut file = tempfile::NamedTempFile::new_in(destination.parent().context("Missing output directory.")?)?;
    writeln!(file, "{}", command_line(&first_pass_args(&encode, &passlog), "-y"))?;
    writeln!(
        file,
        "{}",
        command_line(&second_pass_args(&encode, &passlog, &encode.output, audio), "-n")
    )?;
    file.persist(destination)?;
    Ok(())
}

fn command_paths(job: &Encode) -> Result<(Encode, PathBuf)> {
    let mut encode = job.clone();
    if job.clean_commands {
        encode.source.path = PathBuf::from(encode.source.path.file_name().context("Missing source filename.")?);
        encode.output = PathBuf::from(format!("{}.webm", job.base_name));
        return Ok((encode, PathBuf::from(&job.base_name)));
    }
    if !encode.source.path.is_absolute() {
        encode.source.path = std::env::current_dir()?.join(&encode.source.path);
    }
    if !encode.output.is_absolute() {
        encode.output = std::env::current_dir()?.join(&encode.output);
    }
    let passlog = encode.output.with_extension("");
    Ok((encode, passlog))
}

pub fn clear_output_commands(job: &Encode) -> Result<PathBuf> {
    let mut source = output_command_path(job);
    if !source.is_file() && job.renamed_commands.is_none() {
        let legacy = job.output.with_extension("webm.txt");
        if legacy.is_file() {
            source = legacy;
        }
    }
    let destination = job.output.with_file_name(format!("{}.txt", job.base_name));
    let rename = !same_path(&source, &destination);
    anyhow::ensure!(
        !rename || !destination.exists(),
        "A file already exists at {}.",
        destination.display()
    );
    let contents = std::fs::read_to_string(&source).context("Could not read the command file.")?;
    let mut file = tempfile::NamedTempFile::new_in(destination.parent().context("Missing command file directory.")?)?;
    let mut passes = [false; 2];
    for line in contents.lines() {
        let line = line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with('#') {
            writeln!(file, "{line}")?;
            continue;
        }
        let mut arguments = super::import::tokenize(line)?;
        let pass = arguments
            .windows(2)
            .find(|pair| pair[0] == "-pass")
            .and_then(|pair| pair[1].parse::<usize>().ok());
        let pass = pass
            .filter(|p| (1..=2).contains(p))
            .context("Expected a two-pass FFmpeg command.")?;
        anyhow::ensure!(!passes[pass - 1], "Expected one encode per command file.");
        passes[pass - 1] = true;
        let mut index = 1;
        while index + 1 < arguments.len() {
            match arguments[index].as_str() {
                "-i" => {
                    arguments[index + 1] = arguments[index + 1]
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or_default()
                        .to_owned();
                    index += 1;
                }
                "-passlogfile" => {
                    arguments[index + 1] = job.base_name.clone();
                    index += 1;
                }
                _ => {}
            }
            index += 1;
        }
        if pass == 2 {
            *arguments.last_mut().context("Missing output filename.")? = format!("{}.webm", job.base_name);
        }
        writeln!(
            file,
            "{}",
            arguments
                .iter()
                .map(|arg| quote_argument(arg))
                .collect::<Vec<_>>()
                .join(" ")
        )?;
    }
    anyhow::ensure!(passes == [true, true], "Expected both passes in the command file.");
    if rename {
        file.persist_noclobber(&destination)
            .with_context(|| format!("Could not rename the command file to {}.", destination.display()))?;
        if let Err(error) = std::fs::remove_file(&source) {
            std::fs::remove_file(&destination).with_context(|| {
                format!(
                    "Could not remove the original command file ({error}) or roll back {}.",
                    destination.display()
                )
            })?;
            return Err(error).context("Could not remove the original command file.");
        }
    } else {
        file.persist(&source)
            .context("Could not save the cleared command file.")?;
    }
    Ok(destination)
}

pub fn export_outputs(tools: &Tools, jobs: &[Encode]) -> Result<()> {
    for job in jobs {
        job.validate_video_range()
            .with_context(|| format!("Could not export {}", job.output.display()))?;
    }
    for job in jobs {
        let audio = measure_audio(tools, job, &Control::default(), None, |_| {})?;
        write_output_commands(job, &audio)?;
    }
    Ok(())
}

fn command_line(arguments: &[OsString], overwrite: &str) -> String {
    let arguments = arguments
        .iter()
        .map(|arg| quote_argument(&arg.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(" ");
    format!("ffmpeg -hide_banner -nostdin {overwrite} {arguments}")
}

fn quote_argument(value: &str) -> String {
    if !value.is_empty() && !value.chars().any(|c| c.is_whitespace() || "\"&|<>()^".contains(c)) {
        return value.to_owned();
    }

    let mut quoted = String::from("\"");
    let mut slashes = 0;
    for character in value.chars() {
        if character == '\\' {
            slashes += 1;
            continue;
        }
        if character == '"' {
            quoted.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
        } else {
            quoted.extend(std::iter::repeat_n('\\', slashes));
        }
        slashes = 0;
        quoted.push(character);
    }
    quoted.extend(std::iter::repeat_n('\\', slashes * 2));
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoder::import::tokenize;

    #[test]
    fn exported_arguments_round_trip() -> Result<()> {
        let arguments = [
            r"C:\Anime Files\source.mkv",
            r#"volume=enable='between(t,0,1)':volume=0"#,
            r#"drawtext=text="hello world""#,
            r"C:\Folder With Spaces\",
        ];
        let command = arguments
            .iter()
            .map(|arg| quote_argument(arg))
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(tokenize(&command)?, arguments);
        Ok(())
    }
}
