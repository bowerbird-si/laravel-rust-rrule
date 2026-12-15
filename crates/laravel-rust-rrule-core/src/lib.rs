//! Framework-free Rust port of [`rlanvin/php-rrule`](https://github.com/rlanvin/php-rrule)
//! v3.0.0: RFC 5545 recurrence rules (`RRule`), recurrence sets (`RSet`), and localized
//! human-readable formatting across all 18 upstream locales. Community package, not affiliated
//! with Laravel.
//!
//! # Quick start
//!
//! ```
//! use laravel_rust_rrule_core::{HumanReadableOptions, RRule};
//!
//! let rule = RRule::parse("DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=3")?;
//! let dates = rule.get_occurrences(None)?;
//! assert_eq!(dates.len(), 3);
//! assert_eq!(
//!     rule.human_readable(&HumanReadableOptions::new().locale("en"))?,
//!     "daily, starting from 2026-01-01 09:00:00, 3 times"
//! );
//! # Ok::<(), laravel_rust_rrule_core::RRuleError>(())
//! ```

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod error;
mod human;
mod i18n_data;
mod limits;
mod parser;
mod rrule;
mod rset;
mod types;
mod tzdata_generated;

pub use error::RRuleError;
pub use human::{HumanReadableOptions, LocaleCatalog, LocaleOverride, TemplateValue, builtin_locales};
pub use i18n_data::{UPSTREAM_I18N_COMMIT, UPSTREAM_I18N_VERSION};
pub use limits::{
    DEFAULT_MAX_DATES_PER_SET, DEFAULT_MAX_INPUT_BYTES, DEFAULT_MAX_LINES, DEFAULT_MAX_LIST_ITEMS,
    DEFAULT_MAX_NESTING_DEPTH, DEFAULT_MAX_OCCURRENCES, DEFAULT_MAX_PARTS_PER_LINE,
    DEFAULT_MAX_RULES_PER_SET, DEFAULT_MAX_STEPS, DEFAULT_MAX_TIMESET_SIZE, DEFAULT_MAX_YEAR,
    DEFAULT_MIN_YEAR, Limits,
};
pub use parser::{
    RfcLine, create_from_rfc_string, create_from_rfc_string_with_limits, parse_date,
    parse_date_with_timezone, parse_exdate_line, parse_line, parse_rdate_line, parse_rrule_parts,
    parse_timestamp, parse_timezone,
};
pub use rrule::{RRule, RRuleIter};
pub use rset::{RSet, RSetIter, RSetRule};
pub use types::{ByWeekday, Frequency, ParsedRecurrence, RRuleParts, Recurrence, Weekday};

/// Re-exported `jiff::ZonedDateTime` and `jiff::tz::TimeZone` types used across the recurrence API.
pub use jiff::ZonedDateTime;
pub use jiff::tz::TimeZone;
