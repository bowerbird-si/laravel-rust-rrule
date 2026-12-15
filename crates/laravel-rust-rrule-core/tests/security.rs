//! Security boundary tests for untrusted RRULE and RSet inputs.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use laravel_rust_rrule_core::{
    Frequency, HumanReadableOptions, Limits, LocaleCatalog, LocaleOverride, RRule, RRuleError, RRuleParts,
    RSet, TemplateValue, builtin_locales, create_from_rfc_string_with_limits, parse_date, parse_timezone,
};

#[test]
fn rejects_oversized_input_bytes() {
    let limits = Limits::default().with_max_input_bytes(64);
    let oversized = format!("FREQ=DAILY;BYMONTHDAY={}", "1,".repeat(50));
    let err = RRule::parse_with_limits(&oversized, None, limits).unwrap_err();
    assert!(matches!(
        err,
        RRuleError::InputLimitExceeded {
            kind: "input_bytes",
            ..
        }
    ));
}

#[test]
fn rejects_nul_bytes_and_control_chars() {
    assert!(matches!(
        RRule::parse("FREQ=DAILY\0;COUNT=5"),
        Err(RRuleError::InvalidSyntax(_))
    ));
    assert!(matches!(
        RRule::parse("FREQ=DAILY\x07;COUNT=5"),
        Err(RRuleError::InvalidSyntax(_))
    ));
}

#[test]
fn rejects_excessive_list_items_and_timeset_blowup() {
    let limits = Limits::default().with_max_list_items(10);
    let rule = "FREQ=MONTHLY;BYMONTHDAY=1,2,3,4,5,6,7,8,9,10,11";
    assert!(matches!(
        RRule::parse_with_limits(rule, None, limits),
        Err(RRuleError::InputLimitExceeded {
            kind: "list_items",
            ..
        })
    ));

    // 24 * 60 * 60 = 86,400 > default max_timeset_size (10,000)
    let hours: Vec<u8> = (0..24).collect();
    let mins: Vec<u8> = (0..60).collect();
    let secs: Vec<u8> = (0..60).collect();
    let parts = RRuleParts::new(Frequency::Daily)
        .dtstart(parse_date("2026-01-01 00:00:00").unwrap())
        .by_hour(hours)
        .by_minute(mins)
        .by_second(secs)
        .count(1);
    assert!(matches!(
        RRule::from_parts(parts),
        Err(RRuleError::TimesetLimitExceeded { actual: 86_400, .. })
    ));
}

#[test]
fn bounds_huge_count_and_distant_until() {
    let limits = Limits::default().with_max_occurrences(50);
    let rule = RRule::parse_with_limits(
        "DTSTART:20260101T000000Z\nRRULE:FREQ=SECONDLY;COUNT=999999999",
        None,
        limits,
    )
    .unwrap();
    assert!(matches!(
        rule.get_occurrences(None),
        Err(RRuleError::OccurrenceLimitExceeded { limit: 50 })
    ));
    assert!(matches!(
        rule.count(),
        Err(RRuleError::OccurrenceLimitExceeded { limit: 50 })
    ));

    let rule_until = RRule::parse_with_limits(
        "DTSTART:20260101T000000Z\nRRULE:FREQ=SECONDLY;UNTIL=99981231T235959Z",
        None,
        limits,
    )
    .unwrap();
    assert!(matches!(
        rule_until.get_occurrences(None),
        Err(RRuleError::OccurrenceLimitExceeded { limit: 50 })
    ));

    // Extreme year 9999 fails cleanly without panic.
    assert!(RRule::parse("DTSTART:20260101T000000Z\nRRULE:FREQ=DAILY;UNTIL=99991231T235959Z").is_err());
}

#[test]
fn bounds_rset_total_exclusion_spin() {
    let limits = Limits::default().with_max_steps(500);
    let rset = RSet::parse_with_limits(
        "DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY\nEXRULE:FREQ=DAILY",
        None,
        limits,
    )
    .unwrap();
    let err = rset.get_occurrences(Some(1)).unwrap_err();
    assert!(matches!(err, RRuleError::StepLimitExceeded { limit: 500 }));
}

