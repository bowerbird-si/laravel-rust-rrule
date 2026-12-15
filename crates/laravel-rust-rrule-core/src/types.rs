//! Core domain types for RFC 5545 recurrence rules.

use std::fmt;
use std::str::FromStr;

use jiff::ZonedDateTime;

use crate::error::RRuleError;
use crate::parser::bounded_snippet;
use crate::{RRule, RSet};

/// Recurrence frequency (`FREQ` rule part, matching PHP's `RRule::YEARLY` through
/// `RRule::SECONDLY` constants).
///
/// Ordering follows PHP's integer scale: `Yearly` (1) < `Monthly` (2) < `Weekly` (3) <
/// `Daily` (4) < `Hourly` (5) < `Minutely` (6) < `Secondly` (7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
#[repr(u8)]
pub enum Frequency {
    /// Yearly recurrence (`RRule::YEARLY = 1`).
    Yearly = 1,
    /// Monthly recurrence (`RRule::MONTHLY = 2`).
    Monthly = 2,
    /// Weekly recurrence (`RRule::WEEKLY = 3`).
    Weekly = 3,
    /// Daily recurrence (`RRule::DAILY = 4`).
    Daily = 4,
    /// Hourly recurrence (`RRule::HOURLY = 5`).
    Hourly = 5,
    /// Minutely recurrence (`RRule::MINUTELY = 6`).
    Minutely = 6,
    /// Secondly recurrence (`RRule::SECONDLY = 7`).
    Secondly = 7,
}

impl Frequency {
    /// All supported frequencies in PHP `RRule::FREQUENCIES` order.
    pub const ALL: [Self; 7] = [
        Self::Secondly,
        Self::Minutely,
        Self::Hourly,
        Self::Daily,
        Self::Weekly,
        Self::Monthly,
        Self::Yearly,
    ];

    /// Parses an RFC 5545 frequency token (case-insensitive).
    pub fn from_rfc_name(value: &str) -> Result<Self, RRuleError> {
        match value.trim().to_ascii_uppercase().as_str() {
            "YEARLY" => Ok(Self::Yearly),
            "MONTHLY" => Ok(Self::Monthly),
            "WEEKLY" => Ok(Self::Weekly),
            "DAILY" => Ok(Self::Daily),
            "HOURLY" => Ok(Self::Hourly),
            "MINUTELY" => Ok(Self::Minutely),
            "SECONDLY" => Ok(Self::Secondly),
            _ => Err(RRuleError::InvalidRule(format!(
                "invalid FREQ value: {:?}",
                bounded_snippet(value)
            ))),
        }
    }

    /// Converts PHP's numeric `RRule::YEARLY` (1) .. `RRule::SECONDLY` (7) constant.
    pub fn from_php_int(value: i64) -> Result<Self, RRuleError> {
        match value {
            1 => Ok(Self::Yearly),
            2 => Ok(Self::Monthly),
            3 => Ok(Self::Weekly),
            4 => Ok(Self::Daily),
            5 => Ok(Self::Hourly),
            6 => Ok(Self::Minutely),
            7 => Ok(Self::Secondly),
            _ => Err(RRuleError::InvalidRule(format!(
                "invalid numeric FREQ value: {value}"
            ))),
        }
    }

    /// Returns the PHP `RRule::*` integer code (`1` for `Yearly` .. `7` for `Secondly`).
    #[must_use]
    pub const fn as_php_int(self) -> u8 {
        self as u8
    }

    /// Returns the uppercase RFC 5545 token (`"YEARLY"`, `"DAILY"`, etc.).
    #[must_use]
    pub const fn as_rfc_str(self) -> &'static str {
        match self {
            Self::Yearly => "YEARLY",
            Self::Monthly => "MONTHLY",
            Self::Weekly => "WEEKLY",
            Self::Daily => "DAILY",
            Self::Hourly => "HOURLY",
            Self::Minutely => "MINUTELY",
            Self::Secondly => "SECONDLY",
        }
    }

    /// Returns the lowercase frequency key used by `human_readable` locale catalogs.
    #[must_use]
    pub const fn as_i18n_key(self) -> &'static str {
        match self {
            Self::Yearly => "yearly",
            Self::Monthly => "monthly",
            Self::Weekly => "weekly",
            Self::Daily => "daily",
            Self::Hourly => "hourly",
            Self::Minutely => "minutely",
            Self::Secondly => "secondly",
        }
    }
}

