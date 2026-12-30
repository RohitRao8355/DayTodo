//! Plain data types and the date arithmetic behind recurring items.

use chrono::{Datelike, Days, NaiveDate, NaiveTime, Weekday};
use std::fmt;

/// A set of weekdays, one bit each from Monday up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DaySet(u8);

impl DaySet {
    pub const WORK_WEEK: DaySet = DaySet(0b001_1111);
    pub const WEEK: [Weekday; 7] = [
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
        Weekday::Sat,
        Weekday::Sun,
    ];

    pub fn only(day: Weekday) -> Self {
        Self(1 << day.num_days_from_monday())
    }

    pub fn contains(self, day: Weekday) -> bool {
        self.0 & Self::only(day).0 != 0
    }

    /// Adds or removes a day. The last remaining day stays, because a
    /// repeat without any days would never happen.
    pub fn toggled(self, day: Weekday) -> Self {
        match self.0 ^ Self::only(day).0 {
            0 => self,
            days => Self(days),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    Never,
    Daily,
    Weekly(DaySet),
    Monthly,
}

impl Repeat {
    pub const WEEKDAYS: Repeat = Repeat::Weekly(DaySet::WORK_WEEK);

    /// The number stored in the database. 2 and 3 were "weekdays" and
    /// "weekly on the start day" before days could be chosen.
    pub fn code(self) -> i64 {
        match self {
            Repeat::Never => 0,
            Repeat::Daily => 1,
            Repeat::Monthly => 4,
            Repeat::Weekly(days) => 128 | i64::from(days.0),
        }
    }

    pub fn from_code(code: i64, anchor: NaiveDate) -> Self {
        match code {
            1 => Repeat::Daily,
            2 => Repeat::WEEKDAYS,
            3 => Repeat::Weekly(DaySet::only(anchor.weekday())),
            4 => Repeat::Monthly,
            129..=255 => Repeat::Weekly(DaySet((code & 127) as u8)),
            _ => Repeat::Never,
        }
    }

    /// Whether a series that starts on `anchor` has an occurrence on `day`.
    pub fn occurs_on(self, anchor: NaiveDate, day: NaiveDate) -> bool {
        if day < anchor {
            return false;
        }
        match self {
            Repeat::Never => day == anchor,
            Repeat::Daily => true,
            Repeat::Weekly(days) => days.contains(day.weekday()),
            // The 31st falls on the last day of shorter months.
            Repeat::Monthly => day.day() == anchor.day().min(days_in_month(day)),
        }
    }

    /// The first occurrence strictly after `day`.
    pub fn next_after(self, anchor: NaiveDate, day: NaiveDate) -> Option<NaiveDate> {
        if self == Repeat::Never {
            return None;
        }
        let from = day.succ_opt()?.max(anchor);
        from.iter_days()
            .take(32)
            .find(|d| self.occurs_on(anchor, *d))
    }

    /// The first occurrence of a series starting on `day`, which is later
    /// than `day` when that is not one of the chosen weekdays.
    pub fn first_from(self, day: NaiveDate) -> NaiveDate {
        if self.occurs_on(day, day) {
            day
        } else {
            self.next_after(day, day).unwrap_or(day)
        }
    }
}

impl fmt::Display for Repeat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let days = match self {
            Repeat::Never => return f.write_str("Never"),
            Repeat::Daily => return f.write_str("Every day"),
            Repeat::Monthly => return f.write_str("Monthly"),
            Repeat::Weekly(days) if *days == DaySet::WORK_WEEK => return f.write_str("Weekdays"),
            Repeat::Weekly(days) => DaySet::WEEK.into_iter().filter(|d| days.contains(*d)),
        };
        // `Weekday` prints as "Mon", "Tue" and so on.
        let names: Vec<_> = days.map(|d| d.to_string()).collect();
        match names.len() {
            7 => f.write_str("Every day"),
            _ => write!(f, "Every {}", names.join(", ")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Priority {
    #[default]
    None,
    Low,
    Medium,
    High,
}

impl Priority {
    pub const ALL: [Priority; 4] = [
        Priority::None,
        Priority::Low,
        Priority::Medium,
        Priority::High,
    ];

    pub fn code(self) -> i64 {
        self as i64
    }

    pub fn from_code(code: i64) -> Self {
        Self::ALL
            .into_iter()
            .find(|p| p.code() == code)
            .unwrap_or_default()
    }
}

impl fmt::Display for Priority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Priority::None => "None",
            Priority::Low => "Low",
            Priority::Medium => "Medium",
            Priority::High => "High",
        })
    }
}

