#![no_main]

use laravel_rust_rrule_core::{HumanReadableOptions, Limits, RRule};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };
    let (locale, rule_str) = input.split_once('\n').unwrap_or(("en", input));
    let limits = Limits::strict().with_max_occurrences(8).with_max_steps(1_000);
    if let Ok(rule) = RRule::parse_with_limits(rule_str, None, limits) {
        let opts = HumanReadableOptions::new().locale(locale).fallback(None::<&str>);
        let _ = rule.human_readable(&opts);
    }
});
