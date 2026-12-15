//! Localized human-readable recurrence descriptions, corresponding to PHP's
//! `RRule::humanReadable()`.
//!
//! Ships all 18 MIT-licensed locales synced from `rlanvin/php-rrule` v3.0.0 plus safe in-memory
//! locale overrides via [`LocaleCatalog`] (never constructing filesystem paths from locale input).

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;

use jiff::ZonedDateTime;

use crate::error::RRuleError;
use crate::i18n_data::{BUILTIN_LOCALES, StaticLocale, find_builtin_locale};
use crate::parser::bounded_snippet;
use crate::rrule::RRule;

/// Returns the list of all built-in locale codes shipped by `rlanvin/php-rrule`.
#[must_use]
pub const fn builtin_locales() -> &'static [&'static str] {
    BUILTIN_LOCALES
}

/// Custom in-memory translation override for one locale, used with [`LocaleCatalog`].
///
/// Any `None` field inherits from the base language locale (for example, registering `fr_BE`
/// with only `yearly` set merges onto the built-in `fr` catalog, matching PHP's region overlay
/// behaviour without filesystem access).
#[derive(Debug, Clone, Default)]
pub struct LocaleOverride {
    /// Overrides for plural/single template maps keyed by the PHP i18n key (`"yearly"`, `"count"`, etc.).
    pub strings: BTreeMap<String, TemplateValue>,
}

/// Either a single template string or a key-to-template map with an `"else"` fallback.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TemplateValue {
    /// A single template string.
    Static(String),
    /// A lookup map with an `"else"` default.
    Map {
        /// Key-value entries (such as `"1"` -> `"one time"`).
        entries: BTreeMap<String, String>,
        /// Fallback value when the key is not found.
        else_val: String,
    },
}

/// In-memory collection of custom locale overlays (the safe Rust alternative to PHP's
/// `custom_path` option).
#[derive(Debug, Clone, Default)]
pub struct LocaleCatalog {
    locales: BTreeMap<String, LocaleOverride>,
}

impl LocaleCatalog {
    /// Creates an empty [`LocaleCatalog`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces an override for `locale_code` (for example `"fr_BE"` or `"xx"`).
    pub fn insert(
        &mut self,
        locale_code: impl Into<String>,
        overrides: LocaleOverride,
    ) -> Result<&mut Self, RRuleError> {
        let code = locale_code.into();
        validate_locale_tag(&code)?;
        self.locales.insert(code, overrides);
        Ok(self)
    }

    fn get(&self, code: &str) -> Option<&LocaleOverride> {
        self.locales.get(code)
    }
}

/// Options for [`RRule::human_readable`], corresponding to the `$opt` array of PHP's
/// `RRule::humanReadable($opt)`.
///
/// ```
/// use laravel_rust_rrule_core::{HumanReadableOptions, RRule};
///
/// let rule = RRule::parse("DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=3")?;
/// let opts = HumanReadableOptions::new().locale("en").include_start(false);
/// assert_eq!(rule.human_readable(&opts)?, "daily, 3 times");
/// # Ok::<(), laravel_rust_rrule_core::RRuleError>(())
/// ```
pub struct HumanReadableOptions<'a> {
    locale: Cow<'a, str>,
    fallback: Option<Cow<'a, str>>,
    date_formatter: Option<&'a dyn Fn(&ZonedDateTime) -> String>,
    explicit_infinite: bool,
    include_start: bool,
    start_time_only: bool,
    include_until: bool,
    custom_catalog: Option<&'a LocaleCatalog>,
}

impl fmt::Debug for HumanReadableOptions<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HumanReadableOptions")
            .field("locale", &self.locale)
            .field("fallback", &self.fallback)
            .field("has_date_formatter", &self.date_formatter.is_some())
            .field("explicit_infinite", &self.explicit_infinite)
            .field("include_start", &self.include_start)
            .field("start_time_only", &self.start_time_only)
            .field("include_until", &self.include_until)
            .field("has_custom_catalog", &self.custom_catalog.is_some())
            .finish()
    }
}

