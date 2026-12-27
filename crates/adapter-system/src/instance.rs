use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

const LOCK: &str = "instance.lock";
const FOCUS: &str = "focus.request";

#[derive(Debug)]
pub struct Instance {
    _lock: File,
    focus: PathBuf,
}

impl Instance {
    pub fn acquire(folder: &Path) -> io::Result<Option<Self>> {
        fs::create_dir_all(folder)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(folder.join(LOCK))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(error)) => return Err(error),
        }
        let instance = Self {
            _lock: lock,
            focus: folder.join(FOCUS),
        };
        instance.take_focus_request();
        Ok(Some(instance))
    }

    pub fn take_focus_request(&self) -> bool {
        fs::remove_file(&self.focus).is_ok()
    }
}

pub fn request_focus(folder: &Path) -> io::Result<()> {
    fs::write(folder.join(FOCUS), [])
}
