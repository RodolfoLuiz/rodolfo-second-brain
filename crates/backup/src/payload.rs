use kernel::Sha256;
use sha2::Digest;

const CHUNK: usize = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("falha ao ler o conteúdo: {0}")]
pub struct ReadFailed(pub String);

// Random access lets a destination resume an upload from the offset it already has.
pub trait Payload {
    fn size(&self) -> u64;
    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ReadFailed>;
}

impl Payload for Vec<u8> {
    fn size(&self) -> u64 {
        self.len() as u64
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ReadFailed> {
        let start = usize::try_from(offset).unwrap_or(usize::MAX).min(self.len());
        let count = buffer.len().min(self.len() - start);
        buffer[..count].copy_from_slice(&self[start..start + count]);
        Ok(count)
    }
}

fn each_chunk(payload: &dyn Payload, mut visit: impl FnMut(&[u8])) -> Result<(), ReadFailed> {
    let size = payload.size();
    let mut buffer = vec![0; CHUNK];
    let mut offset = 0;
    while offset < size {
        let wanted = usize::try_from(size - offset).unwrap_or(CHUNK).min(CHUNK);
        let count = payload.read_at(offset, &mut buffer[..wanted])?;
        if count == 0 {
            return Err(ReadFailed("conteúdo menor que o informado".to_owned()));
        }
        visit(&buffer[..count]);
        offset += count as u64;
    }
    Ok(())
}

pub fn digest(payload: &dyn Payload) -> Result<Sha256, ReadFailed> {
    let mut hasher = sha2::Sha256::new();
    each_chunk(payload, |chunk| hasher.update(chunk))?;
    Ok(Sha256::from_bytes(hasher.finalize().into()))
}

pub fn read_all(payload: &dyn Payload) -> Result<Vec<u8>, ReadFailed> {
    let mut bytes = Vec::new();
    each_chunk(payload, |chunk| bytes.extend_from_slice(chunk))?;
    Ok(bytes)
}