impl fmt::Display for Frequency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_rfc_str())
    }
}

impl FromStr for Frequency {
    type Err = RRuleError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_rfc_name(s)
    }
}

/// ISO-8601 weekday (`MO` = 1 .. `SU` = 7), matching PHP's `RRule::WEEKDAYS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
#[repr(u8)]
pub enum Weekday {
    /// Monday (`MO`, 1).
    Monday = 1,
    /// Tuesday (`TU`, 2).
    Tuesday = 2,
    /// Wednesday (`WE`, 3).
    Wednesday = 3,
    /// Thursday (`TH`, 4).
    Thursday = 4,
    /// Friday (`FR`, 5).
    Friday = 5,
    /// Saturday (`SA`, 6).
    Saturday = 6,
    /// Sunday (`SU`, 7).
    Sunday = 7,
}

impl Weekday {
    /// All weekdays in ISO-8601 order (`MO`..`SU`).
    pub const ALL: [Self; 7] = [
        Self::Monday,
        Self::Tuesday,
        Self::Wednesday,
        Self::Thursday,
        Self::Friday,
        Self::Saturday,
        Self::Sunday,
    ];

    /// Parses a two-letter RFC 5545 weekday token (case-insensitive).
    pub fn from_rfc_name(value: &str) -> Result<Self, RRuleError> {
        match value.trim().to_ascii_uppercase().as_str() {
            "MO" => Ok(Self::Monday),
            "TU" => Ok(Self::Tuesday),
            "WE" => Ok(Self::Wednesday),
            "TH" => Ok(Self::Thursday),
            "FR" => Ok(Self::Friday),
            "SA" => Ok(Self::Saturday),
            "SU" => Ok(Self::Sunday),
            _ => Err(RRuleError::InvalidRule(format!(
                "invalid weekday value: {:?}",
                bounded_snippet(value)
            ))),
        }
    }

    /// Returns the uppercase two-letter RFC 5545 token (`"MO"`..`"SU"`).
    #[must_use]
    pub const fn as_rfc_str(self) -> &'static str {
        match self {
            Self::Monday => "MO",
            Self::Tuesday => "TU",
            Self::Wednesday => "WE",
            Self::Thursday => "TH",
            Self::Friday => "FR",
            Self::Saturday => "SA",
            Self::Sunday => "SU",
        }
    }

    /// Returns the ISO-8601 weekday number (`1` = Monday .. `7` = Sunday).
    #[must_use]
    pub const fn iso_number(self) -> u8 {
        self as u8
    }

    /// Converts from a `jiff::civil::Weekday`.
    #[must_use]
    pub const fn from_jiff(day: jiff::civil::Weekday) -> Self {
        match day {
            jiff::civil::Weekday::Monday => Self::Monday,
            jiff::civil::Weekday::Tuesday => Self::Tuesday,
            jiff::civil::Weekday::Wednesday => Self::Wednesday,
            jiff::civil::Weekday::Thursday => Self::Thursday,
            jiff::civil::Weekday::Friday => Self::Friday,
            jiff::civil::Weekday::Saturday => Self::Saturday,
            jiff::civil::Weekday::Sunday => Self::Sunday,
        }
    }

    /// Converts to a `jiff::civil::Weekday`.
    #[must_use]
    pub const fn to_jiff(self) -> jiff::civil::Weekday {
        match self {
            Self::Monday => jiff::civil::Weekday::Monday,
            Self::Tuesday => jiff::civil::Weekday::Tuesday,
            Self::Wednesday => jiff::civil::Weekday::Wednesday,
            Self::Thursday => jiff::civil::Weekday::Thursday,
            Self::Friday => jiff::civil::Weekday::Friday,
            Self::Saturday => jiff::civil::Weekday::Saturday,
            Self::Sunday => jiff::civil::Weekday::Sunday,
        }
    }
}

impl fmt::Display for Weekday {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_rfc_str())
    }
}

impl FromStr for Weekday {
    type Err = RRuleError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_rfc_name(s)
    }
}

/// A `BYDAY` entry: either an unqualified weekday (e.g. `MO`) or an ordinal weekday
/// (e.g. `1FR`, `-2MO`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ByWeekday {
    weekday: Weekday,
    ordinal: Option<i8>,
}

