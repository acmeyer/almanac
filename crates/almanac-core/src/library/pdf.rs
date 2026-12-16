//! Reading PDFs with PDFium, which ships next to Almanac (see engine/fetch-pdfium.sh).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{Context, Result, anyhow, bail};
use pdfium_render::prelude::*;

use super::extract::Extracted;

fn library_name() -> String {
    if cfg!(target_os = "macos") {
        "libpdfium.dylib".into()
    } else if cfg!(windows) {
        "pdfium.dll".into()
    } else {
        "libpdfium.so".into()
    }
}

fn library_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("ALMANAC_PDFIUM") {
        return Some(PathBuf::from(p));
    }
    // Test binaries sit too deep in target/ to find engine/bin from where they are.
    #[cfg(test)]
    {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../engine/bin").join(library_name());
        if p.is_file() {
            return Some(p);
        }
    }
    crate::bundle::find(&[library_name()])
}

fn pdfium() -> Result<&'static Pdfium> {
    static PDFIUM: OnceLock<std::result::Result<Pdfium, String>> = OnceLock::new();
    PDFIUM
        .get_or_init(|| {
            let path = library_path().ok_or_else(|| format!("{} isn't installed next to Almanac", library_name()))?;
            let bindings = Pdfium::bind_to_library(&path).map_err(|e| format!("loading {}: {e}", path.display()))?;
            Ok(Pdfium::new(bindings))
        })
        .as_ref()
        .map_err(|e| anyhow!("Can't read PDFs: {e}"))
}

pub fn available() -> bool {
    pdfium().is_ok()
}

/// The text of every page, each page starting a new paragraph. Scanned pages (images with
/// no text layer) come out empty; reading those needs OCR, which is planned.
pub fn extract(path: &Path) -> Result<Extracted> {
    let doc = open(path)?;
    let text: String = pages(&doc)?.concat();
    Ok(Extracted { title: title(&doc), text })
}

/// The page (from 1) a passage of a PDF's text starts on, found by its first words.
pub fn page_of(path: &Path, passage: &str) -> Result<Option<usize>> {
    let doc = open(path)?;
    Ok(find_page(&pages(&doc)?, passage))
}

/// Words only, lowercase, one space apart: the same text from a page and from a passage
/// (which may be reflowed or have its markup changed) compare equal.
fn plain_words(text: &str) -> String {
    let words: Vec<String> =
        text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    words.join(" ")
}

fn find_page(pages: &[String], passage: &str) -> Option<usize> {
    let pages: Vec<String> = pages.iter().map(|p| plain_words(p)).collect();
    let words: Vec<&str> = passage.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    // The first dozen words, then fewer: a passage's first line may run across a page break.
    for n in [12, 8, 5] {
        if words.len() < n.min(5) {
            break;
        }
        let needle = plain_words(&words[..n.min(words.len())].join(" "));
        if let Some(i) = pages.iter().position(|p| p.contains(&needle)) {
            return Some(i + 1);
        }
    }
    None
}

/// A chapter of a PDF: its title in the outline, its first page (from 1) and its text.
pub struct Chapter {
    pub title: String,
    pub page: usize,
    pub text: String,
}

