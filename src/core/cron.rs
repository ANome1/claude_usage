//! Expressions cron à 5 champs (minute heure jour mois jour-de-semaine), évaluées en
//! heure locale comme le fait l'app desktop de Claude pour ses tâches planifiées.

use chrono::{Datelike, Duration, NaiveDateTime, Timelike};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cron {
    minutes: u64,
    hours: u64,
    days: u64,
    months: u64,
    weekdays: u64,
    days_restricted: bool,
    weekdays_restricted: bool,
}

/// Un an bissextile peut être à 4 ans (`0 9 29 2 *`), plus une marge.
const SEARCH_DAYS: i64 = 366 * 5;

impl Cron {
    pub fn parse(expression: &str) -> Option<Self> {
        let fields: Vec<&str> = expression.split_whitespace().collect();
        let [minute, hour, day, month, weekday] = fields.as_slice() else {
            return None;
        };
        let mut weekdays = field(weekday, 0, 7)?;
        if weekdays & (1 << 7) != 0 {
            weekdays |= 1; // 7 = dimanche, comme 0
        }
        Some(Self {
            minutes: field(minute, 0, 59)?,
            hours: field(hour, 0, 23)?,
            days: field(day, 1, 31)?,
            months: field(month, 1, 12)?,
            weekdays,
            days_restricted: *day != "*",
            weekdays_restricted: *weekday != "*",
        })
    }

    /// Prochaine minute strictement après `after` qui correspond à l'expression.
    pub fn next_after(&self, after: NaiveDateTime) -> Option<NaiveDateTime> {
        let start = after.with_second(0)?.with_nanosecond(0)? + Duration::minutes(1);
        let first_day = start.date();
        for offset in 0..SEARCH_DAYS {
            let date = first_day + Duration::days(offset);
            if !self.day_matches(date) {
                continue;
            }
            let same_day = offset == 0;
            for hour in (if same_day { start.hour() } else { 0 })..24 {
                if !has(self.hours, hour) {
                    continue;
                }
                let first_minute = if same_day && hour == start.hour() {
                    start.minute()
                } else {
                    0
                };
                if let Some(minute) = (first_minute..60).find(|m| has(self.minutes, *m)) {
                    return date.and_hms_opt(hour, minute, 0);
                }
            }
        }
        None
    }

    fn day_matches(&self, date: chrono::NaiveDate) -> bool {
        if !has(self.months, date.month()) {
            return false;
        }
        let by_day = has(self.days, date.day());
        let by_weekday = has(self.weekdays, date.weekday().num_days_from_sunday());
        // Règle cron classique : si les deux champs sont restreints, l'un OU l'autre suffit.
        match (self.days_restricted, self.weekdays_restricted) {
            (true, true) => by_day || by_weekday,
            (true, false) => by_day,
            (false, true) => by_weekday,
            (false, false) => true,
        }
    }
}

fn has(mask: u64, value: u32) -> bool {
    value < 64 && mask & (1 << value) != 0
}

fn field(text: &str, min: u32, max: u32) -> Option<u64> {
    let mut mask = 0u64;
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => (range, step.parse::<u32>().ok().filter(|s| *s > 0)?),
            None => (part, 1),
        };
        let (from, to) = if range == "*" {
            (min, max)
        } else if let Some((a, b)) = range.split_once('-') {
            (a.parse().ok()?, b.parse().ok()?)
        } else {
            let value: u32 = range.parse().ok()?;
            // « 5/15 » = de 5 jusqu'au maximum, de 15 en 15.
            (value, if part.contains('/') { max } else { value })
        };
        if from < min || to > max || from > to {
            return None;
        }
        let mut value = from;
        while value <= to {
            mask |= 1 << value;
            value += step;
        }
    }
    Some(mask)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(raw: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M").unwrap()
    }

    fn next(expression: &str, after: &str) -> String {
        Cron::parse(expression)
            .unwrap()
            .next_after(at(after))
            .unwrap()
            .format("%Y-%m-%d %H:%M")
            .to_string()
    }

    #[test]
    fn daily_at_nine() {
        assert_eq!(next("0 9 * * *", "2026-12-17 08:59"), "2026-12-17 09:00");
        assert_eq!(next("0 9 * * *", "2026-12-17 09:00"), "2026-12-18 09:00");
    }

    #[test]
    fn hourly_and_steps() {
        assert_eq!(next("0 * * * *", "2026-12-17 18:16"), "2026-12-17 19:00");
        assert_eq!(
            next("*/30 9-20 * * 1-5", "2026-12-17 20:31"),
            "2026-12-18 09:00"
        );
        assert_eq!(next("5/15 * * * *", "2026-12-17 18:21"), "2026-12-17 18:35");
    }

    #[test]
    fn weekdays_skip_the_weekend() {
        // 18 décembre 2026 = vendredi.
        assert_eq!(next("0 9 * * 1-5", "2026-12-18 10:00"), "2026-12-21 09:00");
        assert_eq!(next("0 9 * * 0", "2026-12-18 10:00"), "2026-12-20 09:00");
        assert_eq!(next("0 9 * * 7", "2026-12-18 10:00"), "2026-12-20 09:00");
    }

    #[test]
    fn day_of_month_or_weekday_when_both_are_set() {
        // Le 1er du mois OU un lundi : lundi 21 vient avant le 1er janvier.
        assert_eq!(next("0 8 1 * 1", "2026-12-18 10:00"), "2026-12-21 08:00");
    }

    #[test]
    fn one_shot_date_far_away() {
        assert_eq!(next("0 9 29 2 *", "2026-12-17 10:00"), "2028-02-29 09:00");
    }

    #[test]
    fn invalid_expressions_are_rejected() {
        for bad in [
            "",
            "* * * *",
            "60 * * * *",
            "* 24 * * *",
            "*/0 * * * *",
            "a b c d e",
            "5-1 * * * *",
        ] {
            assert!(Cron::parse(bad).is_none(), "{bad}");
        }
    }
}