impl Default for HumanReadableOptions<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> HumanReadableOptions<'a> {
    /// Creates default options (`locale = "en"`, `fallback = Some("en")`,
    /// `explicit_infinite = true`, `include_start = true`, `start_time_only = false`,
    /// `include_until = true`).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            locale: Cow::Borrowed("en"),
            fallback: Some(Cow::Borrowed("en")),
            date_formatter: None,
            explicit_infinite: true,
            include_start: true,
            start_time_only: false,
            include_until: true,
            custom_catalog: None,
        }
    }

    /// Sets the target locale (e.g. `"en"`, `"fr"`, `"en_IE"`, `"he"`).
    #[must_use]
    pub fn locale(mut self, locale: impl Into<Cow<'a, str>>) -> Self {
        self.locale = locale.into();
        self
    }

    /// Sets the fallback locale (`None` disables fallback and errors on unknown locales).
    #[must_use]
    pub fn fallback(mut self, fallback: Option<impl Into<Cow<'a, str>>>) -> Self {
        self.fallback = fallback.map(Into::into);
        self
    }

    /// Sets a custom date formatter callback (corresponding to PHP's `date_formatter` option).
    #[must_use]
    pub fn date_formatter(mut self, formatter: &'a dyn Fn(&ZonedDateTime) -> String) -> Self {
        self.date_formatter = Some(formatter);
        self
    }

    /// Controls whether infinite rules append the localized `"forever"` suffix.
    #[must_use]
    pub const fn explicit_infinite(mut self, value: bool) -> Self {
        self.explicit_infinite = value;
        self
    }

    /// Controls whether `DTSTART` is included in the output.
    #[must_use]
    pub const fn include_start(mut self, value: bool) -> Self {
        self.include_start = value;
        self
    }

    /// Controls whether only the time of day is included for `DTSTART`.
    #[must_use]
    pub const fn start_time_only(mut self, value: bool) -> Self {
        self.start_time_only = value;
        self
    }

    /// Controls whether `UNTIL` / `COUNT` / infinite end conditions are included.
    #[must_use]
    pub const fn include_until(mut self, value: bool) -> Self {
        self.include_until = value;
        self
    }

    /// Attaches an in-memory custom [`LocaleCatalog`] overlay.
    #[must_use]
    pub const fn custom_catalog(mut self, catalog: &'a LocaleCatalog) -> Self {
        self.custom_catalog = Some(catalog);
        self
    }
}

/// Strictly validates a locale identifier before any normalization or alias resolution
/// (prevents path traversal, control-byte injection, and oversized error text).
fn validate_locale_tag(locale: &str) -> Result<(), RRuleError> {
    if locale.is_empty() || locale.len() > 64 {
        return Err(RRuleError::Locale(format!(
            "invalid locale: {:?}",
            bounded_snippet(locale)
        )));
    }
    if !locale
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
    {
        return Err(RRuleError::Locale(format!(
            "invalid locale: {:?}",
            bounded_snippet(locale)
        )));
    }
    if locale.contains("..") {
        return Err(RRuleError::Locale(format!(
            "invalid locale: {:?}",
            bounded_snippet(locale)
        )));
    }
    Ok(())
}

