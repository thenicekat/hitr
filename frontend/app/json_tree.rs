#![allow(non_snake_case)]

use dioxus::prelude::*;
use serde_json::Value;
use std::collections::HashSet;

const ROW_HEIGHT: f64 = 20.0;
const OVERSCAN: usize = 8;

enum LineKind {
    Open { is_array: bool, count: usize },
    Close { is_array: bool },
    Value { text: String, class: &'static str },
}

struct Line {
    depth: usize,
    key: Option<String>,
    trailing_comma: bool,
    // Inclusive range: opening rows point to their closing bracket, other rows to themselves.
    end: usize,
    kind: LineKind,
}

fn flatten(value: &Value) -> Vec<Line> {
    let mut out = Vec::new();
    walk(value, 0, None, false, &mut out);
    out
}

fn walk(value: &Value, depth: usize, key: Option<&str>, trailing_comma: bool, out: &mut Vec<Line>) {
    let start = out.len();
    let kind = match value {
        Value::Object(obj) => LineKind::Open {
            is_array: false,
            count: obj.len(),
        },
        Value::Array(arr) => LineKind::Open {
            is_array: true,
            count: arr.len(),
        },
        _ => LineKind::Value {
            text: value.to_string(),
            class: match value {
                Value::Null => "j-null",
                Value::Bool(_) => "j-bool",
                Value::Number(_) => "j-num",
                _ => "j-str",
            },
        },
    };
    out.push(Line {
        depth,
        key: key.map(|k| serde_json::to_string(k).unwrap()),
        trailing_comma,
        end: start,
        kind,
    });
    match value {
        Value::Object(obj) => {
            for (i, (key, child)) in obj.iter().enumerate() {
                walk(child, depth + 1, Some(key), i + 1 < obj.len(), out);
            }
        }
        Value::Array(arr) => {
            for (i, child) in arr.iter().enumerate() {
                walk(child, depth + 1, None, i + 1 < arr.len(), out);
            }
        }
        _ => return,
    }
    out[start].end = out.len();
    out.push(Line {
        depth,
        key: None,
        trailing_comma,
        end: out.len(),
        kind: LineKind::Close {
            is_array: value.is_array(),
        },
    });
}

#[derive(PartialEq)]
struct Visible {
    rows: Vec<usize>,
    matches: usize,
}

fn compute_visible(lines: &[Line], collapsed: &HashSet<usize>, query: &str) -> Visible {
    if query.is_empty() {
        let mut rows = Vec::new();
        let mut i = 0;
        while i < lines.len() {
            rows.push(i);
            i = if collapsed.contains(&i) {
                lines[i].end + 1
            } else {
                i + 1
            };
        }
        return Visible { rows, matches: 0 };
    }

    // A matching key includes its subtree. Other matches need only the enclosing brackets.
    let needle = query.to_lowercase();
    let contains = |text: &str| text.to_lowercase().contains(&needle);
    let mut keep = vec![false; lines.len()];
    let mut parents = Vec::<usize>::new();
    let mut matches = 0;
    for (i, line) in lines.iter().enumerate() {
        parents.truncate(line.depth);
        if line.key.as_deref().is_some_and(contains)
            || matches!(&line.kind, LineKind::Value { text, .. } if contains(text))
        {
            matches += 1;
            keep[i..=line.end].fill(true);
            for &parent in &parents {
                keep[parent] = true;
                keep[lines[parent].end] = true;
            }
        }
        if matches!(line.kind, LineKind::Open { .. }) {
            parents.push(i);
        }
    }
    let rows = keep
        .into_iter()
        .enumerate()
        .filter_map(|(i, show)| show.then_some(i))
        .collect();
    Visible { rows, matches }
}

fn render_line(
    line: &Line,
    position: usize,
    searching: bool,
    mut collapsed: Signal<HashSet<usize>>,
) -> Element {
    let pad = line.depth * 16 + 70;
    let is_collapsed = !searching && collapsed.read().contains(&position);
    let tail = if line.trailing_comma { "," } else { "" };
    rsx! {
        div {
            class: "j-row",
            "data-line": "{position + 1}",
            style: "padding-left: {pad}px",
            if matches!(line.kind, LineKind::Open { .. }) {
                button {
                    class: "j-toggle",
                    aria_expanded: !is_collapsed,
                    disabled: searching,
                    aria_label: if is_collapsed { "Expand JSON" } else { "Collapse JSON" },
                    onclick: move |_| {
                        let mut ids = collapsed.write();
                        if !ids.insert(position) {
                            ids.remove(&position);
                        }
                    },
                    crate::icons::Icon { symbol: crate::icons::Symbol::Down }
                }
            }
            if let Some(label) = &line.key {
                span { class: "j-key", "{label}" }
                span { class: "j-punct", ": " }
            }
            match &line.kind {
                LineKind::Open { is_array, count } if is_collapsed => {
                    let summary = if *is_array { format!("[ …{count} items ]") } else { format!("{{ …{count} keys }}") };
                    rsx! { span { class: "j-summary", "{summary}{tail}" } }
                }
                LineKind::Open { is_array, .. } => {
                    let brace = if *is_array { "[" } else { "{" };
                    rsx! { span { class: "j-punct", "{brace}" } }
                }
                LineKind::Close { is_array } => {
                    let brace = if *is_array { "]" } else { "}" };
                    rsx! { span { class: "j-punct", "{brace}{tail}" } }
                }
                LineKind::Value { text, class } => rsx! { span { class: "{class}", "{text}{tail}" } },
            }
        }
    }
}

#[component]
pub(super) fn JsonTree(text: String, mut search_open: Signal<bool>) -> Element {
    // The parent keys the viewer by response revision. Scrolling, resizing,
    // and filtering must never reparse or clone the full response.
    let lines = use_signal(|| {
        serde_json::from_str::<serde_json::Value>(&text)
            .map(|root| flatten(&root))
            .unwrap_or_default()
    });
    if lines.read().is_empty() {
        return rsx! {
            pre { class: "body-json", "{text}" }
        };
    }
    let collapsed = use_signal(|| {
        lines
            .peek()
            .iter()
            .enumerate()
            .filter_map(|(id, line)| match line.kind {
                LineKind::Open { count, is_array }
                    if line.depth >= 4 || (line.depth > 0 && is_array && count > 20) =>
                {
                    Some(id)
                }
                _ => None,
            })
            .collect::<HashSet<_>>()
    });
    let mut scroll_top = use_signal(|| 0.0f64);
    let mut viewport_h = use_signal(|| 400.0f64);
    let mut query = use_signal(String::new);

    use_effect(move || {
        if !search_open() {
            query.set(String::new());
        }
    });
    use_effect(move || {
        let _ = query.read();
        scroll_top.set(0.);
        document::eval("document.querySelector('.json-viewport')?.scrollTo(0,0)");
    });
    let visible =
        use_memo(move || compute_visible(&lines.read(), &collapsed.read(), &query.read()));
    let match_count = visible.read().matches;

    rsx! {
        div { class: "json-tree-wrap",
            if search_open() {
                div { class: "json-search",
                    crate::icons::Icon { symbol: crate::icons::Symbol::Search }
                    input {
                        class: "json-search-input",
                        autofocus: true,
                        onmounted: move |el| async move {
                            let _ = el.data().set_focus(true).await;
                        },
                        aria_label: "Search response",
                        placeholder: "Search response…",
                        value: "{query}",
                        oninput: move |e| {
                            query.set(e.value());
                            scroll_top.set(0.0);
                        },
                        onkeydown: move |e| {
                            if e.key() == Key::Escape {
                                search_open.set(false);
                                document::eval("document.getElementById('find-response')?.focus()");
                            }
                        },
                    }
                    if !query.read().is_empty() {
                        span { class: "muted small", role: "status",
                            if match_count == 1 {
                                "1 match"
                            } else {
                                "{match_count} matches"
                            }
                        }
                        button {
                            class: "btn small ghost",
                            onclick: move |_| query.set(String::new()),
                            "Clear"
                        }
                    }
                }
            }
            div {
                class: "json-viewport",
                tabindex: "0",
                aria_label: "JSON response",
                onresize: move |e| {
                    let Ok(size) = e.get_content_box_size() else { return };
                    if *viewport_h.peek() != size.height {
                        viewport_h.set(size.height);
                    }
                },
                onscroll: move |_| {
                    if let Some(el) = web_sys::window()
                        .and_then(|w| w.document())
                        .and_then(|d| d.query_selector(".json-viewport").ok().flatten())
                    {
                        scroll_top.set(el.scroll_top() as f64);
                    }
                },
                {
                    let visible = visible.read();
                    let rows = &visible.rows;
                    let lines = lines.read();
                    let searching = !query.read().is_empty();
                    let total_h = rows.len() as f64 * ROW_HEIGHT;
                    let start = ((*scroll_top.read() / ROW_HEIGHT) as usize)
                        .saturating_sub(OVERSCAN)
                        .min(rows.len());
                    let visible_count = (*viewport_h.read() / ROW_HEIGHT).ceil() as usize
                        + OVERSCAN * 2;
                    let end = (start + visible_count).min(rows.len());
                    let offset_y = start as f64 * ROW_HEIGHT;
                    rsx! {
                        div { class: "json-spacer", style: "height: {total_h}px",
                            div {
                                class: "json-window",
                                style: "top: {offset_y}px",
                                for &position in &rows[start..end] {
                                    {render_line(&lines[position], position, searching, collapsed)}
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nested_keys_are_searchable_and_keep_balanced_subtrees() {
        let lines = flatten(&json!({"records": [{"name": "Alex"}], "z": 3}));
        let collapsed = [1].into_iter().collect();
        assert_eq!(
            compute_visible(&lines, &collapsed, "").rows,
            vec![0, 1, 6, 7]
        );
        for term in ["RECORDS", "alex"] {
            assert_eq!(
                compute_visible(&lines, &collapsed, term).rows,
                vec![0, 1, 2, 3, 4, 5, 7]
            );
        }
        assert_eq!(lines[1].key.as_deref(), Some("\"records\""));
        assert!(lines[1].trailing_comma);
        assert!(
            compute_visible(&lines, &collapsed, "unknown")
                .rows
                .is_empty()
        );
    }

    #[test]
    fn matching_an_empty_container_keeps_its_name_and_both_brackets() {
        let lines = flatten(&json!({"a": {}, "b": []}));
        assert_eq!(
            compute_visible(&lines, &Default::default(), "b").rows,
            vec![0, 3, 4, 5]
        );
    }

    #[test]
    fn expanding_an_outer_array_preserves_inner_collapses() {
        let lines = flatten(&json!([[true, null], [1, "two"]]));
        let mut collapsed = HashSet::from([0, 1, 5]);
        assert_eq!(compute_visible(&lines, &collapsed, "").rows, [0]);
        collapsed.remove(&0);
        assert_eq!(compute_visible(&lines, &collapsed, "").rows, [0, 1, 5, 9]);
        let found = compute_visible(&lines, &collapsed, "T");
        assert_eq!(found.rows, [0, 1, 2, 4, 5, 7, 8, 9]);
        assert_eq!(found.matches, 2);
    }

    #[test]
    fn search_counts_matching_rows_inside_a_matching_container() {
        let lines = flatten(&json!({"a": {"a": "a", "b": 2}, "c": 3}));
        let found = compute_visible(&lines, &HashSet::new(), "a");
        assert_eq!(found.rows, [0, 1, 2, 3, 4, 6]);
        assert_eq!(found.matches, 2);
    }
}
