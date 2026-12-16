//! Turning a page from a website archive into plain text for a pack: the article itself, with
//! `#` headings, and without the site's menus, edit links, citation marks and reference lists.

use anyhow::{Context, Result, anyhow};
use html2text::config::Config;
use html2text::render::{TaggedLine, TextDecorator};

/// Elements left out of every page: scripts and styles, site navigation and page furniture,
/// MediaWiki's edit links, citation marks, navigation boxes and tables of contents.
const DROP: &str = "script, style, noscript, template, iframe, svg, math annotation, nav, header, footer, aside, \
form, button, select, dialog, [hidden], [aria-hidden=true], [role=navigation], [role=banner], [role=contentinfo], \
[role=search], .mw-editsection, .mw-jump-link, .mw-cite-backlink, sup.reference, .reference, .references, \
.mw-references-wrap, .reflist, .refbegin, .navbox, .navbox-styles, .vertical-navbox, .sidebar, .sistersitebox, \
.metadata, .ambox, .noprint, .mw-empty-elt, .hatnote, .toc, #toc, .catlinks, .printfooter, .authority-control, \
.portalbox, .skip-link, .visually-hidden, .sr-only, .usa-sr-only, .usa-skipnav, .usa-banner, .breadcrumb, \
.breadcrumbs, .pagination, .share, .social, .cookie, #cookie-banner, .zim-footer, .skippy, .sr-only-focusable";

/// Sections that hold only links and citations, dropped wherever they start.
const DROP_SECTIONS: &[&str] = &[
    "references",
    "notes",
    "footnotes",
    "citations",
    "sources",
    "bibliography",
    "works cited",
    "further reading",
    "external links",
    "see also",
    "notes and references",
    "references and notes",
    "explanatory notes",
];

pub struct Cleaner {
    config: Config<Plain>,
}

impl Cleaner {
    /// A cleaner that also leaves out elements matching `drop` (CSS selectors, as recipes give them).
    pub fn new(drop: &[String]) -> Result<Cleaner> {
        let mut config =
            html2text::config::with_decorator(Plain).no_link_wrapping().link_footnotes(false).raw_mode(true);
        // One rule per selector: a rule with a selector html2text doesn't support is ignored whole.
        for sel in DROP.split(',').map(str::to_owned).chain(drop.iter().cloned()) {
            let sel = sel.trim();
            if !sel.is_empty() {
                config = config.add_css(&rule(sel)).with_context(|| format!("the selector {sel:?} can't be used"))?;
            }
        }
        Ok(Cleaner { config })
    }

    /// The page's text, with `#` headings.
    pub fn text(&self, html: &[u8]) -> Result<String> {
        // html2text crashes on some malformed tables. A page it crashes on is read again with
        // its tables' cell spans taken out: their layout is lost, their text kept.
        match quietly(|| self.render(html, false)) {
            Some(text) => text,
            None => {
                quietly(|| self.render(html, true)).unwrap_or_else(|| Err(anyhow!("the HTML converter crashed on it")))
            }
        }
    }

    fn render(&self, html: &[u8], no_spans: bool) -> Result<String> {
        let dom = self.config.parse_html(html)?;
        fix_lists(&dom.document, 0);
        fix_rowspans(&dom.document, 0);
        if no_spans {
            drop_spans(&dom.document, 0);
        }
        let tree = self.config.dom_to_render_tree(&dom)?;
        let text = self.config.render_to_string(tree, 100_000)?;
        Ok(tidy(&drop_sections(&text)))
    }
}

