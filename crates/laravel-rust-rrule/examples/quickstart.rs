//! Quick start: the README shows this program, and CI builds and runs it.

use laravel_rust_rrule::{HumanReadableOptions, RRule, RRuleError, RSet};

fn main() -> Result<(), RRuleError> {
    let rule = RRule::parse(
        "DTSTART;TZID=America/New_York:20260105T090000\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR;COUNT=4",
    )?;
    for occurrence in rule.get_occurrences(None)? {
        println!("{occurrence}");
    }

    let description = rule.human_readable(&HumanReadableOptions::new().locale("en").include_start(false))?;
    println!("Description: {description}");

    let rset = RSet::parse("DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=4\nEXDATE:20260102T090000Z")?;
    println!("RSet occurrences: {}", rset.count()?);
    Ok(())
}
