//! SQLite storage. Dates are ISO text, times are "HH:MM".

use crate::gitlab::{Fetched, Review};
use crate::model::*;
use crate::style::Look;
use chrono::{NaiveDate, NaiveTime};
use rusqlite::{Connection, OptionalExtension, Result, Row, params, types::Type};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct Db {
    conn: Connection,
}

const SCHEMA: &str = "
CREATE TABLE projects (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL
);
CREATE TABLE tasks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL,
    date TEXT NOT NULL,
    anchor TEXT NOT NULL,
    project INTEGER REFERENCES projects(id) ON DELETE SET NULL,
    priority INTEGER NOT NULL,
    repeat INTEGER NOT NULL,
    done INTEGER NOT NULL,
    next INTEGER REFERENCES tasks(id) ON DELETE SET NULL
);
CREATE TABLE events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL,
    date TEXT NOT NULL,
    start TEXT,
    end TEXT,
    repeat INTEGER NOT NULL
);
PRAGMA user_version = 1;
";

/// Version 2 adds the team. Versions are applied in order and never edited.
const SCHEMA_TEAM: &str = "
CREATE TABLE members (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL
);
CREATE TABLE work (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    member INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    status INTEGER NOT NULL,
    due TEXT NOT NULL,
    first_due TEXT NOT NULL,
    blocker TEXT,
    blocked_since TEXT
);
CREATE TABLE actions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    member INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    mine INTEGER NOT NULL,
    due TEXT NOT NULL,
    done INTEGER NOT NULL
);
PRAGMA user_version = 2;
";

const SCHEMA_CONTACT: &str = "
ALTER TABLE members ADD COLUMN contact TEXT NOT NULL DEFAULT '';
PRAGMA user_version = 3;
";

const SCHEMA_REMINDERS: &str = "
ALTER TABLE tasks ADD COLUMN time TEXT;
ALTER TABLE tasks ADD COLUMN remind INTEGER;
ALTER TABLE events ADD COLUMN remind INTEGER;
ALTER TABLE work ADD COLUMN time TEXT;
ALTER TABLE work ADD COLUMN remind INTEGER;
ALTER TABLE actions ADD COLUMN time TEXT;
ALTER TABLE actions ADD COLUMN remind INTEGER;
CREATE TABLE reminded (key TEXT PRIMARY KEY, at TEXT NOT NULL);
PRAGMA user_version = 4;
";

const SCHEMA_REVIEWS: &str = "
CREATE TABLE review_seen (url TEXT PRIMARY KEY, member INTEGER NOT NULL);
CREATE TABLE review_known (account TEXT PRIMARY KEY);
CREATE TABLE review_check (at INTEGER NOT NULL);
INSERT INTO review_check VALUES (0);
PRAGMA user_version = 5;
";

const SCHEMA_SETTINGS: &str = "
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
PRAGMA user_version = 6;
";

const SCHEMA_NOTES: &str = "
CREATE TABLE notes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    member INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
    date TEXT NOT NULL,
    text TEXT NOT NULL
);
PRAGMA user_version = 7;
";

/// Steps are a JSON list, as they are only ever read with their task.
const SCHEMA_DETAILS: &str = "
ALTER TABLE tasks ADD COLUMN notes TEXT NOT NULL DEFAULT '';
ALTER TABLE tasks ADD COLUMN steps TEXT NOT NULL DEFAULT '[]';
CREATE TABLE snoozed (key TEXT PRIMARY KEY, until INTEGER NOT NULL);
PRAGMA user_version = 8;
";

/// So that reports can tell what was done in a week.
const SCHEMA_FINISHED: &str = "
ALTER TABLE work ADD COLUMN finished TEXT;
ALTER TABLE actions ADD COLUMN finished TEXT;
PRAGMA user_version = 9;
";

const SCHEMA_TIMESHEET: &str = "
ALTER TABLE members ADD COLUMN timesheet TEXT NOT NULL DEFAULT '';
PRAGMA user_version = 10;
";

const SCHEMA_LEAVE: &str = "
CREATE TABLE leave (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    member INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
    first TEXT NOT NULL,
    last TEXT NOT NULL,
    part INTEGER NOT NULL,
    note TEXT NOT NULL
);
PRAGMA user_version = 11;
";

const SCHEMA_FEATURES: &str = "
CREATE TABLE features (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    notes TEXT NOT NULL,
    dev TEXT,
    stage TEXT,
    prod TEXT
);
ALTER TABLE work ADD COLUMN feature INTEGER REFERENCES features(id) ON DELETE SET NULL;
ALTER TABLE work ADD COLUMN ticket TEXT NOT NULL DEFAULT '';
PRAGMA user_version = 12;
";

