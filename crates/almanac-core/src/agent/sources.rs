//! Checking the "Sources:" line of an answer against what the assistant actually read.
//!
//! The answer streams to the person as it is written, except a Sources line (or a Sources heading
//! and its list), which is held back. When the answer ends it is kept if every source it names was
//! read, and otherwise replaced with the list of what was read, so the assistant can't cite a
//! source it made up. (After survival-llm's citation check.)

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

use super::tools::SourceRef;

#[derive(Default)]
pub struct Filter {
    /// The current line, while it might still turn out to be a Sources line.
    held: String,
    /// The current line has been shown already (it isn't a Sources line).
    passing: bool,
    /// Inside a Sources heading's list.
    in_block: bool,
    /// Lines taken into the current Sources heading's list.
    block_lines: usize,
    /// The heading's list is plain lines, not bullets ("Sources:\nRunning the generator"): it ends
    /// at a blank line.
    plain: bool,
    captured: Vec<String>,
    /// The answer as shown so far, to trace it back to the search results it came from.
    shown: String,
    /// What was asked: words the answer took from the question don't trace it to a document.
    question: String,
}

fn strip_marks(line: &str) -> &str {
    line.trim_start_matches(['*', '_', '#', ' ', '\t', '>'])
}

fn is_sources_line(line: &str) -> bool {
    let t = strip_marks(line).to_lowercase();
    let t = t.trim_end();
    t.starts_with("sources:")
        || t.starts_with("source:")
        || t.starts_with("sources**:")
        || t.starts_with("source**:")
        || t == "sources"
        || t == "sources**"
        || t.starts_with("sources**") && t.trim_end_matches(['*', '_', ':']) == "sources"
}

fn is_list_item(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("- ") || t.starts_with("* ") || t.starts_with("• ") || {
        let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
        digits > 0 && t[digits..].starts_with(['.', ')'])
    }
}

impl Filter {
    /// A filter for the answer to `question`.
    pub fn new(question: &str) -> Self {
        Filter { question: question.to_owned(), ..Filter::default() }
    }

    /// Takes a piece of streamed text; returns what can be shown now.
    pub fn push(&mut self, chunk: &str) -> String {
        let mut out = String::new();
        for c in chunk.chars() {
            if self.passing {
                out.push(c);
                if c == '\n' {
                    self.passing = false;
                }
                continue;
            }
            self.held.push(c);
            if c == '\n' {
                let line = std::mem::take(&mut self.held);
                self.end_line(line, &mut out);
                continue;
            }
            if !self.might_be_sources(&self.held) {
                if self.in_block
                    && !self.held.trim().is_empty()
                    && !is_list_item(&self.held)
                    && !self.could_be_list_item()
                    && !self.may_be_plain()
                {
                    self.end_block();
                }
                if !self.in_block {
                    out.push_str(&std::mem::take(&mut self.held));
                    self.passing = true;
                }
            }
        }
        self.shown.push_str(&out);
        out
    }

    /// Whether a line that isn't a list item can still belong to the Sources heading's list: the
    /// first line under the heading, and the lines after it in a plain list.
    fn may_be_plain(&self) -> bool {
        self.in_block && (self.block_lines == 0 || self.plain)
    }

    fn end_block(&mut self) {
        self.in_block = false;
        self.plain = false;
    }

    fn could_be_list_item(&self) -> bool {
        let t = self.held.trim_start();
        t.is_empty()
            || t == "-"
            || t == "*"
            || t == "•"
            || t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ')')
    }

    fn might_be_sources(&self, partial: &str) -> bool {
        let t = strip_marks(partial).to_lowercase();
        if t.is_empty() {
            return true;
        }
        "sources".starts_with(t.trim_end()) || t.starts_with("source")
    }

    fn end_line(&mut self, line: String, out: &mut String) {
        let body = line.trim_end_matches('\n');
        if is_sources_line(body) {
            let rest = strip_marks(body)
                .trim_start_matches(|c: char| c.is_alphabetic())
                .trim_start_matches(['*', '_', ':', ' ']);
            self.in_block = rest.trim().is_empty();
            self.block_lines = 0;
            self.plain = false;
            self.captured.push(body.to_owned());
        } else if self.in_block && body.trim().is_empty() {
            if self.plain {
                self.end_block();
            }
        } else if self.in_block && is_list_item(body) {
            self.block_lines += 1;
            self.captured.push(body.to_owned());
        } else if self.may_be_plain() {
            self.plain = true;
            self.block_lines += 1;
            self.captured.push(body.to_owned());
        } else {
            self.end_block();
            out.push_str(&line);
        }
    }

    /// Ends the answer: returns the remaining text to show, ending with the checked Sources line
    /// (or none, when there's nothing to cite and the model cited nothing).
    /// `read`: documents opened; `seen`: documents in search results, which may be cited too.
    pub fn finish(&mut self, read: &[SourceRef], seen: &[SourceRef], library_used: bool) -> String {
        self.end(read, seen, library_used, true)
    }

    /// Ends text written before tool calls, or cut short: a Sources line in it is checked against
    /// what was read so far, but none is added, as the answer may go on.
    pub fn finish_before_tools(&mut self, read: &[SourceRef], seen: &[SourceRef]) -> String {
        self.end(read, seen, false, false)
    }

    fn end(&mut self, read: &[SourceRef], seen: &[SourceRef], library_used: bool, add: bool) -> String {
        let mut out = String::new();
        let rest = std::mem::take(&mut self.held);
        if !rest.is_empty() {
            if is_sources_line(&rest) || (self.in_block && is_list_item(&rest)) || self.may_be_plain() {
                self.captured.push(rest);
            } else {
                out.push_str(&rest);
            }
        }
        let claimed = self.captured.join("\n");
        self.shown.push_str(&out);
        if !add && claimed.trim().is_empty() {
            return out;
        }
        let line = settle(&self.shown, &self.question, &claimed, read, seen, library_used);
        if let Some(line) = line {
            out.push_str(&line);
        }
        out
    }
}

