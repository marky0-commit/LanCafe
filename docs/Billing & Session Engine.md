---
title: Billing & Session Engine
tags:
  - lancafe
  - billing
  - state-machine
aliases:
  - Billing
  - Billing Engine
  - Tariffs
status: phase-2-v1.7.3-beta
updated: 2026-12-24
---

# Billing & Session Engine

Back to [[LanCafe Vault Home]]. Persisted in [[Database Schema]], communicated over [[Network Protocol & LAN Discovery]], rendered in [[UI & UX Specification]].

All billing math executes using **pure integer arithmetic** (`i64` centavos and `i64` seconds) and **monotonic `GetTickCount64()` tick deltas** — never raw wall-clock differences or floating-point numbers.

## Tamper-Proof Monotonic Timing

- Both the **Server ticker** (`lancafe-billing-ticker`) and the **Client offline ticker** accumulate real elapsed milliseconds using `GetTickCount64()`.
- Changing the Windows system date/time forward or backward yields **zero extra or lost minutes**.
- Wall-clock timestamps shown in UI/logs are derived from `ServerClockSync` anchored to the Server's authoritative clock.

## 1-Click Instant Presets & `+ Add` / `− Subtract` Toggle

In the Server Left Inspector (and quick wallet controls on the Members tab):
- **Add Mode (`+`, green):** Clicking any preset (`15m`, `30m / ₱5`, `1h / ₱10`, `1.5h / ₱15`, `2h / ₱20`, `3h / ₱30`, `5h / ₱50`) or custom `[Apply]`:
  - **When station is Idle (Prepaid):** Immediately starts the session in **1 click** (zero confirmation modal).
  - **When station is Active (Prepaid/Member):** Immediately adds that duration/amount via `adjust_session_time` and pushes `SessionTimeAdjust`.
- **Subtract Mode (`−`, red/amber):** Clicking the **exact same** preset buttons or custom `[Apply]` immediately deducts that duration/amount:
  - **Clamped cleanly at `0`** so remaining time or balance can **never go negative**.
  - If Prepaid remaining time reaches `0`, ends the session cleanly and locks the Client.
  - Member balance adjustments record `member_topup` (`+`) or `refund` (`−`) in `ledger_transactions`.

## Core Billing Formulas (Default `₱1 = 6 minutes = 360s`)

- **Prepaid:** $\text{AllocatedSeconds} = \text{PaidPesos} \times s_{\text{peso}}$.
- **Open Time (Configurable Starting Minimum + Ceiling Peso Rounding, `v1.6.1`):**
  - Default starting minimum charge is **`₱5`** (`DEFAULT_MIN_OPEN_PESOS = 5`, configurable live `₱0–₱500` in **Rates & Promos**, **Settings**, and **Server Setup Wizard**; existing upgraded databases preserve their saved value cleanly).
  - Formula (`open_time_session_billable_pesos`):
    $$\text{BillablePesos} = \begin{cases} P_{\min} & S_{\text{elapsed}} \le 0 \\ \max\left(P_{\min}, \left\lceil \frac{S_{\text{elapsed}}}{s_{\text{peso}}} \right\rceil\right) & S_{\text{elapsed}} > 0 \end{cases}$$
  - Example at default `₱1 = 6 min (360s)` with **`Min ₱5`**: any session from `00:00:00` up to **`30:00`** bills **`₱5`** (customers who use less than ₱5 worth of time still pay ₱5), and the bill only climbs once usage exceeds `30m` (`30:01 → ₱6`, `36:01 → ₱7`, `60:00 → ₱10`, `61:00 → ₱11`).
- **Cancel Grace Void:** Open Time stopped within `cancel_grace_seconds` (`30s` default) can still be voided at `₱0` via **`Void (Grace Period)`** in Checkout (logged to audit history).
- **Promo Bundles, Vouchers, Transfers, Shifts/Z-Reading & CSV Export:** Unchanged and preserved cleanly from v1.0.

## Crash, Brownout & Offline Continuity

