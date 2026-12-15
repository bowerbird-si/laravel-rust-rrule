# Recurrence rules (RRule)

Parse RFC 5545 recurrence strings or structured parts, expand occurrences lazily in bounded memory, query ranges or offsets, and serialize back to RFC 5545 format.

## Parsing and constructing

`RRule` accepts RFC 5545 strings (`DTSTART` + `RRULE`, bare `FREQ=...`, or `RRULE:...`) as well as typed `RRuleParts` builders:

```rust
use laravel_rust_rrule::{
    ByWeekday, Frequency, RRule, RRuleError, RRuleParts, Weekday, parse_date,
};

fn build_rules() -> Result<(), RRuleError> {
    let from_str = RRule::parse(
        "DTSTART:20260101T090000Z\nRRULE:FREQ=MONTHLY;BYDAY=1FR;COUNT=3",
    )?;
    assert_eq!(from_str.count()?, 3);

    let parts = RRuleParts::new(Frequency::Monthly)
        .dtstart(parse_date("2026-01-01 09:00:00")?)
        .by_day([ByWeekday::nth(Weekday::Friday, 1)?])
        .count(3);
    let from_parts = RRule::from_parts(parts)?;
    assert_eq!(from_str.get_occurrences(None)?, from_parts.get_occurrences(None)?);
    Ok(())
}
```

For untrusted strings, pass explicit `Limits` with `RRule::parse_with_limits` or `RRule::from_parts_with_limits`.

### Auto-detecting `RRule` vs `RSet`

Use `create_from_rfc_string` (or `create_from_rfc_string_with_limits`) when an RFC 5545 block may contain either a single `RRULE` or multiple lines (`RDATE`, `EXDATE`, `EXRULE`, or multiple `RRULE` lines):

```rust
use laravel_rust_rrule::{ParsedRecurrence, RRuleError, create_from_rfc_string};

fn parse_any(block: &str) -> Result<usize, RRuleError> {
    match create_from_rfc_string(block, false)? {
        ParsedRecurrence::RRule(rule) => rule.count(),
        ParsedRecurrence::RSet(rset) => rset.count(),
        _ => Ok(0),
    }
}
```

## Supported rule parts and validation

All RFC 5545 rule parts are validated at construction time:

| Rule part | Accepted values | Notes |
| --- | --- | --- |
| `FREQ` | `YEARLY`, `MONTHLY`, `WEEKLY`, `DAILY`, `HOURLY`, `MINUTELY`, `SECONDLY` | Required. |
| `INTERVAL` | `>= 1` | Defaults to `1`. |
| `COUNT` | `>= 1` | Mutually exclusive with `UNTIL`. |
| `UNTIL` | Date or date-time | Must match `DTSTART` format (date, local time, or UTC when `DTSTART` has `Z` or `TZID`). |
| `WKST` | `MO`..`SU` | Defaults to `MO`. |
| `BYMONTH` | `1..=12` | Month of year. |
| `BYWEEKNO` | `-53..=-1`, `1..=53` | Allowed only with `FREQ=YEARLY`. |
| `BYYEARDAY` | `-366..=-1`, `1..=366` | Rejected with `DAILY`, `WEEKLY`, and `MONTHLY`. |
| `BYMONTHDAY` | `-31..=-1`, `1..=31` | Rejected with `WEEKLY`. |
| `BYDAY` | Weekday or signed ordinal (`-53..=53`) | Numeric prefixes allowed only on `MONTHLY` and `YEARLY` without `BYWEEKNO`. |
| `BYHOUR` / `BYMINUTE` / `BYSECOND` | `0..=23` / `0..=59` / `0..=60` | Sorted and deduplicated; product bounded by `Limits::max_timeset_size`. |
| `BYSETPOS` | `-366..=-1`, `1..=366` | Requires at least one other `BYxxx` part. |

Windows timezone identifiers in `TZID` (such as `Eastern Standard Time` or `Romance Standard Time`) map to IANA identifiers using the table synced from `rlanvin/php-rrule`.

## Querying occurrences

`RRule` implements the `Recurrence` trait and provides direct methods:

- `iter()` — lazy, `O(1)`-memory iterator yielding `Result<ZonedDateTime, RRuleError>`.
- `get_occurrences(limit)` — returns `Err(RRuleError::InfiniteRule)` if `limit` is `None` on an infinite rule.
- `get_occurrences_between(begin, end, limit)` — inclusive range query.
- `get_occurrences_after(date, inclusive, limit)` and `get_nth_occurrence_after(date, index)` (`index >= 1`).
- `get_occurrences_before(date, inclusive, limit)` and `get_nth_occurrence_before(date, index)` (`index >= 1`). When `limit` is set, only the last `limit` matching dates are kept in memory.
- `get_nth_occurrence_from(date, index)` — `0` checks `date`, positive searches forward, negative searches backward.
- `occurs_at(date)` — checks time and calendar constraints algebraically first, falling back to bounded iteration when `COUNT` or `BYSETPOS` is present.
- `count()`, `get(offset)`, and `offset_exists(offset)` — finite counting and 0-based indexed access.

## Serializing with `rfc_string`

`rule.rfc_string(true)` emits `DTSTART` (with `Z` for UTC or fixed offsets, or `TZID=<iana>` for named zones) and `UNTIL` in UTC, omitting default `INTERVAL=1` and `WKST=MO`. Pass `false` to emit local wall-clock times without timezone identifiers.
