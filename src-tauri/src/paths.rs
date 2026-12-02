//! Resolve collection, configuration, and notebook locations.

use directories::BaseDirs;
use std::path::PathBuf;

pub(crate) fn default_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("HITR_DATA_DIR") {
        return PathBuf::from(dir).join("collections/default");
    }
    if let Some(bd) = BaseDirs::new() {
        let legacy = bd.home_dir().join("collections/default");
        return if legacy.is_dir() {
            legacy
        } else {
            bd.data_local_dir().join("hitr/collections/default")
        };
    }
    PathBuf::from(".")
}

pub(crate) fn config_path() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("HITR_DATA_DIR") {
        return Some(PathBuf::from(dir).join("config.json"));
    }
    let bd = BaseDirs::new()?;
    Some(bd.config_dir().join("hitr").join("config.json"))
}

pub(crate) fn notes_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("HITR_DATA_DIR") {
        return Ok(PathBuf::from(dir));
    }
    let dirs = BaseDirs::new().ok_or("Cannot find the application data directory")?;
    Ok(dirs.data_local_dir().join("hitr"))
}
