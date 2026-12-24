---
title: UI & UX Specification
tags:
  - lancafe
  - ui
  - ux
  - themes
  - accessibility
aliases:
  - UI & UX
  - Interface
  - Server Console
status: phase-2-v1.8.0-beta
updated: 2026-12-24
---

# UI & UX Specification

Back to [[LanCafe Vault Home]]. Renders state from [[Billing & Session Engine]] and [[Database Schema]] using `eframe 0.30` (`Glow` primary / `Wgpu` fallback) for Server and pure Win32 GDI (`0.00% GPU`) for Client.

## Self-Extracting Windows Installer (`LanCafe-Setup.exe`)

Dedicated 3-step Windows Installer (`840×580`, separate from the installed apps — never tries to guess whether to run the Server or Client):
1. **Existing Installation Screen (Auto-Detected):** Displays installed version, current role, install directory, and a legacy migration notice when upgrading from `v1.3.0`/`v1.4.x` (`lancafe.exe`), with 1-click **`Update to v1.5.1 (Keep Config & Data)`** / **`Repair`**, **`Change Role / Reconfigure`**, and **`Uninstall...`**.
2. **Select Role & Configure Path:** Editable install folder (`C:\Program Files\LanCafe` default), UAC elevation status badge, required Admin password (`≥ 6` chars, no hardcoded default), Server rate OR Client label/discovery/drive checkboxes (`C:`–`G:`).
3. **Extract & Launch:** Silently extracts dedicated **`LanCafeServer.exe`** (+ `updates\LanCafeClient.exe`) OR sub-1 MB **`LanCafeClient.exe`**, applies 3-step NTFS ACL hardening on `data\`, registers Firewall rules, auto-start / `LanCafeClientSvc`, Add/Remove Programs (`LanCafe-Setup.exe --uninstall`), and role-based shortcuts, then launches the installed app as a clean separate process.

## Server Frontend: Responsive, Overlap-Free & Tooltips Everywhere

- **Partitioned Zero-Overlap Flex Header (8 Tabs):**
  - Left group: `LanCafe` brand mark + **`Stations`**, **`Members`**, **`Vouchers`**, **`Rates & Promos`**, **`Apps`**, **`Shift`**, **`Reports`**, and **`Settings`** inside a horizontally scrollable flex partition (`ScrollBarVisibility::VisibleWhenNeeded`, `TextWrapMode::Extend`, `8px` spacing).
  - Right group: **Theme selector dropdown** (`Slate Dark` / `Clean Light` / `High-Contrast`), and an atomic painted **Digital Clock** synced across Clients (replaced fragile `A- / 100% / A+` viewport zoom with a clean **`Interface Text Size`** selector in **Settings → General & Billing**).
  - On wide viewports (`≥ 1160px` effective width), both groups sit in strictly disjoint non-overlapping child rects; on narrowed windows or high zoom (`125%–175%`), the 8 navigation tabs wrap cleanly onto a second row below the brand and controls.
- **Native Windows Typography & High-Contrast Selection:** Loads `Segoe UI`, `Segoe UI Symbol`, and `Consolas` from `%WINDIR%\Fonts` so `₱` (`U+20B1`) and standard symbols render cleanly with zero missing-glyph boxes, and uses crisp white-on-blue (or black-on-cyan in High-Contrast) selected tab text.
- **Hover Tooltips Everywhere:** Snappy `0.12s` tooltips on every button, tab, toggle, preset, card, theme switch, font scaler, and setting across both **Server** (`egui .on_hover_text(...)`) and **Client** (native Win32 `TOOLTIPS_CLASSW`).
- **Structured `32px` Action Toolbar:** Framed header bar above the station workspace with `1px` vertical dividers separating: (1) Selected PC actions (`Maint`, `Clean Apps`, `WoL`, `Reboot`, `Shutdown` — fixed positions), (2) `Shutdown All Idle`, (3) Segmented View Switcher (`Cards` | `Table` | `Live Screens`), and (4) Status Filter + `Search PC...`.
- **Balanced Station Cards (`144px` height):** Top `4px` status strip, Header row (station name + tinted status badge pill + `MSG N` pill), prominent centered `22pt` monospace timer + `4px` progress bar, `1px` footer divider, and Footer row (user/charge + clickable **`[Live]`** mini-button).
- **On-Demand Live Client Screen View:**
  - **All Stations Live Grid (`Live Screens`):** Fluid `16:9` monitor cards showing `~480×270` JPEG thumbnails at `1.5 FPS` for all connected Clients with station name, status pill, and user/timer.
  - **Single Station Focus Modal (`[Live]` button or click thumbnail):** Centered responsive `16:9` dark viewport streaming `~1280×720` JPEG at `4.5 FPS` with quick `[Pause / Resume]`, `[Maint]`, and `[Close Live View]` (`Esc`). Stops streaming immediately on close or tab switch.
- **Left Control Panel Rhythm (`304px` default width):** Uniform `10px` gaps between framed section cards (`Station Info` + `Live Screen View`, `Tariff & Session Mode`, `Quick Time (1-Click)` segmented toggle + exact pixel-aligned `2×3` preset grid + custom row, and `Session Actions`), with uniform **`34px` button heights**.
- **Consistent Tab Alignment:** `Members`, `Vouchers`, `Rates & Promos`, `Apps`, `Shift`, `Reports`, and `Settings` use uniform framed form cards (`12px` inner margin, `32px` control heights) and structured `min_col_width` data tables.
- **Shift, Reports & Settings:** Separate `Shift` (open/close shift + responsive Z-Reading metric cards) and `Reports` (revenue header + CSV export + full-height ledger table) tabs, plus granular live-synced ON/OFF toggles in `Settings` for **Block Task Manager**, **Block Control Panel & Windows Settings**, **Block Registry Editor & Command Prompt / PowerShell / Terminal**, and **Hide Game Drives** (`C:`–`G:`).
- **Viewport Flex Stack:** Top Ribbon → Bottom Status Bar → Resizable Event Log/Chat (`≤ 28%` viewport height, dynamic chat scroll) → Center Workspace (`flex: 1; min-height: 0`).

## Client Overlay: Minimal Fixed-Position Timer Pill & Polished Lock Screen

1. **Minimal Fixed-Position Timer Pill (`158 × 32 px`, `0.00% GPU`):**
   - Pinned at top-right (`screen_w - 170, 10`), **non-draggable** (`WM_NCHITTEST → HTCLIENT` only).
   - Displays **only** accent bar + remaining time / Open-Time `₱` (`00:54:12` or `01:02 • ₱11`) + compact **`[≡]`** menu button + **`[–]`** hide button.
   - **Hide / Unhide + System Tray (`Shell_NotifyIconW`):** Clicking `[–]` hides the pill to the System Tray (embedded LanCafe icon, **no Exit option!**) and shows a first-time hint toast (`"Timer hidden — click LanCafe tray icon or press Ctrl+Alt+T to show"`). Restore via left-click/double-click on tray icon, right-click → **`Show Timer`**, fullscreen-safe **`Ctrl+Alt+T`** (`RegisterHotKey`), or automatic reappear below **`5:00`** remaining.
   - **Polished Popups:** Dark-styled Allowed Apps launcher card (lists apps from Server `app_catalog` with category badges & 1-click launch) and compact Quick Chat card.
2. **Polished Dark Lock Screen:**
   - Dark-themed Win32 `EDIT` inputs (`WM_CTLCOLOREDIT` `#1C2532` fill / `#EEF2F7` text), `EM_SETCUEBANNER` placeholders, **`Enter`-key submit**, Server-synced clock in top-right corner, `[Member Login]` / `[Redeem Voucher]` tabs, offline status indicator (never locks active users out when Server disconnects), `Ctrl+Shift+Alt+U` Admin Maintenance toggle, and native Win32 hover tooltips on every control.

