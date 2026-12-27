#![cfg(test)]

mod support;

use adapter_epub::{Limits, ZipEpubInspector};
use reading::{CoverType, Drm, EpubError, EpubInfo, EpubInspector, Text};
use support::{
    CONTAINER, COVER_ITEM, Entry, METADATA, PNG, book, book_with, deflated, opf, replaced, stored, without, zip,
    zip_aliasing,
};

fn inspect(bytes: &[u8]) -> Result<EpubInfo, EpubError> {
    ZipEpubInspector::default().inspect(bytes)
}

fn refused(entries: &[Entry]) -> EpubError {
    inspect(&zip(entries)).expect_err("refused")
}

fn with(entry: Entry) -> Vec<Entry> {
    replaced(book(), entry)
}

fn package(metadata: &str, items: &str) -> Vec<Entry> {
    book_with(opf(metadata, items).as_bytes(), Vec::new())
}

fn cover(entries: &[Entry]) -> Option<(CoverType, Vec<u8>)> {
    let info = inspect(&zip(entries)).expect("valid");
    info.cover.map(|cover| (cover.kind, cover.bytes))
}

#[test]
fn epub_valido_com_metadados_e_capa() {
    let info = inspect(&zip(&book())).expect("valid");

    assert_eq!(info.title, Some(Text::new("Memórias & Ensaios")));
    assert_eq!(info.authors, vec![Text::new("Autora Um"), Text::new("Autor Dois")]);
    assert_eq!(info.language, Some(Text::new("pt-BR")));
    let cover = info.cover.expect("cover");
    assert_eq!((cover.kind, cover.bytes.as_slice()), (CoverType::Png, PNG));
}