#[test]
fn bounds_rset_nesting_depth_and_rule_count() {
    let limits = Limits::default()
        .with_max_nesting_depth(2)
        .with_max_rules_per_set(2);

    let mut rset = RSet::with_limits(limits);
    rset.add_rrule_str("FREQ=DAILY;COUNT=1").unwrap();
    rset.add_rrule_str("FREQ=WEEKLY;COUNT=1").unwrap();
    assert!(matches!(
        rset.add_rrule_str("FREQ=MONTHLY;COUNT=1"),
        Err(RRuleError::InputLimitExceeded {
            kind: "rrules_per_set",
            ..
        })
    ));

    let l0 = RSet::with_limits(limits);
    let mut l1 = RSet::with_limits(limits);
    l1.add_rset(l0).unwrap();
    let mut l2 = RSet::with_limits(limits);
    l2.add_rset(l1).unwrap();
    let mut l3 = RSet::with_limits(limits);
    assert!(matches!(
        l3.add_rset(l2),
        Err(RRuleError::NestingDepthExceeded { depth: 3, limit: 2 })
    ));
}

#[test]
fn handles_huge_interval_without_overflow_or_panic() {
    let rule = RRule::parse("DTSTART:20260101T090000Z\nRRULE:FREQ=YEARLY;INTERVAL=999999;COUNT=5").unwrap();
    let err = rule.get_occurrences(None).unwrap_err();
    assert!(matches!(err, RRuleError::DateOutOfRange { .. }));

    // With UNTIL, stepping past UNTIL stops cleanly after yielding the first occurrence.
    let rule_until =
        RRule::parse("DTSTART:20260101T090000Z\nRRULE:FREQ=YEARLY;INTERVAL=999999;UNTIL=20300101T090000Z")
            .unwrap();
    assert_eq!(rule_until.get_occurrences(None).unwrap().len(), 1);
}

#[test]
fn rejects_path_traversal_in_human_readable_locale() {
    let rule = RRule::parse("DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=2").unwrap();
    for bad in [
        "../../etc/passwd",
        "en/../../secret",
        "en\0",
        "../fr",
        &"a".repeat(100),
    ] {
        let opts = HumanReadableOptions::new().locale(bad).fallback(None::<&str>);
        assert!(
            matches!(rule.human_readable(&opts), Err(RRuleError::Locale(_))),
            "expected locale rejection for {bad:?}"
        );
    }
}

#[test]
fn supports_custom_in_memory_locale_overlay_and_c_locale() {
    assert_eq!(builtin_locales().len(), 18);

    let rule = RRule::parse("DTSTART:20260101T090000Z\nRRULE:FREQ=YEARLY;UNTIL=20260105T090000Z").unwrap();

    let mut catalog = LocaleCatalog::new();
    let mut ov = LocaleOverride::default();
    ov.strings.insert(
        "yearly".to_owned(),
        TemplateValue::Static("chaque année".to_owned()),
    );
    catalog.insert("fr_BE", ov).unwrap();

    let opts = HumanReadableOptions::new()
        .locale("fr_BE")
        .custom_catalog(&catalog);
    assert_eq!(
        rule.human_readable(&opts).unwrap(),
        "chaque année, à partir du 2026-01-01 09:00:00, jusqu'au 2026-01-05 09:00:00"
    );

    let c_opts = HumanReadableOptions::new().locale("C").fallback(None::<&str>);
    assert!(rule.human_readable(&c_opts).unwrap().starts_with("yearly"));
}

