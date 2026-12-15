# Getting started

Install `laravel-rust-rrule` or the framework-free `laravel-rust-rrule-core` crate, expand a recurrence rule, and register the Laravel service provider.

## Prerequisites

- Rust 1.99 or newer (edition 2024)
- `laravel-rust` 0.3 when using the Laravel adapter (`laravel-rust-rrule`)

## Installation

For a Laravel for Rust application:

```shellscript
cargo add --git https://github.com/bowerbird-si/laravel-rust-rrule laravel-rust-rrule
```

For a framework-free Rust binary, worker, or library:

```shellscript
cargo add --git https://github.com/bowerbird-si/laravel-rust-rrule laravel-rust-rrule-core
```

## Minimal example

Parse an RFC 5545 `DTSTART` + `RRULE` block, expand occurrences, format a human-readable description, and exclude a date with `RSet`:

```rust
use laravel_rust_rrule::{HumanReadableOptions, RRule, RRuleError, RSet};

fn main() -> Result<(), RRuleError> {
    let rule = RRule::parse(
        "DTSTART;TZID=America/New_York:20260105T090000\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR;COUNT=4",
    )?;
    for occurrence in rule.get_occurrences(None)? {
        println!("{occurrence}");
    }

    let description =
        rule.human_readable(&HumanReadableOptions::new().locale("en").include_start(false))?;
    println!("Description: {description}");

    let rset = RSet::parse(
        "DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=4\nEXDATE:20260102T090000Z",
    )?;
    println!("RSet occurrences: {}", rset.count()?);
    Ok(())
}
```

## Laravel setup

Register `RRuleServiceProvider` with your application to configure shared `Limits` and default locale settings for `RRuleService`, `ValidRRule`, and `ValidRSet`:

```rust
use laravel::Application;
use laravel_rust_rrule::{Limits, RRuleConfig, RRuleServiceProvider};

fn configure_app() {
    let config = RRuleConfig::new()
        .with_limits(Limits::strict())
        .with_default_locale("en");

    let _app = Application::configure()
        .with_providers(|providers| {
            providers.add(RRuleServiceProvider::with_config(config));
        })
        .create();
}
```

## Next

- Read [Recurrence rules (RRule)](rrule.md) for parsing, validation, queries, and `rfc_string`.
- Read [Recurrence sets (RSet)](rset.md) to combine rules and exclusions.
- Read [Security](security.md) before accepting `RRULE` strings from external users.