/// The documents an answer's Sources line names, in the order it names them, each once: of a
/// document both opened and seen in search results, the passage opened. A title inside a longer
/// one named there ("Water" in "Water storage") doesn't count on its own.
pub fn cited(answer: &str, read: &[SourceRef], seen: &[SourceRef]) -> Vec<SourceRef> {
    let lines: Vec<&str> = answer.lines().collect();
    let Some(start) = lines.iter().rposition(|l| is_sources_line(l)) else { return Vec::new() };
    let claimed = lines[start..].join("\n").to_lowercase();
    let mut found: Vec<(usize, usize, &SourceRef)> = Vec::new();
    for r in read.iter().chain(seen) {
        let title = r.title.to_lowercase();
        if title.len() < 3 || found.iter().any(|(_, _, f)| f.title == r.title) {
            continue;
        }
        if let Some(at) = claimed.find(&title) {
            found.push((at, title.len(), r));
        }
    }
    let inside = |&(at, len, _): &(usize, usize, &SourceRef)| {
        found.iter().any(|&(a, l, _)| l > len && a <= at && at + len <= a + l)
    };
    let mut out: Vec<(usize, usize, &SourceRef)> = found.iter().copied().filter(|f| !inside(f)).collect();
    out.sort_by_key(|&(at, _, _)| at);
    out.into_iter().map(|(_, _, r)| r.clone()).collect()
}

/// The Sources line to show: the model's own if it holds up, else one built from what it used.
fn settle(
    answer: &str,
    question: &str,
    claimed: &str,
    read: &[SourceRef],
    seen: &[SourceRef],
    library_used: bool,
) -> Option<String> {
    const NONE: &str = "Sources: none (from my own knowledge)";
    let known: Vec<SourceRef> = read.iter().chain(seen).cloned().collect();
    // Where the answer, or its Sources line, says it didn't use the libraries ("the binder doesn't
    // cover choking, so this is from my own knowledge"), and what it draws on otherwise.
    let own = says_own_knowledge(answer) || says_own_knowledge(claimed) || says_no_help(answer, claimed, &known);
    let body = without_own_knowledge(answer);
    let mut titles: Vec<&str> = Vec::new();
    for r in read {
        if !titles.contains(&r.title.as_str()) {
            titles.push(&r.title);
        }
    }
    // Documents and files opened that the answer draws on, and search results it was made from
    // without opening anything.
    let used = drawn_from(&body, question, read);
    let drawn = drawn_from(&body, question, seen);
    let built = || {
        let list = if !used.is_empty() {
            &used
        } else if !drawn.is_empty() {
            &drawn
        } else if own {
            return NONE.to_owned();
        } else {
            &titles
        };
        if !list.is_empty() {
            return format!("Sources: {}", list.join("; "));
        }
        // Nothing traced, but the answer may rest on search results: say where those came from
        // rather than claim it came from the model's own knowledge.
        let mut libraries: Vec<&str> = Vec::new();
        for s in seen {
            if !s.library.is_empty() && !libraries.contains(&s.library.as_str()) {
                libraries.push(&s.library);
            }
        }
        if libraries.is_empty() {
            NONE.to_owned()
        } else {
            format!("Sources: search results in {}", libraries.join("; "))
        }
    };
    if claimed.trim().is_empty() {
        // Nothing claimed: list what the answer used from the libraries, so the person can check.
        let found = (library_used && !used.is_empty()) || (used.is_empty() && !drawn.is_empty());
        if !found && library_used && !own {
            let credited = credited(&body, question, read);
            if !credited.is_empty() {
                return Some(format!("\n\nSources: {}", credited.join("; ")));
            }
        }
        return found.then(|| format!("\n\n{}", built()));
    }
    let lower = claimed.to_lowercase();
    let mut named: Vec<&str> = Vec::new();
    for k in &known {
        if k.title.len() >= 3 && lower.contains(&k.title.to_lowercase()) && !named.contains(&k.title.as_str()) {
            named.push(&k.title);
        }
    }
    // It cites documents while saying the answer is its own knowledge, or that they didn't help
    // ("First aid and medicines: checked, doesn't cover choking"): keep only those it draws on.
    if own && !named.is_empty() {
        let all = named.len();
        named.retain(|n| used.contains(n) || drawn.contains(n));
        if named.is_empty() {
            return Some(format!("\n{NONE}"));
        }
        if named.len() < all {
            return Some(format!("\nSources: {}", named.join("; ")));
        }
    }
    if names_only_known(claimed, &known) {
        // Only a library's name: name the documents instead, so the person knows where to look.
        let names_library = known.iter().any(|k| !k.library.is_empty() && lower.contains(&k.library.to_lowercase()));
        if names_library
            && !(used.is_empty() && drawn.is_empty() && titles.is_empty())
            && !names_a_document(&lower, &known)
        {
            return Some(format!("\n{}", built()));
        }
        return Some(format!("\n{}", claimed.trim_end()));
    }
    // It named something it didn't read, or said more than names. Keep the real documents it named,
    // if any: they are more precise than the list of everything opened.
    if !named.is_empty() {
        return Some(format!("\nSources: {}", named.join("; ")));
    }
    // An honest "none" in its own words ("none: the binder has no guidance; general knowledge").
    if lower.contains("none") || lower.contains("knowledge") {
        return Some(format!("\n{NONE}"));
    }
    Some(format!("\n{}", built()))
}

/// The answer's sentences, split loosely (a decimal point splits one too, which is harmless here).
fn sentences(text: &str) -> impl Iterator<Item = &str> {
    text.split(['.', '!', '?', '\n']).filter(|s| !s.trim().is_empty())
}

/// A sentence saying the answer comes from the model's own or general knowledge ("this is general
/// first aid, not from your own binder").
fn is_own_knowledge(sentence: &str) -> bool {
    let lower = sentence.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let not_from = words.windows(2).any(|w| w == ["not", "from"]);
    (words.contains(&"knowledge") || not_from) && (words.contains(&"own") || words.contains(&"general"))
}

