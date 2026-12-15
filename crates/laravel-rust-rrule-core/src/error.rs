//! Error types for `laravel-rust-rrule-core`.

use thiserror::Error;

/// Errors returned when parsing, validating, expanding, querying, or formatting recurrence rules.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum RRuleError {
    /// Input exceeded a configured structural limit (bytes, lines, parts, list items, or set size).
    #[error("input limit exceeded for {kind}: {actual} > {limit}")]
    InputLimitExceeded {
        /// Which structural limit was exceeded.
        kind: &'static str,
        /// Observed size or count.
        actual: usize,
        /// Configured upper bound.
        limit: usize,
    },

    /// Recurrence set nesting depth exceeded [`crate::Limits::max_nesting_depth`].
    #[error("recurrence set nesting depth {depth} exceeds limit {limit}")]
    NestingDepthExceeded {
        /// Observed nesting depth.
        depth: usize,
        /// Configured maximum depth.
        limit: usize,
    },

    /// Iteration or search exceeded [`crate::Limits::max_steps`].
    #[error("iteration step limit exceeded ({limit} steps)")]
    StepLimitExceeded {
        /// Configured step limit.
        limit: usize,
    },

    /// Expansion exceeded [`crate::Limits::max_occurrences`].
    #[error("occurrence limit exceeded ({limit} occurrences)")]
    OccurrenceLimitExceeded {
        /// Configured occurrence limit.
        limit: usize,
    },

    /// The `BYHOUR` × `BYMINUTE` × `BYSECOND` timeset exceeded [`crate::Limits::max_timeset_size`].
    #[error("timeset size {actual} exceeds limit {limit}")]
    TimesetLimitExceeded {
        /// Calculated timeset size.
        actual: usize,
        /// Configured maximum timeset size.
        limit: usize,
    },

    /// RFC 5545 syntax error while parsing a line, property, or parameter.
    #[error("invalid RFC 5545 syntax: {0}")]
    InvalidSyntax(String),

    /// Semantic validation error in a rule part (`FREQ`, `INTERVAL`, `BYxxx`, `UNTIL`, `COUNT`, etc.).
    #[error("invalid rule: {0}")]
    InvalidRule(String),

    /// Date or date-time string could not be parsed.
    #[error("invalid date: {0}")]
    InvalidDate(String),

    /// Timezone identifier could not be resolved to an IANA timezone or offset.
    #[error("invalid timezone: {0}")]
    InvalidTimeZone(String),

    /// An unbounded operation (`get_occurrences` without limit, `count`, or open-ended
    /// `get_occurrences_between`) was called on an infinite rule or set.
    #[error("cannot perform unbounded operation on an infinite recurrence rule or set")]
    InfiniteRule,

    /// An invalid query argument (such as a zero or non-positive 1-based index, or negative limit).
    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    /// Date arithmetic went outside the configured year range (`min_year..=max_year`).
    #[error("date out of supported range ({min_year}..={max_year})")]
    DateOutOfRange {
        /// Minimum allowed year.
        min_year: i16,
        /// Maximum allowed year.
        max_year: i16,
    },

    /// Locale tag is malformed or no matching translation catalog was found.
    #[error("locale error: {0}")]
    Locale(String),
}
