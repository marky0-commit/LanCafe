# LanCafe Project Rules (Always Enforced)

These rules apply automatically to **every prompt and task** in the LanCafe workspace.

## 1. Never Break Working Features (Strict Regression Protection)
- **Touch only what is requested.** Do not refactor, rewrite, or alter working backend, billing, networking, lockdown, installer, or UI behavior outside the exact scope of the user's request.
- Every existing working feature (single-file `LanCafe-Setup.exe` extraction, dedicated `LanCafeServer.exe` & sub-1 MB `LanCafeClient.exe`, NTFS `data\` ACL self-heal, Maintenance Mode multi-hive lift, Client Hub, Desktop Widget, Custom Promo Codes, offline monotonic timing, Live Screen View, LAN Auto-Updater, and single-instance locks) **must remain 100% functional** after every change.
- Always run the full automated test suite (`cargo test --offline`) and `--self-test` on all built binaries to verify zero regressions before finishing.

## 2. Never Guess — Audit First & Ask When Unsure
- Always read the actual codebase before diagnosing a bug or proposing a feature.
- Whenever requirements, edge cases, or UX choices are ambiguous, **stop and ask clarifying questions** (with clear recommended defaults) instead of guessing.
- When the user asks to **plan only / do not code yet**, make zero changes to application source code (`.rs`, `Cargo.toml`, `build.rs`, binaries) until the user explicitly confirms (`"GO"`).

## 3. Keep the `docs/` Obsidian Markdown Vault Updated
- Keep all 9 notes inside `docs/` accurate and aligned with every design decision, fix, and feature release.
- Preserve all Obsidian `[[wikilinks]]` (verify `BROKEN_LINKS=0` after doc edits) and escape table pipes (`\|`).

## 4. Strict Workspace Containment & Dev-Session Safety
- Keep all temporary build caches, scratch databases, and test outputs strictly inside this workspace folder (`TEMP`, `TMP`, `CARGO_TARGET_DIR` inside `<workspace>\.build_tmp` and `<workspace>\target`).
- Never write to real `C:\Program Files`, `C:\ProgramData`, `%TEMP%`, `%APPDATA%`, or rename the developer's Windows PC during automated tests.
- Always run automated tests silently in the background with `LANCAFE_DEV_SAFE=1` and `__COMPAT_LAYER=RunAsInvoker` — never trigger the full-screen lock overlay or `WH_KEYBOARD_LL` on the active dev desktop.
- Delete all temporary directories (`target/`, `.build_tmp/`, `data/`, stray `.log`/`.tmp`) before completing any build/release turn.

## 5. Quality & Performance Gates
- Maintain `< 100 MB` RAM, `< 1%` idle CPU, and `0.00% GPU` on `LanCafeClient.exe`.
- Compile with `0` errors and `0` warnings across all feature targets (`LanCafeClient`, `LanCafeServer`, `LanCafe-Setup`), and verify embedded `requireAdministrator` UAC manifests and `--self-test` before committing, pushing, or publishing releases.
