# Changelog

All notable changes to this package. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow the package standards'
versioning rules: while the version is `0.x`, a minor release may break, a patch never does.

## [Unreleased]

## [0.2.0] - 2026-12-17

Requires `laravel-rust` 0.4 (was 0.3).

### Changed

- **Breaking:** requires `laravel-rust` 0.4 (was 0.3).

### Migration from 0.1

Update your dependencies in `Cargo.toml`.

Before:

```toml
[dependencies]
laravel-rust = "0.3"
laravel-rust-rrule = "0.1"
```

After:

```toml
[dependencies]
laravel-rust = "0.4"
laravel-rust-rrule = "0.2"
```

If you use only `laravel-rust-rrule-core`, update it to `"0.2"`. The core crate remains independent of Laravel.

## [0.1.1] - 2026-12-15

### Fixed

- Declare composite SPDX licence `MIT AND BSD-3-Clause AND Unicode-DFS-2016` across both crates, ship `LICENSES/{MIT,BSD-3-Clause,Unicode-DFS-2016}.txt` in both packaged archives, and credit `python-dateutil` (`BSD-3-Clause`) and Unicode CLDR (`Unicode-DFS-2016`) in `NOTICE` and `README.md`.
- Keep `LocaleCatalog` parity and migration wording neutral.

## [0.1.0] - 2026-12-15

### Added

- `laravel-rust-rrule-core`: framework-free RFC 5545 recurrence rule (`RRule`) and recurrence set (`RSet`) parser, validator, streaming iterator, and query API (`get_occurrences`, `get_occurrences_between`, `get_occurrences_after`, `get_occurrences_before`, `get_nth_occurrence_*`, `occurs_at`, `count`, `get`, `offset_exists`, `rfc_string`), with full parity against `rlanvin/php-rrule` v3.0.0 across 215 PHP fixtures (including adapted RFC 5545 §3.8.5.3 examples).
- Localized `human_readable` formatting in all 18 upstream MIT locales (`bn`, `cz`, `da`, `de`, `el`, `en`, `es`, `fa`, `fi`, `fr`, `he`, `it`, `ja`, `nl`, `pl`, `pt`, `ru`, `sv`), safe in-memory `LocaleCatalog` overlays, and 137 Windows-to-IANA timezone mappings synced from pinned upstream sources.
- Hardened `Limits` (`Limits::default()` and `Limits::strict()`) bounding input size, lines, rule parts, list lengths, timeset expansion, occurrence counts, query-wide iteration steps, year range, and DST spring-forward reordering without panics or unbounded internal caches, plus a threat model and three `cargo-fuzz` targets with seed corpora.
- `laravel-rust-rrule`: Laravel for Rust 0.3 adapter providing `RRuleConfig`, `RRuleService`, `RRuleServiceProvider`, `ValidRRule`, and `ValidRSet`.