/// `waits` is a JSON list, as it is only ever read with its work.
const SCHEMA_DELIVERY: &str = "
ALTER TABLE features ADD COLUMN dev_first TEXT;
ALTER TABLE features ADD COLUMN stage_first TEXT;
ALTER TABLE features ADD COLUMN prod_first TEXT;
ALTER TABLE features ADD COLUMN dev_done TEXT;
ALTER TABLE features ADD COLUMN stage_done TEXT;
ALTER TABLE features ADD COLUMN prod_done TEXT;
ALTER TABLE features ADD COLUMN epic TEXT NOT NULL DEFAULT '';
ALTER TABLE features ADD COLUMN design TEXT NOT NULL DEFAULT '';
ALTER TABLE features ADD COLUMN document TEXT NOT NULL DEFAULT '';
ALTER TABLE features ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;
UPDATE features SET dev_first = dev, stage_first = stage, prod_first = prod;
ALTER TABLE work ADD COLUMN begins TEXT;
ALTER TABLE work ADD COLUMN waits TEXT NOT NULL DEFAULT '[]';
PRAGMA user_version = 13;
";

/// How many daily backups are kept.
pub const BACKUPS: usize = 14;

/// The text sizes Settings offers, in percent.
pub const ZOOMS: [u16; 5] = [90, 100, 110, 125, 150];

/// The backups folder next to this database.
pub fn backup_dir(database: &Path) -> PathBuf {
    database.with_file_name("backups")
}

/// The days that have a backup, oldest first. Other files are left out, so
/// that they are never deleted either.
pub fn backups(dir: &Path) -> Vec<NaiveDate> {
    let mut days: Vec<NaiveDate> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|file| {
            let name = file.file_name().into_string().ok()?;
            let day = name.strip_prefix("daytodo-")?.strip_suffix(".db")?;
            day.parse().ok()
        })
        .collect();
    days.sort();
    days
}

/// Normally `~/.local/share/daytodo/daytodo.db` on Linux.
pub fn default_path() -> Option<PathBuf> {
    Some(crate::paths::data()?.join("daytodo.db"))
}

