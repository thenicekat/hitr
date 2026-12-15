//! Filesystem I/O for Bruno collections.
//!
//! Walks a collection root, parses request/env yml files, and writes them
//! back on save. Bruno request files carry a fat `examples:` block of response
//! fixtures; we elide it before parse (~90% of file bytes, 0% of runtime
//! value) to keep cold load fast on large collections.

use crate::model::*;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::{io::Write, str::FromStr};
use walkdir::WalkDir;

// elide top-level `examples:` block; parse cost dominated by fixture bodies
fn elide_examples(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut skip = false;
    for line in s.split_inclusive('\n') {
        let stripped = line.trim_end_matches('\n');
        if !skip && stripped.starts_with("examples:") {
            skip = true;
            continue;
        }
        if skip {
            let first = stripped.chars().next();
            match first {
                None => {
                    out.push_str(line);
                    continue;
                }
                Some(c) if c == ' ' || c == '\t' || c == '#' => continue,
                _ => skip = false,
            }
        }
        out.push_str(line);
    }
    out
}

/// Strip query-string params from the URL that are already present in
/// `http.params`. Bruno stores the same key in both places; the frontend
/// tabs show duplicates. Called at parse time so no yml is written.
fn dedup_url_params(req: &mut Request) {
    let url = &req.http.url;
    let Some(q) = url.find('?') else { return };
    let base = &url[..q];
    let query = &url[q + 1..];
    let existing: std::collections::HashSet<&str> =
        req.http.params.iter().map(|p| p.name.as_str()).collect();
    let deduped: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            let key = pair.split('=').next().unwrap_or("");
            !existing.contains(key)
        })
        .collect();
    if deduped.is_empty() {
        req.http.url = base.to_string();
    } else {
        req.http.url = format!("{}?{}", base, deduped.join("&"));
    }
}

/// Recursively walks `root`, parses every `*.yml` that looks like a Bruno
/// request or an environment, and returns a fully-populated `Collection`.
///
/// Skipped: hidden dirs, `folder.yml`, `opencollection.yml`, files that fail
/// to parse (silently — a broken yml doesn't block loading the rest).
pub fn load_collection(root: &Path) -> Result<Collection, String> {
    std::fs::create_dir_all(root).map_err(|e| format!("Could not open collection: {e}"))?;
    let default_root = crate::paths::default_root();
    let mut c = Collection {
        root: root.to_string_lossy().to_string(),
        default_root: if default_root.is_dir() {
            default_root.to_string_lossy().into_owned()
        } else {
            String::new()
        },
        ..Default::default()
    };

    let env_dir = root.join("environments");
    if env_dir.is_dir() {
        for entry in std::fs::read_dir(&env_dir)
            .map_err(|e| e.to_string())?
            .flatten()
        {
            let p = entry.path();
            if p.extension().is_none_or(|x| x != "yml") {
                continue;
            }
            let raw = match std::fs::read_to_string(&p) {
                Ok(s) => s,
                Err(error) => {
                    c.warnings.push(format!("{}: {error}", p.display()));
                    continue;
                }
            };
            let mut env: Env = match serde_yaml::from_str(&raw) {
                Ok(v) => v,
                Err(error) => {
                    c.warnings.push(format!("{}: {error}", p.display()));
                    continue;
                }
            };
            if env.name.is_empty() {
                env.name = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string();
            }
            env.revision = revision(&raw);
            env.path = p.to_string_lossy().to_string();
            c.envs.push(env);
        }
    }
    c.envs.sort_by(|a, b| a.name.cmp(&b.name));

    for entry in WalkDir::new(root).into_iter().filter_entry(|e| {
        let name = e.file_name().to_string_lossy();
        e.depth() == 0 || !(name == "environments" || name.starts_with('.'))
    }) {
        let entry = match entry {
            Ok(e) => e,
            Err(error) => {
                c.warnings
                    .push(format!("Could not read a collection entry: {error}"));
                continue;
            }
        };
        if entry.file_type().is_dir() {
            continue;
        }
        let p = entry.path();
        if p.extension().is_none_or(|x| x != "yml") {
            continue;
        }
        let base = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if base == "folder.yml" || base == "opencollection.yml" {
            continue;
        }
        let raw = match std::fs::read_to_string(p) {
            Ok(s) => s,
            Err(error) => {
                c.warnings.push(format!("{}: {error}", p.display()));
                continue;
            }
        };
        let elided = elide_examples(&raw);
        let mut req: Request = match serde_yaml::from_str(&elided) {
            Ok(v) => v,
            Err(error) => {
                c.warnings.push(format!("{}: {error}", p.display()));
                continue;
            }
        };
        if req.info.r#type != "http" && req.http.method.is_empty() {
            continue;
        }
        req.path = p.to_string_lossy().to_string();
        req.rel_path = p
            .strip_prefix(root)
            .unwrap_or(p)
            .to_string_lossy()
            .to_string();
        req.id = req.rel_path.clone();
        req.revision = revision(&raw);
        dedup_url_params(&mut req);
        c.requests.push(req);
    }

    c.requests.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    crate::openapi::recover_mcp_schemas(root, &mut c.requests);
    Ok(c)
}

