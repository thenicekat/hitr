//! Access mode and expiry are independent. Only unbounded grants go to disk.
use super::{allowed_envs_path, Access};
use crate::model::McpMode;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path, sync::Arc, time::Duration};
use tokio::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Grant {
    pub mode: McpMode,
    pub deadline: Option<Instant>,
}

pub(super) type Grants = BTreeMap<String, Grant>;

#[derive(Clone, Serialize)]
pub(crate) struct GrantInfo {
    pub mode: McpMode,
    seconds_left: Option<u64>,
}

pub(super) fn load(file: &Path) -> Result<Grants, String> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Modes(BTreeMap<String, McpMode>),
        // v0.3.7 stored only permanently allowed paths. These never prompted.
        Legacy(Vec<String>),
    }
    let data = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Grants::new()),
        Err(err) => return Err(err.to_string()),
    };
    let modes = match serde_json::from_slice(&data).map_err(|err| err.to_string())? {
        Saved::Modes(modes) => modes,
        Saved::Legacy(paths) => paths
            .into_iter()
            .map(|path| (path, McpMode::FullyApproved))
            .collect(),
    };
    Ok(modes
        .into_iter()
        .map(|(path, mode)| {
            (
                path,
                Grant {
                    mode,
                    deadline: None,
                },
            )
        })
        .collect())
}

impl Access {
    pub(crate) fn allowed_envs(&self) -> Result<BTreeMap<String, GrantInfo>, String> {
        let grants = self.grants.lock().unwrap();
        let now = Instant::now();
        Ok(grants
            .as_ref()
            .map_err(Clone::clone)?
            .iter()
            .filter_map(|(path, grant)| {
                let seconds_left = match grant.deadline {
                    Some(end) if end <= now => return None,
                    Some(end) => Some((end - now).as_millis().div_ceil(1000) as u64),
                    None => None,
                };
                Some((
                    path.clone(),
                    GrantInfo {
                        mode: grant.mode,
                        seconds_left,
                    },
                ))
            })
            .collect())
    }

    pub(crate) fn set_env_access(
        self: &Arc<Self>,
        path: String,
        mode: Option<McpMode>,
        minutes: Option<u64>,
    ) -> Result<(), String> {
        let file = allowed_envs_path().map_err(|e| e.to_string())?;
        self.update_grant(&file, path, mode, minutes)
    }

    fn update_grant(
        self: &Arc<Self>,
        file: &Path,
        path: String,
        mode: Option<McpMode>,
        minutes: Option<u64>,
    ) -> Result<(), String> {
        if path.is_empty() || minutes.is_some_and(|m| mode.is_none() || !(1..=1440).contains(&m)) {
            return Err("Choose an environment and a valid expiry.".into());
        }
        let deadline = minutes.map(|m| Instant::now() + Duration::from_secs(m * 60));
        let mut stored = self.grants.lock().unwrap();
        let current = stored.as_mut().map_err(|error| error.clone())?;
        let mut next = current.clone();
        let previous = next.remove(&path);
        if let Some(mode) = mode {
            next.insert(path.clone(), Grant { mode, deadline });
        }
        // Replacing a persistent grant with a timer must also remove it from
        // disk. Otherwise a restart would silently restore permanent access.
        if previous.is_some_and(|g| g.deadline.is_none()) || (mode.is_some() && deadline.is_none())
        {
            let persistent: BTreeMap<_, _> = next
                .iter()
                .filter(|(_, g)| g.deadline.is_none())
                .map(|(key, g)| (key, g.mode))
                .collect();
            crate::loader::atomic_write(
                file,
                &serde_json::to_vec(&persistent).map_err(|e| e.to_string())?,
            )?;
        }
        *current = next;
        self.revoke();
        if let Some(end) = deadline {
            let access = Arc::downgrade(self);
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep_until(end).await;
                if let Some(access) = access.upgrade() {
                    access.expire(&path, end);
                }
            });
        }
        Ok(())
    }

    fn expire(&self, path: &str, end: Instant) {
        if let Ok(grants) = self.grants.lock().unwrap().as_mut() {
            if grants.get(path).and_then(|grant| grant.deadline) == Some(end) {
                grants.remove(path);
                self.revoke();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use McpMode::{ApprovalRequired, FullyApproved};

    #[tokio::test(start_paused = true)]
    async fn legacy_grants_keep_access_and_timers_never_restore_older_modes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("grants.json");
        std::fs::write(&file, br#"["a","b"]"#).unwrap();
        let access = Arc::new(Access::new(true));
        *access.grants.lock().unwrap() = Ok(load(&file).unwrap());
        assert_eq!(access.allowed_envs().unwrap()["a"].mode, FullyApproved);
        let revoked = access.revoked.subscribe();
        access
            .update_grant(&file, "a".into(), Some(ApprovalRequired), None)
            .unwrap();
        assert!(revoked.has_changed().unwrap());
        assert_eq!(load(&file).unwrap()["a"].mode, ApprovalRequired);
        access
            .update_grant(&file, "a".into(), Some(FullyApproved), Some(5))
            .unwrap();
        assert!(!load(&file).unwrap().contains_key("a"));
        assert_eq!(load(&file).unwrap()["b"].mode, FullyApproved);
        let grants = access.allowed_envs().unwrap();
        assert_eq!(grants["a"].mode, FullyApproved);
        assert_eq!(grants["a"].seconds_left, Some(300));
        let old_end = Instant::now() + Duration::from_secs(300);
        access
            .update_grant(&file, "a".into(), Some(ApprovalRequired), Some(10))
            .unwrap();
        tokio::time::advance(Duration::from_secs(300)).await;
        access.expire("a", old_end);
        assert_eq!(access.allowed_envs().unwrap()["a"].mode, ApprovalRequired);
        tokio::time::advance(Duration::from_secs(300)).await;
        assert!(!access.allowed_envs().unwrap().contains_key("a"));
        access.update_grant(&file, "b".into(), None, None).unwrap();
        assert!(load(&file).unwrap().is_empty());
        assert!(access.allowed_envs().unwrap().is_empty());
    }

    #[test]
    fn invalid_modes_and_failed_saves_never_elevate_access() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("grants.json");
        std::fs::write(&file, br#"{"a":"unknown"}"#).unwrap();
        assert!(load(&file).is_err());
        let access = Arc::new(Access::new(true));
        assert!(access
            .update_grant(dir.path(), "a".into(), Some(FullyApproved), None)
            .is_err());
        assert!(access
            .update_grant(&file, "a".into(), Some(FullyApproved), Some(0))
            .is_err());
        assert!(access.allowed_envs().unwrap().is_empty());
    }
}
