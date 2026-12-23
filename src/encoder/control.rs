use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use anyhow::{Result, ensure};

use super::Event;

/// Shared state for all FFmpeg passes of a single encode.
#[derive(Default)]
pub struct Control {
    cancelled: AtomicBool,
    pause_requested: AtomicBool,
    suspended: AtomicBool,
}

impl Control {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn request_pause(&self, paused: bool) {
        self.pause_requested.store(paused, Ordering::Release);
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn pause_requested(&self) -> bool {
        self.pause_requested.load(Ordering::Acquire)
    }

    pub(super) fn acknowledge(&self, paused: bool, events: Option<(u64, &Sender<Event>)>) {
        if self.suspended.swap(paused, Ordering::AcqRel) != paused {
            if let Some((id, tx)) = events {
                let _ = tx.send(Event::Paused(id, paused));
            }
        }
    }

    /// A pause request also applies between consecutive FFmpeg processes.
    pub(super) fn checkpoint(&self, events: Option<(u64, &Sender<Event>)>) -> Result<()> {
        while self.pause_requested() && !self.cancelled() {
            self.acknowledge(true, events);
            thread::sleep(Duration::from_millis(50));
        }

        ensure!(!self.cancelled(), "Stopped.");
        self.acknowledge(false, events);
        Ok(())
    }
}