impl ByWeekday {
    /// Creates an unqualified weekday (`MO`, `TU`, ...).
    #[must_use]
    pub const fn every(weekday: Weekday) -> Self {
        Self {
            weekday,
            ordinal: None,
        }
    }

    /// Creates an ordinal weekday (e.g. `1FR` or `-2MO`).
    ///
    /// Valid ordinals are `-53..=-1` and `1..=53`.
    pub fn nth(weekday: Weekday, ordinal: i8) -> Result<Self, RRuleError> {
        if ordinal == 0 || !(-53..=53).contains(&ordinal) {
            return Err(RRuleError::InvalidRule(format!(
                "invalid BYDAY ordinal: {ordinal} (must be -53..-1 or 1..53)"
            )));
        }
        Ok(Self {
            weekday,
            ordinal: Some(ordinal),
        })
    }

    /// Returns the weekday component.
    #[must_use]
    pub const fn weekday(self) -> Weekday {
        self.weekday
    }

    /// Returns the optional signed ordinal (`-53..=-1` or `1..=53`).
    #[must_use]
    pub const fn ordinal(self) -> Option<i8> {
        self.ordinal
    }
}

impl fmt::Display for ByWeekday {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(n) = self.ordinal {
            write!(f, "{n}{}", self.weekday)
        } else {
            write!(f, "{}", self.weekday)
        }
    }
}

impl FromStr for ByWeekday {
    type Err = RRuleError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim();
        if trimmed.len() < 2 {
            return Err(RRuleError::InvalidRule(format!(
                "invalid BYDAY value: {:?}",
                bounded_snippet(s)
            )));
        }
        let split_at = trimmed.len() - 2;
        if !trimmed.is_char_boundary(split_at) {
            return Err(RRuleError::InvalidRule(format!(
                "invalid BYDAY value: {:?}",
                bounded_snippet(s)
            )));
        }
        let (prefix, day_part) = trimmed.split_at(split_at);
        let weekday = Weekday::from_rfc_name(day_part)?;
        if prefix.is_empty() {
            return Ok(Self::every(weekday));
        }
        let bytes = prefix.as_bytes();
        let digits_start = usize::from(bytes[0] == b'+' || bytes[0] == b'-');
        if digits_start == bytes.len() || !bytes[digits_start..].iter().all(u8::is_ascii_digit) {
            return Err(RRuleError::InvalidRule(format!(
                "invalid BYDAY value: {:?}",
                bounded_snippet(s)
            )));
        }
        let n: i32 = prefix
            .parse()
            .map_err(|_| RRuleError::InvalidRule(format!("invalid BYDAY value: {:?}", bounded_snippet(s))))?;
        if n == 0 || !(-53..=53).contains(&n) {
            return Err(RRuleError::InvalidRule(format!(
                "invalid BYDAY value: {:?}",
                bounded_snippet(s)
            )));
        }
        Self::nth(weekday, n as i8)
    }
}

/// Structured rule parts for constructing an [`RRule`] without string serialization,
/// corresponding to PHP's associative array passed to `new RRule(array $parts)` and returned by
/// `RRule::getRule()`.
///
/// ```
/// use laravel_rust_rrule_core::{Frequency, RRule, RRuleParts, Weekday};
///
/// let parts = RRuleParts::new(Frequency::Weekly)
///     .interval(2)
///     .count(4)
///     .wkst(Weekday::Sunday)
///     .by_day([Weekday::Tuesday.into(), Weekday::Thursday.into()]);
/// let rule = RRule::from_parts(parts)?;
/// assert!(rule.is_finite());
/// # Ok::<(), laravel_rust_rrule_core::RRuleError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RRuleParts {
    /// Recurrence frequency (`FREQ`, required).
    pub freq: Frequency,
    /// Optional start date-time (`DTSTART`). When `None`, `RRule::from_parts` defaults to the
    /// current UTC time truncated to whole seconds.
    pub dtstart: Option<ZonedDateTime>,
    /// Optional inclusive end date-time (`UNTIL`). Mutually exclusive with `count`.
    pub until: Option<ZonedDateTime>,
    /// Optional occurrence count (`COUNT`, must be >= 1). Mutually exclusive with `until`.
    pub count: Option<usize>,
    /// Interval between recurrence periods (`INTERVAL`, defaults to `1`, must be >= 1).
    pub interval: u32,
    /// Week start day (`WKST`, defaults to [`Weekday::Monday`]).
    pub wkst: Weekday,
    /// Optional `BYSECOND` values (`0..=60`).
    pub by_second: Option<Vec<u8>>,
    /// Optional `BYMINUTE` values (`0..=59`).
    pub by_minute: Option<Vec<u8>>,
    /// Optional `BYHOUR` values (`0..=23`).
    pub by_hour: Option<Vec<u8>>,
    /// Optional `BYDAY` values.
    pub by_day: Option<Vec<ByWeekday>>,
    /// Optional `BYMONTHDAY` values (`-31..=-1` or `1..=31`).
    pub by_month_day: Option<Vec<i8>>,
    /// Optional `BYYEARDAY` values (`-366..=-1` or `1..=366`).
    pub by_year_day: Option<Vec<i16>>,
    /// Optional `BYWEEKNO` values (`-53..=-1` or `1..=53`).
    pub by_week_no: Option<Vec<i8>>,
    /// Optional `BYMONTH` values (`1..=12`).
    pub by_month: Option<Vec<u8>>,
    /// Optional `BYSETPOS` values (`-366..=-1` or `1..=366`).
    pub by_set_pos: Option<Vec<i16>>,
    /// Original raw `BYDAY` string tokens when parsed from an RFC string (preserves `+2TU` formatting
    /// in `rfc_string()`).
    pub(crate) raw_by_day_tokens: Option<Vec<String>>,
}

