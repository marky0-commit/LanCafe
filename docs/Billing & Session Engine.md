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
status: phase-2-production
updated: 2026-12-23
---

# Billing & Session Engine

Back to [[LanCafe Vault Home]]. Persisted in [[Database Schema]], communicated over [[Network Protocol & LAN Discovery]], rendered in [[UI & UX Specification]].

All billing logic executes authoritatively on the **LanCafe Server** using **pure integer arithmetic** (`i64` centavos and `i64` seconds). **No floating-point numbers (`f32`/`f64`) are ever used for money or time.**

## User Roles & Permissions

| Role | Authentication | Billing & Capabilities |
| :--- | :--- | :--- |
| **Admin (Owner)** | Argon2id password (online + cached offline emergency hash on Clients) | Full access: rates, promo bundles, vouchers, shifts, cashiers, drives, app catalog, Maintenance unlock, audit logs |
| **Cashier** | Argon2id password | Start/stop/top-up/transfer/pause sessions, collect Open Time cash, manage Members/Vouchers, chat, open/close Shifts & Z-Reading CSV |
| **Member** | Argon2id username/password on Client Lock Screen | Stored centavo wallet (`i64`); self-login on any idle PC, self-logout saving remaining balance |
| **Guest** | Walk-in (Cashier-started or Voucher-redeemed) | Supports **Prepaid**, **Open Time**, **Promo Bundles**, and **6-char Vouchers** |

## Zero-Float Integer Math & Configurable Rates

- **Base Currency Unit:** `centavos: i64` (`₱1 = 100 centavos`).
- **Base Time Unit:** `seconds: i64`.
- **Rate Parameter:** `seconds_per_peso: i64` (default `360` = **₱1 = 6 minutes**, **₱10 = 60 minutes**).
- **Rate Snapshot Isolation:** Starting a session copies `seconds_per_peso` into `sessions.rate_seconds_per_peso`, so live rate changes affect only **new** sessions.

## Prepaid Mode & Promo Bundles

$$\text{AllocatedSeconds} = \text{PaidPesos} \times s_{\text{peso}}$$

