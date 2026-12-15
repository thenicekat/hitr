#![allow(non_snake_case)]

use dioxus::prelude::*;

// -----------------------------------------------------------------------------
// JSON tree — virtual scroll edition.
//
// Instead of recursing into components per node, we flatten the JSON into a
// Vec<Line> once. Each Line is one visible row. The renderer keeps track of
// scroll position + viewport height, then mounts only the ~40 rows that fit
// on screen (plus a small overscan buffer). Collapsing a node hides its
// subtree by filtering the flat index list, which is O(n) once — not a re-diff
// of thousands of components.
// -----------------------------------------------------------------------------

const ROW_HEIGHT: f64 = 20.0;
const OVERSCAN: usize = 8;

#[derive(Clone, PartialEq)]
enum LineKind {
    /// Object/array opening bracket. `id` is the node id; `count` is # children.
    Open {
        key: Option<String>,
        id: usize,
        is_array: bool,
        count: usize,
        trailing_comma: bool,
    },
    /// Closing bracket. `id` matches the Open. `trailing_comma` = need "," after.
    Close {
        id: usize,
        is_array: bool,
        trailing_comma: bool,
    },
    /// A leaf key/value line inside an object.
    Kv {
        key: Option<String>,
        value: String,
        class: &'static str,
        trailing_comma: bool,
    },
    /// A leaf value line inside an array.
    Item {
        value: String,
        class: &'static str,
        trailing_comma: bool,
    },
}

#[derive(Clone, PartialEq)]
struct Line {
    depth: usize,
    /// Chain of parent node ids from root to this line. Used to test collapse.
    ancestors: Vec<usize>,
    kind: LineKind,
}

/// Flatten a JSON value into a linear sequence of visible lines.
fn flatten(v: &serde_json::Value) -> Vec<Line> {
    let mut out = Vec::new();
    let mut next_id = 0usize;
    walk(v, 0, &[], None, true, &mut next_id, &mut out);
    out
}

