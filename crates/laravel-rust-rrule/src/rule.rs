//! Laravel validation rules for RFC 5545 `RRULE` and `RSET` form inputs.

use laravel::{
    context::Context,
    validation::{Field, Rule, RuleError, ValidationRule},
};
use laravel_rust_rrule_core::{Limits, RRule, RSet};

use crate::RRuleService;

/// Default validation failure message for [`ValidRRule`].
pub const DEFAULT_RRULE_VALIDATION_MESSAGE: &str = "The :attribute must be a valid recurrence rule.";

/// Default validation failure message for [`ValidRSet`].
pub const DEFAULT_RSET_VALIDATION_MESSAGE: &str = "The :attribute must be a valid recurrence set.";

/// Laravel validation rule verifying that a string field is a valid RFC 5545 `RRULE` under
/// bounded [`Limits`].
///
/// Uses the application's [`RRuleService`] limits when registered in the active container context,
/// falling back to [`Limits::strict`] otherwise. Pair with `Rule::required()` for mandatory fields.
///
/// ```
/// use laravel::validation::{Rule, Rules};
/// use laravel_rust_rrule::ValidRRule;
///
/// let rules = Rules::new().field(
///     "recurrence",
///     [Rule::required(), ValidRRule::new().require_finite(true).into()],
/// );
/// # let _ = rules;
/// ```
#[derive(Debug, Clone, Default)]
pub struct ValidRRule {
    limits: Option<Limits>,
    require_finite: bool,
    message: Option<String>,
}

impl ValidRRule {
    /// Creates a validation rule with default settings.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Overrides the [`Limits`] enforced during parsing.
    #[must_use]
    pub const fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = Some(limits);
        self
    }

    /// When `true`, rejects infinite recurrence rules (rules with neither `COUNT` nor `UNTIL`).
    #[must_use]
    pub const fn require_finite(mut self, value: bool) -> Self {
        self.require_finite = value;
        self
    }

    /// Sets a custom error message template and keeps the builder.
    #[must_use]
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// Sets a custom error message template and converts into a Laravel [`Rule`].
    #[must_use]
    pub fn message(self, message: impl Into<String>) -> Rule {
        Rule::from(self).message(message)
    }

    async fn resolve_limits(&self) -> Limits {
        if let Some(limits) = self.limits {
            return limits;
        }
        if Context::current().is_some()
            && let Ok(service) = laravel::resolve::<RRuleService>().await
        {
            return service.config().limits();
        }
        Limits::strict()
    }

    async fn accepts(&self, input: &str) -> bool {
        let limits = self.resolve_limits().await;
        match RRule::parse_with_limits(input, None, limits) {
            Ok(rule) => !self.require_finite || rule.is_finite(),
            Err(_) => false,
        }
    }
}

impl ValidationRule for ValidRRule {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let Some(value) = field.value.filter(|v| !v.is_null()) else {
            return Ok(());
        };
        if let Some(text) = value.as_str()
            && (text.is_empty() || self.accepts(text).await)
        {
            return Ok(());
        }
        Err(field.reject(
            self.message
                .as_deref()
                .unwrap_or(DEFAULT_RRULE_VALIDATION_MESSAGE),
        ))
    }
}

impl From<ValidRRule> for Rule {
    fn from(rule: ValidRRule) -> Self {
        Self::custom(rule)
    }
}

/// Laravel validation rule verifying that a string field is a valid RFC 5545 recurrence set
/// (`RRULE`, `RDATE`, `EXRULE`, `EXDATE`) under bounded [`Limits`].
///
/// ```
/// use laravel::validation::{Rule, Rules};
/// use laravel_rust_rrule::ValidRSet;
///
/// let rules = Rules::new().field("schedule", [Rule::required(), ValidRSet::new().into()]);
/// # let _ = rules;
/// ```
#[derive(Debug, Clone, Default)]
pub struct ValidRSet {
    limits: Option<Limits>,
    require_finite: bool,
    message: Option<String>,
}

impl ValidRSet {
    /// Creates a validation rule with default settings.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Overrides the [`Limits`] enforced during parsing.
    #[must_use]
    pub const fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = Some(limits);
        self
    }

    /// When `true`, rejects infinite recurrence sets.
    #[must_use]
    pub const fn require_finite(mut self, value: bool) -> Self {
        self.require_finite = value;
        self
    }

    /// Sets a custom error message template and keeps the builder.
    #[must_use]
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// Sets a custom error message template and converts into a Laravel [`Rule`].
    #[must_use]
    pub fn message(self, message: impl Into<String>) -> Rule {
        Rule::from(self).message(message)
    }

    async fn resolve_limits(&self) -> Limits {
        if let Some(limits) = self.limits {
            return limits;
        }
        if Context::current().is_some()
            && let Ok(service) = laravel::resolve::<RRuleService>().await
        {
            return service.config().limits();
        }
        Limits::strict()
    }

    async fn accepts(&self, input: &str) -> bool {
        let limits = self.resolve_limits().await;
        if input.len() > limits.max_input_bytes() || input.trim().is_empty() {
            return false;
        }
        match RSet::parse_with_limits(input, None, limits) {
            Ok(rset) => !self.require_finite || rset.is_finite(),
            Err(_) => false,
        }
    }
}

impl ValidationRule for ValidRSet {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let Some(value) = field.value.filter(|v| !v.is_null()) else {
            return Ok(());
        };
        if let Some(text) = value.as_str()
            && (text.is_empty() || self.accepts(text).await)
        {
            return Ok(());
        }
        Err(field.reject(self.message.as_deref().unwrap_or(DEFAULT_RSET_VALIDATION_MESSAGE)))
    }
}

impl From<ValidRSet> for Rule {
    fn from(rule: ValidRSet) -> Self {
        Self::custom(rule)
    }
}
