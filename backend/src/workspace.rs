//! Small local preferences shared by collections and the desktop shell.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Session {
    pub request: Option<String>,
    pub environment: Option<String>,
    pub draft: Option<crate::model::Request>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub root: String,
    pub recent: Vec<String>,
    pub sessions: BTreeMap<String, Session>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub mcp_json_body_collections: BTreeSet<String>,
    pub history_enabled: bool,
    pub side_by_side: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            root: String::new(),
            recent: Vec::new(),
            sessions: BTreeMap::new(),
            mcp_json_body_collections: BTreeSet::new(),
            history_enabled: true,
            side_by_side: false,
        }
    }
}
fn path() -> Result<PathBuf, String> {
    crate::paths::config_path().ok_or_else(|| "Could not find application storage.".into())
}
pub fn read() -> Result<Preferences, String> {
    let path = path()?;
    if !path.exists() {
        return Ok(Preferences::default());
    }
    serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
        .map_err(|e| format!("Could not read preferences: {e}"))
}
fn write(prefs: &Preferences) -> Result<(), String> {
    crate::loader::atomic_write(
        &path()?,
        &serde_json::to_vec_pretty(prefs).map_err(|e| e.to_string())?,
    )
}
static PREFERENCES_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub fn update(change: impl FnOnce(&mut Preferences)) -> Result<(), String> {
    let _lock = PREFERENCES_LOCK.lock().map_err(|e| e.to_string())?;
    let mut prefs = read()?;
    change(&mut prefs);
    write(&prefs)
}
pub fn select(root: &Path) -> Result<(), String> {
    let root = root.to_string_lossy().to_string();
    update(|prefs| {
        prefs.root.clone_from(&root);
        prefs.recent.retain(|path| path != &root);
        prefs.recent.insert(0, root);
        prefs.recent.truncate(10);
    })
}
pub fn backup(root: &Path, destination: &Path, notes: Option<&Path>) -> Result<(), String> {
    use std::io::Write;
    let parent = destination.parent().ok_or("Choose a destination folder.")?;
    let file = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipWriter::new(file.reopen().map_err(|e| e.to_string())?);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o600);
    for entry in walkdir::WalkDir::new(root)
        .into_iter()
        .filter_entry(|entry| {
            entry.depth() == 0 || !entry.file_name().to_string_lossy().starts_with('.')
        })
    {
        let entry = entry.map_err(|e| e.to_string())?;
        if !entry.file_type().is_file() || entry.path() == destination {
            continue;
        }
        let relative = entry.path().strip_prefix(root).map_err(|e| e.to_string())?;
        let name = format!("collection/{}", relative.to_string_lossy());
        zip.start_file(name, options).map_err(|e| e.to_string())?;
        std::io::copy(
            &mut std::fs::File::open(entry.path()).map_err(|e| e.to_string())?,
            &mut zip,
        )
        .map_err(|e| e.to_string())?;
    }
    if let Some(notes) = notes.filter(|path| path.is_file()) {
        zip.start_file("notes.json", options)
            .map_err(|e| e.to_string())?;
        zip.write_all(&std::fs::read(notes).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }
    zip.start_file("README.txt", options)
        .map_err(|e| e.to_string())?;
    zip.write_all(b"Hitr backup\n\nOpen the extracted collection folder in Hitr. It contains your saved requests and environment definitions. Credential values remain in the separately encrypted local vault and are not included. Re-enter credentials on a new Mac. notes.json is a copy of your notebook; keep a copy of the current notebook before restoring it in Hitr application storage. Response history and deleted files are excluded. Protect this archive: notes and legacy request files can contain sensitive data.\n").map_err(|e| e.to_string())?;
    zip.finish()
        .map_err(|e| e.to_string())?
        .sync_all()
        .map_err(|e| e.to_string())?;
    file.persist(destination).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backup_contains_collection_and_notes_and_excludes_history_and_deleted_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("collection");
        std::fs::create_dir_all(root.join(".hitr/history")).unwrap();
        std::fs::create_dir_all(root.join(".hitr/trash")).unwrap();
        std::fs::write(root.join("request.yml"), "info: {name: Test}").unwrap();
        std::fs::write(
            root.join(".hitr/history/response.jsonl"),
            "private response",
        )
        .unwrap();
        std::fs::write(root.join(".hitr/trash/deleted.yml"), "deleted").unwrap();
        let notes = dir.path().join("notes.json");
        std::fs::write(&notes, "{\"notes\":[]}").unwrap();
        let destination = dir.path().join("backup.zip");
        backup(&root, &destination, Some(&notes)).unwrap();
        let archive = zip::ZipArchive::new(std::fs::File::open(destination).unwrap()).unwrap();
        let names: Vec<_> = archive.file_names().collect::<Result<_, _>>().unwrap();
        assert!(names.iter().any(|n| n == "collection/request.yml"));
        assert!(names.iter().any(|n| n == "notes.json"));
        assert!(!names.iter().any(|name| name.contains("history")
            || name.contains("trash")
            || name.contains("vault")));
    }
}
