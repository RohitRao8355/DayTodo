//! Desktop notifications: deadlines, events and review requests.

use crate::app::REFRESH_MINUTES;
use crate::db::Db;
use crate::gitlab::{self, Config, Fetched};
use crate::model::*;
use chrono::{Days, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta};
use std::path::Path;
#[cfg(not(windows))]
use std::process::Command;

/// How long after the deadline a reminder is still worth showing, for example
/// when the computer was asleep.
const GRACE: TimeDelta = TimeDelta::minutes(15);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    /// Changes with the deadline, so moving an item sets its reminder again.
    pub key: String,
    pub title: String,
    pub body: String,
}

fn reminder(
    (kind, id): (&str, i64),
    title: &str,
    what: &str,
    (day, alarm): (NaiveDate, Alarm),
    now: NaiveDateTime,
) -> Option<Reminder> {
    let at = day.and_time(alarm.time?);
    let before = alarm.remind?;
    if now < at - TimeDelta::minutes(before.into()) || now >= at + GRACE {
        return None;
    }
    // Rounded up, so a check seconds after the mark still says "30 minutes".
    let left = ((at - now).num_seconds() + 59).div_euclid(60);
    let left = match left {
        ..=0 => "now".to_owned(),
        1 => "in 1 minute".to_owned(),
        2..=59 => format!("in {left} minutes"),
        60..=119 => "in about 1 hour".to_owned(),
        _ => format!("in about {} hours", (left + 30) / 60),
    };
    let date = if day == now.date() {
        String::new()
    } else {
        day.format(" on %a %-d %b").to_string()
    };
    Some(Reminder {
        key: format!("{kind} {id} {at} {before}"),
        title: title.to_owned(),
        body: format!("{what} at {}{date}, {left}", at.format("%H:%M")),
    })
}

/// Everything that should be showing a reminder at this moment.
pub fn due(db: &Db, now: NaiveDateTime) -> rusqlite::Result<Vec<Reminder>> {
    let mut found = Vec::new();
    for t in db.tasks()?.iter().filter(|t| !t.done) {
        found.extend(reminder(
            ("task", t.id),
            &t.title,
            "Task due",
            (t.date, t.alarm),
            now,
        ));
    }
    for e in db.events()? {
        let alarm = Alarm {
            time: e.time.map(|t| t.0),
            remind: e.remind,
        };
        // Reminders reach one day ahead; yesterday covers the minutes after midnight.
        for day in (now.date() - Days::new(1)).iter_days().take(3) {
            if e.occurs_on(day) {
                found.extend(reminder(
                    ("event", e.id),
                    &e.title,
                    "Starts",
                    (day, alarm),
                    now,
                ));
            }
        }
    }
    let members = db.members()?;
    let name = |id| {
        let member = members.iter().find(|m| m.id == id);
        member.map_or("Developer", |m| m.name.as_str())
    };
    for w in db.work()?.iter().filter(|w| w.status != Status::Done) {
        let what = format!("{}: work due", name(w.member));
        found.extend(reminder(
            ("work", w.id),
            &w.title,
            &what,
            (w.due, w.alarm),
            now,
        ));
    }
    for a in db.actions()?.iter().filter(|a| !a.done) {
        let what = format!("1:1 with {}: due", name(a.member));
        found.extend(reminder(
            ("action", a.id),
            &a.title,
            &what,
            (a.due, a.alarm),
            now,
        ));
    }
    Ok(found)
}

/// Shows reminders that have not been shown yet. Safe to run from the window
/// and the background timer at once: each one is claimed in the database first.
pub fn run(
    db: &Db,
    now: NaiveDateTime,
    show: impl Fn(&Reminder) -> Result<(), String>,
) -> Result<(), String> {
    for reminder in due(db, now).map_err(|e| e.to_string())? {
        if db
            .claim_reminder(&reminder.key, now)
            .map_err(|e| e.to_string())?
            && let Err(error) = show(&reminder)
        {
            // Let the next check try again.
            db.release_reminder(&reminder.key)
                .map_err(|e| e.to_string())?;
            return Err(error);
        }
    }
    Ok(())
}

