# Threat model

`laravel-rust-rrule` parses, validates, expands, queries, and formats RFC 5545 recurrence rules (`RRULE`) and recurrence sets (`RSET`: `RRULE`, `RDATE`, `EXRULE`, `EXDATE`) from untrusted calendar feeds, user-submitted schedules, and API payloads.

## Trust boundaries

| Trusted | Untrusted |
| --- | --- |
| Application configuration (`Limits`, `RRuleConfig`, default locale, custom `LocaleCatalog`) | Raw RFC 5545 `RRULE` / `RSET` strings, `DTSTART` / `UNTIL` / `RDATE` / `EXDATE` values, `TZID` parameters, and user-supplied locale identifiers |
| Bundled locale catalogs generated from pinned upstream MIT files and bundled IANA timezone database (`jiff`) | Rule part parameters (`FREQ`, `INTERVAL`, `COUNT`, `BYxxx`, `BYSETPOS`, `WKST`) and query bounds (`limit`, `index`, `begin`, `end`, `date`) when exposed to users |

Adversaries:

- A remote caller submitting crafted RFC 5545 `RRULE` or `RSET` strings through calendar imports, event forms, or API endpoints to cause CPU exhaustion, memory exhaustion, integer overflow, or parser panics.
- A remote caller submitting crafted locale strings (such as path traversal segments or oversized tags) to `human_readable`.

## Assets

- Server CPU and worker availability: parsing, expansion, `occurs_at`, `count`, `get_occurrences*`, and `RSet` merge/exclusion loops must terminate within bounded steps even on adversarial rules.
- Server memory: parsing and iteration must never allocate proportional to untrusted `COUNT`, `INTERVAL`, `BYxxx` Cartesian products, or infinite stream length.
- Process stability: untrusted input must never trigger a panic, integer overflow, or stack overflow.
- Filesystem isolation: `human_readable` must never derive filesystem paths from untrusted locale strings or execute external code.

## Threats and mitigations

