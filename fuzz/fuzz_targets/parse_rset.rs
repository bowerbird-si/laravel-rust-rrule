#![no_main]

use laravel_rust_rrule_core::{Limits, RSet, create_from_rfc_string_with_limits, parse_date};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };
    let limits = Limits::strict().with_max_occurrences(16).with_max_steps(2_000);
    if let Ok(rset) = RSet::parse_with_limits(input, None, limits) {
        let occs = rset.get_occurrences(Some(8)).unwrap_or_default();
        let _ = rset.get(3);
        let _ = rset.count();
        if let (Some(first), Some(last)) = (occs.first(), occs.last()) {
            let _ = rset.get_occurrences_between(Some(first), Some(last), Some(8));
            let _ = rset.occurs_at(last);
        } else if let Ok(probe) = parse_date("2026-06-15 12:00:00Z") {
            let _ = rset.occurs_at(&probe);
            let _ = rset.get_occurrences_between(None, Some(&probe), Some(8));
        }
    }
    let _ = create_from_rfc_string_with_limits(input, false, limits);
});
