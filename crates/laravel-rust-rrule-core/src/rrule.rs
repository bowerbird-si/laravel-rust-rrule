//! RFC 5545 recurrence rule (`RRule`) implementation, corresponding to PHP's `RRule\RRule`.

use std::collections::{BTreeSet, VecDeque};
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Span, Timestamp, ZonedDateTime};

use crate::error::RRuleError;
use crate::human::{HumanReadableOptions, format_human_readable};
use crate::limits::Limits;
use crate::parser::{normalize_zdt, parse_rrule_parts, parse_rrule_parts_with_dtstart_str};
use crate::types::{ByWeekday, Frequency, RRuleParts, Recurrence, Weekday};

// Year-day lookup tables (365/366 days + 7 extra days for cross-year weekly periods),
// matching RRule.php / python-dateutil.

const LAST_DAY_OF_MONTH: [usize; 13] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334, 365];
const LAST_DAY_OF_MONTH_366: [usize; 13] = [0, 31, 60, 91, 121, 152, 182, 213, 244, 274, 305, 335, 366];

const MAX_CYCLES_YEARLY: usize = 28;
const MAX_CYCLES_MONTHLY: usize = 336;
const MAX_CYCLES_WEEKLY: usize = 1_461;
const MAX_CYCLES_DAILY: usize = 10_227;
const MAX_CYCLES_HOURLY: usize = 24;
const MAX_CYCLES_MINUTELY: usize = 1_440;
const MAX_CYCLES_SECONDLY: usize = 86_400;

/// Shared work budget enforced across a single recurrence query, including nested [`crate::RSet`]
/// streams and membership fallbacks.
#[derive(Debug, Clone)]
pub(crate) struct StepBudget {
    steps: Arc<AtomicUsize>,
    limit: usize,
}

impl StepBudget {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            steps: Arc::new(AtomicUsize::new(0)),
            limit,
        }
    }

    #[inline]
    pub(crate) fn charge(&self) -> Result<(), RRuleError> {
        let current = self.steps.load(AtomicOrdering::Relaxed);
        if current >= self.limit {
            return Err(RRuleError::StepLimitExceeded { limit: self.limit });
        }
        self.steps.store(current + 1, AtomicOrdering::Relaxed);
        Ok(())
    }
}

fn push_unique<T: PartialEq>(vec: &mut Vec<T>, item: T) {
    if !vec.contains(&item) {
        vec.push(item);
    }
}

/// Returns `true` if `year` is a Gregorian leap year.
#[must_use]
pub(crate) const fn is_leap_year(year: i16) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

/// Python-style Euclidean modulo returning a result with the sign of `b` (for `b > 0`, `0..b`).
#[inline]
const fn pymod(a: i32, b: i32) -> i32 {
    a.rem_euclid(b)
}

fn yearday_to_month_day(yearday: usize, leap: bool) -> (u8, u8, i8) {
    let bounds = if leap {
        &LAST_DAY_OF_MONTH_366
    } else {
        &LAST_DAY_OF_MONTH
    };
    let year_len = bounds[12];
    if yearday >= year_len {
        // Cross-year weekly spillover into January of the following year (days 1..=7).
        let day = (yearday - year_len + 1) as u8;
        let neg = -((31 - i32::from(day) + 1) as i8);
        return (1, day, neg);
    }
    for m in 1..=12 {
        if yearday < bounds[m] {
            let month_start = bounds[m - 1];
            let month_len = bounds[m] - month_start;
            let day = (yearday - month_start + 1) as u8;
            let neg = -((month_len - (yearday - month_start)) as i8);
            return (m as u8, day, neg);
        }
    }
    (12, 31, -1)
}

/// Precomputed per-year and per-month calendar masks for fast day filtering.
struct YearMasks {
    year: i16,
    month: u8,
    leap: bool,
    year_len: usize,
    weekday_of_jan1: u8,
    yearday_is_in_weekno: Vec<bool>,
    yearday_is_nth_weekday: Vec<bool>,
}

impl YearMasks {
    fn weekday_of(&self, yearday: usize) -> u8 {
        (((usize::from(self.weekday_of_jan1) - 1) + yearday) % 7 + 1) as u8
    }

    fn last_day_of_month(&self) -> &'static [usize; 13] {
        if self.leap {
            &LAST_DAY_OF_MONTH_366
        } else {
            &LAST_DAY_OF_MONTH
        }
    }
}

/// An immutable, validated RFC 5545 recurrence rule (`RRULE`), corresponding to PHP's
/// `RRule\RRule`.
///
/// Iteration is stateless and uses `O(1)` memory, enforcing all resource bounds in [`Limits`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RRule {
    parts: RRuleParts,
    has_explicit_dtstart: bool,
    limits: Limits,

    dtstart: ZonedDateTime,
    freq: Frequency,
    until: Option<ZonedDateTime>,
    count: Option<usize>,
    interval: u32,
    wkst: u8,

    byhour: Option<Vec<u8>>,
    byminute: Option<Vec<u8>>,
    bysecond: Option<Vec<u8>>,
    byweekday: Vec<u8>,
    byweekday_nth: Vec<(u8, i8)>,
    bymonthday: Vec<u8>,
    bymonthday_negative: Vec<i8>,
    byyearday: Vec<i16>,
    byweekno: Vec<i8>,
    bymonth: Vec<u8>,
    bysetpos: Vec<i16>,
    timeset: Vec<(u8, u8, u8)>,
}

impl RRule {
    /// Parses an RFC 5545 `RRULE` (or `DTSTART` + `RRULE`) string using [`Limits::default`].
    ///
    /// Corresponds to PHP's `new RRule($string)`.
    pub fn parse(input: &str) -> Result<Self, RRuleError> {
        Self::parse_with_limits(input, None, Limits::default())
    }

    /// Parses an RFC 5545 `RRULE` string with an explicit default `DTSTART` using [`Limits::default`].
    ///
    /// Corresponds to PHP's `new RRule($string, $dtstart)`.
    pub fn parse_with_dtstart(input: &str, dtstart: &ZonedDateTime) -> Result<Self, RRuleError> {
        Self::parse_with_limits(input, Some(dtstart), Limits::default())
    }

    /// Parses an RFC 5545 `RRULE` string with a string `DTSTART` (preserving date vs localtime
    /// `UNTIL` validation matching PHP's `new RRule($string, string $dtstart)`).
    pub fn parse_with_dtstart_str(input: &str, dtstart: &str, limits: Limits) -> Result<Self, RRuleError> {
        let parts = parse_rrule_parts_with_dtstart_str(input, dtstart, &limits)?;
        Self::from_parts_with_limits(parts, limits)
    }

    /// Parses an RFC 5545 `RRULE` string with custom [`Limits`].
    pub fn parse_with_limits(
        input: &str,
        default_dtstart: Option<&ZonedDateTime>,
        limits: Limits,
    ) -> Result<Self, RRuleError> {
        let parts = parse_rrule_parts(input, default_dtstart, &limits)?;
        Self::from_parts_with_limits(parts, limits)
    }

    /// Builds an [`RRule`] from structured [`RRuleParts`] using [`Limits::default`].
    ///
    /// Corresponds to PHP's `new RRule(array $parts)`.
    pub fn from_parts(parts: RRuleParts) -> Result<Self, RRuleError> {
        Self::from_parts_with_limits(parts, Limits::default())
    }

