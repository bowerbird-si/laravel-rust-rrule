//! RFC 5545 parser helpers corresponding to PHP's `RRule\RfcParser` and `RRule::parseDate`.

use std::collections::BTreeSet;

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::{Offset, TimeZone};
use jiff::{Timestamp, ZonedDateTime};

use crate::error::RRuleError;
use crate::limits::Limits;
use crate::types::{ByWeekday, Frequency, ParsedRecurrence, RRuleParts, Weekday};
use crate::tzdata_generated::map_windows_timezone;
use crate::{RRule, RSet};

/// Maximum length of untrusted input echoed in error messages.
const MAX_ERROR_SNIPPET_BYTES: usize = 64;

/// Truncates an untrusted string cleanly on a UTF-8 boundary for safe error formatting.
pub(crate) fn bounded_snippet(s: &str) -> String {
    if s.len() <= MAX_ERROR_SNIPPET_BYTES {
        return s.to_owned();
    }
    let mut end = MAX_ERROR_SNIPPET_BYTES;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &s[..end])
}

/// A parsed RFC 5545 content line (`NAME;PARAM=VAL:VALUE`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RfcLine {
    /// Property name (for example `DTSTART`, `RRULE`, `RDATE`, `EXDATE`).
    pub name: String,
    /// Property parameters (`(key, value)` pairs).
    pub params: Vec<(String, String)>,
    /// Raw property value after `:`.
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DtStartKind {
    Date,
    LocalTime,
    Utc,
    Tzid,
}

/// Validates input byte length and rejects NUL and disallowed ASCII control characters.
pub(crate) fn check_input_bytes(input: &str, limits: &Limits) -> Result<(), RRuleError> {
    if input.len() > limits.max_input_bytes() {
        return Err(RRuleError::InputLimitExceeded {
            kind: "input_bytes",
            actual: input.len(),
            limit: limits.max_input_bytes(),
        });
    }
    for &b in input.as_bytes() {
        if b == 0 {
            return Err(RRuleError::InvalidSyntax(
                "input must not contain NUL bytes".to_owned(),
            ));
        }
        if (b < 0x20 && b != b'\n' && b != b'\r' && b != b'\t') || b == 0x7f {
            return Err(RRuleError::InvalidSyntax(
                "input contains disallowed control characters".to_owned(),
            ));
        }
    }
    Ok(())
}

/// Ensures a `ZonedDateTime` has zero sub-second nanoseconds and lies within the configured year range.
pub(crate) fn normalize_zdt(dt: &ZonedDateTime, limits: &Limits) -> Result<ZonedDateTime, RRuleError> {
    let year = dt.year();
    if year < limits.min_year() || year > limits.max_year() {
        return Err(RRuleError::DateOutOfRange {
            min_year: limits.min_year(),
            max_year: limits.max_year(),
        });
    }
    if dt.subsec_nanosecond() == 0 {
        return Ok(dt.clone());
    }
    dt.with()
        .subsec_nanosecond(0)
        .build()
        .map_err(|e| RRuleError::InvalidDate(e.to_string()))
}

/// Resolves an IANA timezone name, Windows timezone name (via CLDR mapping synced from
/// `rlanvin/php-rrule`), `UTC`/`GMT`/`Z`, or fixed numeric offset (`+HH:MM`, `-HHMM`).
///
/// Corresponds to PHP's `RfcParser::parseTimeZone()`.
pub fn parse_timezone(tzid: &str) -> Result<TimeZone, RRuleError> {
    if tzid.len() > 128 || tzid.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(RRuleError::InvalidTimeZone(format!(
            "invalid timezone identifier: {:?}",
            bounded_snippet(tzid)
        )));
    }
    let trimmed = tzid.trim();
    if trimmed.is_empty() {
        return Err(RRuleError::InvalidTimeZone(
            "timezone identifier must not be empty".to_owned(),
        ));
    }

    if trimmed.eq_ignore_ascii_case("UTC")
        || trimmed.eq_ignore_ascii_case("Z")
        || trimmed.eq_ignore_ascii_case("GMT")
    {
        return Ok(TimeZone::UTC);
    }

    if let Some(offset) = parse_fixed_offset(trimmed) {
        return Ok(TimeZone::fixed(offset));
    }

    if let Some(iana) = map_windows_timezone(trimmed) {
        return TimeZone::get(iana).map_err(|_| {
            RRuleError::InvalidTimeZone(format!(
                "mapped Windows timezone {:?} -> {iana:?} not found",
                bounded_snippet(trimmed)
            ))
        });
    }

    TimeZone::get(trimmed)
        .map_err(|_| RRuleError::InvalidTimeZone(format!("unknown timezone: {:?}", bounded_snippet(trimmed))))
}

