# Migrating from PHP

Map `rlanvin/php-rrule` v3.0.0 classes, methods, and options to their `laravel-rust-rrule` equivalents, and review every deliberate difference.

## Side-by-side example

PHP (`rlanvin/php-rrule` 3.0.0):

```php
$rrule = new \RRule\RRule([
    'FREQ' => 'MONTHLY',
    'BYDAY' => '1FR',
    'COUNT' => 3,
    'DTSTART' => '2026-01-01 09:00:00',
]);

$dates = $rrule->getOccurrences();
$text = $rrule->humanReadable(['locale' => 'en', 'use_intl' => false]);
```

Rust (`laravel-rust-rrule`):

```rust
use laravel_rust_rrule::{
    ByWeekday, Frequency, HumanReadableOptions, RRule, RRuleError, RRuleParts, Weekday, parse_date,
};

fn example() -> Result<(), RRuleError> {
    let parts = RRuleParts::new(Frequency::Monthly)
        .by_day([ByWeekday::nth(Weekday::Friday, 1)?])
        .count(3)
        .dtstart(parse_date("2026-01-01 09:00:00")?);
    let rrule = RRule::from_parts(parts)?;

    let dates = rrule.get_occurrences(None)?;
    let text = rrule.human_readable(&HumanReadableOptions::new().locale("en"))?;
    assert_eq!(dates.len(), 3);
    assert!(!text.is_empty());
    Ok(())
}
```

## API mapping

| PHP (`rlanvin/php-rrule`) | Rust (`laravel-rust-rrule`) |
| --- | --- |
| `new RRule($string, $dtstart)` | `RRule::parse($string)` / `RRule::parse_with_dtstart` / `RRule::parse_with_limits` |
| `new RRule(array $parts)` | `RRule::from_parts(RRuleParts)` / `RRule::from_parts_with_limits` |
| `RRule::createFromRfcString($s, $force)` | `create_from_rfc_string(s, force)` |
| `RRule::parseRfcString($s)` (deprecated) | `parse_rrule_parts(s, default_dtstart, &limits)` |
| `RRule::parseDate($d)` | `parse_date(s)` / `parse_timestamp(secs)` |
| `RRule::FREQUENCIES` / `WEEKDAYS` | `Frequency` / `Weekday` / `ByWeekday` |
| `$r->getRule()` | `r.get_rule()` |
| `$r->rfcString($include_tz)` / `(string) $r` | `r.rfc_string(include_tz)` / `Display` |
| `$r->isFinite()` / `isInfinite()` | `r.is_finite()` / `r.is_infinite()` |
| `foreach ($r as $dt)` | `for res in r.iter()` (`Result<ZonedDateTime, RRuleError>`) |
| `$r->getOccurrences($limit)` | `r.get_occurrences(limit)` |
| `$r->getOccurrencesBetween($b, $e, $l)` | `r.get_occurrences_between(begin, end, limit)` |
| `$r->getOccurrencesAfter($d, $inc, $l)` | `r.get_occurrences_after(date, inclusive, limit)` |
| `$r->getNthOccurrenceAfter($d, $i)` | `r.get_nth_occurrence_after(date, index)` |
| `$r->getOccurrencesBefore($d, $inc, $l)` | `r.get_occurrences_before(date, inclusive, limit)` |
| `$r->getNthOccurrenceBefore($d, $i)` | `r.get_nth_occurrence_before(date, index)` |
| `$r->getNthOccurrenceFrom($d, $i)` | `r.get_nth_occurrence_from(date, index)` |
| `$r->occursAt($d)` | `r.occurs_at(date)` |
| `count($r)` | `r.count()` |
| `$r[$i]` / `isset($r[$i])` | `r.get(i)` / `r.offset_exists(i)` (read-only) |
| `$r->humanReadable($opt)` | `r.human_readable(&HumanReadableOptions)` |
| `new RSet($s, $dtstart)` | `RSet::parse(s)` / `RSet::parse_with_dtstart` / `RSet::parse_with_limits` |
| `$s->addRRule` / `addExRule` / `addDate` / `addExDate` | `s.add_rrule` / `add_exrule` / `add_date` / `add_exdate` (plus `_str`, `_parts`, `add_rset`, `add_exset`) |
| `$s->removeDate` / `clearDates` / `removeExDate` / `clearExDates` | `s.remove_date` / `clear_dates` / `remove_exdate` / `clear_exdates` |

## Deliberate differences from PHP

These three items are recorded as `diverged` in [`parity.toml`](../parity.toml):

1. **No `clearCache()` (`rrule.clear_cache`):** PHP caches every iterated occurrence inside the object in memory until `clearCache()` is called. Rust `RRule` and `RSet` are immutable, `Send + Sync`, and iterate lazily without an unbounded internal cache, so `clearCache()` is unnecessary.
2. **No C ICU / `use_intl` date formatter (`rrule.human_readable_use_intl`):** The core crate stays free of C ICU bindings, so PHP's `use_intl`, `date_format` / `time_format` Intl constants, and system/Intl locale autodetection are omitted. By default, `human_readable` formats dates as `YYYY-MM-DD HH:MM:SS` (`HH:MM:SS` when `start_time_only` is `true`), matching PHP with `use_intl = false`. Pass `HumanReadableOptions::date_formatter` for locale-specific date formatting and pass an explicit locale tag (defaulting to `"en"`).
3. **In-memory `LocaleCatalog` instead of `custom_path` (`rrule.human_readable_custom_path`):** PHP loads and executes `.php` files from a filesystem path (`custom_path`). Rust replaces this with `LocaleCatalog`, an in-memory map validated against strict locale tags, preventing path traversal and code execution.

## Migration traps

- **Errors instead of exceptions:** Invalid arguments and unbounded operations return `Result<_, RRuleError>` rather than throwing `\InvalidArgumentException` or `\LogicException`.
- **`limit = Some(0)` vs `limit = None`:** In PHP, passing `0` or `false` to `getOccurrences($limit)` means "unbounded" (returning all occurrences for a finite rule and throwing for an infinite rule). In Rust, `None` means unbounded and `Some(0)` returns an empty `Vec` immediately without iterating.
- **Explicit dates and timezones in `parse_date` / `parse_timestamp`:** `parse_date` accepts ISO 8601 and RFC 5545 strings (defaulting naive values to UTC), and `parse_timestamp` accepts Unix timestamps — rather than PHP's relative natural-language date strings (`"tomorrow"`, `"+1 day"`) or process-global default timezone.
- **Step and occurrence limits:** Expanding rules with very large `COUNT` or dense `EXRULE` cancellations returns `RRuleError::OccurrenceLimitExceeded` or `RRuleError::StepLimitExceeded` when default `Limits` are exceeded. Increase `Limits` explicitly only for trusted inputs.
- **Duplicate `BYxxx` values and `RRULE` keys:** Rust deduplicates `BYxxx` filter lists to prevent Cartesian blowups and rejects duplicate `RRULE` parameters (for example `COUNT=2;COUNT=5`) rather than letting later entries overwrite earlier ones.
