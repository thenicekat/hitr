//! Rank the entire collection before limiting the number of mounted rows.
use crate::types::Request;

pub(in crate::app) fn remember(recent: &mut Vec<String>, id: &str) {
    recent.retain(|previous| previous != id);
    recent.insert(0, id.to_owned());
    recent.truncate(3);
}

// Prefer the title, then literal matches in the method, path or URL. Only
// apply subsequence matching to names, so unrelated URLs don't flood results.
fn score_term(title: &str, term: &str) -> Option<usize> {
    if title == term {
        return Some(120);
    }
    if title.starts_with(term) {
        return Some(100);
    }
    if let Some(index) = title.find(term) {
        return Some(if title[..index].ends_with(' ') {
            90
        } else {
            80
        });
    }
    if term.chars().count() < 2 {
        return None;
    }
    let mut chars = title.chars();
    let mut gaps = 0;
    for letter in term.chars() {
        gaps += chars.position(|c| c == letter)?;
    }
    Some(45usize.saturating_sub(gaps))
}

fn score(title: &str, words: &str, method: &str, details: &str) -> Option<usize> {
    if words == title && !words.is_empty() {
        return Some(500 + words.split_whitespace().count() * 120);
    }
    words.split_whitespace().try_fold(0, |total, word| {
        let literal = if method == word {
            Some(105)
        } else if details.contains(word) {
            Some(60)
        } else {
            None
        };
        score_term(title, word).max(literal).map(|n| total + n)
    })
}

pub(super) fn action_score(name: &str, query: &str) -> Option<usize> {
    let aliases = match name {
        "New request" => "create draft",
        "Import OpenAPI" => "swagger yaml json spec",
        "Manage environments" => "env variables",
        "Settings" => "preferences appearance theme tint",
        "Agent Access (MCP)" => "permissions approvals",
        _ => "",
    };
    score(&name.to_lowercase(), query, "", aliases)
}

#[derive(PartialEq)]
pub(super) struct SearchEntry {
    name: String,
    method: String,
    details: String,
}

impl From<&Request> for SearchEntry {
    fn from(req: &Request) -> Self {
        Self {
            name: req.info.name.to_lowercase(),
            method: req.http.method.to_lowercase(),
            details: format!("{} {}", req.rel_path, req.http.url).to_lowercase(),
        }
    }
}

pub(super) fn ranked(entries: &[SearchEntry], query: &str) -> Vec<(usize, usize)> {
    let mut hits: Vec<_> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, entry)| {
            score(&entry.name, query, &entry.method, &entry.details).map(|score| (i, score))
        })
        .collect();
    if !query.is_empty() {
        hits.sort_by_key(|&(_, score)| std::cmp::Reverse(score));
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str) -> SearchEntry {
        SearchEntry {
            name: name.to_lowercase(),
            method: "post".into(),
            details: "checkout/orders.yml {{baseurl}}/v1/orders".into(),
        }
    }

    #[test]
    fn ranks_names_before_url_and_handles_abbreviations() {
        let mut entries: Vec<_> = (0..100).map(|_| entry("Submit")).collect();
        entries.push(entry("List orders"));
        entries.push(entry("Orders"));
        assert_eq!(ranked(&entries, "orders")[0].0, 101);
        assert_eq!(
            ranked(&entries, "lstord"),
            [(100, score_term("list orders", "lstord").unwrap())]
        );
        assert_eq!(ranked(&entries, "post checkout /v1/orders").len(), 102);
        assert!(ranked(&entries, "get /v1/orders").is_empty());
        assert!(action_score("Import OpenAPI", "swagger").is_some());
        assert!(action_score("Manage environments", "env").is_some());
    }

    #[test]
    fn handles_unicode_and_keeps_collection_order_for_ties() {
        let entries = [entry("São Paulo"), entry("São Pedro")];
        assert_eq!(ranked(&entries, "são")[0].0, 0);
        assert_eq!(ranked(&entries, "sãp").len(), 2);
        assert!(ranked(&entries, "xxx").is_empty());
    }

    #[test]
    fn recent_ids_are_unique_and_bounded() {
        let mut ids = Vec::new();
        for id in ["one", "two", "three", "one", "four"] {
            remember(&mut ids, id);
        }
        assert_eq!(ids, ["four", "one", "three"]);
    }
}