/// Shows due reminders, then new review requests if GitLab is connected.
pub fn check(path: &Path, gitlab: Option<&Path>) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    let mut db = Db::open(path)?;
    let now = chrono::Local::now();
    let notify = db.notify().map_err(|e| e.to_string())?;
    // Deadlines first: they must not wait for a slow network.
    if notify.wants_deadlines() {
        run(&db, now.naive_local(), show)?;
    }
    if !notify.wants_reviews() {
        return Ok(());
    }

    let Some(config) = gitlab.map(Config::load).transpose()?.flatten() else {
        return Ok(());
    };
    // A little under the interval, so a check on the minute is never just early.
    let interval = REFRESH_MINUTES as i64 * 60 - 10;
    if !db
        .claim_review_check(now.timestamp(), interval)
        .map_err(|e| e.to_string())?
    {
        return Ok(());
    }
    let members = db.members().map_err(|e| e.to_string())?;
    let fetched = gitlab::fetch(&config, &members)?;
    announce(&mut db, &config.url, &fetched, show)
}

pub fn announce(
    db: &mut Db,
    server: &str,
    fetched: &Fetched,
    show: impl Fn(&Reminder) -> Result<(), String>,
) -> Result<(), String> {
    let members = db.members().map_err(|e| e.to_string())?;
    let mut result = Ok(());
    for review in db.new_reviews(server, fetched).map_err(|e| e.to_string())? {
        let name = members
            .iter()
            .find(|m| m.id == review.member)
            .map_or("A developer", |m| m.name.as_str());
        let shown = show(&Reminder {
            key: review.url.clone(),
            title: format!("{name} requests your review"),
            body: format!("{}\n{}", review.title, review.reference),
        });
        if shown.is_err() {
            // Still new at the next check.
            db.forget_review(&review.url).map_err(|e| e.to_string())?;
            result = shown;
        }
    }
    result
}

pub fn test() -> Result<(), String> {
    show(&Reminder {
        key: String::new(),
        title: "Dayboard notifications work".into(),
        body: "Reminders and review requests will look like this.".into(),
    })
}

#[cfg(not(any(windows, target_os = "macos")))]
fn show(reminder: &Reminder) -> Result<(), String> {
    // The body is read as markup.
    let body = reminder
        .body
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    finished(
        Command::new("notify-send")
            .args(["--app-name=Dayboard", "--icon=dayboard"])
            .args(["--hint=string:desktop-entry:dayboard", "--"])
            .args([&reminder.title, &body]),
    )
}

#[cfg(target_os = "macos")]
fn show(reminder: &Reminder) -> Result<(), String> {
    // The texts are passed as arguments, never as part of the script.
    finished(
        Command::new("osascript")
            .args(["-e", "on run argv"])
            .args([
                "-e",
                "display notification (item 2 of argv) with title (item 1 of argv)",
            ])
            .args(["-e", "end run", "--"])
            .args([&reminder.title, &reminder.body]),
    )
}

#[cfg(windows)]
fn show(reminder: &Reminder) -> Result<(), String> {
    use tauri_winrt_notification::Toast;
    // Windows only shows toasts for registered apps, and a single downloaded
    // file is not one, so these appear under PowerShell's name.
    Toast::new(Toast::POWERSHELL_APP_ID)
        .title(&reminder.title)
        .text1(&reminder.body)
        .show()
        .map_err(|e| format!("the notification could not be shown: {e}"))
}

#[cfg(not(windows))]
fn finished(command: &mut Command) -> Result<(), String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let status = command
        .status()
        .map_err(|e| format!("{name} could not run: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{name} failed: {status}"))
    }
}

/// "at 17:00, reminder 30 min before", or `None` without a time.
pub fn describe(time: Option<NaiveTime>, remind: Option<u32>) -> Option<String> {
    let time = time?.format("at %H:%M");
    Some(match remind {
        None => time.to_string(),
        Some(0) => format!("{time}, reminder on time"),
        Some(minutes) => format!("{time}, reminder {} before", remind_label(Some(minutes))),
    })
}