fn parse_fixed_offset(s: &str) -> Option<Offset> {
    if !s.is_ascii() {
        return None;
    }
    let bytes = s.as_bytes();
    if bytes.is_empty() || (bytes[0] != b'+' && bytes[0] != b'-') {
        return None;
    }
    let sign: i32 = if bytes[0] == b'-' { -1 } else { 1 };
    let rest = &s[1..];
    let (h_str, m_str) = if let Some((h, m)) = rest.split_once(':') {
        (h, m)
    } else if rest.len() == 4 {
        (&rest[..2], &rest[2..])
    } else if rest.len() == 2 {
        (rest, "00")
    } else {
        return None;
    };
    if h_str.len() != 2
        || m_str.len() != 2
        || !h_str.bytes().all(|b| b.is_ascii_digit())
        || !m_str.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let hours: i32 = h_str.parse().ok()?;
    let minutes: i32 = m_str.parse().ok()?;
    if hours > 23 || minutes > 59 {
        return None;
    }
    let total_secs = sign * (hours * 3600 + minutes * 60);
    Offset::from_seconds(total_secs).ok()
}

/// Converts a Unix timestamp in seconds to a UTC [`ZonedDateTime`] date-time, matching PHP's
/// `RRule::parseDate(int $timestamp)`.
pub fn parse_timestamp(seconds: i64) -> Result<ZonedDateTime, RRuleError> {
    let ts = Timestamp::from_second(seconds)
        .map_err(|e| RRuleError::InvalidDate(format!("invalid timestamp {seconds}: {e}")))?;
    Ok(ts.to_zoned_datetime(TimeZone::UTC))
}

/// Parses an RFC 5545 or ISO-8601 date / date-time string into a [`ZonedDateTime`] value with
/// sub-second precision stripped (matching PHP's `RRule::parseDate()`).
///
/// Floating date-times and date-only values default to UTC.
pub fn parse_date(input: &str) -> Result<ZonedDateTime, RRuleError> {
    parse_date_with_timezone(input, None)
}

/// Parses an RFC 5545 or ISO-8601 date / date-time string using `default_tz` when the string has
/// no explicit `Z` or numeric offset.
pub fn parse_date_with_timezone(
    input: &str,
    default_tz: Option<&TimeZone>,
) -> Result<ZonedDateTime, RRuleError> {
    if input.len() > 64 || !input.is_ascii() || input.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(RRuleError::InvalidDate(format!(
            "invalid date: {:?}",
            bounded_snippet(input)
        )));
    }
    let s = input.trim();
    if s.is_empty() {
        return Err(RRuleError::InvalidDate("empty date string".to_owned()));
    }

    // 1. RFC 5545 basic formats: YYYYMMDD, YYYYMMDDTHHMMSS, YYYYMMDDTHHMMSSZ
    if let Some(zoned) = try_parse_rfc5545_basic(s, default_tz)? {
        return Ok(zoned);
    }

    // 2. ISO-8601 extended formats:
    //    YYYY-MM-DD
    //    YYYY-MM-DD[T ]HH:MM:SS[.frac][Z|±HH:MM|±HHMM]
    if let Some(zoned) = try_parse_iso_extended(s, default_tz)? {
        return Ok(zoned);
    }

    Err(RRuleError::InvalidDate(format!(
        "failed to parse date: {:?}",
        bounded_snippet(input)
    )))
}

fn try_parse_rfc5545_basic(
    s: &str,
    default_tz: Option<&TimeZone>,
) -> Result<Option<ZonedDateTime>, RRuleError> {
    if !s.is_ascii() {
        return Ok(None);
    }
    let bytes = s.as_bytes();
    if bytes.len() == 8 && bytes.iter().all(u8::is_ascii_digit) {
        let date = parse_ymd_digits(&s[0..4], &s[4..6], &s[6..8])?;
        let dt = DateTime::from_parts(date, Time::midnight());
        let tz = default_tz.cloned().unwrap_or(TimeZone::UTC);
        return dt
            .to_zoned_datetime(tz)
            .map(Some)
            .map_err(|e| RRuleError::InvalidDate(e.to_string()));
    }
    if (bytes.len() == 15 || bytes.len() == 16)
        && bytes[8] == b'T'
        && bytes[0..8].iter().all(u8::is_ascii_digit)
        && bytes[9..15].iter().all(u8::is_ascii_digit)
    {
        let is_utc = if bytes.len() == 16 {
            if bytes[15] != b'Z' {
                return Ok(None);
            }
            true
        } else {
            false
        };
        let date = parse_ymd_digits(&s[0..4], &s[4..6], &s[6..8])?;
        let time = parse_hms_digits(&s[9..11], &s[11..13], &s[13..15])?;
        let dt = DateTime::from_parts(date, time);
        let tz = if is_utc {
            TimeZone::UTC
        } else {
            default_tz.cloned().unwrap_or(TimeZone::UTC)
        };
        return dt
            .to_zoned_datetime(tz)
            .map(Some)
            .map_err(|e| RRuleError::InvalidDate(e.to_string()));
    }
    Ok(None)
}

