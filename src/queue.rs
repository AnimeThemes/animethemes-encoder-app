use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread;

use anyhow::{Context, Result, ensure};

use crate::encoder::{self, Control, Event, Progress, Tools};
use crate::model::Encode;
use crate::notifications::{NotificationKind, Preferences};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Available,
    Queued,
    Running,
    Pausing,
    Paused,
    Resuming,
    Stopping,
    Editing,
    Done,
    Failed,
    Stopped,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Available => "Available",
            Self::Queued => "Queued",
            Self::Running => "Encoding",
            Self::Pausing => "Pausing",
            Self::Paused => "Paused",
            Self::Resuming => "Resuming",
            Self::Stopping => "Stopping",
            Self::Editing => "Editing",
            Self::Done => "Completed",
            Self::Failed => "Failed",
            Self::Stopped => "Stopped",
        }
    }

    pub fn active(self) -> bool {
        matches!(
            self,
            Self::Running | Self::Pausing | Self::Paused | Self::Resuming | Self::Stopping
        )
    }

    pub fn finished(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Stopped)
    }

    pub fn editable(self) -> bool {
        matches!(self, Self::Available | Self::Queued | Self::Failed | Self::Stopped)
    }
}

pub struct Job {
    pub id: u64,
    pub encode: Encode,
    pub status: Status,
    pub progress: Progress,
    pub error: Option<String>,
    /// Where the finished WebM is after its suffixes were cleared.
    renamed: Option<PathBuf>,
}

impl Job {
    /// Current location of the WebM.
    pub fn output(&self) -> &Path {
        self.renamed.as_deref().unwrap_or(&self.encode.output)
    }

    fn clear_name(&self) -> PathBuf {
        self.encode
            .output
            .with_file_name(format!("{}.webm", self.encode.base_name))
    }

    /// Whether the finished WebM still has the encode settings in its name.
    pub fn has_suffix(&self) -> bool {
        self.status == Status::Done && self.output() != self.clear_name()
    }
}

struct Worker {
    control: Arc<Control>,
    handle: thread::JoinHandle<()>,
}

pub struct Queue {
    pub notifications: Preferences,
    pub jobs: Vec<Job>,
    pub parallel: usize,
    pub paused: bool,
    next_id: u64,
    tools: Tools,
    workers: HashMap<u64, Worker>,
    sender: mpsc::Sender<Event>,
    receiver: mpsc::Receiver<Event>,
}

