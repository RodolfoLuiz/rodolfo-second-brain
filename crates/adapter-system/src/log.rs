use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use time::OffsetDateTime;

#[derive(Debug, Clone)]
pub struct FileLog {
    folder: PathBuf,
    max_bytes: u64,
    keep: u32,
    writing: Arc<Mutex<()>>,
}

impl FileLog {
    pub fn new(folder: PathBuf, max_bytes: u64, keep: u32) -> Self {
        Self {
            folder,
            max_bytes,
            keep,
            writing: Arc::default(),
        }
    }

    // Logging never fails the operation being logged.
    pub fn line(&self, text: &str) {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let at = OffsetDateTime::now_utc();
        let line = format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z {text}\n",
            at.year(),
            u8::from(at.month()),
            at.day(),
            at.hour(),
            at.minute(),
            at.second()
        );
        let _ = fs::create_dir_all(&self.folder);
        let current = self.folder.join("app.log");
        if fs::metadata(&current).is_ok_and(|file| file.len() + line.len() as u64 > self.max_bytes) {
            self.rotate();
        }
        if let Ok(mut file) = File::options().create(true).append(true).open(current) {
            let _ = file.write_all(line.as_bytes());
        }
    }

    fn rotate(&self) {
        let numbered = |index: u32| match index {
            0 => self.folder.join("app.log"),
            index => self.folder.join(format!("app.{index}.log")),
        };
        for index in (1..self.keep).rev() {
            let _ = fs::rename(numbered(index - 1), numbered(index));
        }
    }
}