/// Which desktop notifications to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Notify {
    /// Off silences the other two without forgetting them.
    pub on: bool,
    pub deadlines: bool,
    pub reviews: bool,
}

impl Notify {
    pub fn wants_deadlines(self) -> bool {
        self.on && self.deadlines
    }

    pub fn wants_reviews(self) -> bool {
        self.on && self.reviews
    }
}

/// The time of a deadline and how many minutes before it to remind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Alarm {
    pub time: Option<NaiveTime>,
    pub remind: Option<u32>,
}

pub const REMIND_CHOICES: [Option<u32>; 8] = [
    None,
    Some(0),
    Some(5),
    Some(15),
    Some(30),
    Some(60),
    Some(120),
    Some(24 * 60),
];

pub fn remind_label(minutes: Option<u32>) -> String {
    match minutes {
        None => "Off".into(),
        Some(0) => "On time".into(),
        Some(60) => "1 hour".into(),
        Some(1440) => "1 day".into(),
        Some(m) if m % 60 == 0 => format!("{} hours", m / 60),
        Some(m) => format!("{m} min"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub id: i64,
    pub name: String,
}

/// A part of a task, ticked off on its own.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Step {
    pub title: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    /// 0 until saved.
    pub id: i64,
    pub title: String,
    pub date: NaiveDate,
    /// Start of the recurring series. Moving one occurrence changes `date`
    /// but not `anchor`, so the next one still lands on schedule.
    pub anchor: NaiveDate,
    pub project: Option<i64>,
    pub priority: Priority,
    pub repeat: Repeat,
    pub done: bool,
    /// The occurrence created when this one was completed.
    pub next: Option<i64>,
    pub alarm: Alarm,
    pub notes: String,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// 0 until saved.
    pub id: i64,
    pub title: String,
    pub date: NaiveDate,
    /// `None` means all day.
    pub time: Option<(NaiveTime, NaiveTime)>,
    /// Minutes before the start.
    pub remind: Option<u32>,
    pub repeat: Repeat,
}

impl Event {
    pub fn occurs_on(&self, day: NaiveDate) -> bool {
        self.repeat.occurs_on(self.date, day)
    }
}

/// Where a developer's piece of work stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    NotStarted,
    InProgress,
    InReview,
    Testing,
    Done,
}

impl Status {
    pub const ALL: [Status; 5] = [
        Status::NotStarted,
        Status::InProgress,
        Status::InReview,
        Status::Testing,
        Status::Done,
    ];

    pub fn code(self) -> i64 {
        self as i64
    }

    pub fn from_code(code: i64) -> Self {
        Self::ALL
            .into_iter()
            .find(|s| s.code() == code)
            .unwrap_or_default()
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Status::NotStarted => "Not started",
            Status::InProgress => "In progress",
            Status::InReview => "In review",
            Status::Testing => "Testing",
            Status::Done => "Done",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// 0 until saved.
    pub id: i64,
    pub name: String,
    /// Email or GitLab username, empty if not given.
    pub contact: String,
    /// The address of their timesheet, empty if not given.
    pub timesheet: String,
}

/// Something a developer is working on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Work {
    /// 0 until saved.
    pub id: i64,
    pub member: i64,
    pub title: String,
    pub status: Status,
    pub due: NaiveDate,
    /// The date first agreed, kept so that slips stay visible.
    pub first_due: NaiveDate,
    /// What is in the way, and since when.
    pub blocker: Option<(String, NaiveDate)>,
    pub alarm: Alarm,
    /// When it was marked done.
    pub finished: Option<NaiveDate>,
    pub feature: Option<i64>,
    /// Such as "AB-101", empty if not given.
    pub ticket: String,
    /// When it is planned to begin, or first got under way.
    pub begins: Option<NaiveDate>,
    /// What has to be done first.
    pub waits: Vec<Wait>,
}

/// Something that work waits for. It may have been deleted since.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Wait {
    Work(i64),
    Feature(i64),
}

/// Where a feature is delivered to, in order.
pub const STAGES: [&str; 3] = ["Dev", "Stage", "Prod"];

/// Something several developers deliver together.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Feature {
    /// 0 until saved.
    pub id: i64,
    pub name: String,
    /// Requirements, plans, designs and so on, as Markdown.
    pub notes: String,
    /// When it is expected on each of `STAGES`.
    pub dates: [Option<NaiveDate>; 3],
    /// The dates first agreed, kept so that slips stay visible.
    pub first: [Option<NaiveDate>; 3],
    /// When it got to each stage.
    pub delivered: [Option<NaiveDate>; 3],
    /// Its epic in Jira, empty if not given.
    pub epic: String,
    /// Web pages, empty if not given.
    pub design: String,
    pub document: String,
    /// Finished with, and out of the way.
    pub archived: bool,
}

