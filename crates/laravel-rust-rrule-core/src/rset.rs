//! RFC 5545 recurrence set (`RSet`) combining `RRULE`, `RDATE`, `EXRULE`, and `EXDATE`,
//! corresponding to PHP's `RRule\RSet`.

use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, BinaryHeap, VecDeque};

use jiff::{Timestamp, ZonedDateTime};

use crate::RRule;
use crate::error::RRuleError;
use crate::limits::Limits;
use crate::parser::{
    bounded_snippet, check_input_bytes, normalize_zdt, parse_dtstart_property, parse_exdate_line, parse_line,
    parse_rdate_line, split_bounded_count,
};
use crate::rrule::{RRuleIter, StepBudget};
use crate::types::{RRuleParts, Recurrence};

/// An inclusion or exclusion rule stored in an [`RSet`] (either an [`RRule`] or a nested [`RSet`]).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum RSetRule {
    /// A single recurrence rule.
    RRule(Box<RRule>),
    /// A nested recurrence set.
    RSet(Box<RSet>),
}

impl RSetRule {
    fn is_infinite(&self) -> bool {
        match self {
            Self::RRule(r) => r.is_infinite(),
            Self::RSet(s) => s.is_infinite(),
        }
    }

    fn occurs_at_with_budget(&self, date: &ZonedDateTime, budget: &StepBudget) -> Result<bool, RRuleError> {
        match self {
            Self::RRule(r) => r.occurs_at_with_budget(date, budget),
            Self::RSet(s) => s.occurs_at_with_budget(date, budget),
        }
    }

    fn nesting_depth(&self) -> usize {
        match self {
            Self::RRule(_) => 0,
            Self::RSet(s) => s.nesting_depth() + 1,
        }
    }
}

/// An RFC 5545 recurrence set combining inclusion rules (`RRULE`), inclusion dates (`RDATE`),
/// exclusion rules (`EXRULE`), and exclusion dates (`EXDATE`), corresponding to PHP's
/// `RRule\RSet`.
///
/// Iteration merges streams with a k-way min-heap using `O(k)` memory in the number of streams
/// and enforces [`Limits::max_steps`] across both inclusion and exclusion scanning.
#[derive(Debug, Clone)]
pub struct RSet {
    limits: Limits,
    rrules: Vec<RSetRule>,
    exrules: Vec<RSetRule>,
    rdates: Vec<ZonedDateTime>,
    exdates: Vec<ZonedDateTime>,
}

impl Default for RSet {
    fn default() -> Self {
        Self::new()
    }
}