    /// Builds an [`RRule`] from structured [`RRuleParts`] with custom [`Limits`].
    pub fn from_parts_with_limits(parts: RRuleParts, limits: Limits) -> Result<Self, RRuleError> {
        if parts.interval == 0 {
            return Err(RRuleError::InvalidRule(
                "INTERVAL must be a positive integer (> 0)".to_owned(),
            ));
        }
        if let Some(0) = parts.count {
            return Err(RRuleError::InvalidRule(
                "COUNT must be a positive integer (> 0)".to_owned(),
            ));
        }
        if parts.until.is_some() && parts.count.is_some() {
            return Err(RRuleError::InvalidRule(
                "UNTIL and COUNT must not occur in the same rule".to_owned(),
            ));
        }

        let has_explicit_dtstart = parts.dtstart.is_some();
        let dtstart = match &parts.dtstart {
            Some(dt) => normalize_zdt(dt, &limits)?,
            None => {
                let now = Timestamp::now().to_zoned_datetime(TimeZone::UTC);
                normalize_zdt(&now, &limits)?
            }
        };

        let until = match &parts.until {
            Some(u) => Some(normalize_zdt(u, &limits)?),
            None => None,
        };

        let freq = parts.freq;
        let interval = parts.interval;
        let count = parts.count;
        let wkst = parts.wkst.iso_number();

        // Check non-empty optional lists (empty Vec behaves as unset, matching PHP not_empty()).
        let has_byweekno = parts.by_week_no.as_ref().is_some_and(|v| !v.is_empty());
        let has_byyearday = parts.by_year_day.as_ref().is_some_and(|v| !v.is_empty());
        let has_bymonthday = parts.by_month_day.as_ref().is_some_and(|v| !v.is_empty());
        let has_byday = parts.by_day.as_ref().is_some_and(|v| !v.is_empty());
        let has_bymonth = parts.by_month.as_ref().is_some_and(|v| !v.is_empty());
        let has_byhour = parts.by_hour.as_ref().is_some_and(|v| !v.is_empty());
        let has_byminute = parts.by_minute.as_ref().is_some_and(|v| !v.is_empty());
        let has_bysecond = parts.by_second.as_ref().is_some_and(|v| !v.is_empty());
        let has_bysetpos = parts.by_set_pos.as_ref().is_some_and(|v| !v.is_empty());

        // Infer default BYxxx parts from DTSTART when omitted, matching RRule.php lines 335-350.
        let mut eff_bymonth = parts.by_month.clone().filter(|v| !v.is_empty());
        let mut eff_bymonthday = parts.by_month_day.clone().filter(|v| !v.is_empty());
        let mut eff_byday = parts.by_day.clone().filter(|v| !v.is_empty());

        if !(has_byweekno || has_byyearday || has_bymonthday || has_byday) {
            match freq {
                Frequency::Yearly => {
                    if !has_bymonth {
                        eff_bymonth = Some(vec![dtstart.month() as u8]);
                    }
                    eff_bymonthday = Some(vec![dtstart.day()]);
                }
                Frequency::Monthly => {
                    eff_bymonthday = Some(vec![dtstart.day()]);
                }
                Frequency::Weekly => {
                    eff_byday = Some(vec![ByWeekday::every(Weekday::from_jiff(dtstart.weekday()))]);
                }
                Frequency::Daily | Frequency::Hourly | Frequency::Minutely | Frequency::Secondly => {}
            }
        }

        // Validate and split BYDAY (deduplicated, preserving first-seen order)
        let mut byweekday = Vec::new();
        let mut byweekday_nth = Vec::new();
        if let Some(days) = &eff_byday {
            check_list_len(days.len(), "BYDAY", &limits)?;
            for &bw in days {
                if let Some(n) = bw.ordinal() {
                    if n == 0 || !(-53..=53).contains(&n) {
                        return Err(RRuleError::InvalidRule(format!("invalid BYDAY: {bw}")));
                    }
                    push_unique(&mut byweekday_nth, (bw.weekday().iso_number(), n));
                } else {
                    push_unique(&mut byweekday, bw.weekday().iso_number());
                }
            }
            if !byweekday_nth.is_empty() {
                if freq != Frequency::Monthly && freq != Frequency::Yearly {
                    return Err(RRuleError::InvalidRule(
                        "BYDAY must not include a numeric prefix unless FREQ is MONTHLY or YEARLY".to_owned(),
                    ));
                }
                if freq == Frequency::Yearly && has_byweekno {
                    return Err(RRuleError::InvalidRule(
                        "BYDAY must not include a numeric prefix with FREQ=YEARLY when BYWEEKNO is specified"
                            .to_owned(),
                    ));
                }
            }
        }

        // Validate and split BYMONTHDAY (deduplicated, preserving first-seen order)
        let mut bymonthday = Vec::new();
        let mut bymonthday_negative = Vec::new();
        if let Some(mdays) = &eff_bymonthday {
            if freq == Frequency::Weekly {
                return Err(RRuleError::InvalidRule(
                    "BYMONTHDAY must not be specified when FREQ is WEEKLY".to_owned(),
                ));
            }
            check_list_len(mdays.len(), "BYMONTHDAY", &limits)?;
            for &d in mdays {
                if d == 0 || !(-31..=31).contains(&d) {
                    return Err(RRuleError::InvalidRule(format!("invalid BYMONTHDAY value: {d}")));
                }
                if d < 0 {
                    push_unique(&mut bymonthday_negative, d);
                } else {
                    push_unique(&mut bymonthday, d as u8);
                }
            }
        }

        // Validate BYYEARDAY (deduplicated, preserving first-seen order)
        let mut byyearday = Vec::new();
        if let Some(ydays) = parts.by_year_day.as_ref().filter(|v| !v.is_empty()) {
            if matches!(freq, Frequency::Daily | Frequency::Weekly | Frequency::Monthly) {
                return Err(RRuleError::InvalidRule(
                    "BYYEARDAY must not be specified when FREQ is DAILY, WEEKLY, or MONTHLY".to_owned(),
                ));
            }
            check_list_len(ydays.len(), "BYYEARDAY", &limits)?;
            for &d in ydays {
                if d == 0 || !(-366..=366).contains(&d) {
                    return Err(RRuleError::InvalidRule(format!("invalid BYYEARDAY value: {d}")));
                }
                push_unique(&mut byyearday, d);
            }
        }

        // Validate BYWEEKNO (deduplicated, preserving first-seen order)
        let mut byweekno = Vec::new();
        if let Some(weeks) = parts.by_week_no.as_ref().filter(|v| !v.is_empty()) {
            if freq != Frequency::Yearly {
                return Err(RRuleError::InvalidRule(
                    "BYWEEKNO must only be used when FREQ is YEARLY".to_owned(),
                ));
            }
            check_list_len(weeks.len(), "BYWEEKNO", &limits)?;
            for &w in weeks {
                if w == 0 || !(-53..=53).contains(&w) {
                    return Err(RRuleError::InvalidRule(format!("invalid BYWEEKNO value: {w}")));
                }
                push_unique(&mut byweekno, w);
            }
        }

        // Validate BYMONTH (deduplicated, preserving first-seen order)
        let mut bymonth = Vec::new();
        if let Some(months) = &eff_bymonth {
            check_list_len(months.len(), "BYMONTH", &limits)?;
            for &m in months {
                if !(1..=12).contains(&m) {
                    return Err(RRuleError::InvalidRule(format!("invalid BYMONTH value: {m}")));
                }
                push_unique(&mut bymonth, m);
            }
        }

        // Validate BYSETPOS (deduplicated, preserving first-seen order)
        let mut bysetpos = Vec::new();
        if has_bysetpos {
            let has_other_by = !byweekno.is_empty()
                || !byyearday.is_empty()
                || !bymonthday.is_empty()
                || !bymonthday_negative.is_empty()
                || !byweekday.is_empty()
                || !byweekday_nth.is_empty()
                || !bymonth.is_empty()
                || has_byhour
                || has_byminute
                || has_bysecond;
            if !has_other_by {
                return Err(RRuleError::InvalidRule(
                    "BYSETPOS must only be used in conjunction with another BYxxx rule part".to_owned(),
                ));
            }
            if let Some(pos_list) = &parts.by_set_pos {
                check_list_len(pos_list.len(), "BYSETPOS", &limits)?;
                for &p in pos_list {
                    if p == 0 || !(-366..=366).contains(&p) {
                        return Err(RRuleError::InvalidRule(format!("invalid BYSETPOS value: {p}")));
                    }
                    push_unique(&mut bysetpos, p);
                }
            }
        }

        // Validate BYHOUR, BYMINUTE, BYSECOND (sorted and deduplicated to prevent timeset amplification)
        let byhour = if let Some(hours) = parts.by_hour.as_ref().filter(|v| !v.is_empty()) {
            check_list_len(hours.len(), "BYHOUR", &limits)?;
            let mut set = BTreeSet::new();
            for &h in hours {
                if h > 23 {
                    return Err(RRuleError::InvalidRule(format!("invalid BYHOUR value: {h}")));
                }
                set.insert(h);
            }
            Some(set.into_iter().collect::<Vec<_>>())
        } else if freq < Frequency::Hourly {
            Some(vec![dtstart.hour() as u8])
        } else {
            None
        };

        let byminute = if let Some(mins) = parts.by_minute.as_ref().filter(|v| !v.is_empty()) {
            check_list_len(mins.len(), "BYMINUTE", &limits)?;
            let mut set = BTreeSet::new();
            for &m in mins {
                if m > 59 {
                    return Err(RRuleError::InvalidRule(format!("invalid BYMINUTE value: {m}")));
                }
                set.insert(m);
            }
            Some(set.into_iter().collect::<Vec<_>>())
        } else if freq < Frequency::Minutely {
            Some(vec![dtstart.minute() as u8])
        } else {
            None
        };

        let bysecond = if let Some(secs) = parts.by_second.as_ref().filter(|v| !v.is_empty()) {
            check_list_len(secs.len(), "BYSECOND", &limits)?;
            let mut set = BTreeSet::new();
            for &s in secs {
                if s > 60 {
                    return Err(RRuleError::InvalidRule(format!("invalid BYSECOND value: {s}")));
                }
                set.insert(s);
            }
            Some(set.into_iter().collect::<Vec<_>>())
        } else if freq < Frequency::Secondly {
            Some(vec![dtstart.second() as u8])
        } else {
            None
        };

        // Build cached daily timeset for frequencies < Hourly, checking max_timeset_size first.
        let mut timeset = Vec::new();
        if freq < Frequency::Hourly {
            let hs = byhour.as_deref().unwrap_or(&[]);
            let ms = byminute.as_deref().unwrap_or(&[]);
            let ss = bysecond.as_deref().unwrap_or(&[]);
            let product = hs.len().saturating_mul(ms.len()).saturating_mul(ss.len());
            if product > limits.max_timeset_size() {
                return Err(RRuleError::TimesetLimitExceeded {
                    actual: product,
                    limit: limits.max_timeset_size(),
                });
            }
            timeset.reserve(product);
            for &h in hs {
                for &m in ms {
                    for &s in ss {
                        timeset.push((h, m, s));
                    }
                }
            }
        } else {
            // Also bound per-step timeset size for Hourly/Minutely.
            let per_step = match freq {
                Frequency::Hourly => byminute
                    .as_deref()
                    .map_or(1, <[u8]>::len)
                    .saturating_mul(bysecond.as_deref().map_or(1, <[u8]>::len)),
                Frequency::Minutely => bysecond.as_deref().map_or(1, <[u8]>::len),
                _ => 1,
            };
            if per_step > limits.max_timeset_size() {
                return Err(RRuleError::TimesetLimitExceeded {
                    actual: per_step,
                    limit: limits.max_timeset_size(),
                });
            }
        }

        Ok(Self {
            parts,
            has_explicit_dtstart,
            limits,
            dtstart,
            freq,
            until,
            count,
            interval,
            wkst,
            byhour,
            byminute,
            bysecond,
            byweekday,
            byweekday_nth,
            bymonthday,
            bymonthday_negative,
            byyearday,
            byweekno,
            bymonth,
            bysetpos,
            timeset,
        })
    }

    /// Returns the original structured rule parts, corresponding to PHP's `RRule::getRule()`.
    #[must_use]
    pub const fn get_rule(&self) -> &RRuleParts {
        &self.parts
    }