#[test]
fn fuzz_seed_corpora_never_panic() {
    let fuzz_root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .join("fuzz")
        .join("corpus");

    let limits = Limits::strict().with_max_occurrences(16).with_max_steps(2_000);

    for entry in std::fs::read_dir(fuzz_root.join("parse_rrule")).expect("parse_rrule corpus") {
        let content = std::fs::read_to_string(entry.expect("entry").path()).expect("read seed");
        let _ = parse_date(&content);
        let _ = parse_timezone(&content);
        if let Ok(rule) = RRule::parse_with_limits(&content, None, limits) {
            let _ = rule.rfc_string(true);
            let _ = rule.rfc_string(false);
            let occs = rule.get_occurrences(Some(8)).unwrap_or_default();
            let _ = rule.occurs_at(rule.dtstart());
            let _ = rule.get(3);
            let _ = rule.count();
            if let (Some(first), Some(last)) = (occs.first(), occs.last()) {
                let _ = rule.get_occurrences_between(Some(first), Some(last), Some(8));
                let _ = rule.occurs_at(last);
            }
        }
    }

    for entry in std::fs::read_dir(fuzz_root.join("parse_rset")).expect("parse_rset corpus") {
        let content = std::fs::read_to_string(entry.expect("entry").path()).expect("read seed");
        if let Ok(rset) = RSet::parse_with_limits(&content, None, limits) {
            let occs = rset.get_occurrences(Some(8)).unwrap_or_default();
            let _ = rset.get(3);
            let _ = rset.count();
            if let (Some(first), Some(last)) = (occs.first(), occs.last()) {
                let _ = rset.get_occurrences_between(Some(first), Some(last), Some(8));
                let _ = rset.occurs_at(last);
            }
        }
        let _ = create_from_rfc_string_with_limits(&content, false, limits);
    }

    for entry in std::fs::read_dir(fuzz_root.join("human_readable")).expect("human_readable corpus") {
        let content = std::fs::read_to_string(entry.expect("entry").path()).expect("read seed");
        let (locale, rule_str) = content.split_once('\n').unwrap_or(("en", &content));
        if let Ok(rule) = RRule::parse_with_limits(rule_str, None, limits) {
            let opts = HumanReadableOptions::new().locale(locale).fallback(None::<&str>);
            let _ = rule.human_readable(&opts);
        }
    }
}

#[test]
fn edge_cases_limit_zero_until_9998_and_dst_hourly_occurs_at() {
    // limit = Some(0) returns empty immediately even on a spin-prone RSet.
    let spin_rset = RSet::parse_with_limits(
        "DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY\nEXRULE:FREQ=DAILY",
        None,
        Limits::default().with_max_steps(10),
    )
    .unwrap();
    assert!(spin_rset.get_occurrences(Some(0)).unwrap().is_empty());

    // UNTIL at max_year (9998) finishes cleanly without DateOutOfRange.
    let end_9998 =
        RRule::parse("DTSTART:99980101T090000Z\nRRULE:FREQ=YEARLY;UNTIL=99981231T235959Z").unwrap();
    assert_eq!(end_9998.get_occurrences(None).unwrap().len(), 1);

    // Hourly occurs_at matches wall-clock expansion across DST spring-forward (both RRule and RSet).
    let hourly =
        RRule::parse("DTSTART;TZID=America/New_York:20260307T090000\nRRULE:FREQ=HOURLY;INTERVAL=2").unwrap();
    let occs = hourly.get_occurrences(Some(14)).unwrap();
    let march8_0900 = laravel_rust_rrule_core::parse_date_with_timezone(
        "2026-03-08 09:00:00",
        Some(&parse_timezone("America/New_York").unwrap()),
    )
    .unwrap();
    assert!(occs.iter().any(|dt| dt.timestamp() == march8_0900.timestamp()));
    assert!(hourly.occurs_at(&march8_0900).unwrap());

    let rset_hourly =
        RSet::parse("DTSTART;TZID=America/New_York:20260307T090000\nRRULE:FREQ=HOURLY;INTERVAL=2").unwrap();
    assert!(rset_hourly.occurs_at(&march8_0900).unwrap());

    let rset_excluded = RSet::parse(
        "DTSTART;TZID=America/New_York:20260307T090000\n\
         RRULE:FREQ=HOURLY;INTERVAL=2\n\
         EXRULE:FREQ=HOURLY;INTERVAL=2",
    )
    .unwrap();
    assert!(!rset_excluded.occurs_at(&march8_0900).unwrap());
}

