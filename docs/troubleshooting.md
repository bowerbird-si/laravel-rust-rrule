# Troubleshooting

Diagnose and resolve common `RRuleError` variants, timezone mismatches, and expansion limit failures when working with `laravel-rust-rrule`.

## Error reference

### `RRuleError::InfiniteRule`

- **Symptom:** Calling `get_occurrences(None)`, `count()`, `offset_exists(...)`, or `get_occurrences_between(Some(b), None, None)` returns `Err(RRuleError::InfiniteRule)`.
- **Cause:** The rule (or at least one `RRULE` in an `RSet`) has neither `COUNT` nor `UNTIL`.
- **Fix:** Pass an explicit `Some(limit)` or `end` bound, iterate lazily with `.iter().take(n)`, or reject infinite rules at input time with `ValidRRule::new().require_finite(true)`.

### `RRuleError::StepLimitExceeded` or `RRuleError::OccurrenceLimitExceeded`

- **Symptom:** Expansion, `count()`, `occurs_at()`, or `RSet` iteration aborts early with a limit error.
- **Cause:** The rule exceeded `Limits::max_steps` (default 1,000,000) or `Limits::max_occurrences` (default 100,000) — common with `FREQ=SECONDLY`, huge `COUNT`, or an `EXRULE` that excludes every occurrence of an `RRULE`.
- **Fix:** For untrusted input, treat this error as a rejected schedule. For trusted batch jobs that legitimately need larger expansions, construct the rule with a higher `Limits` value via `with_limits`.

### `RRuleError::InvalidDate` on `UNTIL` mismatch

- **Symptom:** Parsing `DTSTART:20260101\nRRULE:FREQ=DAILY;UNTIL=20260110T090000Z` or `DTSTART;TZID=America/New_York:20260101T090000\nRRULE:FREQ=DAILY;UNTIL=20260110T090000` fails with `InvalidDate`.
- **Cause:** RFC 5545 §3.3.10 requires `UNTIL` to match `DTSTART`'s form: date-only with date-only `DTSTART`, local date-time with floating `DTSTART`, and UTC (`Z`) with UTC or `TZID` `DTSTART`.
- **Fix:** Format `UNTIL` in UTC with a trailing `Z` whenever `DTSTART` uses `TZID` or `Z`, or omit the time component when `DTSTART` is date-only.

### `RRuleError::InvalidTimeZone`

- **Symptom:** Parsing `DTSTART;TZID=...` fails with `InvalidTimeZone`.
- **Cause:** The `TZID` value is neither a known IANA timezone name, a mapped Windows timezone name, `UTC`/`GMT`/`Z`, nor a numeric offset.
- **Fix:** Use a standard IANA identifier (such as `America/New_York` or `Europe/Paris`) or a CLDR Windows name (such as `Eastern Standard Time`).

### `RRuleError::DateOutOfRange`

- **Symptom:** Parsing or advancing a rule with a very large `INTERVAL` or year `9999` returns `DateOutOfRange`.
- **Cause:** `Limits` enforces `min_year..=max_year` (`1..=9998` by default, `1900..=2200` under `Limits::strict()`) to stay within safe timestamp bounds across all timezone offsets.
- **Fix:** Reject extreme intervals and years on untrusted inputs, or widen `Limits::with_year_range` (within `-9998..=9998`) when historical dates are needed.

### `RRuleError::Locale`

- **Symptom:** `human_readable` or `RRuleServiceProvider` boot fails with `RRuleError::Locale`.
- **Cause:** The locale tag contains disallowed characters (such as `/` or `..`), is malformed, or does not match any of the 18 bundled locales or `LocaleCatalog` entries when `fallback` is `None`.
- **Fix:** Use a valid locale code from `builtin_locales()`, keep `fallback(Some("en"))`, or register custom overrides in `LocaleCatalog`.

## Frequently asked questions

### Why did `EXDATE` not exclude an occurrence?

`EXDATE` compares exact instants (`Timestamp`) to the second. Make sure the `EXDATE` carries the same time-of-day and timezone offset as the occurrence produced by `DTSTART` and `RRULE`.

### Why does a rule like `FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30;COUNT=5` return zero occurrences instead of looping forever?

`RRule` tracks consecutive non-yielding cycles against Gregorian calendar cycle limits (`MAX_CYCLES`) and terminates with an empty result when no date can match.