    /// Returns the effective `DTSTART` date-time.
    #[must_use]
    pub const fn dtstart(&self) -> &ZonedDateTime {
        &self.dtstart
    }

    /// Returns the `UNTIL` date-time, if configured.
    #[must_use]
    pub const fn until(&self) -> Option<&ZonedDateTime> {
        self.until.as_ref()
    }

    /// Returns the `COUNT`, if configured.
    #[must_use]
    pub const fn count_limit(&self) -> Option<usize> {
        self.count
    }

    /// Returns the `FREQ`.
    #[must_use]
    pub const fn freq(&self) -> Frequency {
        self.freq
    }

    /// Returns the `INTERVAL`.
    #[must_use]
    pub const fn interval(&self) -> u32 {
        self.interval
    }

    /// Returns the active [`Limits`] attached to this rule.
    #[must_use]
    pub const fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Returns a cloned rule using the supplied [`Limits`].
    #[must_use]
    pub fn with_limits(&self, limits: Limits) -> Self {
        let mut cloned = self.clone();
        cloned.limits = limits;
        cloned
    }

    /// Formats the rule as an RFC 5545 string, corresponding to PHP's
    /// `RRule::rfcString($include_timezone)`.
    #[must_use]
    pub fn rfc_string(&self, include_timezone: bool) -> String {
        let mut out = String::new();
        if self.has_explicit_dtstart {
            if !include_timezone {
                out.push_str(&format!("DTSTART:{}\nRRULE:", format_rfc_local(&self.dtstart)));
            } else if let Some(iana) = self.dtstart.time_zone().iana_name() {
                if iana == "UTC" || iana == "GMT" || iana == "Etc/UTC" || iana == "Etc/GMT" {
                    out.push_str(&format!(
                        "DTSTART:{}Z\nRRULE:",
                        format_rfc_local(&self.dtstart.with_time_zone(TimeZone::UTC))
                    ));
                } else {
                    out.push_str(&format!(
                        "DTSTART;TZID={}:{}\nRRULE:",
                        iana,
                        format_rfc_local(&self.dtstart)
                    ));
                }
            } else {
                // Fixed offset (e.g. +02:00): convert to UTC, matching PHP RRule::rfcString().
                let utc = self.dtstart.with_time_zone(TimeZone::UTC);
                out.push_str(&format!("DTSTART:{}Z\nRRULE:", format_rfc_local(&utc)));
            }
        }

        let mut tokens: Vec<String> = Vec::new();
        tokens.push(format!("FREQ={}", self.freq.as_rfc_str()));

        if let Some(until) = &self.until {
            if !include_timezone {
                let in_dtstart_tz = until.with_time_zone(self.dtstart.time_zone().clone());
                tokens.push(format!("UNTIL={}", format_rfc_local(&in_dtstart_tz)));
            } else {
                let in_utc = until.with_time_zone(TimeZone::UTC);
                tokens.push(format!("UNTIL={}Z", format_rfc_local(&in_utc)));
            }
        }

        if let Some(count) = self.count {
            tokens.push(format!("COUNT={count}"));
        }

        if self.interval != 1 {
            tokens.push(format!("INTERVAL={}", self.interval));
        }

        if let Some(secs) = self.parts.by_second.as_ref().filter(|v| !v.is_empty()) {
            tokens.push(format!("BYSECOND={}", join_display(secs)));
        }
        if let Some(mins) = self.parts.by_minute.as_ref().filter(|v| !v.is_empty()) {
            tokens.push(format!("BYMINUTE={}", join_display(mins)));
        }
        if let Some(hours) = self.parts.by_hour.as_ref().filter(|v| !v.is_empty()) {
            tokens.push(format!("BYHOUR={}", join_display(hours)));
        }
        if let Some(raw_days) = self.parts.raw_by_day_tokens.as_ref().filter(|v| !v.is_empty()) {
            tokens.push(format!("BYDAY={}", raw_days.join(",")));
        } else if let Some(days) = self.parts.by_day.as_ref().filter(|v| !v.is_empty()) {
            tokens.push(format!("BYDAY={}", join_display(days)));
        }
        if let Some(mdays) = self.parts.by_month_day.as_ref().filter(|v| !v.is_empty()) {
            tokens.push(format!("BYMONTHDAY={}", join_display(mdays)));
        }
        if let Some(ydays) = self.parts.by_year_day.as_ref().filter(|v| !v.is_empty()) {
            tokens.push(format!("BYYEARDAY={}", join_display(ydays)));
        }
        if let Some(weeks) = self.parts.by_week_no.as_ref().filter(|v| !v.is_empty()) {
            tokens.push(format!("BYWEEKNO={}", join_display(weeks)));
        }
        if let Some(months) = self.parts.by_month.as_ref().filter(|v| !v.is_empty()) {
            tokens.push(format!("BYMONTH={}", join_display(months)));
        }
        if let Some(pos) = self.parts.by_set_pos.as_ref().filter(|v| !v.is_empty()) {
            tokens.push(format!("BYSETPOS={}", join_display(pos)));
        }
        if self.parts.wkst != Weekday::Monday {
            tokens.push(format!("WKST={}", self.parts.wkst.as_rfc_str()));
        }

        out.push_str(&tokens.join(";"));
        out
    }

    /// Formats the recurrence rule as a localized human-readable sentence, corresponding to PHP's
    /// `RRule::humanReadable($opt)`.
    pub fn human_readable(&self, options: &HumanReadableOptions<'_>) -> Result<String, RRuleError> {
        format_human_readable(self, options)
    }