impl Feature {
    /// The first stage still to come that has a date.
    pub fn next(&self) -> Option<(usize, NaiveDate)> {
        (0..STAGES.len())
            .filter(|&at| self.delivered[at].is_none())
            .find_map(|at| Some((at, self.dates[at]?)))
    }
}

/// How far a date is from the one agreed, if it is.
pub fn slip_text(day: NaiveDate, agreed: NaiveDate) -> Option<String> {
    let days = (day - agreed).num_days();
    let unit = if days.abs() == 1 { "day" } else { "days" };
    match days {
        0 => None,
        1.. => Some(format!("{days} {unit} later")),
        _ => Some(format!("{} {unit} earlier", -days)),
    }
}

impl Work {
    pub fn is_late(&self, today: NaiveDate) -> bool {
        self.status != Status::Done && self.due < today
    }
}

/// Something agreed in a 1:1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    /// 0 until saved.
    pub id: i64,
    pub member: i64,
    pub title: String,
    /// For the mentor to do, rather than the developer.
    pub mine: bool,
    pub due: NaiveDate,
    pub done: bool,
    pub alarm: Alarm,
    pub finished: Option<NaiveDate>,
}

/// What was discussed in a 1:1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// 0 until saved.
    pub id: i64,
    pub member: i64,
    pub date: NaiveDate,
    pub text: String,
}

/// How much of a day someone is away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DayPart {
    #[default]
    Full,
    Morning,
    Afternoon,
}

impl DayPart {
    pub const ALL: [DayPart; 3] = [DayPart::Full, DayPart::Morning, DayPart::Afternoon];

    pub fn code(self) -> i64 {
        self as i64
    }

    pub fn from_code(code: i64) -> Self {
        Self::ALL
            .into_iter()
            .find(|p| p.code() == code)
            .unwrap_or_default()
    }

    /// As in "Away that morning".
    pub fn noun(self) -> &'static str {
        match self {
            DayPart::Full => "day",
            DayPart::Morning => "morning",
            DayPart::Afternoon => "afternoon",
        }
    }
}

/// Days a developer is away.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leave {
    /// 0 until saved.
    pub id: i64,
    pub member: i64,
    pub first: NaiveDate,
    /// The last day away, the same as `first` for a single day.
    pub last: NaiveDate,
    /// Always `Full` for more than one day.
    pub part: DayPart,
    pub note: String,
}

impl Leave {
    pub fn covers(&self, day: NaiveDate) -> bool {
        (self.first..=self.last).contains(&day)
    }

    /// The days in words.
    pub fn days(&self, today: NaiveDate) -> String {
        let first = day_text(self.first, today);
        match self.part {
            _ if self.last != self.first => format!("{first} to {}", day_text(self.last, today)),
            DayPart::Full => first,
            part => format!("{first}, {}", part.noun()),
        }
    }

    /// Whether they are away now or will be, in words.
    pub fn away_text(&self, today: NaiveDate) -> String {
        match self.part {
            _ if !self.covers(today) => format!("Away {}", self.days(today)),
            _ if self.last > today => format!("Away until {}", day_text(self.last, today)),
            DayPart::Full => "Away today".into(),
            part => format!("Away this {}", part.noun()),
        }
    }
}

/// A date with its year only when that is not this one.
pub fn day_text(day: NaiveDate, today: NaiveDate) -> String {
    if day.year() == today.year() {
        day.format("%a %-d %b").to_string()
    } else {
        day.format("%a %-d %b %Y").to_string()
    }
}

/// A due date in words, relative to today when it is close or missed.
pub fn due_text(due: NaiveDate, today: NaiveDate) -> String {
    match (due - today).num_days() {
        0 => "Due today".into(),
        1 => "Due tomorrow".into(),
        -1 => "1 day late".into(),
        days if days < 0 => format!("{} days late", -days),
        _ if due.year() == today.year() => due.format("Due %a %-d %b").to_string(),
        _ => due.format("Due %a %-d %b %Y").to_string(),
    }
}

