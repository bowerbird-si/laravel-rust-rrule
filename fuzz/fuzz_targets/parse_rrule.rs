#![no_main]

use laravel_rust_rrule_core::{Limits, RRule, parse_date, parse_timezone};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };
    let _ = parse_date(input);
    let _ = parse_timezone(input);
    let limits = Limits::strict().with_max_occurrences(16).with_max_steps(2_000);
    if let Ok(rule) = RRule::parse_with_limits(input, None, limits) {
        let _ = rule.rfc_string(true);
        let _ = rule.rfc_string(false);
        let occs = rule.get_occurrences(Some(8)).unwrap_or_default();
        let _ = rule.occurs_at(rule.dtstart());
        let _ = rule.get(3);
        let _ = rule.count();
        if let (Some(first), Some(last)) = (occs.first(), occs.last()) {
            let _ = rule.get_occurrences_between(Some(first), Some(last), Some(8));
            let _ = rule.occurs_at(last);
        } else if let Ok(probe) = parse_date("2026-06-15 12:00:00Z") {
            let _ = rule.occurs_at(&probe);
            let _ = rule.get_occurrences_between(Some(rule.dtstart()), Some(&probe), Some(8));
        }
    }
});