impl From<Weekday> for ByWeekday {
    fn from(value: Weekday) -> Self {
        Self::every(value)
    }
}

impl RRuleParts {
    /// Creates new rule parts with the given [`Frequency`], `interval = 1`, and `wkst = Monday`.
    #[must_use]
    pub const fn new(freq: Frequency) -> Self {
        Self {
            freq,
            dtstart: None,
            until: None,
            count: None,
            interval: 1,
            wkst: Weekday::Monday,
            by_second: None,
            by_minute: None,
            by_hour: None,
            by_day: None,
            by_month_day: None,
            by_year_day: None,
            by_week_no: None,
            by_month: None,
            by_set_pos: None,
            raw_by_day_tokens: None,
        }
    }

    /// Sets `DTSTART`.
    #[must_use]
    pub fn dtstart(mut self, dtstart: ZonedDateTime) -> Self {
        self.dtstart = Some(dtstart);
        self
    }

    /// Sets `UNTIL`.
    #[must_use]
    pub fn until(mut self, until: ZonedDateTime) -> Self {
        self.until = Some(until);
        self
    }

    /// Sets `COUNT`.
    #[must_use]
    pub const fn count(mut self, count: usize) -> Self {
        self.count = Some(count);
        self
    }

    /// Sets `INTERVAL`.
    #[must_use]
    pub const fn interval(mut self, interval: u32) -> Self {
        self.interval = interval;
        self
    }

    /// Sets `WKST`.
    #[must_use]
    pub const fn wkst(mut self, wkst: Weekday) -> Self {
        self.wkst = wkst;
        self
    }

    /// Sets `BYSECOND`.
    #[must_use]
    pub fn by_second(mut self, values: impl IntoIterator<Item = u8>) -> Self {
        self.by_second = Some(values.into_iter().collect());
        self
    }

    /// Sets `BYMINUTE`.
    #[must_use]
    pub fn by_minute(mut self, values: impl IntoIterator<Item = u8>) -> Self {
        self.by_minute = Some(values.into_iter().collect());
        self
    }

    /// Sets `BYHOUR`.
    #[must_use]
    pub fn by_hour(mut self, values: impl IntoIterator<Item = u8>) -> Self {
        self.by_hour = Some(values.into_iter().collect());
        self
    }

    /// Sets `BYDAY`.
    #[must_use]
    pub fn by_day(mut self, values: impl IntoIterator<Item = ByWeekday>) -> Self {
        self.by_day = Some(values.into_iter().collect());
        self.raw_by_day_tokens = None;
        self
    }

    /// Sets `BYMONTHDAY`.
    #[must_use]
    pub fn by_month_day(mut self, values: impl IntoIterator<Item = i8>) -> Self {
        self.by_month_day = Some(values.into_iter().collect());
        self
    }

    /// Sets `BYYEARDAY`.
    #[must_use]
    pub fn by_year_day(mut self, values: impl IntoIterator<Item = i16>) -> Self {
        self.by_year_day = Some(values.into_iter().collect());
        self
    }

