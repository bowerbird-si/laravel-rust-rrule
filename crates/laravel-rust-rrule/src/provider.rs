//! Laravel service provider registering [`crate::RRuleService`].

use laravel::{
    container::{Container, Registrar},
    foundation::ServiceProvider,
};

use crate::{RRuleConfig, RRuleService};

/// Registers one shared [`RRuleService`] singleton on a Laravel for Rust application.
///
/// Validates [`RRuleConfig`] during boot so an invalid locale configuration stops startup early.
///
/// ```
/// use laravel::Application;
/// use laravel_rust_rrule::{Limits, RRuleConfig, RRuleServiceProvider};
///
/// let _builder = Application::configure().with_providers(|providers| {
///     providers.add(RRuleServiceProvider::with_config(
///         RRuleConfig::new().with_limits(Limits::strict()),
///     ));
/// });
/// ```
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct RRuleServiceProvider {
    config: RRuleConfig,
}

impl RRuleServiceProvider {
    /// Creates a provider using [`RRuleConfig::default`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a provider with explicit [`RRuleConfig`].
    #[must_use]
    pub const fn with_config(config: RRuleConfig) -> Self {
        Self { config }
    }
}

impl ServiceProvider for RRuleServiceProvider {
    fn register(&self, app: &mut Registrar) {
        let config = self.config.clone();
        app.singleton(move |_| {
            let config = config.clone();
            async move {
                config
                    .validate()
                    .map_err(|err| laravel::abort_with(500, err.to_string()))?;
                Ok(RRuleService::new(config))
            }
        });
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let _ = app.resolve::<RRuleService>().await?;
        Ok(())
    }
}
