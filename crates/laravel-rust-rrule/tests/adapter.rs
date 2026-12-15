//! Integration tests for the Laravel for Rust adapter: service provider, config, service,
//! and validation rules.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use laravel::{
    Application,
    config::Env,
    validation::{Rule, Rules, ValidationError},
};
use laravel_rust_rrule::{
    DEFAULT_RRULE_VALIDATION_MESSAGE, DEFAULT_RSET_VALIDATION_MESSAGE, Limits, RRuleConfig, RRuleService,
    RRuleServiceProvider, ValidRRule, ValidRSet,
};
use serde_json::{Map, Value, json};

fn app_with(provider: Option<RRuleServiceProvider>) -> Application {
    Application::configure()
        .replace_env(Env::default())
        .with_providers(|providers| {
            if let Some(p) = provider {
                providers.add(p);
            }
        })
        .create()
}

fn input_map(field: &str, value: Value) -> Map<String, Value> {
    Map::from_iter([(field.to_owned(), value)])
}

fn field_errors(result: Result<(), ValidationError>, field: &str) -> Vec<String> {
    let Err(ValidationError::Invalid(errors)) = result else {
        panic!("expected validation error, got {result:?}");
    };
    errors.errors()[field].clone()
}

#[tokio::test]
async fn valid_rrule_accepts_valid_and_rejects_invalid() {
    let rules = Rules::new().field("recurrence", [Rule::required(), ValidRRule::new().into()]);

    assert!(
        rules
            .validate(&input_map(
                "recurrence",
                json!("DTSTART:20260101T090000Z\nRRULE:FREQ=WEEKLY;BYDAY=MO,FR;COUNT=5"),
            ))
            .await
            .is_ok()
    );

    let errs = field_errors(
        rules
            .validate(&input_map("recurrence", json!("FREQ=INVALID;COUNT=0")))
            .await,
        "recurrence",
    );
    assert_eq!(
        errs[0],
        DEFAULT_RRULE_VALIDATION_MESSAGE.replace(":attribute", "recurrence")
    );

    assert!(rules.validate(&input_map("recurrence", json!(42))).await.is_err());
}

#[tokio::test]
async fn valid_rrule_require_finite_rejects_infinite() {
    let rules = Rules::new().field(
        "recurrence",
        [
            Rule::required(),
            ValidRRule::new()
                .require_finite(true)
                .with_message("The :attribute must have COUNT or UNTIL.")
                .into(),
        ],
    );

    let errs = field_errors(
        rules
            .validate(&input_map("recurrence", json!("FREQ=DAILY")))
            .await,
        "recurrence",
    );
    assert_eq!(errs[0], "The recurrence must have COUNT or UNTIL.");

    assert!(
        rules
            .validate(&input_map("recurrence", json!("FREQ=DAILY;COUNT=10")))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn valid_rset_validates_blocks_and_limits() {
    let rules = Rules::new().field(
        "schedule",
        [
            Rule::required(),
            ValidRSet::new()
                .with_limits(Limits::strict().with_max_rules_per_set(1))
                .require_finite(true)
                .into(),
        ],
    );

    assert!(
        rules
            .validate(&input_map(
                "schedule",
                json!("DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=3\nEXDATE:20260102T090000Z"),
            ))
            .await
            .is_ok()
    );

    let errs = field_errors(
        rules
            .validate(&input_map(
                "schedule",
                json!("DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=3\nRRULE:FREQ=WEEKLY;COUNT=2"),
            ))
            .await,
        "schedule",
    );
    assert_eq!(
        errs[0],
        DEFAULT_RSET_VALIDATION_MESSAGE.replace(":attribute", "schedule")
    );

    assert!(
        rules
            .validate(&input_map(
                "schedule",
                json!("DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY"),
            ))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn service_provider_boots_and_validation_uses_app_limits() {
    let config = RRuleConfig::new()
        .with_limits(Limits::strict().with_max_input_bytes(64))
        .with_default_locale("fr");
    let app = app_with(Some(RRuleServiceProvider::with_config(config)));
    app.boot().await.expect("app boots");

    app.scope(async || {
        let service = laravel::resolve::<RRuleService>()
            .await
            .expect("service resolves");
        assert_eq!(service.config().default_locale(), "fr");
        assert!(service.is_valid_rrule("FREQ=DAILY;COUNT=3"));
        assert!(!service.is_valid_rrule("FREQ=NOPE"));
        assert!(service.is_valid_rset("DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=2"));

        let rule = service
            .parse("DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=3")
            .unwrap();
        let desc = service.human_readable(&rule, None).unwrap();
        assert!(desc.contains("tous les jours"));

        // Validation rule inherits the 48-byte limit from RRuleService in container context.
        let rules = Rules::new().field("recurrence", [Rule::from(ValidRRule::new())]);
        assert!(
            rules
                .validate(&input_map("recurrence", json!("FREQ=DAILY;COUNT=3")))
                .await
                .is_ok()
        );
        let too_long = format!("FREQ=MONTHLY;BYMONTHDAY={}", "1,".repeat(30));
        assert!(
            rules
                .validate(&input_map("recurrence", json!(too_long)))
                .await
                .is_err()
        );
    })
    .await;
}

#[tokio::test]
async fn service_provider_rejects_invalid_locale_at_boot() {
    let bad_config = RRuleConfig::new()
        .with_default_locale("xx")
        .with_fallback_locale(None::<&str>);
    let err = app_with(Some(RRuleServiceProvider::with_config(bad_config)))
        .boot()
        .await
        .unwrap_err();
    assert_eq!(err.status().as_u16(), 500);

    // Invalid fallback locale must also fail boot even when default_locale ("en") resolves.
    let bad_fallback = RRuleConfig::new()
        .with_default_locale("en")
        .with_fallback_locale(Some("xx"));
    let err = app_with(Some(RRuleServiceProvider::with_config(bad_fallback)))
        .boot()
        .await
        .unwrap_err();
    assert_eq!(err.status().as_u16(), 500);
}

#[tokio::test]
async fn validators_reject_malformed_utf8_and_deferred_dtstart_cleanly() {
    let rrule_rules = Rules::new().field("recurrence", [Rule::required(), ValidRRule::new().into()]);
    for bad in [
        "DTSTART;TZID=+€00:20260101T090000\nRRULE:FREQ=DAILY;COUNT=1",
        "DTSTART:2026-01-é\nRRULE:FREQ=DAILY;COUNT=1",
        "FREQ=DAILY;COUNT=2;COUNT=3",
    ] {
        assert!(
            rrule_rules
                .validate(&input_map("recurrence", json!(bad)))
                .await
                .is_err(),
            "expected ValidRRule rejection for {bad:?}"
        );
    }

    let rset_rules = Rules::new().field("schedule", [Rule::required(), ValidRSet::new().into()]);
    for bad in [
        "DTSTART:not-a-date",
        "RDATE:2026-01-é",
        "EXDATE:2026-01-01T12:00:é",
    ] {
        assert!(
            rset_rules
                .validate(&input_map("schedule", json!(bad)))
                .await
                .is_err(),
            "expected ValidRSet rejection for {bad:?}"
        );
    }
}