fn try_parse_iso_extended(
    s: &str,
    default_tz: Option<&TimeZone>,
) -> Result<Option<ZonedDateTime>, RRuleError> {
    if !s.is_ascii() {
        return Ok(None);
    }
    let bytes = s.as_bytes();
    if bytes.len() < 10
        || !bytes[0..4].iter().all(u8::is_ascii_digit)
        || bytes[4] != b'-'
        || !bytes[5..7].iter().all(u8::is_ascii_digit)
        || bytes[7] != b'-'
        || !bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        return Ok(None);
    }
    let date = parse_ymd_digits(&s[0..4], &s[5..7], &s[8..10])?;
    if bytes.len() == 10 {
        let dt = DateTime::from_parts(date, Time::midnight());
        let tz = default_tz.cloned().unwrap_or(TimeZone::UTC);
        return dt
            .to_zoned_datetime(tz)
            .map(Some)
            .map_err(|e| RRuleError::InvalidDate(e.to_string()));
    }
    if bytes[10] != b'T' && bytes[10] != b' ' && bytes[10] != b't' {
        return Ok(None);
    }
    let rest = &s[11..];
    let rb = rest.as_bytes();
    if rb.len() < 8
        || !rb[0..2].iter().all(u8::is_ascii_digit)
        || rb[2] != b':'
        || !rb[3..5].iter().all(u8::is_ascii_digit)
        || rb[5] != b':'
        || !rb[6..8].iter().all(u8::is_ascii_digit)
    {
        return Ok(None);
    }
    let time = parse_hms_digits(&rest[0..2], &rest[3..5], &rest[6..8])?;
    let mut tail = &rest[8..];

    // Strip optional fractional seconds (matching PHP RRule::parseDate microsecond stripping).
    if let Some(after_dot) = tail.strip_prefix('.') {
        let frac_len = after_dot.bytes().take_while(u8::is_ascii_digit).count();
        if frac_len == 0 {
            return Err(RRuleError::InvalidDate(format!(
                "invalid fractional seconds in {:?}",
                bounded_snippet(s)
            )));
        }
        tail = &after_dot[frac_len..];
    }

    let tz = if tail.is_empty() {
        default_tz.cloned().unwrap_or(TimeZone::UTC)
    } else if tail.eq_ignore_ascii_case("Z") {
        TimeZone::UTC
    } else if let Some(offset) = parse_fixed_offset(tail) {
        TimeZone::fixed(offset)
    } else {
        return Ok(None);
    };

    let dt = DateTime::from_parts(date, time);
    dt.to_zoned_datetime(tz)
        .map(Some)
        .map_err(|e| RRuleError::InvalidDate(e.to_string()))
}

fn parse_ymd_digits(y: &str, m: &str, d: &str) -> Result<Date, RRuleError> {
    let year: i16 = y
        .parse()
        .map_err(|_| RRuleError::InvalidDate(format!("invalid year {y:?}")))?;
    let month: i8 = m
        .parse()
        .map_err(|_| RRuleError::InvalidDate(format!("invalid month {m:?}")))?;
    let day: i8 = d
        .parse()
        .map_err(|_| RRuleError::InvalidDate(format!("invalid day {d:?}")))?;
    Date::new(year, month, day)
        .map_err(|e| RRuleError::InvalidDate(format!("invalid calendar date {y}-{m}-{d}: {e}")))
}

fn parse_hms_digits(h: &str, m: &str, s: &str) -> Result<Time, RRuleError> {
    let hour: i8 = h
        .parse()
        .map_err(|_| RRuleError::InvalidDate(format!("invalid hour {h:?}")))?;
    let minute: i8 = m
        .parse()
        .map_err(|_| RRuleError::InvalidDate(format!("invalid minute {m:?}")))?;
    let second: i8 = s
        .parse()
        .map_err(|_| RRuleError::InvalidDate(format!("invalid second {s:?}")))?;
    Time::new(hour, minute, second, 0)
        .map_err(|e| RRuleError::InvalidDate(format!("invalid time {h}:{m}:{s}: {e}")))
}

/// Checks if a string matches RFC 5545 basic date / date-time form
/// (`YYYYMMDD`, `YYYYMMDDTHHMMSS`, or `YYYYMMDDTHHMMSSZ`).
fn is_valid_rfc5545_date_token(s: &str) -> bool {
    if !s.is_ascii() {
        return false;
    }
    let b = s.as_bytes();
    match b.len() {
        8 => b.iter().all(u8::is_ascii_digit),
        15 => {
            b[0..8].iter().all(u8::is_ascii_digit) && b[8] == b'T' && b[9..15].iter().all(u8::is_ascii_digit)
        }
        16 => {
            b[0..8].iter().all(u8::is_ascii_digit)
                && b[8] == b'T'
                && b[9..15].iter().all(u8::is_ascii_digit)
                && b[15] == b'Z'
        }
        _ => false,
    }
}