impl RSet {
    /// Creates an empty [`RSet`] with [`Limits::default`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_limits(Limits::default())
    }

    /// Creates an empty [`RSet`] with custom [`Limits`].
    #[must_use]
    pub const fn with_limits(limits: Limits) -> Self {
        Self {
            limits,
            rrules: Vec::new(),
            exrules: Vec::new(),
            rdates: Vec::new(),
            exdates: Vec::new(),
        }
    }

    /// Parses a multi-line RFC 5545 block (`DTSTART`, `RRULE`, `EXRULE`, `RDATE`, `EXDATE`)
    /// using [`Limits::default`].
    ///
    /// Corresponds to PHP's `new RSet($string)`.
    pub fn parse(input: &str) -> Result<Self, RRuleError> {
        Self::parse_with_limits(input, None, Limits::default())
    }

    /// Parses a multi-line RFC 5545 block with a default `DTSTART` using [`Limits::default`].
    ///
    /// Corresponds to PHP's `new RSet($string, $default_dtstart)`.
    pub fn parse_with_dtstart(input: &str, default_dtstart: &ZonedDateTime) -> Result<Self, RRuleError> {
        Self::parse_with_limits(input, Some(default_dtstart), Limits::default())
    }

    /// Parses a multi-line RFC 5545 block with custom [`Limits`].
    pub fn parse_with_limits(
        input: &str,
        default_dtstart: Option<&ZonedDateTime>,
        limits: Limits,
    ) -> Result<Self, RRuleError> {
        check_input_bytes(input, &limits)?;
        let trimmed = input.trim();
        let mut rset = Self::with_limits(limits);
        if trimmed.is_empty() {
            return Ok(rset);
        }

        let raw_lines = split_bounded_count(trimmed, '\n', limits.max_lines(), "lines")?;

        let mut dtstart_line: Option<String> = None;
        let mut rrule_lines: Vec<String> = Vec::new();
        let mut exrule_lines: Vec<String> = Vec::new();
        let mut parsed_rdates: Vec<ZonedDateTime> = Vec::new();
        let mut parsed_exdates: Vec<ZonedDateTime> = Vec::new();

        for raw_line in raw_lines {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            let Some((head, _)) = line.split_once(':') else {
                return Err(RRuleError::InvalidSyntax(
                    "RSet line is not starting with a property name followed by ':'".to_owned(),
                ));
            };
            let prop_name = head.split(';').next().unwrap_or_default().trim();
            match prop_name.to_ascii_uppercase().as_str() {
                "DTSTART" => {
                    if default_dtstart.is_some() || dtstart_line.is_some() {
                        return Err(RRuleError::InvalidRule(
                            "multiple DTSTART properties found in RSet".to_owned(),
                        ));
                    }
                    // Validate DTSTART immediately even when no RRULE/EXRULE lines follow.
                    let prop = parse_line(line, None, &limits)?;
                    let _ = parse_dtstart_property(&prop, &limits)?;
                    dtstart_line = Some(line.to_owned());
                }
                "RRULE" => {
                    if rrule_lines.len() >= limits.max_rules_per_set() {
                        return Err(RRuleError::InputLimitExceeded {
                            kind: "rrules_per_set",
                            actual: rrule_lines.len() + 1,
                            limit: limits.max_rules_per_set(),
                        });
                    }
                    rrule_lines.push(line.to_owned());
                }
                "EXRULE" => {
                    if exrule_lines.len() >= limits.max_rules_per_set() {
                        return Err(RRuleError::InputLimitExceeded {
                            kind: "exrules_per_set",
                            actual: exrule_lines.len() + 1,
                            limit: limits.max_rules_per_set(),
                        });
                    }
                    exrule_lines.push(line.to_owned());
                }
                "RDATE" => {
                    let dates = parse_rdate_line(line, &limits)?;
                    if parsed_rdates.len().saturating_add(dates.len()) > limits.max_dates_per_set() {
                        return Err(RRuleError::InputLimitExceeded {
                            kind: "rdates_per_set",
                            actual: parsed_rdates.len().saturating_add(dates.len()),
                            limit: limits.max_dates_per_set(),
                        });
                    }
                    parsed_rdates.extend(dates);
                }
                "EXDATE" => {
                    let dates = parse_exdate_line(line, &limits)?;
                    if parsed_exdates.len().saturating_add(dates.len()) > limits.max_dates_per_set() {
                        return Err(RRuleError::InputLimitExceeded {
                            kind: "exdates_per_set",
                            actual: parsed_exdates.len().saturating_add(dates.len()),
                            limit: limits.max_dates_per_set(),
                        });
                    }
                    parsed_exdates.extend(dates);
                }
                other => {
                    return Err(RRuleError::InvalidSyntax(format!(
                        "unknown RFC property in RSet: {}",
                        bounded_snippet(other)
                    )));
                }
            }
        }

        for rrule_line in rrule_lines {
            let combined = match &dtstart_line {
                Some(ds) => format!("{ds}\n{rrule_line}"),
                None => rrule_line,
            };
            let rule = RRule::parse_with_limits(&combined, default_dtstart, limits)?;
            rset.add_rrule(rule)?;
        }

        for exrule_line in exrule_lines {
            let combined = match &dtstart_line {
                Some(ds) => format!("{ds}\n{exrule_line}"),
                None => exrule_line,
            };
            let rule = RRule::parse_with_limits(&combined, default_dtstart, limits)?;
            rset.add_exrule(rule)?;
        }

        // Bulk-sort parsed dates once (already normalized and count-checked above).
        parsed_rdates.sort_by_key(ZonedDateTime::timestamp);
        rset.rdates = parsed_rdates;
        parsed_exdates.sort_by_key(ZonedDateTime::timestamp);
        rset.exdates = parsed_exdates;

        Ok(rset)
    }

    /// Returns the active [`Limits`].
    #[must_use]
    pub const fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Returns a cloned [`RSet`] using the supplied [`Limits`].
    #[must_use]
    pub fn with_limits_override(&self, limits: Limits) -> Self {
        let mut cloned = self.clone();
        cloned.limits = limits;
        cloned
    }

    fn nesting_depth(&self) -> usize {
        let r_depth = self.rrules.iter().map(RSetRule::nesting_depth).max().unwrap_or(0);
        let ex_depth = self
            .exrules
            .iter()
            .map(RSetRule::nesting_depth)
            .max()
            .unwrap_or(0);
        r_depth.max(ex_depth)
    }

    /// Adds an inclusion [`RRule`], corresponding to PHP's `RSet::addRRule()`.
    pub fn add_rrule(&mut self, rrule: RRule) -> Result<&mut Self, RRuleError> {
        if self.rrules.len() >= self.limits.max_rules_per_set() {
            return Err(RRuleError::InputLimitExceeded {
                kind: "rrules_per_set",
                actual: self.rrules.len() + 1,
                limit: self.limits.max_rules_per_set(),
            });
        }
        self.rrules.push(RSetRule::RRule(Box::new(rrule)));
        Ok(self)
    }

    /// Parses and adds an inclusion `RRULE` string.
    pub fn add_rrule_str(&mut self, input: &str) -> Result<&mut Self, RRuleError> {
        let rule = RRule::parse_with_limits(input, None, self.limits)?;
        self.add_rrule(rule)
    }

    /// Builds and adds an inclusion [`RRule`] from [`RRuleParts`].
    pub fn add_rrule_parts(&mut self, parts: RRuleParts) -> Result<&mut Self, RRuleError> {
        let rule = RRule::from_parts_with_limits(parts, self.limits)?;
        self.add_rrule(rule)
    }

    /// Adds a nested [`RSet`] as an inclusion rule (enforcing [`Limits::max_nesting_depth`]).
    pub fn add_rset(&mut self, nested: Self) -> Result<&mut Self, RRuleError> {
        if self.rrules.len() >= self.limits.max_rules_per_set() {
            return Err(RRuleError::InputLimitExceeded {
                kind: "rrules_per_set",
                actual: self.rrules.len() + 1,
                limit: self.limits.max_rules_per_set(),
            });
        }
        let depth = nested.nesting_depth() + 1;
        if depth > self.limits.max_nesting_depth() {
            return Err(RRuleError::NestingDepthExceeded {
                depth,
                limit: self.limits.max_nesting_depth(),
            });
        }
        self.rrules.push(RSetRule::RSet(Box::new(nested)));
        Ok(self)
    }

    /// Returns the inclusion rules in this set, corresponding to PHP's `RSet::getRRules()`.
    #[must_use]
    pub fn get_rrules(&self) -> &[RSetRule] {
        &self.rrules
    }

    /// Adds an exclusion [`RRule`], corresponding to PHP's `RSet::addExRule()`.
    pub fn add_exrule(&mut self, rrule: RRule) -> Result<&mut Self, RRuleError> {
        if self.exrules.len() >= self.limits.max_rules_per_set() {
            return Err(RRuleError::InputLimitExceeded {
                kind: "exrules_per_set",
                actual: self.exrules.len() + 1,
                limit: self.limits.max_rules_per_set(),
            });
        }
        self.exrules.push(RSetRule::RRule(Box::new(rrule)));
        Ok(self)
    }

    /// Parses and adds an exclusion `EXRULE` / `RRULE` string.
    pub fn add_exrule_str(&mut self, input: &str) -> Result<&mut Self, RRuleError> {
        let rule = RRule::parse_with_limits(input, None, self.limits)?;
        self.add_exrule(rule)
    }

    /// Builds and adds an exclusion [`RRule`] from [`RRuleParts`].
    pub fn add_exrule_parts(&mut self, parts: RRuleParts) -> Result<&mut Self, RRuleError> {
        let rule = RRule::from_parts_with_limits(parts, self.limits)?;
        self.add_exrule(rule)
    }

    /// Adds a nested [`RSet`] as an exclusion rule (enforcing [`Limits::max_nesting_depth`]).
    pub fn add_exset(&mut self, nested: Self) -> Result<&mut Self, RRuleError> {
        if self.exrules.len() >= self.limits.max_rules_per_set() {
            return Err(RRuleError::InputLimitExceeded {
                kind: "exrules_per_set",
                actual: self.exrules.len() + 1,
                limit: self.limits.max_rules_per_set(),
            });
        }
        let depth = nested.nesting_depth() + 1;
        if depth > self.limits.max_nesting_depth() {
            return Err(RRuleError::NestingDepthExceeded {
                depth,
                limit: self.limits.max_nesting_depth(),
            });
        }
        self.exrules.push(RSetRule::RSet(Box::new(nested)));
        Ok(self)
    }

    /// Returns the exclusion rules in this set, corresponding to PHP's `RSet::getExRules()`.
    #[must_use]
    pub fn get_exrules(&self) -> &[RSetRule] {
        &self.exrules
    }

    /// Adds a single inclusion date (`RDATE`), corresponding to PHP's `RSet::addDate()`.
    pub fn add_date(&mut self, date: ZonedDateTime) -> Result<&mut Self, RRuleError> {
        if self.rdates.len() >= self.limits.max_dates_per_set() {
            return Err(RRuleError::InputLimitExceeded {
                kind: "rdates_per_set",
                actual: self.rdates.len() + 1,
                limit: self.limits.max_dates_per_set(),
            });
        }
        let normalized = normalize_zdt(&date, &self.limits)?;
        self.rdates.push(normalized);
        self.rdates.sort_by_key(ZonedDateTime::timestamp);
        Ok(self)
    }

    /// Removes the first matching inclusion date (`RDATE`), corresponding to PHP's
    /// `RSet::removeDate()`.
    pub fn remove_date(&mut self, date: &ZonedDateTime) -> Result<&mut Self, RRuleError> {
        let normalized = normalize_zdt(date, &self.limits)?;
        let ts = normalized.timestamp();
        if let Some(pos) = self.rdates.iter().position(|d| d.timestamp() == ts) {
            self.rdates.remove(pos);
        }
        Ok(self)
    }

    /// Removes all inclusion dates (`RDATE`), corresponding to PHP's `RSet::clearDates()`.
    pub fn clear_dates(&mut self) -> &mut Self {
        self.rdates.clear();
        self
    }

    /// Returns the sorted inclusion dates (`RDATE`), corresponding to PHP's `RSet::getDates()`.
    #[must_use]
    pub fn get_dates(&self) -> &[ZonedDateTime] {
        &self.rdates
    }

    /// Adds a single exclusion date (`EXDATE`), corresponding to PHP's `RSet::addExDate()`.
    pub fn add_exdate(&mut self, date: ZonedDateTime) -> Result<&mut Self, RRuleError> {
        if self.exdates.len() >= self.limits.max_dates_per_set() {
            return Err(RRuleError::InputLimitExceeded {
                kind: "exdates_per_set",
                actual: self.exdates.len() + 1,
                limit: self.limits.max_dates_per_set(),
            });
        }
        let normalized = normalize_zdt(&date, &self.limits)?;
        self.exdates.push(normalized);
        self.exdates.sort_by_key(ZonedDateTime::timestamp);
        Ok(self)
    }

    /// Removes the first matching exclusion date (`EXDATE`), corresponding to PHP's
    /// `RSet::removeExDate()`.
    pub fn remove_exdate(&mut self, date: &ZonedDateTime) -> Result<&mut Self, RRuleError> {
        let normalized = normalize_zdt(date, &self.limits)?;
        let ts = normalized.timestamp();
        if let Some(pos) = self.exdates.iter().position(|d| d.timestamp() == ts) {
            self.exdates.remove(pos);
        }
        Ok(self)
    }

    /// Removes all exclusion dates (`EXDATE`), corresponding to PHP's `RSet::clearExDates()`.
    pub fn clear_exdates(&mut self) -> &mut Self {
        self.exdates.clear();
        self
    }

    /// Returns the sorted exclusion dates (`EXDATE`), corresponding to PHP's `RSet::getExDates()`.
    #[must_use]
    pub fn get_exdates(&self) -> &[ZonedDateTime] {
        &self.exdates
    }

    /// Returns `true` if every inclusion rule in this set is finite, corresponding to PHP's
    /// `RSet::isFinite()`.
    #[must_use]
    pub fn is_finite(&self) -> bool {
        !self.is_infinite()
    }

    /// Returns `true` if any inclusion rule in this set is infinite, corresponding to PHP's
    /// `RSet::isInfinite()`.
    #[must_use]
    pub fn is_infinite(&self) -> bool {
        self.rrules.iter().any(RSetRule::is_infinite)
    }

    /// Returns a lazy, bounded k-way merge iterator over the occurrences of this set.
    #[must_use]
    pub fn iter(&self) -> RSetIter<'_> {
        RSetIter::new(self, self.limits, StepBudget::new(self.limits.max_steps()))
    }

    /// Returns a lazy iterator enforcing an explicit [`Limits`] override.
    #[must_use]
    pub fn iter_with_limits(&self, limits: Limits) -> RSetIter<'_> {
        RSetIter::new(self, limits, StepBudget::new(limits.max_steps()))
    }

    pub(crate) fn iter_with_budget(&self, limits: Limits, budget: StepBudget) -> RSetIter<'_> {
        RSetIter::new(self, limits, budget)
    }

    /// Returns occurrences up to `limit`, corresponding to PHP's `RSet::getOccurrences($limit)`.
    pub fn get_occurrences(&self, limit: Option<usize>) -> Result<Vec<ZonedDateTime>, RRuleError> {
        if limit == Some(0) {
            return Ok(Vec::new());
        }
        if limit.is_none() && self.is_infinite() {
            return Err(RRuleError::InfiniteRule);
        }
        let max_allowed = self.limits.max_occurrences();
        let mut res = Vec::new();
        for item in self.iter() {
            let dt = item?;
            if let Some(lim) = limit
                && res.len() >= lim
            {
                break;
            }
            if res.len() >= max_allowed {
                return Err(RRuleError::OccurrenceLimitExceeded { limit: max_allowed });
            }
            res.push(dt);
            if let Some(lim) = limit
                && res.len() >= lim
            {
                break;
            }
        }
        Ok(res)
    }

    /// Returns occurrences between `begin` and `end` (inclusive), corresponding to PHP's
    /// `RSet::getOccurrencesBetween()`.
    pub fn get_occurrences_between(
        &self,
        begin: Option<&ZonedDateTime>,
        end: Option<&ZonedDateTime>,
        limit: Option<usize>,
    ) -> Result<Vec<ZonedDateTime>, RRuleError> {
        if limit == Some(0) {
            return Ok(Vec::new());
        }
        if end.is_none() && limit.is_none() && self.is_infinite() {
            return Err(RRuleError::InfiniteRule);
        }
        let begin_ts = begin.map(ZonedDateTime::timestamp);
        let end_ts = end.map(ZonedDateTime::timestamp);
        let max_allowed = self.limits.max_occurrences();
        let mut res = Vec::new();

        for item in self.iter() {
            let dt = item?;
            let ts = dt.timestamp();
            if let Some(b) = begin_ts
                && ts < b
            {
                continue;
            }
            if let Some(e) = end_ts
                && ts > e
            {
                break;
            }
            if let Some(lim) = limit
                && res.len() >= lim
            {
                break;
            }
            if res.len() >= max_allowed {
                return Err(RRuleError::OccurrenceLimitExceeded { limit: max_allowed });
            }
            res.push(dt);
            if let Some(lim) = limit
                && res.len() >= lim
            {
                break;
            }
        }
        Ok(res)
    }

    /// Returns occurrences after `date`, corresponding to PHP's `RSet::getOccurrencesAfter()`.
    pub fn get_occurrences_after(
        &self,
        date: &ZonedDateTime,
        inclusive: bool,
        limit: Option<usize>,
    ) -> Result<Vec<ZonedDateTime>, RRuleError> {
        if limit == Some(0) {
            return Ok(Vec::new());
        }
        if limit.is_none() && self.is_infinite() {
            return Err(RRuleError::InfiniteRule);
        }
        let target_ts = date.timestamp();
        let max_allowed = self.limits.max_occurrences();
        let mut res = Vec::new();
        for item in self.iter() {
            let dt = item?;
            let ts = dt.timestamp();
            if inclusive {
                if ts < target_ts {
                    continue;
                }
            } else if ts <= target_ts {
                continue;
            }
            if let Some(lim) = limit
                && res.len() >= lim
            {
                break;
            }
            if res.len() >= max_allowed {
                return Err(RRuleError::OccurrenceLimitExceeded { limit: max_allowed });
            }
            res.push(dt);
            if let Some(lim) = limit
                && res.len() >= lim
            {
                break;
            }
        }
        Ok(res)
    }

    /// Returns the 1-based `index`-th occurrence strictly after `date`.
    pub fn get_nth_occurrence_after(
        &self,
        date: &ZonedDateTime,
        index: usize,
    ) -> Result<Option<ZonedDateTime>, RRuleError> {
        if index == 0 {
            return Err(RRuleError::InvalidArgument(
                "index must be a positive integer (>= 1)".to_owned(),
            ));
        }
        let target_ts = date.timestamp();
        let mut seen: usize = 0;
        for item in self.iter() {
            let dt = item?;
            if dt.timestamp() <= target_ts {
                continue;
            }
            seen += 1;
            if seen == index {
                return Ok(Some(dt));
            }
        }
        Ok(None)
    }

    /// Returns occurrences before `date`, taking the last `limit` items when set.
    pub fn get_occurrences_before(
        &self,
        date: &ZonedDateTime,
        inclusive: bool,
        limit: Option<usize>,
    ) -> Result<Vec<ZonedDateTime>, RRuleError> {
        let target_ts = date.timestamp();
        let max_allowed = self.limits.max_occurrences();

        if let Some(lim) = limit {
            if lim == 0 {
                return Ok(Vec::new());
            }
            if lim > max_allowed {
                return Err(RRuleError::OccurrenceLimitExceeded { limit: max_allowed });
            }
            let mut ring: VecDeque<ZonedDateTime> = VecDeque::new();
            for item in self.iter() {
                let dt = item?;
                let ts = dt.timestamp();
                if inclusive {
                    if ts > target_ts {
                        break;
                    }
                } else if ts >= target_ts {
                    break;
                }
                if ring.len() == lim {
                    ring.pop_front();
                }
                ring.push_back(dt);
            }
            return Ok(ring.into_iter().collect());
        }

        let mut res = Vec::new();
        for item in self.iter() {
            let dt = item?;
            let ts = dt.timestamp();
            if inclusive {
                if ts > target_ts {
                    break;
                }
            } else if ts >= target_ts {
                break;
            }
            if res.len() >= max_allowed {
                return Err(RRuleError::OccurrenceLimitExceeded { limit: max_allowed });
            }
            res.push(dt);
        }
        Ok(res)
    }

    /// Returns the 1-based `index`-th occurrence strictly before `date`.
    pub fn get_nth_occurrence_before(
        &self,
        date: &ZonedDateTime,
        index: usize,
    ) -> Result<Option<ZonedDateTime>, RRuleError> {
        if index == 0 {
            return Err(RRuleError::InvalidArgument(
                "index must be a positive integer (>= 1)".to_owned(),
            ));
        }
        let occs = self.get_occurrences_before(date, false, Some(index))?;
        if occs.len() < index {
            Ok(None)
        } else {
            Ok(occs.into_iter().next())
        }
    }

    /// Returns the occurrence at signed offset `index` from `date`.
    pub fn get_nth_occurrence_from(
        &self,
        date: &ZonedDateTime,
        index: isize,
    ) -> Result<Option<ZonedDateTime>, RRuleError> {
        if index == 0 {
            if self.occurs_at(date)? {
                Ok(Some(normalize_zdt(date, &self.limits)?))
            } else {
                Ok(None)
            }
        } else if index > 0 {
            self.get_nth_occurrence_after(date, index as usize)
        } else {
            self.get_nth_occurrence_before(date, index.unsigned_abs())
        }
    }

    /// Returns `true` if `date` is an occurrence of this set (included and not excluded),
    /// corresponding to PHP's `RSet::occursAt()`.
    pub fn occurs_at(&self, date: &ZonedDateTime) -> Result<bool, RRuleError> {
        let budget = StepBudget::new(self.limits.max_steps());
        self.occurs_at_with_budget(date, &budget)
    }

    pub(crate) fn occurs_at_with_budget(
        &self,
        date: &ZonedDateTime,
        budget: &StepBudget,
    ) -> Result<bool, RRuleError> {
        budget.charge()?;
        let normalized = normalize_zdt(date, &self.limits)?;
        let ts = normalized.timestamp();

        let mut occurs = self
            .rdates
            .binary_search_by_key(&ts, ZonedDateTime::timestamp)
            .is_ok();
        if !occurs {
            for rule in &self.rrules {
                if rule.occurs_at_with_budget(&normalized, budget)? {
                    occurs = true;
                    break;
                }
            }
        }

        if occurs {
            if self
                .exdates
                .binary_search_by_key(&ts, ZonedDateTime::timestamp)
                .is_ok()
            {
                return Ok(false);
            }
            for exrule in &self.exrules {
                if exrule.occurs_at_with_budget(&normalized, budget)? {
                    return Ok(false);
                }
            }
        }

        Ok(occurs)
    }

    /// Returns the total number of occurrences in this set, corresponding to PHP's `RSet::count()`.
    pub fn count(&self) -> Result<usize, RRuleError> {
        if self.is_infinite() {
            return Err(RRuleError::InfiniteRule);
        }
        let max_allowed = self.limits.max_occurrences();
        let mut total: usize = 0;
        for item in self.iter() {
            let _ = item?;
            total += 1;
            if total > max_allowed {
                return Err(RRuleError::OccurrenceLimitExceeded { limit: max_allowed });
            }
        }
        Ok(total)
    }

    /// Returns the 0-based `offset`-th occurrence, corresponding to PHP's `RSet::offsetGet()`.
    pub fn get(&self, offset: usize) -> Result<Option<ZonedDateTime>, RRuleError> {
        for (i, item) in self.iter().enumerate() {
            let dt = item?;
            if i == offset {
                return Ok(Some(dt));
            }
        }
        Ok(None)
    }

    /// Returns `true` if the 0-based `offset` exists, corresponding to PHP's `RSet::offsetExists()`.
    pub fn offset_exists(&self, offset: usize) -> Result<bool, RRuleError> {
        if self.is_infinite() {
            return Err(RRuleError::InfiniteRule);
        }
        Ok(offset < self.count()?)
    }
}

