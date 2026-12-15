# Security

Trust boundaries, default resource limits for untrusted RFC 5545 inputs, and application responsibilities when exposing recurrence parsing or expansion to users.

Report security vulnerabilities privately through GitHub private vulnerability reporting as described in [SECURITY.md](../SECURITY.md). The full threat analysis lives in [design/threat-model.md](../design/threat-model.md).

## Trust boundaries

Treat raw `RRULE` strings, `RSET` blocks, `TZID` values, query bounds (`limit`, `index`, `begin`, `end`), and user-supplied `locale` strings as untrusted input. Keep `Limits`, `RRuleConfig`, and `LocaleCatalog` under application control.

## What the package enforces

Every parser and iterator enforces a `Limits` struct without panics, `unsafe` code, or unbounded internal caches:

| Limit | `Limits::default()` | `Limits::strict()` | Protects against |
| --- | --- | --- | --- |
| `max_input_bytes` | `65_536` | `8_192` | Oversized payloads |
| `max_lines` | `1_024` | `128` | Line flooding in `RSet` blocks |
| `max_parts_per_line` | `64` | `32` | Excess `RRULE` parameters |
| `max_list_items` | `1_024` | `128` | Oversized `BYxxx`, `RDATE`, `EXDATE` lists |
| `max_rules_per_set` | `64` | `16` | Fan-out in `RSet` k-way merge |
| `max_dates_per_set` | `4_096` | `512` | Memory growth from `RDATE`/`EXDATE` lists |
| `max_nesting_depth` | `8` | `4` | Stack/CPU exhaustion from nested `RSet` |
| `max_timeset_size` | `10_000` | `1_440` | `BYHOUR` × `BYMINUTE` × `BYSECOND` Cartesian blowup |
| `max_occurrences` | `100_000` | `5_000` | Unbounded allocation from huge `COUNT` or wide `UNTIL` |
| `max_steps` | `1_000_000` | `100_000` | CPU spin on sparse rules, impossible filters, or total `EXRULE` cancellation |
| `min_year..=max_year` | `1..=9998` | `1900..=2200` | Integer overflow and timestamp range exhaustion |

Additional safeguards:

- `RRule` and `RSet` stream lazily (`O(1)` candidate cursor for `RRule` without full-period buffering, `O(k)` merge heap for `RSet`) with no internal occurrence cache, and enforce a single query-wide `max_steps` budget across nested sets and membership fallbacks.
- Collections never pre-allocate capacity from untrusted `COUNT` or `limit` values.
- `BYxxx` lists are deduplicated, duplicate `RRULE` parts are rejected, and all `RSet` properties (including standalone `DTSTART`) are validated eagerly.
- `human_readable` validates raw locale strings strictly (ASCII letters, digits, `_`, `-`, `.`, max 64 bytes, no `..`) before alias resolution, truncates invalid tags in error messages, and never constructs filesystem paths from locale input.
- Three `cargo-fuzz` targets (`parse_rrule`, `parse_rset`, `human_readable`) with committed corpora guard against parser and formatter panics.

## What your application must still do

- **Use `Limits::strict()` on HTTP endpoints:** Register `RRuleServiceProvider::with_config(RRuleConfig::new().with_limits(Limits::strict()))` and customize `max_occurrences` and `max_steps` to match your request latency budget.
- **Bound expansion queries:** Always pass an explicit `limit` (or `end` date plus `limit`) when expanding user-submitted schedules for calendar UIs or notifications.
- **Require finite rules when needed:** Use `ValidRRule::new().require_finite(true)` or `ValidRSet::new().require_finite(true)` when downstream workflows cannot handle open-ended recurrences.
- **Apply rate limiting and request body size caps:** Bound total request payload sizes and per-user expansion frequency at the HTTP layer.