/// Validates and parses a single `DTSTART` RFC 5545 property line into `(ZonedDateTime, DtStartKind)`.
pub(crate) fn parse_dtstart_property(
    property: &RfcLine,
    limits: &Limits,
) -> Result<(ZonedDateTime, DtStartKind), RRuleError> {
    if !is_valid_rfc5545_date_token(&property.value) {
        return Err(RRuleError::InvalidDate(format!(
            "invalid DTSTART property: {:?}",
            bounded_snippet(&property.value)
        )));
    }
    let mut tz: Option<TimeZone> = None;
    let mut tzid_seen = false;
    for (k, v) in &property.params {
        if k.eq_ignore_ascii_case("TZID") {
            if property.value.contains('Z') {
                return Err(RRuleError::InvalidDate(
                    "TZID must not be applied when time is specified in UTC".to_owned(),
                ));
            }
            if !property.value.contains('T') {
                return Err(RRuleError::InvalidDate(
                    "TZID must not be specified when there is no time component".to_owned(),
                ));
            }
            tz = Some(parse_timezone(v)?);
            tzid_seen = true;
        } else if k.eq_ignore_ascii_case("VALUE")
            && !v.eq_ignore_ascii_case("DATE")
            && !v.eq_ignore_ascii_case("DATE-TIME")
        {
            return Err(RRuleError::InvalidSyntax(format!(
                "invalid VALUE parameter on DTSTART: {:?}",
                bounded_snippet(v)
            )));
        }
    }
    let kind = if tzid_seen {
        DtStartKind::Tzid
    } else if property.value.contains('T') {
        if property.value.contains('Z') {
            DtStartKind::Utc
        } else {
            DtStartKind::LocalTime
        }
    } else {
        DtStartKind::Date
    };
    let parsed = parse_date_with_timezone(&property.value, tz.as_ref())?;
    let normalized = normalize_zdt(&parsed, limits)?;
    Ok((normalized, kind))
}