/// The PDF's title and its text by chapter: one chapter per top-level entry of its outline
/// (or per entry under a lone top-level one), running to the next, or per entry of `given`
/// (first page from 1, title) when there are any. Pages before the first chapter (cover,
/// title page) make a chapter with no title, as does a PDF with no outline.
pub fn chapters(path: &Path, given: &[(usize, String)]) -> Result<(String, Vec<Chapter>)> {
    let doc = open(path)?;
    let texts = pages(&doc)?;
    // (first page from 0, title), in page order; entries without a page are skipped, and of
    // entries starting on the same page the first is kept.
    let mut starts: Vec<(usize, String)> = if given.is_empty() {
        let mut top = level(doc.bookmarks().root());
        while top.len() == 1 && top[0].children_len() > 0 {
            top = level(top[0].first_child());
        }
        top.iter()
            .filter_map(|b| {
                let page = b.destination()?.page_index().ok()? as usize;
                Some((page, b.title().unwrap_or_default().trim().to_owned()))
            })
            .collect()
    } else {
        given.iter().filter(|(page, _)| *page > 0).map(|(page, t)| (page - 1, t.trim().to_owned())).collect()
    };
    starts.retain(|(page, _)| *page < texts.len());
    starts.sort_by_key(|(page, _)| *page);
    starts.dedup_by_key(|(page, _)| *page);
    if starts.first().is_none_or(|(page, _)| *page > 0) {
        starts.insert(0, (0, String::new()));
    }
    let mut out = Vec::new();
    for (i, (first, name)) in starts.iter().enumerate() {
        let end = starts.get(i + 1).map_or(texts.len(), |(p, _)| *p);
        let text = texts[*first..end].concat();
        if !text.trim().is_empty() {
            out.push(Chapter { title: name.clone(), page: first + 1, text });
        }
    }
    Ok((title(&doc), out))
}

/// A bookmark and the ones after it at its level. (`iter_siblings` leaves out the bookmark it
/// starts from.)
fn level<'a>(first: Option<PdfBookmark<'a>>) -> Vec<PdfBookmark<'a>> {
    std::iter::successors(first, |b| b.next_sibling()).collect()
}

fn open(path: &Path) -> Result<PdfDocument<'static>> {
    pdfium()?.load_pdf_from_file(path, None).map_err(|e| match e {
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
            anyhow!("the PDF is password-protected")
        }
        other => anyhow!("unreadable PDF: {other}"),
    })
}

fn title(doc: &PdfDocument<'_>) -> String {
    doc.metadata().get(PdfDocumentMetadataTagType::Title).map(|t| t.value().trim().to_owned()).unwrap_or_default()
}

/// Each page's text, reflowed, ending in a paragraph break; empty for a page with none.
/// Fails when no page has text.
fn pages(doc: &PdfDocument<'_>) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for page in doc.pages().iter() {
        let text = page.text().context("reading a page")?.all();
        let text = text.trim();
        out.push(if text.is_empty() { String::new() } else { reflow(&leaders(text)) + "\n\n" });
    }
    if out.iter().all(|t| t.is_empty()) {
        bail!("no text layer (a scanned PDF?)");
    }
    Ok(out)
}

/// Tables of contents join entries to page numbers with rows of dots; one is enough.
fn leaders(page: &str) -> String {
    static DOTS: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?:\. ?){4,}|…{2,}").unwrap());
    DOTS.replace_all(page, " … ").into_owned()
}

/// PDF text comes as one line per printed line. Joins lines into paragraphs where a line runs
/// on (no sentence end, next line starts lowercase), so passages cut on real paragraphs.
fn reflow(page: &str) -> String {
    let lines: Vec<&str> = page.lines().map(str::trim_end).collect();
    let mut out = String::with_capacity(page.len());
    for (i, line) in lines.iter().enumerate() {
        out.push_str(line);
        let Some(next) = lines.get(i + 1) else { break };
        let ends_sentence = line.ends_with(['.', ':', '?', '!', ';']) || line.trim().is_empty();
        let next_continues = next.chars().next().is_some_and(|c| c.is_lowercase());
        if line.ends_with('-') && next_continues {
            out.pop();
        } else if !ends_sentence && next_continues {
            out.push(' ');
        } else if line.trim().is_empty() || next.trim().is_empty() {
            out.push('\n');
        } else {
            out.push_str("\n\n");
        }
    }
    out
}

