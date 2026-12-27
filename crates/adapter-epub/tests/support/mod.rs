#![allow(dead_code)]

use std::io::Write;

use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};

pub const PNG: &[u8] = b"\x89PNG\r\n\x1a\ncapa sintetica";

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub data: Vec<u8>,
    pub method: u16,
    pub flags: u16,
    pub crc: u32,
    pub declared: u32,
    pub local_name: Option<String>,
}

pub fn crc(bytes: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.update(bytes);
    crc.sum()
}

pub fn stored(name: &str, content: &[u8]) -> Entry {
    Entry {
        name: name.to_owned(),
        data: content.to_vec(),
        method: 0,
        flags: 0,
        crc: crc(content),
        declared: u32::try_from(content.len()).expect("size"),
        local_name: None,
    }
}

pub fn deflated(name: &str, content: &[u8]) -> Entry {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(content).expect("deflate");
    Entry {
        data: encoder.finish().expect("deflate"),
        method: 8,
        ..stored(name, content)
    }
}

fn u16le(out: &mut Vec<u8>, value: u16) {
    out.extend(value.to_le_bytes());
}

fn u32le(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_le_bytes());
}

fn size(length: usize) -> u32 {
    u32::try_from(length).expect("size")
}

fn short(length: usize) -> u16 {
    u16::try_from(length).expect("size")
}

fn common(out: &mut Vec<u8>, entry: &Entry, name: &str) {
    u16le(out, 20);
    u16le(out, entry.flags);
    u16le(out, entry.method);
    u32le(out, 0);
    u32le(out, entry.crc);
    u32le(out, size(entry.data.len()));
    u32le(out, entry.declared);
    u16le(out, short(name.len()));
    u16le(out, 0);
}

fn record(central: &mut Vec<u8>, entry: &Entry, offset: u32) {
    u32le(central, 0x0201_4b50);
    u16le(central, 20);
    common(central, entry, &entry.name);
    for _ in 0..3 {
        u16le(central, 0);
    }
    u32le(central, 0);
    u32le(central, offset);
    central.extend(entry.name.as_bytes());
}

pub fn zip(entries: &[Entry]) -> Vec<u8> {
    zip_aliasing(entries, &[])
}

// Each alias adds a central record that reuses the local header of an existing entry.
pub fn zip_aliasing(entries: &[Entry], aliases: &[usize]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    let mut offsets = Vec::new();
    for entry in entries {
        let offset = size(out.len());
        offsets.push(offset);
        let local = entry.local_name.as_deref().unwrap_or(&entry.name);
        u32le(&mut out, 0x0403_4b50);
        common(&mut out, entry, local);
        out.extend(local.as_bytes());
        out.extend(&entry.data);
        record(&mut central, entry, offset);
    }
    for &alias in aliases {
        record(&mut central, &entries[alias], offsets[alias]);
    }
    let start = size(out.len());
    let count = short(entries.len() + aliases.len());
    out.extend(&central);
    u32le(&mut out, 0x0605_4b50);
    u32le(&mut out, 0);
    u16le(&mut out, count);
    u16le(&mut out, count);
    u32le(&mut out, size(central.len()));
    u32le(&mut out, start);
    u16le(&mut out, 0);
    out
}

pub const CONTAINER: &str = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#;

pub const METADATA: &str = r#"<dc:title>Mem&#243;rias &amp; Ensaios</dc:title>
<dc:creator>Autora Um</dc:creator><dc:creator>Autor Dois</dc:creator><dc:language>pt-BR</dc:language>"#;

pub const COVER_ITEM: &str =
    r#"<item id="c" href="img/capa%20um.png" media-type="image/png" properties="cover-image"/>"#;

pub fn opf(metadata: &str, items: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="u">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">{metadata}</metadata>
  <manifest><item id="ch" href="ch.xhtml" media-type="application/xhtml+xml"/>{items}</manifest>
  <spine><itemref idref="ch"/></spine>
</package>"#
    )
}

pub fn book_with(package: &[u8], extra: Vec<Entry>) -> Vec<Entry> {
    let mut entries = vec![
        stored("mimetype", b"application/epub+zip"),
        deflated("META-INF/container.xml", CONTAINER.as_bytes()),
        deflated("OEBPS/content.opf", package),
        deflated("OEBPS/ch.xhtml", b"<html><body><p>Texto sintetico.</p></body></html>"),
        stored("OEBPS/img/capa um.png", PNG),
    ];
    entries.extend(extra);
    entries
}

pub fn book() -> Vec<Entry> {
    book_with(opf(METADATA, COVER_ITEM).as_bytes(), Vec::new())
}

pub fn replaced(mut entries: Vec<Entry>, entry: Entry) -> Vec<Entry> {
    entries.retain(|one| one.name != entry.name);
    entries.push(entry);
    entries
}

pub fn without(mut entries: Vec<Entry>, name: &str) -> Vec<Entry> {
    entries.retain(|one| one.name != name);
    entries
}