#[test]
fn capa_de_epub_2_e_opf_com_doctype_e_utf_16() {
    let metadata = format!(r#"{METADATA}<meta name="cover" content="c"/>"#);
    let item = r#"<item id="c" href="./img/../img/capa%20um.png" media-type="image/png"/>"#;
    assert_eq!(cover(&package(&metadata, item)), Some((CoverType::Png, PNG.to_vec())));

    let doctype = opf(METADATA, COVER_ITEM).replace(
        "<package",
        "<!DOCTYPE package PUBLIC \"+//ISBN 0-9673008-1-9//DTD OEB 1.2 Package//EN\" \"http://x.invalid/p.dtd\">\n<package",
    );
    assert!(inspect(&zip(&book_with(doctype.as_bytes(), Vec::new()))).is_ok());

    let wide: Vec<u8> = std::iter::once(0xfeff_u16)
        .chain(opf(METADATA, COVER_ITEM).encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    let info = inspect(&zip(&book_with(&wide, Vec::new()))).expect("utf-16");
    assert_eq!(info.title, Some(Text::new("Memórias & Ensaios")));
}

#[test]
fn ausencia_de_capa_ou_titulo_nao_e_erro() {
    let info = inspect(&zip(&package("", ""))).expect("valid");
    assert_eq!(info, EpubInfo::default());

    for item in [
        r#"<item id="c" href="falta.png" media-type="image/png" properties="cover-image"/>"#,
        r#"<item id="c" href="../../fora.png" media-type="image/png" properties="cover-image"/>"#,
        r#"<item id="c" href="http://x.invalid/c.png" media-type="image/png" properties="cover-image"/>"#,
        r#"<item id="c" href="ch.xhtml" media-type="image/png" properties="cover-image"/>"#,
    ] {
        assert_eq!(cover(&package(METADATA, item)), None, "{item}");
    }
    let svg = with(stored(
        "OEBPS/img/capa um.png",
        b"<svg xmlns='http://www.w3.org/2000/svg'/>",
    ));
    assert_eq!(cover(&svg), None);
    let limits = Limits {
        cover_bytes: PNG.len() as u64 - 1,
        ..Limits::default()
    };
    let info = ZipEpubInspector::new(limits).inspect(&zip(&book())).expect("valid");
    assert_eq!(info.cover, None);
}

#[test]
fn arquivo_que_nao_e_epub_e_recusado() {
    assert_eq!(inspect(b"%PDF-1.7 isto nao e um zip"), Err(EpubError::NotEpub));
    assert_eq!(inspect(b""), Err(EpubError::NotEpub));
    assert_eq!(refused(&[stored("leiame.txt", b"oi")]), EpubError::NotEpub);
    let office = with(stored("mimetype", b"application/vnd.oasis.opendocument.text"));
    assert_eq!(refused(&office), EpubError::NotEpub);
    assert!(inspect(&zip(&without(book(), "mimetype"))).is_ok());
}

#[test]
fn epub_corrompido_e_recusado() {
    let whole = zip(&book());
    assert_eq!(inspect(&whole[..whole.len() / 2]), Err(EpubError::Corrupt));

    let mut damaged = deflated("OEBPS/ch.xhtml", b"conteudo do capitulo");
    damaged.crc ^= 1;
    assert_eq!(refused(&with(damaged)), EpubError::Corrupt);
    let mut short = deflated("OEBPS/ch.xhtml", b"conteudo do capitulo");
    short.data.truncate(3);
    assert_eq!(refused(&with(short)), EpubError::Corrupt);
    let mut renamed = stored("OEBPS/ch.xhtml", b"x");
    renamed.local_name = Some("OEBPS/zz.xhtml".to_owned());
    assert_eq!(refused(&with(renamed)), EpubError::Corrupt);

    assert_eq!(refused(&without(book(), "OEBPS/content.opf")), EpubError::Corrupt);
    assert_eq!(refused(&without(book(), "OEBPS/ch.xhtml")), EpubError::Corrupt);
    for broken in ["<package><metadata></package>", "<package>", "", "nada"] {
        let entries = book_with(broken.as_bytes(), Vec::new());
        assert_eq!(refused(&entries), EpubError::Corrupt, "{broken:?}");
    }
}

#[test]
fn bytes_alterados_nunca_derrubam_a_inspecao() {
    let whole = zip(&book());
    for index in 0..whole.len() {
        let _ = inspect(&whole[..index]);
        for mask in [0x01, 0xff] {
            let mut altered = whole.clone();
            altered[index] ^= mask;
            let _ = inspect(&altered);
        }
    }
}

fn encryption(algorithm: &str, uri: &str, key: &str) -> Entry {
    let xml = format!(
        r#"<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container" xmlns:enc="http://www.w3.org/2001/04/xmlenc#">
<enc:EncryptedData><enc:EncryptionMethod Algorithm="{algorithm}"/>{key}
<enc:CipherData><enc:CipherReference URI="{uri}"/></enc:CipherData></enc:EncryptedData></encryption>"#
    );
    deflated("META-INF/encryption.xml", xml.as_bytes())
}

const AES: &str = "http://www.w3.org/2001/04/xmlenc#aes128-cbc";
const IDPF: &str = "http://www.idpf.org/2008/embedding";
const ADOBE: &str = "http://ns.adobe.com/pdf/enc#RC";

#[test]
fn fonte_ofuscada_nao_e_drm() {
    for algorithm in [IDPF, ADOBE] {
        for uri in ["OEBPS/fontes/a%20b.otf", "OEBPS/fontes/sem-extensao"] {
            let item = r#"<item id="f" href="fontes/sem-extensao" media-type="application/vnd.ms-opentype"/>"#;
            let mut entries = package(METADATA, item);
            entries.push(encryption(algorithm, uri, ""));
            assert!(inspect(&zip(&entries)).is_ok(), "{algorithm} {uri}");
        }
    }
}

#[test]
fn epub_com_drm_e_recusado_com_o_esquema() {
    let adept = r#"<adept:rights xmlns:adept="http://ns.adobe.com/adept"/>"#;
    let adept_key = r#"<KeyInfo><resource xmlns="http://ns.adobe.com/adept">urn:x</resource></KeyInfo>"#;
    let lcp_key = r#"<KeyInfo><RetrievalMethod URI="license.lcpl#/encryption/content_key"/></KeyInfo>"#;
    let chapter = "OEBPS/ch.xhtml";
    let cases: [(Vec<Entry>, Drm); 8] = [
        (vec![stored("META-INF/rights.xml", adept.as_bytes())], Drm::AdobeAdept),
        (vec![encryption(AES, chapter, adept_key)], Drm::AdobeAdept),
        (
            vec![stored("META-INF/sinf.xml", b"<s/>"), encryption(AES, chapter, "")],
            Drm::AppleFairPlay,
        ),
        (vec![stored("META-INF/license.lcpl", b"{}")], Drm::ReadiumLcp),
        (vec![encryption(AES, chapter, lcp_key)], Drm::ReadiumLcp),
        (vec![encryption(AES, chapter, "")], Drm::Unknown),
        (vec![encryption(IDPF, chapter, "")], Drm::Unknown),
        (vec![stored("META-INF/rights.xml", b"<rights/>")], Drm::Unknown),
    ];

    for (extra, drm) in cases {
        let entries = book_with(opf(METADATA, COVER_ITEM).as_bytes(), extra);
        assert_eq!(refused(&entries), EpubError::Drm(drm));
    }
    let scrambled = replaced(
        book_with(b"\x8f\x02 cifrado", vec![encryption(AES, "OEBPS/content.opf", "")]),
        stored("mimetype", b"application/epub+zip"),
    );
    assert_eq!(refused(&scrambled), EpubError::Drm(Drm::Unknown));
}

#[test]
fn caminho_que_tenta_sair_e_recusado() {
    for name in [
        "../fora.txt",
        "OEBPS/../../fora.txt",
        "/abs.txt",
        "C:/abs.txt",
        "c:abs.txt",
        "OEBPS\\fora.txt",
        "..",
        "a\u{0}b",
    ] {
        assert_eq!(refused(&with(stored(name, b"x"))), EpubError::UnsafePath, "{name:?}");
    }
    let escaping = CONTAINER.replace("OEBPS/content.opf", "../content.opf");
    let entries = with(stored("META-INF/container.xml", escaping.as_bytes()));
    assert_eq!(refused(&entries), EpubError::UnsafePath);
}

#[test]
fn entradas_repetidas_ou_sobrepostas_sao_recusadas() {
    let mut twice = book();
    twice.push(stored("OEBPS/ch.xhtml", b"outro"));
    assert_eq!(refused(&twice), EpubError::OverlappingEntries);

    let mut entries = book();
    entries.push(stored("a.txt", b"x"));
    let aliased = zip_aliasing(&entries, &[entries.len() - 1]);
    assert_eq!(inspect(&aliased), Err(EpubError::OverlappingEntries));
}

#[test]
fn bomba_zip_e_recusada_pela_medida_real() {
    let zeros = vec![0; 5 * 1024 * 1024];
    let bomb = deflated("OEBPS/bomba.bin", &zeros);
    assert_eq!(refused(&with(bomb.clone())), EpubError::LimitExceeded);

    let lying = Entry { declared: 100, ..bomb };
    let limits = Limits {
        entry_bytes: 1024 * 1024,
        ..Limits::default()
    };
    let inspector = ZipEpubInspector::new(limits);
    assert_eq!(inspector.inspect(&zip(&with(lying))), Err(EpubError::LimitExceeded));

    let small = deflated("OEBPS/pequeno.bin", &vec![0; 900 * 1024]);
    assert!(inspect(&zip(&with(small))).is_ok());
}

#[test]
fn limites_de_arquivo_entradas_e_total() {
    let whole = zip(&book());
    let check = |limits| ZipEpubInspector::new(limits).inspect(&whole);
    let base = Limits::default();
    let declared: u64 = book().iter().map(|entry| u64::from(entry.declared)).sum();

    let file = Limits {
        file_bytes: whole.len() as u64 - 1,
        ..base
    };
    assert_eq!(check(file), Err(EpubError::FileTooLarge));
    assert_eq!(check(Limits { entries: 4, ..base }), Err(EpubError::LimitExceeded));
    let total = |total_bytes| Limits { total_bytes, ..base };
    assert_eq!(check(total(declared - 1)), Err(EpubError::LimitExceeded));
    assert!(check(total(declared)).is_ok());
    assert!(check(Limits { entries: 5, ..base }).is_ok());
    assert_eq!(
        (
            base.file_bytes,
            base.entries,
            base.entry_bytes,
            base.total_bytes,
            base.ratio
        ),
        (200 << 20, 10_000, 64 << 20, 512 << 20, 200)
    );
}

#[test]
fn recursos_de_zip_fora_do_esperado_sao_recusados() {
    let mut encrypted = stored("a.txt", b"x");
    encrypted.flags = 1;
    assert_eq!(refused(&with(encrypted)), EpubError::Unsupported);
    let mut bzip = stored("a.txt", b"x");
    bzip.method = 12;
    assert_eq!(refused(&with(bzip)), EpubError::Unsupported);
    let zip64 = Entry {
        declared: u32::MAX,
        ..stored("a.txt", b"x")
    };
    assert_eq!(refused(&with(zip64)), EpubError::Unsupported);
}

#[test]
fn xml_com_entidades_ou_profundidade_excessiva_e_recusado() {
    let laughs = r#"<?xml version="1.0"?><!DOCTYPE package [<!ENTITY a "ha"><!ENTITY b "&a;&a;&a;&a;&a;&a;&a;&a;">]>"#;
    let external = r#"<!DOCTYPE package [<!ENTITY x SYSTEM "file:///C:/Windows/win.ini">]>"#;
    for (doctype, used) in [(laughs, "&b;"), (external, "&x;"), ("", "&indefinida;")] {
        let body = opf(&format!("<dc:title>{used}</dc:title>"), "");
        let body = body.replace(r#"<?xml version="1.0" encoding="utf-8"?>"#, doctype);
        assert_eq!(
            refused(&book_with(body.as_bytes(), Vec::new())),
            EpubError::Corrupt,
            "{used}"
        );
        let attribute = opf("", &format!(r#"<item id="{used}" href="a"/>"#));
        assert_eq!(
            refused(&book_with(attribute.as_bytes(), Vec::new())),
            EpubError::Corrupt
        );
    }
    let deep = opf(&format!("{}{}", "<a>".repeat(70), "</a>".repeat(70)), "");
    assert_eq!(
        refused(&book_with(deep.as_bytes(), Vec::new())),
        EpubError::LimitExceeded
    );
    let limits = Limits {
        xml_bytes: 100,
        ..Limits::default()
    };
    let inspector = ZipEpubInspector::new(limits);
    assert_eq!(inspector.inspect(&zip(&book())), Err(EpubError::LimitExceeded));
}

#[test]
fn motivo_da_recusa_e_claro_e_depuracao_nao_vaza_o_livro() {
    let drm = EpubError::Drm(Drm::AppleFairPlay).to_string();
    assert_eq!(
        drm,
        "o livro é protegido por DRM (Apple FairPlay) e não pode ser aberto"
    );
    let info = inspect(&zip(&book())).expect("valid");
    let shown = format!("{info:?}");
    assert!(!shown.contains("Ensaios") && !shown.contains("Autora"), "{shown}");
}
