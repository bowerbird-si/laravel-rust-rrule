//! Rust port of [`rlanvin/php-rrule`](https://github.com/rlanvin/php-rrule) v3.0.0 for
//! [Laravel for Rust](https://github.com/laravel/rust-framework): RFC 5545 recurrence rules
//! (`RRule`), recurrence sets (`RSet`), localized human-readable descriptions across all 18
//! upstream locales, plus Laravel service provider and validation rules. Community package, not
//! affiliated with Laravel.
//!
//! # Quick start
//!
//! ```
//! use laravel_rust_rrule::{HumanReadableOptions, RRule};
//!
//! let rule = RRule::parse("DTSTART:20260101T090000Z\nRRULE:FREQ=WEEKLY;BYDAY=MO,FR;COUNT=4")?;
//! assert_eq!(rule.get_occurrences(None)?.len(), 4);
//! assert_eq!(
//!     rule.human_readable(&HumanReadableOptions::new().locale("en").include_start(false))?,
//!     "weekly on Monday and Friday, 4 times"
//! );
//! # Ok::<(), laravel_rust_rrule::RRuleError>(())
//! ```

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod config;
mod provider;
mod rule;
mod service;

pub use config::RRuleConfig;
pub use laravel_rust_rrule_core as core;
pub use laravel_rust_rrule_core::{
    ByWeekday, DEFAULT_MAX_DATES_PER_SET, DEFAULT_MAX_INPUT_BYTES, DEFAULT_MAX_LINES, DEFAULT_MAX_LIST_ITEMS,
    DEFAULT_MAX_NESTING_DEPTH, DEFAULT_MAX_OCCURRENCES, DEFAULT_MAX_PARTS_PER_LINE,
    DEFAULT_MAX_RULES_PER_SET, DEFAULT_MAX_STEPS, DEFAULT_MAX_TIMESET_SIZE, DEFAULT_MAX_YEAR,
    DEFAULT_MIN_YEAR, Frequency, HumanReadableOptions, Limits, LocaleCatalog, LocaleOverride,
    ParsedRecurrence, RRule, RRuleError, RRuleIter, RRuleParts, RSet, RSetIter, RSetRule, Recurrence,
    RfcLine, TemplateValue, TimeZone, UPSTREAM_I18N_COMMIT, UPSTREAM_I18N_VERSION, Weekday, ZonedDateTime,
    builtin_locales, create_from_rfc_string, create_from_rfc_string_with_limits, parse_date,
    parse_date_with_timezone, parse_exdate_line, parse_line, parse_rdate_line, parse_rrule_parts,
    parse_timestamp, parse_timezone,
};
pub use provider::RRuleServiceProvider;
pub use rule::{DEFAULT_RRULE_VALIDATION_MESSAGE, DEFAULT_RSET_VALIDATION_MESSAGE, ValidRRule, ValidRSet};
pub use service::RRuleService;

/// Returns the version of this crate.
///
/// ```
/// assert!(!laravel_rust_rrule::version().is_empty());
/// ```
#[must_use]
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_set() {
        assert_eq!(super::version(), env!("CARGO_PKG_VERSION"));
    }
}
