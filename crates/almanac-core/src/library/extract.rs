//! Getting plain text (with `#` headings where the format has them) out of documents.

use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result, bail};
use quick_xml::events::Event;

#[derive(Debug, Clone)]
pub struct Extracted {
    pub title: String,
    pub text: String,
}

/// File types Almanac can read, by extension.
pub fn kind(path: &Path) -> Option<Kind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "md" | "markdown" | "mdx" | "txt" | "text" | "rst" | "org" | "adoc" | "tex" => Kind::Text,
        "html" | "htm" | "xhtml" => Kind::Html,
        "docx" => Kind::Docx,
        "epub" => Kind::Epub,
        "pdf" => Kind::Pdf,
        e if CODE_AND_DATA.contains(&e) => Kind::Text,
        _ => return None,
    })
}

const CODE_AND_DATA: &[&str] = &[
    "csv",
    "tsv",
    "json",
    "jsonl",
    "yaml",
    "yml",
    "toml",
    "ini",
    "cfg",
    "conf",
    "xml",
    "log",
    "sql",
    "rs",
    "py",
    "js",
    "mjs",
    "cjs",
    "ts",
    "tsx",
    "jsx",
    "go",
    "c",
    "h",
    "cc",
    "cpp",
    "hpp",
    "java",
    "kt",
    "swift",
    "rb",
    "php",
    "cs",
    "sh",
    "bash",
    "zsh",
    "fish",
    "ps1",
    "lua",
    "r",
    "jl",
    "scala",
    "hs",
    "ex",
    "exs",
    "erl",
    "clj",
    "dart",
    "vue",
    "svelte",
    "css",
    "scss",
    "gradle",
    "cmake",
    "mk",
    "dockerfile",
    "nix",
    "zig",
    "el",
    "vim",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Html,
    Docx,
    Epub,
    Pdf,
}

pub fn extract(path: &Path) -> Result<Extracted> {
    let kind = kind(path).context("not a file type Almanac can read")?;
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut out = match kind {
        Kind::Text => {
            let bytes = std::fs::read(path)?;
            if bytes.iter().take(8192).any(|&b| b == 0) {
                bail!("looks like a binary file");
            }
            let text = String::from_utf8_lossy(&bytes).to_string();
            let title = first_heading(&text).unwrap_or_default();
            Extracted { title, text }
        }
        Kind::Html => {
            let bytes = std::fs::read(path)?;
            html(&bytes)?
        }
        Kind::Docx => docx(path)?,
        Kind::Epub => epub(path)?,
        Kind::Pdf => crate::library::pdf::extract(path)?,
    };
    if out.title.trim().is_empty() {
        out.title = stem;
    }
    out.title = out.title.trim().chars().take(200).collect();
    Ok(out)
}

fn first_heading(text: &str) -> Option<String> {
    text.lines().take(40).find_map(|l| l.strip_prefix("# ").map(|h| h.trim().to_owned())).filter(|h| !h.is_empty())
}

pub fn html(bytes: &[u8]) -> Result<Extracted> {
    let title = html_title(bytes);
    let text =
        html2text::config::plain().no_link_wrapping().string_from_read(bytes, 100_000).context("reading HTML")?;
    let text = tidy(&text);
    let title = title.or_else(|| first_heading(&text)).unwrap_or_default();
    Ok(Extracted { title, text })
}

fn html_title(bytes: &[u8]) -> Option<String> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(65536)]);
    let lower = head.to_ascii_lowercase();
    let start = lower.find("<title")?;
    let open_end = lower[start..].find('>')? + start + 1;
    let end = lower[open_end..].find("</title>")? + open_end;
    let title = decode_entities(head[open_end..end].trim());
    (!title.is_empty()).then_some(title)
}

fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
}

/// Collapses runs of blank lines and trailing spaces.
fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_owned()
}