impl Recurrence for RSet {
    fn is_finite(&self) -> bool {
        Self::is_finite(self)
    }

    fn get_occurrences(&self, limit: Option<usize>) -> Result<Vec<ZonedDateTime>, RRuleError> {
        Self::get_occurrences(self, limit)
    }

    fn get_occurrences_between(
        &self,
        begin: Option<&ZonedDateTime>,
        end: Option<&ZonedDateTime>,
        limit: Option<usize>,
    ) -> Result<Vec<ZonedDateTime>, RRuleError> {
        Self::get_occurrences_between(self, begin, end, limit)
    }

    fn get_occurrences_after(
        &self,
        date: &ZonedDateTime,
        inclusive: bool,
        limit: Option<usize>,
    ) -> Result<Vec<ZonedDateTime>, RRuleError> {
        Self::get_occurrences_after(self, date, inclusive, limit)
    }

    fn get_nth_occurrence_after(
        &self,
        date: &ZonedDateTime,
        index: usize,
    ) -> Result<Option<ZonedDateTime>, RRuleError> {
        Self::get_nth_occurrence_after(self, date, index)
    }

    fn get_occurrences_before(
        &self,
        date: &ZonedDateTime,
        inclusive: bool,
        limit: Option<usize>,
    ) -> Result<Vec<ZonedDateTime>, RRuleError> {
        Self::get_occurrences_before(self, date, inclusive, limit)
    }

