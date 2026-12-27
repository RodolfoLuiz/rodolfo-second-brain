use std::io::Write;

use flate2::Compression;
use flate2::write::ZlibEncoder;

use crate::archive::{CONTAINER, Entry, crc, deflated, stored, zip};

fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    png.extend(u32::try_from(data.len()).expect("size").to_be_bytes());
    let mut body = kind.to_vec();
    body.extend(data);
    png.extend(&body);
    png.extend(crc(&body).to_be_bytes());
}

pub fn png(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
    let mut rows = Vec::new();
    for y in 0..height {
        rows.push(0);
        for x in 0..width {
            let band = (x + y) % 80 < 12;
            rows.extend(if band { [255, 255, 255] } else { rgb });
        }
    }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&rows).expect("deflate");
    let mut header = Vec::new();
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut png, b"IHDR", &header);
    chunk(&mut png, b"IDAT", &encoder.finish().expect("deflate"));
    chunk(&mut png, b"IEND", &[]);
    png
}

pub fn page(title: &str, body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
         <html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>{title}</title></head>\
         <body>{body}</body></html>"
    )
}

pub fn book(title: &str, author: &str, chapters: &[(&str, String)], extra: Vec<(Entry, &str)>) -> Vec<u8> {
    packaged(title, author, chapters, extra, None)
}

// Puts one of the extra documents at the start of the reading order.
pub fn opening_with(title: &str, author: &str, extra: Vec<(Entry, &str)>, first: &str) -> Vec<u8> {
    packaged(title, author, &[], extra, Some(first))
}

fn packaged(
    title: &str,
    author: &str,
    chapters: &[(&str, String)],
    extra: Vec<(Entry, &str)>,
    first: Option<&str>,
) -> Vec<u8> {
    let mut items = String::from(
        "<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\
         <item id=\"cover\" href=\"cover.png\" media-type=\"image/png\" properties=\"cover-image\"/>",
    );
    let mut spine = String::new();
    let mut links = String::new();
    let mut entries = vec![
        stored("mimetype", b"application/epub+zip"),
        deflated("META-INF/container.xml", CONTAINER.as_bytes()),
        stored("OEBPS/cover.png", &png(200, 300, [5, 80, 174])),
    ];
    for (index, (name, body)) in chapters.iter().enumerate() {
        let file = format!("c{index}.xhtml");
        items.push_str(&format!(
            "<item id=\"c{index}\" href=\"{file}\" media-type=\"application/xhtml+xml\"/>"
        ));
        spine.push_str(&format!("<itemref idref=\"c{index}\"/>"));
        links.push_str(&format!("<li><a href=\"{file}\">{name}</a></li>"));
        let content = page(name, &format!("<h1>{name}</h1>{body}"));
        entries.push(deflated(&format!("OEBPS/{file}"), content.as_bytes()));
    }
    for (index, (entry, media_type)) in extra.into_iter().enumerate() {
        let href = entry.name.trim_start_matches("OEBPS/").to_owned();
        items.push_str(&format!(
            "<item id=\"x{index}\" href=\"{href}\" media-type=\"{media_type}\"/>"
        ));
        if first == Some(href.as_str()) {
            spine.push_str(&format!("<itemref idref=\"x{index}\"/>"));
            links.push_str(&format!("<li><a href=\"{href}\">{title}</a></li>"));
        }
        entries.push(entry);
    }
    let nav = page(
        "Sumário",
        &format!("<nav xmlns:epub=\"http://www.idpf.org/2007/ops\" epub:type=\"toc\"><ol>{links}</ol></nav>"),
    );
    let package = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
         <package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"u\">\
         <metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"u\">{title}</dc:identifier>\
         <dc:title>{title}</dc:title><dc:creator>{author}</dc:creator><dc:language>pt-BR</dc:language></metadata>\
         <manifest>{items}</manifest><spine>{spine}</spine></package>"
    );
    entries.push(deflated("OEBPS/nav.xhtml", nav.as_bytes()));
    entries.push(deflated("OEBPS/content.opf", package.as_bytes()));
    zip(&entries)
}

pub const TITLE: &str = "Otimização para Aprendizado";
pub const AUTHOR: &str = "Autora Sintética";
pub const PHRASE: &str = "O gradiente aponta a direção de maior crescimento.";

fn paragraphs(chapter: usize, count: usize) -> String {
    (1..=count)
        .map(|n| {
            format!(
                "<p>Parágrafo {n} do capítulo {chapter}: a taxa de aprendizado controla o tamanho de cada passo, \
                 e um valor grande demais faz a perda oscilar em vez de diminuir com o tempo.</p>"
            )
        })
        .collect()
}

pub fn novel() -> Vec<u8> {
    let rich = "<p>A tabela resume os métodos.</p>\
        <table border=\"1\"><tr><th>Método</th><th>Passo</th><th>Memória</th></tr>\
        <tr><td>SGD</td><td>fixo</td><td>nenhuma</td></tr><tr><td>Adam</td><td>adaptativo</td><td>dois momentos</td></tr></table>\
        <pre><code>for passo in range(1000):\n    pesos -= taxa * gradiente(pesos)  # atualização simples com uma linha bem comprida de comentário</code></pre>\
        <p><img src=\"figura.png\" alt=\"Curva de perda\"/></p>\
        <p>A atualização é <math xmlns=\"http://www.w3.org/1998/Math/MathML\"><mrow><msub><mi>w</mi><mrow><mi>t</mi><mo>+</mo><mn>1</mn></mrow></msub>\
        <mo>=</mo><msub><mi>w</mi><mi>t</mi></msub><mo>−</mo><mi>η</mi><mo>∇</mo><mi>L</mi></mrow></math>.</p>\
        <p>Leia a <a href=\"https://example.org/referencia?tema=gradiente\">referência externa</a>.</p>";
    let figure = stored("OEBPS/figura.png", &png(320, 120, [87, 96, 106]));
    book(
        TITLE,
        AUTHOR,
        &[
            ("Descida do gradiente", format!("<p>{PHRASE}</p>{}", paragraphs(1, 30))),
            ("Tabelas, código e fórmulas", format!("{rich}{}", paragraphs(2, 8))),
            (
                "Convergência",
                format!(
                    "{}<p>A convexidade garante um mínimo global.</p>{}",
                    paragraphs(3, 20),
                    paragraphs(4, 4)
                ),
            ),
        ],
        vec![(figure, "image/png")],
    )
}
