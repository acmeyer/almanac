//! Cutting a document into passages of about 1,500 characters on paragraph boundaries,
//! each tagged with the nearest heading above it. (After survival-llm's passages.py.)

pub const TARGET: usize = 1500;
const HARD: usize = 3000;

#[derive(Debug, Clone, PartialEq)]
pub struct Passage {
    pub heading: String,
    pub text: String,
}

pub fn split(text: &str) -> Vec<Passage> {
    let mut out = Vec::new();
    let mut buf: Vec<String> = Vec::new();
    let mut size = 0usize;
    let mut heading = String::new();
    let mut buf_heading = String::new();

    let flush = |buf: &mut Vec<String>, size: &mut usize, buf_heading: &str, out: &mut Vec<Passage>| {
        if !buf.is_empty() {
            out.push(Passage { heading: buf_heading.to_owned(), text: buf.join("\n\n") });
            buf.clear();
            *size = 0;
        }
    };

    for para in paragraphs(text) {
        if para.starts_with('#') {
            if !buf.is_empty() && size > 200 {
                flush(&mut buf, &mut size, &buf_heading, &mut out);
            }
            heading = para.trim_start_matches('#').trim().to_owned();
            if buf.is_empty() {
                buf_heading = heading.clone();
            }
            size += para.len() + 2;
            buf.push(para);
            continue;
        }
        for piece in cut_long(&para) {
            if !buf.is_empty() && size + piece.len() > TARGET {
                flush(&mut buf, &mut size, &buf_heading, &mut out);
                buf_heading = heading.clone();
            }
            size += piece.len() + 2;
            buf.push(piece);
        }
    }
    flush(&mut buf, &mut size, &buf_heading, &mut out);
    out
}

/// Paragraphs: text between blank lines, trimmed. Very long runs of single-spaced lines
/// (code, logs, tables) are grouped into chunks of lines so they still cut cleanly.
fn paragraphs(text: &str) -> Vec<String> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = Vec::new();
    for block in text.split("\n\n") {
        let block = block.trim_matches('\n');
        if block.trim().is_empty() {
            continue;
        }
        if block.len() <= HARD {
            out.push(block.trim().to_owned());
            continue;
        }
        let mut chunk = String::new();
        for line in block.lines() {
            if !chunk.is_empty() && chunk.len() + line.len() > TARGET {
                out.push(std::mem::take(&mut chunk).trim().to_owned());
            }
            chunk.push_str(line);
            chunk.push('\n');
        }
        if !chunk.trim().is_empty() {
            out.push(chunk.trim().to_owned());
        }
    }
    out
}

/// A paragraph longer than the hard limit, cut at sentence ends (or anywhere, if it has none).
fn cut_long(para: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut rest = para;
    while rest.len() > HARD {
        let window = floor_char(rest, HARD);
        let start = floor_char(rest, TARGET / 2);
        let cut = rest[start..window].rfind(". ").map(|i| start + i + 1).unwrap_or(window);
        pieces.push(rest[..cut].trim().to_owned());
        rest = rest[cut..].trim_start();
    }
    pieces.push(rest.trim().to_owned());
    pieces
}

fn floor_char(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_headings_with_their_text() {
        let text = format!("# Water\n\n{}\n\n## Boiling\n\n{}", "Clean water. ".repeat(100), "Boil it. ".repeat(50));
        let ps = split(&text);
        assert!(ps.len() >= 2);
        assert_eq!(ps[0].heading, "Water");
        assert!(ps.iter().any(|p| p.heading == "Boiling" && p.text.contains("Boil it")));
        assert!(ps.iter().all(|p| p.text.len() <= 3100));
    }

    #[test]
    fn cuts_huge_paragraphs_and_unicode() {
        let text = "é".repeat(5000);
        let ps = split(&text);
        assert!(ps.len() >= 2);
        let joined: String = ps.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(joined.chars().count(), 5000);
    }

    #[test]
    fn groups_long_line_blocks() {
        let code: String = (0..400).map(|i| format!("let x{i} = {i};\n")).collect();
        let ps = split(&code);
        assert!(ps.len() > 2);
        assert!(ps.iter().all(|p| p.text.len() <= 3100));
    }
}