    fn get_nth_occurrence_before(
        &self,
        date: &ZonedDateTime,
        index: usize,
    ) -> Result<Option<ZonedDateTime>, RRuleError> {
        Self::get_nth_occurrence_before(self, date, index)
    }

    fn get_nth_occurrence_from(
        &self,
        date: &ZonedDateTime,
        index: isize,
    ) -> Result<Option<ZonedDateTime>, RRuleError> {
        Self::get_nth_occurrence_from(self, date, index)
    }

    fn occurs_at(&self, date: &ZonedDateTime) -> Result<bool, RRuleError> {
        Self::occurs_at(self, date)
    }

    fn count(&self) -> Result<usize, RRuleError> {
        Self::count(self)
    }

    fn get(&self, offset: usize) -> Result<Option<ZonedDateTime>, RRuleError> {
        Self::get(self, offset)
    }

    fn offset_exists(&self, offset: usize) -> Result<bool, RRuleError> {
        Self::offset_exists(self, offset)
    }
}

/// Hard upper bound on distinct timestamps buffered per stream while resolving a DST spring-forward
/// overlap inside [`RSetIter`]. Every buffered occurrence also charges the shared [`StepBudget`];
/// exceeding either bound fails closed with [`RRuleError::StepLimitExceeded`].
const MAX_DST_REORDER_WINDOW: usize = 10_000;

