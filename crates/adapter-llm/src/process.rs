use std::io::{self, Read, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use process_wrap::std::{ChildWrapper, CommandWrap, CreationFlags, JobObject, KillOnDrop};
use sync::{CancelToken, ProviderError};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL_PRIORITY: u32 = 0x0000_4000;
const POLL: Duration = Duration::from_millis(10);
const MAX_ERROR_BYTES: usize = 64 * 1024;

pub(crate) struct Finished {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    // Never logged: it may quote what was sent.
    pub stderr: Vec<u8>,
}

fn drain(mut from: impl Read + Send + 'static, limit: usize, flood: Arc<AtomicBool>) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut kept = Vec::new();
        let mut block = [0; 8 * 1024];
        while let Ok(count @ 1..) = from.read(&mut block) {
            let room = limit.saturating_sub(kept.len());
            kept.extend_from_slice(&block[..count.min(room)]);
            if count > room {
                flood.store(true, Ordering::SeqCst);
            }
        }
        kept
    })
}

// Closing the job kills the whole tree, also if this process dies.
fn spawn(command: Command, priority: u32) -> io::Result<Box<dyn ChildWrapper>> {
    let mut wrapped = CommandWrap::from(command);
    wrapped
        .wrap(CreationFlags(CREATE_NO_WINDOW | priority))
        .wrap(JobObject)
        .wrap(KillOnDrop);
    wrapped.spawn()
}

pub(crate) fn run(
    command: Command,
    input: Vec<u8>,
    limit: usize,
    timeout: Duration,
    cancel: &CancelToken,
) -> Result<Finished, ProviderError> {
    run_at(command, 0, input, limit, timeout, cancel)
}

// The child outlives neither the deadline nor this process.
pub fn run_in_background(
    command: Command,
    input: Vec<u8>,
    limit: usize,
    timeout: Duration,
    cancel: &CancelToken,
) -> Result<(bool, Vec<u8>), ProviderError> {
    let finished = run_at(command, BELOW_NORMAL_PRIORITY, input, limit, timeout, cancel)?;
    Ok((finished.status.success(), finished.stdout))
}

fn run_at(
    mut command: Command,
    priority: u32,
    input: Vec<u8>,
    limit: usize,
    timeout: Duration,
    cancel: &CancelToken,
) -> Result<Finished, ProviderError> {
    if cancel.is_cancelled() {
        return Err(ProviderError::Cancelled);
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = spawn(command, priority).map_err(|_| ProviderError::Unavailable)?;
    let flood = Arc::new(AtomicBool::new(false));
    let ignored = Arc::new(AtomicBool::new(false));
    let stdout = child.stdout().take().map(|out| drain(out, limit, Arc::clone(&flood)));
    let stderr = child
        .stderr()
        .take()
        .map(|error| drain(error, MAX_ERROR_BYTES, ignored));
    if let Some(mut stdin) = child.stdin().take() {
        // A process that never reads stdin must not outlive the timeout.
        thread::spawn(move || stdin.write_all(&input));
    }
    let started = Instant::now();
    let ended = loop {
        // The leader alone: what it leaves behind is ended below, not waited for.
        match child.inner_mut().inner_mut().try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {}
            Err(_) => break Err(ProviderError::Failed),
        }
        if flood.load(Ordering::SeqCst) {
            break Err(ProviderError::TooLarge);
        }
        if cancel.is_cancelled() {
            break Err(ProviderError::Cancelled);
        }
        if started.elapsed() >= timeout {
            break Err(ProviderError::TimedOut);
        }
        thread::sleep(POLL);
    };
    let _ = child.start_kill();
    let _ = child.wait();
    let collect =
        |reader: Option<thread::JoinHandle<Vec<u8>>>| reader.and_then(|one| one.join().ok()).unwrap_or_default();
    let (stdout, stderr) = (collect(stdout), collect(stderr));
    let status = ended?;
    if flood.load(Ordering::SeqCst) {
        return Err(ProviderError::TooLarge);
    }
    Ok(Finished { status, stdout, stderr })
}