- **Mid-Session Top-Up:** Atomically adds `added_seconds`, logs `prepaid_topup` in `ledger_transactions`, and sends `SessionTopUp`.
- **Promo Bundles (#8):** Fixed-price packages stored in `promo_bundles` (e.g., seeded defaults: **3-Hour Pack = `₱25` / `10,800s`**, **5-Hour Marathon = `₱40` / `18,000s`**) can be started directly from the Left Inspector or topped up onto active Prepaid sessions.
- **Warnings & Auto-Lock:** Non-focus-stealing toasts at `5:00` (`300s`) and `1:00` (`60s`); automatic cleanup + Lock Overlay at `00:00`.

## Open Time Mode (Ceiling Peso Rounding)

$$\text{BillablePesos} = \max\left(P_{\min}, \left\lceil \frac{S_{\text{elapsed}}}{s_{\text{peso}}} \right\rceil\right) = \max\left(P_{\min}, \frac{S_{\text{elapsed}} + s_{\text{peso}} - 1}{s_{\text{peso}}}\right) \quad (S_{\text{elapsed}} > 0)$$

> [!example] Worked Examples at Default Rate (`₱1 = 6 minutes = 360s`, `min_open_pesos = 1`)
> Exact integer evaluation: `(elapsed_s + 359) / 360`:
>
> | Elapsed Time | Seconds (`S`) | Exact Quotient | Rounded Billable |
> | :--- | :--- | :--- | :--- |
> | `0m 00s` | `0` | `0` | **₱0** |
> | `0m 01s` | `1` | `1/360` | **₱1** *(or voidable ₱0 within `30s` cancel grace)* |
> | `5m 59s` | `359` | `359/360` | **₱1** |
> | `6m 00s` | `360` | `360/360` | **₱1** |
> | `6m 01s` | `361` | `361/360` | **₱2** |
> | `60m 00s` | `3600` | `3600/360` | **₱10** |
> | `61m 00s` | `3660` | `3660/360` | **₱11** |
> | `120m 01s` | `7201` | `7201/360` | **₱21** |

- **Finalized Guards:** `min_open_pesos = 1` (configurable) and `cancel_grace_seconds = 30` (allows voiding accidental starts as `₱0` logged in `audit_logs`).

## Prepaid Time Vouchers (#4)

- Unambiguous 6-character alphanumeric codes (alphabet `ABCDEFGHJKLMNPQRSTUVWXYZ23456789` — omits `0/O/1/I`).
- Cashiers generate single or bulk voucher batches with fixed `allocated_seconds` and `price_centavos` (logged in `vouchers` & `ledger_transactions`).
- Customers redeem directly on any idle Client Lock Screen via `[Redeem Voucher]`. Atomic SQLite transaction ensures each voucher can be redeemed **exactly once** (prevents double-spend races).

## One-Click PC Transfer (#2)

- Moves any `active` or `paused` session (`prepaid`, `open_time`, or `member`) from **Source PC** to any `idle` **Target PC** atomically inside a SQLite transaction:
  - Updates `sessions.terminal_id = target_id` preserving exact `elapsed_seconds`, `allocated_seconds`, and `rate_seconds_per_peso`.
  - Sends `SessionStop(Transferred)` to Source PC (locks + cleans apps) and `SessionStart` / `SessionSync` to Target PC (unlocks immediately with identical timer).
  - Writes `SESSION_TRANSFER` to `audit_logs`.

## Cashier Shifts, Z-Reading & CSV Reports (#5)

- `shifts` tracks opening float, active cashier, open/close timestamps, and Z-Reading totals:
  - Total **Prepaid**, **Open Time**, **Member Top-Ups**, **Vouchers Sold**, **Refunds/Voids**, **Net Cash Expected**, and counted drawer variance.
- One-click **Export CSV** writes timestamped ledger/shift reports strictly inside `./data/exports/`.

## Member Balance Deduction

1. Requires `users.balance_centavos >= 100` (`₱1` minimum).
2. `max_playable_seconds = (balance_centavos / 100) * seconds_per_peso`.
3. On logout, zero-balance, or crash flush, deducts exact ceiling-rounded centavos from `users.balance_centavos` and preserves remaining balance for any future visit on any PC.

## Session State Machine

```mermaid
stateDiagram-v2
    [*] --> Offline
    Offline --> IdleLocked : "Handshake OK"
    IdleLocked --> ActivePrepaid : "Cashier Start / Promo / Voucher"
    IdleLocked --> ActiveOpenTime : "Cashier Start (Open Time)"
    IdleLocked --> ActiveMember : "Member Login OK"
    IdleLocked --> AdminMaintenance : "Admin Password"

    ActivePrepaid --> Paused : "Pause"
    ActiveOpenTime --> Paused : "Pause"
    ActiveMember --> Paused : "Pause"
    Paused --> ActivePrepaid : "Resume"
    Paused --> ActiveOpenTime : "Resume"
    Paused --> ActiveMember : "Resume"

    ActivePrepaid --> IdleLocked : "Time = 0 / Stop / Transfer"
    ActiveMember --> IdleLocked : "Logout / Balance = 0 / Transfer"
    ActiveOpenTime --> CheckoutPending : "Stop Session"
    CheckoutPending --> IdleLocked : "Cash Paid & Settled / Void"

    AdminMaintenance --> IdleLocked : "Exit Maintenance"
    ActivePrepaid --> Offline : "TCP Lost (>15s)"
    ActiveOpenTime --> Offline : "TCP Lost (>15s)"
    ActiveMember --> Offline : "TCP Lost (>15s)"
    Offline --> Paused : "Server Restart (Recovered)"
```

## Crash & Brownout Auto-Recovery (#3)

- The 1 Hz ticker flushes all active sessions (`elapsed_seconds`, `billed_centavos`, `last_tick_utc_ms`) inside a single batched SQLite WAL transaction **every 10 seconds**.
- On restart after sudden power loss, unfinished `active` or `paused` sessions automatically recover as **`paused`** with exact persisted counters intact, surfacing a **"Recovered after restart"** banner for one-click Cashier resume.

## Related Notes

- [[Database Schema]] — `tariffs`, `promo_bundles`, `vouchers`, `shifts`, `sessions`, `ledger_transactions`
- [[Network Protocol & LAN Discovery]] — `RedeemVoucherRequest`, `GuestEndRequest`, `SessionSync`
- [[UI & UX Specification]] — Inspector, Promo Buttons, Checkout & Transfer Modals
- [[Testing Strategy & Dev Safety]] — boundary rounding & recovery tests