fn validate_until_against_dtstart(
    until_raw: &str,
    dtstart_kind: Option<DtStartKind>,
) -> Result<(), RRuleError> {
    if let Some(kind) = dtstart_kind {
        match kind {
            DtStartKind::Date => {
                if until_raw.contains('T') {
                    return Err(RRuleError::InvalidDate(
                        "UNTIL must be a date when DTSTART is a date".to_owned(),
                    ));
                }
            }
            DtStartKind::LocalTime => {
                if !until_raw.contains('T') || until_raw.contains('Z') {
                    return Err(RRuleError::InvalidDate(
                        "UNTIL must be local date-time when DTSTART is local date-time".to_owned(),
                    ));
                }
            }
            DtStartKind::Utc | DtStartKind::Tzid => {
                if !until_raw.contains('T') || !until_raw.contains('Z') {
                    return Err(RRuleError::InvalidDate(
                        "UNTIL must be UTC date-time when DTSTART is UTC or has TZID".to_owned(),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Parses a single RFC 5545 property line into its name, parameters, and value, corresponding to
/// PHP's `RfcParser::parseLine()`.
pub fn parse_line(line: &str, default_name: Option<&str>, limits: &Limits) -> Result<RfcLine, RRuleError> {
    check_input_bytes(line, limits)?;
    let trimmed = line.trim();

    if let Some((head, value)) = trimmed.split_once(':') {
        let mut iter = head.split(';');
        let name = iter.next().unwrap_or_default().trim().to_owned();
        if name.is_empty() {
            return Err(RRuleError::InvalidSyntax(
                "missing property name before ':'".to_owned(),
            ));
        }
        let mut params = Vec::new();
        for pair in iter {
            if params.len() >= limits.max_parts_per_line() {
                return Err(RRuleError::InputLimitExceeded {
                    kind: "line_parameters",
                    actual: params.len() + 1,
                    limit: limits.max_parts_per_line(),
                });
            }
            let Some((k, v)) = pair.split_once('=') else {
                return Err(RRuleError::InvalidSyntax(format!(
                    "invalid property parameter: {:?}",
                    bounded_snippet(pair)
                )));
            };
            if v.contains('=') {
                return Err(RRuleError::InvalidSyntax(format!(
                    "invalid property parameter: {:?}",
                    bounded_snippet(pair)
                )));
            }
            params.push((k.trim().to_owned(), v.trim().to_owned()));
        }
        Ok(RfcLine {
            name,
            params,
            value: value.trim().to_owned(),
        })
    } else if let Some(name) = default_name {
        Ok(RfcLine {
            name: name.to_owned(),
            params: Vec::new(),
            value: trimmed.to_owned(),
        })
    } else {
        Err(RRuleError::InvalidSyntax(
            "missing property name followed by ':'".to_owned(),
        ))
    }
}

/// Splits `input` by `sep` while enforcing `max_count` incrementally without allocating beyond the cap.
pub(crate) fn split_bounded_count<'a>(
    input: &'a str,
    sep: char,
    max_count: usize,
    kind: &'static str,
) -> Result<Vec<&'a str>, RRuleError> {
    let mut items = Vec::new();
    for part in input.split(sep) {
        if items.len() >= max_count {
            return Err(RRuleError::InputLimitExceeded {
                kind,
                actual: items.len() + 1,
                limit: max_count,
            });
        }
        items.push(part);
    }
    Ok(items)
}

/// Parses an RFC 5545 `RRULE` (optionally preceded by `DTSTART`) into [`RRuleParts`],
/// corresponding to PHP's `RfcParser::parseRRule()` and `RRule::parseRfcString()`.
pub fn parse_rrule_parts(
    input: &str,
    default_dtstart: Option<&ZonedDateTime>,
    limits: &Limits,
) -> Result<RRuleParts, RRuleError> {
    parse_rrule_parts_internal(input, default_dtstart, None, limits)
}

fn classify_dtstart_str(dtstart_str: &str) -> DtStartKind {
    let trimmed = dtstart_str.trim();
    let is_date_only = (trimmed.len() == 8 && trimmed.bytes().all(|b| b.is_ascii_digit()))
        || (trimmed.len() == 10
            && trimmed.as_bytes()[4] == b'-'
            && trimmed.as_bytes()[7] == b'-'
            && trimmed
                .bytes()
                .enumerate()
                .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit()));
    if is_date_only {
        return DtStartKind::Date;
    }
    if trimmed.ends_with('Z') || trimmed.ends_with('z') {
        return DtStartKind::Utc;
    }
    // Detect explicit numeric offset (+HH:MM, -HH:MM, +HHMM, -HHMM) after a time separator.
    if let Some(sep_idx) = trimmed.find(['T', 't', ' ']) {
        let time_part = &trimmed[sep_idx + 1..];
        if time_part.contains(['+', '-']) {
            return DtStartKind::Utc;
        }
    }
    DtStartKind::LocalTime
}

pub(crate) fn parse_rrule_parts_with_dtstart_str(
    input: &str,
    dtstart_str: &str,
    limits: &Limits,
) -> Result<RRuleParts, RRuleError> {
    let dtstart = parse_date(dtstart_str)?;
    let kind = classify_dtstart_str(dtstart_str);
    parse_rrule_parts_internal(input, Some(&dtstart), Some(kind), limits)
}

fn parse_rrule_parts_internal(
    input: &str,
    default_dtstart: Option<&ZonedDateTime>,
    explicit_dtstart_kind: Option<DtStartKind>,
    limits: &Limits,
) -> Result<RRuleParts, RRuleError> {
    check_input_bytes(input, limits)?;
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(RRuleError::InvalidRule("empty RRULE string".to_owned()));
    }

    let raw_lines = split_bounded_count(trimmed, '\n', limits.max_lines(), "lines")?;

    let mut dtstart: Option<ZonedDateTime> = None;
    let mut dtstart_kind: Option<DtStartKind> = None;
    let mut nb_dtstart: usize = 0;
    let mut nb_rrule: usize = 0;

    if let Some(ds) = default_dtstart {
        nb_dtstart = 1;
        dtstart = Some(normalize_zdt(ds, limits)?);
        dtstart_kind = Some(explicit_dtstart_kind.unwrap_or(DtStartKind::Tzid));
    }

    let mut freq: Option<Frequency> = None;
    let mut until: Option<ZonedDateTime> = None;
    let mut until_raw: Option<String> = None;
    let mut count: Option<usize> = None;
    let mut interval: u32 = 1;
    let mut wkst: Weekday = Weekday::Monday;
    let mut by_second: Option<Vec<u8>> = None;
    let mut by_minute: Option<Vec<u8>> = None;
    let mut by_hour: Option<Vec<u8>> = None;
    let mut by_day: Option<Vec<ByWeekday>> = None;
    let mut raw_by_day_tokens: Option<Vec<String>> = None;
    let mut by_month_day: Option<Vec<i8>> = None;
    let mut by_year_day: Option<Vec<i16>> = None;
    let mut by_week_no: Option<Vec<i8>> = None;
    let mut by_month: Option<Vec<u8>> = None;
    let mut by_set_pos: Option<Vec<i16>> = None;

    let default_name = if raw_lines.len() > 1 { None } else { Some("RRULE") };

    for raw_line in raw_lines {
        let property = parse_line(raw_line, default_name, limits)?;
        match property.name.to_ascii_uppercase().as_str() {
            "DTSTART" => {
                nb_dtstart += 1;
                if nb_dtstart > 1 {
                    return Err(RRuleError::InvalidRule(
                        "too many DTSTART properties (there can be only one)".to_owned(),
                    ));
                }
                let (parsed, kind) = parse_dtstart_property(&property, limits)?;
                dtstart = Some(parsed);
                dtstart_kind = Some(kind);
            }
            "RRULE" | "EXRULE" => {
                nb_rrule += 1;
                if nb_rrule > 1 {
                    return Err(RRuleError::InvalidRule(
                        "too many RRULE properties (there can be only one)".to_owned(),
                    ));
                }
                let pairs =
                    split_bounded_count(&property.value, ';', limits.max_parts_per_line(), "rrule_parts")?;
                let mut seen_keys: BTreeSet<String> = BTreeSet::new();
                for pair in pairs {
                    let Some((raw_key, raw_val)) = pair.split_once('=') else {
                        return Err(RRuleError::InvalidSyntax(format!(
                            "malformed RRULE part: {:?}",
                            bounded_snippet(pair)
                        )));
                    };
                    if raw_val.contains('=') {
                        return Err(RRuleError::InvalidSyntax(format!(
                            "malformed RRULE part: {:?}",
                            bounded_snippet(pair)
                        )));
                    }
                    let key = raw_key.trim().to_ascii_uppercase();
                    if !seen_keys.insert(key.clone()) {
                        return Err(RRuleError::InvalidRule(format!(
                            "duplicate RRULE parameter: {}",
                            bounded_snippet(&key)
                        )));
                    }
                    let val = raw_val.trim();
                    match key.as_str() {
                        "FREQ" => {
                            freq = Some(Frequency::from_rfc_name(val)?);
                        }
                        "INTERVAL" => {
                            let parsed: i64 = val.parse().map_err(|_| {
                                RRuleError::InvalidRule(format!(
                                    "invalid INTERVAL: {:?}",
                                    bounded_snippet(val)
                                ))
                            })?;
                            if parsed < 1 || parsed > i64::from(u32::MAX) {
                                return Err(RRuleError::InvalidRule(format!(
                                    "INTERVAL must be a positive integer: {:?}",
                                    bounded_snippet(val)
                                )));
                            }
                            interval = parsed as u32;
                        }
                        "COUNT" => {
                            let parsed: i64 = val.parse().map_err(|_| {
                                RRuleError::InvalidRule(format!("invalid COUNT: {:?}", bounded_snippet(val)))
                            })?;
                            if parsed < 1 {
                                return Err(RRuleError::InvalidRule(format!(
                                    "COUNT must be a positive integer: {:?}",
                                    bounded_snippet(val)
                                )));
                            }
                            let c = usize::try_from(parsed).map_err(|_| {
                                RRuleError::InvalidRule(format!(
                                    "COUNT out of range: {:?}",
                                    bounded_snippet(val)
                                ))
                            })?;
                            count = Some(c);
                        }
                        "UNTIL" => {
                            if !is_valid_rfc5545_date_token(val) {
                                return Err(RRuleError::InvalidDate(format!(
                                    "invalid UNTIL value: {:?}",
                                    bounded_snippet(val)
                                )));
                            }
                            let parsed = parse_date(val)?;
                            until = Some(normalize_zdt(&parsed, limits)?);
                            until_raw = Some(val.to_owned());
                        }
                        "DTSTART" => {
                            nb_dtstart += 1;
                            if nb_dtstart > 1 || dtstart.is_some() {
                                return Err(RRuleError::InvalidRule(
                                    "DTSTART cannot be part of RRULE when already defined".to_owned(),
                                ));
                            }
                            let parsed = parse_date(val)?;
                            dtstart = Some(normalize_zdt(&parsed, limits)?);
                            dtstart_kind = Some(classify_dtstart_str(val));
                        }
                        "WKST" => {
                            wkst = Weekday::from_rfc_name(val)?;
                        }
                        "BYSECOND" => {
                            by_second = Some(parse_u8_list(val, 0, 60, "BYSECOND", limits)?);
                        }
                        "BYMINUTE" => {
                            by_minute = Some(parse_u8_list(val, 0, 59, "BYMINUTE", limits)?);
                        }
                        "BYHOUR" => {
                            by_hour = Some(parse_u8_list(val, 0, 23, "BYHOUR", limits)?);
                        }
                        "BYMONTH" => {
                            by_month = Some(parse_u8_list(val, 1, 12, "BYMONTH", limits)?);
                        }
                        "BYMONTHDAY" => {
                            by_month_day = Some(parse_i8_nonzero_list(val, -31, 31, "BYMONTHDAY", limits)?);
                        }
                        "BYWEEKNO" => {
                            by_week_no = Some(parse_i8_nonzero_list(val, -53, 53, "BYWEEKNO", limits)?);
                        }
                        "BYYEARDAY" => {
                            by_year_day = Some(parse_i16_nonzero_list(val, -366, 366, "BYYEARDAY", limits)?);
                        }
                        "BYSETPOS" => {
                            by_set_pos = Some(parse_i16_nonzero_list(val, -366, 366, "BYSETPOS", limits)?);
                        }
                        "BYDAY" => {
                            let items = split_bounded_count(val, ',', limits.max_list_items(), "list_items")?;
                            let mut parsed_days = Vec::with_capacity(items.len());
                            let mut raw_tokens = Vec::with_capacity(items.len());
                            for item in items {
                                let bw: ByWeekday = item.parse()?;
                                parsed_days.push(bw);
                                raw_tokens.push(item.trim().to_ascii_uppercase());
                            }
                            by_day = Some(parsed_days);
                            raw_by_day_tokens = Some(raw_tokens);
                        }
                        other => {
                            return Err(RRuleError::InvalidRule(format!(
                                "unsupported parameter: {}",
                                bounded_snippet(other)
                            )));
                        }
                    }
                }
            }
            other => {
                return Err(RRuleError::InvalidSyntax(format!(
                    "unsupported RFC property: {}",
                    bounded_snippet(other)
                )));
            }
        }
    }

    // Validate cross-field UNTIL vs DTSTART compatibility regardless of property line order.
    if let Some(raw_u) = &until_raw {
        validate_until_against_dtstart(raw_u, dtstart_kind)?;
    }

    let Some(freq) = freq else {
        return Err(RRuleError::InvalidRule(
            "the FREQ rule part is required".to_owned(),
        ));
    };

    Ok(RRuleParts {
        freq,
        dtstart,
        until,
        count,
        interval,
        wkst,
        by_second,
        by_minute,
        by_hour,
        by_day,
        by_month_day,
        by_year_day,
        by_week_no,
        by_month,
        by_set_pos,
        raw_by_day_tokens,
    })
}

fn parse_u8_list(val: &str, min: u8, max: u8, name: &str, limits: &Limits) -> Result<Vec<u8>, RRuleError> {
    let items = split_bounded_count(val, ',', limits.max_list_items(), "list_items")?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let trimmed = item.trim();
        let n: i64 = trimmed.parse().map_err(|_| {
            RRuleError::InvalidRule(format!("invalid {name} value: {:?}", bounded_snippet(trimmed)))
        })?;
        if n < i64::from(min) || n > i64::from(max) {
            return Err(RRuleError::InvalidRule(format!(
                "invalid {name} value: {:?}",
                bounded_snippet(trimmed)
            )));
        }
        out.push(n as u8);
    }
    Ok(out)
}

fn parse_i8_nonzero_list(
    val: &str,
    min: i8,
    max: i8,
    name: &str,
    limits: &Limits,
) -> Result<Vec<i8>, RRuleError> {
    let items = split_bounded_count(val, ',', limits.max_list_items(), "list_items")?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let trimmed = item.trim();
        let n: i64 = trimmed.parse().map_err(|_| {
            RRuleError::InvalidRule(format!("invalid {name} value: {:?}", bounded_snippet(trimmed)))
        })?;
        if n == 0 || n < i64::from(min) || n > i64::from(max) {
            return Err(RRuleError::InvalidRule(format!(
                "invalid {name} value: {:?}",
                bounded_snippet(trimmed)
            )));
        }
        out.push(n as i8);
    }
    Ok(out)
}

fn parse_i16_nonzero_list(
    val: &str,
    min: i16,
    max: i16,
    name: &str,
    limits: &Limits,
) -> Result<Vec<i16>, RRuleError> {
    let items = split_bounded_count(val, ',', limits.max_list_items(), "list_items")?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let trimmed = item.trim();
        let n: i64 = trimmed.parse().map_err(|_| {
            RRuleError::InvalidRule(format!("invalid {name} value: {:?}", bounded_snippet(trimmed)))
        })?;
        if n == 0 || n < i64::from(min) || n > i64::from(max) {
            return Err(RRuleError::InvalidRule(format!(
                "invalid {name} value: {:?}",
                bounded_snippet(trimmed)
            )));
        }
        out.push(n as i16);
    }
    Ok(out)
}

