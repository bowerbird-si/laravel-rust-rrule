#![no_main]

use laravel_rust_rrule_core::{Limits, RSet, create_from_rfc_string_with_limits};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };
    let limits = Limits::strict().with_max_occurrences(16).with_max_steps(2_000);
    if let Ok(rset) = RSet::parse_with_limits(input, None, limits) {
        let _ = rset.get_occurrences(Some(8));
    }
    let _ = create_from_rfc_string_with_limits(input, false, limits);
});
