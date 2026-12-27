use reading::{Drm, EpubError};

use crate::package::{Package, resolve};
use crate::xml::Document;

const OBFUSCATION: [&str; 2] = ["http://www.idpf.org/2008/embedding", "http://ns.adobe.com/pdf/enc#RC"];
const FONT_EXTENSIONS: [&str; 4] = [".ttf", ".otf", ".woff", ".woff2"];

pub(crate) struct Markers<'a> {
    pub(crate) rights: Option<&'a [u8]>,
    pub(crate) encryption: Option<&'a [u8]>,
    pub(crate) fairplay: bool,
    pub(crate) lcp: bool,
}

// Returns the paths declared as obfuscated, which must still prove to be fonts.
pub(crate) fn obfuscated(markers: &Markers<'_>) -> Result<Vec<String>, EpubError> {
    if markers.lcp {
        return Err(EpubError::Drm(Drm::ReadiumLcp));
    }
    if markers.fairplay {
        return Err(EpubError::Drm(Drm::AppleFairPlay));
    }
    let adept = |bytes: &[u8]| {
        let marker = b"ns.adobe.com/adept";
        bytes.windows(marker.len()).any(|window| window == marker)
    };
    if let Some(rights) = markers.rights {
        let scheme = if adept(rights) { Drm::AdobeAdept } else { Drm::Unknown };
        return Err(EpubError::Drm(scheme));
    }
    let Some(encryption) = markers.encryption else {
        return Ok(Vec::new());
    };
    let document = Document::parse(encryption)?;
    let mut paths = Vec::new();
    for data in document.named("EncryptedData") {
        let algorithm = document
            .within(data, "EncryptionMethod")
            .and_then(|method| method.attribute("Algorithm"));
        let retrieval = document
            .within(data, "RetrievalMethod")
            .and_then(|method| method.attribute("URI"));
        if retrieval.is_some_and(|uri| uri.contains("license.lcpl")) {
            return Err(EpubError::Drm(Drm::ReadiumLcp));
        }
        let path = document
            .within(data, "CipherReference")
            .and_then(|reference| reference.attribute("URI"))
            .and_then(|uri| resolve("", uri));
        match path {
            Some(path) if algorithm.is_some_and(|algorithm| OBFUSCATION.contains(&algorithm)) => paths.push(path),
            _ => {
                let scheme = if adept(encryption) {
                    Drm::AdobeAdept
                } else {
                    Drm::Unknown
                };
                return Err(EpubError::Drm(scheme));
            }
        }
    }
    Ok(paths)
}

pub(crate) fn require_fonts(paths: &[String], package: &Package) -> Result<(), EpubError> {
    let font = |path: &String| {
        let lower = path.to_ascii_lowercase();
        FONT_EXTENSIONS.iter().any(|extension| lower.ends_with(extension)) || package.declares_font(path)
    };
    paths.iter().all(font).then_some(()).ok_or(EpubError::Drm(Drm::Unknown))
}