/// Parses an RFC 5545 `RDATE` line into a list of [`ZonedDateTime`] dates, corresponding to PHP's
/// `RfcParser::parseRDate()`.
///
/// `VALUE=PERIOD` entries are validated for `/` and ignored, matching upstream `rlanvin/php-rrule`.
pub fn parse_rdate_line(line: &str, limits: &Limits) -> Result<Vec<ZonedDateTime>, RRuleError> {
    let property = parse_line(line, None, limits)?;
    if !property.name.eq_ignore_ascii_case("RDATE") {
        return Err(RRuleError::InvalidSyntax(format!(
            "expected RDATE property, got {:?}",
            bounded_snippet(&property.name)
        )));
    }
    let mut is_period = false;
    let mut tz: Option<TimeZone> = None;
    for (k, v) in &property.params {
        match k.to_ascii_uppercase().as_str() {
            "TZID" => tz = Some(parse_timezone(v)?),
            "VALUE" => match v.to_ascii_uppercase().as_str() {
                "DATE" | "DATE-TIME" => {}
                "PERIOD" => is_period = true,
                _ => {
                    return Err(RRuleError::InvalidSyntax(format!(
                        "unknown VALUE parameter for RDATE: {:?}",
                        bounded_snippet(v)
                    )));
                }
            },
            _ => {
                return Err(RRuleError::InvalidSyntax(format!(
                    "unknown property parameter on RDATE: {:?}",
                    bounded_snippet(k)
                )));
            }
        }
    }

    let items = split_bounded_count(&property.value, ',', limits.max_list_items(), "list_items")?;
    let mut dates = Vec::new();
    for raw in items {
        let val = raw.trim();
        if is_period {
            if !val.contains('/') {
                return Err(RRuleError::InvalidSyntax(format!(
                    "invalid period in RDATE: {:?}",
                    bounded_snippet(val)
                )));
            }
            // VALUE=PERIOD is unsupported and ignored, matching PHP.
            continue;
        }
        if val.contains('Z') {
            if tz.is_some() {
                return Err(RRuleError::InvalidDate(
                    "RDATE TZID must not be applied when time is specified in UTC".to_owned(),
                ));
            }
            let parsed = parse_date(val)?;
            dates.push(normalize_zdt(&parsed, limits)?);
        } else {
            let parsed = parse_date_with_timezone(val, tz.as_ref())?;
            dates.push(normalize_zdt(&parsed, limits)?);
        }
    }
    Ok(dates)
}

