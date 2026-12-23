use std::process::Child;

use anyhow::Result;

#[cfg(windows)]
mod platform {
    use std::collections::HashSet;
    use std::io;
    use std::mem::size_of;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::process::Child;

    use anyhow::{Context, Result, bail, ensure};
    use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, INVALID_HANDLE_VALUE, STILL_ACTIVE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::{
        GetExitCodeThread, GetProcessIdOfThread, OpenThread, ResumeThread, SuspendThread,
        THREAD_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME,
    };

    pub(super) struct Suspension {
        threads: Vec<OwnedHandle>,
    }

    impl Suspension {
        pub(super) fn new(child: &Child) -> Result<Self> {
            let pid = child.id();
            let mut suspended = Self { threads: Vec::new() };
            let mut known = HashSet::new();

            // Threads may start or exit while a snapshot is being traversed.
            // Repeat until all current threads have been suspended.
            for _ in 0..16 {
                let ids = thread_ids(pid)?;
                let mut changed = false;

                for id in ids {
                    if known.contains(&id) {
                        continue;
                    }

                    let raw = unsafe { OpenThread(THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION, 0, id) };
                    if raw.is_null() {
                        let error = io::Error::last_os_error();
                        if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
                            continue;
                        }
                        return Err(error).context("Could not open an FFmpeg thread.");
                    }

                    // Verify the thread still belongs to the child before touching it.
                    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
                    if unsafe { GetProcessIdOfThread(raw) } != pid || !is_running(&handle) {
                        continue;
                    }

                    if unsafe { SuspendThread(raw) } == u32::MAX {
                        if !is_running(&handle) {
                            continue;
                        }
                        return Err(io::Error::last_os_error()).context("Could not suspend FFmpeg.");
                    }

                    known.insert(id);
                    suspended.threads.push(handle);
                    changed = true;
                }

                if !changed {
                    ensure!(!suspended.threads.is_empty(), "FFmpeg is no longer running.");
                    return Ok(suspended);
                }
            }

            bail!("FFmpeg kept creating threads while pausing.");
        }

        pub(super) fn resume(&mut self, _: &Child) -> Result<()> {
            let mut failure = None;
            self.threads.retain(|thread| {
                if !is_running(thread) {
                    return false;
                }
                if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
                    failure = Some(io::Error::last_os_error());
                    return true;
                }
                false
            });

            if let Some(error) = failure {
                return Err(error).context("Could not resume FFmpeg.");
            }
            Ok(())
        }
    }

    impl Drop for Suspension {
        fn drop(&mut self) {
            for thread in self.threads.drain(..) {
                unsafe { ResumeThread(thread.as_raw_handle()) };
            }
        }
    }

    fn is_running(thread: &OwnedHandle) -> bool {
        let mut exit_code = 0;
        unsafe { GetExitCodeThread(thread.as_raw_handle(), &mut exit_code) != 0 && exit_code == STILL_ACTIVE as u32 }
    }

    fn thread_ids(pid: u32) -> Result<Vec<u32>> {
        let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        ensure!(
            raw != INVALID_HANDLE_VALUE,
            "Could not enumerate FFmpeg threads: {}",
            io::Error::last_os_error()
        );
        let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut ids = Vec::new();

        let mut has_entry = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) } != 0;
        while has_entry {
            if entry.th32OwnerProcessID == pid {
                ids.push(entry.th32ThreadID);
            }
            entry.dwSize = size_of::<THREADENTRY32>() as u32;
            has_entry = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) } != 0;
        }
        Ok(ids)
    }
}

#[cfg(unix)]
mod platform {
    use std::io;
    use std::process::Child;

    use anyhow::{Context, Result};

    pub(super) struct Suspension;

    impl Suspension {
        pub(super) fn new(child: &Child) -> Result<Self> {
            signal(child, libc::SIGSTOP)?;
            Ok(Self)
        }

        pub(super) fn resume(&mut self, child: &Child) -> Result<()> {
            signal(child, libc::SIGCONT)
        }
    }

    fn signal(child: &Child, signal: libc::c_int) -> Result<()> {
        if unsafe { libc::kill(child.id() as libc::pid_t, signal) } == 0 {
            return Ok(());
        }
        Err(io::Error::last_os_error()).context("Could not control FFmpeg process.")
    }
}

pub(super) struct Suspension(platform::Suspension);

impl Suspension {
    pub(super) fn new(child: &Child) -> Result<Self> {
        Ok(Self(platform::Suspension::new(child)?))
    }

    pub(super) fn resume(&mut self, child: &Child) -> Result<()> {
        self.0.resume(child)
    }
}
