#![no_main]

use laravel_rust_rrule_core::{Limits, RRule};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };
    let limits = Limits::strict().with_max_occurrences(16).with_max_steps(2_000);
    if let Ok(rule) = RRule::parse_with_limits(input, None, limits) {
        let _ = rule.rfc_string(true);
        let _ = rule.rfc_string(false);
        let _ = rule.get_occurrences(Some(8));
        let _ = rule.occurs_at(rule.dtstart());
    }
});
