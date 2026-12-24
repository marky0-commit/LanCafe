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

/// Safe multi-hive in-memory registry backend used in SimulatedHeadless, `--self-test`, and unit tests.
/// Mirrors `WinRegBackend`'s `SYSTEM` vs `HKEY_USERS\S-1-5-21-*` behavior when user SIDs are configured.
#[derive(Debug, Default, Clone)]
pub struct InMemoryRegBackend {
    store: Arc<Mutex<HashMap<(RegRoot, String, String), RegValue>>>,
    user_hives: Arc<Mutex<HashMap<(String, String, String), RegValue>>>,
    known_user_sids: Arc<Mutex<Vec<String>>>,
    active_hkcu_sid: Arc<Mutex<String>>,
}

impl InMemoryRegBackend {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub fn with_user_sids(sids: &[&str], active_sid: &str) -> Self {
        Self {
            store: Arc::new(Mutex::new(HashMap::new())),
            user_hives: Arc::new(Mutex::new(HashMap::new())),
            known_user_sids: Arc::new(Mutex::new(sids.iter().map(|s| s.to_string()).collect())),
            active_hkcu_sid: Arc::new(Mutex::new(active_sid.to_string())),
        }
    }

    #[cfg(test)]
    pub fn set_active_hkcu_sid(&self, sid: &str) {
        *self.active_hkcu_sid.lock() = sid.to_string();
    }

    #[cfg(test)]
    pub fn get_user_hive_value(&self, sid: &str, path: &str, name: &str) -> Option<RegValue> {
        self.user_hives
            .lock()
            .get(&(
                sid.to_ascii_uppercase(),
                path.to_ascii_lowercase(),
                name.to_ascii_lowercase(),
            ))
            .cloned()
    }

    #[cfg(test)]
    pub fn set_user_hive_value(&self, sid: &str, path: &str, name: &str, value: &RegValue) {
        self.user_hives.lock().insert(
            (
                sid.to_ascii_uppercase(),
                path.to_ascii_lowercase(),
                name.to_ascii_lowercase(),
            ),
            value.clone(),
        );
    }
}

impl RegistryBackend for InMemoryRegBackend {
    fn get_value(&self, root: RegRoot, path: &str, name: &str) -> Option<RegValue> {
        if root == RegRoot::Hkcu {
            let sids = self.known_user_sids.lock();
            if !sids.is_empty() {
                let uh = self.user_hives.lock();
                for sid in sids.iter() {
                    if let Some(v) = uh.get(&(
                        sid.to_ascii_uppercase(),
                        path.to_ascii_lowercase(),
                        name.to_ascii_lowercase(),
                    )) {
                        return Some(v.clone());
                    }
                }
                let active = self.active_hkcu_sid.lock().to_ascii_uppercase();
                return uh
                    .get(&(active, path.to_ascii_lowercase(), name.to_ascii_lowercase()))
                    .cloned();
            }
        }
        self.store
            .lock()
            .get(&(root, path.to_ascii_lowercase(), name.to_ascii_lowercase()))
            .cloned()
    }

    fn set_value(&self, root: RegRoot, path: &str, name: &str, value: &RegValue) -> AppResult<()> {
        if root == RegRoot::Hkcu {
            let sids = self.known_user_sids.lock().clone();
            if !sids.is_empty() {
                let active = self.active_hkcu_sid.lock().to_ascii_uppercase();
                let mut uh = self.user_hives.lock();
                uh.insert(
                    (active, path.to_ascii_lowercase(), name.to_ascii_lowercase()),
                    value.clone(),
                );
                for sid in sids {
                    uh.insert(
                        (
                            sid.to_ascii_uppercase(),
                            path.to_ascii_lowercase(),
                            name.to_ascii_lowercase(),
                        ),
                        value.clone(),
                    );
                }
            }
        }
        self.store.lock().insert(
            (root, path.to_ascii_lowercase(), name.to_ascii_lowercase()),
            value.clone(),
        );
        Ok(())
    }

