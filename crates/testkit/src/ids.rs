use std::sync::atomic::{AtomicU64, Ordering};

use kernel::{IdGenerator, UuidV7};

#[derive(Debug, Default)]
pub struct SequentialIds {
    last: AtomicU64,
}

impl IdGenerator for SequentialIds {
    fn next_id(&self) -> UuidV7 {
        let next = self.last.fetch_add(1, Ordering::Relaxed) + 1;
        UuidV7::from_parts(next, [0; 10])
    }
}