impl Queue {
    pub fn new(tools: Tools) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            notifications: Preferences::load(),
            jobs: Vec::new(),
            parallel: 1,
            paused: true,
            next_id: 1,
            tools,
            workers: HashMap::new(),
            sender,
            receiver,
        }
    }

    pub fn set_tools(&mut self, tools: Tools) {
        self.tools = tools;
    }

    pub fn add(&mut self, encodes: Vec<Encode>, queued: bool) -> Result<usize> {
        let mut outputs: HashSet<_> = self
            .jobs
            .iter()
            .filter(|job| job.status != Status::Done)
            .map(|job| output_key(&job.encode.output))
            .collect();

        for encode in &encodes {
            self.check_renamed_commands(encode, None)?;
            if queued || encode.command_file.is_none() {
                encode.validate_video_range()?;
            }
            ensure!(
                !encode.output.exists() || (!queued && encode.command_file.is_some()),
                "A file already exists at {}.",
                encode.output.display()
            );
            ensure!(
                outputs.insert(output_key(&encode.output)) || (!queued && encode.command_file.is_some()),
                "An encode for {} is already in the queue.",
                encode.output.display()
            );
        }

        for encode in &encodes {
            if encode.validate_video_range().is_ok() {
                encoder::prepare_commands(encode)?;
            }
        }
        let count = encodes.len();
        for encode in encodes {
            let error = encode.validate_video_range().err().map(|error| format!("{error:#}"));
            self.jobs.push(Job {
                id: self.next_id,
                encode,
                status: if queued { Status::Queued } else { Status::Available },
                progress: Progress::default(),
                error,
                renamed: None,
            });
            self.next_id += 1;
        }
        Ok(count)
    }

    pub fn enqueue(&mut self, id: u64) -> Result<()> {
        let index = self
            .jobs
            .iter()
            .position(|job| job.id == id && matches!(job.status, Status::Available | Status::Stopped | Status::Failed))
            .ok_or_else(|| anyhow::anyhow!("This encode is not available to queue."))?;
        self.jobs[index].encode.validate_video_range()?;
        let output = &self.jobs[index].encode.output;
        ensure!(
            !output.exists(),
            "The output file already exists. Edit the filename before queueing."
        );
        let key = output_key(output);
        ensure!(
            !self.jobs.iter().any(|job| job.id != id
                && (job.status == Status::Queued || job.status.active())
                && output_key(&job.encode.output) == key),
            "Another queued encode targets {}. Edit its filename before queueing.",
            output.display()
        );

        let job = &mut self.jobs[index];
        job.status = Status::Queued;
        job.progress = Progress::default();
        job.error = None;
        Ok(())
    }

    pub fn clear_commands(&mut self, id: u64) -> Result<PathBuf> {
        let index = self
            .jobs
            .iter()
            .position(|job| job.id == id)
            .ok_or_else(|| anyhow::anyhow!("Encode not found."))?;
        let key = output_key(&self.jobs[index].encode.output);
        ensure!(
            !self
                .jobs
                .iter()
                .any(|job| job.status.active() && output_key(&job.encode.output) == key),
            "Wait for this encode to stop before clearing its TXT."
        );
        let encode = &self.jobs[index].encode;
        let destination = encode.output.with_file_name(format!("{}.txt", encode.base_name));
        let destination_key = output_key(&destination);
        let source_key = output_key(&encoder::output_command_path(encode));
        ensure!(
            !self.jobs.iter().filter(|job| job.id != id).any(|job| {
                let key = output_key(&encoder::output_command_path(&job.encode));
                key == destination_key || key == source_key
            }),
            "Another encode uses one of these command files."
        );
        let job = &mut self.jobs[index];
        let path = encoder::clear_output_commands(&job.encode)?;
        job.encode.clean_commands = true;
        job.encode.renamed_commands = Some(path.clone());
        Ok(path)
    }

    fn check_renamed_commands(&self, encode: &Encode, edit: Option<u64>) -> Result<()> {
        let destination = encoder::output_command_path(encode);
        let key = output_key(&destination);
        ensure!(
            !self.jobs.iter().filter(|job| Some(job.id) != edit).any(|job| {
                job.encode
                    .renamed_commands
                    .as_ref()
                    .is_some_and(|path| output_key(path) == key)
            }),
            "Another encode uses {}.",
            destination.display()
        );
        Ok(())
    }

    /// Removes the encode settings from the filename of a finished WebM.
    pub fn clear_output_name(&mut self, id: u64) -> Result<PathBuf> {
        let job = self
            .jobs
            .iter_mut()
            .find(|job| job.id == id && job.has_suffix())
            .ok_or_else(|| anyhow::anyhow!("This encode has no suffix to clear."))?;
        let destination = job.clear_name();
        ensure!(
            !destination.exists(),
            "A file already exists at {}.",
            destination.display()
        );
        std::fs::rename(job.output(), &destination).context("Could not rename the WebM.")?;
        job.renamed = Some(destination.clone());
        Ok(destination)
    }

    pub fn enqueue_all(&mut self) -> Vec<String> {
        let ids: Vec<_> = self
            .jobs
            .iter()
            .filter(|job| job.status == Status::Available)
            .map(|job| job.id)
            .collect();
        let mut errors = Vec::new();
        for id in ids {
            if let Err(error) = self.enqueue(id) {
                errors.push(format!("{error:#}"));
            }
        }
        errors
    }

    pub fn stop(&mut self, id: u64) {
        if let Some(job) = self.jobs.iter_mut().find(|j| j.id == id) {
            match job.status {
                Status::Running | Status::Pausing | Status::Paused | Status::Resuming => {
                    job.status = Status::Stopping;
                    if let Some(worker) = self.workers.get(&id) {
                        worker.control.cancel();
                    }
                }
                Status::Queued => job.status = Status::Available,
                _ => {}
            }
        }
    }

    pub fn toggle_pause(&mut self, id: u64) {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else {
            return;
        };
        let Some(worker) = self.workers.get(&id) else {
            return;
        };

        match job.status {
            Status::Running => {
                job.status = Status::Pausing;
                worker.control.request_pause(true);
            }
            Status::Paused => {
                job.status = Status::Resuming;
                worker.control.request_pause(false);
            }
            _ => {}
        }
    }

    pub fn stop_all(&mut self) {
        self.paused = true;
        let ids: Vec<_> = self
            .jobs
            .iter()
            .filter(|j| j.status.active() && j.status != Status::Stopping)
            .map(|j| j.id)
            .collect();
        for id in ids {
            self.stop(id);
        }
    }

    pub fn remove(&mut self, id: u64) {
        self.jobs
            .retain(|job| job.id != id || job.status.active() || job.status == Status::Editing);
    }

    pub fn clear_finished(&mut self) {
        self.jobs.retain(|job| !job.status.finished());
    }

    pub fn move_up(&mut self, id: u64) {
        let Some(index) = self.jobs.iter().position(|j| j.id == id && j.status == Status::Queued) else {
            return;
        };
        if let Some(previous) = self.jobs[..index].iter().rposition(|j| j.status == Status::Queued) {
            self.jobs.swap(index, previous);
        }
    }

    pub fn count(&self, status: Status) -> usize {
        self.jobs.iter().filter(|job| job.status == status).count()
    }

    pub fn active(&self) -> usize {
        self.workers.len()
    }

    pub fn begin_edit(&mut self, id: u64) -> Result<(Encode, Status)> {
        let job = self
            .jobs
            .iter_mut()
            .find(|j| j.id == id && j.status.editable())
            .ok_or_else(|| anyhow::anyhow!("Only pending or interrupted encodes can be edited."))?;
        let status = job.status;
        job.status = Status::Editing;
        Ok((job.encode.clone(), status))
    }

    pub fn cancel_edit(&mut self, id: u64, status: Status) {
        if let Some(job) = self.jobs.iter_mut().find(|j| j.id == id && j.status == Status::Editing) {
            job.status = status;
        }
    }

    pub fn finish_edit(&mut self, id: u64, encodes: Vec<Encode>, previous: Status) -> Result<usize> {
        let index = self
            .jobs
            .iter()
            .position(|j| j.id == id && j.status == Status::Editing)
            .ok_or_else(|| anyhow::anyhow!("The job is no longer being edited."))?;
        ensure!(!encodes.is_empty(), "No encodes were generated.");
        let mut outputs: HashSet<_> = self
            .jobs
            .iter()
            .filter(|j| j.id != id && j.status != Status::Done)
            .map(|j| output_key(&j.encode.output))
            .collect();
        for encode in &encodes {
            self.check_renamed_commands(encode, Some(id))?;
            ensure!(
                !encode.output.exists() || (previous != Status::Queued && encode.command_file.is_some()),
                "A file already exists at {}.",
                encode.output.display()
            );
            ensure!(
                outputs.insert(output_key(&encode.output))
                    || (previous != Status::Queued && encode.command_file.is_some()),
                "An encode for {} is already in the queue.",
                encode.output.display()
            );
        }

        for encode in &encodes {
            encoder::write_initial_commands(encode)?;
        }
        self.remove_old_commands(index, &encodes);
        let status = if previous == Status::Queued {
            Status::Queued
        } else {
            Status::Available
        };
        let mut jobs = Vec::with_capacity(encodes.len());
        for (position, encode) in encodes.into_iter().enumerate() {
            let id = if position == 0 {
                id
            } else {
                let id = self.next_id;
                self.next_id += 1;
                id
            };
            jobs.push(Job {
                id,
                encode,
                status,
                progress: Progress::default(),
                error: None,
                renamed: None,
            });
        }
        let count = jobs.len();
        self.jobs.splice(index..=index, jobs);
        Ok(count)
    }

    /// Removes the generated TXT of an edited job when its filename changed.
    fn remove_old_commands(&self, index: usize, encodes: &[Encode]) {
        let old = &self.jobs[index].encode;
        // An imported TXT belongs to the user.
        if old.command_file.is_some() || old.output.exists() {
            return;
        }
        let commands = encoder::output_command_path(old);
        let key = output_key(&commands);
        let used = self
            .jobs
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .map(|(_, job)| &job.encode)
            .chain(encodes)
            .any(|encode| {
                output_key(&encoder::output_command_path(encode)) == key
                    || encode.command_file.as_ref().is_some_and(|file| output_key(file) == key)
            });
        if !used {
            let _ = std::fs::remove_file(commands);
        }
    }

    pub fn tick(&mut self) -> bool {
        let mut changed = false;
        while let Ok(event) = self.receiver.try_recv() {
            changed = true;
            match event {
                Event::Progress(id, progress) => {
                    if let Some(job) = self.jobs.iter_mut().find(|j| j.id == id) {
                        job.progress = progress;
                    }
                }
                Event::Paused(id, paused) => {
                    if let Some(job) = self
                        .jobs
                        .iter_mut()
                        .find(|j| j.id == id && j.status.active() && j.status != Status::Stopping)
                    {
                        job.status = if paused { Status::Paused } else { Status::Running };
                    }
                }
                Event::PauseFailed(id, error) => {
                    if let Some(job) = self
                        .jobs
                        .iter_mut()
                        .find(|j| j.id == id && j.status != Status::Stopping)
                    {
                        job.status = Status::Running;
                        job.error = Some(error);
                    }
                }
                Event::Finished(id, result) => {
                    if let Some(job) = self.jobs.iter_mut().find(|j| j.id == id) {
                        match result {
                            Ok(()) => {
                                job.status = Status::Done;
                                self.notifications.notify(
                                    NotificationKind::Completed,
                                    &job.encode.output.file_name().unwrap_or_default().to_string_lossy(),
                                );
                                job.progress.fraction = 1.0;
                                job.progress.stage = "Completed".into();
                                job.progress.size = std::fs::metadata(&job.encode.output)
                                    .map(|m| m.len())
                                    .unwrap_or_default();
                            }
                            Err(_) if job.status == Status::Stopping => job.status = Status::Stopped,
                            Err(error) => {
                                job.status = Status::Failed;
                                self.notifications.notify(
                                    NotificationKind::Failed,
                                    &job.encode.output.file_name().unwrap_or_default().to_string_lossy(),
                                );
                                job.error = Some(error);
                            }
                        }
                    }
                    if let Some(worker) = self.workers.remove(&id) {
                        let _ = worker.handle.join();
                    }
                }
            }
        }
        while !self.paused && self.workers.len() < self.parallel {
            let Some(job) = self.jobs.iter_mut().find(|j| j.status == Status::Queued) else {
                break;
            };
            changed = true;
            job.status = Status::Running;
            self.notifications.notify(
                NotificationKind::Started,
                &job.encode.output.file_name().unwrap_or_default().to_string_lossy(),
            );
            let control = Arc::new(Control::default());
            let handle = encoder::launch(
                self.tools.clone(),
                job.encode.clone(),
                job.id,
                control.clone(),
                self.sender.clone(),
            );
            self.workers.insert(job.id, Worker { control, handle });
        }
        changed
    }
}

fn output_key(path: &Path) -> PathBuf {
    let path = path
        .parent()
        .and_then(|parent| parent.canonicalize().ok())
        .zip(path.file_name())
        .map(|(parent, name)| parent.join(name))
        .unwrap_or_else(|| path.to_owned());

    if cfg!(windows) {
        return PathBuf::from(path.to_string_lossy().to_lowercase());
    }
    path
}

impl Drop for Queue {
    fn drop(&mut self) {
        for worker in self.workers.values() {
            worker.control.cancel();
        }
        for (_, worker) in self.workers.drain() {
            let _ = worker.handle.join();
        }
    }
}