## v1.4 Client Hub, Desktop Session Widget & Promo Codes UI

1. **LanCafe Client Hub Window (`0.00% GPU` Dark Win32 GDI):**
   - Styled to match the Server Console `Slate Dark` palette (`#0F141B` background, `#161D27` cards, `#2B3748` hairline borders, `#3B82F6` accent, `Segoe UI` typography).
   - **Header & Session Bar:** Station label, connection pill, user/mode badge, live monospace remaining/elapsed timer, Member balance readout, and **`Log Out & Save Balance`** (Members) or **`End Session`** (Prepaid/Guest with confirmation prompt).
   - **Browse & Launch Games Grid:** Category filter pills (`All`, `Game`, `Browser`, `Tool`) + search box + scrollable card grid displaying native `.exe` icons (`SHGetFileInfoW` with category fallback) and 1-click launch using the interactive user token.
   - **Redeem Promo / Voucher Code Card:** Single inline input + **`Redeem`** button handling both single-use vouchers and custom event promo codes (`CHRISTMAS2026`) with clear instant success/error feedback.
   - **Message Cashier Panel:** Compact live chat history + input box with unread Cashier reply badge and optional soft ping.
   - **Close-to-Tray:** Clicking `×` or minimizing hides the Client Hub cleanly to the System Tray without ending the active session.
