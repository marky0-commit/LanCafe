# LanCafe Project Rules (Always Enforced)

These rules apply automatically to **every prompt and task** in the LanCafe workspace.

## 1. Never Break Working Features (Strict Regression Protection)
- **Touch only what is requested.** Do not refactor, rewrite, or alter working backend, billing, networking, lockdown, installer, or UI behavior outside the exact scope of the user's request.
- Every existing working feature (single-file `LanCafe-Setup.exe` extraction, dedicated `LanCafeServer.exe` & sub-1 MB `LanCafeClient.exe`, NTFS `data\` ACL self-heal, Maintenance Mode multi-hive lift, Client Hub, Desktop Widget, Custom Promo Codes, offline monotonic timing, Live Screen View, LAN Auto-Updater, and single-instance locks) **must remain 100% functional** after every change.
- Always run the full automated test suite (`cargo test --offline`) and `--self-test` on all built binaries to verify zero regressions before finishing.

## 2. Backward Compatibility & Seamless Updates from Previous Versions
- **Every new version must update cleanly over previous versions** without requiring uninstalls, manual file deletion, or database resets:
  - **Wire Protocol Compatibility:** Preserve `PROTO_VERSION = 2` and **only append** new `WireMessage` variants strictly at the end of the enum (never reorder, rename, or remove existing variants/fields) so a newly updated Server can still connect to and push 1-click LAN updates to older Clients.
  - **1-Click LAN Auto-Updater Compatibility:** Keep `LanCafeServer.exe` → `LanCafeClient.exe` LAN push updates working seamlessly across versions (including SHA-256 + Ed25519 + PE x64 validation, active-session queueing, clean mutex/tray release, and immediate Server state reconciliation on reconnect).
  - **Installer In-Place Upgrades:** `LanCafe-Setup.exe` must detect previous installations (both legacy `lancafe.exe` and dedicated `v1.5.x+` installs), update binaries/services/shortcuts cleanly, and preserve 100% of `<InstallDir>\data\` (`lancafe.db`, `config.json`, `keys\`, `exports\`).
  - **Additive SQLite & Config Migrations:** All database schema changes must be idempotent (`CREATE TABLE IF NOT EXISTS`, guarded `ALTER TABLE`, `schema_migrations`), and all new `AppConfig` / JSON fields must use `#[serde(default)]` so older `config.json` files always load cleanly.

## 3. Never Guess — Always Audit, Ask First & Wait for `"GO"`
- **Always audit the actual codebase first** before diagnosing any bug or proposing any change.
- **Default to Plan & Ask First on every feature or bug-fix request (even if the user does not explicitly say "don't code yet"):**
  - Make **zero changes** to application source code (`.rs`, `Cargo.toml`, `build.rs`, binaries) until the user explicitly confirms (`"GO"`).
  - Present the audited root cause / proposed plan, list any assumptions, edge cases, or UX choices, and ask **one concise batch of clarifying questions** (with clear recommended defaults) instead of guessing.
  - Only skip straight to editing if the user explicitly says `"GO"` or gives an unambiguous one-off instruction (like updating a markdown file).
- **Never commit, push, bump versions, or publish a GitHub Release** unless the user explicitly asks or confirms `"GO"` for that release.

## 4. Keep the `docs/` Obsidian Markdown Vault Updated
- Keep all 9 notes inside `docs/` accurate and aligned with every design decision, fix, and feature release.
- Preserve all Obsidian `[[wikilinks]]` (verify `BROKEN_LINKS=0` after doc edits) and escape table pipes (`\|`).

## 5. Strict Workspace Containment & Dev-Session Safety
- Keep all temporary build caches, scratch databases, and test outputs strictly inside this workspace folder (`TEMP`, `TMP`, `CARGO_TARGET_DIR` inside `<workspace>\.build_tmp` and `<workspace>\target`).
- Never write to real `C:\Program Files`, `C:\ProgramData`, `%TEMP%`, `%APPDATA%`, or rename the developer's Windows PC during automated tests.
- Always run automated tests silently in the background with `LANCAFE_DEV_SAFE=1` and `__COMPAT_LAYER=RunAsInvoker` — never trigger the full-screen lock overlay or `WH_KEYBOARD_LL` on the active dev desktop.
- Delete all temporary directories (`target/`, `.build_tmp/`, `data/`, stray `.log`/`.tmp`) before completing any build/release turn.

## 6. Quality & Performance Gates
- Maintain `< 100 MB` RAM, `< 1%` idle CPU, and `0.00% GPU` on `LanCafeClient.exe`.
- Compile with `0` errors and `0` warnings across all feature targets (`LanCafeClient`, `LanCafeServer`, `LanCafe-Setup`), and verify embedded `requireAdministrator` UAC manifests and `--self-test` before committing, pushing, or publishing releases.