/// Parses a locale string into `[lang]` or `[lang, lang_REGION]`, matching PHP's
/// `RRule::i18nFilesToLoad()`.
fn locale_lookup_keys(raw_locale: &str) -> Result<Vec<String>, RRuleError> {
    validate_locale_tag(raw_locale)?;

    if raw_locale == "C" || raw_locale == "POSIX" {
        return Ok(vec!["en".to_owned()]);
    }
    if let Some(encoding) = raw_locale.strip_prefix("C.") {
        if encoding.is_empty() || encoding.contains('.') {
            return Err(RRuleError::Locale(format!(
                "invalid locale: {:?}",
                bounded_snippet(raw_locale)
            )));
        }
        return Ok(vec!["en".to_owned()]);
    }

    // Strip optional encoding suffix like ".UTF-8" (reject empty or multi-dot encodings).
    let base = if let Some((head, enc)) = raw_locale.split_once('.') {
        if enc.is_empty() || enc.contains('.') {
            return Err(RRuleError::Locale(format!(
                "invalid locale: {:?}",
                bounded_snippet(raw_locale)
            )));
        }
        head
    } else {
        raw_locale
    };

    let segments: Vec<&str> = base.split(['_', '-']).collect();
    let Some(&lang_raw) = segments.first() else {
        return Err(RRuleError::Locale(format!(
            "invalid locale: {:?}",
            bounded_snippet(raw_locale)
        )));
    };
    if !(2..=3).contains(&lang_raw.len()) || !lang_raw.bytes().all(|b| b.is_ascii_alphabetic()) {
        return Err(RRuleError::Locale(format!(
            "invalid locale: {:?}",
            bounded_snippet(raw_locale)
        )));
    }
    let lang = lang_raw.to_ascii_lowercase();
    let mut keys = vec![lang.clone()];

    // Detect optional region subtag (2 ASCII letters after optional 4-letter script subtag).
    let mut region: Option<String> = None;
    for seg in segments.iter().skip(1) {
        if seg.len() == 2 && seg.bytes().all(|b| b.is_ascii_alphabetic()) {
            region = Some(seg.to_ascii_uppercase());
            break;
        }
    }
    if let Some(reg) = region {
        keys.push(format!("{lang}_{reg}"));
    }
    Ok(keys)
}

struct ResolvedLocale<'a> {
    builtin: Option<&'static StaticLocale>,
    overlays: Vec<&'a LocaleOverride>,
}

impl ResolvedLocale<'_> {
    fn select_template(&self, key: &str, selector: &str) -> String {
        for overlay in self.overlays.iter().rev() {
            if let Some(val) = overlay.strings.get(key) {
                return match val {
                    TemplateValue::Static(s) => s.clone(),
                    TemplateValue::Map { entries, else_val } => {
                        entries.get(selector).cloned().unwrap_or_else(|| else_val.clone())
                    }
                };
            }
        }
        let Some(b) = self.builtin else {
            return String::new();
        };
        let s = match key {
            "yearly" => b.yearly.select(selector),
            "monthly" => b.monthly.select(selector),
            "weekly" => b.weekly.select(selector),
            "daily" => b.daily.select(selector),
            "hourly" => b.hourly.select(selector),
            "minutely" => b.minutely.select(selector),
            "secondly" => b.secondly.select(selector),
            "dtstart" => b.dtstart,
            "timeofday" => b.timeofday.unwrap_or(""),
            "startingtimeofday" => b.startingtimeofday.unwrap_or(""),
            "infinite" => b.infinite,
            "until" => b.until,
            "count" => b.count.select(selector),
            "and" => b.and,
            "x_of_the_y" => b.x_of_the_y.select(selector),
            "bymonth" => b.bymonth.select(selector),
            "byweekday" => b.byweekday.select(selector),
            "nth_weekday" => b.nth_weekday.select(selector),
            "-nth_weekday" => b.neg_nth_weekday.select(selector),
            "byweekno" => b.byweekno.select(selector),
            "nth_weekno" => b.nth_weekno,
            "bymonthday" => b.bymonthday.select(selector),
            "nth_monthday" => b.nth_monthday.select(selector),
            "-nth_monthday" => b.neg_nth_monthday.select(selector),
            "byyearday" => b.byyearday.select(selector),
            "nth_yearday" => b.nth_yearday.select(selector),
            "-nth_yearday" => b.neg_nth_yearday.select(selector),
            "byhour" => b.byhour.select(selector),
            "nth_hour" => b.nth_hour,
            "byminute" => b.byminute.select(selector),
            "nth_minute" => b.nth_minute,
            "bysecond" => b.bysecond.select(selector),
            "nth_second" => b.nth_second,
            "bysetpos" => b.bysetpos.select(selector),
            "nth_setpos" => b.nth_setpos.select(selector),
            "-nth_setpos" => b.neg_nth_setpos.select(selector),
            _ => "",
        };
        s.to_owned()
    }

    fn month_name(&self, month: u8) -> String {
        let idx = usize::from(month).saturating_sub(1);
        self.builtin
            .and_then(|b| b.months.get(idx))
            .copied()
            .unwrap_or("")
            .to_owned()
    }

    fn weekday_name(&self, weekday: u8, shortened: bool) -> String {
        let idx = usize::from(weekday).saturating_sub(1);
        let Some(b) = self.builtin else {
            return String::new();
        };
        if shortened && let Some(short) = &b.weekdays_shortened_for_list {
            return short.get(idx).copied().unwrap_or("").to_owned();
        }
        b.weekdays.get(idx).copied().unwrap_or("").to_owned()
    }

    fn shorten_weekdays_in_list(&self) -> bool {
        self.builtin.is_some_and(|b| b.shorten_weekdays_in_list)
    }

    fn shorten_weekdays_days(&self) -> &str {
        self.builtin.map_or("", |b| b.shorten_weekdays_days)
    }
}

