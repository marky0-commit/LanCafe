pub mod backup;
pub mod cleanup;
pub mod kbd_hook;
pub mod os_detect;
pub mod policies;
pub mod watchdog;

use crate::error::AppResult;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockExecutionMode {
    Live,
    SimulatedHeadless,
}

impl LockExecutionMode {
    pub fn is_live(self) -> bool {
        matches!(self, Self::Live)
    }

    /// Forces SimulatedHeadless automatically during tests, `--self-test`, or when `LANCAFE_DEV_SAFE=1`.
    pub fn resolve(requested_self_test: bool) -> Self {
        if cfg!(test)
            || requested_self_test
            || std::env::var("LANCAFE_DEV_SAFE").ok().as_deref() == Some("1")
        {
            Self::SimulatedHeadless
        } else {
            Self::Live
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecurityAction {
    LockOverlayShown { reason: String },
    LockOverlayHidden,
    PoliciesApplied { hidden_drives_mask: u32 },
    PoliciesRestored,
    ExplorerShellRefreshed,
    HookInstalled,
    HookRemoved,
    SessionCleanupExecuted { close_launchers: bool },
    ClipboardCleared,
    PowerActionRequested { action: String },
}

#[derive(Debug, Clone, Default)]
pub struct SecurityJournal {
    events: Arc<Mutex<Vec<SecurityAction>>>,
}

impl SecurityJournal {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&self, action: SecurityAction) {
        let mut g = self.events.lock();
        g.push(action);
        if g.len() > 256 {
            let drain = g.len() - 256;
            g.drain(0..drain);
        }
    }

    pub fn snapshot(&self) -> Vec<SecurityAction> {
        self.events.lock().clone()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RegRoot {
    Hkcu,
    Hklm,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegValue {
    Dword(u32),
    String(String),
}

pub trait RegistryBackend: Send + Sync {
    fn get_value(&self, root: RegRoot, path: &str, name: &str) -> Option<RegValue>;
    fn set_value(&self, root: RegRoot, path: &str, name: &str, value: &RegValue) -> AppResult<()>;
    fn delete_value(&self, root: RegRoot, path: &str, name: &str) -> AppResult<()>;
}

/// Safe in-memory registry backend used in SimulatedHeadless, `--self-test`, and unit tests.
#[derive(Debug, Default, Clone)]
pub struct InMemoryRegBackend {
    store: Arc<Mutex<HashMap<(RegRoot, String, String), RegValue>>>,
}

impl InMemoryRegBackend {
    pub fn new() -> Self {
        Self::default()
    }
}

impl RegistryBackend for InMemoryRegBackend {
    fn get_value(&self, root: RegRoot, path: &str, name: &str) -> Option<RegValue> {
        self.store
            .lock()
            .get(&(root, path.to_ascii_lowercase(), name.to_ascii_lowercase()))
            .cloned()
    }

    fn set_value(&self, root: RegRoot, path: &str, name: &str, value: &RegValue) -> AppResult<()> {
        self.store.lock().insert(
            (root, path.to_ascii_lowercase(), name.to_ascii_lowercase()),
            value.clone(),
        );
        Ok(())
    }

    fn delete_value(&self, root: RegRoot, path: &str, name: &str) -> AppResult<()> {
        self.store
            .lock()
            .remove(&(root, path.to_ascii_lowercase(), name.to_ascii_lowercase()));
        Ok(())
    }
}

/// Production Windows Registry backend (never invoked in SimulatedHeadless).
pub struct WinRegBackend;

impl RegistryBackend for WinRegBackend {
    fn get_value(&self, root: RegRoot, path: &str, name: &str) -> Option<RegValue> {
        use winreg::enums::*;
        use winreg::RegKey;
        let hive = match root {
            RegRoot::Hkcu => RegKey::predef(HKEY_CURRENT_USER),
            RegRoot::Hklm => RegKey::predef(HKEY_LOCAL_MACHINE),
        };
        let key = hive.open_subkey_with_flags(path, KEY_READ).ok()?;
        if let Ok(d) = key.get_value::<u32, _>(name) {
            return Some(RegValue::Dword(d));
        }
        key.get_value::<String, _>(name).ok().map(RegValue::String)
    }

    fn set_value(&self, root: RegRoot, path: &str, name: &str, value: &RegValue) -> AppResult<()> {
        use winreg::enums::*;
        use winreg::RegKey;
        let hive = match root {
            RegRoot::Hkcu => RegKey::predef(HKEY_CURRENT_USER),
            RegRoot::Hklm => RegKey::predef(HKEY_LOCAL_MACHINE),
        };
        let (key, _) = hive.create_subkey(path)?;
        match value {
            RegValue::Dword(d) => key.set_value(name, d)?,
            RegValue::String(s) => key.set_value(name, s)?,
        }
        Ok(())
    }

    fn delete_value(&self, root: RegRoot, path: &str, name: &str) -> AppResult<()> {
        use winreg::enums::*;
        use winreg::RegKey;
        let hive = match root {
            RegRoot::Hkcu => RegKey::predef(HKEY_CURRENT_USER),
            RegRoot::Hklm => RegKey::predef(HKEY_LOCAL_MACHINE),
        };
        if let Ok(key) = hive.open_subkey_with_flags(path, KEY_SET_VALUE) {
            let _ = key.delete_value(name);
        }
        Ok(())
    }
}
