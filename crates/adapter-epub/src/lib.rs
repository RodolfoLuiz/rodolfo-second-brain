mod drm;
mod package;
mod xml;
mod zip;

use reading::{CoverImage, CoverType, EpubError, EpubInfo, EpubInspector, MAX_BOOK_BYTES};

use crate::drm::Markers;
use crate::package::{Package, resolve};
use crate::xml::Document;
use crate::zip::Archive;

const MIMETYPE: &[u8] = b"application/epub+zip";

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub file_bytes: u64,
    pub entries: usize,
    pub entry_bytes: u64,
    pub total_bytes: u64,
    pub ratio: u64,
    pub xml_bytes: u64,
    pub cover_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            file_bytes: MAX_BOOK_BYTES as u64,
            entries: 10_000,
            entry_bytes: 64 << 20,
            total_bytes: 512 << 20,
            ratio: 200,
            xml_bytes: 4 << 20,
            cover_bytes: 10 << 20,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ZipEpubInspector {
    limits: Limits,
}

impl ZipEpubInspector {
    pub fn new(limits: Limits) -> Self {
        Self { limits }
    }

    fn package(&self, archive: &Archive<'_>) -> Result<Package, EpubError> {
        let xml = |name: &str| archive.read(name, self.limits.xml_bytes);
        let rights = xml("META-INF/rights.xml")?;
        let encryption = xml("META-INF/encryption.xml")?;
        let obfuscated = drm::obfuscated(&Markers {
            rights: rights.as_deref(),
            encryption: encryption.as_deref(),
            fairplay: archive.contains("META-INF/sinf.xml"),
            lcp: archive.contains("META-INF/license.lcpl"),
        })?;

        let container = xml("META-INF/container.xml")?.ok_or(EpubError::NotEpub)?;
        let container = Document::parse(&container)?;
        let declared = container
            .named("rootfile")
            .find_map(|rootfile| rootfile.attribute("full-path"))
            .ok_or(EpubError::Corrupt)?;
        let path = if archive.contains(declared) {
            declared.to_owned()
        } else {
            resolve("", declared).ok_or(EpubError::UnsafePath)?
        };
        let package = xml(&path)?.ok_or(EpubError::Corrupt)?;
        let package = Package::parse(&path, &package)?;
        drm::require_fonts(&obfuscated, &package)?;
        if !package.spine_paths().any(|path| archive.contains(path)) {
            return Err(EpubError::Corrupt);
        }
        Ok(package)
    }

    // A missing or unusable cover is not a reason to refuse the book.
    fn cover(&self, archive: &Archive<'_>, package: &Package) -> Result<Option<CoverImage>, EpubError> {
        for path in package.cover_paths() {
            if archive.size(path).is_none_or(|size| size > self.limits.cover_bytes) {
                continue;
            }
            let Some(bytes) = archive.read(path, self.limits.cover_bytes)? else {
                continue;
            };
            if let Some(kind) = CoverType::detect(&bytes) {
                return Ok(Some(CoverImage { kind, bytes }));
            }
        }
        Ok(None)
    }
}

impl EpubInspector for ZipEpubInspector {
    fn inspect(&self, bytes: &[u8]) -> Result<EpubInfo, EpubError> {
        if bytes.len() as u64 > self.limits.file_bytes {
            return Err(EpubError::FileTooLarge);
        }
        let archive = Archive::open(bytes, &self.limits)?;
        archive.verify(&self.limits)?;
        let mimetype = archive.read("mimetype", self.limits.xml_bytes)?;
        if mimetype.is_some_and(|found| found.trim_ascii() != MIMETYPE) {
            return Err(EpubError::NotEpub);
        }
        let package = self.package(&archive)?;
        Ok(EpubInfo {
            cover: self.cover(&archive, &package)?,
            title: package.title,
            authors: package.authors,
            language: package.language,
        })
    }
}
