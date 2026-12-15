//! Security and resource limits for parsing and expanding untrusted recurrence rules.

/// Default maximum input byte length accepted when parsing an RFC 5545 string (64 KiB).
pub const DEFAULT_MAX_INPUT_BYTES: usize = 65_536;
/// Default maximum number of lines accepted in an RFC 5545 string.
pub const DEFAULT_MAX_LINES: usize = 1_024;
/// Default maximum number of semicolon-separated key=value parts in one `RRULE`/`EXRULE` line.
pub const DEFAULT_MAX_PARTS_PER_LINE: usize = 64;
/// Default maximum number of comma-separated items in a `BYxxx`, `RDATE`, or `EXDATE` list.
pub const DEFAULT_MAX_LIST_ITEMS: usize = 1_024;
/// Default maximum number of `RRULE` or `EXRULE` entries in a single [`crate::RSet`].
pub const DEFAULT_MAX_RULES_PER_SET: usize = 64;
/// Default maximum number of `RDATE` or `EXDATE` entries in a single [`crate::RSet`].
pub const DEFAULT_MAX_DATES_PER_SET: usize = 4_096;
/// Default maximum nesting depth for [`crate::RSet`] inside [`crate::RSet`].
pub const DEFAULT_MAX_NESTING_DEPTH: usize = 8;
/// Default maximum Cartesian size of the daily `timeset` (`BYHOUR` × `BYMINUTE` × `BYSECOND`).
pub const DEFAULT_MAX_TIMESET_SIZE: usize = 10_000;
/// Default maximum occurrences returned by a single materializing query or `count()`.
pub const DEFAULT_MAX_OCCURRENCES: usize = 100_000;
/// Default maximum internal iteration/filtering steps before aborting with
/// [`crate::RRuleError::StepLimitExceeded`].
pub const DEFAULT_MAX_STEPS: usize = 1_000_000;
/// Default minimum calendar year allowed during parsing and expansion.
pub const DEFAULT_MIN_YEAR: i16 = 1;
/// Default maximum calendar year allowed during parsing and expansion.
pub const DEFAULT_MAX_YEAR: i16 = 9_998;

/// Resource and security bounds applied during parsing, validation, and recurrence expansion.
///
/// Construct with [`Limits::default`] (general-purpose safe defaults) or [`Limits::strict`]
/// (tighter limits suited for synchronous web requests), and customize with builder methods.
///
/// ```
/// use laravel_rust_rrule_core::Limits;
///
/// let limits = Limits::strict().with_max_occurrences(500);
/// assert_eq!(limits.max_occurrences(), 500);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    max_input_bytes: usize,
    max_lines: usize,
    max_parts_per_line: usize,
    max_list_items: usize,
    max_rules_per_set: usize,
    max_dates_per_set: usize,
    max_nesting_depth: usize,
    max_timeset_size: usize,
    max_occurrences: usize,
    max_steps: usize,
    min_year: i16,
    max_year: i16,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input_bytes: DEFAULT_MAX_INPUT_BYTES,
            max_lines: DEFAULT_MAX_LINES,
            max_parts_per_line: DEFAULT_MAX_PARTS_PER_LINE,
            max_list_items: DEFAULT_MAX_LIST_ITEMS,
            max_rules_per_set: DEFAULT_MAX_RULES_PER_SET,
            max_dates_per_set: DEFAULT_MAX_DATES_PER_SET,
            max_nesting_depth: DEFAULT_MAX_NESTING_DEPTH,
            max_timeset_size: DEFAULT_MAX_TIMESET_SIZE,
            max_occurrences: DEFAULT_MAX_OCCURRENCES,
            max_steps: DEFAULT_MAX_STEPS,
            min_year: DEFAULT_MIN_YEAR,
            max_year: DEFAULT_MAX_YEAR,
        }
    }
}

impl Limits {
    /// Returns tighter limits suitable for synchronous HTTP handlers handling untrusted input.
    #[must_use]
    pub const fn strict() -> Self {
        Self {
            max_input_bytes: 8_192,
            max_lines: 128,
            max_parts_per_line: 32,
            max_list_items: 128,
            max_rules_per_set: 16,
            max_dates_per_set: 512,
            max_nesting_depth: 4,
            max_timeset_size: 1_440,
            max_occurrences: 5_000,
            max_steps: 100_000,
            min_year: 1900,
            max_year: 2200,
        }
    }

    /// Maximum input length in bytes.
    #[must_use]
    pub const fn max_input_bytes(&self) -> usize {
        self.max_input_bytes
    }

    /// Sets the maximum input length in bytes.
    #[must_use]
    pub const fn with_max_input_bytes(mut self, value: usize) -> Self {
        self.max_input_bytes = value;
        self
    }

