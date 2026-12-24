pub mod session_sm;

/// Pure integer billing math (zero floats).
/// All currency values are in `centavos` (PHP 1 = 100 centavos) and durations in `seconds`.

pub fn prepaid_seconds_for_pesos(pesos: i64, seconds_per_peso: i64) -> i64 {
    if pesos <= 0 || seconds_per_peso <= 0 {
        return 0;
    }
    pesos.saturating_mul(seconds_per_peso)
}

#[allow(dead_code)]
pub fn prepaid_seconds_for_centavos(centavos: i64, seconds_per_peso: i64) -> i64 {
    if centavos <= 0 || seconds_per_peso <= 0 {
        return 0;
    }
    centavos.saturating_mul(seconds_per_peso) / 100
}

/// Computes whole-peso cost (ceiling) for a given number of minutes at `seconds_per_peso`.
pub fn pesos_for_minutes(minutes: i64, seconds_per_peso: i64) -> i64 {
    if minutes <= 0 || seconds_per_peso <= 0 {
        return 0;
    }
    let seconds = minutes.saturating_mul(60);
    (seconds + seconds_per_peso - 1) / seconds_per_peso
}

/// Open Time ceiling rounding:
/// Default PHP 1 = 6 minutes (360s):
///   0s -> PHP 0
///   1s..=360s -> PHP 1
///   361s..=720s -> PHP 2
///   3600s (60 min) -> PHP 10
///   3660s (61 min) -> PHP 11
pub fn open_time_billable_pesos(elapsed_seconds: i64, seconds_per_peso: i64, min_open_pesos: i64) -> i64 {
    if elapsed_seconds <= 0 || seconds_per_peso <= 0 {
        return 0;
    }
    let raw_pesos = (elapsed_seconds + seconds_per_peso - 1) / seconds_per_peso;
    raw_pesos.max(min_open_pesos.max(0))
}

pub fn open_time_billable_centavos(elapsed_seconds: i64, seconds_per_peso: i64, min_open_pesos: i64) -> i64 {
    open_time_billable_pesos(elapsed_seconds, seconds_per_peso, min_open_pesos).saturating_mul(100)
}

/// Active Open Time session billable pesos (includes starting minimum floor even at `elapsed_seconds == 0`,
/// so a session with Min ₱5 starts at ₱5 immediately and only climbs above ₱5 once usage exceeds ₱5 worth of time).
/// Accidental starts can still be voided at ₱0 during the Cancel Grace window.
pub fn open_time_session_billable_pesos(
    elapsed_seconds: i64,
    seconds_per_peso: i64,
    min_open_pesos: i64,
) -> i64 {
    if seconds_per_peso <= 0 {
        return 0;
    }
    let floor = min_open_pesos.max(0);
    if elapsed_seconds <= 0 {
        return floor;
    }
    let raw_pesos = (elapsed_seconds + seconds_per_peso - 1) / seconds_per_peso;
    raw_pesos.max(floor)
}

pub fn open_time_session_billable_centavos(
    elapsed_seconds: i64,
    seconds_per_peso: i64,
    min_open_pesos: i64,
) -> i64 {
    open_time_session_billable_pesos(elapsed_seconds, seconds_per_peso, min_open_pesos)
        .saturating_mul(100)
}

/// Returns how many whole minutes the starting minimum Open Time charge covers before the bill climbs.
pub fn open_time_included_minutes(seconds_per_peso: i64, min_open_pesos: i64) -> i64 {
    if seconds_per_peso <= 0 || min_open_pesos <= 0 {
        return 0;
    }
    min_open_pesos.saturating_mul(seconds_per_peso) / 60
}

pub fn can_void_in_cancel_grace(elapsed_seconds: i64, cancel_grace_seconds: i64) -> bool {
    cancel_grace_seconds > 0 && elapsed_seconds <= cancel_grace_seconds
}

pub fn member_max_playable_seconds(balance_centavos: i64, seconds_per_peso: i64) -> i64 {
    let whole_pesos = balance_centavos / 100;
    if whole_pesos <= 0 || seconds_per_peso <= 0 {
        return 0;
    }
    whole_pesos.saturating_mul(seconds_per_peso)
}