2. **Safe `LanCafe Games.lnk` Desktop Shortcut:**
   - Single clean Client Desktop shortcut targeting `"<InstallDir>\LanCafeClient.exe" --open-hub` so customers can reopen/focus the running Client Hub without exposing setup, settings, or uninstall controls.
3. **Desktop-Level Session Widget (`Desktop-Only Mode`):**
   - Toggleable in **Server Settings** and the **Client Hub**. Places a compact session card at **desktop level (`HWND_BOTTOM`, non-topmost)** behind active fullscreen games/apps and visible when minimized to the desktop — displaying remaining time/balance, **`[Open Hub]`**, and **`[Log Out]`** / **`[End Session]`**.
4. **Server `Vouchers & Promos` Tab Upgrade:**
   - Keeps single-use generated Voucher batch creation alongside a new **Custom Promo / Event Codes** creator & live table (`Code`, `Reward`, `Audience`, `Usage X / Max`, `Expires`, `Status`, `Pause/Resume`, `Copy Code`, and CSV redemption export).

## v1.4.1 Installer Upgrade & Update Status UI

1. **Existing-Installation Update / Repair / Change Role Screen (`SetupWizardApp`):**
   - Automatically appears whenever a newly downloaded `lancafe.exe` is run from outside the registered `InstallLocation`, displaying installed version, role, and path with clear buttons: **`Update to v1.4.1 (Keep Config & Data)`** (or **`Repair v1.4.1`** if same version), **`Change Role / Reconfigure`**, and **`Uninstall...`**.
   - Updates outdated review-step copy to accurately reflect `LanCafeClientSvc`, `LanCafe Games.lnk`, and `LanCafe\LanCafeServer` Scheduled Task.
2. **Server Push-Update Status & Retry Controls:**
   - Displays structured per-station update badges (`Sending %`, `Queued`, `Restarting`, `Succeeded`, `Failed`) that clear automatically on Client reconnect (`client_version` + `build_id` reconciliation) and offer a 1-click **`[Retry]`** button if a push fails or hits the `60s` timeout.

## v1.5.0 / v1.5.1 Dedicated App UI & Safety Guards

1. **Server Close Confirmation Modal (`LanCafeServer.exe`):**
   - Intercepts `ViewportCommand::CancelClose` when clicking `×` while any station is connected or running a paid session, showing a centered **`Close LanCafe Server?`** modal (`Keep Server Running` / `Close Server`) so cashiers cannot accidentally shut down the Server mid-shift.
2. **Native Startup Error Dialog & Single-Instance Foreground Focus:**
   - Re-launching `LanCafe Server` while already running restores and focuses the existing `LanCafe Server Console` window; any fatal startup error displays a native Windows `MessageBoxW` error dialog and writes to `<InstallDir>\data\startup_error.log` (never exits silently).