    fn delete_value(&self, root: RegRoot, path: &str, name: &str) -> AppResult<()> {
        if root == RegRoot::Hkcu {
            let sids = self.known_user_sids.lock().clone();
            if !sids.is_empty() {
                let active = self.active_hkcu_sid.lock().to_ascii_uppercase();
                let mut uh = self.user_hives.lock();
                uh.remove(&(active, path.to_ascii_lowercase(), name.to_ascii_lowercase()));
                uh.remove(&(
                    ".DEFAULT".to_string(),
                    path.to_ascii_lowercase(),
                    name.to_ascii_lowercase(),
                ));
                for sid in sids {
                    uh.remove(&(
                        sid.to_ascii_uppercase(),
                        path.to_ascii_lowercase(),
                        name.to_ascii_lowercase(),
                    ));
                }
            }
        }
        self.store
            .lock()
            .remove(&(root, path.to_ascii_lowercase(), name.to_ascii_lowercase()));
        Ok(())
    }
}

/// Enumerates all active/loaded interactive user SIDs under `HKEY_USERS` so a `SYSTEM`-token
/// Client agent (`HKCU == S-1-5-18`) always clears and updates the logged-in desktop user's hive!
pub fn enumerate_interactive_user_sids() -> Vec<String> {
    let mut sids: Vec<String> = Vec::new();
    let mut push_unique = |sid: String| {
        if sid.is_empty() {
            return;
        }
        if !sids.iter().any(|existing| existing.eq_ignore_ascii_case(&sid)) {
            sids.push(sid);
        }
    };

    // 1. Active console session user SID via WTSQueryUserToken -> TokenUser
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
        use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
        use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_USER};
        use windows_sys::Win32::System::RemoteDesktop::{
            WTSGetActiveConsoleSessionId, WTSQueryUserToken,
        };

        let session_id = WTSGetActiveConsoleSessionId();
        if session_id != u32::MAX {
            let mut user_tok: windows_sys::Win32::Foundation::HANDLE = std::ptr::null_mut();
            if WTSQueryUserToken(session_id, &mut user_tok) != 0 {
                let mut needed: u32 = 0;
                let _ = GetTokenInformation(user_tok, TokenUser, std::ptr::null_mut(), 0, &mut needed);
                if needed > 0 {
                    let mut buf = vec![0u8; needed as usize];
                    if GetTokenInformation(
                        user_tok,
                        TokenUser,
                        buf.as_mut_ptr() as *mut _,
                        needed,
                        &mut needed,
                    ) != 0
                    {
                        let tu = &*(buf.as_ptr() as *const TOKEN_USER);
                        let mut str_ptr: *mut u16 = std::ptr::null_mut();
                        if ConvertSidToStringSidW(tu.User.Sid, &mut str_ptr) != 0 && !str_ptr.is_null() {
                            let mut len = 0usize;
                            while *str_ptr.add(len) != 0 {
                                len += 1;
                            }
                            let sid_str = String::from_utf16_lossy(std::slice::from_raw_parts(str_ptr, len));
                            let _ = LocalFree(str_ptr as _);
                            if !sid_str.ends_with("_Classes") {
                                push_unique(sid_str);
                            }
                        }
                    }
                }
                let _ = CloseHandle(user_tok);
            }
        }
    }

    // 2. All loaded interactive user hives in HKEY_USERS (S-1-5-21-*, excluding *_Classes)
    use winreg::enums::HKEY_USERS;
    use winreg::RegKey;
    let hku = RegKey::predef(HKEY_USERS);
    for key_name in hku.enum_keys().flatten() {
        if key_name.starts_with("S-1-5-21-") && !key_name.ends_with("_Classes") {
            push_unique(key_name);
        }
    }

    sids
}

/// Production Windows Registry backend (never invoked in SimulatedHeadless).
/// Targets `HKLM` (64-bit & 32-bit views), `HKCU`, `.DEFAULT` (on delete), and **every loaded
/// interactive user SID under `HKEY_USERS\S-1-5-21-*`** so `SYSTEM`-context Maintenance Mode
/// lifts restrictions immediately for the logged-in desktop user.
pub struct WinRegBackend;

impl WinRegBackend {
    fn read_key_value(key: &winreg::RegKey, name: &str) -> Option<RegValue> {
        if let Ok(d) = key.get_value::<u32, _>(name) {
            return Some(RegValue::Dword(d));
        }
        key.get_value::<String, _>(name).ok().map(RegValue::String)
    }