    /// Returns a lazy, bounded iterator over occurrences (`Result<ZonedDateTime, RRuleError>`).
    #[must_use]
    pub fn iter(&self) -> RRuleIter<'_> {
        RRuleIter::new(self, self.limits, StepBudget::new(self.limits.max_steps()))
    }

    /// Returns a lazy iterator enforcing an explicit [`Limits`] override.
    #[must_use]
    pub fn iter_with_limits(&self, limits: Limits) -> RRuleIter<'_> {
        RRuleIter::new(self, limits, StepBudget::new(limits.max_steps()))
    }

    pub(crate) fn iter_with_budget(&self, limits: Limits, budget: StepBudget) -> RRuleIter<'_> {
        RRuleIter::new(self, limits, budget)
    }

    /// Returns `true` if this rule has a finite end condition (`COUNT` or `UNTIL`).
    #[must_use]
    pub const fn is_finite(&self) -> bool {
        self.count.is_some() || self.until.is_some()
    }

    /// Returns `true` if this rule has no end condition.
    #[must_use]
    pub const fn is_infinite(&self) -> bool {
        !self.is_finite()
    }

    /// Returns occurrences up to `limit`, corresponding to PHP's `RRule::getOccurrences($limit)`.
    pub fn get_occurrences(&self, limit: Option<usize>) -> Result<Vec<ZonedDateTime>, RRuleError> {
        if limit == Some(0) {
            return Ok(Vec::new());
        }
        if limit.is_none() && self.is_infinite() {
            return Err(RRuleError::InfiniteRule);
        }
        let max_allowed = self.limits.max_occurrences();
        let mut res = Vec::new();
        for item in self.iter() {
            let dt = item?;
            if let Some(lim) = limit
                && res.len() >= lim
            {
                break;
            }
            if res.len() >= max_allowed {
                return Err(RRuleError::OccurrenceLimitExceeded { limit: max_allowed });
            }
            res.push(dt);
            if let Some(lim) = limit
                && res.len() >= lim
            {
                break;
            }
        }
        Ok(res)
    }

    /// Returns occurrences between `begin` (inclusive) and `end` (inclusive), optionally bounded
    /// by `limit`, corresponding to PHP's `RRule::getOccurrencesBetween($begin, $end, $limit)`.
    pub fn get_occurrences_between(
        &self,
        begin: Option<&ZonedDateTime>,
        end: Option<&ZonedDateTime>,
        limit: Option<usize>,
    ) -> Result<Vec<ZonedDateTime>, RRuleError> {
        if limit == Some(0) {
            return Ok(Vec::new());
        }
        if end.is_none() && limit.is_none() && self.is_infinite() {
            return Err(RRuleError::InfiniteRule);
        }
        let begin_ts = begin.map(ZonedDateTime::timestamp);
        let end_ts = end.map(ZonedDateTime::timestamp);
        let max_allowed = self.limits.max_occurrences();
        let mut res = Vec::new();

        for item in self.iter() {
            let dt = item?;
            let ts = dt.timestamp();
            if let Some(b) = begin_ts
                && ts < b
            {
                continue;
            }
            if let Some(e) = end_ts
                && ts > e
            {
                break;
            }
            if let Some(lim) = limit
                && res.len() >= lim
            {
                break;
            }
            if res.len() >= max_allowed {
                return Err(RRuleError::OccurrenceLimitExceeded { limit: max_allowed });
            }
            res.push(dt);
            if let Some(lim) = limit
                && res.len() >= lim
            {
                break;
            }
        }
        Ok(res)
    }

    /// Returns occurrences after `date`, corresponding to PHP's
    /// `RRule::getOccurrencesAfter($date, $inclusive, $limit)`.
    pub fn get_occurrences_after(
        &self,
        date: &ZonedDateTime,
        inclusive: bool,
        limit: Option<usize>,
    ) -> Result<Vec<ZonedDateTime>, RRuleError> {
        if limit == Some(0) {
            return Ok(Vec::new());
        }
        if limit.is_none() && self.is_infinite() {
            return Err(RRuleError::InfiniteRule);
        }
        let target_ts = date.timestamp();
        let max_allowed = self.limits.max_occurrences();
        let mut res = Vec::new();

        for item in self.iter() {
            let dt = item?;
            let ts = dt.timestamp();
            if inclusive {
                if ts < target_ts {
                    continue;
                }
            } else if ts <= target_ts {
                continue;
            }
            if let Some(lim) = limit
                && res.len() >= lim
            {
                break;
            }
            if res.len() >= max_allowed {
                return Err(RRuleError::OccurrenceLimitExceeded { limit: max_allowed });
            }
            res.push(dt);
            if let Some(lim) = limit
                && res.len() >= lim
            {
                break;
            }
        }
        Ok(res)
    }

    /// Returns the 1-based `index`-th occurrence strictly after `date`, corresponding to PHP's
    /// `RRule::getNthOccurrenceAfter($date, $index)`.
    pub fn get_nth_occurrence_after(
        &self,
        date: &ZonedDateTime,
        index: usize,
    ) -> Result<Option<ZonedDateTime>, RRuleError> {
        if index == 0 {
            return Err(RRuleError::InvalidArgument(
                "index must be a positive integer (>= 1)".to_owned(),
            ));
        }
        let target_ts = date.timestamp();
        let mut seen: usize = 0;
        for item in self.iter() {
            let dt = item?;
            if dt.timestamp() <= target_ts {
                continue;
            }
            seen += 1;
            if seen == index {
                return Ok(Some(dt));
            }
        }
        Ok(None)
    }

    /// Returns occurrences before `date` (optionally inclusive), taking the last `limit` occurrences
    /// when `limit` is specified, corresponding to PHP's
    /// `RRule::getOccurrencesBefore($date, $inclusive, $limit)`.
    pub fn get_occurrences_before(
        &self,
        date: &ZonedDateTime,
        inclusive: bool,
        limit: Option<usize>,
    ) -> Result<Vec<ZonedDateTime>, RRuleError> {
        let target_ts = date.timestamp();
        let max_allowed = self.limits.max_occurrences();

        if let Some(lim) = limit {
            if lim == 0 {
                return Ok(Vec::new());
            }
            if lim > max_allowed {
                return Err(RRuleError::OccurrenceLimitExceeded { limit: max_allowed });
            }
            // Ring buffer keeps memory O(limit) even when scanning many earlier occurrences.
            let mut ring: VecDeque<ZonedDateTime> = VecDeque::new();
            for item in self.iter() {
                let dt = item?;
                let ts = dt.timestamp();
                if inclusive {
                    if ts > target_ts {
                        break;
                    }
                } else if ts >= target_ts {
                    break;
                }
                if ring.len() == lim {
                    ring.pop_front();
                }
                ring.push_back(dt);
            }
            return Ok(ring.into_iter().collect());
        }

        let mut res = Vec::new();
        for item in self.iter() {
            let dt = item?;
            let ts = dt.timestamp();
            if inclusive {
                if ts > target_ts {
                    break;
                }
            } else if ts >= target_ts {
                break;
            }
            if res.len() >= max_allowed {
                return Err(RRuleError::OccurrenceLimitExceeded { limit: max_allowed });
            }
            res.push(dt);
        }
        Ok(res)
    }

    /// Returns the 1-based `index`-th occurrence strictly before `date`, corresponding to PHP's
    /// `RRule::getNthOccurrenceBefore($date, $index)`.
    pub fn get_nth_occurrence_before(
        &self,
        date: &ZonedDateTime,
        index: usize,
    ) -> Result<Option<ZonedDateTime>, RRuleError> {
        if index == 0 {
            return Err(RRuleError::InvalidArgument(
                "index must be a positive integer (>= 1)".to_owned(),
            ));
        }
        let occs = self.get_occurrences_before(date, false, Some(index))?;
        if occs.len() < index {
            Ok(None)
        } else {
            Ok(occs.into_iter().next())
        }
    }

    /// Returns the occurrence at signed offset `index` relative to `date`, corresponding to PHP's
    /// `RRule::getNthOccurrenceFrom($date, $index)`.
    pub fn get_nth_occurrence_from(
        &self,
        date: &ZonedDateTime,
        index: isize,
    ) -> Result<Option<ZonedDateTime>, RRuleError> {
        if index == 0 {
            if self.occurs_at(date)? {
                Ok(Some(normalize_zdt(date, &self.limits)?))
            } else {
                Ok(None)
            }
        } else if index > 0 {
            self.get_nth_occurrence_after(date, index as usize)
        } else {
            let abs = index.unsigned_abs();
            self.get_nth_occurrence_before(date, abs)
        }
    }

    /// Returns `true` if `date` is an occurrence of this rule, corresponding to PHP's
    /// `RRule::occursAt($date)`.
    pub fn occurs_at(&self, date: &ZonedDateTime) -> Result<bool, RRuleError> {
        let budget = StepBudget::new(self.limits.max_steps());
        self.occurs_at_with_budget(date, &budget)
    }

    pub(crate) fn occurs_at_with_budget(
        &self,
        date: &ZonedDateTime,
        budget: &StepBudget,
    ) -> Result<bool, RRuleError> {
        budget.charge()?;
        let normalized = normalize_zdt(date, &self.limits)?;
        let candidate = normalized.with_time_zone(self.dtstart.time_zone().clone());
        let cand_ts = candidate.timestamp();

        if cand_ts < self.dtstart.timestamp() {
            return Ok(false);
        }
        if let Some(until) = &self.until
            && cand_ts > until.timestamp()
        {
            return Ok(false);
        }

        let has_dst_tz = self
            .dtstart
            .time_zone()
            .iana_name()
            .is_some_and(|n| n != "UTC" && n != "GMT" && n != "Etc/UTC" && n != "Etc/GMT");

        if self.freq >= Frequency::Hourly && has_dst_tz {
            let mut iter = self.iter_with_budget(self.limits, budget.clone());
            while let Some(item) = iter.next_with_shift_flag() {
                let (occ, shifted) = item?;
                let ts = occ.timestamp();
                if ts == cand_ts {
                    return Ok(true);
                }
                if !shifted && ts > cand_ts {
                    break;
                }
            }
            return Ok(false);
        }

        let mut matched = self.matches_civil_date_time(candidate.datetime(), budget)?;
        if !matched && has_dst_tz {
            // If cand_ts lies in a DST spring-forward push-forward window, check the pre-shift
            // civil wall-clock time that resolves to cand_ts under the same gap semantics as iteration.
            let tz = self.dtstart.time_zone();
            if let Ok(probe_ts) = cand_ts.checked_add(SignedDuration::from_secs(1))
                && let Some(trans) = tz.preceding(probe_ts).next()
            {
                let after_offset = trans.offset().seconds();
                let before_offset = trans
                    .timestamp()
                    .checked_sub(SignedDuration::from_secs(1))
                    .map_or(after_offset, |before_ts| tz.to_offset(before_ts).seconds());
                let delta_secs = i64::from(after_offset) - i64::from(before_offset);
                let since_trans = cand_ts.as_second() - trans.timestamp().as_second();
                if delta_secs > 0
                    && since_trans >= 0
                    && since_trans < delta_secs
                    && let Ok(delta_span) = Span::new().try_seconds(delta_secs)
                    && let Ok(preshift) = candidate.datetime().checked_sub(delta_span)
                    && let Ok(preshift_zdt) = preshift.to_zoned_datetime(tz.clone())
                    && preshift_zdt.timestamp() == cand_ts
                {
                    matched = self.matches_civil_date_time(preshift, budget)?;
                }
            }
        }
        if !matched {
            return Ok(false);
        }

        if self.count.is_none() && self.bysetpos.is_empty() {
            return Ok(true);
        }

        // Fallback bounded iteration for COUNT or BYSETPOS
        let mut iter = self.iter_with_budget(self.limits, budget.clone());
        while let Some(item) = iter.next_with_shift_flag() {
            let (occ, shifted) = item?;
            let ts = occ.timestamp();
            if ts == cand_ts {
                return Ok(true);
            }
            if !shifted && ts > cand_ts {
                break;
            }
        }
        Ok(false)
    }

    fn matches_civil_date_time(&self, civil: DateTime, budget: &StepBudget) -> Result<bool, RRuleError> {
        if let Some(hours) = &self.byhour
            && !hours.contains(&(civil.hour() as u8))
        {
            return Ok(false);
        }
        if let Some(mins) = &self.byminute
            && !mins.contains(&(civil.minute() as u8))
        {
            return Ok(false);
        }
        if let Some(secs) = &self.bysecond
            && !secs.contains(&(civil.second() as u8))
        {
            return Ok(false);
        }

        let year = civil.year();
        let month = civil.month() as u8;
        let day = civil.day() as u8;
        let yearday = (civil.day_of_year() - 1) as usize;
        let weekday = Weekday::from_jiff(civil.weekday()).iso_number();

        let masks = self.build_masks(year, month, budget)?;
        let bounds = masks.last_day_of_month();
        let month_len = bounds[usize::from(month)] - bounds[usize::from(month) - 1];

        if !self.bymonth.is_empty() && !self.bymonth.contains(&month) {
            return Ok(false);
        }

        if !self.bymonthday.is_empty() || !self.bymonthday_negative.is_empty() {
            let neg = -((month_len - usize::from(day) + 1) as i8);
            if !self.bymonthday.contains(&day) && !self.bymonthday_negative.contains(&neg) {
                return Ok(false);
            }
        }

        if !self.byyearday.is_empty() {
            let pos = (yearday + 1) as i16;
            let neg = -((masks.year_len - yearday) as i16);
            if !self.byyearday.contains(&pos) && !self.byyearday.contains(&neg) {
                return Ok(false);
            }
        }

        if !self.byweekday.is_empty() || !self.byweekday_nth.is_empty() {
            let is_nth = masks
                .yearday_is_nth_weekday
                .get(yearday)
                .copied()
                .unwrap_or(false);
            if !self.byweekday.contains(&weekday) && !is_nth {
                return Ok(false);
            }
        }

        if !self.byweekno.is_empty() {
            let in_week = masks.yearday_is_in_weekno.get(yearday).copied().unwrap_or(false);
            if !in_week {
                return Ok(false);
            }
        }

        let interval = i64::from(self.interval);
        let start_year = i64::from(self.dtstart.year());
        let start_month = i64::from(self.dtstart.month());

        match self.freq {
            Frequency::Yearly => {
                if (i64::from(year) - start_year) % interval != 0 {
                    return Ok(false);
                }
            }
            Frequency::Monthly => {
                let diff = (12 - start_month) + 12 * (i64::from(year) - start_year - 1) + i64::from(month);
                if diff % interval != 0 {
                    return Ok(false);
                }
            }
            Frequency::Weekly => {
                let days = civil_day_diff(self.dtstart.date(), civil.date());
                let start_wd = i32::from(Weekday::from_jiff(self.dtstart.weekday()).iso_number());
                let aligned = days + i64::from(pymod(start_wd - i32::from(self.wkst), 7));
                let weeks = aligned / 7;
                if weeks % interval != 0 {
                    return Ok(false);
                }
            }
            Frequency::Daily => {
                let days = civil_day_diff(self.dtstart.date(), civil.date());
                if days % interval != 0 {
                    return Ok(false);
                }
            }
            Frequency::Hourly => {
                let days = civil_day_diff(self.dtstart.date(), civil.date());
                let hours = days * 24 + (i64::from(civil.hour()) - i64::from(self.dtstart.hour()));
                if hours < 0 || hours % interval != 0 {
                    return Ok(false);
                }
            }
            Frequency::Minutely => {
                let days = civil_day_diff(self.dtstart.date(), civil.date());
                let mins = days * 1_440
                    + (i64::from(civil.hour()) - i64::from(self.dtstart.hour())) * 60
                    + (i64::from(civil.minute()) - i64::from(self.dtstart.minute()));
                if mins < 0 || mins % interval != 0 {
                    return Ok(false);
                }
            }
            Frequency::Secondly => {
                let days = civil_day_diff(self.dtstart.date(), civil.date());
                let secs = days * 86_400
                    + (i64::from(civil.hour()) - i64::from(self.dtstart.hour())) * 3_600
                    + (i64::from(civil.minute()) - i64::from(self.dtstart.minute())) * 60
                    + (i64::from(civil.second()) - i64::from(self.dtstart.second()));
                if secs < 0 || secs % interval != 0 {
                    return Ok(false);
                }
            }
        }

        Ok(true)
    }

    /// Returns the total number of occurrences, corresponding to PHP's `Countable::count()`.
    pub fn count(&self) -> Result<usize, RRuleError> {
        if self.is_infinite() {
            return Err(RRuleError::InfiniteRule);
        }
        let max_allowed = self.limits.max_occurrences();
        let mut total: usize = 0;
        for item in self.iter() {
            let _ = item?;
            total += 1;
            if total > max_allowed {
                return Err(RRuleError::OccurrenceLimitExceeded { limit: max_allowed });
            }
        }
        Ok(total)
    }

    /// Returns the 0-based `offset`-th occurrence, corresponding to PHP's `ArrayAccess::offsetGet`.
    pub fn get(&self, offset: usize) -> Result<Option<ZonedDateTime>, RRuleError> {
        for (i, item) in self.iter().enumerate() {
            let dt = item?;
            if i == offset {
                return Ok(Some(dt));
            }
        }
        Ok(None)
    }

    /// Returns `true` if the 0-based `offset` exists, corresponding to PHP's
    /// `ArrayAccess::offsetExists`.
    pub fn offset_exists(&self, offset: usize) -> Result<bool, RRuleError> {
        if self.is_infinite() {
            return Err(RRuleError::InfiniteRule);
        }
        Ok(offset < self.count()?)
    }

    pub(crate) fn byweekday_plain(&self) -> &[u8] {
        &self.byweekday
    }

    pub(crate) fn byweekday_nth(&self) -> &[(u8, i8)] {
        &self.byweekday_nth
    }

    pub(crate) fn bymonthday_pos(&self) -> &[u8] {
        &self.bymonthday
    }

    pub(crate) fn bymonthday_neg(&self) -> &[i8] {
        &self.bymonthday_negative
    }

    pub(crate) fn byyearday(&self) -> &[i16] {
        &self.byyearday
    }

    pub(crate) fn byweekno(&self) -> &[i8] {
        &self.byweekno
    }

    pub(crate) fn bymonth(&self) -> &[u8] {
        &self.bymonth
    }

    pub(crate) fn bysetpos(&self) -> &[i16] {
        &self.bysetpos
    }

    pub(crate) fn byhour_sorted(&self) -> &[u8] {
        self.byhour.as_deref().unwrap_or(&[])
    }

    pub(crate) fn byminute_sorted(&self) -> &[u8] {
        self.byminute.as_deref().unwrap_or(&[])
    }

    pub(crate) fn bysecond_sorted(&self) -> &[u8] {
        self.bysecond.as_deref().unwrap_or(&[])
    }

    fn build_masks(&self, year: i16, month: u8, budget: &StepBudget) -> Result<YearMasks, RRuleError> {
        let jan1 = Date::new(year, 1, 1).map_err(|_| RRuleError::DateOutOfRange {
            min_year: self.limits.min_year(),
            max_year: self.limits.max_year(),
        })?;
        let leap = is_leap_year(year);
        let year_len = if leap { 366 } else { 365 };
        let weekday_of_jan1 = Weekday::from_jiff(jan1.weekday()).iso_number();

        let mut masks = YearMasks {
            year,
            month,
            leap,
            year_len,
            weekday_of_jan1,
            yearday_is_in_weekno: Vec::new(),
            yearday_is_nth_weekday: Vec::new(),
        };

        if !self.byweekno.is_empty() {
            self.build_weekno_mask(year, &mut masks, budget)?;
        }
        if !self.byweekday_nth.is_empty() {
            self.build_nth_weekday_mask(month, &mut masks, budget)?;
        }

        Ok(masks)
    }

    fn rebuild_nth_weekday_mask(
        &self,
        month: u8,
        masks: &mut YearMasks,
        budget: &StepBudget,
    ) -> Result<(), RRuleError> {
        masks.month = month;
        if !self.byweekday_nth.is_empty() {
            self.build_nth_weekday_mask(month, masks, budget)?;
        }
        Ok(())
    }

    fn build_nth_weekday_mask(
        &self,
        month: u8,
        masks: &mut YearMasks,
        budget: &StepBudget,
    ) -> Result<(), RRuleError> {
        let len = masks.year_len + 7;
        masks.yearday_is_nth_weekday.clear();
        masks.yearday_is_nth_weekday.resize(len, false);

        let bounds = masks.last_day_of_month();
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        match self.freq {
            Frequency::Yearly => {
                if !self.bymonth.is_empty() {
                    for &m in &self.bymonth {
                        let first = bounds[usize::from(m) - 1];
                        let last = bounds[usize::from(m)] - 1;
                        ranges.push((first, last));
                    }
                } else {
                    ranges.push((0, masks.year_len - 1));
                }
            }
            Frequency::Monthly => {
                let first = bounds[usize::from(month) - 1];
                let last = bounds[usize::from(month)] - 1;
                ranges.push((first, last));
            }
            _ => {}
        }

        for (first, last) in ranges {
            for &(weekday, nth) in &self.byweekday_nth {
                budget.charge()?;
                let idx_i32 = if nth < 0 {
                    let base = (last as i32) + (i32::from(nth) + 1) * 7;
                    if base < 0 {
                        continue;
                    }
                    let wd_at_base = i32::from(masks.weekday_of(base as usize));
                    base - pymod(wd_at_base - i32::from(weekday), 7)
                } else {
                    let base = (first as i32) + (i32::from(nth) - 1) * 7;
                    let wd_at_base = i32::from(masks.weekday_of(base as usize));
                    base + (7 - wd_at_base + i32::from(weekday)) % 7
                };
                if idx_i32 >= first as i32
                    && idx_i32 <= last as i32
                    && let Some(slot) = masks.yearday_is_nth_weekday.get_mut(idx_i32 as usize)
                {
                    *slot = true;
                }
            }
        }
        Ok(())
    }

    fn build_weekno_mask(
        &self,
        year: i16,
        masks: &mut YearMasks,
        budget: &StepBudget,
    ) -> Result<(), RRuleError> {
        let len = masks.year_len + 7;
        masks.yearday_is_in_weekno.clear();
        masks.yearday_is_in_weekno.resize(len, false);

        let wkst = i32::from(self.wkst);
        let wd1 = i32::from(masks.weekday_of_jan1);
        let first_wkst = (7 - wd1 + wkst) % 7;

        // Matches rlanvin/php-rrule v3.0.0 buildWeeknoMask (see upstream issue rlanvin/php-rrule#174).
        let (first_wkst_offset, nb_days) = if first_wkst >= 4 {
            (0_i32, masks.year_len as i32 + wd1 - wkst)
        } else {
            (first_wkst, masks.year_len as i32 - first_wkst)
        };
        let nb_weeks = (nb_days / 7) + ((nb_days % 7) / 4);

        for &raw_n in &self.byweekno {
            budget.charge()?;
            let mut n = i32::from(raw_n);
            if n < 0 {
                n += nb_weeks + 1;
            }
            if n <= 0 || n > nb_weeks {
                continue;
            }
            let mut i = if n > 1 {
                let mut start = first_wkst_offset + (n - 1) * 7;
                if first_wkst_offset != first_wkst {
                    start -= 7 - first_wkst;
                }
                start
            } else {
                first_wkst_offset
            };

            for _ in 0..7 {
                if i >= 0
                    && let Some(slot) = masks.yearday_is_in_weekno.get_mut(i as usize)
                {
                    *slot = true;
                }
                i += 1;
                if i >= 0 && i32::from(masks.weekday_of(i as usize)) == wkst {
                    break;
                }
            }
        }

        if self.byweekno.contains(&1) {
            let mut i = first_wkst_offset + nb_weeks * 7;
            if first_wkst_offset != first_wkst {
                i -= 7 - first_wkst;
            }
            if i >= 0 && (i as usize) < masks.year_len {
                for _ in 0..7 {
                    if let Some(slot) = masks.yearday_is_in_weekno.get_mut(i as usize) {
                        *slot = true;
                    }
                    i += 1;
                    if i32::from(masks.weekday_of(i as usize)) == wkst {
                        break;
                    }
                }
            }
        }

        if first_wkst_offset > 0 {
            let nb_weeks_last_year = if self.byweekno.contains(&-1) {
                -1
            } else {
                let prev_year = year.checked_sub(1).ok_or(RRuleError::DateOutOfRange {
                    min_year: self.limits.min_year(),
                    max_year: self.limits.max_year(),
                })?;
                let prev_jan1 = Date::new(prev_year, 1, 1).map_err(|_| RRuleError::DateOutOfRange {
                    min_year: self.limits.min_year(),
                    max_year: self.limits.max_year(),
                })?;
                let prev_wd1 = i32::from(Weekday::from_jiff(prev_jan1.weekday()).iso_number());
                let prev_first_wkst = (7 - prev_wd1 + wkst) % 7;
                let prev_year_len = if is_leap_year(prev_year) { 366 } else { 365 };
                if prev_first_wkst >= 4 {
                    52 + (((prev_year_len + ((prev_wd1 - wkst) % 7)) % 7) / 4)
                } else {
                    52 + (((masks.year_len as i32 - first_wkst_offset) % 7) / 4)
                }
            };

            if let Ok(target) = i8::try_from(nb_weeks_last_year)
                && self.byweekno.contains(&target)
            {
                for i in 0..(first_wkst_offset as usize) {
                    if let Some(slot) = masks.yearday_is_in_weekno.get_mut(i) {
                        *slot = true;
                    }
                }
            }
        }

        Ok(())
    }

    fn get_day_set(
        &self,
        year: i16,
        month: u8,
        day: u8,
        masks: &YearMasks,
    ) -> Result<Vec<usize>, RRuleError> {
        match self.freq {
            Frequency::Yearly => Ok((0..masks.year_len).collect()),
            Frequency::Monthly => {
                let bounds = masks.last_day_of_month();
                let start = bounds[usize::from(month) - 1];
                let stop = bounds[usize::from(month)];
                Ok((start..stop).collect())
            }
            Frequency::Weekly => {
                let d = Date::new(year, month as i8, day as i8).map_err(|_| RRuleError::DateOutOfRange {
                    min_year: self.limits.min_year(),
                    max_year: self.limits.max_year(),
                })?;
                let mut i = (d.day_of_year() - 1) as usize;
                let mut set = Vec::with_capacity(7);
                for _ in 0..7 {
                    set.push(i);
                    i += 1;
                    if masks.weekday_of(i) == self.wkst {
                        break;
                    }
                }
                Ok(set)
            }
            Frequency::Daily | Frequency::Hourly | Frequency::Minutely | Frequency::Secondly => {
                let d = Date::new(year, month as i8, day as i8).map_err(|_| RRuleError::DateOutOfRange {
                    min_year: self.limits.min_year(),
                    max_year: self.limits.max_year(),
                })?;
                Ok(vec![(d.day_of_year() - 1) as usize])
            }
        }
    }
}