fn walk(
    v: &serde_json::Value,
    depth: usize,
    ancestors: &[usize],
    key: Option<&str>,
    is_last: bool,
    next_id: &mut usize,
    out: &mut Vec<Line>,
) {
    let key_str = key.map(|k| serde_json::to_string(k).unwrap_or_else(|_| format!("\"{}\"", k)));
    let trailing = !is_last;
    match v {
        serde_json::Value::Object(obj) => {
            let id = *next_id;
            *next_id += 1;
            let mut new_ancestors = ancestors.to_vec();
            out.push(Line {
                depth,
                ancestors: new_ancestors.clone(),
                kind: LineKind::Open {
                    key: key_str,
                    id,
                    is_array: false,
                    count: obj.len(),
                    trailing_comma: trailing,
                },
            });
            new_ancestors.push(id);
            let entries: Vec<(&String, &serde_json::Value)> = obj.iter().collect();
            let n = entries.len();
            for (i, (k, val)) in entries.iter().enumerate() {
                walk(
                    val,
                    depth + 1,
                    &new_ancestors,
                    Some(k.as_str()),
                    i + 1 == n,
                    next_id,
                    out,
                );
            }
            out.push(Line {
                depth,
                ancestors: ancestors.to_vec(),
                kind: LineKind::Close {
                    id,
                    is_array: false,
                    trailing_comma: trailing,
                },
            });
        }
        serde_json::Value::Array(arr) => {
            let id = *next_id;
            *next_id += 1;
            let mut new_ancestors = ancestors.to_vec();
            out.push(Line {
                depth,
                ancestors: new_ancestors.clone(),
                kind: LineKind::Open {
                    key: key_str,
                    id,
                    is_array: true,
                    count: arr.len(),
                    trailing_comma: trailing,
                },
            });
            new_ancestors.push(id);
            let n = arr.len();
            for (i, item) in arr.iter().enumerate() {
                walk(
                    item,
                    depth + 1,
                    &new_ancestors,
                    None,
                    i + 1 == n,
                    next_id,
                    out,
                );
            }
            out.push(Line {
                depth,
                ancestors: ancestors.to_vec(),
                kind: LineKind::Close {
                    id,
                    is_array: true,
                    trailing_comma: trailing,
                },
            });
        }
        serde_json::Value::Null => {
            out.push(Line {
                depth,
                ancestors: ancestors.to_vec(),
                kind: match key_str {
                    Some(k) => LineKind::Kv {
                        key: Some(k),
                        value: "null".into(),
                        class: "j-null",
                        trailing_comma: trailing,
                    },
                    None => LineKind::Item {
                        value: "null".into(),
                        class: "j-null",
                        trailing_comma: trailing,
                    },
                },
            });
        }
        serde_json::Value::Bool(b) => {
            let val = b.to_string();
            out.push(Line {
                depth,
                ancestors: ancestors.to_vec(),
                kind: match key_str {
                    Some(k) => LineKind::Kv {
                        key: Some(k),
                        value: val,
                        class: "j-bool",
                        trailing_comma: trailing,
                    },
                    None => LineKind::Item {
                        value: val,
                        class: "j-bool",
                        trailing_comma: trailing,
                    },
                },
            });
        }
        serde_json::Value::Number(n) => {
            let val = n.to_string();
            out.push(Line {
                depth,
                ancestors: ancestors.to_vec(),
                kind: match key_str {
                    Some(k) => LineKind::Kv {
                        key: Some(k),
                        value: val,
                        class: "j-num",
                        trailing_comma: trailing,
                    },
                    None => LineKind::Item {
                        value: val,
                        class: "j-num",
                        trailing_comma: trailing,
                    },
                },
            });
        }
        serde_json::Value::String(s) => {
            let val = serde_json::to_string(s).unwrap_or_else(|_| format!("\"{}\"", s));
            out.push(Line {
                depth,
                ancestors: ancestors.to_vec(),
                kind: match key_str {
                    Some(k) => LineKind::Kv {
                        key: Some(k),
                        value: val,
                        class: "j-str",
                        trailing_comma: trailing,
                    },
                    None => LineKind::Item {
                        value: val,
                        class: "j-str",
                        trailing_comma: trailing,
                    },
                },
            });
        }
    }
}

/// Compute the list of line indices visible under the current `collapsed` set.
/// A line is visible unless any of its ancestor ids is in collapsed. Skips
/// entire subtrees efficiently by tracking a hide-until-close counter.
fn line_matches(line: &Line, needle_lower: &str) -> bool {
    match &line.kind {
        LineKind::Open { key, .. } => key
            .as_ref()
            .is_some_and(|k| k.to_lowercase().contains(needle_lower)),
        LineKind::Kv { key, value, .. } => {
            key.as_deref()
                .map(|k| k.to_lowercase().contains(needle_lower))
                .unwrap_or(false)
                || value.to_lowercase().contains(needle_lower)
        }
        LineKind::Item { value, .. } => value.to_lowercase().contains(needle_lower),
        _ => false,
    }
}

