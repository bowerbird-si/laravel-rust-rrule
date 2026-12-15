//! Application configuration for [`crate::RRuleService`] and [`crate::RRuleServiceProvider`].

use laravel_rust_rrule_core::{
    Frequency, HumanReadableOptions, Limits, LocaleCatalog, RRule, RRuleError, RRuleParts,
};

/// Configuration shared across [`crate::RRuleService`] and validation rules in a Laravel for Rust
/// application.
///
/// ```
/// use laravel_rust_rrule::{Limits, RRuleConfig};
///
/// let config = RRuleConfig::new()
///     .with_limits(Limits::strict())
///     .with_default_locale("fr");
/// assert_eq!(config.default_locale(), "fr");
/// ```
#[derive(Debug, Clone)]
pub struct RRuleConfig {
    limits: Limits,
    default_locale: String,
    fallback_locale: Option<String>,
    custom_catalog: LocaleCatalog,
}

impl Default for RRuleConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl RRuleConfig {
    /// Creates a configuration with [`Limits::default`], `"en"` default locale, and `"en"` fallback.
    #[must_use]
    pub fn new() -> Self {
        Self {
            limits: Limits::default(),
            default_locale: "en".to_owned(),
            fallback_locale: Some("en".to_owned()),
            custom_catalog: LocaleCatalog::new(),
        }
    }

    /// Sets the [`Limits`] applied when parsing and expanding recurrence rules and sets.
    #[must_use]
    pub const fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// Sets the default locale used by [`crate::RRuleService::human_readable`].
    #[must_use]
    pub fn with_default_locale(mut self, locale: impl Into<String>) -> Self {
        self.default_locale = locale.into();
        self
    }

    /// Sets the fallback locale (`None` disables fallback).
    #[must_use]
    pub fn with_fallback_locale(mut self, fallback: Option<impl Into<String>>) -> Self {
        self.fallback_locale = fallback.map(Into::into);
        self
    }

    /// Sets an in-memory custom [`LocaleCatalog`] overlay.
    #[must_use]
    pub fn with_custom_catalog(mut self, catalog: LocaleCatalog) -> Self {
        self.custom_catalog = catalog;
        self
    }

    /// Returns the configured [`Limits`].
    #[must_use]
    pub const fn limits(&self) -> Limits {
        self.limits
    }

    /// Returns the configured default locale.
    #[must_use]
    pub fn default_locale(&self) -> &str {
        &self.default_locale
    }

    /// Returns the configured fallback locale.
    #[must_use]
    pub fn fallback_locale(&self) -> Option<&str> {
        self.fallback_locale.as_deref()
    }

    /// Returns the configured custom [`LocaleCatalog`].
    #[must_use]
    pub const fn custom_catalog(&self) -> &LocaleCatalog {
        &self.custom_catalog
    }

    /// Validates that the configured default and fallback locales resolve cleanly.
    pub fn validate(&self) -> Result<(), RRuleError> {
        let probe = RRule::from_parts_with_limits(RRuleParts::new(Frequency::Daily), self.limits)?;
        let opts = HumanReadableOptions::new()
            .locale(self.default_locale.as_str())
            .fallback(self.fallback_locale.as_deref())
            .custom_catalog(&self.custom_catalog)
            .include_start(false)
            .include_until(false);
        let _ = probe.human_readable(&opts)?;
        if let Some(fb) = self.fallback_locale.as_deref() {
            let fb_opts = HumanReadableOptions::new()
                .locale(fb)
                .fallback(None::<&str>)
                .custom_catalog(&self.custom_catalog)
                .include_start(false)
                .include_until(false);
            let _ = probe.human_readable(&fb_opts)?;
        }
        Ok(())
    }
}