fn load_locale<'a>(
    locale: &str,
    fallback: Option<&str>,
    custom: Option<&'a LocaleCatalog>,
) -> Result<ResolvedLocale<'a>, RRuleError> {
    let keys = locale_lookup_keys(locale)?;
    let mut builtin: Option<&'static StaticLocale> = None;
    let mut overlays: Vec<&'a LocaleOverride> = Vec::new();

    for key in &keys {
        if let Some(b) = find_builtin_locale(key) {
            builtin = Some(b);
        }
        if let Some(cat) = custom
            && let Some(ov) = cat.get(key)
        {
            overlays.push(ov);
        }
    }

    if builtin.is_none() && overlays.is_empty() {
        if let Some(fb) = fallback {
            return load_locale(fb, None, custom);
        }
        return Err(RRuleError::Locale(format!(
            "failed to load translations for locale {:?}",
            bounded_snippet(locale)
        )));
    }

    Ok(ResolvedLocale { builtin, overlays })
}

fn i18n_list(items: &[String], and: &str) -> String {
    match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        len => {
            let head = items[..len - 1].join(", ");
            format!("{head} {and}{}", items[len - 1])
        }
    }
}

fn default_date_format(dt: &ZonedDateTime, start_time_only: bool) -> String {
    if start_time_only {
        format!("{:02}:{:02}:{:02}", dt.hour(), dt.minute(), dt.second())
    } else {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            dt.year(),
            dt.month(),
            dt.day(),
            dt.hour(),
            dt.minute(),
            dt.second()
        )
    }
}

