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
status: phase-2-v1.1
updated: 2026-12-24
---

# UI & UX Specification

Back to [[LanCafe Vault Home]]. Renders state from [[Billing & Session Engine]] and [[Database Schema]] using `eframe 0.30` (`Glow` primary / `Wgpu` fallback) for Server and pure Win32 GDI (`0.00% GPU`) for Client.

## Windows Installer Wizard (`--setup`)

Replaces the old portable-mode dialog with a clean, spacious 3-step Windows Installer (`840×580`):
1. **Select Role:** Clear Server vs Client cards with hover tooltips explaining capabilities & shortcut behavior (**Server** creates Desktop & Start Menu shortcuts; **Client** creates zero shortcuts).
2. **Configure Station & Install Path:** Editable install folder (`C:\Program Files\LanCafe` default), UAC elevation status badge, Server credentials/rate OR Client label/discovery/drive checkboxes (`C:`–`G:`).
3. **Install & Launch:** Copies `lancafe.exe`, registers Firewall rules, auto-start / `LanCafeClientSvc`, Add/Remove Programs uninstall key, and role-based shortcuts.

## Server Frontend: Responsive, Overlap-Free & Tooltips Everywhere

- **Responsive Top Ribbon:** Auto-sizing frame switches cleanly to a two-row stacked layout on narrow windows or zoomed font scales (`< 1080px` effective width), preventing any tab/clock overlap or vertical clipping.
- **Hover Tooltips Everywhere:** Snappy `0.12s` tooltips on every button, tab, toggle, preset, card, theme switch, font scaler, and setting across both **Server** (`egui .on_hover_text(...)`) and **Client** (native Win32 `TOOLTIPS_CLASSW`).
- **Fluid Terminal Grid:** Cards dynamically expand to fill available width (`cols` recomputed cleanly on resize), clip text inside card bounds, show a Prepaid/Member progress bar, and display colorblind-safe status pills (`● IDLE`, `▶ PREPAID`, `◷ OPEN`, `★ MEMBER`, `❚❚ PAUSED`, `⚒ MAINT`, `× OFFLINE`).
- **Left Inspector — 1-Click `+ Add` / `− Subtract` Presets:**
  - Resizable `SidePanel` wrapped in `ScrollArea::vertical()`.
  - Prominent color-coded **`[ + Add ]` (Green)** / **`[ − Subtract ]` (Red/Amber)** toggle beside preset buttons.
  - Clicking `15m`, `30m / ₱5`, `1h / ₱10`, `1.5h / ₱15`, `2h / ₱20`, `3h / ₱30`, `5h / ₱50`, or custom `[Apply]` **immediately starts** (when Idle in Add mode) or **immediately adds/subtracts** (when Active, clamping cleanly at `0`) with zero modal step.
- **Settings — Granular Restriction Toggles:** Individual live-synced ON/OFF toggles with hover tooltips for **Block Task Manager**, **Block Control Panel & Windows Settings**, **Block Registry Editor & Command Prompt / PowerShell / Terminal**, and **Hide Game Drives** (+ drive letter checkboxes `C:`–`G:`).
- **Status Bar:** Auto-wrapping footer displaying Cashier, station counts, occupancy `%`, Today's revenue, and LAN IP:Port with zero overlap.

## Client Overlay: Minimal Fixed-Position Timer Pill & Polished Lock Screen

1. **Minimal Fixed-Position Timer Pill (`158 × 32 px`, `0.00% GPU`):**
   - Pinned at top-right (`screen_w - 170, 10`), **non-draggable** (`WM_NCHITTEST → HTCLIENT` only).
   - Displays **only** accent bar + remaining time / Open-Time `₱` (`00:54:12` or `01:02 • ₱11`) + compact **`[≡]`** menu button + **`[–]`** hide button.
   - **Hide / Unhide + System Tray (`Shell_NotifyIconW`):** Clicking `[–]` hides the pill to the System Tray (no exit/close option!). Unhide anytime by clicking the tray icon, using the tray right-click menu (`Show / Hide Timer`, `Allowed Apps...`, `Message Cashier...`), or pressing **`Ctrl+Shift+T`**.
   - **Polished Popups:** Dark-styled Allowed Apps launcher card (lists apps from Server `app_catalog` with category badges & 1-click launch) and compact Quick Chat card.
2. **Polished Dark Lock Screen:**
   - Dark-themed Win32 `EDIT` inputs (`WM_CTLCOLOREDIT` `#1C2532` fill / `#EEF2F7` text), `EM_SETCUEBANNER` placeholders, **`Enter`-key submit**, Server-synced clock in top-right corner, `[Member Login]` / `[Redeem Voucher]` tabs, offline status indicator (never locks active users out when Server disconnects), `Ctrl+Shift+Alt+U` Admin Maintenance toggle, and native Win32 hover tooltips on every control.

## Related Notes

- [[LanCafe Vault Home]]
- [[Billing & Session Engine]]
- [[Windows 10 & 11 Lockdown & Security]]
- [[Installer, Deployment & Operations]]