    /// Maximum number of lines in an RFC 5545 block.
    #[must_use]
    pub const fn max_lines(&self) -> usize {
        self.max_lines
    }

    /// Sets the maximum number of lines in an RFC 5545 block.
    #[must_use]
    pub const fn with_max_lines(mut self, value: usize) -> Self {
        self.max_lines = value;
        self
    }

    /// Maximum number of key=value parts in a single `RRULE`/`EXRULE` line.
    #[must_use]
    pub const fn max_parts_per_line(&self) -> usize {
        self.max_parts_per_line
    }

    /// Sets the maximum number of key=value parts in a single `RRULE`/`EXRULE` line.
    #[must_use]
    pub const fn with_max_parts_per_line(mut self, value: usize) -> Self {
        self.max_parts_per_line = value;
        self
    }

    /// Maximum number of comma-separated items in a `BYxxx`, `RDATE`, or `EXDATE` list.
    #[must_use]
    pub const fn max_list_items(&self) -> usize {
        self.max_list_items
    }

    /// Sets the maximum number of comma-separated items in a list.
    #[must_use]
    pub const fn with_max_list_items(mut self, value: usize) -> Self {
        self.max_list_items = value;
        self
    }

    /// Maximum number of inclusion or exclusion rules in one [`crate::RSet`].
    #[must_use]
    pub const fn max_rules_per_set(&self) -> usize {
        self.max_rules_per_set
    }

    /// Sets the maximum number of inclusion or exclusion rules in one [`crate::RSet`].
    #[must_use]
    pub const fn with_max_rules_per_set(mut self, value: usize) -> Self {
        self.max_rules_per_set = value;
        self
    }

    /// Maximum number of `RDATE` or `EXDATE` entries in one [`crate::RSet`].
    #[must_use]
    pub const fn max_dates_per_set(&self) -> usize {
        self.max_dates_per_set
    }

    /// Sets the maximum number of `RDATE` or `EXDATE` entries in one [`crate::RSet`].
    #[must_use]
    pub const fn with_max_dates_per_set(mut self, value: usize) -> Self {
        self.max_dates_per_set = value;
        self
    }

    /// Maximum nesting depth of nested [`crate::RSet`] instances.
    #[must_use]
    pub const fn max_nesting_depth(&self) -> usize {
        self.max_nesting_depth
    }

    /// Sets the maximum nesting depth of nested [`crate::RSet`] instances.
    #[must_use]
    pub const fn with_max_nesting_depth(mut self, value: usize) -> Self {
        self.max_nesting_depth = value;
        self
    }

    /// Maximum size of the Cartesian `BYHOUR` × `BYMINUTE` × `BYSECOND` timeset.
    #[must_use]
    pub const fn max_timeset_size(&self) -> usize {
        self.max_timeset_size
    }

    /// Sets the maximum size of the Cartesian timeset.
    #[must_use]
    pub const fn with_max_timeset_size(mut self, value: usize) -> Self {
        self.max_timeset_size = value;
        self
    }

    /// Maximum number of occurrences collected or counted in one operation.
    #[must_use]
    pub const fn max_occurrences(&self) -> usize {
        self.max_occurrences
    }

    /// Sets the maximum number of occurrences collected or counted in one operation.
    #[must_use]
    pub const fn with_max_occurrences(mut self, value: usize) -> Self {
        self.max_occurrences = value;
        self
    }

    /// Maximum number of internal iteration steps per query or iterator lifetime.
    #[must_use]
    pub const fn max_steps(&self) -> usize {
        self.max_steps
    }

    /// Sets the maximum number of internal iteration steps.
    #[must_use]
    pub const fn with_max_steps(mut self, value: usize) -> Self {
        self.max_steps = value;
        self
    }

    /// Minimum calendar year permitted during parsing and expansion.
    #[must_use]
    pub const fn min_year(&self) -> i16 {
        self.min_year
    }

    /// Maximum calendar year permitted during parsing and expansion.
    #[must_use]
    pub const fn max_year(&self) -> i16 {
        self.max_year
    }

    /// Sets the inclusive allowed year range (clamped to `-9998..=9998`).
    #[must_use]
    pub const fn with_year_range(mut self, min_year: i16, max_year: i16) -> Self {
        let clamped_min = if min_year < -9_998 {
            -9_998
        } else if min_year > 9_998 {
            9_998
        } else {
            min_year
        };
        let clamped_max = if max_year < clamped_min {
            clamped_min
        } else if max_year > 9_998 {
            9_998
        } else {
            max_year
        };
        self.min_year = clamped_min;
        self.max_year = clamped_max;
        self
    }
}