3. **Bundled `LanCafeClient.exe` Push Controls:**
   - Server **Settings → LAN Auto-Updater** displays **`Push LanCafeClient.exe (v1.5.1) to All Clients`** (pushing `<InstallDir>\updates\LanCafeClient.exe`, `0.97 MB`) alongside **`Select Custom LanCafeClient.exe...`**, plus per-station `[Push]` and `[Retry]` controls in the Table & Station Inspector.

## v1.6.0 UI & UX Features

- **Automatic Client Game & Office App Discovery (`src/service/app_discovery.rs`):** Client automatically scans Roblox, Steam (`libraryfolders.vdf` + `appmanifest_*.acf`), Riot Games (VALORANT / League of Legends), Epic Games manifests, Battle.net, Minecraft, Uninstall Registry games, Microsoft Office (Word, Excel, PowerPoint, Publisher, Access), LibreOffice, browsers, and tools asynchronously on boot + via a **`[Scan]`** button in the Client Hub (with a dedicated **`Office`** category tab alongside `All`, `Games`, `Browsers`, `Tools`). Server-managed apps override/pin first, and disabled Server entries hide matching auto-detected items.
- **Double-Click Idle PC → Instant Open Time:** Double-clicking an `Idle` station card or table row immediately starts an **Open Time** session using the active tariff (ignored on active, paused, offline, or maintenance PCs).
- **Multi-Select Bulk Time & Bulk DNS:** Toggle **`Multi`** (or `Ctrl+Click` cards/rows, or click **`Sel Idle`**) to select multiple PCs simultaneously and apply Quick Time (`+ Add` / `− Subtract`), custom duration, Open Time, or **`Bulk DNS`** in one click.
- **Rate-Synced Partial Prepaid Time Share (`Give Time`):** Prepaid Guest modal allowing a PC (e.g., `17 min` left at `₱1 = 6 min`) to share whole-peso increments (`₱1 = 6m` or `₱2 = 12m`) to any connected Idle or Active Prepaid PC, keeping leftover minutes on the source PC by default (with optional `"Lock source PC after sharing"` checkbox).
- **Remote Client Network Modal (`IP / DNS`):** Per-PC IPv4 & DNS editor (with Cloudflare/Google presets & 30s rollback warning) plus **`Bulk DNS`** modal for multi-selected PCs.

## v1.6.1 Open Time Starting Charge & Client Hub Hide Fix

- **Configurable Open Time Starting Charge (`Min ₱`):**
  - Editable live in **both** Server **Rates & Promos** AND **Settings** (plus initial **Server Setup Wizard**) with 1-click quick presets (`₱1`, `₱5`, `₱10`, `₱15`, `₱20`) and a custom DragValue (`₱0–₱500`, default `₱5` on fresh installs).
  - Live preview shows exact covered minutes and climb threshold (e.g., `Open Time starts at ₱5 (0–30m = ₱5) | 31m = ₱6 | 60m = ₱10 | 61m = ₱11`).
  - Displayed consistently on the **`Start Open Time (Min ₱5)`** button, active Station cards/inspector, Checkout modal, Client Hub, Desktop Widget, and Timer Pill from `00:00:00` onward.
- **Client Hub Hide / Close Fix:**
  - Fixed the root cause where `LanCafeClientSvc` spawned duplicate `--client-agent` processes every `250ms` after a LAN auto-update/logon handover, which called `signal_open_client_hub` and popped the Client Hub back onto the screen immediately whenever the user tried to hide or close it.
  - Clicking **`×`**, **`_`** (Minimize), **`Hide to Tray`**, or pressing **`Esc`** (even while typing inside Search/Promo/Chat boxes) now reliably hides `ClientHubWindow` cleanly to the System Tray until explicitly reopened via the Tray icon, Desktop Widget `[Open Hub]`, or `LanCafe Games.lnk --open-hub`.

## Refined Minimalist UI, Zero-Scroll Inspector, Executive Reports & Client Redesign