    /// Sets `BYWEEKNO`.
    #[must_use]
    pub fn by_week_no(mut self, values: impl IntoIterator<Item = i8>) -> Self {
        self.by_week_no = Some(values.into_iter().collect());
        self
    }

    /// Sets `BYMONTH`.
    #[must_use]
    pub fn by_month(mut self, values: impl IntoIterator<Item = u8>) -> Self {
        self.by_month = Some(values.into_iter().collect());
        self
    }

    /// Sets `BYSETPOS`.
    #[must_use]
    pub fn by_set_pos(mut self, values: impl IntoIterator<Item = i16>) -> Self {
        self.by_set_pos = Some(values.into_iter().collect());
        self
    }
}

/// Result of [`crate::create_from_rfc_string`], mirroring PHP's `RRule::createFromRfcString()`.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum ParsedRecurrence {
    /// A single recurrence rule.
    RRule(Box<RRule>),
    /// A recurrence set combining rules, dates, or exclusions.
    RSet(Box<RSet>),
}

/// Common query interface shared by [`RRule`] and [`RSet`], corresponding to PHP's
/// `RRule\RRuleInterface`.
pub trait Recurrence {
    /// Returns `true` if the recurrence has a finite end condition (`COUNT` or `UNTIL`, or no
    /// infinite rules in an [`RSet`]).
    fn is_finite(&self) -> bool;

    /// Returns `true` if the recurrence has no end condition.
    fn is_infinite(&self) -> bool {
        !self.is_finite()
    }

    /// Returns occurrences up to `limit` (or all occurrences for a finite rule when `limit` is `None`).
    fn get_occurrences(&self, limit: Option<usize>) -> Result<Vec<ZonedDateTime>, RRuleError>;

    /// Returns occurrences between `begin` (inclusive) and `end` (inclusive), optionally bounded by `limit`.
    fn get_occurrences_between(
        &self,
        begin: Option<&ZonedDateTime>,
        end: Option<&ZonedDateTime>,
        limit: Option<usize>,
    ) -> Result<Vec<ZonedDateTime>, RRuleError>;

    /// Returns occurrences after `date` (optionally inclusive), optionally bounded by `limit`.
    fn get_occurrences_after(
        &self,
        date: &ZonedDateTime,
        inclusive: bool,
        limit: Option<usize>,
    ) -> Result<Vec<ZonedDateTime>, RRuleError>;

    /// Returns the 1-based `index`-th occurrence strictly after `date`.
    fn get_nth_occurrence_after(
        &self,
        date: &ZonedDateTime,
        index: usize,
    ) -> Result<Option<ZonedDateTime>, RRuleError>;

    /// Returns occurrences before `date` (optionally inclusive), taking the last `limit` items when set.
    fn get_occurrences_before(
        &self,
        date: &ZonedDateTime,
        inclusive: bool,
        limit: Option<usize>,
    ) -> Result<Vec<ZonedDateTime>, RRuleError>;

    /// Returns the 1-based `index`-th occurrence strictly before `date`.
    fn get_nth_occurrence_before(
        &self,
        date: &ZonedDateTime,
        index: usize,
    ) -> Result<Option<ZonedDateTime>, RRuleError>;

    /// Returns the occurrence at signed offset `index` from `date` (`0` = `date` if it occurs,
    /// positive = after, negative = before).
    fn get_nth_occurrence_from(
        &self,
        date: &ZonedDateTime,
        index: isize,
    ) -> Result<Option<ZonedDateTime>, RRuleError>;

    /// Returns `true` if `date` is an occurrence of this recurrence.
    fn occurs_at(&self, date: &ZonedDateTime) -> Result<bool, RRuleError>;

    /// Returns the total number of occurrences (fails with [`RRuleError::InfiniteRule`] if infinite).
    fn count(&self) -> Result<usize, RRuleError>;

    /// Returns the 0-based `offset`-th occurrence, matching PHP's `ArrayAccess::offsetGet`.
    fn get(&self, offset: usize) -> Result<Option<ZonedDateTime>, RRuleError>;

    /// Returns `true` if the 0-based `offset` exists, matching PHP's `ArrayAccess::offsetExists`.
    fn offset_exists(&self, offset: usize) -> Result<bool, RRuleError>;
}
