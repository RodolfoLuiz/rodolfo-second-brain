use std::collections::BTreeMap;
use std::io::Read;

use flate2::Crc;
use flate2::read::DeflateDecoder;
use reading::EpubError;

use crate::Limits;

const END: u32 = 0x0605_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const LOCAL: u32 = 0x0403_4b50;
const END_LENGTH: usize = 22;
const MAX_NAME: usize = 1024;
const RATIO_FLOOR: u64 = 1024 * 1024;

#[derive(Clone, Copy)]
struct Entry<'a> {
    deflated: bool,
    crc: u32,
    size: u64,
    data: &'a [u8],
}

// Reads in memory only: no entry is ever written to disk.
pub(crate) struct Archive<'a> {
    entries: BTreeMap<&'a str, Entry<'a>>,
}

impl<'a> Archive<'a> {
    pub(crate) fn open(bytes: &'a [u8], limits: &Limits) -> Result<Self, EpubError> {
        if !bytes.starts_with(b"PK") {
            return Err(EpubError::NotEpub);
        }
        let end = end_record(bytes).ok_or(EpubError::Corrupt)?;
        let mut record = Cursor::new(bytes, end + 4);
        let (disk, central_disk) = (record.u16()?, record.u16()?);
        let (here, count) = (record.u16()?, record.u16()?);
        let (length, start) = (record.u32()?, record.u32()?);
        if count == u16::MAX || length == u32::MAX || start == u32::MAX {
            return Err(EpubError::Unsupported);
        }
        if disk != 0 || central_disk != 0 || here != count {
            return Err(EpubError::Unsupported);
        }
        if usize::from(count) > limits.entries {
            return Err(EpubError::LimitExceeded);
        }
        let start = start as usize;
        if start.checked_add(length as usize) != Some(end) {
            return Err(EpubError::Corrupt);
        }

        let mut central = Cursor::new(&bytes[..end], start);
        let mut entries = BTreeMap::new();
        let mut ranges = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            let (name, entry, range) = read_record(&bytes[..start], &mut central)?;
            if entries.insert(name, entry).is_some() {
                return Err(EpubError::OverlappingEntries);
            }
            ranges.push(range);
        }
        if central.position != end {
            return Err(EpubError::Corrupt);
        }
        ranges.sort_unstable();
        if ranges.windows(2).any(|pair| pair[1].0 < pair[0].1) {
            return Err(EpubError::OverlappingEntries);
        }
        Ok(Self { entries })
    }

    // Decompresses everything once: the limits apply to what actually comes out.
    pub(crate) fn verify(&self, limits: &Limits) -> Result<(), EpubError> {
        let mut total = 0_u64;
        for entry in self.entries.values() {
            let allowed = limits.entry_bytes.min(limits.total_bytes - total);
            let size = entry.expand(allowed, |_| {})?;
            let compressed = entry.data.len() as u64;
            if size > RATIO_FLOOR && size > compressed.saturating_mul(limits.ratio) {
                return Err(EpubError::LimitExceeded);
            }
            total += size;
        }
        Ok(())
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    pub(crate) fn size(&self, name: &str) -> Option<u64> {
        self.entries.get(name).map(|entry| entry.size)
    }

    pub(crate) fn read(&self, name: &str, limit: u64) -> Result<Option<Vec<u8>>, EpubError> {
        let Some(entry) = self.entries.get(name) else {
            return Ok(None);
        };
        let mut content = Vec::new();
        entry.expand(limit, |chunk| content.extend_from_slice(chunk))?;
        Ok(Some(content))
    }
}