fn compute_visible(
    lines: &[Line],
    collapsed: &std::collections::HashSet<usize>,
    query: &str,
) -> Vec<usize> {
    // Retain parent brackets for leaf matches and the complete subtree when
    // the matching text is a container name. Only the viewport is mounted.
    if !query.is_empty() {
        let needle = query.to_lowercase();
        let mut parents = std::collections::HashSet::new();
        let mut keep = vec![false; lines.len()];
        let mut subtree = None;
        for (i, line) in lines.iter().enumerate() {
            if let Some(root) = subtree {
                keep[i] = true;
                if matches!(line.kind, LineKind::Close { id, .. } if id == root) {
                    subtree = None;
                }
            } else if line_matches(line, &needle) {
                keep[i] = true;
                parents.extend(line.ancestors.iter().copied());
                if let LineKind::Open { id, .. } = line.kind {
                    subtree = Some(id);
                }
            }
        }
        return lines
            .iter()
            .enumerate()
            .filter_map(|(i, line)| {
                let context = match &line.kind {
                    LineKind::Open { id, .. } | LineKind::Close { id, .. } => parents.contains(id),
                    _ => false,
                };
                (keep[i] || context).then_some(i)
            })
            .collect();
    }

    let mut out = Vec::with_capacity(lines.len());
    let mut hide_ids: Vec<usize> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        // Are we inside a collapsed subtree? If any of this line's ancestors
        // is currently in the hide stack, skip. Except the Open line of a
        // collapsed node itself, which stays visible so user can toggle it.
        let inside_hidden = hide_ids.iter().any(|h| line.ancestors.contains(h));
        if !inside_hidden {
            out.push(i);
        }
        match &line.kind {
            LineKind::Open { id, .. } => {
                if collapsed.contains(id) {
                    hide_ids.push(*id);
                }
            }
            LineKind::Close { id, .. } => {
                if let Some(pos) = hide_ids.iter().position(|h| h == id) {
                    hide_ids.remove(pos);
                    // Also hide the Close row itself: rewind out if we just
                    // pushed a Close under a collapse trigger. Simpler: drop
                    // the last pushed index if it matches this Close.
                    if !inside_hidden && out.last() == Some(&i) {
                        out.pop();
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Compact summary label for a collapsed node.
fn collapsed_summary(kind: &LineKind) -> String {
    match kind {
        LineKind::Open {
            is_array: true,
            count,
            ..
        } => format!("[ …{} items ]", count),
        LineKind::Open {
            is_array: false,
            count,
            ..
        } => format!("{{ …{} keys }}", count),
        _ => String::new(),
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
    let mut collapsed = use_signal(|| {
        lines
            .peek()
            .iter()
            .filter_map(|line| match line.kind {
                LineKind::Open {
                    id,
                    count,
                    is_array,
                    ..
                } if line.depth >= 4 || (line.depth > 0 && is_array && count > 20) => Some(id),
                _ => None,
            })
            .collect::<std::collections::HashSet<_>>()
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
    let match_count = use_memo(move || {
        let q = query.read();
        if q.is_empty() {
            return 0usize;
        }
        let needle = q.to_lowercase();
        lines
            .read()
            .iter()
            .filter(|l| line_matches(l, &needle))
            .count()
    });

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
                            if match_count() == 1 {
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
                onscroll: move |e| {
                    // Dioxus scroll event carries no delta by default; read from DOM.
                    let _ = e;
                    if let Some(el) = web_sys::window()
                        .and_then(|w| w.document())
                        .and_then(|d| d.query_selector(".json-viewport").ok().flatten())
                    {
                        scroll_top.set(el.scroll_top() as f64);
                    }
                },
                {
                    // Snapshot only the window we need — cloning the entire lines
                    // Vec on every scroll tick pegs the CPU on large responses.
                    let vis_r = visible.read();
                    let total_h = vis_r.len() as f64 * ROW_HEIGHT;
                    let start = ((*scroll_top.read() / ROW_HEIGHT) as usize)
                        .saturating_sub(OVERSCAN)
                        .min(vis_r.len());
                    let visible_count = (*viewport_h.read() / ROW_HEIGHT).ceil() as usize
                        + OVERSCAN * 2;
                    let end = (start + visible_count).min(vis_r.len());
                    let offset_y = start as f64 * ROW_HEIGHT;
                    let window_indices: Vec<usize> = vis_r[start..end].to_vec();
                    drop(vis_r);
                    let lines_r = lines.read();
                    let window: Vec<Line> = window_indices
                        .iter()
                        .map(|&i| lines_r[i].clone())
                        .collect();
                    drop(lines_r);
                    rsx! {
                        div { class: "json-spacer", style: "height: {total_h}px; position: relative;",
                            div {
                                class: "json-window",
                                style: "position: absolute; top: {offset_y}px; left: 0; right: 0;",
                                for (line, position) in window.iter().zip(window_indices) {
                                    {
                                        let line = line.clone();
                                        let pad = line.depth * 16;
                                        let comma = |t: bool| if t { "," } else { "" };
                                        let row = match &line.kind {
                                            LineKind::Open { key, id, is_array, count: _, trailing_comma } => {
                                                let searching = !query.read().is_empty();
                                                let is_col = !searching && collapsed.read().contains(id);
                                                let node_id = *id;

                                                let brace = if *is_array { "[" } else { "{" };
                                                let summary = if is_col {
                                                    collapsed_summary(&line.kind)
                                                } else {
                                                    String::new()
                                                };
                                                let tail = comma(is_col && *trailing_comma);
                                                rsx! {
                                                    div {
                                                        class: "j-row",
                                                        "data-line": "{position + 1}",
                                                        style: "padding-left: {pad + 70}px",
                                                        button {
                                                            class: "j-toggle",
                                                            aria_expanded: !is_col,
                                                            disabled: searching,
                                                            aria_label: if is_col { "Expand JSON" } else { "Collapse JSON" },
                                                            onclick: move |_| {
                                                                let mut s = collapsed.read().clone();
                                                                if !s.insert(node_id) {
                                                                    s.remove(&node_id);
                                                                }
                                                                collapsed.set(s);
                                                            },
                                                            crate::icons::Icon { symbol: crate::icons::Symbol::Down }
                                                        }
                                                        if let Some(label) = key {
                                                            span { class: "j-key", "{label}" }
                                                            span { class: "j-punct", ": " }
                                                        }
                                                        if is_col {
                                                            span { class: "j-summary", "{summary}{tail}" }
                                                        } else {
                                                            span { class: "j-punct", "{brace}" }
                                                        }
                                                    }
                                                }
                                            }
                                            LineKind::Close { id: _, is_array, trailing_comma } => {
                                                let brace = if *is_array { "]" } else { "}" };
                                                let tail = comma(*trailing_comma);
                                                rsx! {
                                                    div {
                                                        class: "j-row",
                                                        "data-line": "{position + 1}",
                                                        style: "padding-left: {pad + 70}px",
                                                        span { class: "j-punct", "{brace}{tail}" }
                                                    }
                                                }
                                            }
                                            LineKind::Kv { key, value, class, trailing_comma } => {
                                                let tail = comma(*trailing_comma);
                                                let k = key.clone().unwrap_or_default();
                                                let cls = *class;
                                                let v = value.clone();
                                                rsx! {
                                                    div {
                                                        class: "j-row",
                                                        "data-line": "{position + 1}",
                                                        style: "padding-left: {pad + 70}px",
                                                        span { class: "j-key", "{k}" }
                                                        span { class: "j-punct", ": " }
                                                        span { class: "{cls}", "{v}{tail}" }
                                                    }
                                                }
                                            }
                                            LineKind::Item { value, class, trailing_comma } => {
                                                let tail = comma(*trailing_comma);
                                                let cls = *class;
                                                let v = value.clone();
                                                rsx! {
                                                    div {
                                                        class: "j-row",
                                                        "data-line": "{position + 1}",
                                                        style: "padding-left: {pad + 70}px",
                                                        span { class: "{cls}", "{v}{tail}" }
                                                    }
                                                }
                                            }
                                        };
                                        rsx! {
                                            {row}
                                        }
                                    }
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
        assert_eq!(compute_visible(&lines, &collapsed, ""), vec![0, 1, 6, 7]);
        for term in ["RECORDS", "alex"] {
            assert_eq!(
                compute_visible(&lines, &collapsed, term),
                vec![0, 1, 2, 3, 4, 5, 7]
            );
        }
        assert!(
            matches!(&lines[1].kind, LineKind::Open { key: Some(key), trailing_comma: true, .. } if key == "\"records\"")
        );
        assert!(compute_visible(&lines, &collapsed, "unknown").is_empty());
    }

    #[test]
    fn matching_an_empty_container_keeps_its_name_and_both_brackets() {
        let lines = flatten(&json!({"a": {}, "b": []}));
        assert_eq!(
            compute_visible(&lines, &Default::default(), "b"),
            vec![0, 3, 4, 5]
        );
    }
}
