//! Desktop notifications: deadlines, events and review requests.

use crate::app::REFRESH_MINUTES;
use crate::db::Db;
use crate::gitlab::{self, Config, Fetched};
use crate::model::*;
use chrono::{Days, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta};
use std::collections::HashMap;
use std::path::Path;
#[cfg(not(windows))]
use std::process::Command;

/// How long after the deadline a reminder is still worth showing, for example
/// when the computer was asleep.
const GRACE: TimeDelta = TimeDelta::minutes(15);

/// A snoozed reminder was asked for, so it waits longer for the computer.
const SNOOZE_GRACE: TimeDelta = TimeDelta::days(1);

/// Between an item's key and the time it was snoozed to.
const SNOOZED: &str = " snoozed to ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    /// The item's kind and id, or a merge request's address, so a click can open
    /// it. Changes with the deadline, so moving an item sets its reminder again.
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
    snoozed: &HashMap<String, NaiveDateTime>,
) -> Option<Reminder> {
    let at = day.and_time(alarm.time?);
    let before = alarm.remind?;
    let mut key = format!("{kind} {id} {at} {before}");
    if let Some(until) = snoozed
        .get(&key)
        .filter(|until| now < **until + SNOOZE_GRACE)
    {
        if now < *until {
            return None;
        }
        key = format!("{key}{SNOOZED}{until}");
    } else if now < at - TimeDelta::minutes(before.into()) || now >= at + GRACE {
        return None;
    }
    // Rounded up, so a check seconds after the mark still says "30 minutes".
    let left = ((at - now).num_seconds() + 59).div_euclid(60);
    let left = match left {
        ..=-60 => format!("about {} hours ago", (30 - left) / 60),
        ..=-2 => format!("{} minutes ago", -left),
        -1 => "1 minute ago".to_owned(),
        0 => "now".to_owned(),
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
        key,
        title: title.to_owned(),
        body: format!("{what} at {}{date}, {left}", at.format("%H:%M")),
    })
}