/// Parses an RFC 5545 `EXDATE` line into a list of [`ZonedDateTime`] dates, corresponding to PHP's
/// `RfcParser::parseExDate()`.
pub fn parse_exdate_line(line: &str, limits: &Limits) -> Result<Vec<ZonedDateTime>, RRuleError> {
    let property = parse_line(line, None, limits)?;
    if !property.name.eq_ignore_ascii_case("EXDATE") {
        return Err(RRuleError::InvalidSyntax(format!(
            "expected EXDATE property, got {:?}",
            bounded_snippet(&property.name)
        )));
    }
    let mut tz: Option<TimeZone> = None;
    for (k, v) in &property.params {
        match k.to_ascii_uppercase().as_str() {
            "TZID" => tz = Some(parse_timezone(v)?),
            "VALUE" => {}
            _ => {
                return Err(RRuleError::InvalidSyntax(format!(
                    "unknown property parameter on EXDATE: {:?}",
                    bounded_snippet(k)
                )));
            }
        }
    }

    let items = split_bounded_count(&property.value, ',', limits.max_list_items(), "list_items")?;
    let mut dates = Vec::with_capacity(items.len());
    for raw in items {
        let val = raw.trim();
        if val.contains('Z') {
            if tz.is_some() {
                return Err(RRuleError::InvalidDate(
                    "EXDATE TZID must not be applied when time is specified in UTC".to_owned(),
                ));
            }
            let parsed = parse_date(val)?;
            dates.push(normalize_zdt(&parsed, limits)?);
        } else {
            let parsed = parse_date_with_timezone(val, tz.as_ref())?;
            dates.push(normalize_zdt(&parsed, limits)?);
        }
    }
    Ok(dates)
}