pub fn revision(raw: &str) -> String {
    hex::encode(Sha256::digest(raw.as_bytes()))
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("Choose a collection folder first.")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    if let Ok(metadata) = std::fs::metadata(path) {
        temp.as_file()
            .set_permissions(metadata.permissions())
            .map_err(|e| e.to_string())?;
    }
    temp.write_all(bytes).map_err(|e| e.to_string())?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    temp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

fn patch_mapping(
    target: &yaml_edit::Mapping,
    before: &serde_yaml::Mapping,
    after: &serde_yaml::Mapping,
    source: &yaml_edit::Mapping,
) {
    for (key, value) in after {
        let Some(key_text) = key.as_str() else {
            continue;
        };
        let old = before.get(key);
        if old == Some(value) {
            continue;
        }
        let target_node = target.get(key_text);
        let source_node = source.get(key_text);
        if let (Some(old_map), Some(new_map), Some(target_map), Some(source_map)) = (
            old.and_then(|v| v.as_mapping()),
            value.as_mapping(),
            target_node.as_ref().and_then(|v| v.as_mapping()),
            source_node.as_ref().and_then(|v| v.as_mapping()),
        ) {
            patch_mapping(target_map, old_map, new_map, source_map);
        } else if let (Some(old_items), Some(new_items), Some(target_seq), Some(source_seq)) = (
            old.and_then(|v| v.as_sequence()),
            value.as_sequence(),
            target_node.as_ref().and_then(|v| v.as_sequence()),
            source_node.as_ref().and_then(|v| v.as_sequence()),
        ) {
            // Align named rows before applying changes so deletion/reordering keeps each row's metadata.
            let mut current_items = old_items.clone();
            for (index, item) in new_items.iter().enumerate() {
                if let Some(name) = item.get("name").and_then(|name| name.as_str()) {
                    if let Some(found) = current_items
                        .iter()
                        .enumerate()
                        .skip(index)
                        .find(|(_, old)| {
                            old.get("name").and_then(|name| name.as_str()) == Some(name)
                        })
                        .map(|(index, _)| index)
                    {
                        if found != index {
                            if let Some(node) = target_seq.remove(found) {
                                target_seq.insert(index, node);
                            }
                            let old = current_items.remove(found);
                            current_items.insert(index, old);
                        }
                    } else if new_items.len() > current_items.len() && index < current_items.len() {
                        if let Some(node) = source_seq.get(index) {
                            target_seq.insert(index, node);
                            current_items.insert(index, item.clone());
                        }
                    }
                }
                if current_items.get(index) == Some(item) {
                    continue;
                }
                let t = target_seq.get(index);
                let n = source_seq.get(index);
                if let (Some(old_map), Some(new_map), Some(t_map), Some(n_map)) = (
                    current_items.get(index).and_then(|v| v.as_mapping()),
                    item.as_mapping(),
                    t.as_ref().and_then(|v| v.as_mapping()),
                    n.as_ref().and_then(|v| v.as_mapping()),
                ) {
                    patch_mapping(t_map, old_map, new_map, n_map);
                } else if let Some(node) = n {
                    if index < target_seq.len() {
                        target_seq.set(index, node);
                    } else {
                        target_seq.push(node);
                    }
                }
            }
            while target_seq.len() > new_items.len() {
                target_seq.remove(target_seq.len() - 1);
            }
        } else if let Some(node) = source_node {
            target.set(key_text, node);
        }
    }
    for key in before.keys() {
        if !after.contains_key(key) {
            if let Some(key) = key.as_str() {
                target.remove(key);
            }
        }
    }
}

fn update_yaml<T: serde::Serialize + for<'de> serde::Deserialize<'de>>(
    path: &Path,
    expected: &str,
    clean: &T,
) -> Result<(), String> {
    let new_yaml = serde_yaml::to_string(clean).map_err(|e| e.to_string())?;
    let output = if path.exists() {
        let raw = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        if !expected.is_empty() && revision(&raw) != expected {
            return Err("This file changed outside Hitr. Reload the collection before saving; your draft is still here.".into());
        }
        let old: T = serde_yaml::from_str(&elide_examples(&raw))
            .map_err(|e| format!("Could not read the existing file: {e}"))?;
        let before = serde_yaml::to_value(old).map_err(|e| e.to_string())?;
        let after = serde_yaml::to_value(clean).map_err(|e| e.to_string())?;
        let doc = yaml_edit::Document::from_str(&raw)
            .map_err(|e| format!("Could not safely edit this YAML file: {e}"))?;
        let source = yaml_edit::Document::from_str(&new_yaml).map_err(|e| e.to_string())?;
        patch_mapping(
            &doc.as_mapping().ok_or("Expected a YAML mapping")?,
            before.as_mapping().ok_or("Expected a YAML mapping")?,
            after.as_mapping().ok_or("Expected a YAML mapping")?,
            &source.as_mapping().ok_or("Expected a YAML mapping")?,
        );
        let output = doc.to_string();
        // Never replace a valid collection with malformed YAML.
        let _: serde_yaml::Value = serde_yaml::from_str(&output)
            .map_err(|e| format!("Could not preserve this file safely: {e}"))?;
        output
    } else {
        if !expected.is_empty() {
            return Err(
                "This file was moved or deleted outside Hitr. Save your draft as a new request."
                    .into(),
            );
        }
        new_yaml
    };
    atomic_write(path, output.as_bytes())
}

pub fn write_env(env: &Env) -> Result<(), String> {
    let mut clean = env.clone();
    let path = std::mem::take(&mut clean.path);
    let expected = std::mem::take(&mut clean.revision);
    if path.is_empty() {
        return Err("Choose a collection folder first.".into());
    }
    update_yaml(Path::new(&path), &expected, &clean)
}

pub fn write_request(req: &Request) -> Result<(), String> {
    let mut clean = req.clone();
    let path = std::mem::take(&mut clean.path);
    let expected = std::mem::take(&mut clean.revision);
    clean.rel_path.clear();
    clean.id.clear();
    if path.is_empty() {
        return Err("Save this draft before editing its file.".into());
    }
    update_yaml(Path::new(&path), &expected, &clean)
}

pub fn validate_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() || name == "." || name == ".." || name.contains(['/', '\\']) {
        return Err("Use a name without slashes.".into());
    }
    Ok(())
}

