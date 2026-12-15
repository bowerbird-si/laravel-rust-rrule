//! Rust port of rlanvin/php-rrule: RFC 5545 recurrence rules, recurrence sets, and human-readable formatting.
//!
//! Upstream: <https://github.com/rlanvin/php-rrule>
//!
//! ```
//! assert_eq!(laravel_rust_rrule::version(), env!("CARGO_PKG_VERSION"));
//! ```
#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// The version of this crate.
///
/// ```
/// assert!(!laravel_rust_rrule::version().is_empty());
/// ```
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_set() {
        assert_eq!(super::version(), env!("CARGO_PKG_VERSION"));
    }
}
