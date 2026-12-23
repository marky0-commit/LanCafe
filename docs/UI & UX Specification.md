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
status: phase-2-production
updated: 2026-12-23
---

# UI & UX Specification

Back to [[LanCafe Vault Home]]. Renders state from [[Billing & Session Engine]] and [[Database Schema]] using `eframe 0.30` (`Glow` primary / `Wgpu` fallback) for Server and pure Win32 GDI (`0.00% GPU`) for Client. See [[Tech Stack & System Architecture]].

## Readability & Customization Engine (Server UI)

- **Instant Font Scaling (`85%–175%`):** Header `[A-] [100%] [A+]` buttons plus `Ctrl+=` / `Ctrl+-` / `Ctrl+0`. Scales via `egui::Context::set_zoom_factor` and persists to `settings.ui_font_scale_pct`.
- **Three High-Legibility Themes:** **Slate Dark** *(default)*, **Clean Light**, and **High-Contrast** (`#000000` canvas, crisp 2px borders, high-contrast status pills).
- **Colorblind-Safe Badges:** Every card combines color bar + glyph + text label (`● IDLE`, `▶ PREPAID`, `◷ OPEN`, `★ MEMBER`, `❚❚ PAUSED`, `⚒ MAINT`, `× OFFLINE`).

### Theme Tokens

| Token | Slate Dark *(Default)* | Clean Light | High-Contrast |
| :--- | :--- | :--- | :--- |
| `bg_canvas` | `#0F141B` | `#F4F6F9` | `#000000` |
| `bg_panel` | `#161D27` | `#FFFFFF` | `#0A0A0A` |
| `bg_card` | `#1C2532` | `#FFFFFF` | `#141414` |
| `border` | `#2B3748` | `#D5DCE6` | `#FFFFFF` (2px) |
| `text_primary` | `#EEF2F7` | `#16202C` | `#FFFFFF` |
| `accent_primary` | `#3B82F6` | `#2563EB` | `#00E5FF` |
| `status_prepaid` | `#22C55E` | `#16A34A` | `#00FF66` |
| `status_open_time` | `#F59E0B` | `#D97706` | `#FFD400` |
| `status_member` | `#38BDF8` | `#0284C7` | `#00E5FF` |
| `status_paused` | `#A855F7` | `#7C3AED` | `#FF80FF` |
| `status_offline` | `#EF4444` | `#DC2626` | `#FF3B30` |

## Server Cashier Console (4-Zone, 7-Tab Layout)

```text
+--------------------------------------------------------------------------------------+
| [Stations][Members][Vouchers][Rates & Promos][Apps][Shifts & Ledger][Settings]       |
|                                   Shift: Open | [A- 100% A+] [Theme]   20:55:12 Wed  |
+----------------------+---------------------------------------------------------------+
| SELECTED: PC-01      | [Start][Top-Up][Pause][Transfer][Stop][Chat] | [Maint][Power] |
| State: IDLE          | [Card | Table]  Filter: [All v] Search:[   ] [Shutdown Idle]  |
|  [ 0 min ] [ ₱ 0 ]   +---------------------------------------------------------------+
|  [ 15m ]   [ ₱ 3 ]   |  +------------+ +------------+ +------------+ +------------+  |
|  [ 30m ]   [ ₱ 5 ]   |  | PC-01      | | PC-02      | | PC-03      | | PC-04      |  |
|  [ 60m ]   [ ₱10 ]   |  | ● IDLE     | | ▶ PREPAID  | | ◷ OPEN     | | ★ MEMBER   |  |
|  [ 90m ]   [ ₱15 ]   |  | --:--      | | 00:42:15   | | 01:01:12   | | 01:18:00   |  |
|  [120m ]   [ ₱20 ]   |  | Ready      | | ₱10 paid   | | ₱11 due    | | alice      |  |
|  [180m ]   [ ₱30 ]   |  +------------+ +------------+ +------------+ +------------+  |
|  PROMOS:             |                                                               |
|  [3H=₱25] [5H=₱40]   |  [Recovered Session Banner — Resume All] (when applicable)    |
| (•) Prepaid ( ) Open |                                                               |
| [  Start Session  ]  |                                                               |
+----------------------+---------------------------------------------------------------+
| [Event Log] [Messages (1)]  > Reply to PC-03: [                     ] [Send]         |
+--------------------------------------------------------------------------------------+
| Cashier: admin | Total: 20 | Idle: 12 | Active: 6 | Offline: 2 | Today: ₱1,450 | 30% |
+--------------------------------------------------------------------------------------+
```

