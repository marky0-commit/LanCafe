---
title: Testing Strategy & Dev Safety
tags:
  - lancafe
  - testing
  - safety
  - verification
aliases:
  - Testing
  - Dev Safety
  - Verification
status: phase-2-production
updated: 2026-12-23
---

# Testing Strategy & Dev Safety

Back to [[LanCafe Vault Home]]. Verifies [[Billing & Session Engine]], [[Network Protocol & LAN Discovery]], [[Windows 10 & 11 Lockdown & Security]], and [[Database Schema]] silently inside the project workspace without ever interrupting the developer's active desktop session.

> [!danger] Non-Negotiable Dev-Session Safety & Workspace Rules
> 1. Automated builds, tests, and `--self-test` runs **NEVER** create a topmost full-screen lock overlay, install `WH_KEYBOARD_LL`, touch real `HKCU`/`HKLM` policies, install services/firewall rules, or call `TerminateProcess`/`ExitWindowsEx`.
> 2. All temp build files (`TEMP`, `TMP`, `CARGO_TARGET_DIR`) and test databases are strictly confined inside `<workspace>\.build_tmp\` and `<workspace>\target\`. Nothing is written to `%TEMP%`, `%APPDATA%`, `%LOCALAPPDATA%`, or `C:\ProgramData`.
> 3. After `lancafe.exe` passes verification, all temporary build caches, test databases, logs, and scratch files are deleted.

## `LockExecutionMode` & `RegistryBackend` Safety Guards

```rust
pub enum LockExecutionMode {
    Live,              // Production Client agent only
    SimulatedHeadless, // Records actions to in-memory SecurityJournal
}

pub trait RegistryBackend: Send + Sync {
    fn get_dword(&self, root: RegRoot, path: &str, name: &str) -> Option<u32>;
    fn set_dword(&self, root: RegRoot, path: &str, name: &str, val: u32) -> AppResult<()>;
    fn delete_value(&self, root: RegRoot, path: &str, name: &str) -> AppResult<()>;
    // ...
}
```

`SimulatedHeadless` + `InMemoryRegBackend` are **forced automatically** when:
- `cfg!(test)` is active
- `--self-test` CLI flag is passed
- Environment variable `LANCAFE_DEV_SAFE=1` is set

## Automated Verification Suites

1. **Billing & Feature Unit Tests:**
   - Default rate `360s` (`₱1 = 6 min`): `0s → ₱0`, `1s → ₱1`, `359s → ₱1`, `360s → ₱1`, `361s → ₱2`, `3600s → ₱10`, `3660s → ₱11`.
   - Custom rate, rate-snapshot isolation, `cancel_grace_seconds` (`30s`), `min_open_pesos`, Promo Bundles (`3H=₱25`, `5H=₱40`), Voucher batch generation & single-use atomic redemption, Member centavo deduction.
2. **Database, Transfer, Shift & Recovery Tests:**
   - SQLite WAL pragmas, all 12 tables, One-Click PC Transfer (`PC-01 → PC-02`), 10-second checkpoint + abrupt reopen brownout recovery (`paused` state with exact preserved counters), Shift Z-Reading reconciliation & CSV export inside workspace scratch folder.
3. **OS Detection, `NoDrives`, Keyboard Hook & Backup Tests:**
   - `classify_build(19045) → Win10`, `classify_build(22631 / 26100) → Win11`.
   - `compute_drive_mask(&['D', 'E']) == 24`, decode round-trip.
   - `evaluate_key_event()` verifying `Win+Z`, `Win+Tab`, `Ctrl+Win+D`, `Ctrl+Shift+Esc`, `Alt+Tab` locked vs active toggle, and `Ctrl+Shift+Alt+U` Admin chord.
   - `policy_backup.json` snapshot → apply → restore round-trip on `InMemoryRegBackend`.
4. **Encrypted Protocol & 5-Client Loopback Integration Test:**
   - **1 `LanServer` + 5 `SimulatedHeadless` `LanClient`s** on `127.0.0.1` ephemeral ports: UDP discovery, `Ed25519`/`X25519` TOFU handshake, `ChaCha20-Poly1305` frame round-trip, replay rejection, tamper rejection, Prepaid expiry journal (`SessionCleanupExecuted` + `ClipboardCleared`), Open Time `61m → ₱11`, Voucher lock-screen unlock, Member cross-PC balance persistence, Chat round-trip, and Wake-on-LAN packet format.
5. **Release Binary Self-Test & Dependency Audit:**
   - `lancafe.exe --self-test` verifies end-to-end loopback + billing + security under `SimulatedHeadless` and asserts own working-set RAM **`< 100 MB`** via `GetProcessMemoryInfo`.
   - `dumpbin /dependents lancafe.exe` confirms zero third-party runtime DLLs.

## Related Notes

- [[LanCafe Vault Home]]
- [[Tech Stack & System Architecture]]
- [[Windows 10 & 11 Lockdown & Security]]
- [[Billing & Session Engine]]
- [[Network Protocol & LAN Discovery]]