impl Db {
    pub fn open(path: &Path) -> std::result::Result<Self, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        Connection::open(path)
            .and_then(Self::init)
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    #[cfg(test)]
    pub fn memory() -> Self {
        Self::init(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn init(mut conn: Connection) -> Result<Self> {
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        // The window and the reminder timer may open the file together, so take
        // the write lock before looking at the version.
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version < 1 {
            tx.execute_batch(SCHEMA)?;
        }
        if version < 2 {
            tx.execute_batch(SCHEMA_TEAM)?;
        }
        if version < 3 {
            tx.execute_batch(SCHEMA_CONTACT)?;
        }
        if version < 4 {
            tx.execute_batch(SCHEMA_REMINDERS)?;
        }
        if version < 5 {
            tx.execute_batch(SCHEMA_REVIEWS)?;
        }
        if version < 6 {
            tx.execute_batch(SCHEMA_SETTINGS)?;
        }
        if version < 7 {
            tx.execute_batch(SCHEMA_NOTES)?;
        }
        if version < 8 {
            tx.execute_batch(SCHEMA_DETAILS)?;
        }
        if version < 9 {
            tx.execute_batch(SCHEMA_FINISHED)?;
        }
        if version < 10 {
            tx.execute_batch(SCHEMA_TIMESHEET)?;
        }
        if version < 11 {
            tx.execute_batch(SCHEMA_LEAVE)?;
        }
        if version < 12 {
            tx.execute_batch(SCHEMA_FEATURES)?;
        }
        if version < 13 {
            tx.execute_batch(SCHEMA_DELIVERY)?;
        }
        tx.commit()?;
        Ok(Self { conn })
    }

    /// Saves a copy of everything once a day and drops the oldest copies.
    pub fn back_up(
        &self,
        dir: &Path,
        now: chrono::NaiveDateTime,
    ) -> std::result::Result<(), String> {
        let file = |day: NaiveDate| dir.join(format!("daytodo-{day}.db"));
        let today = now.date();
        if file(today).exists() {
            return Ok(());
        }
        // The window and the timer may both get here; only one may write.
        let key = format!("backup {today}");
        if !self.claim_reminder(&key, now).map_err(|e| e.to_string())? {
            return Ok(());
        }
        let copy = || -> std::result::Result<(), Box<dyn std::error::Error>> {
            std::fs::create_dir_all(dir)?;
            // Renamed once complete, so a half-written copy never counts.
            let partial = dir.join("partial.tmp");
            if partial.exists() {
                std::fs::remove_file(&partial)?;
            }
            let target = partial
                .to_str()
                .ok_or("the folder name is not valid text")?;
            self.conn.execute("VACUUM INTO ?1", [target])?;
            std::fs::rename(&partial, file(today))?;
            for day in backups(dir).into_iter().rev().skip(BACKUPS) {
                std::fs::remove_file(file(day))?;
            }
            Ok(())
        };
        copy().map_err(|e| {
            // Lets the next check try again.
            let _ = self.release_reminder(&key);
            format!("the backup in {} failed: {e}", dir.display())
        })
    }

    pub fn projects(&self) -> Result<Vec<Project>> {
        self.conn
            .prepare("SELECT id, name FROM projects ORDER BY id")?
            .query_map([], |r| {
                Ok(Project {
                    id: r.get(0)?,
                    name: r.get(1)?,
                })
            })?
            .collect()
    }

    pub fn tasks(&self) -> Result<Vec<Task>> {
        self.conn
            .prepare(
                "SELECT id, title, date, anchor, project, priority, repeat, done, next, time, remind, notes, steps
                 FROM tasks ORDER BY done, priority DESC, id",
            )?
            .query_map([], |r| {
                Ok(Task {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    date: parsed(r, 2)?,
                    anchor: parsed(r, 3)?,
                    project: r.get(4)?,
                    priority: Priority::from_code(r.get(5)?),
                    repeat: Repeat::from_code(r.get(6)?, parsed(r, 3)?),
                    done: r.get(7)?,
                    next: r.get(8)?,
                    alarm: alarm(r, 9)?,
                    notes: r.get(11)?,
                    steps: serde_json::from_str(&r.get::<_, String>(12)?).map_err(|e| {
                        rusqlite::Error::FromSqlConversionFailure(12, Type::Text, Box::new(e))
                    })?,
                })
            })?
            .collect()
    }

    pub fn events(&self) -> Result<Vec<Event>> {
        self.conn
            .prepare(
                "SELECT id, title, date, start, end, repeat, remind
                 FROM events ORDER BY start IS NOT NULL, start, id",
            )?
            .query_map([], |r| {
                let timed = r.get::<_, Option<String>>(3)?.is_some();
                Ok(Event {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    date: parsed(r, 2)?,
                    time: if timed {
                        Some((parsed_time(r, 3)?, parsed_time(r, 4)?))
                    } else {
                        None
                    },
                    repeat: Repeat::from_code(r.get(5)?, parsed(r, 2)?),
                    remind: r.get(6)?,
                })
            })?
            .collect()
    }

    pub fn add_project(&self, name: &str) -> Result<i64> {
        self.conn
            .execute("INSERT INTO projects (name) VALUES (?1)", [name])?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Tasks in the project are kept, without a project.
    pub fn delete_project(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM projects WHERE id = ?1", [id])
            .map(drop)
    }

    /// Inserts when `id` is 0, otherwise writes the row with that id
    /// (recreating it if it was deleted, which is what undo needs).
    pub fn save_task(&self, t: &Task) -> Result<i64> {
        insert_task(&self.conn, t)
    }

    pub fn delete_task(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM tasks WHERE id = ?1", [id])
            .map(drop)
    }

    /// Marks a task done and, if it repeats, schedules the next occurrence
    /// after both its own date and `today`.
    pub fn complete(&mut self, task: &Task, today: NaiveDate) -> Result<()> {
        let tx = self.conn.transaction()?;
        let next = match task.repeat.next_after(task.anchor, task.date.max(today)) {
            Some(date) => Some(insert_task(
                &tx,
                &Task {
                    id: 0,
                    date,
                    done: false,
                    next: None,
                    // The same steps, to do again.
                    steps: task
                        .steps
                        .iter()
                        .map(|s| Step {
                            done: false,
                            ..s.clone()
                        })
                        .collect(),
                    ..task.clone()
                },
            )?),
            None => None,
        };
        tx.execute(
            "UPDATE tasks SET done = 1, next = ?2 WHERE id = ?1",
            params![task.id, next],
        )?;
        tx.commit()
    }

    /// Reopens a task and withdraws the occurrence that completing it
    /// created, unless that one is already done.
    pub fn reopen(&mut self, task: &Task) -> Result<()> {
        let tx = self.conn.transaction()?;
        if let Some(next) = task.next {
            tx.execute("DELETE FROM tasks WHERE id = ?1 AND done = 0", [next])?;
        }
        tx.execute(
            "UPDATE tasks SET done = 0, next = NULL WHERE id = ?1",
            [task.id],
        )?;
        tx.commit()
    }

    /// Plans a task for that time of its day.
    pub fn set_task_time(&self, id: i64, time: NaiveTime) -> Result<()> {
        self.conn
            .execute(
                "UPDATE tasks SET time = ?2 WHERE id = ?1",
                params![id, time_text(Some(time))],
            )
            .map(drop)
    }

    pub fn move_task(&self, id: i64, date: NaiveDate) -> Result<()> {
        self.conn
            .execute(
                "UPDATE tasks SET date = ?2 WHERE id = ?1",
                params![id, date.to_string()],
            )
            .map(drop)
    }

    pub fn move_overdue(&self, project: Option<i64>, today: NaiveDate) -> Result<()> {
        self.conn
            .execute(
                "UPDATE tasks SET date = ?1
                 WHERE done = 0 AND date < ?1 AND (?2 IS NULL OR project = ?2)",
                params![today.to_string(), project],
            )
            .map(drop)
    }

    pub fn save_event(&self, e: &Event) -> Result<i64> {
        let time = |t: NaiveTime| t.format("%H:%M").to_string();
        self.conn.execute(
            "INSERT OR REPLACE INTO events (id, title, date, start, end, repeat, remind)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                (e.id != 0).then_some(e.id),
                e.title,
                e.date.to_string(),
                e.time.map(|t| time(t.0)),
                e.time.map(|t| time(t.1)),
                e.repeat.code(),
                e.remind,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn delete_event(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM events WHERE id = ?1", [id])
            .map(drop)
    }

    pub fn look(&self) -> Result<Look> {
        let name = setting(&self.conn, "theme")?;
        Ok(name.and_then(|n| Look::from_name(&n)).unwrap_or_default())
    }

    pub fn save_look(&self, look: Look) -> Result<()> {
        set(&self.conn, "theme", look.name())
    }

    /// The folded sections of a developer's page, one per line.
    pub fn folded(&self) -> Result<Vec<String>> {
        let saved = setting(&self.conn, "folded")?.unwrap_or_default();
        Ok(saved.lines().map(str::to_owned).collect())
    }

    pub fn save_folded(&self, folded: &[String]) -> Result<()> {
        set(&self.conn, "folded", &folded.join("\n"))
    }

    /// The text size in percent, one of `ZOOMS`; 100 until changed.
    pub fn zoom(&self) -> Result<u16> {
        let saved = setting(&self.conn, "zoom")?.and_then(|z| z.parse().ok());
        Ok(saved.filter(|z| ZOOMS.contains(z)).unwrap_or(100))
    }

    pub fn save_zoom(&self, zoom: u16) -> Result<()> {
        set(&self.conn, "zoom", &zoom.to_string())
    }

    /// Everything is on until switched off.
    pub fn notify(&self) -> Result<Notify> {
        let on = |key| -> Result<bool> { Ok(setting(&self.conn, key)?.as_deref() != Some("off")) };
        Ok(Notify {
            on: on("notify")?,
            deadlines: on("notify_deadlines")?,
            reviews: on("notify_reviews")?,
        })
    }

    pub fn save_notify(&mut self, notify: Notify) -> Result<()> {
        let before = self.notify()?;
        let tx = self.conn.transaction()?;
        for (key, on) in [
            ("notify", notify.on),
            ("notify_deadlines", notify.deadlines),
            ("notify_reviews", notify.reviews),
        ] {
            set(&tx, key, if on { "on" } else { "off" })?;
        }
        if notify.wants_reviews() && !before.wants_reviews() {
            // Requests that came in meanwhile are noted quietly at the next
            // check, which is due right away, instead of arriving all at once.
            tx.execute("DELETE FROM review_known", [])?;
            tx.execute("UPDATE review_check SET at = 0", [])?;
        }
        tx.commit()
    }

    /// True for the first caller only.
    pub fn claim_reminder(&self, key: &str, now: chrono::NaiveDateTime) -> Result<bool> {
        let old = now - chrono::TimeDelta::days(7);
        self.conn
            .execute("DELETE FROM reminded WHERE at < ?1", [old.to_string()])?;
        let added = self.conn.execute(
            "INSERT OR IGNORE INTO reminded (key, at) VALUES (?1, ?2)",
            [key, &now.to_string()],
        )?;
        Ok(added == 1)
    }

    pub fn release_reminder(&self, key: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM reminded WHERE key = ?1", [key])
            .map(drop)
    }

    /// Shows the reminder with this key again at that moment.
    pub fn snooze(&self, key: &str, until: chrono::NaiveDateTime) -> Result<()> {
        let until = until.and_utc().timestamp();
        self.conn
            .execute("DELETE FROM snoozed WHERE until < ?1 - 604800", [until])?;
        self.conn
            .execute(
                "INSERT OR REPLACE INTO snoozed (key, until) VALUES (?1, ?2)",
                params![key, until],
            )
            .map(drop)
    }

    pub fn snoozed(&self) -> Result<HashMap<String, chrono::NaiveDateTime>> {
        self.conn
            .prepare("SELECT key, until FROM snoozed")?
            .query_map([], |r| {
                let until = chrono::DateTime::from_timestamp(r.get(1)?, 0).unwrap_or_default();
                Ok((r.get(0)?, until.naive_utc()))
            })?
            .collect()
    }

    /// True if the last background look at GitLab was at least `seconds` ago,
    /// and then counts this as the latest one.
    pub fn claim_review_check(&self, now: i64, seconds: i64) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE review_check SET at = ?1 WHERE at <= ?1 - ?2 OR at > ?1",
            [now, seconds],
        )?;
        Ok(changed == 1)
    }

    /// Records what is waiting and returns the requests that are new. An
    /// account's first look returns nothing, so old requests do not all arrive
    /// at once. One that was reviewed is forgotten, and so is new if it returns.
    pub fn new_reviews(&mut self, server: &str, fetched: &Fetched) -> Result<Vec<Review>> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut new = Vec::new();
        for (member, account) in &fetched.accounts {
            let Ok(account) = account else { continue };
            // Drafts count from the moment they are ready.
            let waiting: Vec<_> = fetched
                .reviews
                .iter()
                .filter(|r| r.member == *member && !r.draft)
                .collect();
            let seen: Vec<String> = tx
                .prepare("SELECT url FROM review_seen WHERE member = ?1")?
                .query_map([member], |r| r.get(0))?
                .collect::<Result<_>>()?;
            for url in seen
                .iter()
                .filter(|u| !waiting.iter().any(|r| r.url == **u))
            {
                tx.execute("DELETE FROM review_seen WHERE url = ?1", [url])?;
            }
            let first_look = tx.execute(
                "INSERT OR IGNORE INTO review_known (account) VALUES (?1)",
                [format!("{member} {account} {server}")],
            )? == 1;
            for review in waiting {
                let added = tx.execute(
                    "INSERT OR IGNORE INTO review_seen (url, member) VALUES (?1, ?2)",
                    params![review.url, member],
                )? == 1;
                if added && !first_look {
                    new.push(review.clone());
                }
            }
        }
        tx.commit()?;
        Ok(new)
    }

    pub fn forget_review(&self, url: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM review_seen WHERE url = ?1", [url])
            .map(drop)
    }

    // ---- Team ----

    pub fn members(&self) -> Result<Vec<Member>> {
        self.conn
            .prepare("SELECT id, name, contact, timesheet FROM members ORDER BY id")?
            .query_map([], |r| {
                Ok(Member {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    contact: r.get(2)?,
                    timesheet: r.get(3)?,
                })
            })?
            .collect()
    }

    pub fn work(&self) -> Result<Vec<Work>> {
        self.conn
            .prepare(
                "SELECT id, member, title, status, due, first_due, blocker, blocked_since, time, remind, finished,
                    feature, ticket, begins, waits
                 FROM work ORDER BY due, id",
            )?
            .query_map([], |r| {
                let blocker: Option<String> = r.get(6)?;
                Ok(Work {
                    id: r.get(0)?,
                    member: r.get(1)?,
                    title: r.get(2)?,
                    status: Status::from_code(r.get(3)?),
                    due: parsed(r, 4)?,
                    first_due: parsed(r, 5)?,
                    blocker: match blocker {
                        Some(reason) => Some((reason, parsed(r, 7)?)),
                        None => None,
                    },
                    alarm: alarm(r, 8)?,
                    finished: maybe_date(r, 10)?,
                    feature: r.get(11)?,
                    ticket: r.get(12)?,
                    begins: maybe_date(r, 13)?,
                    waits: serde_json::from_str(&r.get::<_, String>(14)?).map_err(|e| {
                        rusqlite::Error::FromSqlConversionFailure(14, Type::Text, Box::new(e))
                    })?,
                })
            })?
            .collect()
    }

    pub fn actions(&self) -> Result<Vec<Action>> {
        self.conn
            .prepare(
                "SELECT id, member, title, mine, due, done, time, remind, finished
                 FROM actions ORDER BY due, id",
            )?
            .query_map([], |r| {
                Ok(Action {
                    id: r.get(0)?,
                    member: r.get(1)?,
                    title: r.get(2)?,
                    mine: r.get(3)?,
                    due: parsed(r, 4)?,
                    done: r.get(5)?,
                    alarm: alarm(r, 6)?,
                    finished: maybe_date(r, 8)?,
                })
            })?
            .collect()
    }

    /// Newest first.
    pub fn notes(&self) -> Result<Vec<Note>> {
        self.conn
            .prepare("SELECT id, member, date, text FROM notes ORDER BY date DESC, id DESC")?
            .query_map([], |r| {
                Ok(Note {
                    id: r.get(0)?,
                    member: r.get(1)?,
                    date: parsed(r, 2)?,
                    text: r.get(3)?,
                })
            })?
            .collect()
    }

    pub fn save_note(&self, n: &Note) -> Result<i64> {
        self.conn.execute(
            "INSERT OR REPLACE INTO notes (id, member, date, text) VALUES (?1, ?2, ?3, ?4)",
            params![
                (n.id != 0).then_some(n.id),
                n.member,
                n.date.to_string(),
                n.text
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn delete_note(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM notes WHERE id = ?1", [id])
            .map(drop)
    }

    /// Earliest first.
    pub fn leave(&self) -> Result<Vec<Leave>> {
        self.conn
            .prepare(
                "SELECT id, member, first, last, part, note FROM leave ORDER BY first, part, id",
            )?
            .query_map([], |r| {
                Ok(Leave {
                    id: r.get(0)?,
                    member: r.get(1)?,
                    first: parsed(r, 2)?,
                    last: parsed(r, 3)?,
                    part: DayPart::from_code(r.get(4)?),
                    note: r.get(5)?,
                })
            })?
            .collect()
    }

    pub fn save_leave(&self, l: &Leave) -> Result<i64> {
        self.conn.execute(
            "INSERT OR REPLACE INTO leave (id, member, first, last, part, note)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                (l.id != 0).then_some(l.id),
                l.member,
                l.first.to_string(),
                l.last.to_string(),
                l.part.code(),
                l.note
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn delete_leave(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM leave WHERE id = ?1", [id])
            .map(drop)
    }

    /// Updates in place: replacing the row would delete the member's items.
    pub fn save_member(&self, m: &Member) -> Result<i64> {
        self.conn.query_row(
            "INSERT INTO members (id, name, contact, timesheet) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, contact = excluded.contact,
                 timesheet = excluded.timesheet
             RETURNING id",
            params![(m.id != 0).then_some(m.id), m.name, m.contact, m.timesheet],
            |r| r.get(0),
        )
    }

    /// Also deletes the member's work, action items, notes and leave.
    pub fn delete_member(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM members WHERE id = ?1", [id])
            .map(drop)
    }

    pub fn save_work(&self, w: &Work) -> Result<i64> {
        let (reason, since) = w.blocker.clone().unzip();
        self.conn.execute(
            "INSERT OR REPLACE INTO work
                (id, member, title, status, due, first_due, blocker, blocked_since, time, remind,
                finished, feature, ticket, begins, waits)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                (w.id != 0).then_some(w.id),
                w.member,
                w.title,
                w.status.code(),
                w.due.to_string(),
                w.first_due.to_string(),
                reason,
                since.map(|d| d.to_string()),
                time_text(w.alarm.time),
                w.alarm.remind,
                w.finished.map(|d| d.to_string()),
                w.feature,
                w.ticket,
                w.begins.map(|d| d.to_string()),
                serde_json::to_string(&w.waits)
                    .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn delete_work(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM work WHERE id = ?1", [id])
            .map(drop)
    }

    pub fn features(&self) -> Result<Vec<Feature>> {
        self.conn
            .prepare(
                "SELECT id, name, notes, dev, stage, prod, dev_first, stage_first, prod_first,
                    dev_done, stage_done, prod_done, epic, design, document, archived
                 FROM features ORDER BY id",
            )?
            .query_map([], |r| {
                let three = |at| -> Result<_> {
                    Ok([
                        maybe_date(r, at)?,
                        maybe_date(r, at + 1)?,
                        maybe_date(r, at + 2)?,
                    ])
                };
                Ok(Feature {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    notes: r.get(2)?,
                    dates: three(3)?,
                    first: three(6)?,
                    delivered: three(9)?,
                    epic: r.get(12)?,
                    design: r.get(13)?,
                    document: r.get(14)?,
                    archived: r.get(15)?,
                })
            })?
            .collect()
    }

    /// Updates in place: replacing the row would take its work out of it.
    pub fn save_feature(&self, f: &Feature) -> Result<i64> {
        let text = |dates: [Option<NaiveDate>; 3]| dates.map(|date| date.map(|d| d.to_string()));
        let [dev, stage, prod] = text(f.dates);
        let first = text(f.first);
        let done = text(f.delivered);
        self.conn.query_row(
            "INSERT INTO features (id, name, notes, dev, stage, prod, dev_first, stage_first,
                prod_first, dev_done, stage_done, prod_done, epic, design, document, archived)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, notes = excluded.notes,
                 dev = excluded.dev, stage = excluded.stage, prod = excluded.prod,
                 dev_first = excluded.dev_first, stage_first = excluded.stage_first,
                 prod_first = excluded.prod_first, dev_done = excluded.dev_done,
                 stage_done = excluded.stage_done, prod_done = excluded.prod_done,
                 epic = excluded.epic, design = excluded.design,
                 document = excluded.document, archived = excluded.archived
             RETURNING id",
            params![
                (f.id != 0).then_some(f.id),
                f.name,
                f.notes,
                dev,
                stage,
                prod,
                first[0],
                first[1],
                first[2],
                done[0],
                done[1],
                done[2],
                f.epic,
                f.design,
                f.document,
                f.archived,
            ],
            |r| r.get(0),
        )
    }

    /// Its work stays with the developers.
    pub fn delete_feature(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM features WHERE id = ?1", [id])
            .map(drop)
    }

    pub fn save_action(&self, a: &Action) -> Result<i64> {
        self.conn.execute(
            "INSERT OR REPLACE INTO actions
                (id, member, title, mine, due, done, time, remind, finished)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                (a.id != 0).then_some(a.id),
                a.member,
                a.title,
                a.mine,
                a.due.to_string(),
                a.done,
                time_text(a.alarm.time),
                a.alarm.remind,
                a.finished.map(|d| d.to_string()),
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn delete_action(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM actions WHERE id = ?1", [id])
            .map(drop)
    }
}

fn setting(conn: &Connection, key: &str) -> Result<Option<String>> {
    conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
        r.get(0)
    })
    .optional()
}

fn set(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
        [key, value],
    )
    .map(drop)
}

fn alarm(row: &Row, index: usize) -> Result<Alarm> {
    let timed = row.get::<_, Option<String>>(index)?.is_some();
    Ok(Alarm {
        time: if timed {
            Some(parsed_time(row, index)?)
        } else {
            None
        },
        remind: row.get(index + 1)?,
    })
}

fn time_text(time: Option<NaiveTime>) -> Option<String> {
    time.map(|t| t.format("%H:%M").to_string())
}

// An upsert rather than INSERT OR REPLACE: replacing deletes the old row
// first, which would clear other tasks' `next` links to it.
fn insert_task(conn: &Connection, t: &Task) -> Result<i64> {
    conn.query_row(
        "INSERT INTO tasks (id, title, date, anchor, project, priority, repeat, done, next, time, remind,
            notes, steps)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(id) DO UPDATE SET
            title = excluded.title, date = excluded.date, anchor = excluded.anchor,
            project = excluded.project, priority = excluded.priority,
            repeat = excluded.repeat, done = excluded.done, next = excluded.next,
            time = excluded.time, remind = excluded.remind,
            notes = excluded.notes, steps = excluded.steps
         RETURNING id",
        params![
            (t.id != 0).then_some(t.id),
            t.title,
            t.date.to_string(),
            t.anchor.to_string(),
            t.project,
            t.priority.code(),
            t.repeat.code(),
            t.done,
            t.next,
            time_text(t.alarm.time),
            t.alarm.remind,
            t.notes,
            serde_json::to_string(&t.steps)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?,
        ],
        |r| r.get(0),
    )
}

fn parsed(row: &Row, index: usize) -> Result<NaiveDate> {
    let text: String = row.get(index)?;
    text.parse()
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(e)))
}

fn maybe_date(row: &Row, index: usize) -> Result<Option<NaiveDate>> {
    match row.get::<_, Option<String>>(index)? {
        Some(_) => parsed(row, index).map(Some),
        None => Ok(None),
    }
}

fn parsed_time(row: &Row, index: usize) -> Result<NaiveTime> {
    let text: String = row.get(index)?;
    NaiveTime::parse_from_str(&text, "%H:%M")
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn task(title: &str, date: &str, repeat: Repeat) -> Task {
        Task {
            id: 0,
            title: title.into(),
            date: d(date),
            anchor: d(date),
            project: None,
            priority: Priority::None,
            repeat,
            done: false,
            next: None,
            alarm: Alarm::default(),
            notes: String::new(),
            steps: Vec::new(),
        }
    }

    #[test]
    fn completing_a_late_recurring_task_skips_to_the_future_and_undoes() {
        let mut db = Db::memory();
        db.save_task(&task(
            "Track",
            "2026-12-04",
            Repeat::Weekly(DaySet::only(chrono::Weekday::Fri)),
        ))
        .unwrap();
        let today = d("2026-12-20");

        db.complete(&db.tasks().unwrap()[0], today).unwrap();
        let tasks = db.tasks().unwrap();
        assert_eq!(tasks.len(), 2);
        assert_eq!((tasks[0].date, tasks[0].done), (d("2026-12-25"), false));
        assert!(tasks[1].done);

        db.reopen(&tasks[1]).unwrap();
        let tasks = db.tasks().unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!((tasks[0].date, tasks[0].done), (d("2026-12-04"), false));
    }

    #[test]
    fn moving_one_occurrence_keeps_the_schedule() {
        let mut db = Db::memory();
        let id = db
            .save_task(&task(
                "Friday review",
                "2026-12-18",
                Repeat::Weekly(DaySet::only(chrono::Weekday::Fri)),
            ))
            .unwrap();
        db.move_task(id, d("2026-12-20")).unwrap();
        db.complete(&db.tasks().unwrap()[0], d("2026-12-20"))
            .unwrap();
        assert_eq!(db.tasks().unwrap()[0].date, d("2026-12-25"));
    }

    #[test]
    fn a_repeat_keeps_the_notes_and_starts_its_steps_again() {
        let mut db = Db::memory();
        let step = |done| Step {
            title: "Numbers".into(),
            done,
        };
        db.save_task(&Task {
            notes: "Ask Asha first".into(),
            steps: vec![step(true)],
            ..task("Report", "2026-12-20", Repeat::Daily)
        })
        .unwrap();
        db.complete(&db.tasks().unwrap()[0], d("2026-12-20"))
            .unwrap();
        let tasks = db.tasks().unwrap();
        assert_eq!(
            (&*tasks[0].notes, &tasks[0].steps),
            ("Ask Asha first", &vec![step(false)])
        );
        assert_eq!(tasks[1].steps, [step(true)]);
    }

    #[test]
    fn deleting_a_project_keeps_its_tasks() {
        let db = Db::memory();
        let project = db.add_project("Work").unwrap();
        db.save_task(&Task {
            project: Some(project),
            ..task("Keep me", "2026-12-20", Repeat::Never)
        })
        .unwrap();
        db.delete_project(project).unwrap();
        assert_eq!(db.tasks().unwrap()[0].project, None);
    }

    #[test]
    fn a_version_1_database_gains_the_team_and_keeps_its_tasks() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute_batch(
            "INSERT INTO tasks (title, date, anchor, priority, repeat, done)
             VALUES ('Old task', '2026-12-18', '2026-12-18', 0, 0, 0)",
        )
        .unwrap();
        let db = Db::init(conn).unwrap();
        assert_eq!(db.tasks().unwrap()[0].title, "Old task");
        db.save_member(&Member {
            id: 0,
            name: "Maya".into(),
            contact: "maya@example.com".into(),
            timesheet: String::new(),
        })
        .unwrap();

        // Opening again must not try to create the tables twice.
        let db = Db::init(db.conn).unwrap();
        assert_eq!(db.members().unwrap().len(), 1);
    }

    #[test]
    fn a_version_2_database_keeps_its_team() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute_batch(SCHEMA_TEAM).unwrap();
        conn.execute_batch("INSERT INTO members (name) VALUES ('Asha')")
            .unwrap();
        let members = Db::init(conn).unwrap().members().unwrap();
        assert_eq!((&*members[0].name, &*members[0].contact), ("Asha", ""));
    }

    #[test]
    fn a_version_12_database_keeps_its_features_and_their_dates() {
        let conn = Connection::open_in_memory().unwrap();
        for schema in [
            SCHEMA,
            SCHEMA_TEAM,
            SCHEMA_CONTACT,
            SCHEMA_REMINDERS,
            SCHEMA_REVIEWS,
            SCHEMA_SETTINGS,
            SCHEMA_NOTES,
            SCHEMA_DETAILS,
            SCHEMA_FINISHED,
            SCHEMA_TIMESHEET,
            SCHEMA_LEAVE,
            SCHEMA_FEATURES,
        ] {
            conn.execute_batch(schema).unwrap();
        }
        conn.execute_batch(
            "INSERT INTO members (name) VALUES ('Maya');
             INSERT INTO features (name, notes, dev) VALUES ('Checkout', 'Why', '2026-12-24');
             INSERT INTO work (member, title, status, due, first_due, feature, ticket)
             VALUES (1, 'Form', 1, '2026-12-20', '2026-12-20', 1, 'AB-1')",
        )
        .unwrap();
        let db = Db::init(conn).unwrap();
        let feature = db.features().unwrap().remove(0);
        assert_eq!(feature.first, [Some(d("2026-12-24")), None, None]);
        assert_eq!((&*feature.notes, feature.archived), ("Why", false));
        let work = db.work().unwrap().remove(0);
        assert_eq!((&*work.ticket, work.feature), ("AB-1", Some(1)));
        assert!(work.waits.is_empty());

        // Everything new comes back as it was saved.
        let changed = Feature {
            delivered: [Some(d("2026-12-25")), None, None],
            epic: "AB-9".into(),
            design: "https://a".into(),
            document: "https://b".into(),
            archived: true,
            ..feature
        };
        db.save_feature(&changed).unwrap();
        assert_eq!(db.features().unwrap(), [changed]);
        let changed = Work {
            begins: Some(d("2026-12-18")),
            waits: vec![Wait::Work(7), Wait::Feature(1)],
            ..work
        };
        db.save_work(&changed).unwrap();
        assert_eq!(db.work().unwrap(), [changed]);
    }

    #[test]
    fn backups_are_daily_complete_and_limited() {
        let root = std::env::temp_dir().join(format!("daytodo-backup-{}", std::process::id()));
        let dir = backup_dir(&root.join("daytodo.db"));
        let db = Db::open(&root.join("daytodo.db")).unwrap();
        db.save_task(&task("Keep me", "2026-12-20", Repeat::Never))
            .unwrap();
        let at = |day: NaiveDate| day.and_hms_opt(9, 0, 0).unwrap();
        let first = d("2026-12-01");
        db.back_up(&dir, at(first)).unwrap();
        db.back_up(&dir, at(first)).unwrap();
        assert_eq!(backups(&dir), [first]);
        let copy = Db::open(&dir.join("daytodo-2026-12-01.db")).unwrap();
        assert_eq!(copy.tasks().unwrap(), db.tasks().unwrap());
        drop(copy);

        std::fs::write(dir.join("mine.db"), "").unwrap();
        for day in first.iter_days().take(BACKUPS + 2) {
            db.back_up(&dir, at(day)).unwrap();
        }
        let kept = backups(&dir);
        assert_eq!((kept.len(), kept[0]), (BACKUPS, d("2026-12-03")));
        assert!(dir.join("mine.db").exists(), "not ours to delete");

        // A failure is reported, and the next check tries again.
        let blocked = root.join("blocked");
        std::fs::write(&blocked, "").unwrap();
        let later = at(d("2027-01-01"));
        assert!(db.back_up(&blocked, later).is_err());
        db.back_up(&dir, later).unwrap();
        assert_eq!(backups(&dir).last(), Some(&later.date()));
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn data_survives_reopening_the_file() {
        let dir = std::env::temp_dir().join(format!("daytodo-test-{}", std::process::id()));
        let path = dir.join("nested/test.db");
        let event = Event {
            id: 0,
            title: "Standup".into(),
            date: d("2026-12-18"),
            time: Some((parse_time("11").unwrap(), parse_time("12").unwrap())),
            repeat: Repeat::WEEKDAYS,
            remind: Some(15),
        };
        {
            let db = Db::open(&path).unwrap();
            db.save_event(&event).unwrap();
            db.save_task(&task("Persist", "2026-12-20", Repeat::Monthly))
                .unwrap();
        }
        let db = Db::open(&path).unwrap();
        assert_eq!(db.events().unwrap(), [Event { id: 1, ..event }]);
        assert_eq!(db.tasks().unwrap()[0].title, "Persist");
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
