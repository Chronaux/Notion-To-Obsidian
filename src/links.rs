//! Parsing Notion destinations and indexing references in final vault paths.
use super::{decode, rx};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn page_ids(s: &str) -> Vec<String> {
    let s = decode(s);
    let mut result = vec![];
    for m in rx(r"[a-fA-F0-9]{8}-[a-fA-F0-9]{4}-[a-fA-F0-9]{4}-[a-fA-F0-9]{4}-[a-fA-F0-9]{12}|[a-fA-F0-9]{32}").find_iter(&s) {
        if s[..m.start()].chars().next_back().map(|c|c.is_ascii_hexdigit()).unwrap_or(false) || s[m.end()..].chars().next().map(|c|c.is_ascii_hexdigit()).unwrap_or(false){continue}
        result.push(m.as_str().replace('-',"").to_lowercase());
    }
    result
}
pub(super) fn host(url: &str) -> &str {
    url.split_once("://")
        .map(|x| x.1.split(['/', '?', '#']).next().unwrap_or(""))
        .unwrap_or("")
}
pub(super) fn notion(url: &str) -> bool {
    let h = host(url).to_lowercase();
    [
        "notion.so",
        "www.notion.so",
        "app.notion.com",
        "notion.site",
    ]
    .contains(&h.as_str())
        || h.ends_with(".notion.site")
}
pub(super) fn split_url(s: &str) -> (String, String) {
    let s = html_escape::decode_html_entities(s);
    let (path, frag) = s.split_once('#').unwrap_or((&s, ""));
    (
        path.split('?').next().unwrap_or(path).to_string(),
        decode(frag),
    )
}

/// A database URL may open a specific record. View IDs (v) and block
/// fragments must never become the destination of a page reference.
pub(super) fn record_id(url: &str) -> Option<String> {
    let (_, query) = url.split('#').next()?.split_once('?')?;
    query.split('&').filter_map(|pair| pair.split_once('='))
        .filter(|(key, _)| *key == "p")
        .map(|(_, value)| decode(value))
        .find(|value| rx(r"(?i)^(?:[0-9a-f]{32}|[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})$").is_match(value))
        .map(|id| id.replace('-', "").to_ascii_lowercase())
}

#[derive(Default)]
pub(super) struct Backlinks<'a>(pub BTreeMap<&'a str, BTreeSet<&'a str>>);

impl<'a> Backlinks<'a> {
    pub fn record(&mut self, from: &'a str, to: &'a str) {
        if from != to && to.ends_with(".md") {
            self.0.entry(to).or_default().insert(from);
        }
    }

    pub fn len(&self) -> usize {
        self.0.values().map(BTreeSet::len).sum()
    }
}
