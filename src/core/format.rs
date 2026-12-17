//! Textes affichés : nombres et heures à la française, courts, sans fioritures.

use chrono::{DateTime, Datelike, Local};

/// `1 240 000` → `1,24 M` ; `845 300` → `845 k` ; `312` → `312`.
pub fn tokens(count: u64) -> String {
    match count {
        0..1_000 => count.to_string(),
        1_000..1_000_000 => format!("{} k", count / 1_000),
        1_000_000..1_000_000_000 => decimal(count as f64 / 1e6, "M"),
        _ => decimal(count as f64 / 1e9, "Md"),
    }
}

fn decimal(value: f64, unit: &str) -> String {
    let digits = if value < 10.0 {
        2
    } else if value < 100.0 {
        1
    } else {
        0
    };
    format!("{value:.digits$} {unit}").replace('.', ",")
}

pub fn percent(value: f32) -> String {
    format!("{} %", value.round() as i64)
}

const WEEKDAYS: [&str; 7] = ["lun.", "mar.", "mer.", "jeu.", "ven.", "sam.", "dim."];

/// Heure d'un événement à venir : `19:40`, `demain 09:00`, `lun. 09:00`, puis `3 janv. 09:00`.
pub fn when(at: DateTime<Local>, now: DateTime<Local>) -> String {
    let time = at.format("%H:%M");
    let days = (at.date_naive() - now.date_naive()).num_days();
    match days {
        ..=0 => time.to_string(),
        1 => format!("demain {time}"),
        2..=6 => format!(
            "{} {time}",
            WEEKDAYS[at.weekday().num_days_from_monday() as usize]
        ),
        _ => format!("{} {} {time}", at.day(), MONTHS[at.month0() as usize]),
    }
}

const MONTHS: [&str; 12] = [
    "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.",
    "déc.",
];

/// Durée restante : `dans 42 min`, `dans 1 h 24`, `dans 3 j`.
pub fn remaining(at: DateTime<Local>, now: DateTime<Local>) -> String {
    let minutes = (at - now).num_minutes().max(0);
    match minutes {
        0 => "maintenant".into(),
        1..60 => format!("dans {minutes} min"),
        60..1440 => format!("dans {} h {:02}", minutes / 60, minutes % 60),
        _ => format!("dans {} j", minutes / 1440),
    }
}

/// Âge d'une donnée : `à l'instant`, `il y a 4 min`, `il y a 2 h`.
pub fn age(at: DateTime<Local>, now: DateTime<Local>) -> String {
    let minutes = (now - at).num_minutes().max(0);
    match minutes {
        0 => "à l'instant".into(),
        1..60 => format!("il y a {minutes} min"),
        _ => format!("il y a {} h", minutes / 60),
    }
}

/// Coupe un texte trop long pour sa ligne, au caractère près.
pub fn ellipsize(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let kept: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn local(raw: &str) -> DateTime<Local> {
        let naive = chrono::NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M").unwrap();
        Local.from_local_datetime(&naive).earliest().unwrap()
    }

    #[test]
    fn token_counts_are_short() {
        assert_eq!(tokens(312), "312");
        assert_eq!(tokens(845_300), "845 k");
        assert_eq!(tokens(1_240_000), "1,24 M");
        assert_eq!(tokens(38_500_000), "38,5 M");
        assert_eq!(tokens(412_000_000), "412 M");
        assert_eq!(tokens(2_100_000_000), "2,10 Md");
    }

    #[test]
    fn percent_is_rounded() {
        assert_eq!(percent(41.6), "42 %");
        assert_eq!(percent(0.2), "0 %");
    }

    #[test]
    fn upcoming_times_get_coarser_with_distance() {
        let now = local("2026-12-17 18:16");
        assert_eq!(when(local("2026-12-17 19:40"), now), "19:40");
        assert_eq!(when(local("2026-12-18 09:00"), now), "demain 09:00");
        assert_eq!(when(local("2026-12-21 09:00"), now), "lun. 09:00");
        assert_eq!(when(local("2027-01-03 09:00"), now), "3 janv. 09:00");
    }

    #[test]
    fn remaining_and_age() {
        let now = local("2026-12-17 18:16");
        assert_eq!(remaining(local("2026-12-17 18:58"), now), "dans 42 min");
        assert_eq!(remaining(local("2026-12-17 19:40"), now), "dans 1 h 24");
        assert_eq!(remaining(local("2026-12-20 19:40"), now), "dans 3 j");
        assert_eq!(remaining(local("2026-12-17 18:00"), now), "maintenant");
        assert_eq!(age(local("2026-12-17 18:12"), now), "il y a 4 min");
    }

    #[test]
    fn ellipsize_counts_characters_not_bytes() {
        assert_eq!(ellipsize("Écriture du parseur", 40), "Écriture du parseur");
        assert_eq!(ellipsize("Écriture du parseur", 10), "Écriture…");
    }
}