- **Server:** Batched SQLite WAL checkpoint every `10s`; recovers unfinished sessions as `paused` after sudden Server outage.
- **Client:** Saves `ChaCha20-Poly1305` encrypted `active_session.bin` every `3s` and keeps ticking monotonically while Server is unreachable. Upon reconnect, `ClientReconcile` restores the Server to the true elapsed time and clears the paused recovery flag seamlessly. See [[Network Protocol & LAN Discovery#Offline Session Continuity & Reconnect Reconciliation]].

## v1.4 Custom Promo & Event Code Redemption

Extends single-use vouchers with reusable **Custom Promo / Event Codes** (e.g., `CHRISTMAS2026`, `WEEKEND50`) stored in `promo_codes` and tracked per redemption in `promo_code_redemptions` (see [[Database Schema]]):

- **Case-Insensitive Normalization:** Stored and matched trimmed uppercase ASCII (`"christmas2026"` == `"CHRISTMAS2026"`).
- **Reward Types:** Either **Bonus Minutes** (`reward_kind = 'minutes'`, adds `reward_value * 60` seconds live via `SessionTimeAdjust`) or **Peso Credit** (`reward_kind = 'pesos'`, adds centavos to Member wallet or equivalent prepaid duration).
- **Configurable Rules & Guardrails:**
  - `members_only` (**default ON**): Guests attempting to redeem are prompted to register/log in as a Member first.
  - `max_total_uses` (`0` = unlimited or capped integer, e.g., `50` total players).
  - `max_uses_per_member` (default **`1`** per Member account).
  - Optional `expires_utc_ms` expiration timestamp and `is_active` pause/resume switch.
  - When `members_only = 0` (public Guest event code), limit abuse by tracking `session_id` and `terminal_id` (`hardware_id`) within a 24-hour cooldown window.
- **Z-Reading Cash Accounting:** Promotional giveaways record **`₱0` cash tendered** in Shift Z-Reading physical cash-in-drawer totals (tracked separately as promotional credits) so drawer counts stay exact.
- **Atomic Redemption:** Validated and incremented inside a single SQLite transaction checking `is_active`, expiry, total cap, per-member cap, and Guest cooldown.

## v1.6.0 Rate-Synced Partial Prepaid Time Share

- **Prepaid Guest Only:** Strictly disabled for `open_time` and `member` sessions; targets any connected **Idle** or **Active Prepaid** PC.
- **Whole-Peso Floor Formula:** Given remaining seconds $S_{\text{rem}}$ on the source PC and its active tariff rate $s_{\text{peso}}$ (e.g., `360s` = `6 min / ₱1`):
  $$\text{MaxSharePesos} = \left\lfloor \frac{S_{\text{rem}}}{s_{\text{peso}}} \right\rfloor, \quad \text{ShareSeconds}(k) = k \times s_{\text{peso}} \quad (1 \le k \le \text{MaxSharePesos})$$
  - Example: `PC-01` has **`17 min`** remaining at `₱1 = 6 min` → `MaxSharePesos = floor(17 / 6) = ₱2` → allowed share amounts are **`₱1 (6 min)`** or **`₱2 (12 min)`** (never odd fractional minutes).
  - Source PC keeps its leftover minutes by default (or locks immediately if `"Lock source PC after sharing"` is checked). Zero new cash is created in `ledger_transactions` (preserving exact Shift Z-Reading totals) and `TIME_SHARED` is recorded in `audit_logs`.

## v1.7.2-beta Atomic 2-PC Seat Swap & Server-Side Member Login

- **Atomic 2-PC Seat Swap (`LanServer::swap_sessions` + `Database::swap_sessions_terminals`):**
  - Swaps two occupied stations' `sessions.terminal_id` assignments inside a single SQLite transaction, logs `SESSIONS_SWAPPED` in `audit_logs`, swaps in-memory `StationRuntime.session`, and sends `WireMessage::SessionSync` to both Clients (no `SessionStop`, so open games and apps stay running seamlessly).
  - Works across **all session modes** (`prepaid`, `open_time`, `member`) with **zero seconds reduced or altered** on either PC; only rate-synced **Give Time** reduces the source PC's time when transferring whole-peso increments to another Guest Prepaid station.
- **Server-Side Member Login (`LanServer::start_member_session_by_id`):**
  - Allows the cashier to start a registered active Member directly on an Idle PC using their wallet balance (`member_max_playable_seconds`, minimum `₱1`) while enforcing single-PC exclusivity so the same Member cannot be logged in on two PCs simultaneously.

## v1.7.3-beta Anti-Cheat Prepaid Early Refund & Offline Open Time Checkout Survival

- **Fair Cafe Prepaid Early-Refund Policy (`prepaid_max_refund_pesos` + `LanServer::stop_and_refund_prepaid`):**
  - Configurable `prepaid_refund_percent` (`0%–100%`, default **`50%`** in Settings → General & Billing).
  - Pure integer anti-cheat formula (caps eligible unused whole pesos to actual cash paid BEFORE applying the percentage, then floors to whole pesos):
    $$\text{EligibleUnusedPesos} = \min\!\left(\left\lfloor \frac{S_{\text{rem}}}{s_{\text{peso}}} \right\rfloor,\ \left\lfloor \frac{\text{PaidCentavos}}{100} \right\rfloor\right), \quad \text{MaxRefundPesos} = \left\lfloor \frac{\text{EligibleUnusedPesos} \times \text{RefundPct}}{100} \right\rfloor$$
  - At default `50%` (`₱1 = 6m`): `< 12m` left → `₱0` (non-refundable, ends instantly); `12–23m` → `₱1`; `30m (₱5)` → `₱2`; `60m (₱10)` → `₱5`.
  - Strictly blocks cash refunds on **`Free ₱0` Comp**, **Voucher**, **Promo Code**, and **Shared-In (`paid = ₱0`)** sessions, prevents bonus promo minutes from inflating refunds above `50%` of cash paid, locks the Client immediately, prevents double-refunds in SQLite, and records a negative `refund` entry in `ledger_transactions` so Shift Z-Reading cash-in-drawer totals stay exact.
- **Zero-Escape Offline Open Time Self-End (`LanClient::request_self_end_session` + `reconcile_client_session`):**
  - If an Open Time customer clicks **`End & Pay Cashier`** while the Server is offline, the Client immediately locks the PC and persists `completed_offline = true` with exact `elapsed_seconds` in encrypted `active_session.bin` (surviving even a Client reboot).
  - When the Server reconnects, `reconcile_client_session` records `checkout_pending` in SQLite (preserving exact `billed_centavos` across any subsequent Server restart) and fires the immediate Checkout Alert + chime on the Server.

## Related Notes

- [[Database Schema]]
- [[Network Protocol & LAN Discovery]]
- [[UI & UX Specification]]
- [[Testing Strategy & Dev Safety]]