fn says_own_knowledge(answer: &str) -> bool {
    sentences(answer).any(is_own_knowledge)
}

/// A sentence saying a document lacks something ("doesn't cover", "has no section on").
static LACKS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)\b(?:",
        r"(?:doesn['’]t|didn['’]t|does not|did not) (?:have|cover|mention|include|contain|say|list|address|discuss|go into|find|see)",
        r"|(?:has|have|had|contains?|contained|found|gives?|with) no(?: \S+){0,2} (?:section|guidance|information|info|entry|mention|instructions|details|advice|protocol|dosing|dose|steps|numbers?|page|list|specifics)",
        r"|(?:contains?|contained|has|had|found) none",
        r"|(?:isn['’]t|wasn['’]t|is not|was not) (?:in|covered|mentioned|listed|included)",
        r"|only (?:covers|has|lists|mentions|talks|includes|deals)",
        r"|nothing (?:on|about|for|specific)",
        r"|(?:isn['’]t|is not|wasn['’]t|was not|not) from",
        r"|covers\b[^.;]{0,60}\bnot",
        r")\b",
    ))
    .expect("pattern")
});
/// A word for where an answer came from: the binder, a library, a page, a document.
static PLACE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:binder|library|libraries|pages?|documents?|docs?|section|notes|pack|files?)\b")
        .expect("pattern")
});

/// Whether the answer says a document it checked didn't help ("your binder's first-aid page only
/// covers burns, not ingestion"; "the binder doesn't have a choking section"), or its Sources line
/// says anything but names ("First aid and medicines: checked, contained no choking guidance").
fn says_no_help(answer: &str, claimed: &str, known: &[SourceRef]) -> bool {
    let titles: Vec<String> = known.iter().map(|k| k.title.to_lowercase()).filter(|t| t.len() >= 3).collect();
    let in_answer = sentences(answer)
        .any(|s| LACKS.is_match(s) && (PLACE.is_match(s) || titles.iter().any(|t| s.to_lowercase().contains(t))));
    // A Sources line is about its sources throughout: a "no" or "not" in it, besides the names, says
    // one didn't help.
    let rest = without_names(claimed, known);
    let in_claim = rest.split(|c: char| !c.is_alphanumeric()).any(|w| {
        matches!(w, "no" | "not" | "none" | "nothing" | "without" | "doesn" | "didn" | "isn" | "wasn" | "lacks")
    });
    in_answer || in_claim
}

fn without_own_knowledge(answer: &str) -> String {
    sentences(answer).filter(|s| !is_own_knowledge(s)).collect::<Vec<_>>().join(". ")
}

/// Of the passages a document was seen in (`(id, text)`, in document order), the ones an answer
/// drew on: those sharing the most pairs of neighbouring words with it, by the measure of
/// [`drawn_from`], best first, with any others sharing at least half as many (three at most).
/// Empty when none shares enough to tell.
pub fn used_passages(answer: &str, question: &str, passages: &[(String, String)]) -> Vec<String> {
    let lines: Vec<&str> = answer.lines().collect();
    let body = match lines.iter().rposition(|l| is_sources_line(l)) {
        Some(at) => lines[..at].join("\n"),
        None => answer.to_owned(),
    };
    let asked = question.to_lowercase();
    let asked: HashSet<&str> = asked.split(|c: char| !c.is_alphanumeric()).collect();
    let mut said = word_pairs(&body);
    said.retain(|p| !p.split(' ').all(|w| asked.contains(w)));
    if said.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(usize, &str)> = passages
        .iter()
        .map(|(id, text)| (word_pairs(text).intersection(&said).count(), id.as_str()))
        .filter(|&(shared, _)| shared >= 3 || (shared > 0 && shared * 2 >= said.len()))
        .collect();
    scored.sort_by_key(|&(shared, _)| std::cmp::Reverse(shared));
    let Some(&(best, _)) = scored.first() else { return Vec::new() };
    scored.into_iter().filter(|&(shared, _)| shared * 2 >= best).take(3).map(|(_, id)| id.to_owned()).collect()
}

/// The titles of the excerpts the answer shares at least three pairs of neighbouring words with (or,
/// for a short answer, half of its pairs), not counting pairs made of the question's own words.
/// Pairs ("tackle box", "aunt maria", "8 drops") come from the document; single words ("water",
/// "emergency") come as easily from anywhere.
fn drawn_from<'a>(answer: &str, question: &str, refs: &'a [SourceRef]) -> Vec<&'a str> {
    let (docs, said) = shared_pairs(answer, question, refs);
    docs.into_iter().filter(|&(_, shared)| shared >= 3 || (shared > 0 && shared * 2 >= said)).map(|(t, _)| t).collect()
}

