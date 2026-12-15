# Human-readable formatting

Render recurrence rules as localized human-readable sentences in all 18 locales shipped by `rlanvin/php-rrule`, with custom date formatting and in-memory locale overlays.

## Built-in locales

`laravel-rust-rrule-core` bundles all 18 MIT-licensed locales synced from `rlanvin/php-rrule` v3.0.0 via `scripts/sync-upstream-data.py`:

`bn`, `cz`, `da`, `de`, `el`, `en`, `es`, `fa`, `fi`, `fr`, `he`, `it`, `ja`, `nl`, `pl`, `pt`, `ru`, `sv`.

Inspect the bundled list at runtime with `builtin_locales()`, and check provenance constants `UPSTREAM_I18N_VERSION` and `UPSTREAM_I18N_COMMIT`.

## Formatting options

Configure `HumanReadableOptions` using its builder methods:

```rust
use laravel_rust_rrule::{HumanReadableOptions, RRule, RRuleError, ZonedDateTime};

fn describe() -> Result<(), RRuleError> {
    let rule = RRule::parse(
        "DTSTART:20260101T090000Z\nRRULE:FREQ=WEEKLY;BYDAY=MO,FR;UNTIL=20260301T090000Z",
    )?;

    let short_date = |d: &ZonedDateTime| format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day());
    let opts = HumanReadableOptions::new()
        .locale("en")
        .date_formatter(&short_date);

    let text = rule.human_readable(&opts)?;
    assert_eq!(
        text,
        "weekly on Monday and Friday, starting from 2026-01-01, until 2026-03-01"
    );
    Ok(())
}
```

| Option | Default | Effect |
| --- | --- | --- |
| `locale` | `"en"` | Target locale (`"fr"`, `"en_IE"`, `"he"`, `"C"`). Region tags inherit from their base language. |
| `fallback` | `Some("en")` | Fallback locale if `locale` is not found; set `None::<&str>` to return `RRuleError::Locale`. |
| `date_formatter` | `YYYY-MM-DD HH:MM:SS` (`HH:MM:SS` for `start_time_only`) | Custom `&dyn Fn(&ZonedDateTime) -> String` for `DTSTART` and `UNTIL`. |
| `explicit_infinite` | `true` | Appends the localized `"forever"` suffix when a rule has neither `COUNT` nor `UNTIL`. |
| `include_start` | `true` | Includes the `DTSTART` clause. |
| `start_time_only` | `false` | Formats only the time of day for `DTSTART`. |
| `include_until` | `true` | Includes `UNTIL`, `COUNT`, or infinite suffix. |
| `custom_catalog` | `None` | In-memory `LocaleCatalog` for regional or application-specific overrides. |

## Custom locale overlays

Use `LocaleCatalog` instead of filesystem paths to override specific strings for a locale or region (for example `fr_BE` overriding `yearly` on top of built-in `fr`):

```rust
use laravel_rust_rrule::{
    HumanReadableOptions, LocaleCatalog, LocaleOverride, RRule, RRuleError, TemplateValue,
};

fn belgian_french() -> Result<String, RRuleError> {
    let mut catalog = LocaleCatalog::new();
    let mut fr_be = LocaleOverride::default();
    fr_be.strings.insert(
        "yearly".to_owned(),
        TemplateValue::Static("chaque année".to_owned()),
    );
    catalog.insert("fr_BE", fr_be)?;

    let rule = RRule::parse("DTSTART:20260101T090000Z\nRRULE:FREQ=YEARLY;COUNT=3")?;
    let opts = HumanReadableOptions::new()
        .locale("fr_BE")
        .include_start(false)
        .custom_catalog(&catalog);
    rule.human_readable(&opts)
}
```

## Syncing upstream locales

Regenerate `crates/laravel-rust-rrule-core/src/i18n_data.rs` and `tzdata_generated.rs` from the Composer-pinned upstream checkout and verify they are up to date:

```shellscript
python3 scripts/sync-upstream-data.py --check
```