impl fmt::Display for RRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.rfc_string(true))
    }
}

impl Recurrence for RRule {
    fn is_finite(&self) -> bool {
        Self::is_finite(self)
    }

    fn get_occurrences(&self, limit: Option<usize>) -> Result<Vec<ZonedDateTime>, RRuleError> {
        Self::get_occurrences(self, limit)
    }

    fn get_occurrences_between(
        &self,
        begin: Option<&ZonedDateTime>,
        end: Option<&ZonedDateTime>,
        limit: Option<usize>,
    ) -> Result<Vec<ZonedDateTime>, RRuleError> {
        Self::get_occurrences_between(self, begin, end, limit)
    }

    fn get_occurrences_after(
        &self,
        date: &ZonedDateTime,
        inclusive: bool,
        limit: Option<usize>,
    ) -> Result<Vec<ZonedDateTime>, RRuleError> {
        Self::get_occurrences_after(self, date, inclusive, limit)
    }

    fn get_nth_occurrence_after(
        &self,
        date: &ZonedDateTime,
        index: usize,
    ) -> Result<Option<ZonedDateTime>, RRuleError> {
        Self::get_nth_occurrence_after(self, date, index)
    }

    fn get_occurrences_before(
        &self,
        date: &ZonedDateTime,
        inclusive: bool,
        limit: Option<usize>,
    ) -> Result<Vec<ZonedDateTime>, RRuleError> {
        Self::get_occurrences_before(self, date, inclusive, limit)
    }