pub(crate) fn format_human_readable(
    rule: &RRule,
    options: &HumanReadableOptions<'_>,
) -> Result<String, RRuleError> {
    let locale = load_locale(
        &options.locale,
        options.fallback.as_deref(),
        options.custom_catalog,
    )?;

    let format_dt = |dt: &ZonedDateTime| -> String {
        if let Some(f) = options.date_formatter {
            f(dt)
        } else {
            default_date_format(dt, options.start_time_only)
        }
    };

    let and = locale.select_template("and", "");
    let orig = rule.get_rule();

    // 1. freq
    let mut freq_str = rule.freq().as_i18n_key();
    let interval_str = rule.interval().to_string();
    let part_freq = locale
        .select_template(freq_str, &interval_str)
        .replace("%{interval}", &interval_str);

    // 2. bymonth (switches yearly x_of_the_y to monthly, matching RRule.php line 2228)
    let part_bymonth = if orig.by_month.as_ref().is_some_and(|v| !v.is_empty()) {
        let months: Vec<String> = rule.bymonth().iter().map(|&m| locale.month_name(m)).collect();
        let tpl = locale.select_template("bymonth", &months.len().to_string());
        if freq_str == "yearly" {
            freq_str = "monthly";
        }
        tpl.replace("%{months}", &i18n_list(&months, &and))
    } else {
        String::new()
    };

    // 3. byweekno
    let part_byweekno = if orig.by_week_no.as_ref().is_some_and(|v| !v.is_empty()) {
        let nth_tpl = locale.select_template("nth_weekno", "");
        let weeks: Vec<String> = rule
            .byweekno()
            .iter()
            .map(|&w| nth_tpl.replace("%{n}", &w.to_string()))
            .collect();
        let tpl = locale.select_template("byweekno", &weeks.len().to_string());
        tpl.replace("%{weeks}", &i18n_list(&weeks, &and))
    } else {
        String::new()
    };

    // 4. byyearday
    let part_byyearday = if orig.by_year_day.as_ref().is_some_and(|v| !v.is_empty()) {
        let days: Vec<String> = rule
            .byyearday()
            .iter()
            .map(|&v| {
                let key = if v > 0 { "nth_yearday" } else { "-nth_yearday" };
                locale
                    .select_template(key, &v.to_string())
                    .replace("%{n}", &v.unsigned_abs().to_string())
            })
            .collect();
        let inner = locale
            .select_template("byyearday", &days.len().to_string())
            .replace("%{yeardays}", &i18n_list(&days, &and));
        locale
            .select_template("x_of_the_y", "yearly")
            .replace("%{x}", &inner)
    } else {
        String::new()
    };

    // 5. bymonthday
    let part_bymonthday = if orig.by_month_day.as_ref().is_some_and(|v| !v.is_empty()) {
        let mut chunks: Vec<String> = Vec::new();
        if !rule.bymonthday_pos().is_empty() {
            let days: Vec<String> = rule
                .bymonthday_pos()
                .iter()
                .map(|&v| {
                    let s = v.to_string();
                    locale.select_template("nth_monthday", &s).replace("%{n}", &s)
                })
                .collect();
            let inner = locale
                .select_template("bymonthday", &days.len().to_string())
                .replace("%{monthdays}", &i18n_list(&days, &and));
            chunks.push(
                locale
                    .select_template("x_of_the_y", "monthly")
                    .replace("%{x}", &inner),
            );
        }
        if !rule.bymonthday_neg().is_empty() {
            let days: Vec<String> = rule
                .bymonthday_neg()
                .iter()
                .map(|&v| {
                    locale
                        .select_template("-nth_monthday", &v.to_string())
                        .replace("%{n}", &v.unsigned_abs().to_string())
                })
                .collect();
            let inner = locale
                .select_template("bymonthday", &days.len().to_string())
                .replace("%{monthdays}", &i18n_list(&days, &and));
            chunks.push(
                locale
                    .select_template("x_of_the_y", "monthly")
                    .replace("%{x}", &inner),
            );
        }
        let sep = format!(" {and}");
        chunks.join(&sep).replace("  ", " ")
    } else {
        String::new()
    };

    // 6. byweekday
    let part_byweekday = if orig.by_day.as_ref().is_some_and(|v| !v.is_empty()) {
        let mut chunks: Vec<String> = Vec::new();
        if !rule.byweekday_plain().is_empty() {
            let use_short = locale.shorten_weekdays_in_list() && rule.byweekday_plain().len() > 1;
            let prefix = if use_short {
                locale.shorten_weekdays_days()
            } else {
                ""
            };
            let names: Vec<String> = rule
                .byweekday_plain()
                .iter()
                .map(|&d| locale.weekday_name(d, use_short))
                .collect();
            let list = format!("{prefix}{}", i18n_list(&names, &and));
            chunks.push(
                locale
                    .select_template("byweekday", &names.len().to_string())
                    .replace("%{weekdays}", &list),
            );
        }
        if !rule.byweekday_nth().is_empty() {
            let names: Vec<String> = rule
                .byweekday_nth()
                .iter()
                .map(|&(d, n)| {
                    let key = if n > 0 { "nth_weekday" } else { "-nth_weekday" };
                    locale
                        .select_template(key, &n.to_string())
                        .replace("%{weekday}", &locale.weekday_name(d, false))
                        .replace("%{n}", &n.unsigned_abs().to_string())
                })
                .collect();
            let inner = locale
                .select_template("byweekday", &names.len().to_string())
                .replace("%{weekdays}", &i18n_list(&names, &and));
            chunks.push(
                locale
                    .select_template("x_of_the_y", freq_str)
                    .replace("%{x}", &inner),
            );
        }
        let sep = format!(" {and}");
        chunks.join(&sep)
    } else {
        String::new()
    };

    // 7. byhour
    let part_byhour = if orig.by_hour.as_ref().is_some_and(|v| !v.is_empty()) {
        let nth_tpl = locale.select_template("nth_hour", "");
        let hours: Vec<String> = rule
            .byhour_sorted()
            .iter()
            .map(|&h| nth_tpl.replace("%{n}", &h.to_string()))
            .collect();
        locale
            .select_template("byhour", &hours.len().to_string())
            .replace("%{hours}", &i18n_list(&hours, &and))
    } else {
        String::new()
    };

    // 8. byminute
    let part_byminute = if orig.by_minute.as_ref().is_some_and(|v| !v.is_empty()) {
        let nth_tpl = locale.select_template("nth_minute", "");
        let mins: Vec<String> = rule
            .byminute_sorted()
            .iter()
            .map(|&m| nth_tpl.replace("%{n}", &m.to_string()))
            .collect();
        locale
            .select_template("byminute", &mins.len().to_string())
            .replace("%{minutes}", &i18n_list(&mins, &and))
    } else {
        String::new()
    };

    // 9. bysecond
    let part_bysecond = if orig.by_second.as_ref().is_some_and(|v| !v.is_empty()) {
        let nth_tpl = locale.select_template("nth_second", "");
        let secs: Vec<String> = rule
            .bysecond_sorted()
            .iter()
            .map(|&s| nth_tpl.replace("%{n}", &s.to_string()))
            .collect();
        locale
            .select_template("bysecond", &secs.len().to_string())
            .replace("%{seconds}", &i18n_list(&secs, &and))
    } else {
        String::new()
    };

    // 10. bysetpos
    let part_bysetpos = if !rule.bysetpos().is_empty() {
        let positions: Vec<String> = rule
            .bysetpos()
            .iter()
            .map(|&v| {
                let key = if v > 0 { "nth_setpos" } else { "-nth_setpos" };
                locale
                    .select_template(key, &v.to_string())
                    .replace("%{n}", &v.unsigned_abs().to_string())
            })
            .collect();
        locale
            .select_template("bysetpos", &positions.len().to_string())
            .replace("%{setpos}", &i18n_list(&positions, &and))
    } else {
        String::new()
    };

    // 11. start
    let part_start = if options.include_start {
        let key = if options.start_time_only {
            if rule.freq() >= crate::Frequency::Hourly {
                "startingtimeofday"
            } else {
                "timeofday"
            }
        } else {
            "dtstart"
        };
        let tpl = locale.select_template(key, "");
        if tpl.is_empty() {
            String::new()
        } else {
            tpl.replace("%{date}", &format_dt(rule.dtstart()))
        }
    } else {
        String::new()
    };

    // 12. end
    let part_end = if options.include_until {
        if let Some(until) = rule.until() {
            locale
                .select_template("until", "")
                .replace("%{date}", &format_dt(until))
        } else if let Some(count) = rule.count_limit() {
            let cs = count.to_string();
            locale.select_template("count", &cs).replace("%{count}", &cs)
        } else if options.explicit_infinite {
            locale.select_template("infinite", "")
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    // Exact PHP output order: freq, byweekday, bymonth, byweekno, byyearday, bymonthday,
    // byhour, byminute, bysecond, bysetpos, start, end.
    let mut out = String::new();
    for segment in [
        part_freq,
        part_byweekday,
        part_bymonth,
        part_byweekno,
        part_byyearday,
        part_bymonthday,
        part_byhour,
        part_byminute,
        part_bysecond,
        part_bysetpos,
        part_start,
        part_end,
    ] {
        if !segment.is_empty() {
            out.push_str(&segment);
        }
    }
    Ok(out)
}