/// Wraps an [`RRuleIter`] so DST spring-forward gaps (where non-existent wall-clock times are
/// pushed forward and can appear out of order or duplicated relative to the following hour)
/// emit strictly ascending, deduplicated timestamps into [`RSetIter`]'s k-way merge heap.
///
/// Outside a DST spring-forward gap (`shifted == false`), no lookahead or buffering occurs.
struct MonotonicRRuleStream<'a> {
    inner: RRuleIter<'a>,
    max_window: usize,
    step_limit: usize,
    buffered: BTreeMap<Timestamp, ZonedDateTime>,
    peeked: Option<(ZonedDateTime, bool)>,
    exhausted: bool,
}

impl<'a> MonotonicRRuleStream<'a> {
    fn new(inner: RRuleIter<'a>, step_limit: usize) -> Self {
        Self {
            inner,
            max_window: MAX_DST_REORDER_WINDOW.min(step_limit.max(1)),
            step_limit,
            buffered: BTreeMap::new(),
            peeked: None,
            exhausted: false,
        }
    }

    fn pull_raw(&mut self) -> Option<Result<(ZonedDateTime, bool), RRuleError>> {
        if let Some(pair) = self.peeked.take() {
            return Some(Ok(pair));
        }
        if self.exhausted {
            return None;
        }
        let item = self.inner.next_with_shift_flag();
        if item.is_none() {
            self.exhausted = true;
        }
        item
    }