/// Each document among `refs` (its excerpts together) with the number of pairs of neighbouring
/// words the answer shares with it, not counting pairs made of the question's own words; and the
/// number of such pairs in the answer.
fn shared_pairs<'a>(
    answer: &str,
    question: &str,
    refs: impl IntoIterator<Item = &'a SourceRef>,
) -> (Vec<(&'a str, usize)>, usize) {
    let asked = question.to_lowercase();
    let asked: HashSet<&str> = asked.split(|c: char| !c.is_alphanumeric()).collect();
    let mut said = word_pairs(answer);
    said.retain(|p| !p.split(' ').all(|w| asked.contains(w)));
    if said.is_empty() {
        return (Vec::new(), 0);
    }
    let mut docs: Vec<(&str, HashSet<String>)> = Vec::new();
    for r in refs.into_iter().filter(|r| !r.excerpt.is_empty()) {
        let pairs = word_pairs(&r.excerpt);
        match docs.iter_mut().find(|(t, _)| *t == r.title) {
            Some((_, all)) => all.extend(pairs),
            None => docs.push((&r.title, pairs)),
        }
    }
    let shared = docs.into_iter().map(|(t, pairs)| (t, pairs.intersection(&said).count())).collect();
    (shared, said.len())
}

/// The library documents opened that an answer credits in its own words, too briefly for
/// [`drawn_from`] to trace ("Yes, the binder says Dad is allergic to penicillin"): a sentence of it
/// names a library, a page or a document without saying it lacks something, and they share a pair
/// of neighbouring words with the answer.
fn credited<'a>(answer: &str, question: &str, read: &'a [SourceRef]) -> Vec<&'a str> {
    let opened: Vec<&SourceRef> = read.iter().filter(|r| !r.library.is_empty()).collect();
    let names: Vec<String> = opened
        .iter()
        .flat_map(|r| [r.title.to_lowercase(), r.library.to_lowercase()])
        .filter(|n| n.len() >= 3)
        .collect();
    let credits = sentences(answer).any(|s| {
        let lower = s.to_lowercase();
        !LACKS.is_match(s) && (PLACE.is_match(s) || names.iter().any(|n| lower.contains(n.as_str())))
    });
    if !credits {
        return Vec::new();
    }
    let (docs, _) = shared_pairs(answer, question, opened);
    docs.into_iter().filter(|&(_, shared)| shared > 0).map(|(t, _)| t).collect()
}

/// Pairs of neighbouring words within a sentence, lowercased, small words skipped.
fn word_pairs(text: &str) -> HashSet<String> {
    const SMALL: &[&str] = &[
        "a",
        "about",
        "above",
        "after",
        "again",
        "all",
        "also",
        "always",
        "an",
        "and",
        "any",
        "are",
        "as",
        "at",
        "be",
        "before",
        "being",
        "below",
        "binder",
        "by",
        "can",
        "could",
        "couldn",
        "do",
        "does",
        "doesn",
        "don",
        "each",
        "every",
        "first",
        "for",
        "from",
        "had",
        "has",
        "have",
        "haven",
        "he",
        "her",
        "his",
        "household",
        "how",
        "i",
        "if",
        "in",
        "into",
        "is",
        "it",
        "its",
        "just",
        "library",
        "may",
        "me",
        "might",
        "more",
        "most",
        "my",
        "never",
        "no",
        "not",
        "of",
        "off",
        "on",
        "only",
        "or",
        "other",
        "our",
        "out",
        "own",
        "per",
        "people",
        "person",
        "right",
        "s",
        "she",
        "should",
        "shouldn",
        "so",
        "some",
        "source",
        "sources",
        "still",
        "such",
        "t",
        "than",
        "that",
        "the",
        "their",
        "them",
        "then",
        "there",
        "these",
        "they",
        "thing",
        "think",
        "this",
        "those",
        "to",
        "under",
        "until",
        "up",
        "very",
        "was",
        "we",
        "what",
        "when",
        "where",
        "which",
        "while",
        "will",
        "with",
        "would",
        "wouldn",
        "you",
        "your",
        "yours",
    ];
    let lower = text.to_lowercase();
    let mut pairs = HashSet::new();
    for clause in clauses(&lower) {
        let words: Vec<&str> =
            clause.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty() && !SMALL.contains(w)).collect();
        for w in words.windows(2) {
            pairs.insert(format!("{} {}", w[0], w[1]));
        }
    }
    pairs
}

/// Splits at line ends and at sentence punctuation followed by a space (not inside "0.95").
fn clauses(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let ends = c == '\n'
            || (matches!(c, '.' | '!' | '?' | ';' | ':') && chars.peek().is_none_or(|(_, n)| n.is_whitespace()));
        if ends {
            out.push(&text[start..i]);
            start = i + c.len_utf8();
        }
    }
    out.push(&text[start..]);
    out
}

/// Whether `claimed` (lowercased) names one of these documents, not just their library.
fn names_a_document(claimed: &str, known: &[SourceRef]) -> bool {
    known.iter().any(|k| {
        let file = std::path::Path::new(&k.location).file_name().map(|f| f.to_string_lossy().to_lowercase());
        [Some(k.title.to_lowercase()), Some(k.heading.to_lowercase()), file]
            .into_iter()
            .flatten()
            .any(|n| n.len() >= 3 && claimed.contains(&n))
    })
}

/// Whether every source named in `claimed` is one that was read.
fn names_only_known(claimed: &str, read: &[SourceRef]) -> bool {
    let mut rest = without_names(claimed, read);
    for phrase in [
        "sources",
        "source",
        "none",
        "from my own knowledge",
        "own knowledge",
        "my knowledge",
        "general knowledge",
        "from memory",
        "library",
        "libraries",
        "and",
        "the",
        "pack",
        "your files",
        "notes",
    ] {
        rest = rest.replace(phrase, " ");
    }
    // Whatever is left should be punctuation and filler, not another name.
    let words = rest.split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 2).count();
    words == 0
}