- **Obsidian Minimalist Palette (Server + Client Unified):** Deeper obsidian canvas (`#0B0F15`), elevated chrome panels (`#111722`), crisp cards (`#161E2B`), refined `1px` hairlines (`#243042`), high-contrast slate text (`#F1F5F9`), and custom drawn toggle switches in Settings (`Clean Light` and `High-Contrast` themes preserved).
- **Direct Zero-Scroll Left Station Inspector (`src/ui_server/views_inspector.rs`):** Dynamically scales button heights (`27–42px`), spacing, and typography from `ui.available_height()` and Windows DPI so the compact header (`[Rename]` modal trigger), spacious **`2×3` Quick Time preset grid** (`+₱5 / 30m` through `+₱50 / 300m`), **`Free ₱0` Comp/Bonus** toggle, single-line Custom `[min] [₱] [Apply]` row, and always-visible `Pause` / `Move` / `Give` + `Stop & Checkout` actions fit cleanly at `1366×768`, `1600×900`, and `1920×1080` with zero scrolling and zero bottom clipping.
- **Double-Click Active/Paused PC → End Session (`src/ui_server/views_grid.rs`):** Double-clicking an **Idle** PC starts Open Time; double-clicking an **Active Open Time** PC stops & opens Checkout immediately; double-clicking an **Active/Paused Prepaid or Member** PC opens a crisp 1-click confirmation modal (`Enter` to confirm, `Esc` to cancel).
- **Server Quick Hotkeys:** `Esc` closes open modals / clears multi-select; `Space` pauses/resumes the selected PC.
- **Executive Reports & Daily Tracking (`src/ui_server/views_modals.rs` + `src/db/repo.rs`):** Date range selector (`Today` | `Yesterday` | `7 Days` | `30 Days` | `This Month` | `All Time`), 4 KPI summary cards, pure-`egui` daily revenue bar chart, clickable **Daily Summary** day-by-day table (click any date to drill into its transactions), searchable/filterable **Transactions** with formatted local timestamps, **By Station** revenue & usage hours ranking, **Shift History** with Over/Short cash variance, and Daily / Ledger / Promo CSV exports.
- **Organized 2-Pane Zero-Scroll Settings:** Left category rail (`General & Billing`, `Client Restrictions`, `Client Hub & Timer`, `Power Saver`, `LAN Auto-Updater`) paired with a direct right settings pane using modern pill toggle switches and live Client sync.
- **Client UI Redesign & DPI Adaptation (Pure Win32 GDI, `0.00% GPU`, `< 15 MB` RAM):** Shared `BS_OWNERDRAW` flat modern button renderer (`draw_modern_button`) + custom flat dark rounded input containers (`draw_dark_input_frame`, eliminating legacy 3D `WS_EX_CLIENTEDGE` gray bevels) + automatic `GetDpiForSystem()` scaling across the **Lock Screen**, **Client Hub** (clamped cleanly to `92%` of work area), **Desktop Widget**, and **Timer Pill**.

## v1.7.2-beta Drag-and-Drop PC Controls, Clean Text Size & Cashier Accelerators

- **Drag-and-Drop Station Cards (Move / Atomic 2-PC Swap / Give Time):**
  - Drag any active or paused PC card onto another connected PC card (displays a floating cursor pill and highlights valid drop targets without affecting click, `Ctrl+Click` multi-select, or double-click).
  - **Drop onto Idle PC:** Open Time & Member sessions move immediately with exact time preserved; Guest Prepaid opens a 2-button choice (**`⇄ Move / Change PC`** with exact time preserved vs **`⇄ Give Time (Rate-Synced)`** pre-targeted to the destination PC).
  - **Drop onto Active/Paused PC:** Opens a clear choice modal (**`⇄ Swap PCs`** atomically swaps both sessions in SQLite + sends `SessionSync` to both Clients with **zero seconds reduced** and **open games left running**; plus **`⇄ Give Time (Rate-Synced)`** when both PCs are Guest Prepaid).