/// A small PDF for tests: a cover page, then one page per chapter, with an outline of the
/// chapters.
#[cfg(test)]
pub(crate) fn test_pdf(cover: &str, chapters: &[(&str, &str)]) -> Vec<u8> {
    let pages = 1 + chapters.len();
    // Objects: 1 catalog, 2 pages, 3 outline, 4 font, then each page and its contents, then
    // each outline entry.
    let page_obj = |i: usize| 5 + 2 * i;
    let entry_obj = |i: usize| 5 + 2 * pages + i;
    let mut objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R /Outlines 3 0 R >>".into(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {pages} >>",
            (0..pages).map(|i| format!("{} 0 R", page_obj(i))).collect::<Vec<_>>().join(" ")
        ),
        format!(
            "<< /Type /Outlines /First {} 0 R /Last {} 0 R /Count {} >>",
            entry_obj(0),
            entry_obj(chapters.len() - 1),
            chapters.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ];
    let texts: Vec<&str> = std::iter::once(cover).chain(chapters.iter().map(|c| c.1)).collect();
    for (i, text) in texts.iter().enumerate() {
        objs.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R /Resources << /Font << /F1 4 0 R >> >> >>",
            page_obj(i) + 1
        ));
        let stream = format!("BT /F1 12 Tf 72 720 Td ({text}) Tj ET");
        objs.push(format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()));
    }
    for (i, (title, _)) in chapters.iter().enumerate() {
        let mut entry = format!("<< /Title ({title}) /Parent 3 0 R /Dest [{} 0 R /Fit]", page_obj(i + 1));
        if i > 0 {
            entry += &format!(" /Prev {} 0 R", entry_obj(i - 1));
        }
        if i + 1 < chapters.len() {
            entry += &format!(" /Next {} 0 R", entry_obj(i + 1));
        }
        objs.push(entry + " >>");
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for off in offsets {
        out.extend(format!("{off:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_page_a_passage_starts_on() {
        let pages = [
            "Contents\n\nWater … 2\n\n".to_owned(),
            "Boil water for one minute, or three\nminutes above 6,500 feet. Let it cool.\n\n".to_owned(),
            "Gather tinder before you strike a match.".to_owned(),
        ];
        // Reflowed into one paragraph, and with markup, it's still found.
        assert_eq!(find_page(&pages, "**Boil water** for one minute, or three minutes above 6,500 feet."), Some(2));
        assert_eq!(find_page(&pages, "Gather tinder before you strike a match."), Some(3));
        assert_eq!(find_page(&pages, "Nothing like this is in the book at all."), None);
        assert_eq!(find_page(&pages, "Hi"), None);
    }

    #[test]
    fn reads_a_pdf_by_chapter() {
        if !available() {
            eprintln!("PDFium isn't installed (engine/fetch-pdfium.sh): skipped");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.pdf");
        std::fs::write(&path, test_pdf("Field Guide", &[("1 Water", "Boil water."), ("2 Fire", "Gather tinder.")]))
            .unwrap();
        let got = |given: &[(usize, String)]| -> Vec<(String, usize, String)> {
            let (_, chapters) = chapters(&path, given).unwrap();
            chapters.into_iter().map(|c| (c.title, c.page, c.text.trim().to_owned())).collect()
        };
        let row = |t: &str, p: usize, x: &str| (t.to_owned(), p, x.to_owned());
        assert_eq!(
            got(&[]),
            [row("", 1, "Field Guide"), row("1 Water", 2, "Boil water."), row("2 Fire", 3, "Gather tinder.")]
        );
        // Chapters given by page take the outline's place; pages past the end are ignored.
        assert_eq!(
            got(&[(2, "Water and fire".into()), (9, "Missing".into())]),
            [row("", 1, "Field Guide"), row("Water and fire", 2, "Boil water.\n\nGather tinder.")]
        );
        // Read whole, it's every page.
        let whole = extract(&path).unwrap().text;
        assert!(whole.contains("Field Guide") && whole.contains("Gather tinder."), "{whole:?}");
    }

    #[test]
    fn reflow_joins_runs_and_keeps_breaks() {
        let page = "Boil water for one\nminute before drinking.\nStore it covered.\nUse a clean contain-\ner always.";
        let r = reflow(page);
        assert!(r.contains("Boil water for one minute before drinking."));
        assert!(r.contains("\n\nStore it covered."));
        assert!(r.contains("clean container always."));
        assert_eq!(leaders("Water ........ 1-5\nFire . . . . . 2"), "Water  … 1-5\nFire  … 2");
    }
}