/// Parses an RFC 5545 string into either an [`RRule`] or an [`RSet`], corresponding to PHP's
/// `RRule::createFromRfcString()`.
pub fn create_from_rfc_string(input: &str, force_rset: bool) -> Result<ParsedRecurrence, RRuleError> {
    create_from_rfc_string_with_limits(input, force_rset, Limits::default())
}

/// Like [`create_from_rfc_string`], with custom [`Limits`].
pub fn create_from_rfc_string_with_limits(
    input: &str,
    force_rset: bool,
    limits: Limits,
) -> Result<ParsedRecurrence, RRuleError> {
    check_input_bytes(input, &limits)?;
    let is_rset = if force_rset {
        true
    } else {
        let upper = input.to_ascii_uppercase();
        let nb_rrule = upper.matches("RRULE").count();
        if nb_rrule == 0 {
            false
        } else if nb_rrule > 1 {
            true
        } else {
            upper.contains("EXDATE") || upper.contains("RDATE") || upper.contains("EXRULE")
        }
    };

    if is_rset {
        Ok(ParsedRecurrence::RSet(Box::new(RSet::parse_with_limits(
            input, None, limits,
        )?)))
    } else {
        Ok(ParsedRecurrence::RRule(Box::new(RRule::parse_with_limits(
            input, None, limits,
        )?)))
    }
}