    fn next_item(&mut self) -> Option<Result<ZonedDateTime, RRuleError>> {
        if let Some((_, dt)) = self.buffered.pop_first() {
            return Some(Ok(dt));
        }
        let (first, shifted) = match self.pull_raw()? {
            Ok(pair) => pair,
            Err(e) => return Some(Err(e)),
        };
        if !shifted {
            return Some(Ok(first));
        }

        // A DST spring-forward gap shifted this occurrence forward; gather every immediately
        // following occurrence that overlaps the shifted window so the heap never receives an
        // out-of-order timestamp. Fails closed if the reorder cap or shared step budget is exceeded.
        let mut max_ts = first.timestamp();
        self.buffered.insert(max_ts, first);

        loop {
            match self.pull_raw() {
                None => break,
                Some(Err(e)) => {
                    self.buffered.clear();
                    return Some(Err(e));
                }
                Some(Ok((next_dt, next_shifted))) => {
                    let ts = next_dt.timestamp();
                    if next_shifted || ts <= max_ts {
                        if ts > max_ts {
                            max_ts = ts;
                        }
                        if !self.buffered.contains_key(&ts) && self.buffered.len() >= self.max_window {
                            self.buffered.clear();
                            self.exhausted = true;
                            return Some(Err(RRuleError::StepLimitExceeded {
                                limit: self.step_limit,
                            }));
                        }
                        self.buffered.entry(ts).or_insert(next_dt);
                    } else {
                        self.peeked = Some((next_dt, next_shifted));
                        break;
                    }
                }
            }
        }

        self.buffered.pop_first().map(|(_, dt)| Ok(dt))
    }
}