pub fn member_accrued_deduction_centavos(elapsed_seconds: i64, seconds_per_peso: i64) -> i64 {
    if elapsed_seconds <= 0 || seconds_per_peso <= 0 {
        return 0;
    }
    let pesos = (elapsed_seconds + seconds_per_peso - 1) / seconds_per_peso;
    pesos.saturating_mul(100)
}

/// Fair Cafe Prepaid Early-Refund Formula (anti-cheat, pure integer floor):
/// 1. Only paid Guest Prepaid sessions (`paid_centavos > 0`) are eligible (Free Comp ₱0, Vouchers,
///    Promo codes, and Shared-In sessions with `paid_centavos == 0` strictly return `0`).
/// 2. Caps eligible unused whole pesos to `min(remaining / rate_s, paid_centavos / 100)` BEFORE
///    applying `refund_percent` so redeeming free bonus promo minutes can NEVER inflate a cash refund.
/// 3. Rounds strictly DOWN to whole pesos (`(eligible * refund_pct) / 100`).
///    Example at default `50%` & `₱1 = 6m (360s)`:
///      - `< 12m` left -> `₱0` (non-refundable)
///      - `12m..=23m` left -> `₱1`
///      - `30m` (`₱5` face) left -> `₱2`
///      - `60m` (`₱10` face) left -> `₱5`
pub fn prepaid_max_refund_pesos(
    remaining_seconds: i64,
    rate_seconds_per_peso: i64,
    paid_centavos: i64,
    refund_percent: i64,
) -> i64 {
    let pct = refund_percent.clamp(0, 100);
    if pct == 0 || remaining_seconds <= 0 || rate_seconds_per_peso <= 0 || paid_centavos <= 0 {
        return 0;
    }
    let unused_whole_pesos = remaining_seconds / rate_seconds_per_peso;
    let paid_whole_pesos = paid_centavos / 100;
    let eligible_pesos = unused_whole_pesos.min(paid_whole_pesos);
    if eligible_pesos <= 0 {
        return 0;
    }
    (eligible_pesos.saturating_mul(pct)) / 100
}

pub fn prepaid_max_refund_centavos(
    remaining_seconds: i64,
    rate_seconds_per_peso: i64,
    paid_centavos: i64,
    refund_percent: i64,
) -> i64 {
    prepaid_max_refund_pesos(
        remaining_seconds,
        rate_seconds_per_peso,
        paid_centavos,
        refund_percent,
    )
    .saturating_mul(100)
}