| Threat | Mitigation | Where |
| --- | --- | --- |
| Oversized input strings or excessive lines / list items / rules per set | `Limits` enforces hard caps incrementally during parsing without allocating past caps: `max_input_bytes` (default 64 KiB), `max_lines` (default 1,024), `max_parts_per_line` (default 64), `max_list_items` (default 1,024), `max_rules_per_set` (default 64 inclusion and 64 exclusion rules), `max_dates_per_set` (default 4,096 `RDATE` and 4,096 `EXDATE`), and `max_nesting_depth` (default 8). Control bytes and NUL bytes are rejected before trimming, duplicate `RRULE` parts are rejected, and all `RSet` properties (including standalone `DTSTART`) are validated eagerly. | `crates/laravel-rust-rrule-core/src/limits.rs`, `crates/laravel-rust-rrule-core/src/parser.rs`, `crates/laravel-rust-rrule-core/src/rset.rs` |
| Unbounded expansion from infinite rules, huge `COUNT`, or distant `UNTIL` | `get_occurrences` and `count` reject infinite rules (`RRuleError::InfiniteRule`). All materializing and scanning operations (`get_occurrences*`, `count`, `get`, `occurs_at`, `RSet` iteration) enforce `max_occurrences` (default 100,000) and a single query-wide shared `max_steps` budget (default 1,000,000) across parent and nested streams, returning `RRuleError::OccurrenceLimitExceeded` or `RRuleError::StepLimitExceeded`. Zero-limit queries return immediately without priming iterators, and collections never pre-allocate using untrusted `COUNT` or `limit`. | `crates/laravel-rust-rrule-core/src/rrule.rs`, `crates/laravel-rust-rrule-core/src/rset.rs`, `crates/laravel-rust-rrule-core/src/limits.rs` |
| Impossible `BYxxx` combinations that never match (e.g. Feb 30, Feb 29 on non-leap `INTERVAL=4`, contradictory `BYMONTH`/`BYYEARDAY`) | Empty-cycle detection caps consecutive non-yielding cycles per frequency (matching upstream Gregorian cycle bounds) and every cycle, mask entry, and candidate evaluation charges the shared `max_steps` budget before constructing dates, guaranteeing bounded termination. | `crates/laravel-rust-rrule-core/src/rrule.rs` |
| `RSet` total exclusion loop (`RRULE` completely cancelled by `EXRULE`, e.g. `RRULE:FREQ=DAILY` + `EXRULE:FREQ=DAILY`) | `RSet` iteration shares one `StepBudget` across the parent set and every child inclusion/exclusion rule or nested set, charging every skipped/excluded item and aborting with `RRuleError::StepLimitExceeded`. `RSet` uses a k-way min-heap advancing only the popped stream, keeping heap memory O(k) in the number of streams rather than O(n * k). | `crates/laravel-rust-rrule-core/src/rset.rs` |
| `timeset` Cartesian product amplification (`BYHOUR` x `BYMINUTE` x `BYSECOND`, or duplicate values) | `BYxxx` lists are deduplicated and checked against `max_list_items`, and `byhour.len() * byminute.len() * bysecond.len()` is checked with saturating arithmetic against `Limits::max_timeset_size` (default 10,000) before allocation. `RRuleIter` streams `(day_idx, time_idx)` lazily without materializing or buffering the full `days x timeset` period cross-product. | `crates/laravel-rust-rrule-core/src/rrule.rs` |
| Memory growth from unbounded internal occurrence caching | `RRule` and `RSet` are immutable and stream lazily with no unbounded internal cache (`<= 366` day indices per `RRuleIter` with zero per-step subdaily timeset allocation, `<= bysetpos.len()` for `BYSETPOS`, and `O(k)` merge-heap state plus a per-stream DST spring-forward reorder buffer bounded by `min(max_steps, 10_000)` that fails closed with `StepLimitExceeded` if exceeded). | `crates/laravel-rust-rrule-core/src/rrule.rs`, `crates/laravel-rust-rrule-core/src/rset.rs` |
| Integer overflow, UTF-8 slice panic, or calendar range panic from huge `INTERVAL`, extreme years, or malformed fields | All date/offset/time field slicing verifies ASCII boundaries first, all span construction uses fallible `jiff::Span::try_days`/`try_seconds` with checked arithmetic, and `Limits::min_year..=Limits::max_year` (default `1..=9998`, safely within `jiff::Timestamp::MAX` across all timezone offsets) is enforced. `#![forbid(unsafe_code)]`, `#![deny(clippy::unwrap_used)]`, and `#![deny(clippy::expect_used)]` are enabled across the workspace. | `crates/laravel-rust-rrule-core/src/rrule.rs`, `crates/laravel-rust-rrule-core/src/parser.rs` |
| Path traversal, alias bypass, or oversized error echoing via `human_readable` locale or `custom_path` | Raw locale tags are validated strictly (ASCII letters, digits, `_`, `-`, `.`, no `..`, max 64 bytes) before trimming, copying, or `C`/`POSIX` alias resolution, looked up only against compiled-in static tables or an in-memory `LocaleCatalog`, and truncated in error messages. No filesystem paths are constructed from locale input and no external files are executed. | `crates/laravel-rust-rrule-core/src/human.rs`, `crates/laravel-rust-rrule-core/src/i18n_data.rs` |
| Parser crashes or edge-case panics on malformed input | Three `cargo-fuzz` targets (`parse_rrule`, `parse_rset`, `human_readable`) with committed seed corpora exercise parsing, expansion, bounded queries, offsets, membership, and formatting under tight `Limits`. | `fuzz/` |

## Assumptions

- Callers exposing `RRule` or `RSet` expansion to untrusted network requests keep default `Limits` or configure tighter limits appropriate to their SLA (for example `max_occurrences = 1_000` and `max_steps = 50_000` for synchronous HTTP handlers).
- Timezone resolution calls `jiff::tz::TimeZone::get` (which uses Jiff's global timezone database with `tzdb-bundle-always` compiled in as a guaranteed fallback) plus the pinned Windows-to-IANA mapping table; unknown timezone names fail closed with `RRuleError::InvalidTimeZone`.
- The Laravel validation rules (`ValidRRule`, `ValidRSet`) validate syntax, semantics, and structural limits without expanding infinite occurrence streams, failing closed on any parse or limit error.

## Pre-release verification

Before releasing, run the independent `review-port` audit, the independent `gpt-6.2-astra` security review at `xhigh`, all conformance and security boundary tests, and the fuzz targets over their seed corpora.
