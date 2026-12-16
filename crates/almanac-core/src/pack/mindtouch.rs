//! Archives of MindTouch sites, such as the LibreTexts libraries, made by Kiwix's
//! mindtouch2zim. Each page is an empty page, `index/page_<id>`, that sends the reader to the
//! archive's app at the page's address on the site, with its text in
//! `content/page_content_<id>.json`. LibreTexts lists the license of every page of a book on the
//! book's Detailed Licensing page, so a recipe can leave pages out by license.

use std::collections::HashMap;

use anyhow::{Context, Result};
use regex::Regex;

use crate::zim::{Target, Zim};

/// The pages of a MindTouch archive.
pub struct Site {
    pages: HashMap<u32, Page>,
}

pub struct Page {
    /// The page's address on the site, such as `Bookshelves/Biology/1.1:_Cells`.
    pub path: String,
    pub title: String,
    /// The license its book's Detailed Licensing page gives it, if one does.
    pub license: Option<String>,
}

impl Page {
    /// Whether its book lists the page under a license starting with one of these, case
    /// ignored. A page that isn't listed isn't under any.
    pub fn licensed_as(&self, licenses: &[String]) -> bool {
        let Some(l) = &self.license else { return false };
        let l = l.to_lowercase();
        licenses.iter().any(|x| l.starts_with(&x.to_lowercase()))
    }
}

/// Whether the archive was made by mindtouch2zim.
pub fn is_mindtouch(zim: &Zim) -> Result<bool> {
    Ok(zim.metadata("Scraper")?.is_some_and(|s| s.contains("mindtouch2zim")))
}

impl Site {
    pub fn read(zim: &Zim) -> Result<Site> {
        let ns = zim.content_namespace();
        // Page shells, read a cluster at a time.
        let mut shells: Vec<(u32, u32, u32, String)> = Vec::new();
        for i in 0..zim.entry_count() {
            let e = zim.entry(i)?;
            if e.namespace != ns {
                continue;
            }
            let (Some(id), Target::Blob { cluster, blob, .. }) = (page_id(&e.path, "index/page_", ""), &e.target)
            else {
                continue;
            };
            shells.push((*cluster, *blob, id, e.title));
        }
        shells.sort_unstable_by_key(|s| (s.0, s.1));
        // The address runs to the end of the attribute: it may hold apostrophes ("Today's").
        let address = Regex::new(r##"index\.html#/(.*?)'""##)?;
        let mut pages = HashMap::new();
        let mut taken = std::collections::HashSet::new();
        let mut cluster: Option<(u32, crate::zim::Cluster)> = None;
        for (c, blob, id, title) in shells {
            if cluster.as_ref().is_none_or(|(n, _)| *n != c) {
                cluster = Some((c, zim.cluster(c)?));
            }
            let bytes = cluster.as_ref().and_then(|(_, cl)| cl.blob(blob as usize)).unwrap_or_default();
            let html = String::from_utf8_lossy(bytes);
            let Some(path) = address.captures(&html).map(|m| decode(&m[1].replace("&amp;", "&"))) else { continue };
            // A page captured twice is read once.
            if taken.insert(path.clone()) {
                pages.insert(id, Page { path, title, license: None });
            }
        }

        // Each book's licenses, from its Detailed Licensing page.
        // `<a href="#/page">Title</a> - <a href="license"><em>License</em></a>`, with the
        // attributes in any order and a hyphen or a dash between.
        let entry = Regex::new(
            r##"(?s)<a [^>]*?href="#/([^"?]+)[^"]*"[^>]*>[^<]*</a>\s*(?:-|&mdash;|—|–)\s*<a [^>]*>\s*<em>([^<]*)</em>"##,
        )?;
        let mut licenses: HashMap<String, String> = HashMap::new();
        for (id, p) in &pages {
            if p.title != "Detailed Licensing" {
                continue;
            }
            let Some(e) = zim.find(ns, &format!("content/page_content_{id}.json"))? else { continue };
            let (_, bytes) = zim.content(&e)?;
            let Ok(html) = html_body(&bytes) else { continue };
            for m in entry.captures_iter(&html) {
                let license = m[2].replace("&nbsp;", " ").replace("(opens in new window)", "");
                licenses.insert(decode(&m[1]), license.split_whitespace().collect::<Vec<_>>().join(" "));
            }
        }
        for p in pages.values_mut() {
            p.license = licenses.get(&p.path).cloned();
        }
        Ok(Site { pages })
    }

    /// The page whose text an archive entry (`content/page_content_<id>.json`) holds.
    pub fn page_for(&self, content_path: &str) -> Option<&Page> {
        self.pages.get(&page_id(content_path, "content/page_content_", ".json")?)
    }
}

/// The HTML of a page, from its `page_content_<id>.json`.
pub fn html_body(json: &[u8]) -> Result<String> {
    let v: serde_json::Value = serde_json::from_slice(json)?;
    Ok(v.get("htmlBody").and_then(|b| b.as_str()).context("a page's text is missing")?.to_owned())
}

fn page_id(path: &str, prefix: &str, suffix: &str) -> Option<u32> {
    path.strip_prefix(prefix)?.strip_suffix(suffix)?.parse().ok()
}

/// Percent-decoding, for addresses written both ways (`1.1%3A_Cells`, `1.1:_Cells`).
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or(""), 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_addresses_written_either_way() {
        assert_eq!(decode("Bookshelves/1.1%3A_Cells_%28Smith%29"), "Bookshelves/1.1:_Cells_(Smith)");
        assert_eq!(decode("Bookshelves/1.1:_Cells"), "Bookshelves/1.1:_Cells");
        assert_eq!(decode("100%"), "100%");
    }

    #[test]
    fn matches_licenses_by_their_start_case_ignored() {
        let p = |l: Option<&str>| Page { path: String::new(), title: String::new(), license: l.map(str::to_owned) };
        let ck12 = ["ck-12".to_owned()];
        assert!(p(Some("CK-12 License")).licensed_as(&ck12));
        assert!(!p(Some("CC BY-NC-SA 4.0")).licensed_as(&ck12));
        assert!(!p(None).licensed_as(&ck12));
        assert!(!p(Some("CK-12 License")).licensed_as(&[]));
    }
}
