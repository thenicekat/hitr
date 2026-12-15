//! Group only the visible batch, preserving file paths and collection order.
use super::{REQUEST_BATCH_SIZE, RequestListItem};
use crate::icons::{Icon, Symbol};
use crate::types::Collection;
use dioxus::prelude::*;

#[component]
pub(super) fn Library(
    collection: Signal<Collection>,
    filter: Signal<String>,
    mut visible_count: Signal<usize>,
    selected: Option<String>,
    disabled: bool,
    on_select: EventHandler<String>,
) -> Element {
    let groups = use_memo(move || {
        let query = filter.read().to_lowercase();
        let mut groups: Vec<(String, Vec<RequestListItem>)> = Vec::new();
        let mut lookup = std::collections::HashMap::new();
        let mut matches = 0;
        let limit = visible_count();
        for req in &collection.read().requests {
            if !query.is_empty() {
                let haystack = format!(
                    "{} {} {} {}",
                    req.info.name, req.http.url, req.rel_path, req.http.method
                )
                .to_lowercase();
                if !query.split_whitespace().all(|word| haystack.contains(word)) {
                    continue;
                }
            }
            matches += 1;
            if matches > limit {
                continue;
            }
            let path = req
                .rel_path
                .rsplit_once('/')
                .map_or("", |(folder, _)| folder);
            let index = *lookup.entry(path.to_owned()).or_insert_with(|| {
                groups.push((path.to_owned(), Vec::new()));
                groups.len() - 1
            });
            groups[index].1.push(RequestListItem {
                id: req.id.clone(),
                name: req.info.name.clone(),
                method: req.http.method.clone(),
                rel_path: req.rel_path.clone(),
            });
        }
        (groups, matches)
    });
    let data = groups.read();
    let (folders, count) = &*data;
    rsx! {
        div { class: "list", aria_label: "Requests", role: "group",
            for (path, requests) in folders {
                Folder {
                    key: "{path}",
                    path: path.clone(),
                    requests: requests.clone(),
                    searching: !filter.read().is_empty(),
                    selected: selected.clone(),
                    disabled,
                    on_select,
                }
            }
            if *count == 0 {
                div { class: "list-empty",
                    if filter.read().is_empty() {
                        "Saved requests will appear here."
                    } else {
                        "No matches. Try a name, method or URL."
                    }
                }
            }
            if *count > visible_count() {
                button {
                    class: "btn load-more",
                    onclick: move |_| visible_count += REQUEST_BATCH_SIZE,
                    "Show more requests"
                }
            }
        }
    }
}

#[component]
fn Folder(
    path: String,
    requests: Vec<RequestListItem>,
    searching: bool,
    selected: Option<String>,
    disabled: bool,
    on_select: EventHandler<String>,
) -> Element {
    let mut collapsed = use_signal(|| false);
    let contains_selection = requests.iter().any(|r| Some(&r.id) == selected.as_ref());
    use_effect(use_reactive((&selected, &searching), move |_| {
        if contains_selection || searching {
            collapsed.set(false);
        }
    }));
    rsx! {
        section { class: "folder",
            button {
                class: "folder-heading",
                aria_expanded: !collapsed(),
                title: "{path}",
                onclick: move |_| collapsed.toggle(),
                Icon { symbol: Symbol::Down }
                Icon { symbol: Symbol::Folder }
                span {
                    if path.is_empty() {
                        "Requests"
                    } else {
                        "{path}"
                    }
                }
                small { "{requests.len()}" }
            }
            if !collapsed() {
                for req in requests {
                    button {
                        key: "{req.id}",
                        title: "{req.rel_path}",
                        disabled,
                        aria_current: if selected.as_ref() == Some(&req.id) { "true" } else { "false" },
                        class: if selected.as_ref() == Some(&req.id) { "request-row selected" } else { "request-row" },
                        onclick: move |_| on_select.call(req.id.clone()),
                        span { class: "method method-{req.method.to_lowercase()}", "{req.method}" }
                        span { class: "row-title", "{req.name}" }
                    }
                }
            }
        }
    }
}