pub fn format_rate_summary(seconds_per_peso: i64) -> String {
    let mins = seconds_per_peso / 60;
    let secs = seconds_per_peso % 60;
    if secs == 0 {
        format!("₱1 = {mins} min (₱10 = {} min)", mins * 10)
    } else {
        format!("₱1 = {mins}m {secs}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_rate_open_time_ceiling_rounding() {
        // Default PHP 1 = 6 min = 360s, min PHP 1
        assert_eq!(open_time_billable_pesos(0, 360, 1), 0);
        assert_eq!(open_time_billable_pesos(1, 360, 1), 1);
        assert_eq!(open_time_billable_pesos(359, 360, 1), 1);
        assert_eq!(open_time_billable_pesos(360, 360, 1), 1);
        assert_eq!(open_time_billable_pesos(361, 360, 1), 2);
        assert_eq!(open_time_billable_pesos(720, 360, 1), 2);
        assert_eq!(open_time_billable_pesos(3600, 360, 1), 10); // 60 min = PHP 10
        assert_eq!(open_time_billable_pesos(3660, 360, 1), 11); // 61 min = PHP 11
        assert_eq!(open_time_billable_pesos(7201, 360, 1), 21);
    }

    #[test]
    fn min_charge_and_custom_rate() {
        assert_eq!(open_time_billable_pesos(120, 360, 5), 5);
        assert_eq!(open_time_billable_pesos(240, 240, 1), 1); // PHP 1 = 4 min
        assert_eq!(open_time_billable_pesos(241, 240, 1), 2);
        assert_eq!(open_time_billable_pesos(3600, 240, 1), 15);
    }

    #[test]
    fn open_time_starting_minimum_floor_and_climb() {
        // PHP 1 = 6 min (360s), Min starting charge = PHP 5 (covers 0..=30 min)
        assert_eq!(open_time_included_minutes(360, 5), 30);
        assert_eq!(open_time_session_billable_pesos(0, 360, 5), 5);
        assert_eq!(open_time_session_billable_pesos(1, 360, 5), 5);
        assert_eq!(open_time_session_billable_pesos(600, 360, 5), 5);   // 10m -> still PHP 5
        assert_eq!(open_time_session_billable_pesos(1800, 360, 5), 5);  // 30m -> still PHP 5
        assert_eq!(open_time_session_billable_pesos(1801, 360, 5), 6);  // 30m 01s -> climbs to PHP 6
        assert_eq!(open_time_session_billable_pesos(2160, 360, 5), 6);  // 36m -> PHP 6
        assert_eq!(open_time_session_billable_pesos(2161, 360, 5), 7);  // 36m 01s -> PHP 7
        assert_eq!(open_time_session_billable_pesos(3600, 360, 5), 10); // 60m -> PHP 10
        assert_eq!(open_time_session_billable_pesos(3660, 360, 5), 11); // 61m -> PHP 11
        // Custom min PHP 10 (covers first 60m)
        assert_eq!(open_time_included_minutes(360, 10), 60);
        assert_eq!(open_time_session_billable_pesos(3000, 360, 10), 10);
        assert_eq!(open_time_session_billable_pesos(3601, 360, 10), 11);
    }

    #[test]
    fn prepaid_refund_policy_floor_and_anti_cheat_caps() {
        // Default 50% at ₱1 = 6 min (360s)
        assert_eq!(prepaid_max_refund_pesos(0, 360, 1000, 50), 0);
        assert_eq!(prepaid_max_refund_pesos(660, 360, 1000, 50), 0);   // 11m (< 2 whole pesos) -> ₱0
        assert_eq!(prepaid_max_refund_pesos(720, 360, 1000, 50), 1);   // 12m (₱2 face) -> ₱1
        assert_eq!(prepaid_max_refund_pesos(1800, 360, 1000, 50), 2);  // 30m (₱5 face) -> ₱2
        assert_eq!(prepaid_max_refund_pesos(3600, 360, 1000, 50), 5);  // 60m (₱10 face) -> ₱5
        assert_eq!(prepaid_max_refund_centavos(1800, 360, 1000, 50), 200);

        // Anti-cheat: Free Comp ₱0 / Voucher / Promo / Shared-in (paid_centavos = 0) -> strictly ₱0
        assert_eq!(prepaid_max_refund_pesos(7200, 360, 0, 50), 0);

        // Anti-cheat: Paid ₱5 (30m) + free +60m promo code (= 90m / ₱15 remaining)
        // Must cap eligible unused pesos to ₱5 paid BEFORE applying 50% -> max ₱2 (NOT ₱5!)
        assert_eq!(prepaid_max_refund_pesos(5400, 360, 500, 50), 2);

        // Policy 0% disables refunds completely
        assert_eq!(prepaid_max_refund_pesos(3600, 360, 2000, 0), 0);
    }

    #[test]
    fn prepaid_and_member_math() {
        assert_eq!(prepaid_seconds_for_pesos(1, 360), 360);
        assert_eq!(prepaid_seconds_for_pesos(10, 360), 3600);
        assert_eq!(prepaid_seconds_for_centavos(2500, 360), 9000);
        assert_eq!(pesos_for_minutes(60, 360), 10);
        assert_eq!(pesos_for_minutes(61, 360), 11);
        assert_eq!(member_max_playable_seconds(1050, 360), 3600);
        assert_eq!(member_accrued_deduction_centavos(3660, 360), 1100);
        assert!(can_void_in_cancel_grace(30, 30));
        assert!(!can_void_in_cancel_grace(31, 30));
    }
}
