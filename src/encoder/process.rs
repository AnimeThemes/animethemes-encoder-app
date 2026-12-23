use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::process::Stdio;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use super::suspension::Suspension;
use super::tools::command;
use super::{Control, Tools};

pub(super) const LOUDNESS: &str = "loudnorm=I=-16:LRA=20:TP=-1:dual_mono=true:linear=true";
pub(super) const NULL: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub fraction: f64,
    pub seconds: f64,
    pub fps: String,
    pub bitrate: String,
    pub size: u64,
    pub speed: String,
    pub stage: String,
}

#[derive(Debug)]
pub enum Event {
    Progress(u64, Progress),
    Paused(u64, bool),
    PauseFailed(u64, String),
    Finished(u64, Result<(), String>),
}

pub(super) fn run(
    tools: &Tools,
    arguments: Vec<OsString>,
    control: &Control,
    events: Option<(u64, &Sender<Event>)>,
    progress: impl Fn(Progress) + Send + 'static,
) -> Result<String> {
    control.checkpoint(events)?;
    let mut child = command(&tools.ffmpeg)
        .args(["-hide_banner", "-nostdin", "-nostats", "-progress", "pipe:1", "-y"])
        .args(arguments)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Could not run FFmpeg.")?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let reader = thread::spawn(move || {
        let mut metrics = Progress::default();
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key {
                "out_time_us" => metrics.seconds = value.parse::<f64>().unwrap_or(0.0) / 1e6,
                "fps" => metrics.fps = value.to_owned(),
                "bitrate" => metrics.bitrate = value.trim().to_owned(),
                "total_size" => metrics.size = value.parse().unwrap_or(0),
                "speed" => metrics.speed = value.trim().to_owned(),
                "progress" => progress(metrics.clone()),
                _ => {}
            }
        }
    });
    let error_reader = thread::spawn(move || {
        let mut lines = std::collections::VecDeque::new();
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if lines.len() == 120 {
                lines.pop_front();
            }
            lines.push_back(line);
        }
        lines.into_iter().collect::<Vec<_>>().join("\n")
    });
    let mut suspension = None;
    let status = loop {
        if control.cancelled() {
            let _ = child.kill();
            break child.wait();
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {
                if control.pause_requested() && suspension.is_none() {
                    match Suspension::new(&child) {
                        Ok(paused) => {
                            suspension = Some(paused);
                            control.acknowledge(true, events);
                        }
                        Err(error) => {
                            control.request_pause(false);
                            if let Some((id, tx)) = events {
                                let _ = tx.send(Event::PauseFailed(id, format!("{error:#}")));
                            }
                        }
                    }
                } else if !control.pause_requested() && suspension.is_some() {
                    let mut paused = suspension.take().unwrap();
                    if let Err(error) = paused.resume(&child) {
                        let _ = child.kill();
                        let _ = child.wait();
                        let _ = reader.join();
                        let _ = error_reader.join();
                        return Err(error);
                    }
                    control.acknowledge(false, events);
                }
                thread::sleep(Duration::from_millis(50));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(err);
            }
        }
    };
    let _ = reader.join();
    let stderr = error_reader.join().unwrap_or_default();
    ensure!(!control.cancelled(), "Stopped.");
    ensure!(status?.success(), "FFmpeg failed.\n{stderr}");
    control.checkpoint(events)?;
    Ok(stderr)
}

pub(super) fn loudness_json(log: &str) -> Result<Value> {
    let start = log.rfind('{').context("Audio measurements were not found.")?;
    let end = log.rfind('}').context("Incomplete audio measurements.")?;
    ensure!(start < end, "Invalid audio measurements.");
    Ok(serde_json::from_str(&log[start..=end])?)
}

pub(super) fn report(
    id: u64,
    tx: &Sender<Event>,
    stage: &str,
    start: f64,
    weight: f64,
    duration: f64,
) -> impl Fn(Progress) + Send + 'static {
    let tx = tx.clone();
    let stage = stage.to_owned();
    let _ = tx.send(Event::Progress(
        id,
        Progress {
            fraction: start,
            stage: stage.clone(),
            ..Default::default()
        },
    ));
    move |mut p| {
        p.stage = stage.clone();
        p.fraction = start + weight * (p.seconds / duration).clamp(0.0, 1.0);
        let _ = tx.send(Event::Progress(id, p));
    }
}
