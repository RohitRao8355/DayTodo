//! Reads a date and time typed as part of a title: "Send report tomorrow 5pm".

use crate::model::{parse_time, week_start};
use chrono::{Datelike, Days, NaiveDate, NaiveTime};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quick {
    /// What is left of the title.
    pub title: String,
    pub date: Option<NaiveDate>,
    pub time: Option<NaiveTime>,
}

enum Found {
    Date(NaiveDate),
    Time(NaiveTime),
}

/// The longest phrase, "by 21 december 2026".
const LONGEST: usize = 4;

/// `None` if there is no date or time, or nothing besides them. Only the end
/// of the title is read, or failing that its start, so that "Read the Monday
/// report" stays as it is.
pub fn parse(input: &str, today: NaiveDate) -> Option<Quick> {
    let words: Vec<&str> = input.split_whitespace().collect();
    for from_end in [true, false] {
        let mut rest = &words[..];
        let (mut date, mut time) = (None, None);
        while let Some((size, found)) = (1..=LONGEST.min(rest.len())).rev().find_map(|size| {
            let part = if from_end {
                &rest[rest.len() - size..]
            } else {
                &rest[..size]
            };
            Some((size, phrase(part, today)?))
        }) {
            match found {
                Found::Date(day) if date.is_none() => date = Some(day),
                Found::Time(at) if time.is_none() => time = Some(at),
                _ => break,
            }
            rest = if from_end {
                &rest[..rest.len() - size]
            } else {
                &rest[size..]
            };
        }
        if (date.is_some() || time.is_some()) && !rest.is_empty() {
            return Some(Quick {
                title: rest.join(" "),
                date,
                time,
            });
        }
    }
    None
}

fn phrase(words: &[&str], today: NaiveDate) -> Option<Found> {
    let words: Vec<String> = words
        .iter()
        .map(|w| w.trim_matches([',', '.']).to_lowercase())
        .collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let words = match &words[..] {
        ["at" | "by" | "on" | "this" | "due", rest @ ..] => rest,
        all => all,
    };
    clock(&words.concat())
        .filter(|_| words.len() <= 2)
        .map(Found::Time)
        .or_else(|| day(words, today).map(Found::Date))
}

/// "5pm", "5:30 pm", "17:30" or "noon". A bare number is not a time.
fn clock(word: &str) -> Option<NaiveTime> {
    if word == "noon" {
        return NaiveTime::from_hms_opt(12, 0, 0);
    }
    let half = [("am", 0), ("pm", 12)]
        .into_iter()
        .find_map(|(end, add)| Some((word.strip_suffix(end)?, add)));
    let Some((digits, add)) = half else {
        return word.contains(':').then(|| parse_time(word))?;
    };
    let time = parse_time(digits)?;
    let hour = chrono::Timelike::hour(&time);
    (1..=12)
        .contains(&hour)
        .then(|| chrono::Timelike::with_hour(&time, hour % 12 + add))?
}

fn day(words: &[&str], today: NaiveDate) -> Option<NaiveDate> {
    match *words {
        ["today"] => Some(today),
        ["tomorrow" | "tmr"] => Some(today + Days::new(1)),
        ["next", "week"] => Some(week_start(today) + Days::new(7)),
        ["next", name] => Some(week_start(today) + Days::new(7 + weekday(name)?)),
        ["in", count, unit] => {
            let count: u64 = count.parse().ok().filter(|n| *n <= 1000)?;
            match unit {
                "day" | "days" => Some(today + Days::new(count)),
                "week" | "weeks" => Some(today + Days::new(7 * count)),
                _ => None,
            }
        }
        [a, b] => in_month(a, b, None, today),
        [a, b, year] => in_month(a, b, Some(year.parse().ok()?), today),
        [word] => word.parse().ok().or_else(|| {
            let ahead =
                (7 + weekday(word)? - u64::from(today.weekday().num_days_from_monday())) % 7;
            // On a Monday, "monday" is the next one.
            Some(today + Days::new(if ahead == 0 { 7 } else { ahead }))
        }),
        _ => None,
    }
}

/// Days after Monday. "sat" and "sun" are words of their own.
fn weekday(word: &str) -> Option<u64> {
    const NAMES: [&str; 7] = [
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
        "sunday",
    ];
    let at = NAMES
        .iter()
        .position(|name| *name == word || (word.len() == 3 && name.starts_with(word)))?;
    (!matches!(word, "sat" | "sun")).then_some(at as u64)
}

/// "21 dec" or "dec 21"; without a year, the next time that day comes.
fn in_month(a: &str, b: &str, year: Option<i32>, today: NaiveDate) -> Option<NaiveDate> {
    const NAMES: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let month = |word: &str| {
        let at = NAMES
            .iter()
            .position(|name| *name == word || (word.len() == 3 && name.starts_with(word)))?;
        Some(at as u32 + 1)
    };
    let number = |word: &str| {
        let digits = ["st", "nd", "rd", "th"]
            .into_iter()
            .find_map(|end| word.strip_suffix(end))
            .unwrap_or(word);
        digits.parse::<u32>().ok()
    };
    let (day, month) = match (number(a), month(b)) {
        (Some(day), Some(month)) => (day, month),
        _ => (number(b)?, month(a)?),
    };
    match year {
        Some(year) => NaiveDate::from_ymd_opt(year, month, day),
        None => [today.year(), today.year() + 1]
            .into_iter()
            .filter_map(|year| NaiveDate::from_ymd_opt(year, month, day))
            .find(|date| *date >= today),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_times_are_read_from_the_ends_of_a_title() {
        // A Sunday.
        let today = "2026-12-20".parse().unwrap();
        for (input, title, date, time) in [
            (
                "Send report tomorrow 5pm",
                "Send report",
                "2026-12-21",
                "17:00",
            ),
            (
                "Send report at 5:30 pm tomorrow",
                "Send report",
                "2026-12-21",
                "17:30",
            ),
            ("Tomorrow 9am call Asha", "call Asha", "2026-12-21", "09:00"),
            ("Pay rent by Friday", "Pay rent", "2026-12-25", ""),
            ("Retro next friday", "Retro", "2026-12-25", ""),
            ("Retro sunday", "Retro", "2026-12-27", ""),
            ("Plan next week", "Plan", "2026-12-21", ""),
            ("Ship in 2 weeks", "Ship", "2027-01-03", ""),
            ("Trip 3rd Jan", "Trip", "2027-01-03", ""),
            ("Trip on dec 24, noon", "Trip", "2026-12-24", "12:00"),
            ("Trip 5 march 2028", "Trip", "2028-03-05", ""),
            ("Renew 2027-02-01", "Renew", "2027-02-01", ""),
            ("Standup 17:30", "Standup", "", "17:30"),
            ("Alarm 12am", "Alarm", "", "00:00"),
        ] {
            let quick = parse(input, today).unwrap_or_else(|| panic!("{input}"));
            let time = (!time.is_empty()).then(|| parse_time(time).unwrap());
            let date = (!date.is_empty()).then(|| date.parse().unwrap());
            assert_eq!(
                (&*quick.title, quick.date, quick.time),
                (title, date, time),
                "{input}"
            );
        }
    }

    #[test]
    fn ordinary_titles_are_left_alone() {
        let today = "2026-12-20".parse().unwrap();
        for input in [
            "",
            "Tomorrow",
            "Read the Monday report",
            "Release 1.2",
            "Buy 5",
            "Meet at 5",
            "Get some sun",
            "Fix 30 feb",
            "Order 13pm",
            "Review AB-12",
        ] {
            assert_eq!(parse(input, today), None, "{input}");
        }
    }
}