    fn get_nth_occurrence_before(
        &self,
        date: &ZonedDateTime,
        index: usize,
    ) -> Result<Option<ZonedDateTime>, RRuleError> {
        Self::get_nth_occurrence_before(self, date, index)
    }

    fn get_nth_occurrence_from(
        &self,
        date: &ZonedDateTime,
        index: isize,
    ) -> Result<Option<ZonedDateTime>, RRuleError> {
        Self::get_nth_occurrence_from(self, date, index)
    }

    fn occurs_at(&self, date: &ZonedDateTime) -> Result<bool, RRuleError> {
        Self::occurs_at(self, date)
    }

    fn count(&self) -> Result<usize, RRuleError> {
        Self::count(self)
    }

    fn get(&self, offset: usize) -> Result<Option<ZonedDateTime>, RRuleError> {
        Self::get(self, offset)
    }

    fn offset_exists(&self, offset: usize) -> Result<bool, RRuleError> {
        Self::offset_exists(self, offset)
    }
}

/// Lazy, bounded iterator over the occurrences of an [`RRule`].
pub struct RRuleIter<'a> {
    rule: &'a RRule,
    limits: Limits,
    budget: StepBudget,
    done: bool,
    initialized: bool,

    year: i16,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,

    masks: Option<YearMasks>,
    subdaily_time_excluded: bool,
    cycle_days: Vec<usize>,
    day_idx: usize,
    time_idx: usize,
    cycle_active: bool,
    cycle_dayset_empty: bool,
    bysetpos_pending: VecDeque<(ZonedDateTime, bool)>,
    total_yielded: usize,
    empty_cycles: usize,
}

impl<'a> RRuleIter<'a> {
    fn new(rule: &'a RRule, limits: Limits, budget: StepBudget) -> Self {
        Self {
            rule,
            limits,
            budget,
            done: false,
            initialized: false,
            year: 0,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
            masks: None,
            subdaily_time_excluded: false,
            cycle_days: Vec::new(),
            day_idx: 0,
            time_idx: 0,
            cycle_active: false,
            cycle_dayset_empty: false,
            bysetpos_pending: VecDeque::new(),
            total_yielded: 0,
            empty_cycles: 0,
        }
    }

    fn current_timeset_len(&self) -> usize {
        if self.subdaily_time_excluded {
            return 0;
        }
        match self.rule.freq {
            Frequency::Hourly => {
                let ms = self.rule.byminute.as_deref().unwrap_or(&[]);
                let ss = self.rule.bysecond.as_deref().unwrap_or(&[]);
                ms.len().saturating_mul(ss.len())
            }
            Frequency::Minutely => self.rule.bysecond.as_deref().map_or(0, <[u8]>::len),
            Frequency::Secondly => 1,
            _ => self.rule.timeset.len(),
        }
    }

    fn current_timeset_get(&self, idx: usize) -> Option<(u8, u8, u8)> {
        if self.subdaily_time_excluded {
            return None;
        }
        match self.rule.freq {
            Frequency::Hourly => {
                let ms = self.rule.byminute.as_deref().unwrap_or(&[]);
                let ss = self.rule.bysecond.as_deref().unwrap_or(&[]);
                if ss.is_empty() {
                    return None;
                }
                let m = *ms.get(idx / ss.len())?;
                let s = *ss.get(idx % ss.len())?;
                Some((self.hour, m, s))
            }
            Frequency::Minutely => {
                let ss = self.rule.bysecond.as_deref().unwrap_or(&[]);
                let s = *ss.get(idx)?;
                Some((self.hour, self.minute, s))
            }
            Frequency::Secondly => (idx == 0).then_some((self.hour, self.minute, self.second)),
            _ => self.rule.timeset.get(idx).copied(),
        }
    }

    fn bump_steps(&mut self) -> Result<(), RRuleError> {
        if let Err(err) = self.budget.charge() {
            self.done = true;
            return Err(err);
        }
        Ok(())
    }

    fn init(&mut self) -> Result<(), RRuleError> {
        let ds = &self.rule.dtstart;
        if self.rule.freq == Frequency::Weekly {
            let wd = i32::from(Weekday::from_jiff(ds.weekday()).iso_number());
            let back = pymod(wd - i32::from(self.rule.wkst), 7);
            let span = Span::new()
                .try_days(i64::from(back))
                .map_err(|_| RRuleError::DateOutOfRange {
                    min_year: self.limits.min_year(),
                    max_year: self.limits.max_year(),
                })?;
            let aligned_date = ds
                .date()
                .checked_sub(span)
                .map_err(|_| RRuleError::DateOutOfRange {
                    min_year: self.limits.min_year(),
                    max_year: self.limits.max_year(),
                })?;
            self.year = aligned_date.year();
            self.month = aligned_date.month() as u8;
            self.day = aligned_date.day() as u8;
            self.hour = ds.hour() as u8;
            self.minute = ds.minute() as u8;
            self.second = ds.second() as u8;
        } else {
            self.year = ds.year();
            self.month = ds.month() as u8;
            self.day = ds.day() as u8;
            self.hour = ds.hour() as u8;
            self.minute = ds.minute() as u8;
            self.second = ds.second() as u8;
        }

        if self.rule.freq >= Frequency::Hourly {
            let hour_excluded = self.rule.freq >= Frequency::Hourly
                && self.rule.byhour.as_ref().is_some_and(|h| !h.contains(&self.hour));
            let min_excluded = self.rule.freq >= Frequency::Minutely
                && self
                    .rule
                    .byminute
                    .as_ref()
                    .is_some_and(|m| !m.contains(&self.minute));
            let sec_excluded = self.rule.freq >= Frequency::Secondly
                && self
                    .rule
                    .bysecond
                    .as_ref()
                    .is_some_and(|s| !s.contains(&self.second));
            self.subdaily_time_excluded = hour_excluded || min_excluded || sec_excluded;
        }
        self.initialized = true;
        Ok(())
    }