#[test]
fn rejects_multibyte_utf8_in_dates_times_and_offsets_without_panic() {
    assert!(parse_timezone("+€00").is_err());
    assert!(parse_timezone("-é0:00").is_err());
    assert!(parse_date("2026-01-é").is_err());
    assert!(parse_date("2026-01-01T12:00:é").is_err());
    assert!(parse_date("2026-01-01 12:00:€").is_err());
    assert!(RRule::parse("DTSTART;TZID=+€00:20260101T090000\nRRULE:FREQ=DAILY;COUNT=1").is_err());
    assert!(RSet::parse("RDATE:2026-01-é").is_err());
    assert!(RSet::parse("EXDATE:2026-01-01T12:00:é").is_err());
}

#[test]
fn handles_u32_max_interval_across_all_frequencies_without_panic() {
    for freq in ["DAILY", "WEEKLY", "HOURLY", "MINUTELY", "MONTHLY", "YEARLY"] {
        let rule = RRule::parse(&format!(
            "DTSTART:20260101T090000Z\nRRULE:FREQ={freq};INTERVAL=4000000000;COUNT=5"
        ))
        .unwrap();
        let err = rule.get_occurrences(None).unwrap_err();
        assert!(
            matches!(err, RRuleError::DateOutOfRange { .. }),
            "expected DateOutOfRange for {freq}, got {err:?}"
        );

        let rule_until = RRule::parse(&format!(
            "DTSTART:20260101T090000Z\nRRULE:FREQ={freq};INTERVAL=4000000000;UNTIL=20300101T090000Z"
        ))
        .unwrap();
        assert_eq!(rule_until.get_occurrences(None).unwrap().len(), 1);
    }

    // 4e9 seconds is ~126.8 years: COUNT=5 fits in 1..=9998, COUNT=100 crosses max_year cleanly.
    let sec_small =
        RRule::parse("DTSTART:20260101T090000Z\nRRULE:FREQ=SECONDLY;INTERVAL=4000000000;COUNT=5").unwrap();
    assert_eq!(sec_small.get_occurrences(None).unwrap().len(), 5);
    let sec_far =
        RRule::parse("DTSTART:20260101T090000Z\nRRULE:FREQ=SECONDLY;INTERVAL=4000000000;COUNT=100").unwrap();
    assert!(matches!(
        sec_far.get_occurrences(None),
        Err(RRuleError::DateOutOfRange { .. })
    ));
}

#[test]
fn streams_candidates_lazily_without_buffering_full_year_and_charges_discards() {
    let hours: Vec<u8> = (0..24).collect();
    let mins: Vec<u8> = (0..60).collect();

    // 1,440 times/day * 365 days = 525,600 candidates in one YEARLY period, yet asking for 1
    // occurrence under a 20-step budget succeeds immediately because candidates stream lazily.
    let tight = Limits::strict().with_max_steps(20);
    let parts = RRuleParts::new(Frequency::Yearly)
        .dtstart(parse_date("2026-01-01 00:00:00Z").unwrap())
        .by_month(1..=12)
        .by_month_day(1..=31)
        .by_hour(hours.clone())
        .by_minute(mins.clone());
    let rule = RRule::from_parts_with_limits(parts, tight).unwrap();
    let first = rule.get_occurrences(Some(1)).unwrap();
    assert_eq!(first.len(), 1);

    // When DTSTART is late in the year, discarded < DTSTART candidates still charge the step budget
    // so a single-result query cannot perform 525k uncharged candidate constructions.
    let late_limits = Limits::strict().with_max_steps(2_000);
    let late_parts = RRuleParts::new(Frequency::Yearly)
        .dtstart(parse_date("2026-12-31 23:59:00Z").unwrap())
        .by_month(1..=12)
        .by_month_day(1..=31)
        .by_hour(hours)
        .by_minute(mins);
    let late_rule = RRule::from_parts_with_limits(late_parts, late_limits).unwrap();
    let err = late_rule.get_occurrences(Some(1)).unwrap_err();
    assert!(matches!(err, RRuleError::StepLimitExceeded { limit: 2_000 }));
}