### Dedicated Tabs & Modals
- **Stations Tab:** Card/Table toggle, search/filter, context menu, Brownout Recovery banner, bulk `Shutdown All Idle`, `Wake-on-LAN`, **One-Click Transfer Modal**, and **Open-Time Checkout Modal** (rounded peso total, quick cash buttons `Exact / ₱20 / ₱50 / ₱100 / ₱500`, change due, `<30s` cancel grace void).
- **Members Tab:** Create/edit/deactivate Members, Reset Password, Top-Up Balance (`₱`), inspect wallet balance & history.
- **Vouchers Tab (#4):** Single or bulk batch generator (`6-char` unambiguous codes, preset minutes or pesos), status filter (`unused`/`redeemed`/`voided`), void unused code.
- **Rates & Promos Tab (#8):** Live editor for `seconds_per_peso` (with instant preview: *"₱1 = X min | ₱10 = Y min | 61m Open Time = ₱Z"*) + Promo Bundles CRUD (`3H = ₱25`, `5H = ₱40`, etc.).
- **Apps Catalog Tab (#1):** Manage games/browsers/tools pushed to every Client's `[Apps]` launcher drawer (Name, Category, Executable Path, Args, Enabled).
- **Shifts & Ledger Tab (#5):** Open/Close Cashier Shift, live **Z-Reading** breakdown (Prepaid / Open Time / Members / Vouchers / Refunds / Expected Drawer Cash / Counted Variance), transaction table, and one-click **Export CSV** to `./data/exports/`.
- **Settings Tab:** Cafe Name, Theme/Font scale, `NoDrives` checkboxes (`C:`/`D:`/`E:`/`F:` with live bitmask preview), `block_alt_tab_when_active`, `allow_guest_self_end`, `close_launchers_on_end`, `disconnect_grace_seconds`, `cancel_grace_seconds`, `idle_shutdown_minutes`, `auto_approve_clients`, `app_allowlist_csv`.

## Client UI (Pure Win32 GDI — `0.00% GPU`, `~8–16 MB RAM`)

1. **Multi-Monitor Lock Overlay:**
   - Borderless `WS_POPUP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW`, double-buffered GDI rendering, ignores `WM_CLOSE`.
   - Displays Cafe Name, large **PC-XX** label, active rate (`₱1 = 6 min`), live connection pill, and tab-switched **`[Member Login]` | `[Redeem Voucher]`** input panel.
   - Footer shortcut hint: `Ctrl+Shift+Alt+U for Admin Maintenance`.
2. **Active Session Mini-HUD Pill:**
   - Compact draggable top-right `WS_EX_NOACTIVATE | WS_EX_TOPMOST` pill showing countdown or elapsed/rounded `₱` due + **`[Apps]`** (Game/App Catalog popup), **`[Chat]`** (Cashier Quick Chat popup), and **`[Logout]`** (Members) / optional **`[End]`** (Guests when enabled).
3. **Non-Focus-Stealing Toasts:**
   - `5:00` / `1:00` warnings and Cashier chat messages shown with `SW_SHOWNOACTIVATE` so fullscreen games never minimize.
4. **Admin Maintenance Unlock Dialog (`Ctrl+Shift+Alt+U`):**
   - Verifies Admin password online (fallback: offline cached Argon2id hash).

## First-Run Setup Wizard (`--setup`)

Guided 3-step `eframe` wizard shown on first launch:
1. **Pick Mode:** **Server (Cashier Console)** or **Client (Customer PC)**.
2. **Configure:** Cafe name / Admin password / default rate (`₱1 = 6 min`), or Station name / Auto-Discover vs Manual IP / Hidden Drives (`D:`, `E:` default checked) / Portable vs System Service install.
3. **Save & Launch:** Writes `./data/config.json` and launches directly into the chosen mode.

## Related Notes

- [[LanCafe Vault Home]]
- [[Billing & Session Engine]]
- [[Windows 10 & 11 Lockdown & Security]]
- [[Installer, Deployment & Operations]]