    fn max_empty_cycles(&self) -> usize {
        match self.rule.freq {
            Frequency::Yearly => MAX_CYCLES_YEARLY,
            Frequency::Monthly => MAX_CYCLES_MONTHLY,
            Frequency::Weekly => MAX_CYCLES_WEEKLY,
            Frequency::Daily | Frequency::Hourly | Frequency::Minutely | Frequency::Secondly => {
                MAX_CYCLES_DAILY
            }
        }
    }

    fn prepare_cycle(&mut self) -> Result<(), RRuleError> {
        let max_empty = self.max_empty_cycles();
        if self.empty_cycles >= max_empty {
            self.done = true;
            return Ok(());
        }
        self.empty_cycles += 1;
        self.bump_steps()?;

        // Check year bounds. If UNTIL is set and we've passed UNTIL's year, stop cleanly.
        if let Some(until) = &self.rule.until
            && self.year > until.year().saturating_add(1)
        {
            self.done = true;
            return Ok(());
        }
        if self.year < self.limits.min_year() || self.year > self.limits.max_year() {
            self.done = true;
            return Err(RRuleError::DateOutOfRange {
                min_year: self.limits.min_year(),
                max_year: self.limits.max_year(),
            });
        }

        // Ensure year/month masks are current.
        let need_new_year = self.masks.as_ref().is_none_or(|m| m.year != self.year);
        if need_new_year {
            self.masks = Some(self.rule.build_masks(self.year, self.month, &self.budget)?);
        } else if let Some(m) = self.masks.as_mut()
            && m.month != self.month
        {
            self.rule.rebuild_nth_weekday_mask(self.month, m, &self.budget)?;
        }

        let Some(masks) = self.masks.as_ref() else {
            self.done = true;
            return Ok(());
        };

        let raw_dayset = self.rule.get_day_set(self.year, self.month, self.day, masks)?;

        // Filter dayset by BYxxx criteria (bounded at <= 366 days).
        let mut filtered_days = Vec::new();
        for yearday in raw_dayset {
            let (m, md, md_neg) = yearday_to_month_day(yearday, masks.leap);
            if !self.rule.bymonth.is_empty() && !self.rule.bymonth.contains(&m) {
                continue;
            }
            if !self.rule.byweekno.is_empty()
                && !masks.yearday_is_in_weekno.get(yearday).copied().unwrap_or(false)
            {
                continue;
            }
            if !self.rule.byyearday.is_empty() {
                let pos = (yearday + 1) as i16;
                let neg = -((masks.year_len as i32 - yearday as i32) as i16);
                if !self.rule.byyearday.contains(&pos) && !self.rule.byyearday.contains(&neg) {
                    continue;
                }
            }
            if (!self.rule.bymonthday.is_empty() || !self.rule.bymonthday_negative.is_empty())
                && !self.rule.bymonthday.contains(&md)
                && !self.rule.bymonthday_negative.contains(&md_neg)
            {
                continue;
            }
            if (!self.rule.byweekday.is_empty() || !self.rule.byweekday_nth.is_empty())
                && !self.rule.byweekday.contains(&masks.weekday_of(yearday))
                && !masks
                    .yearday_is_nth_weekday
                    .get(yearday)
                    .copied()
                    .unwrap_or(false)
            {
                continue;
            }
            filtered_days.push(yearday);
        }

        let dayset_was_empty = filtered_days.is_empty();
        self.cycle_dayset_empty = dayset_was_empty;

        let timeset_len = self.current_timeset_len();
        if !self.rule.bysetpos.is_empty() && timeset_len > 0 {
            // BYSETPOS is bounded by max_list_items (<= 64) and deduplicated, so we only
            // materialize the selected indices and sort them chronologically.
            let tz = self.rule.dtstart.time_zone();
            let mut selected: Vec<(ZonedDateTime, bool)> = Vec::new();
            let mut seen_keys: BTreeSet<(usize, u8, u8, u8)> = BTreeSet::new();
            let n = timeset_len as isize;
            let total_len = n.saturating_mul(filtered_days.len() as isize);

            for &raw_pos in &self.rule.bysetpos {
                let pos = if raw_pos < 0 {
                    total_len + isize::from(raw_pos)
                } else {
                    isize::from(raw_pos) - 1
                };
                if pos < 0 || pos >= total_len {
                    continue;
                }
                let div = (pos / n) as usize;
                let rem = (pos % n) as usize;
                if let (Some(&yearday), Some((h, min, s))) =
                    (filtered_days.get(div), self.current_timeset_get(rem))
                    && seen_keys.insert((yearday, h, min, s))
                {
                    self.bump_steps()?;
                    let dt = make_occurrence(self.year, yearday, h, min, s, tz, self.limits)?;
                    selected.push(dt);
                }
            }
            selected.sort_by_key(|(dt, _)| dt.timestamp());
            self.bysetpos_pending.extend(selected);
            self.cycle_days.clear();
            self.day_idx = 0;
            self.time_idx = 0;
            self.cycle_active = true;
        } else {
            // Stream day/time pairs lazily without buffering the cross-product.
            self.cycle_days = filtered_days;
            self.day_idx = 0;
            self.time_idx = 0;
            self.cycle_active = true;
        }

        Ok(())
    }

    pub(crate) fn next_with_shift_flag(&mut self) -> Option<Result<(ZonedDateTime, bool), RRuleError>> {
        if self.done {
            return None;
        }
        if !self.initialized
            && let Err(e) = self.init()
        {
            self.done = true;
            return Some(Err(e));
        }

        let dtstart_ts = self.rule.dtstart.timestamp();
        let until_ts = self.rule.until.as_ref().map(ZonedDateTime::timestamp);
        let tz = self.rule.dtstart.time_zone();

        loop {
            if let Some((occ, shifted)) = self.bysetpos_pending.pop_front() {
                let occ_ts = occ.timestamp();
                if let Some(u) = until_ts
                    && occ_ts > u
                {
                    self.done = true;
                    self.bysetpos_pending.clear();
                    return None;
                }
                if occ_ts < dtstart_ts {
                    continue;
                }
                if let Some(c) = self.rule.count
                    && self.total_yielded >= c
                {
                    self.done = true;
                    self.bysetpos_pending.clear();
                    return None;
                }
                self.total_yielded += 1;
                self.empty_cycles = 0;
                if let Some(c) = self.rule.count
                    && self.total_yielded >= c
                {
                    self.done = true;
                    self.bysetpos_pending.clear();
                }
                return Some(Ok((occ, shifted)));
            }

            if self.cycle_active {
                let timeset_len = self.current_timeset_len();
                if self.day_idx < self.cycle_days.len() && timeset_len > 0 {
                    let yearday = self.cycle_days[self.day_idx];
                    let Some((h, min, s)) = self.current_timeset_get(self.time_idx) else {
                        self.cycle_active = false;
                        continue;
                    };
                    self.time_idx += 1;
                    if self.time_idx >= timeset_len {
                        self.time_idx = 0;
                        self.day_idx += 1;
                    }

                    if let Err(e) = self.bump_steps() {
                        return Some(Err(e));
                    }
                    let (occ, shifted) = match make_occurrence(self.year, yearday, h, min, s, tz, self.limits)
                    {
                        Ok(pair) => pair,
                        Err(e) => {
                            self.done = true;
                            return Some(Err(e));
                        }
                    };
                    let occ_ts = occ.timestamp();
                    if let Some(u) = until_ts
                        && occ_ts > u
                    {
                        self.done = true;
                        return None;
                    }
                    if occ_ts < dtstart_ts {
                        continue;
                    }
                    if let Some(c) = self.rule.count
                        && self.total_yielded >= c
                    {
                        self.done = true;
                        return None;
                    }
                    self.total_yielded += 1;
                    self.empty_cycles = 0;
                    if let Some(c) = self.rule.count
                        && self.total_yielded >= c
                    {
                        self.done = true;
                    }
                    return Some(Ok((occ, shifted)));
                }

                // Current cycle finished: advance to next period.
                self.cycle_active = false;
                if self.done {
                    return None;
                }
                if let Err(e) = self.advance_period(self.cycle_dayset_empty) {
                    self.done = true;
                    return Some(Err(e));
                }
                if self.done {
                    return None;
                }
                continue;
            }

            if self.done {
                return None;
            }
            if let Err(e) = self.prepare_cycle() {
                self.done = true;
                return Some(Err(e));
            }
            if self.done && self.bysetpos_pending.is_empty() && !self.cycle_active {
                return None;
            }
        }
    }