    fn write_key_value(key: &winreg::RegKey, name: &str, value: &RegValue) -> AppResult<()> {
        match value {
            RegValue::Dword(d) => key.set_value(name, d)?,
            RegValue::String(s) => key.set_value(name, s)?,
        }
        Ok(())
    }
}

impl RegistryBackend for WinRegBackend {
    fn get_value(&self, root: RegRoot, path: &str, name: &str) -> Option<RegValue> {
        use winreg::enums::*;
        use winreg::RegKey;
        match root {
            RegRoot::Hkcu => {
                let hku = RegKey::predef(HKEY_USERS);
                for sid in enumerate_interactive_user_sids() {
                    let full = format!(r"{sid}\{path}");
                    if let Ok(k) = hku.open_subkey_with_flags(&full, KEY_READ) {
                        if let Some(v) = Self::read_key_value(&k, name) {
                            return Some(v);
                        }
                    }
                }
                let hkcu = RegKey::predef(HKEY_CURRENT_USER);
                let key = hkcu.open_subkey_with_flags(path, KEY_READ).ok()?;
                Self::read_key_value(&key, name)
            }
            RegRoot::Hklm => {
                let key = RegKey::predef(HKEY_LOCAL_MACHINE)
                    .open_subkey_with_flags(path, KEY_READ | KEY_WOW64_64KEY)
                    .ok()?;
                Self::read_key_value(&key, name)
            }
        }
    }

    fn set_value(&self, root: RegRoot, path: &str, name: &str, value: &RegValue) -> AppResult<()> {
        use winreg::enums::*;
        use winreg::RegKey;
        match root {
            RegRoot::Hkcu => {
                let mut wrote_any = false;
                let mut last_err = None;
                let hku = RegKey::predef(HKEY_USERS);
                for sid in enumerate_interactive_user_sids() {
                    let full = format!(r"{sid}\{path}");
                    match hku.create_subkey(&full) {
                        Ok((k, _)) => {
                            if Self::write_key_value(&k, name, value).is_ok() {
                                wrote_any = true;
                            }
                        }
                        Err(e) => last_err = Some(e),
                    }
                }
                match RegKey::predef(HKEY_CURRENT_USER).create_subkey(path) {
                    Ok((k, _)) => {
                        Self::write_key_value(&k, name, value)?;
                        Ok(())
                    }
                    Err(e) => {
                        if wrote_any {
                            Ok(())
                        } else {
                            Err(last_err.unwrap_or(e).into())
                        }
                    }
                }
            }
            RegRoot::Hklm => {
                let (key, _) = RegKey::predef(HKEY_LOCAL_MACHINE)
                    .create_subkey_with_flags(path, KEY_SET_VALUE | KEY_CREATE_SUB_KEY | KEY_WOW64_64KEY)?;
                Self::write_key_value(&key, name, value)
            }
        }
    }

    fn delete_value(&self, root: RegRoot, path: &str, name: &str) -> AppResult<()> {
        use winreg::enums::*;
        use winreg::RegKey;
        match root {
            RegRoot::Hkcu => {
                if let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(path, KEY_SET_VALUE) {
                    let _ = key.delete_value(name);
                }
                let hku = RegKey::predef(HKEY_USERS);
                let def_path = format!(r".DEFAULT\{path}");
                if let Ok(key) = hku.open_subkey_with_flags(&def_path, KEY_SET_VALUE) {
                    let _ = key.delete_value(name);
                }
                for sid in enumerate_interactive_user_sids() {
                    let full = format!(r"{sid}\{path}");
                    if let Ok(key) = hku.open_subkey_with_flags(&full, KEY_SET_VALUE) {
                        let _ = key.delete_value(name);
                    }
                }
                Ok(())
            }
            RegRoot::Hklm => {
                let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
                for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
                    if let Ok(key) = hklm.open_subkey_with_flags(path, KEY_SET_VALUE | view) {
                        let _ = key.delete_value(name);
                    }
                }
                Ok(())
            }
        }
    }
}
