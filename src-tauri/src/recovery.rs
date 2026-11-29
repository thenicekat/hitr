//! Recoverable file deletion. Credentials stay encrypted until their environment is restored.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
struct Deleted {
    original: String,
    stored: String,
}

pub fn remove(root: &Path, path: &Path) -> Result<(), String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    let relative = path
        .strip_prefix(&root)
        .map_err(|_| "File is outside this collection.")?;
    let dir = root.join(".hitr/trash");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = format!(
        "{}-{}",
        crate::http::now_ms(),
        tempfile::Builder::new()
            .prefix("")
            .tempfile()
            .map_err(|e| e.to_string())?
            .path()
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
    );
    let stored = dir.join(&name);
    let entry = Deleted {
        original: relative.to_string_lossy().into_owned(),
        stored: name.clone(),
    };
    let manifest = dir.join(format!("{name}.json"));
    crate::loader::atomic_write(
        &manifest,
        &serde_json::to_vec(&entry).map_err(|e| e.to_string())?,
    )?;
    if let Err(error) = std::fs::rename(path, stored) {
        let _ = std::fs::remove_file(manifest);
        return Err(error.to_string());
    }
    Ok(())
}

pub fn restore(root: &Path) -> Result<String, String> {
    let dir = root.join(".hitr/trash");
    let mut manifests: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(|_| "There are no deleted files to restore.")?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    manifests.sort();
    for manifest in manifests.into_iter().rev() {
        let entry: Deleted =
            serde_json::from_slice(&std::fs::read(&manifest).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        crate::loader::validate_name(&entry.stored)?;
        if Path::new(&entry.original)
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
        {
            return Err("This recovery record has an invalid path.".into());
        }
        let parent = Path::new(&entry.original)
            .parent()
            .unwrap_or_else(|| Path::new(""));
        crate::loader::safe_folder(root, &parent.to_string_lossy())?;
        let stored = dir.join(&entry.stored);
        if !stored.is_file() {
            continue;
        }
        let original = root.join(&entry.original);
        if original.exists() {
            return Err(
                "A file with that name already exists. Move it before restoring the deleted file."
                    .into(),
            );
        }
        if let Some(parent) = original.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::rename(stored, &original).map_err(|e| e.to_string())?;
        std::fs::remove_file(manifest).map_err(|e| e.to_string())?;
        return Ok(entry.original);
    }
    Err("There are no deleted files to restore.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deletion_survives_restart_and_restore_never_overwrites_work() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("request.yml");
        std::fs::write(&path, "original").unwrap();
        remove(root.path(), &path).unwrap();
        assert!(!path.exists());
        std::fs::write(&path, "new work").unwrap();
        assert!(restore(root.path()).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new work");
        std::fs::remove_file(&path).unwrap();
        restore(root.path()).unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), "original");
    }
}