/// Everything that should be showing a reminder at this moment.
pub fn due(db: &Db, now: NaiveDateTime) -> rusqlite::Result<Vec<Reminder>> {
    let snoozed = db.snoozed()?;
    let mut found = Vec::new();
    for t in db.tasks()?.iter().filter(|t| !t.done) {
        found.extend(reminder(
            ("task", t.id),
            &t.title,
            "Task due",
            (t.date, t.alarm),
            now,
            &snoozed,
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
                    &snoozed,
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
            &snoozed,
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
            &snoozed,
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
    // A failed backup must not hold up the reminders.
    if let Err(error) = db.back_up(&crate::db::backup_dir(path), now.naive_local()) {
        eprintln!("dayboard: {error}");
    }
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
    let fetched = gitlab::fetch(&config, &members, gitlab::Scope::New)?;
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
    // With nothing to open or snooze, nobody has to wait for a click.
    #[cfg(target_os = "linux")]
    if !reminder.key.is_empty() {
        return interactive::start(reminder);
    }
    let body = markup(&reminder.body);
    finished(
        Command::new("notify-send")
            .args(["--app-name=Dayboard", "--icon=dayboard"])
            .args(["--hint=string:desktop-entry:dayboard", "--"])
            .args([&reminder.title, &body]),
    )
}

/// The body of a Linux notification is read as markup.
#[cfg(not(any(windows, target_os = "macos")))]
fn markup(body: &str) -> String {
    body.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Notifications that can be clicked or snoozed. Somebody has to wait for that,
/// longer than the timer or the window may live, so each gets its own process.
#[cfg(target_os = "linux")]
pub mod interactive {
    use super::{Reminder, SNOOZED, markup};
    use crate::app::Kind;
    use crate::db::Db;
    use crate::link::Request;
    use chrono::{Local, TimeDelta};
    use std::collections::HashMap;
    use std::path::Path;
    use std::process::Command;
    use std::time::Duration;
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::Value;

    pub const ARGUMENT: &str = "--notify";

    /// As hexadecimal, because systemd would expand a `$` in a title.
    pub fn pack(reminder: &Reminder) -> String {
        let parts = [&reminder.key, &reminder.title, &reminder.body];
        let text = serde_json::to_vec(&parts).unwrap_or_default();
        text.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    pub fn unpack(packed: &str) -> Option<Reminder> {
        let bytes: Option<Vec<u8>> = (0..packed.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(packed.get(at..at + 2)?, 16).ok())
            .collect();
        let [key, title, body] = serde_json::from_slice(&bytes?).ok()?;
        Some(Reminder { key, title, body })
    }

    pub fn start(reminder: &Reminder) -> Result<(), String> {
        let program = std::env::current_exe().map_err(|e| e.to_string())?;
        // After an update, the new version is at the same place.
        let program = program.to_string_lossy();
        let program = program.strip_suffix(" (deleted)").unwrap_or(&program);
        let packed = pack(reminder);
        let alone = Command::new("systemd-run")
            .args(["--user", "--collect", "--quiet", "--slice=app.slice"])
            // Leaves a browser that this opened running.
            .args(["--property=KillMode=process", "--"])
            .args([program, ARGUMENT, &packed])
            .status();
        if alone.is_ok_and(|status| status.success()) {
            return Ok(());
        }
        let mut child = Command::new(program)
            .args([ARGUMENT, &packed])
            .spawn()
            .map_err(|e| format!("the notification could not be shown: {e}"))?;
        std::thread::spawn(move || child.wait());
        Ok(())
    }

    /// Shows it and waits for an answer. Returns what the window should open.
    pub fn run(database: &Path, packed: &str) -> Result<Option<Request>, String> {
        let reminder = unpack(packed).ok_or("the notification could not be read")?;
        let db = Db::open(database)?;
        match ask(&reminder) {
            Ok(answer) => act(&db, &reminder.key, &answer),
            Err(error) => {
                // Lets the next check try again.
                db.release_reminder(&reminder.key)
                    .and_then(|()| db.forget_review(&reminder.key))
                    .map_err(|e| e.to_string())?;
                Err(format!("the notification could not be shown: {error}"))
            }
        }
    }

    pub fn act(db: &Db, key: &str, answer: &str) -> Result<Option<Request>, String> {
        if let Ok(minutes) = answer.parse() {
            let item = key.split(SNOOZED).next().unwrap_or(key);
            let until = Local::now().naive_local() + TimeDelta::minutes(minutes);
            db.snooze(item, until).map_err(|e| e.to_string())?;
        } else if answer == "default" {
            if is_link(key) {
                crate::gitlab::open(key)
                    .map_err(|e| format!("the browser could not be opened: {e}"))?;
            } else {
                return Ok(target(key));
            }
        }
        Ok(None)
    }

    fn is_link(key: &str) -> bool {
        key.starts_with("http")
    }

    fn target(key: &str) -> Option<Request> {
        let mut parts = key.split(' ');
        let kind = match parts.next()? {
            "task" => Kind::Task,
            "event" => Kind::Event,
            "work" => Kind::Work,
            "action" => Kind::Action,
            _ => return None,
        };
        Some(Request::Open(kind, parts.next()?.parse().ok()?))
    }

    /// The chosen button, or nothing if it was dismissed.
    fn ask(reminder: &Reminder) -> zbus::Result<String> {
        const NAME: &str = "org.freedesktop.Notifications";
        let bus = Connection::session()?;
        let server = Proxy::new(&bus, NAME, "/org/freedesktop/Notifications", NAME)?;
        // Before it is shown, so that a quick click is not missed.
        let signals = server.receive_all_signals()?;
        // "default" is a click on the notification itself.
        let mut buttons = vec!["default", "Open"];
        if !is_link(&reminder.key) {
            buttons.extend(["10", "Snooze 10 min", "60", "Snooze 1 hour"]);
        }
        let hints = HashMap::from([("desktop-entry", Value::from("dayboard"))]);
        let shown: u32 = server.call(
            "Notify",
            &(
                "Dayboard",
                0u32,
                "dayboard",
                &reminder.title,
                markup(&reminder.body),
                buttons,
                hints,
                -1i32,
            ),
        )?;
        // One nobody looks at must not wait for ever.
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(24 * 60 * 60));
            std::process::exit(0);
        });
        for signal in signals {
            let header = signal.header();
            match header.member().map(|m| m.as_str()) {
                Some("ActionInvoked") => {
                    let (id, button): (u32, String) = signal.body().deserialize()?;
                    if id == shown {
                        return Ok(button);
                    }
                }
                Some("NotificationClosed") => {
                    let (id, _): (u32, u32) = signal.body().deserialize()?;
                    if id == shown {
                        break;
                    }
                }
                _ => {}
            }
        }
        Ok(String::new())
    }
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