impl Entry<'_> {
    fn expand(&self, limit: u64, mut sink: impl FnMut(&[u8])) -> Result<u64, EpubError> {
        let mut crc = Crc::new();
        let mut size = 0_u64;
        let mut take = |chunk: &[u8]| {
            size += chunk.len() as u64;
            if size > limit {
                return Err(EpubError::LimitExceeded);
            }
            crc.update(chunk);
            sink(chunk);
            Ok(())
        };
        if self.deflated {
            let mut decoder = DeflateDecoder::new(self.data);
            let mut buffer = vec![0; 64 * 1024];
            loop {
                let read = decoder.read(&mut buffer).map_err(|_| EpubError::Corrupt)?;
                if read == 0 {
                    break;
                }
                take(&buffer[..read])?;
            }
        } else {
            take(self.data)?;
        }
        if size != self.size || crc.sum() != self.crc {
            return Err(EpubError::Corrupt);
        }
        Ok(size)
    }
}

fn end_record(bytes: &[u8]) -> Option<usize> {
    let last = bytes.len().checked_sub(END_LENGTH)?;
    let first = last.saturating_sub(usize::from(u16::MAX));
    (first..=last).rev().find(|&position| {
        let mut record = Cursor::new(bytes, position);
        let signature = record.u32() == Ok(END);
        record.position = position + END_LENGTH - 2;
        signature && record.u16().map(usize::from) == Ok(last - position)
    })
}

type Named<'a> = (&'a str, Entry<'a>, (usize, usize));

fn read_record<'a>(files: &'a [u8], central: &mut Cursor<'a>) -> Result<Named<'a>, EpubError> {
    if central.u32()? != CENTRAL {
        return Err(EpubError::Corrupt);
    }
    central.take(4)?;
    let (flags, method) = (central.u16()?, central.u16()?);
    central.take(4)?;
    let (crc, compressed, size) = (central.u32()?, central.u32()?, central.u32()?);
    let name_length = usize::from(central.u16()?);
    let skipped = usize::from(central.u16()?) + usize::from(central.u16()?);
    central.take(8)?;
    let offset = central.u32()?;
    let raw_name = central.take(name_length)?;
    central.take(skipped)?;

    if compressed == u32::MAX || size == u32::MAX || offset == u32::MAX {
        return Err(EpubError::Unsupported);
    }
    if flags & 1 != 0 || !matches!(method, 0 | 8) {
        return Err(EpubError::Unsupported);
    }
    let name = safe_name(raw_name)?;

    let offset = offset as usize;
    let mut local = Cursor::new(files, offset);
    if local.u32()? != LOCAL {
        return Err(EpubError::Corrupt);
    }
    local.take(22)?;
    let local_name = usize::from(local.u16()?);
    let extra = usize::from(local.u16()?);
    if local.take(local_name)? != raw_name {
        return Err(EpubError::Corrupt);
    }
    local.take(extra)?;
    let data = local.take(compressed as usize)?;

    let entry = Entry {
        deflated: method == 8,
        crc,
        size: u64::from(size),
        data,
    };
    Ok((name, entry, (offset, local.position)))
}

fn safe_name(raw: &[u8]) -> Result<&str, EpubError> {
    let name = std::str::from_utf8(raw).map_err(|_| EpubError::UnsafePath)?;
    let drive = matches!(raw, [letter, b':', ..] if letter.is_ascii_alphabetic());
    let unsafe_name = name.is_empty()
        || raw.len() > MAX_NAME
        || drive
        || name.starts_with('/')
        || name.contains('\\')
        || name.chars().any(char::is_control)
        || name.split('/').any(|segment| segment == "..");
    (!unsafe_name).then_some(name).ok_or(EpubError::UnsafePath)
}

struct Cursor<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8], position: usize) -> Self {
        Self { bytes, position }
    }

    fn take(&mut self, length: usize) -> Result<&'a [u8], EpubError> {
        let end = self.position.checked_add(length).ok_or(EpubError::Corrupt)?;
        let slice = self.bytes.get(self.position..end).ok_or(EpubError::Corrupt)?;
        self.position = end;
        Ok(slice)
    }

    fn u16(&mut self) -> Result<u16, EpubError> {
        let bytes = self.take(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Result<u32, EpubError> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
}