fn zip_text(archive: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Result<String> {
    let mut file = archive.by_name(name).with_context(|| format!("{name} is missing"))?;
    let mut s = String::new();
    file.read_to_string(&mut s)?;
    Ok(s)
}

fn zip_bytes(archive: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Result<Vec<u8>> {
    let mut file = archive.by_name(name).with_context(|| format!("{name} is missing"))?;
    let mut v = Vec::new();
    file.read_to_end(&mut v)?;
    Ok(v)
}

fn local_name(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn attr(e: &quick_xml::events::BytesStart<'_>, key: &str) -> Option<String> {
    e.attributes().flatten().find(|a| local_name(a.key.as_ref()) == key).map(|a| {
        a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map(|v| v.to_string())
            .unwrap_or_else(|_| a.value.to_string())
    })
}

/// Word documents: paragraphs in order, headings marked with `#`.
pub fn docx(path: &Path) -> Result<Extracted> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path)?).context("not a valid .docx")?;
    let xml = zip_text(&mut archive, "word/document.xml")?;
    let title = zip_text(&mut archive, "docProps/core.xml").ok().and_then(|core| xml_element_text(&core, "title"));

    let mut reader = quick_xml::Reader::from_str(&xml);
    let mut out = String::new();
    let mut para = String::new();
    let mut level = 0usize;
    let mut in_text = false;
    loop {
        match reader.read_event()? {
            Event::Start(e) | Event::Empty(e) if local_name(e.name().as_ref()) == "p" => {
                para.clear();
                level = 0;
            }
            Event::Start(e) | Event::Empty(e) if local_name(e.name().as_ref()) == "pStyle" => {
                let style = attr(&e, "val").unwrap_or_default().to_ascii_lowercase();
                if let Some(n) = style.strip_prefix("heading") {
                    level = n.trim().parse().unwrap_or(1).clamp(1, 6);
                } else if style == "title" {
                    level = 1;
                }
            }
            Event::Start(e) if local_name(e.name().as_ref()) == "t" => in_text = true,
            Event::End(e) if local_name(e.name().as_ref()) == "t" => in_text = false,
            Event::Empty(e) if local_name(e.name().as_ref()) == "tab" => para.push('\t'),
            Event::Empty(e) if matches!(local_name(e.name().as_ref()), "br" | "cr") => para.push('\n'),
            Event::Text(t) if in_text => para.push_str(&t.xml10_content()),
            Event::GeneralRef(r) if in_text => match r.resolve_char_ref() {
                Ok(Some(c)) => para.push(c),
                _ => para.push_str(&decode_entities(&format!("&{};", r.into_inner()))),
            },
            Event::End(e) if local_name(e.name().as_ref()) == "p" => {
                let text = para.trim();
                if !text.is_empty() {
                    if level > 0 {
                        out.push_str(&"#".repeat(level));
                        out.push(' ');
                    }
                    out.push_str(text);
                    out.push_str("\n\n");
                }
                para.clear();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let text = out.trim().to_owned();
    let title = title.or_else(|| first_heading(&text)).unwrap_or_default();
    Ok(Extracted { title, text })
}

fn xml_element_text(xml: &str, name: &str) -> Option<String> {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut inside = false;
    let mut text = String::new();
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) if local_name(e.name().as_ref()) == name => inside = true,
            Event::Text(t) if inside => text.push_str(&t.xml10_content()),
            Event::End(e) if local_name(e.name().as_ref()) == name => break,
            Event::Eof => break,
            _ => {}
        }
    }
    let text = text.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// EPUB books: the chapters in reading order.
pub fn epub(path: &Path) -> Result<Extracted> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path)?).context("not a valid .epub")?;
    let container = zip_text(&mut archive, "META-INF/container.xml")?;
    let opf_path = {
        let mut reader = quick_xml::Reader::from_str(&container);
        let mut found = None;
        loop {
            match reader.read_event()? {
                Event::Start(e) | Event::Empty(e) if local_name(e.name().as_ref()) == "rootfile" => {
                    found = attr(&e, "full-path");
                    break;
                }
                Event::Eof => break,
                _ => {}
            }
        }
        found.context("the book has no table of contents (OPF)")?
    };
    let opf = zip_text(&mut archive, &opf_path)?;
    let base = match opf_path.rfind('/') {
        Some(i) => &opf_path[..=i],
        None => "",
    };
    let title = xml_element_text(&opf, "title");

    let mut manifest = std::collections::HashMap::new();
    let mut spine = Vec::new();
    let mut reader = quick_xml::Reader::from_str(&opf);
    loop {
        match reader.read_event()? {
            Event::Start(e) | Event::Empty(e) => match local_name(e.name().as_ref()) {
                "item" => {
                    if let (Some(id), Some(href)) = (attr(&e, "id"), attr(&e, "href")) {
                        manifest.insert(id, href);
                    }
                }
                "itemref" => {
                    if let Some(id) = attr(&e, "idref") {
                        spine.push(id);
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    let mut out = String::new();
    for id in spine {
        let Some(href) = manifest.get(&id) else { continue };
        let href = href.split('#').next().unwrap_or(href);
        let name = format!("{base}{}", percent_decode(href));
        let Ok(bytes) = zip_bytes(&mut archive, &name) else { continue };
        if let Ok(chapter) = html(&bytes)
            && !chapter.text.trim().is_empty()
        {
            out.push_str(&chapter.text);
            out.push_str("\n\n");
        }
    }
    if out.trim().is_empty() {
        bail!("no readable text in this book");
    }
    Ok(Extracted { title: title.unwrap_or_default(), text: out.trim().to_owned() })
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_zip(path: &Path, files: &[(&str, &str)]) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, body) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn reads_html_with_title_and_headings() {
        let e = html(b"<html><head><title>Water &amp; You</title></head><body><h1>Boil</h1><p>Boil water for one minute.</p></body></html>").unwrap();
        assert_eq!(e.title, "Water & You");
        assert!(e.text.contains("# Boil"), "{}", e.text);
        assert!(e.text.contains("Boil water for one minute."));
    }

    #[test]
    fn reads_docx() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.docx");
        write_zip(
            &p,
            &[
                (
                    "word/document.xml",
                    r#"<?xml version="1.0"?><w:document xmlns:w="x"><w:body>
                <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Generator</w:t></w:r></w:p>
                <w:p><w:r><w:t xml:space="preserve">Run it </w:t></w:r><w:r><w:t>outside &amp; far away.</w:t></w:r></w:p>
                <w:p/>
                </w:body></w:document>"#,
                ),
                (
                    "docProps/core.xml",
                    r#"<cp:coreProperties xmlns:cp="c" xmlns:dc="d"><dc:title>Manual</dc:title></cp:coreProperties>"#,
                ),
            ],
        );
        let e = docx(&p).unwrap();
        assert_eq!(e.title, "Manual");
        assert_eq!(e.text, "# Generator\n\nRun it outside & far away.");
    }

    #[test]
    fn reads_epub_in_spine_order() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("b.epub");
        write_zip(
            &p,
            &[
                (
                    "META-INF/container.xml",
                    r#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#,
                ),
                (
                    "OEBPS/content.opf",
                    r#"<package><metadata><dc:title xmlns:dc="d">Field Guide</dc:title></metadata>
                <manifest><item id="c2" href="ch%202.xhtml"/><item id="c1" href="ch1.xhtml"/></manifest>
                <spine><itemref idref="c1"/><itemref idref="c2"/></spine></package>"#,
                ),
                ("OEBPS/ch1.xhtml", "<html><body><h1>One</h1><p>First.</p></body></html>"),
                ("OEBPS/ch 2.xhtml", "<html><body><h1>Two</h1><p>Second.</p></body></html>"),
            ],
        );
        let e = epub(&p).unwrap();
        assert_eq!(e.title, "Field Guide");
        let one = e.text.find("First.").unwrap();
        let two = e.text.find("Second.").unwrap();
        assert!(one < two);
    }
}
