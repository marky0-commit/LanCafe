use crate::config::atomic_write;
use crate::error::{AppError, AppResult};
use crate::security::{RegRoot, RegValue, RegistryBackend};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedRegEntry {
    pub root: RegRoot,
    pub path: String,
    pub name: String,
    pub prior_value: Option<RegValue>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PolicyBackupSnapshot {
    pub entries: Vec<SavedRegEntry>,
}

impl PolicyBackupSnapshot {
    pub fn load(path: &Path) -> Option<Self> {
        let txt = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&txt).ok()
    }

    pub fn save(&self, path: &Path) -> AppResult<()> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| AppError::Policy(format!("Serialize policy backup: {e}")))?;
        atomic_write(path, json.as_bytes())
    }

    pub fn capture_if_missing(
        &mut self,
        backend: &dyn RegistryBackend,
        root: RegRoot,
        path: &str,
        name: &str,
    ) {
        let exists = self
            .entries
            .iter()
            .any(|e| e.root == root && e.path.eq_ignore_ascii_case(path) && e.name.eq_ignore_ascii_case(name));
        if !exists {
            self.entries.push(SavedRegEntry {
                root,
                path: path.to_string(),
                name: name.to_string(),
                prior_value: backend.get_value(root, path, name),
            });
        }
    }

    #[allow(dead_code)]
    pub fn restore_all(&self, backend: &dyn RegistryBackend) -> AppResult<()> {
        for entry in &self.entries {
            match &entry.prior_value {
                Some(val) => backend.set_value(entry.root, &entry.path, &entry.name, val)?,
                None => backend.delete_value(entry.root, &entry.path, &entry.name)?,
            }
        }
        Ok(())
    }
}