/// Splits a leading ticket such as "AB-101" off a merge request title.
pub fn split_ticket(title: &str) -> (Option<&str>, &str) {
    let title = title.trim();
    let end = title
        .find(|c: char| c.is_whitespace() || c == ':')
        .unwrap_or(title.len());
    let (ticket, rest) = title.split_at(end);
    let rest = rest.trim_start_matches(|c: char| c.is_whitespace() || ":|-".contains(c));
    if is_ticket(ticket) && !rest.is_empty() {
        (Some(ticket), rest)
    } else {
        (None, title)
    }
}

fn is_ticket(text: &str) -> bool {
    text.split_once('-').is_some_and(|(key, number)| {
        key.starts_with(|c: char| c.is_ascii_uppercase())
            && key
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            && !number.is_empty()
            && number.chars().all(|c| c.is_ascii_digit())
    })
}

/// Reads a typed ticket such as "ab-101", or the address of its page.
pub fn ticket_id(typed: &str) -> Option<String> {
    let path = typed.trim().split(['?', '#']).next()?;
    let id = path.trim_end_matches('/').rsplit('/').next()?;
    let id = id.to_ascii_uppercase();
    is_ticket(&id).then_some(id)
}

pub fn blocked_text(since: NaiveDate, today: NaiveDate) -> String {
    match (today - since).num_days() {
        ..=0 => "Blocked since today".into(),
        1 => "Blocked for 1 day".into(),
        days => format!("Blocked for {days} days"),
    }
}

pub fn first_of_month(day: NaiveDate) -> NaiveDate {
    day - Days::new(day.day0() as u64)
}

pub fn days_in_month(day: NaiveDate) -> u32 {
    let next = first_of_month(day) + chrono::Months::new(1);
    (next - Days::new(1)).day()
}

/// The Monday on or before `day`.
pub fn week_start(day: NaiveDate) -> NaiveDate {
    day - Days::new(day.weekday().num_days_from_monday() as u64)
}

/// Whole Monday-to-Sunday weeks covering the month that contains `day`.
pub fn month_weeks(day: NaiveDate) -> Vec<[NaiveDate; 7]> {
    let first = first_of_month(day);
    let last = first + Days::new(days_in_month(day) as u64 - 1);
    let mut start = week_start(first);
    let mut weeks = Vec::new();
    while start <= last {
        weeks.push(std::array::from_fn(|i| start + Days::new(i as u64)));
        start = start + Days::new(7);
    }
    weeks
}

/// Events that overlap in time, split into side-by-side lanes.
#[derive(Debug, PartialEq, Eq)]
pub struct Cluster {
    /// Minutes since midnight.
    pub start: u32,
    /// Indices into the input, each lane in time order.
    pub lanes: Vec<Vec<usize>>,
}

/// Groups `(start, end)` spans, sorted by start, so that only events that
/// really overlap have to share the width.
pub fn lay_out(spans: &[(u32, u32)]) -> Vec<Cluster> {
    let mut clusters: Vec<Cluster> = Vec::new();
    let mut busy_until = 0;
    for (i, &(start, end)) in spans.iter().enumerate() {
        match clusters.last_mut() {
            Some(cluster) if start < busy_until => {
                let free = cluster
                    .lanes
                    .iter_mut()
                    .find(|lane| lane.last().is_none_or(|&last| spans[last].1 <= start));
                match free {
                    Some(lane) => lane.push(i),
                    None => cluster.lanes.push(vec![i]),
                }
            }
            _ => clusters.push(Cluster {
                start,
                lanes: vec![vec![i]],
            }),
        }
        busy_until = busy_until.max(end);
    }
    clusters
}

