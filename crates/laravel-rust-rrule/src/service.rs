//! Application-scoped recurrence rule service registered by [`crate::RRuleServiceProvider`].

use laravel_rust_rrule_core::{
    HumanReadableOptions, ParsedRecurrence, RRule, RRuleError, RRuleParts, RSet, ZonedDateTime,
    create_from_rfc_string_with_limits,
};

use crate::RRuleConfig;

/// Application service wrapping `laravel-rust-rrule-core` with shared [`RRuleConfig`] limits and
/// locale defaults.
#[derive(Debug, Clone)]
pub struct RRuleService {
    config: RRuleConfig,
}

impl Default for RRuleService {
    fn default() -> Self {
        Self::new(RRuleConfig::default())
    }
}

impl RRuleService {
    /// Creates a new service from [`RRuleConfig`].
    #[must_use]
    pub const fn new(config: RRuleConfig) -> Self {
        Self { config }
    }

    /// Returns the active [`RRuleConfig`].
    #[must_use]
    pub const fn config(&self) -> &RRuleConfig {
        &self.config
    }

    /// Parses an RFC 5545 `RRULE` string under the configured [`crate::Limits`].
    pub fn parse(&self, input: &str) -> Result<RRule, RRuleError> {
        RRule::parse_with_limits(input, None, self.config.limits())
    }

    /// Parses an RFC 5545 `RRULE` string with a default `DTSTART` under the configured limits.
    pub fn parse_with_dtstart(&self, input: &str, dtstart: &ZonedDateTime) -> Result<RRule, RRuleError> {
        RRule::parse_with_limits(input, Some(dtstart), self.config.limits())
    }

    /// Builds an [`RRule`] from [`RRuleParts`] under the configured limits.
    pub fn from_parts(&self, parts: RRuleParts) -> Result<RRule, RRuleError> {
        RRule::from_parts_with_limits(parts, self.config.limits())
    }

    /// Parses a multi-line RFC 5545 `RSET` block under the configured limits.
    pub fn parse_rset(&self, input: &str) -> Result<RSet, RRuleError> {
        RSet::parse_with_limits(input, None, self.config.limits())
    }

    /// Parses a multi-line RFC 5545 `RSET` block with a default `DTSTART`.
    pub fn parse_rset_with_dtstart(&self, input: &str, dtstart: &ZonedDateTime) -> Result<RSet, RRuleError> {
        RSet::parse_with_limits(input, Some(dtstart), self.config.limits())
    }

    /// Parses an RFC 5545 string into either [`ParsedRecurrence::RRule`] or
    /// [`ParsedRecurrence::RSet`] under the configured limits.
    pub fn create_from_rfc_string(
        &self,
        input: &str,
        force_rset: bool,
    ) -> Result<ParsedRecurrence, RRuleError> {
        create_from_rfc_string_with_limits(input, force_rset, self.config.limits())
    }

    /// Returns `true` if `input` parses as a valid `RRULE` under the configured limits.
    #[must_use]
    pub fn is_valid_rrule(&self, input: &str) -> bool {
        self.parse(input).is_ok()
    }

    /// Returns `true` if `input` parses as a valid `RSET` under the configured limits.
    #[must_use]
    pub fn is_valid_rset(&self, input: &str) -> bool {
        input.len() <= self.config.limits().max_input_bytes()
            && !input.trim().is_empty()
            && self.parse_rset(input).is_ok()
    }

    /// Formats `rule` using the configured default locale (or an explicit override), fallback
    /// locale, and custom [`crate::LocaleCatalog`].
    pub fn human_readable(&self, rule: &RRule, locale: Option<&str>) -> Result<String, RRuleError> {
        let opts = HumanReadableOptions::new()
            .locale(locale.unwrap_or_else(|| self.config.default_locale()))
            .fallback(self.config.fallback_locale())
            .custom_catalog(self.config.custom_catalog());
        rule.human_readable(&opts)
    }
}