#[test]
fn shares_step_budget_across_rset_children_and_occurs_at() {
    // 10 child rules each performing ~50 steps before reaching target: combined > 200 must abort.
    let limits = Limits::strict().with_max_steps(200);
    let mut rset = RSet::with_limits(limits);
    for day_offset in 1..=10 {
        rset.add_rrule_str(&format!(
            "DTSTART:202601{day_offset:02}T090000Z\nRRULE:FREQ=DAILY;COUNT=200"
        ))
        .unwrap();
    }
    let probe = parse_date("2026-06-01 09:00:00Z").unwrap();
    let err = rset.occurs_at(&probe).unwrap_err();
    assert!(matches!(err, RRuleError::StepLimitExceeded { limit: 200 }));

    // Iteration across many exclusion rules also shares the single query-wide step budget.
    let mut spin = RSet::with_limits(Limits::strict().with_max_steps(60));
    spin.add_rrule_str("DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=100")
        .unwrap();
    for _ in 0..8 {
        spin.add_exrule_str("DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=100")
            .unwrap();
    }
    let err = spin.get_occurrences(Some(1)).unwrap_err();
    assert!(matches!(err, RRuleError::StepLimitExceeded { limit: 60 }));
}

#[test]
fn rejects_deferred_rset_dtstart_duplicate_parts_and_reordered_until() {
    // Standalone malformed DTSTART in RSet must fail immediately.
    assert!(RSet::parse("DTSTART:not-a-date").is_err());

    // Duplicate RRULE keys must fail instead of silently overwriting.
    assert!(matches!(
        RRule::parse("FREQ=DAILY;COUNT=2;COUNT=5"),
        Err(RRuleError::InvalidRule(_))
    ));
    assert!(matches!(
        RRule::parse("FREQ=DAILY;INTERVAL=1;INTERVAL=2"),
        Err(RRuleError::InvalidRule(_))
    ));

    // UNTIL vs DTSTART compatibility must not depend on line order.
    assert!(matches!(
        RRule::parse("RRULE:FREQ=DAILY;UNTIL=20260105T090000Z\nDTSTART:20260101"),
        Err(RRuleError::InvalidDate(_))
    ));
    assert!(matches!(
        RRule::parse("RRULE:FREQ=DAILY;UNTIL=20260105\nDTSTART:20260101T090000Z"),
        Err(RRuleError::InvalidDate(_))
    ));
}

#[test]
fn enforces_strict_locale_policy_before_alias_and_bounds_error_text() {
    let rule = RRule::parse("DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=2").unwrap();

    for bad in [
        "C./../../etc/passwd",
        "C.",
        "C.UTF-8.extra",
        " en ",
        "en\n",
        "en.",
        "en..UTF-8",
    ] {
        let opts = HumanReadableOptions::new().locale(bad).fallback(None::<&str>);
        assert!(
            matches!(rule.human_readable(&opts), Err(RRuleError::Locale(_))),
            "expected locale rejection for {bad:?}"
        );
    }

    // Valid C.UTF-8 alias still resolves to English.
    let valid_c = HumanReadableOptions::new()
        .locale("C.UTF-8")
        .fallback(None::<&str>);
    assert!(rule.human_readable(&valid_c).unwrap().starts_with("daily"));

    // Oversized invalid locale error message is truncated cleanly.
    let huge = "x".repeat(5_000);
    let opts = HumanReadableOptions::new()
        .locale(huge.as_str())
        .fallback(None::<&str>);
    let err = rule.human_readable(&opts).unwrap_err();
    assert!(
        err.to_string().len() < 200,
        "error message unexpectedly long: {}",
        err.to_string().len()
    );
}