/// Accepts "9", "930", "09:30" and "9.30".
pub fn parse_time(input: &str) -> Option<NaiveTime> {
    let input = input.trim();
    if input.is_empty() || !input.is_ascii() {
        return None;
    }
    let (h, m) = match input.split_once([':', '.']) {
        Some(parts) => parts,
        None if input.len() > 2 => input.split_at(input.len() - 2),
        None => (input, "0"),
    };
    NaiveTime::from_hms_opt(h.parse().ok()?, m.parse().ok()?, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn monthly_clamps_to_short_months_and_recovers() {
        let anchor = d("2027-01-31");
        let feb = Repeat::Monthly.next_after(anchor, anchor).unwrap();
        assert_eq!(feb, d("2027-02-28"));
        assert_eq!(
            Repeat::Monthly.next_after(anchor, feb),
            Some(d("2027-03-31"))
        );
        assert_eq!(
            Repeat::Monthly.next_after(anchor, d("2028-01-31")),
            Some(d("2028-02-29"))
        );
    }

    #[test]
    fn weekdays_skip_the_weekend_and_never_ends() {
        let fri = d("2026-12-18");
        assert_eq!(Repeat::WEEKDAYS.next_after(fri, fri), Some(d("2026-12-21")));
        assert_eq!(Repeat::Never.next_after(fri, fri), None);
        assert!(!Repeat::Daily.occurs_on(fri, d("2026-12-17")));
    }

    #[test]
    fn chosen_weekdays_repeat_and_read_well() {
        let mon_wed = Repeat::Weekly(DaySet::only(Weekday::Mon).toggled(Weekday::Wed));
        let sunday = d("2026-12-20");
        assert_eq!(mon_wed.first_from(sunday), d("2026-12-21"));
        assert_eq!(
            mon_wed.next_after(sunday, d("2026-12-21")),
            Some(d("2026-12-23"))
        );
        assert_eq!(
            mon_wed.next_after(sunday, d("2026-12-23")),
            Some(d("2026-12-28"))
        );
        assert_eq!(mon_wed.to_string(), "Every Mon, Wed");
        assert_eq!(Repeat::WEEKDAYS.to_string(), "Weekdays");

        let one = DaySet::only(Weekday::Mon);
        assert_eq!(one.toggled(Weekday::Mon), one, "never empty");
    }

    #[test]
    fn repeats_are_stored_and_old_ones_still_load() {
        let friday = d("2026-12-18");
        let weekly = Repeat::Weekly(DaySet::only(Weekday::Fri));
        for repeat in [
            Repeat::Never,
            Repeat::Daily,
            Repeat::Monthly,
            Repeat::WEEKDAYS,
            weekly,
        ] {
            assert_eq!(Repeat::from_code(repeat.code(), friday), repeat);
        }
        assert_eq!(Repeat::from_code(2, friday), Repeat::WEEKDAYS);
        assert_eq!(Repeat::from_code(3, friday), weekly);
    }

    #[test]
    fn due_dates_read_relative_to_today() {
        let today = d("2026-12-20");
        for (due, expected) in [
            ("2026-12-17", "3 days late"),
            ("2026-12-19", "1 day late"),
            ("2026-12-20", "Due today"),
            ("2026-12-21", "Due tomorrow"),
            ("2026-12-25", "Due Fri 25 Dec"),
            ("2027-01-04", "Due Mon 4 Jan 2027"),
        ] {
            assert_eq!(due_text(d(due), today), expected);
        }
    }

    #[test]
    fn tickets_are_split_from_titles() {
        for (title, expected) in [
            ("AB-101: Add tab", (Some("AB-101"), "Add tab")),
            ("AB-1 | Add tab", (Some("AB-1"), "Add tab")),
            ("Checkout | Add", (None, "Checkout | Add")),
            ("One-Way: add field", (None, "One-Way: add field")),
            ("AB-12", (None, "AB-12")),
            ("", (None, "")),
        ] {
            assert_eq!(split_ticket(title), expected);
        }
    }

    #[test]
    fn month_grid_covers_every_day_in_whole_weeks() {
        for m in 0..36 {
            let day = d("2026-01-15") + chrono::Months::new(m);
            let weeks = month_weeks(day);
            assert!((4..=6).contains(&weeks.len()));
            let inside = weeks
                .iter()
                .flatten()
                .filter(|x| x.month() == day.month() && x.year() == day.year())
                .count();
            assert_eq!(inside as u32, days_in_month(day));
            assert!(weeks.iter().all(|w| w[0].weekday() == Weekday::Mon));
        }
    }

    #[test]
    fn only_overlapping_events_share_the_width() {
        // 9-11 overlaps 10-12; 11-12 fits back under the first; 13-14 is alone.
        let clusters = lay_out(&[(540, 660), (600, 720), (660, 720), (780, 840)]);
        assert_eq!(
            clusters,
            [
                Cluster {
                    start: 540,
                    lanes: vec![vec![0, 2], vec![1]]
                },
                Cluster {
                    start: 780,
                    lanes: vec![vec![3]]
                },
            ]
        );
        // Back to back is not an overlap.
        assert_eq!(lay_out(&[(0, 60), (60, 120)]).len(), 2);
    }

    #[test]
    fn times_parse_loosely_but_not_wrongly() {
        let t = |h, m| NaiveTime::from_hms_opt(h, m, 0);
        assert_eq!(parse_time("9"), t(9, 0));
        assert_eq!(parse_time("930"), t(9, 30));
        assert_eq!(parse_time(" 11:05 "), t(11, 5));
        for bad in ["", "25", "9:75", "abc", "é1", ":"] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
    }
}