- **Clean `Interface Text Size` Replacing Top-Bar Zoom:** Removed `A- / 100% / A+` viewport zoom (which shrank logical coordinates and broke narrow layouts), keeping `zoom_factor = 1.0` for native Windows DPI scaling and adding **`Interface Text Size`** (`Compact` \| `Normal` \| `Large`, persisted in SQLite `ui_text_size`) inside **Settings → General & Billing**.
- **Low-Time Visual Card Highlights:** Active Prepaid/Member cards automatically highlight in **amber (`LOW`)** at `≤ 5 min` remaining and **bright red (`< 1m`)** at `≤ 1 min` remaining (card tint, border, timer readout, and progress bar).
- **Upgraded Right-Click Quick Top-Up Menu:** Station cards and table rows expose instant **`+₱5 (30m)`**, **`+₱10 (60m)`**, and **`+₱20 (120m)`** actions directly in the context menu (starts Prepaid if Idle, adds time if Active), alongside `Start Open Time`, `Pause / Resume`, `Move / Change PC`, `Give Time`, `End Session`, and remote tools.
- **Server-Side Member Login:** Idle Left Station Inspector includes a 3-way **`Prepaid` \| `Open Time` \| `Member`** mode bar so cashiers can pick any active Member and start their wallet session directly from the Server without needing the customer's password (duplicate logins across PCs are automatically blocked).

## v1.7.3-beta Static Cashier Layout, Fair Prepaid Refund & Unpaid Open Time Alerts

- **Static Non-Resizable Panels & Decluttered Left Inspector:**
  - Locked both the **Left Station Inspector** (fixed resolution-adaptive width) and **Bottom Event Log / Messages Bar** to `.resizable(false)` to eliminate accidental drag distortion.
  - Bottom Event Log starts **collapsed** as a sleek `30px` single-line strip (`▸ Event Log | Messages (N) | ▸ Show`) and expands cleanly on click to a fixed `108px` panel (state persisted in SQLite `ui_log_panel_expanded`).
  - Removed **`Live Screen`**, **`IP / DNS`**, and multi-select **`Bulk DNS`** from the Left Inspector so it stays strictly cashier-focused (`Live Screen` remains on cards, `Live Screens` view, and Right-Click menu; `IP / DNS` remains in Right-Click menu and multi-select top toolbar).
- **Smart Conditional Prepaid End & Refund Flow (`End Session`, Double-Click, Right-Click):**
  - Ending a paid Guest Prepaid session with **`≥ ₱1` refundable** opens the **`End & Refund`** modal showing remaining time, face value, configurable policy cap (`50%` default in **Settings → General & Billing**), adjustable downward refund amount (`₱1..=cap`), **`Refund ₱X & End`**, and **`End Without Refund`**.
  - Ending a Guest Prepaid session with **`₱0` refundable** (`< 12m` left at `50%`, Free Comp `₱0`, Voucher/Promo, or `0%` policy) ends **instantly** with zero popup!
- **Big Unmissable Open Time Checkout Alert + Chime (`Option A`):**
  - Client Hub, Desktop Widget, and Tray menu label Open Time end as **`End & Pay Cashier`** (confirming the exact live peso bill).
  - When a customer ends Open Time (online or offline-reconciled), the Server plays an alert chime, auto-pops the prominent **`▲ OPEN TIME ENDED — TOTAL DUE: ₱XX`** Checkout modal on top of any active tab, and pins a global bright-orange **`UNPAID OPEN TIME CHECKOUT`** banner across all 8 tabs if deferred via `Pay Later`.

## v1.8.0-beta Live Screens Grid Fix, Apps Control Center, Remote Task Manager & PC Specs

- **Live Screens Grid Layout Fix (`src/ui_server/views_grid.rs`):** Wrapped each Live Screen card body inside explicit `ui.vertical` so the station header always stacks cleanly **above** the 16:9 thumbnail across a balanced 2–3 column grid (plus right-click menu on Live Screen cards).
- **Upgraded 3-Subtab `Apps` Control Center (`src/ui_server/views_modals.rs`):**
  1. **`Hub Catalog & Web Shortcuts`:** Add custom `.exe` apps or `https://` web tiles (with 1-click `+ YouTube`, `+ Facebook`, `+ Canva`, `+ Google Docs` presets), toggle `Hide`/`Show` across all Client Hubs (hiding also suppresses matching auto-detected local apps), and **`Launch`** remotely on selected PC(s).
  2. **`Installed Games Inventory`:** Live shop-wide coverage table aggregated from connected Clients (`X / N PCs`, `Missing On`), with 1-click **`Pin Top`**, **`Hide`**, and **`Launch`** (ideal for launching Steam/Riot updaters overnight).
  3. **`Blocked Apps (Blacklist)`:** Cafe-wide process blacklist with quick presets (`Cheat Engine`, `uTorrent`, `qBittorrent`, `AnyDesk`, `IDM`) synced live to Clients and silently enforced by the watchdog.
