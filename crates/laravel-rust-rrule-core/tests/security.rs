//! Security boundary tests for untrusted RRULE and RSet inputs.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use laravel_rust_rrule_core::{
    Frequency, HumanReadableOptions, Limits, LocaleCatalog, LocaleOverride, RRule, RRuleError, RRuleParts,
    RSet, TemplateValue, builtin_locales, parse_date,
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
        if let Ok(rule) = RRule::parse_with_limits(&content, None, limits) {
            let _ = rule.rfc_string(true);
            let _ = rule.get_occurrences(Some(8));
        }
    }

    for entry in std::fs::read_dir(fuzz_root.join("parse_rset")).expect("parse_rset corpus") {
        let content = std::fs::read_to_string(entry.expect("entry").path()).expect("read seed");
        if let Ok(rset) = RSet::parse_with_limits(&content, None, limits) {
            let _ = rset.get_occurrences(Some(8));
        }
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
