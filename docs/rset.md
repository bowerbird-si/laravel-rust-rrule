# Recurrence sets (RSet)

Combine multiple `RRULE` streams, explicit `RDATE` additions, `EXRULE` exclusions, and `EXDATE` exclusions into one sorted, deduplicated recurrence stream.

## Parsing an RFC 5545 block

`RSet::parse` accepts multi-line RFC 5545 blocks containing `DTSTART`, `RRULE`, `EXRULE`, `RDATE`, and `EXDATE`:

```rust
use laravel_rust_rrule::{RRuleError, RSet, parse_date};

fn parse_set() -> Result<(), RRuleError> {
    let block = "\
DTSTART:20260101T090000Z
RRULE:FREQ=DAILY;COUNT=5
RDATE:20260110T090000Z
EXDATE:20260102T090000Z
EXRULE:FREQ=DAILY;INTERVAL=2;COUNT=2";

    let rset = RSet::parse(block)?;
    assert_eq!(rset.count()?, 3);
    assert!(!rset.occurs_at(&parse_date("2026-01-02 09:00:00")?)?);
    assert!(rset.occurs_at(&parse_date("2026-01-10 09:00:00")?)?);
    Ok(())
}
```

`RDATE;VALUE=PERIOD:...` lines are validated for a `/` separator and ignored, matching `rlanvin/php-rrule`.

## Building sets programmatically

You can also compose an `RSet` incrementally, including nested `RSet` instances:

```rust
use laravel_rust_rrule::{RRuleError, RSet, parse_date};

fn build_set() -> Result<(), RRuleError> {
    let mut rset = RSet::new();
    rset.add_rrule_str("DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=4")?;
    rset.add_date(parse_date("2026-01-10 09:00:00")?)?;
    rset.add_exdate(parse_date("2026-01-03 09:00:00")?)?;
    rset.remove_exdate(&parse_date("2026-01-03 09:00:00")?)?;
    assert_eq!(rset.count()?, 5);
    Ok(())
}
```

Available management methods match PHP's `RSet`:

- `add_rrule`, `add_rrule_str`, `add_rrule_parts`, `add_rset`, `get_rrules`
- `add_exrule`, `add_exrule_str`, `add_exrule_parts`, `add_exset`, `get_exrules`
- `add_date`, `remove_date`, `clear_dates`, `get_dates`
- `add_exdate`, `remove_exdate`, `clear_exdates`, `get_exdates`

## Ordering, deduplication, and bounded streaming

- Multiple timezones in one `RSet` are ordered by their UTC instant (`Timestamp`), and duplicate instants across rules or `RDATE`s are emitted once.
- Exclusions compare by instant, so an `EXDATE` in UTC excludes a matching `America/New_York` occurrence at the same instant.
- `RSet::iter()` uses a k-way min-heap that advances only the popped stream, keeping heap memory proportional to the number of streams in the set rather than the number of occurrences.
- Every skipped duplicate and every exclusion scan increments the shared `Limits::max_steps` budget, so an `EXRULE` that cancels an infinite `RRULE` fails cleanly with `RRuleError::StepLimitExceeded`.