- **On-Demand Remote Task Manager (`Right-Click → Task Manager...`):** Polls every `2.5s` strictly while open (`0%` idle overhead); supports **`User Apps Only`** \| **`All Processes`**, search, RAM MB readout, **`End`** (graceful `WM_CLOSE`), **`Kill`** (`TerminateProcess`), and **`Block & Kill`** (terminates and adds straight to the cafe-wide blacklist), while protecting Windows kernel/session & LanCafe core processes.
- **Remote PC Specs, Storage Health & Hardware Tamper Alert (`Right-Click → PC Specs & Info...`):** Displays CPU model/cores, GPU + VRAM, RAM used/total, Motherboard, OS version, Display resolution/Hz, IP/MAC/Uptime, and per-drive free space progress bars (amber `≤ 20%`, red `≤ 10%`), plus an anti-theft **`HW!`** card pill and alert banner whenever RAM drops (`> 512 MB`), GPU changes, or a fixed drive disappears (with **`Accept New Hardware Baseline`** for legitimate upgrades).

## Related Notes

- [[LanCafe Vault Home]]
- [[Billing & Session Engine]]
- [[Windows 10 & 11 Lockdown & Security]]
- [[Installer, Deployment & Operations]]

## v1.3 UI & UX Upgrades

1. **Bottom-Right Timer Pill & Time-Only Minimal Mode:**
   - Default placement moves from top-right to **bottom-right** of `SystemParametersInfoW(SPI_GETWORKAREA)` (`work_rect.right - pill_w - 12, work_rect.bottom - pill_h - 8`), sitting neatly above the Windows taskbar and clear of game minimaps.
   - **Time-Only Minimal Mode (ON by default, toggleable in Server Settings):** `~104 × 28 px`, hides `[≡]` and `[–]` buttons completely, displaying only remaining/elapsed time; right-clicking the pill or System Tray icon opens `Allowed Apps` & `Message Cashier`.
2. **Top-Right Auto-Fading Low-Time Warning Toast + Soft Audio Chime:**
   - Rendered in the **top-right** corner (`WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED`) when remaining time hits `5m` / `1m`, fading out smoothly via `SetLayeredWindowAttributes` and hiding automatically after ~4.8 seconds, with optional soft `MessageBeep` chime (`low_time_audio_chime`, ON by default).
3. **Server `"Push Update to Clients"` Panel, `v1.3.0` Badges & Maintenance Banner:**
   - 1-click **"Push This Server's `lancafe.exe` to All Clients"** AND **"Select Custom `lancafe.exe`..."** (native `IFileOpenDialog`), live per-client update status (`sending`, `queued`, `applying`), **`v1.3.0`** displayed on Server status bar, Client lock screen corner, and Station cards/table with `"Update Available"` badge.
   - Prominent **`MAINTENANCE MODE (UNRESTRICTED)`** banner on both Client (bottom-right) and Server (alert bar with `[Re-Lock All]`).
   - Remote **`Rename Station`** input + button in Server Sidebar (live label + Windows Computer Name sync).
4. **Idle Auto-Shutdown Settings & 20s Cancelable Lock Screen Countdown:**
   - ON/OFF toggle, quick preset buttons (`5m`, `10m`, `15m`, `30m`), and custom minutes input in Server **Settings**; Client Lock Screen displays a sleek `20s` countdown banner where anyone walking up can click `[Cancel — Keep PC On]` or press any key.
5. **Protected Client Uninstall Dialog:**
   - Explains why uninstall is blocked outside **Maintenance Mode** (with offline Admin password fallback) and, once authorized, lets the admin choose **Keep Database/Config** or **Delete Everything Completely**.
