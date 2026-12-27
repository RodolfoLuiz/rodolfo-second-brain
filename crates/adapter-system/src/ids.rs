use std::sync::{Arc, Mutex, PoisonError};

use kernel::{Clock, IdGenerator, UuidV7};

const RANDOM_B: u32 = 62;
const COUNTER_LIMIT: u128 = 1 << 74;

pub struct UuidV7Generator {
    clock: Arc<dyn Clock>,
    last: Mutex<(u64, u128)>,
}

impl UuidV7Generator {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            last: Mutex::new((0, 0)),
        }
    }

    fn millis(&self) -> u64 {
        let millis = self.clock.now_utc().unix_timestamp_nanos() / 1_000_000;
        u64::try_from(millis).unwrap_or(0)
    }
}

impl IdGenerator for UuidV7Generator {
    fn next_id(&self) -> UuidV7 {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let now = self.millis();
        *last = if now > last.0 {
            (now, random())
        } else if last.1 + 1 < COUNTER_LIMIT {
            (last.0, last.1 + 1)
        } else {
            (last.0 + 1, random())
        };
        UuidV7::from_parts(last.0, layout(last.1))
    }
}

// The lower half leaves room to increment within one millisecond.
fn random() -> u128 {
    let mut bytes = [0; 16];
    // Without the system generator, ids stay ordered and unique within this process.
    let _ = getrandom::fill(&mut bytes);
    u128::from_le_bytes(bytes) % (COUNTER_LIMIT / 2)
}

// 74 bits, placed where UUIDv7 writes neither version nor variant, keeping order.
fn layout(counter: u128) -> [u8; 10] {
    let high = (counter >> RANDOM_B) as u16;
    let low = (counter & ((1 << RANDOM_B) - 1)) as u64;
    let mut bytes = [0; 10];
    bytes[..2].copy_from_slice(&high.to_be_bytes());
    bytes[2..].copy_from_slice(&low.to_be_bytes());
    bytes
}