pub fn safe_folder(root: &Path, folder: &str) -> Result<PathBuf, String> {
    let canonical_root = root.canonicalize().map_err(|e| e.to_string())?;
    let folder = Path::new(folder);
    let relative = if folder.is_absolute() {
        folder
            .strip_prefix(&canonical_root)
            .or_else(|_| folder.strip_prefix(root))
            .map_err(|_| format!("Choose a folder inside {}.", root.display()))?
    } else {
        folder
    };
    let mut dir = canonical_root.clone();
    for part in relative.components() {
        match part {
            std::path::Component::CurDir => continue,
            std::path::Component::Normal(name) => dir.push(name),
            _ => return Err("Choose a folder inside this collection.".into()),
        }
        if dir.exists() {
            dir = dir.canonicalize().map_err(|e| e.to_string())?;
            if !dir.starts_with(&canonical_root) {
                return Err("Choose a folder inside this collection.".into());
            }
        } else {
            std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
        }
    }
    Ok(dir)
}

/// Create a new request yml at `<root>/<folder>/<name>.yml`. Errors if the
/// file already exists — we never overwrite silently.
pub fn create_request_file(
    root: &Path,
    folder: &str,
    name: &str,
    method: &str,
    url: &str,
) -> Result<PathBuf, String> {
    validate_name(name)?;
    let dir = safe_folder(root, folder)?;
    let file = dir.join(format!("{}.yml", name));
    if file.exists() {
        return Err(format!("already exists: {}", file.display()));
    }
    let req = Request {
        info: Info {
            name: name.to_string(),
            r#type: "http".to_string(),
            seq: 1,
        },
        http: HttpSpec {
            method: method.to_string(),
            url: url.to_string(),
            ..Default::default()
        },
        mcp_schema: None,
        path: file.to_string_lossy().to_string(),
        rel_path: String::new(),
        id: String::new(),
        revision: String::new(),
    };
    write_request(&req)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_preserve_examples_unknown_fields_comments_and_detect_external_changes() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("request.yml");
        let original = "# collection comment\ninfo:\n  name: Example\n  type: http\nhttp:\n  method: GET\n  url: https://example.test/old # destination\n  headers:\n    - name: X-Trace\n      value: old\n      custom: keep-me # row comment\n  vendor: retained\nexamples:\n  - name: Keep this example\n    response: {status: 200}\ncustom: {workflow: preserved}\n";
        std::fs::write(&path, original).unwrap();
        let mut req = load_collection(root.path()).unwrap().requests.remove(0);
        req.http.url = "https://example.test/new".into();
        req.http.headers[0].value = "new".into();
        write_request(&req).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        for retained in [
            "# collection comment",
            "# destination",
            "custom: keep-me # row comment",
            "vendor: retained",
            "Keep this example",
            "custom: {workflow: preserved}",
        ] {
            assert!(saved.contains(retained), "lost {retained} in {saved}");
        }
        assert!(!saved.contains("revision:"));
        assert!(!saved.contains("rel_path:"));
        assert!(write_request(&req).unwrap_err().contains("changed outside"));
        let mut req = load_collection(root.path()).unwrap().requests.remove(0);
        std::fs::write(&path, original).unwrap();
        req.http.url = "https://example.test/overwrite".into();
        assert!(write_request(&req).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), original);
    }
    #[test]
    fn broken_files_are_reported_without_hiding_valid_requests() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("bad.yml"), "http: [unclosed").unwrap();
        create_request_file(root.path(), "", "Good", "GET", "https://example.test/").unwrap();
        let collection = load_collection(root.path()).unwrap();
        assert_eq!(collection.requests.len(), 1);
        assert_eq!(collection.warnings.len(), 1);
        assert!(collection.warnings[0].contains("bad.yml"));
    }
}