enum DateStream<'a> {
    Slice { slice: &'a [ZonedDateTime], idx: usize },
    RRule(Box<MonotonicRRuleStream<'a>>),
    RSet(Box<RSetIter<'a>>),
}

impl DateStream<'_> {
    fn next_item(&mut self, budget: &StepBudget) -> Option<Result<ZonedDateTime, RRuleError>> {
        match self {
            Self::Slice { slice, idx } => {
                let item = slice.get(*idx).cloned()?;
                if let Err(e) = budget.charge() {
                    return Some(Err(e));
                }
                *idx += 1;
                Some(Ok(item))
            }
            Self::RRule(it) => it.next_item(),
            Self::RSet(it) => it.next(),
        }
    }
}

#[derive(Debug, Clone)]
struct HeapItem {
    ts: Timestamp,
    stream_id: usize,
    value: ZonedDateTime,
}

impl PartialEq for HeapItem {
    fn eq(&self, other: &Self) -> bool {
        self.ts == other.ts && self.stream_id == other.stream_id
    }
}

impl Eq for HeapItem {}

impl PartialOrd for HeapItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for HeapItem {
    fn cmp(&self, other: &Self) -> Ordering {
        self.ts
            .cmp(&other.ts)
            .then_with(|| self.stream_id.cmp(&other.stream_id))
    }
}

/// Lazy, `O(k)`-memory k-way merge iterator over an [`RSet`].
pub struct RSetIter<'a> {
    rset: &'a RSet,
    limits: Limits,
    budget: StepBudget,
    initialized: bool,
    done: bool,

    inc_streams: Vec<DateStream<'a>>,
    inc_heap: BinaryHeap<Reverse<HeapItem>>,

    exc_streams: Vec<DateStream<'a>>,
    exc_heap: BinaryHeap<Reverse<HeapItem>>,

    last_ts: Option<Timestamp>,
}