    fn advance_period(&mut self, dayset_was_empty: bool) -> Result<(), RRuleError> {
        let interval = i64::from(self.rule.interval);
        let mut days_increment: i64 = 0;

        match self.rule.freq {
            Frequency::Yearly => {
                let next_year = i64::from(self.year).saturating_add(interval);
                if let Some(until) = &self.rule.until {
                    let bound = if self.rule.byweekno.is_empty() {
                        i64::from(until.year())
                    } else {
                        i64::from(until.year()).saturating_add(1)
                    };
                    if next_year > bound {
                        self.done = true;
                        return Ok(());
                    }
                }
                if next_year > i64::from(self.limits.max_year())
                    || next_year < i64::from(self.limits.min_year())
                {
                    self.done = true;
                    return Err(RRuleError::DateOutOfRange {
                        min_year: self.limits.min_year(),
                        max_year: self.limits.max_year(),
                    });
                }
                self.year = next_year as i16;
            }
            Frequency::Monthly => {
                let mut total_months = i64::from(self.month).saturating_add(interval);
                let mut next_year = i64::from(self.year);
                if total_months > 12 {
                    let div = total_months / 12;
                    let rem = total_months % 12;
                    if rem == 0 {
                        total_months = 12;
                        next_year = next_year.saturating_add(div - 1);
                    } else {
                        total_months = rem;
                        next_year = next_year.saturating_add(div);
                    }
                }
                if let Some(until) = &self.rule.until {
                    let bound = if self.rule.byweekno.is_empty() {
                        i64::from(until.year())
                    } else {
                        i64::from(until.year()).saturating_add(1)
                    };
                    if next_year > bound {
                        self.done = true;
                        return Ok(());
                    }
                }
                if next_year > i64::from(self.limits.max_year())
                    || next_year < i64::from(self.limits.min_year())
                {
                    self.done = true;
                    return Err(RRuleError::DateOutOfRange {
                        min_year: self.limits.min_year(),
                        max_year: self.limits.max_year(),
                    });
                }
                self.year = next_year as i16;
                self.month = total_months as u8;
            }
            Frequency::Weekly => {
                days_increment = interval.saturating_mul(7);
            }
            Frequency::Daily => {
                days_increment = interval;
            }
            Frequency::Hourly => {
                let mut h = i64::from(self.hour);
                if dayset_was_empty {
                    h = h.saturating_add(((23 - h) / interval).saturating_mul(interval));
                }
                let mut found = false;
                for _ in 0..MAX_CYCLES_HOURLY {
                    self.bump_steps()?;
                    h = h.saturating_add(interval);
                    let div = h / 24;
                    let rem = h % 24;
                    if div > 0 {
                        h = rem;
                        days_increment = days_increment.saturating_add(div);
                    }
                    let h_u8 = h as u8;
                    if self
                        .rule
                        .byhour
                        .as_ref()
                        .is_none_or(|allowed| allowed.contains(&h_u8))
                    {
                        self.hour = h_u8;
                        found = true;
                        break;
                    }
                }
                if !found {
                    self.done = true;
                    return Ok(());
                }
                self.subdaily_time_excluded = false;
            }
            Frequency::Minutely => {
                let mut h = i64::from(self.hour);
                let mut m = i64::from(self.minute);
                if dayset_was_empty {
                    let cur = h * 60 + m;
                    m = m.saturating_add(((1439 - cur) / interval).saturating_mul(interval));
                }
                let mut found = false;
                for _ in 0..MAX_CYCLES_MINUTELY {
                    self.bump_steps()?;
                    m = m.saturating_add(interval);
                    let div = m / 60;
                    let rem = m % 60;
                    if div > 0 {
                        m = rem;
                        h = h.saturating_add(div);
                        let hdiv = h / 24;
                        let hrem = h % 24;
                        if hdiv > 0 {
                            h = hrem;
                            days_increment = days_increment.saturating_add(hdiv);
                        }
                    }
                    let h_u8 = h as u8;
                    let m_u8 = m as u8;
                    let h_ok = self
                        .rule
                        .byhour
                        .as_ref()
                        .is_none_or(|allowed| allowed.contains(&h_u8));
                    let m_ok = self
                        .rule
                        .byminute
                        .as_ref()
                        .is_none_or(|allowed| allowed.contains(&m_u8));
                    if h_ok && m_ok {
                        self.hour = h_u8;
                        self.minute = m_u8;
                        found = true;
                        break;
                    }
                }
                if !found {
                    self.done = true;
                    return Ok(());
                }
                self.subdaily_time_excluded = false;
            }
            Frequency::Secondly => {
                let mut h = i64::from(self.hour);
                let mut m = i64::from(self.minute);
                let mut s = i64::from(self.second);
                if dayset_was_empty {
                    let cur = h * 3600 + m * 60 + s;
                    s = s.saturating_add(((86_399 - cur) / interval).saturating_mul(interval));
                }
                let mut found = false;
                for _ in 0..MAX_CYCLES_SECONDLY {
                    self.bump_steps()?;
                    s = s.saturating_add(interval);
                    let div = s / 60;
                    let rem = s % 60;
                    if div > 0 {
                        s = rem;
                        m = m.saturating_add(div);
                        let mdiv = m / 60;
                        let mrem = m % 60;
                        if mdiv > 0 {
                            m = mrem;
                            h = h.saturating_add(mdiv);
                            let hdiv = h / 24;
                            let hrem = h % 24;
                            if hdiv > 0 {
                                h = hrem;
                                days_increment = days_increment.saturating_add(hdiv);
                            }
                        }
                    }
                    let h_u8 = h as u8;
                    let m_u8 = m as u8;
                    let s_u8 = s as u8;
                    let h_ok = self
                        .rule
                        .byhour
                        .as_ref()
                        .is_none_or(|allowed| allowed.contains(&h_u8));
                    let m_ok = self
                        .rule
                        .byminute
                        .as_ref()
                        .is_none_or(|allowed| allowed.contains(&m_u8));
                    let s_ok = self
                        .rule
                        .bysecond
                        .as_ref()
                        .is_none_or(|allowed| allowed.contains(&s_u8));
                    if h_ok && m_ok && s_ok {
                        self.hour = h_u8;
                        self.minute = m_u8;
                        self.second = s_u8;
                        found = true;
                        break;
                    }
                }
                if !found {
                    self.done = true;
                    return Ok(());
                }
                self.subdaily_time_excluded = false;
            }
        }

        if days_increment > 0 {
            let cur = Date::new(self.year, self.month as i8, self.day as i8).map_err(|_| {
                RRuleError::DateOutOfRange {
                    min_year: self.limits.min_year(),
                    max_year: self.limits.max_year(),
                }
            })?;
            let next_date = Span::new()
                .try_days(days_increment)
                .ok()
                .and_then(|span| cur.checked_add(span).ok());
            let Some(next_date) = next_date else {
                self.done = true;
                if self.rule.until.is_some() {
                    return Ok(());
                }
                return Err(RRuleError::DateOutOfRange {
                    min_year: self.limits.min_year(),
                    max_year: self.limits.max_year(),
                });
            };
            if let Some(until) = &self.rule.until
                && next_date.year() > until.year().saturating_add(1)
            {
                self.done = true;
                return Ok(());
            }
            if next_date.year() > self.limits.max_year() || next_date.year() < self.limits.min_year() {
                self.done = true;
                return Err(RRuleError::DateOutOfRange {
                    min_year: self.limits.min_year(),
                    max_year: self.limits.max_year(),
                });
            }
            self.year = next_date.year();
            self.month = next_date.month() as u8;
            self.day = next_date.day() as u8;
        }

        Ok(())
    }
}

impl Iterator for RRuleIter<'_> {
    type Item = Result<ZonedDateTime, RRuleError>;

    fn next(&mut self) -> Option<Self::Item> {
        self.next_with_shift_flag().map(|res| res.map(|(dt, _)| dt))
    }
}

fn check_list_len(len: usize, kind: &'static str, limits: &Limits) -> Result<(), RRuleError> {
    if len > limits.max_list_items() {
        return Err(RRuleError::InputLimitExceeded {
            kind,
            actual: len,
            limit: limits.max_list_items(),
        });
    }
    Ok(())
}

fn format_rfc_local(dt: &ZonedDateTime) -> String {
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second()
    )
}

fn join_display<T: fmt::Display>(items: &[T]) -> String {
    items
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

fn civil_day_diff(start: Date, end: Date) -> i64 {
    start
        .until(end)
        .map(|span| i64::from(span.get_days()))
        .unwrap_or(0)
}

fn make_occurrence(
    year: i16,
    yearday: usize,
    hour: u8,
    minute: u8,
    second: u8,
    tz: &TimeZone,
    limits: Limits,
) -> Result<(ZonedDateTime, bool), RRuleError> {
    let jan1 = Date::new(year, 1, 1).map_err(|_| RRuleError::DateOutOfRange {
        min_year: limits.min_year(),
        max_year: limits.max_year(),
    })?;
    let day_span = Span::new()
        .try_days(yearday as i64)
        .map_err(|_| RRuleError::DateOutOfRange {
            min_year: limits.min_year(),
            max_year: limits.max_year(),
        })?;
    let date = jan1
        .checked_add(day_span)
        .map_err(|_| RRuleError::DateOutOfRange {
            min_year: limits.min_year(),
            max_year: limits.max_year(),
        })?;
    if date.year() < limits.min_year() || date.year() > limits.max_year() {
        return Err(RRuleError::DateOutOfRange {
            min_year: limits.min_year(),
            max_year: limits.max_year(),
        });
    }
    if second == 60 {
        let base_time =
            Time::new(hour as i8, minute as i8, 59, 0).map_err(|e| RRuleError::InvalidDate(e.to_string()))?;
        let base_dt = DateTime::from_parts(date, base_time);
        let one_sec = Span::new()
            .try_seconds(1)
            .map_err(|e| RRuleError::InvalidDate(e.to_string()))?;
        let rolled = base_dt
            .checked_add(one_sec)
            .map_err(|e| RRuleError::InvalidDate(e.to_string()))?;
        let zdt = rolled
            .to_zoned_datetime(tz.clone())
            .map_err(|e| RRuleError::InvalidDate(e.to_string()))?;
        let shifted = zdt.datetime() != rolled;
        return Ok((zdt, shifted));
    }
    let time = Time::new(hour as i8, minute as i8, second as i8, 0)
        .map_err(|e| RRuleError::InvalidDate(e.to_string()))?;
    let civil = DateTime::from_parts(date, time);
    let zdt = civil
        .to_zoned_datetime(tz.clone())
        .map_err(|e| RRuleError::InvalidDate(e.to_string()))?;
    let shifted = zdt.datetime() != civil;
    Ok((zdt, shifted))
}
