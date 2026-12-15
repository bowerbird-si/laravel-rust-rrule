# Cookbook

Task-oriented recipes for validating recurring schedules in Laravel forms, querying calendar windows across daylight saving time, applying holiday exclusions, and formatting schedules for users.

## Validate a recurring schedule in a Laravel form

**Goal:** Accept an untrusted `RRULE` string from an HTTP form, reject infinite rules, and enforce strict parser limits.

**Setup:** Register `RRuleServiceProvider` with `Limits::strict()` in your application setup.

```rust
use laravel::validation::{Rule, Rules};
use laravel_rust_rrule::{Limits, ValidRRule};
use serde_json::{Map, json};

async fn validate_schedule_input(raw_rrule: &str) -> Result<(), laravel::validation::ValidationError> {
    let rules = Rules::new().field(
        "recurrence",
        [
            Rule::required(),
            ValidRRule::new()
                .with_limits(Limits::strict())
                .require_finite(true)
                .with_message("Enter a finite RFC 5545 recurrence rule for :attribute.")
                .into(),
        ],
    );
    let data = Map::from_iter([("recurrence".to_owned(), json!(raw_rrule))]);
    rules.validate(&data).await
}
```

**How it works and pitfalls:** `ValidRRule` parses the rule under `Limits::strict()` without expanding occurrences, so a huge `COUNT` or complex `BYxxx` filter never stalls request validation. Add `.require_finite(true)` when downstream billing or export jobs require a bounded schedule. Pair with `Rule::required()` because empty and null values skip non-required rules.

## Expand a calendar view window across daylight saving time

**Goal:** Compute all occurrences inside a calendar month window for a user's IANA timezone without drifting by one hour on DST transitions.

```rust
use laravel_rust_rrule::{Limits, RRule, RRuleError, ZonedDateTime, parse_date_with_timezone, parse_timezone};

fn monthly_window(rrule_block: &str) -> Result<Vec<ZonedDateTime>, RRuleError> {
    let rule = RRule::parse_with_limits(rrule_block, None, Limits::strict())?;
    let ny = parse_timezone("America/New_York")?;
    let begin = parse_date_with_timezone("2026-03-01 00:00:00", Some(&ny))?;
    let end = parse_date_with_timezone("2026-03-31 23:59:59", Some(&ny))?;
    rule.get_occurrences_between(Some(&begin), Some(&end), Some(100))
}
```

**How it works and pitfalls:** `RRule` preserves wall-clock time in `DTSTART`'s timezone (`09:00` stays `09:00` before and after the March spring-forward transition). Always pass a `limit` to `get_occurrences_between` when the rule can be high-frequency (`HOURLY`/`MINUTELY`/`SECONDLY`) so a wide window cannot return unbounded rows.

## Combine recurring meetings with holiday exclusions

**Goal:** Schedule a weekday stand-up, add one special Saturday review, and exclude public holidays using `RSet`.

```rust
use laravel_rust_rrule::{RRuleError, RSet, ZonedDateTime, parse_date_with_timezone, parse_timezone};

fn standup_dates() -> Result<Vec<ZonedDateTime>, RRuleError> {
    let tz = parse_timezone("Europe/Paris")?;
    let mut rset = RSet::new();
    rset.add_rrule_str(
        "DTSTART;TZID=Europe/Paris:20260101T093000\nRRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR;COUNT=10",
    )?;
    rset.add_date(parse_date_with_timezone("2026-01-10 10:00:00", Some(&tz))?)?;
    rset.add_exdate(parse_date_with_timezone("2026-01-01 09:30:00", Some(&tz))?)?;
    rset.get_occurrences(None)
}
```

**How it works and pitfalls:** `EXDATE` matches by exact UTC instant, including hour, minute, and second. If `DTSTART` is `09:30:00` in `Europe/Paris`, the `EXDATE` must resolve to the same `09:30:00` instant in `Europe/Paris` (or `08:30:00Z` in UTC).

## Render localized schedule summaries in a Laravel service

**Goal:** Parse a rule and render a localized summary using the application's configured `RRuleService`.

```rust
use laravel_rust_rrule::{Limits, RRuleConfig, RRuleError, RRuleService};

fn summarize_schedule(rrule_str: &str, user_locale: &str) -> Result<String, RRuleError> {
    let service = RRuleService::new(
        RRuleConfig::new()
            .with_limits(Limits::strict())
            .with_default_locale("en")
            .with_fallback_locale(Some("en")),
    );
    let rule = service.parse(rrule_str)?;
    service.human_readable(&rule, Some(user_locale))
}
```

**How it works and pitfalls:** Unknown or unsupported locales fall back to `fallback_locale` (`"en"` by default). Malformed locale strings (including path separators or `..`) return `RRuleError::Locale` before any lookup runs.
