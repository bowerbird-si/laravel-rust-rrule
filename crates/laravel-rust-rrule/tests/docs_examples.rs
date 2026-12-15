//! Verifies every code example in docs/*.md and docs/home.toml compiles and matches asserted output.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use laravel::validation::{Rule, Rules};
use laravel_rust_rrule::{
    ByWeekday, Frequency, HumanReadableOptions, Limits, LocaleCatalog, LocaleOverride, ParsedRecurrence,
    RRule, RRuleConfig, RRuleError, RRuleParts, RRuleService, RSet, TemplateValue, ValidRRule, Weekday,
    ZonedDateTime, create_from_rfc_string, parse_date, parse_date_with_timezone, parse_timezone,
};
use serde_json::{Map, json};

#[test]
fn docs_rrule_and_home_examples() -> Result<(), RRuleError> {
    let from_str = RRule::parse("DTSTART:20260101T090000Z\nRRULE:FREQ=MONTHLY;BYDAY=1FR;COUNT=3")?;
    assert_eq!(from_str.count()?, 3);

    let parts = RRuleParts::new(Frequency::Monthly)
        .dtstart(parse_date("2026-01-01 09:00:00")?)
        .by_day([ByWeekday::nth(Weekday::Friday, 1)?])
        .count(3);
    let from_parts = RRule::from_parts(parts)?;
    assert_eq!(from_str.get_occurrences(None)?, from_parts.get_occurrences(None)?);

    let parsed = create_from_rfc_string(
        "DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=2\nEXDATE:20260102T090000Z",
        false,
    )?;
    let count = match parsed {
        ParsedRecurrence::RRule(r) => r.count()?,
        ParsedRecurrence::RSet(s) => s.count()?,
        _ => 0,
    };
    assert_eq!(count, 1);

    // home.toml example 1
    let home_rule = RRule::parse(
        "DTSTART;TZID=America/New_York:20260105T090000\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR;COUNT=4",
    )?;
    assert_eq!(home_rule.get_occurrences(None)?.len(), 4);
    let text = home_rule.human_readable(&HumanReadableOptions::new().locale("en").include_start(false))?;
    assert_eq!(text, "weekly on Monday, Wednesday and Friday, 4 times");

    // home.toml example 2
    let home_rset = RSet::parse(
        "DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=4\nRDATE:20260110T090000Z\nEXDATE:20260102T090000Z",
    )?;
    assert_eq!(home_rset.count()?, 4);
    Ok(())
}

#[test]
fn docs_rset_and_human_readable_examples() -> Result<(), RRuleError> {
    let block = "\
DTSTART:20260101T090000Z
RRULE:FREQ=DAILY;COUNT=5
RDATE:20260110T090000Z
EXDATE:20260102T090000Z
EXRULE:FREQ=DAILY;INTERVAL=2;COUNT=2";
    let rset = RSet::parse(block)?;
    assert_eq!(rset.count()?, 3);
    assert!(!rset.occurs_at(&parse_date("2026-01-02 09:00:00")?)?);
    assert!(rset.occurs_at(&parse_date("2026-01-10 09:00:00")?)?);

    let mut prog = RSet::new();
    prog.add_rrule_str("DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=4")?;
    prog.add_date(parse_date("2026-01-10 09:00:00")?)?;
    prog.add_exdate(parse_date("2026-01-03 09:00:00")?)?;
    prog.remove_exdate(&parse_date("2026-01-03 09:00:00")?)?;
    assert_eq!(prog.count()?, 5);

    let rule =
        RRule::parse("DTSTART:20260101T090000Z\nRRULE:FREQ=WEEKLY;BYDAY=MO,FR;UNTIL=20260301T090000Z")?;
    let short_date = |d: &ZonedDateTime| format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day());
    let opts = HumanReadableOptions::new()
        .locale("en")
        .date_formatter(&short_date);
    assert_eq!(
        rule.human_readable(&opts)?,
        "weekly on Monday and Friday, starting from 2026-01-01, until 2026-03-01"
    );

    let mut catalog = LocaleCatalog::new();
    let mut fr_be = LocaleOverride::default();
    fr_be.strings.insert(
        "yearly".to_owned(),
        TemplateValue::Static("chaque année".to_owned()),
    );
    catalog.insert("fr_BE", fr_be)?;
    let yearly = RRule::parse("DTSTART:20260101T090000Z\nRRULE:FREQ=YEARLY;COUNT=3")?;
    let be_text = yearly.human_readable(
        &HumanReadableOptions::new()
            .locale("fr_BE")
            .include_start(false)
            .custom_catalog(&catalog),
    )?;
    assert_eq!(be_text, "chaque année, 3 fois");
    Ok(())
}

#[tokio::test]
async fn docs_cookbook_recipes() -> Result<(), RRuleError> {
    // Recipe 1: Laravel validation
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
    let data = Map::from_iter([("recurrence".to_owned(), json!("FREQ=WEEKLY;COUNT=4"))]);
    assert!(rules.validate(&data).await.is_ok());

    // Recipe 2: Monthly DST window
    let rule = RRule::parse_with_limits(
        "DTSTART;TZID=America/New_York:20260301T090000\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR",
        None,
        Limits::strict(),
    )?;
    let ny = parse_timezone("America/New_York")?;
    let begin = parse_date_with_timezone("2026-03-01 00:00:00", Some(&ny))?;
    let end = parse_date_with_timezone("2026-03-31 23:59:59", Some(&ny))?;
    let window = rule.get_occurrences_between(Some(&begin), Some(&end), Some(100))?;
    assert_eq!(window.len(), 13);
    assert!(window.iter().all(|dt| dt.hour() == 9));

    // Recipe 3: Holiday exclusions
    let paris = parse_timezone("Europe/Paris")?;
    let mut rset = RSet::new();
    rset.add_rrule_str(
        "DTSTART;TZID=Europe/Paris:20260101T093000\nRRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR;COUNT=10",
    )?;
    rset.add_date(parse_date_with_timezone("2026-01-10 10:00:00", Some(&paris))?)?;
    rset.add_exdate(parse_date_with_timezone("2026-01-01 09:30:00", Some(&paris))?)?;
    assert_eq!(rset.get_occurrences(None)?.len(), 10);

    // Recipe 4: Service summary
    let service = RRuleService::new(
        RRuleConfig::new()
            .with_limits(Limits::strict())
            .with_default_locale("en")
            .with_fallback_locale(Some("en")),
    );
    let parsed = service.parse("DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=2")?;
    let summary = service.human_readable(&parsed, Some("de"))?;
    assert!(summary.contains("Täglich"), "got: {summary}");
    Ok(())
}