#[test]
fn rset_merges_and_excludes_cleanly_across_dst_spring_forward() {
    // On 2026-03-08 in America/New_York, 02:00/02:30 spring forward to 03:00/03:30.
    // RSet must keep merged output sorted, deduplicated, and respect EXDATE at 03:00.
    let rset = RSet::parse(
        "DTSTART;TZID=America/New_York:20260308T010000\n\
         RRULE:FREQ=DAILY;BYHOUR=2,3;BYMINUTE=0,30;COUNT=4\n\
         EXDATE;TZID=America/New_York:20260308T030000",
    )
    .unwrap();
    let occs = rset.get_occurrences(None).unwrap();
    assert_eq!(occs.len(), 1);
    assert_eq!(occs[0].hour(), 3);
    assert_eq!(occs[0].minute(), 30);

    // Without EXDATE, occurrences are strictly ascending and deduplicated (03:00, 03:30).
    let no_ex = RSet::parse(
        "DTSTART;TZID=America/New_York:20260308T010000\n\
         RRULE:FREQ=DAILY;BYHOUR=2,3;BYMINUTE=0,30;COUNT=4",
    )
    .unwrap();
    let all = no_ex.get_occurrences(None).unwrap();
    assert_eq!(all.len(), 2);
    assert!(all[0].timestamp() < all[1].timestamp());
}

#[test]
fn dst_occurs_at_and_rset_exrule_agree_across_spring_forward_and_dateline_skip() {
    let ny = parse_timezone("America/New_York").unwrap();
    let march8_0300 =
        laravel_rust_rrule_core::parse_date_with_timezone("2026-03-08 03:00:00", Some(&ny)).unwrap();
    let march8_0320 =
        laravel_rust_rrule_core::parse_date_with_timezone("2026-03-08 03:20:00", Some(&ny)).unwrap();
    let march8_0330 =
        laravel_rust_rrule_core::parse_date_with_timezone("2026-03-08 03:30:00", Some(&ny)).unwrap();

    // 1. Subdaily out-of-order spring-forward (02:20 -> 03:20 emitted before 03:00):
    let minutely = RRule::parse(
        "DTSTART;TZID=America/New_York:20260308T010000\nRRULE:FREQ=MINUTELY;INTERVAL=40;COUNT=5",
    )
    .unwrap();
    assert!(minutely.occurs_at(&march8_0300).unwrap());
    assert!(minutely.occurs_at(&march8_0320).unwrap());

    // Even under max_timeset_size = 1 (valid for MINUTELY;INTERVAL=40), RSet must reorder the
    // spring-forward gap cleanly and exclude 03:00 in both iteration and occurs_at.
    let tight_timeset = Limits::strict().with_max_timeset_size(1);
    for exrule in [
        "EXRULE:FREQ=MINUTELY;INTERVAL=40;COUNT=5",
        "EXRULE:FREQ=MINUTELY;INTERVAL=40;BYSECOND=0;BYSETPOS=1;COUNT=5",
    ] {
        let block = format!(
            "DTSTART;TZID=America/New_York:20260308T010000\n\
             RDATE;TZID=America/New_York:20260308T030000\n\
             {exrule}"
        );
        let rset = RSet::parse_with_limits(&block, None, tight_timeset).unwrap();
        assert!(
            rset.get_occurrences(None).unwrap().is_empty(),
            "expected 03:00 excluded for {exrule}"
        );
        assert!(
            !rset.occurs_at(&march8_0300).unwrap(),
            "expected occurs_at(03:00) == false for {exrule}"
        );
    }

    // 2. Daily spring-forward (02:30 -> 03:30): occurs_at and EXRULE must agree with iteration.
    let daily = RRule::parse("DTSTART;TZID=America/New_York:20260307T023000\nRRULE:FREQ=DAILY").unwrap();
    let daily_occs = daily.get_occurrences(Some(3)).unwrap();
    assert!(
        daily_occs
            .iter()
            .any(|d| d.timestamp() == march8_0330.timestamp())
    );
    assert!(daily.occurs_at(&march8_0330).unwrap());

    let daily_rset = RSet::parse(
        "DTSTART;TZID=America/New_York:20260307T023000\n\
         RDATE;TZID=America/New_York:20260308T033000\n\
         EXRULE:FREQ=DAILY",
    )
    .unwrap();
    assert!(daily_rset.get_occurrences(None).unwrap().is_empty());
    assert!(!daily_rset.occurs_at(&march8_0330).unwrap());

    // 3. 24-hour dateline skip (Pacific/Apia skipped Friday 2011-12-30 -> Saturday 2011-12-31).
    let apia = RRule::parse("DTSTART;TZID=Pacific/Apia:20111223T090000\nRRULE:FREQ=WEEKLY;BYDAY=FR;COUNT=3")
        .unwrap();
    let apia_occs = apia.get_occurrences(None).unwrap();
    assert_eq!(apia_occs.len(), 3);
    for occ in &apia_occs {
        assert!(apia.occurs_at(occ).unwrap(), "apia occurs_at failed for {occ}");
    }

    // 4. Dense secondly gap exceeding max_steps fails closed instead of emitting out-of-order.
    let dense = RSet::parse_with_limits(
        "DTSTART;TZID=America/New_York:20260308T015959\n\
         RDATE;TZID=America/New_York:20260308T030000\n\
         EXRULE:FREQ=SECONDLY",
        None,
        Limits::strict().with_max_steps(200),
    )
    .unwrap();
    assert!(matches!(
        dense.get_occurrences(Some(1)),
        Err(RRuleError::StepLimitExceeded { limit: 200 })
    ));
}