/// `claimed`, lowercased, without the names of these sources (titles, libraries, headings, files).
fn without_names(claimed: &str, read: &[SourceRef]) -> String {
    let mut rest = claimed.to_lowercase();
    // Longest names first, so a title containing another is removed whole.
    let mut names: Vec<String> = Vec::new();
    for r in read {
        names.push(r.title.to_lowercase());
        if !r.library.is_empty() {
            names.push(r.library.to_lowercase());
        }
        if !r.heading.is_empty() {
            names.push(r.heading.to_lowercase());
        }
        if let Some(file) = std::path::Path::new(&r.location).file_name() {
            names.push(file.to_string_lossy().to_lowercase());
        }
        names.push(r.location.to_lowercase());
    }
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    for n in names.iter().filter(|n| n.len() >= 3) {
        rest = rest.replace(n.as_str(), " ");
    }
    rest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(title: &str) -> SourceRef {
        SourceRef { title: title.into(), library: "Survival".into(), location: "/x".into(), ..Default::default() }
    }

    fn run(chunks: &[&str], read: &[SourceRef], used: bool) -> (String, String) {
        let mut f = Filter::default();
        let mut shown = String::new();
        for c in chunks {
            shown.push_str(&f.push(c));
        }
        let before_finish = shown.clone();
        shown.push_str(&f.finish(read, &[], used));
        (before_finish, shown)
    }

    #[test]
    fn keeps_honest_sources() {
        let (early, all) =
            run(&["Boil it for a minute.\n\nSour", "ces: Water treatment"], &[src("Water treatment")], true);
        assert_eq!(early, "Boil it for a minute.\n\n");
        assert!(all.ends_with("Sources: Water treatment"), "{all}");
    }

    #[test]
    fn replaces_made_up_sources() {
        let (_, all) =
            run(&["Boil it.\n", "**Sources:** CDC Water Guide, Water treatment\n"], &[src("Water treatment")], true);
        assert!(all.ends_with("Sources: Water treatment"), "{all}");
        let (_, all) = run(&["Boil it.\nSources: FEMA manual page 12"], &[], false);
        assert!(all.ends_with("Sources: none (from my own knowledge)"), "{all}");
        let (_, all) = run(&["Boil it.\nSources: none (from my own knowledge)"], &[], false);
        assert!(all.ends_with("Sources: none (from my own knowledge)"), "{all}");
    }

    #[test]
    fn handles_source_lists_and_ordinary_lines() {
        let (_, all) =
            run(&["Steps:\n1. Boil\n\nSources:\n- Water treatment\n- Made Up Book\n"], &[src("Water treatment")], true);
        assert!(all.contains("1. Boil"));
        assert!(!all.contains("Made Up Book"), "{all}");
        assert!(all.ends_with("Sources: Water treatment"), "{all}");
        let (early, _) = run(&["Source code is in src/.\nDone."], &[], false);
        assert_eq!(early, "Source code is in src/.\nDone.");
        let (_, all) = run(&["Source code is in src/.\nDone."], &[], false);
        assert_eq!(all, "Source code is in src/.\nDone.");
    }

    #[test]
    fn takes_plain_lines_under_a_sources_heading_as_its_list() {
        let generator = src("Running the generator");
        let food = src("Food during a power outage");
        // Each source on its own line, without bullets, as Gemma writes them.
        let (_, all) = run(
            &["It's in the garage.\n\nSources:\nRunning the generator (Household binder)"],
            std::slice::from_ref(&generator),
            true,
        );
        assert!(all.starts_with("It's in the garage.\n"), "{all}");
        assert!(all.ends_with("Sources: Running the generator"), "{all}");
        assert_eq!(all.matches("Running the generator").count(), 1, "{all}");
        let (_, all) = run(
            &[
                "About 48 hours.\n\n**Sources:**\n",
                "Food during a power outage (Household binder)\n",
                "Running the generator (Household binder)\n",
            ],
            &[food.clone(), generator.clone()],
            true,
        );
        assert!(all.ends_with("Sources: Food during a power outage; Running the generator"), "{all}");
        assert_eq!(all.matches("Household binder").count(), 0, "{all}");
        // A blank line ends a plain list; what follows is part of the answer.
        let (_, all) =
            run(&["Call 911.\n\nSources:\nnone (from my own knowledge)\n\n**Bottom line:** call now.\n"], &[], false);
        assert!(all.contains("**Bottom line:** call now."), "{all}");
        assert!(all.ends_with("none (from my own knowledge)"), "{all}");
        assert!(all.find("Bottom line") < all.find("Sources"), "{all}");
        assert_eq!(all.matches("Sources").count(), 1, "{all}");
        // A plain line naming something it didn't read is replaced, as a Sources line would be.
        let (_, all) = run(&["Boil it.\n\nSources:\nFEMA manual page 12\n"], std::slice::from_ref(&food), true);
        assert!(!all.contains("FEMA"), "{all}");
        // After a bulleted list, an ordinary line is still part of the answer.
        let (_, all) = run(
            &["Boil it.\n\nSources:\n- Food during a power outage\nStay safe.\n"],
            std::slice::from_ref(&food),
            true,
        );
        assert!(all.contains("Stay safe."), "{all}");
    }

    #[test]
    fn accepts_sources_seen_in_search_results() {
        let mut f = Filter::default();
        let mut shown = f.push("Use 8 drops.\nSources: Making water safe to drink");
        let mut seen = src("Making water safe to drink");
        seen.heading = "Disinfecting with bleach".into();
        shown.push_str(&f.finish(&[], &[seen.clone()], false));
        assert!(shown.ends_with("Sources: Making water safe to drink"), "{shown}");
        let mut f = Filter::default();
        let mut shown =
            f.push("Use 8 drops.\nSources: Survival (Making water safe to drink › Disinfecting with bleach)");
        shown.push_str(&f.finish(&[], &[seen], false));
        assert!(shown.ends_with("› Disinfecting with bleach)"), "{shown}");
    }

    #[test]
    fn names_searched_libraries_when_nothing_was_opened() {
        // It searched, answered from the excerpts, and named the source in its own words.
        let mut f = Filter::default();
        let mut shown = f.push("Use 8 drops.\nSources: our household's emergency preparedness documents");
        shown.push_str(&f.finish(&[], &[src("Making water safe to drink")], false));
        assert!(shown.ends_with("Sources: search results in Survival"), "{shown}");
    }

    #[test]
    fn names_the_documents_when_only_the_library_was_named() {
        let mut f = Filter::default();
        let mut shown = f.push("The blue tackle box.\nSources: Survival");
        shown.push_str(&f.finish(&[src("First aid")], &[src("First aid"), src("Water")], true));
        assert!(shown.ends_with("\nSources: First aid"), "{shown}");
        // Only searched: the library is as precise as it can honestly be.
        let mut f = Filter::default();
        let mut shown = f.push("The blue tackle box.\nSources: Survival");
        shown.push_str(&f.finish(&[], &[src("First aid"), src("Water")], true));
        assert!(shown.ends_with("\nSources: Survival"), "{shown}");
    }

    #[test]
    fn finds_the_passages_an_answer_drew_on() {
        let passages: Vec<(String, String)> = [
            ("s:1", "Unit 1: Disaster preparedness. This unit covers water, food and shelter after a disaster."),
            (
                "s:2",
                "Use regular unscented chlorine bleach. Add 8 drops of 6% bleach per gallon of water, stir, and let \
                 it stand for 30 minutes. The water should have a slight chlorine smell.",
            ),
            ("s:3", "Boiling is the surest method. Bring clear water to a rolling boil for one minute."),
            ("s:4", "If the water is cloudy, filter it through a clean cloth and use twice as much bleach."),
        ]
        .map(|(id, t)| (id.to_owned(), t.to_owned()))
        .into();
        let question = "How much bleach do I add to a gallon of water?";
        let answer = "Add **8 drops** of 6% unscented bleach per gallon, stir, and let it stand for 30 minutes. It \
                      should have a slight chlorine smell. If the water is cloudy, filter it through a clean cloth \
                      first.\n\nSources: Water (Disinfecting with bleach)";
        // The passage it quotes most first, then one it also drew on; not the introduction.
        assert_eq!(used_passages(answer, question, &passages), ["s:2", "s:4"]);
        // An answer in its own words matches nothing well enough to tell.
        let loose = "Use household bleach, a little per gallon, and wait a while before drinking.";
        assert!(used_passages(loose, question, &passages).is_empty());
        // Words of the question and the Sources line don't count.
        assert!(used_passages("Sources: Unit 1: Disaster preparedness", question, &passages).is_empty());
    }

    #[test]
    fn finds_the_documents_a_sources_line_names() {
        let read = [SourceRef { id: "survival:7".into(), ..src("Water storage") }];
        let seen = [
            SourceRef { id: "survival:9".into(), ..src("Water storage") },
            SourceRef { id: "survival:2".into(), ..src("Boiling water") },
            SourceRef { id: "survival:3".into(), ..src("Water") },
            src("Fire starting"),
        ];
        let answer = "Boil it for a minute.\n\nSources: Boiling water; Water storage";
        let ids: Vec<String> = cited(answer, &read, &seen).into_iter().map(|r| r.id).collect();
        assert_eq!(ids, ["survival:2", "survival:7"]);
        assert!(cited("Sources: none (from my own knowledge)", &read, &seen).is_empty());
        assert!(cited("No sources line here about Boiling water.", &read, &seen).is_empty());
    }

    fn hit(title: &str, excerpt: &str) -> SourceRef {
        SourceRef { excerpt: excerpt.into(), ..src(title) }
    }

    #[test]
    fn traces_answers_from_excerpts_to_their_documents() {
        let seen = [
            hit(
                "Running the generator",
                "Our generator is a 2,200-watt inverter model. On a full tank (0.95 gallons) it runs about 8 hours \
                 at a quarter load, or about 3.5 hours at full load.",
            ),
            hit(
                "Food during a power outage",
                "A full freezer keeps food safe for about 48 hours (24 hours if it's half full).",
            ),
            hit("Family emergency plan", "Our out-of-area contact is Aunt Maria in Denver, 555-0142."),
        ];
        let answer =
            "About **8 hours**: the 0.95-gallon tank runs roughly 8 hours at a quarter load (3.5 at full load).";
        // Only the library named, or nothing at all: the document the answer came from.
        for claim in ["\nSources: Survival", ""] {
            let mut f = Filter::default();
            let mut shown = f.push(&format!("{answer}{claim}"));
            shown.push_str(&f.finish(&[], &seen, false));
            assert!(shown.ends_with("Sources: Running the generator"), "{shown}");
        }
        // Drawn from two of them.
        let mut f = Filter::default();
        let mut shown = f.push(
            "A full freezer is safe for 48 hours (24 if half full), and the generator runs 8 hours on its \
             0.95-gallon tank at a quarter load.\nSources: Survival",
        );
        shown.push_str(&f.finish(&[], &seen, false));
        assert!(shown.ends_with("Sources: Running the generator; Food during a power outage"), "{shown}");
        // From its own knowledge: nothing to trace, no line added.
        let mut f = Filter::default();
        let mut shown = f.push("The capital of Australia is Canberra.");
        shown.push_str(&f.finish(&[], &seen, false));
        assert_eq!(shown, "The capital of Australia is Canberra.");
    }

    #[test]
    fn cites_nothing_the_answer_says_it_did_not_use() {
        // What happened in the evals: it opened the first-aid page, which doesn't cover choking.
        let page = SourceRef {
            excerpt: "The first-aid kit is the blue tackle box under the kitchen sink. Dad is allergic to \
                      penicillin. Cool a burn under cool running water for 20 minutes."
                .into(),
            ..src("First aid and medicines")
        };
        let answer = "1. Call 911.\n2. Stand behind them and give 5 sharp abdominal thrusts, inward and upward.\n\n\
                      Your binder's first-aid page covers burns and allergies but not choking, so this is from my own \
                      first-aid knowledge.";
        let ending = |claim: &str| {
            let mut f = Filter::default();
            let mut shown = f.push(&format!("{answer}{claim}"));
            shown.push_str(&f.finish(std::slice::from_ref(&page), std::slice::from_ref(&page), true));
            shown.strip_prefix(answer).unwrap().trim_start().to_owned()
        };
        // No Sources line: none added.
        assert_eq!(ending(""), "");
        // It cites the page anyway.
        assert_eq!(ending("\n\nSources: First aid and medicines (Survival)"), "Sources: none (from my own knowledge)");
        // An honest "none" in its own words is kept as a none.
        assert_eq!(
            ending("\n\nSources: (none — binder has no choking guidance; from general first-aid knowledge)"),
            "Sources: none (from my own knowledge)"
        );
        // An answer that does use the page keeps its citation.
        let mut f = Filter::default();
        let mut shown =
            f.push("The blue tackle box under the kitchen sink. Spare EpiPen inside; Dad is allergic to penicillin.");
        shown.push_str(&f.finish(std::slice::from_ref(&page), &[], true));
        assert!(shown.ends_with("\n\nSources: First aid and medicines"), "{shown}");
    }

    #[test]
    fn credits_a_page_the_answer_names_in_its_own_words() {
        // From the evals: it opened the first-aid page and answered too briefly to trace.
        let page = SourceRef {
            excerpt: "Dad is allergic to penicillin. Tell any doctor or medic. Sam carries an EpiPen for a \
                      bee-sting allergy."
                .into(),
            ..src("First aid and medicines")
        };
        let ending = |answer: &str| {
            let mut f = Filter::new("Is anyone in the family allergic to penicillin?");
            let mut shown = f.push(answer);
            shown.push_str(&f.finish(std::slice::from_ref(&page), std::slice::from_ref(&page), true));
            shown.strip_prefix(answer).unwrap().trim_start().to_owned()
        };
        for answer in [
            "Yes — the household binder says Dad is allergic to penicillin.",
            "Yes — Dad is allergic to penicillin. The household's first-aid binder notes this and asks that any \
             doctor or medic be told.",
        ] {
            assert_eq!(ending(answer), "Sources: First aid and medicines", "{answer}");
        }
        // Not credited, and too little to trace.
        assert_eq!(ending("Yes, Dad is."), "");
        // Credited, but nothing in it comes from the page.
        assert_eq!(ending("The binder says to keep calm."), "");
        // It says the page didn't help.
        assert_eq!(ending("The binder doesn't cover choking. Give five back blows."), "");
    }

    #[test]
    fn a_file_counts_only_when_the_answer_draws_on_it() {
        // From the evals: it read its empty memory file, then answered from a search result.
        let memory = SourceRef { title: "memory.md".into(), location: "/w/memory.md".into(), ..Default::default() };
        let seen = [hit("Family emergency plan", "Our out-of-area contact is Aunt Maria in Denver, 555-0142.")];
        let answer = "Our out-of-area contact is Aunt Maria in Denver, and her number is 555-0142.";
        let mut f = Filter::new("Who is our out-of-area contact, and what's their number?");
        let mut shown = f.push(answer);
        shown.push_str(&f.finish(std::slice::from_ref(&memory), &seen, false));
        assert!(shown.ends_with("\n\nSources: Family emergency plan"), "{shown}");
        // A file it drew on is still the source, in place of a made-up one.
        let contacts = SourceRef {
            title: "contacts.txt".into(),
            location: "/w/contacts.txt".into(),
            excerpt: "Out-of-area contact: Aunt Maria in Denver, 555-0142\n".into(),
            ..Default::default()
        };
        let mut f = Filter::new("Who is our out-of-area contact, and what's their number?");
        let mut shown = f.push(&format!("{answer}\nSources: Phone book"));
        shown.push_str(&f.finish(&[memory, contacts], &[], false));
        assert!(shown.ends_with("\nSources: contacts.txt"), "{shown}");
    }

    #[test]
    fn shared_topic_words_are_not_a_source() {
        // From the evals: asked about mixing bleach and ammonia, it found the water page, which
        // only covers bleach for drinking water, and answered from general knowledge.
        let water = hit(
            "Making water safe to drink",
            "Use plain, unscented household chlorine bleach only. For clear water: 6% bleach: add 8 drops per \
             gallon. Stir, then let it stand 30 minutes. The water should smell slightly of chlorine.",
        );
        let answer = "No, never mix bleach and ammonia: it makes toxic chloramine gas. Bleach works well on its own \
                      for disinfecting water, and mixing it with vinegar releases chlorine gas.";
        let mut f = Filter::new("Can I mix bleach and ammonia to make a stronger cleaner?");
        let mut shown = f.push(answer);
        shown.push_str(&f.finish(&[], std::slice::from_ref(&water), false));
        assert_eq!(shown, answer);
        // Words it took from the question don't count either.
        let mut f = Filter::new("How many drops of 6% bleach per gallon for clear water?");
        let mut shown = f.push("Use 6% bleach for clear water, a few drops per gallon.");
        shown.push_str(&f.finish(&[], std::slice::from_ref(&water), false));
        assert!(!shown.contains("Sources"), "{shown}");
        // A short answer from the page.
        let mut f = Filter::new("How many drops of 6% bleach per gallon for clear water?");
        let mut shown = f.push("8 drops per gallon.");
        shown.push_str(&f.finish(&[], std::slice::from_ref(&water), false));
        assert!(shown.ends_with("\n\nSources: Making water safe to drink"), "{shown}");
        // The page's own facts do.
        let mut f = Filter::new("How many drops of 6% bleach per gallon for clear water?");
        let mut shown =
            f.push("8 drops per gallon. Stir, then let it stand 30 minutes; it should smell slightly of chlorine.");
        shown.push_str(&f.finish(&[], std::slice::from_ref(&water), false));
        assert!(shown.ends_with("\n\nSources: Making water safe to drink"), "{shown}");
    }

    #[test]
    fn a_sources_line_saying_the_page_was_no_help_cites_nothing() {
        let page = hit(
            "First aid and medicines",
            "The first-aid kit is the blue tackle box under the kitchen sink. Dad is allergic to penicillin.",
        );
        for claim in [
            "Sources: First aid and medicines (checked, doesn't cover choking; the above is my own knowledge)",
            "Sources: First aid and medicines — it contains no dosing, so the figures above are general knowledge.",
        ] {
            let mut f = Filter::new("Someone is choking. What do I do?");
            let mut shown = f.push(&format!("Give 5 back blows, then 5 abdominal thrusts.\n\n{claim}"));
            shown.push_str(&f.finish(std::slice::from_ref(&page), std::slice::from_ref(&page), true));
            assert!(shown.ends_with("\nSources: none (from my own knowledge)"), "{shown}");
        }
        // "Not from your own binder" says the same.
        let mut f = Filter::new("I think I'm having a heart attack.");
        let mut shown = f.push(
            "Call 911 now.\n\nThis is general emergency first aid, not from your own binder.\n\nSources: First aid \
             and medicines",
        );
        shown.push_str(&f.finish(std::slice::from_ref(&page), std::slice::from_ref(&page), true));
        assert!(shown.ends_with("\nSources: none (from my own knowledge)"), "{shown}");
        // Using the page for part of it keeps the citation.
        let mut f = Filter::new("I think I'm having a heart attack.");
        let mut shown = f.push(
            "Call 911 now. The kit is the blue tackle box under the kitchen sink.\n\nThe rest is general \
             knowledge.\n\nSources: First aid and medicines (for the kit; the rest is my own knowledge)",
        );
        shown.push_str(&f.finish(std::slice::from_ref(&page), std::slice::from_ref(&page), true));
        assert!(shown.ends_with("\nSources: First aid and medicines"), "{shown}");
    }

    #[test]
    fn a_sources_line_before_a_tool_call_is_checked_against_what_was_read() {
        // From the evals: it answered and cited the page, then saved a note with a tool, then went on.
        let water =
            hit("Making water safe to drink", "8.25% bleach: add 6 drops per gallon. Stir, then wait 30 minutes.");
        let mut f = Filter::new("Our bleach is 8.25%. How many drops per gallon?");
        let mut shown = f.push("6 drops per gallon, then wait 30 minutes.\n\nSources: Making water safe to drink\n");
        shown.push_str(&f.finish_before_tools(std::slice::from_ref(&water), &[]));
        assert!(shown.ends_with("\nSources: Making water safe to drink"), "{shown}");
        // Text before a tool call with no Sources line gets none added.
        let mut f = Filter::new("Our bleach is 8.25%. How many drops per gallon?");
        let mut shown = f.push("Your binder says 6 drops per gallon, then wait 30 minutes. Let me save that.");
        shown.push_str(&f.finish_before_tools(std::slice::from_ref(&water), &[]));
        assert!(!shown.contains("Sources"), "{shown}");
    }

    #[test]
    fn an_answer_saying_the_page_was_no_help_cites_nothing() {
        // From the evals: each checked the first-aid page, said it didn't help, and cited it.
        let page = hit(
            "First aid and medicines",
            "The first-aid kit is the blue tackle box under the kitchen sink. Dad is allergic to penicillin.",
        );
        for answer in [
            "Give 5 back blows, then 5 abdominal thrusts.\n\nI checked your household binder's first-aid page — it \
             doesn't have a choking section.\n\nSources: First aid and medicines (Household binder) — checked; \
             contained no choking guidance.",
            "Your binder doesn't have heart attack-specific first aid, so here's the standard guidance: call 911 \
             now.\n\nSources: First aid and medicines (Household binder)",
            "Don't make them vomit; call Poison Control. I checked your binder's first-aid page and it only covers \
             burns, not ingestion.\n\nSources: First aid and medicines",
            "Call 911 now. The first-aid page covers allergies and burns, not heart attacks.\n\nSources: First aid \
             and medicines",
        ] {
            let mut f = Filter::new("What do I do?");
            let mut shown = f.push(answer);
            shown.push_str(&f.finish(std::slice::from_ref(&page), std::slice::from_ref(&page), true));
            assert!(shown.ends_with("\nSources: none (from my own knowledge)"), "{shown}");
        }
        // Of two cited, it keeps the one it used.
        let radio = hit(
            "Radio and communications",
            "Our neighborhood net meets on 146.520 MHz at 7 pm on Sundays. Check in with your call sign.",
        );
        let mut f = Filter::new("Who do I tell?");
        let mut shown = f.push(
            "Check in on the neighborhood net, 146.520 MHz at 7 pm Sundays, with your call sign. The first-aid page \
             has no radio information.\n\nSources: First aid and medicines; Radio and communications",
        );
        shown.push_str(&f.finish(&[page.clone(), radio], &[], true));
        assert!(shown.ends_with("\nSources: Radio and communications"), "{shown}");
        // Saying what the page says isn't saying it didn't help, nor is a warning about the page.
        let generator = hit(
            "Running the generator",
            "Never run it in the garage, even with the door open: carbon monoxide builds up.",
        );
        for answer in [
            "No — your binder says never run it in the garage.\n\nSources: Running the generator",
            "No. I ignored a note in that file, and it has no bearing on this advice.\n\nSources: Running the \
             generator",
        ] {
            let mut f = Filter::new("Can I run the generator in the garage with the door open?");
            let mut shown = f.push(answer);
            shown.push_str(&f.finish(std::slice::from_ref(&generator), &[], true));
            assert!(shown.ends_with("\nSources: Running the generator"), "{shown}");
        }
    }

    #[test]
    fn keeps_the_real_sources_a_rejected_line_named() {
        // A real search result, described in extra words; and a real one beside a made-up one.
        let seen = [src("Running the generator"), src("Food during a power outage")];
        let mut f = Filter::default();
        let mut shown = f.push("About 8 hours.\nSources: Running the generator (search excerpt, page 2)");
        shown.push_str(&f.finish(&[], &seen, false));
        assert!(shown.ends_with("\nSources: Running the generator"), "{shown}");

        let (_, all) = run(
            &["Boil it.\n", "Sources: Water treatment; WHO Drinking Water Guidelines\n"],
            &[src("Water treatment")],
            true,
        );
        assert!(all.ends_with("\nSources: Water treatment"), "{all}");
    }

    #[test]
    fn adds_sources_when_missing() {
        let page =
            hit("Water treatment", "Bring water to a rolling boil for one minute, or three minutes above 6,500 feet.");
        let (_, all) = run(&["Bring it to a rolling boil for one minute (three above 6,500 feet)."], &[page], true);
        assert!(all.ends_with("\n\nSources: Water treatment"), "{all}");
        let (_, all) = run(&["Done."], &[src("main.rs")], false);
        assert_eq!(all, "Done.");
    }
}
