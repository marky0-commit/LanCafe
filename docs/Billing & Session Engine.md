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
status: phase-2-v1.3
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
- **Open Time (Ceiling Peso Rounding):**
  $$\text{BillablePesos} = \max\left(P_{\min}, \frac{S_{\text{elapsed}} + s_{\text{peso}} - 1}{s_{\text{peso}}}\right) \quad (S_{\text{elapsed}} > 0)$$
  Examples at `360s`: `60m (3600s) → ₱10`, `61m (3660s) → ₱11`, `6m (360s) → ₱1`, `7m (420s) → ₱2`.
- **Cancel Grace Void:** Open Time stopped within `cancel_grace_seconds` (`30s` default) can be voided as `₱0`.
- **Promo Bundles, Vouchers, Transfers, Shifts/Z-Reading & CSV Export:** Unchanged and preserved cleanly from v1.0.

## Crash, Brownout & Offline Continuity

- **Server:** Batched SQLite WAL checkpoint every `10s`; recovers unfinished sessions as `paused` after sudden Server outage.
- **Client:** Saves `ChaCha20-Poly1305` encrypted `active_session.bin` every `3s` and keeps ticking monotonically while Server is unreachable. Upon reconnect, `ClientReconcile` restores the Server to the true elapsed time and clears the paused recovery flag seamlessly. See [[Network Protocol & LAN Discovery#Offline Session Continuity & Reconnect Reconciliation]].

## Related Notes

- [[Database Schema]]
- [[Network Protocol & LAN Discovery]]
- [[UI & UX Specification]]
- [[Testing Strategy & Dev Safety]]