#[test]
fn rejects_duplicate_inline_and_standalone_dtstart_and_classifies_dtstart_str() {
    // Both orders of inline RRULE DTSTART + standalone DTSTART must fail consistently.
    assert!(matches!(
        RRule::parse("RRULE:DTSTART=20260101;FREQ=DAILY\nDTSTART:20260102"),
        Err(RRuleError::InvalidRule(_))
    ));
    assert!(matches!(
        RRule::parse("DTSTART:20260102\nRRULE:DTSTART=20260101;FREQ=DAILY"),
        Err(RRuleError::InvalidRule(_))
    ));

    // parse_with_dtstart_str classifies 8-digit basic dates as Date and UTC strings as Utc.
    assert!(matches!(
        RRule::parse_with_dtstart_str("FREQ=DAILY;UNTIL=20260105T090000Z", "20260101", Limits::default()),
        Err(RRuleError::InvalidDate(_))
    ));
    assert!(matches!(
        RRule::parse_with_dtstart_str(
            "FREQ=DAILY;UNTIL=20260105T090000",
            "2026-01-01T09:00:00Z",
            Limits::default()
        ),
        Err(RRuleError::InvalidDate(_))
    ));
    assert!(
        RRule::parse_with_dtstart_str(
            "FREQ=DAILY;UNTIL=20260105T090000Z",
            "2026-01-01T09:00:00Z",
            Limits::default()
        )
        .is_ok()
    );
}

#[test]
fn bounds_hourly_rejected_day_steps_and_truncates_token_errors() {
    let mins: Vec<u8> = (0..60).collect();
    let secs: Vec<u8> = (0..60).collect();
    let parts = RRuleParts::new(Frequency::Hourly)
        .dtstart(parse_date("2026-01-01 00:00:00Z").unwrap())
        .by_month([2])
        .by_month_day([30])
        .by_minute(mins)
        .by_second(secs);
    let rule = RRule::from_parts_with_limits(parts, Limits::default().with_max_steps(100)).unwrap();
    assert!(matches!(
        rule.get_occurrences(Some(1)),
        Err(RRuleError::StepLimitExceeded { limit: 100 })
    ));

    let huge = "X".repeat(2_000);
    let freq_err = huge.parse::<Frequency>().unwrap_err().to_string();
    assert!(freq_err.len() < 200);
}