impl<'a> RSetIter<'a> {
    fn new(rset: &'a RSet, limits: Limits, budget: StepBudget) -> Self {
        Self {
            rset,
            limits,
            budget,
            initialized: false,
            done: false,
            inc_streams: Vec::new(),
            inc_heap: BinaryHeap::new(),
            exc_streams: Vec::new(),
            exc_heap: BinaryHeap::new(),
            last_ts: None,
        }
    }

    fn bump_steps(&mut self) -> Result<(), RRuleError> {
        if let Err(e) = self.budget.charge() {
            self.done = true;
            return Err(e);
        }
        Ok(())
    }

    fn init(&mut self) -> Result<(), RRuleError> {
        let step_limit = self.limits.max_steps();
        // Build inclusion streams: rdates first (stream 0), then rrules (matches PHP order).
        self.inc_streams.push(DateStream::Slice {
            slice: &self.rset.rdates,
            idx: 0,
        });
        for rule in &self.rset.rrules {
            self.inc_streams.push(match rule {
                RSetRule::RRule(r) => DateStream::RRule(Box::new(MonotonicRRuleStream::new(
                    r.iter_with_budget(self.limits, self.budget.clone()),
                    step_limit,
                ))),
                RSetRule::RSet(s) => {
                    DateStream::RSet(Box::new(s.iter_with_budget(self.limits, self.budget.clone())))
                }
            });
        }
        for id in 0..self.inc_streams.len() {
            if let Some(first) = self.inc_streams[id].next_item(&self.budget) {
                let value = first?;
                self.inc_heap.push(Reverse(HeapItem {
                    ts: value.timestamp(),
                    stream_id: id,
                    value,
                }));
            }
        }

        // Build exclusion streams: exdates first, then exrules.
        self.exc_streams.push(DateStream::Slice {
            slice: &self.rset.exdates,
            idx: 0,
        });
        for exrule in &self.rset.exrules {
            self.exc_streams.push(match exrule {
                RSetRule::RRule(r) => DateStream::RRule(Box::new(MonotonicRRuleStream::new(
                    r.iter_with_budget(self.limits, self.budget.clone()),
                    step_limit,
                ))),
                RSetRule::RSet(s) => {
                    DateStream::RSet(Box::new(s.iter_with_budget(self.limits, self.budget.clone())))
                }
            });
        }
        for id in 0..self.exc_streams.len() {
            if let Some(first) = self.exc_streams[id].next_item(&self.budget) {
                let value = first?;
                self.exc_heap.push(Reverse(HeapItem {
                    ts: value.timestamp(),
                    stream_id: id,
                    value,
                }));
            }
        }

        self.initialized = true;
        Ok(())
    }

    fn is_excluded(&mut self, ts: Timestamp) -> Result<bool, RRuleError> {
        loop {
            let Some(Reverse(top)) = self.exc_heap.peek() else {
                return Ok(false);
            };
            if top.ts < ts {
                self.bump_steps()?;
                if let Some(Reverse(popped)) = self.exc_heap.pop()
                    && let Some(next_item) = self.exc_streams[popped.stream_id].next_item(&self.budget)
                {
                    let value = next_item?;
                    self.exc_heap.push(Reverse(HeapItem {
                        ts: value.timestamp(),
                        stream_id: popped.stream_id,
                        value,
                    }));
                }
            } else if top.ts == ts {
                return Ok(true);
            } else {
                return Ok(false);
            }
        }
    }
}

impl Iterator for RSetIter<'_> {
    type Item = Result<ZonedDateTime, RRuleError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        if !self.initialized
            && let Err(e) = self.init()
        {
            self.done = true;
            return Some(Err(e));
        }

        loop {
            let Some(Reverse(item)) = self.inc_heap.pop() else {
                self.done = true;
                return None;
            };
            if let Err(e) = self.bump_steps() {
                return Some(Err(e));
            }

            // Advance only the stream we popped from, keeping heap memory O(k).
            if let Some(next_item) = self.inc_streams[item.stream_id].next_item(&self.budget) {
                match next_item {
                    Ok(value) => {
                        self.inc_heap.push(Reverse(HeapItem {
                            ts: value.timestamp(),
                            stream_id: item.stream_id,
                            value,
                        }));
                    }
                    Err(e) => {
                        self.done = true;
                        return Some(Err(e));
                    }
                }
            }

            if self.last_ts == Some(item.ts) {
                continue;
            }
            self.last_ts = Some(item.ts);

            match self.is_excluded(item.ts) {
                Ok(true) => continue,
                Ok(false) => return Some(Ok(item.value)),
                Err(e) => {
                    self.done = true;
                    return Some(Err(e));
                }
            }
        }
    }
}