thread_local! {
    static QUIET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f`, catching a panic, and keeps the panic's message off the terminal: the caller
/// handles it. Panics elsewhere are reported as usual.
fn quietly<T>(f: impl FnOnce() -> T) -> Option<T> {
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !QUIET.with(|q| q.get()) {
                previous(info);
            }
        }));
    });
    QUIET.with(|q| q.set(true));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    QUIET.with(|q| q.set(false));
    result.ok()
}

/// Takes the `rowspan` and `colspan` attributes out of every cell.
fn drop_spans(node: &html2text::Handle, depth: usize) {
    if depth > 400 {
        return;
    }
    if let html2text::Element { name, attrs, .. } = &node.data
        && matches!(&*name.local, "td" | "th")
    {
        attrs.borrow_mut().retain(|a| !matches!(&*a.name.local, "rowspan" | "colspan"));
    }
    for c in node.children.borrow().iter() {
        drop_spans(c, depth + 1);
    }
}

/// Plain text: `#` headings and `*` list items, and nothing else added (no link marks, no
/// emphasis marks, no footnotes, no image alt texts).
#[derive(Clone, Copy)]
pub struct Plain;

impl TextDecorator for Plain {
    type Annotation = ();

    fn decorate_link_start(&mut self, _url: &str) -> (String, ()) {
        (String::new(), ())
    }
    fn decorate_link_end(&mut self) -> String {
        String::new()
    }
    fn decorate_em_start(&self) -> (String, ()) {
        (String::new(), ())
    }
    fn decorate_em_end(&self) -> String {
        String::new()
    }
    fn decorate_strong_start(&self) -> (String, ()) {
        (String::new(), ())
    }
    fn decorate_strong_end(&self) -> String {
        String::new()
    }
    fn decorate_strikeout_start(&self) -> (String, ()) {
        (String::new(), ())
    }
    fn decorate_strikeout_end(&self) -> String {
        String::new()
    }
    fn decorate_code_start(&self) -> (String, ()) {
        (String::new(), ())
    }
    fn decorate_code_end(&self) -> String {
        String::new()
    }
    fn decorate_preformat_first(&self) {}
    fn decorate_preformat_cont(&self) {}
    fn decorate_image(&mut self, _src: &str, _title: &str) -> (String, ()) {
        // Alt texts are often file names or ids; captions are kept as text.
        (String::new(), ())
    }
    fn header_prefix(&self, level: usize) -> String {
        "#".repeat(level) + " "
    }
    fn quote_prefix(&self) -> String {
        "> ".into()
    }
    fn unordered_item_prefix(&self) -> String {
        "* ".into()
    }
    fn ordered_item_prefix(&self, i: i64) -> String {
        format!("{i}. ")
    }
    fn make_subblock_decorator(&self) -> Self {
        Plain
    }
    fn decorate_superscript_start(&self) -> (String, ()) {
        (String::new(), ())
    }
    fn decorate_superscript_end(&self) -> String {
        String::new()
    }
    fn finalise(&mut self, _urls: Vec<String>) -> Vec<TaggedLine<()>> {
        Vec::new()
    }
}

/// Lists whose items sit inside other elements (`<ol><section><li>`, as iFixit's steps do)
/// would lose them: html2text renders only a list's own items. Such wrappers are unwrapped.
fn fix_lists(node: &html2text::Handle, depth: usize) {
    use html2text::Element;
    let tag = |n: &html2text::Handle| match &n.data {
        Element { name, .. } => Some(name.local.to_string()),
        _ => None,
    };
    if depth > 400 {
        return;
    }
    if matches!(tag(node).as_deref(), Some("ol" | "ul")) {
        for _ in 0..4 {
            let mut kids = node.children.borrow_mut();
            let wraps = |k: &html2text::Handle| {
                tag(k).is_some_and(|t| !matches!(t.as_str(), "li" | "ol" | "ul"))
                    && k.children.borrow().iter().any(|c| tag(c).as_deref() == Some("li"))
            };
            if !kids.iter().any(wraps) {
                break;
            }
            let old = std::mem::take(&mut *kids);
            for k in old {
                if wraps(&k) {
                    // Taken out, not copied: dropping a node empties everything still under it.
                    for c in std::mem::take(&mut *k.children.borrow_mut()) {
                        c.parent.set(Some(std::rc::Rc::downgrade(node)));
                        kids.push(c);
                    }
                } else {
                    kids.push(k);
                }
            }
        }
    }
    for c in node.children.borrow().iter() {
        fix_lists(c, depth + 1);
    }
}

/// Cells whose rowspan runs past the last row of their table (`rowspan="11"` with three rows
/// left) are cut to the rows there are, as browsers lay them out: html2text crashes on them.
/// Rows with no cells are taken out.
fn fix_rowspans(node: &html2text::Handle, depth: usize) {
    use html2text::Element;
    let tag = |n: &html2text::Handle| match &n.data {
        Element { name, .. } => Some(name.local.to_string()),
        _ => None,
    };
    if depth > 400 {
        return;
    }
    if tag(node).as_deref() == Some("table") {
        // The table's own rows, in sections or not; a nested table has its own.
        fn rows(n: &html2text::Handle, out: &mut Vec<html2text::Handle>, depth: usize) {
            for c in n.children.borrow().iter() {
                match &c.data {
                    html2text::Element { name, .. } if &name.local == "tr" => out.push(c.clone()),
                    html2text::Element { name, .. } if &name.local != "table" && depth < 8 => rows(c, out, depth + 1),
                    _ => {}
                }
            }
        }
        let mut trs = Vec::new();
        rows(node, &mut trs, 0);
        // Rows with no cells (Wikipedia's hidden `mw-empty-elt` rows) are taken out first, so
        // the count is of the rows that show.
        trs.retain(|tr| {
            let cells = tr.children.borrow().iter().any(|c| matches!(tag(c).as_deref(), Some("td" | "th")));
            if !cells && let Some(parent) = tr.parent.take().and_then(|p| p.upgrade()) {
                parent.children.borrow_mut().retain(|c| !std::rc::Rc::ptr_eq(c, tr));
            }
            cells
        });
        let n = trs.len();
        for (k, tr) in trs.iter().enumerate() {
            for cell in tr.children.borrow().iter() {
                if !matches!(tag(cell).as_deref(), Some("td" | "th")) {
                    continue;
                }
                if let Element { attrs, .. } = &cell.data {
                    for a in attrs.borrow_mut().iter_mut() {
                        if &a.name.local == "rowspan" && a.value.trim().parse::<usize>().is_ok_and(|r| r > n - k) {
                            a.value = (n - k).to_string().into();
                        }
                    }
                }
            }
        }
    }
    for c in node.children.borrow().iter() {
        fix_rowspans(c, depth + 1);
    }
}

fn rule(selectors: &str) -> String {
    format!("{selectors} {{ display: none; }}")
}

/// Drops sections like "References" and "External links", down to the next heading at the same
/// level or above.
fn drop_sections(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut skipping: Option<usize> = None;
    for line in text.lines() {
        let level = line.chars().take_while(|&c| c == '#').count();
        if level > 0 && line[level..].starts_with(' ') {
            if skipping.is_some_and(|l| level > l) {
                continue;
            }
            let name = line[level..].trim().trim_end_matches(':').to_lowercase();
            skipping = DROP_SECTIONS.contains(&name.as_str()).then_some(level);
        }
        if skipping.is_none() {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Accessibility links that some sites don't mark in a way the cleaner can catch.
const SKIP_LINKS: &[&str] = &["skip to main content", "skip to content", "skip to navigation", "back to top"];

/// Trims lines, drops empty list bullets, accessibility links and collapses runs of blank lines.
fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines() {
        let line = line.trim_end();
        let t = line.trim();
        if matches!(t, "*" | "-" | "•") || SKIP_LINKS.iter().any(|s| t.eq_ignore_ascii_case(s)) {
            continue;
        }
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
            out.push('\n');
            continue;
        }
        blank = 0;
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_owned()
}

/// Whether a text reads as English: common English words make up a good share of its first
/// few hundred words. (Words like "a", "in" and "on", common in other languages too, don't count.)
pub fn looks_english(text: &str) -> bool {
    const COMMON: &[&str] = &[
        "the", "and", "of", "to", "is", "for", "that", "with", "are", "this", "from", "you", "it", "be", "by", "or",
        "was", "have", "not", "your", "can", "will", "if", "they", "which", "when", "should", "use",
    ];
    let words: Vec<String> =
        text.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).take(400).map(str::to_lowercase).collect();
    if words.len() < 20 {
        return true;
    }
    let common = words.iter().filter(|w| COMMON.contains(&w.as_str())).count();
    common * 100 / words.len() >= 6
}

/// How many words a text has, roughly.
pub fn words(text: &str) -> usize {
    text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tables_the_converter_crashes_on() {
        // Shaped like tables in Wikipedia's "2008 AFC Challenge Cup" and "1982 Thomas Cup": a
        // cell spanning more rows than there are, over a hidden empty last row.
        let html = r#"<table><tbody><tr><th colspan="2">Team</th><th rowspan="10" colspan="3">Qualified</th><th>Points</th></tr>
            <tr><td>Nepal</td><td>3</td><td>7</td></tr><tr><td>Sri Lanka</td><td>3</td><td>4</td></tr>
            <tr><td>Bhutan</td><td>3</td><td>1</td></tr><tr class="mw-empty-elt"></tr></tbody></table>"#;
        let text = Cleaner::new(&[]).unwrap().text(html.as_bytes()).unwrap();
        for word in ["Team", "Qualified", "Nepal", "Sri Lanka", "Bhutan"] {
            assert!(text.contains(word), "{word} in {text:?}");
        }
    }

    #[test]
    fn reads_a_page_again_without_spans_when_the_converter_crashes() {
        // A row hidden by a recipe's selector still has cells, so the span is counted over it
        // and runs past the rows html2text sees.
        let html = r#"<table><tr><td>Apples</td><td rowspan="2" colspan="2">Pears</td></tr>
            <tr class="gone"><td>Plums</td></tr></table><p>Figs</p>"#;
        let text = Cleaner::new(&[".gone".to_owned()]).unwrap().text(html.as_bytes()).unwrap();
        for word in ["Apples", "Pears", "Figs"] {
            assert!(text.contains(word), "{word} in {text:?}");
        }
        assert!(!text.contains("Plums"), "{text:?}");
    }

    #[test]
    fn reads_tables_whose_rows_span_past_the_end() {
        // Shaped like a table in Wikipedia's "Top Chef Canada season 5", which crashed html2text:
        // cells spanning 11 rows with 2 rows left, overlapping each other.
        let row = |k: usize, last: &str| format!("<tr><th>Chef {k}</th><td>a</td><td>b</td><td>c</td>{last}</tr>");
        let html = format!(
            "<table>{}{}{}{}</table>",
            row(1, r#"<td colspan="7" rowspan="11">Eliminated</td>"#),
            row(2, r#"<td colspan="7" rowspan="11">Winner</td>"#),
            row(3, r#"<td colspan="3">Out</td>"#),
            row(4, ""),
        );
        let text = Cleaner::new(&[]).unwrap().text(html.as_bytes()).unwrap();
        for word in ["Chef 1", "Chef 4", "Eliminated", "Winner", "Out"] {
            assert!(text.contains(word), "{word} in {text:?}");
        }
    }

    #[test]
    fn keeps_the_article_and_drops_the_rest() {
        let html = r#"<html><head><title>Water</title><style>p{color:red}</style></head><body>
            <header><nav><a href="/">Home</a> <a href="/menu">Menu</a></nav></header>
            <h1>Water purification</h1>
            <p>Boil water for one minute<sup class="reference">[1]</sup>.</p>
            <h2>Methods<span class="mw-editsection">[edit]</span></h2>
            <ul><li>Boiling</li><li>Chlorine</li></ul>
            <table><tr><td>Bleach</td><td>8 drops per gallon</td></tr></table>
            <h2>References</h2><ol class="references"><li>CDC</li></ol><p>Cited works.</p>
            <h3>Extra citations</h3><p>More.</p>
            <h2>Storage</h2><p>Keep it covered.</p>
            <footer>Copyright</footer><script>alert(1)</script></body></html>"#;
        let text = Cleaner::new(&[]).unwrap().text(html.as_bytes()).unwrap();
        assert!(text.starts_with("# Water purification"), "{text}");
        assert!(text.contains("Boil water for one minute."), "{text}");
        assert!(text.contains("## Methods\n"), "{text}");
        assert!(text.contains("Bleach") && text.contains("8 drops per gallon"), "{text}");
        assert!(text.contains("## Storage\n\nKeep it covered."), "{text}");
        for gone in ["Home", "Menu", "[1]", "[edit]", "CDC", "Cited works", "More.", "Copyright", "alert", "color"] {
            assert!(!text.contains(gone), "{gone:?} in {text}");
        }
    }

    #[test]
    fn keeps_list_items_inside_wrappers() {
        let html =
            b"<ol><section><li><p>Remove one screw.</p></li></section><section><li>Lift the dial.</li></section></ol>";
        let text = Cleaner::new(&[]).unwrap().text(html).unwrap();
        assert!(text.contains("Remove one screw.") && text.contains("Lift the dial."), "{text}");
    }

    #[test]
    fn tells_english_from_other_languages() {
        assert!(looks_english(
            "Boil the water for one minute before you drink it, and store it in a clean container that has a lid. This is the safest way to treat water when the tap is not safe to use."
        ));
        assert!(!looks_english(
            "Faites bouillir l'eau pendant une minute avant de la boire, et conservez-la dans un récipient propre muni d'un couvercle. C'est la façon la plus sûre de traiter l'eau quand le robinet n'est pas sûr."
        ));
        assert!(!looks_english(
            "Ferva a água durante um minuto antes de bebê-la e guarde-a num recipiente limpo com tampa. Esta é a forma mais segura de tratar a água quando a torneira não é segura para usar em casa."
        ));
    }

    #[test]
    fn recipes_can_drop_more() {
        let html = b"<div class=\"promo\">Sign up!</div><p>Text.</p>";
        let text = Cleaner::new(&[".promo".into()]).unwrap().text(html).unwrap();
        assert_eq!(text, "Text.");
    }
}
