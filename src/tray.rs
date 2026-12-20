//! The icon in the top bar. It runs on its own, so it is there whether or not
//! a window is open.

use crate::db::Db;
use chrono::{Local, NaiveDate};
use ksni::blocking::TrayMethods;
use ksni::menu::{MenuItem, StandardItem};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

struct Icon {
    db: Db,
    program: PathBuf,
    summary: String,
}

pub fn run(database: &Path) -> Result<(), String> {
    let mut icon = Icon {
        db: Db::open(database)?,
        // Found now: after an update this would name a deleted file.
        program: std::env::current_exe().map_err(|e| e.to_string())?,
        summary: String::new(),
    };
    icon.refresh();
    let handle = icon
        // At login this may start before the top bar is ready.
        .assume_sni_available(true)
        .spawn()
        .map_err(|e| format!("the top bar icon could not be shown: {e}"))?;
    while !handle.is_closed() {
        std::thread::sleep(Duration::from_secs(60));
        handle.update(Icon::refresh);
    }
    Err("the top bar icon stopped".into())
}

impl Icon {
    fn refresh(&mut self) {
        self.summary = summary(&self.db, Local::now().date_naive())
            .unwrap_or_else(|_| "Tasks could not be read".into());
    }

    /// Opens the window, or brings the open one forward.
    fn launch(&self, argument: Option<&'static str>) {
        let program = self.program.clone();
        std::thread::spawn(move || {
            // Started on its own, so restarting this icon never closes a window.
            let alone = Command::new("systemd-run")
                .args(["--user", "--collect", "--quiet", "--slice=app.slice", "--"])
                .arg(&program)
                .args(argument)
                .status();
            if !alone.is_ok_and(|status| status.success())
                && let Err(error) = Command::new(&program).args(argument).status()
            {
                eprintln!("dayboard: the window could not be opened: {error}");
            }
        });
    }
}

fn summary(db: &Db, today: NaiveDate) -> rusqlite::Result<String> {
    let tasks = db.tasks()?;
    let count = |due: fn(&NaiveDate, &NaiveDate) -> bool| {
        tasks
            .iter()
            .filter(|t| !t.done && due(&t.date, &today))
            .count()
    };
    Ok(match (count(NaiveDate::eq), count(NaiveDate::lt)) {
        (0, 0) => "Nothing due today".into(),
        (due, 0) => format!("{due} due today"),
        (0, late) => format!("{late} overdue"),
        (due, late) => format!("{due} due today, {late} overdue"),
    })
}

fn item(label: &str, act: fn(&mut Icon)) -> MenuItem<Icon> {
    StandardItem {
        label: label.into(),
        activate: Box::new(act),
        ..Default::default()
    }
    .into()
}

impl ksni::Tray for Icon {
    fn id(&self) -> String {
        "dayboard".into()
    }

    fn title(&self) -> String {
        "Dayboard".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        [24, 48].map(draw).into()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.launch(None);
    }

    fn menu_about_to_show(&mut self) {
        self.refresh();
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem {
                label: self.summary.clone(),
                enabled: false,
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            item("Open Dayboard", |icon| icon.launch(None)),
            item("New task", |icon| icon.launch(Some("--new-task"))),
            MenuItem::Separator,
            item("Hide this icon until next login", |_| std::process::exit(0)),
        ]
    }
}

/// The app icon reduced to its three columns, today's in yellow.
fn draw(size: i32) -> ksni::Icon {
    const WHITE: [u8; 3] = [0xEC, 0xEA, 0xF2];
    const YELLOW: [u8; 3] = [0xFF, 0xD2, 0x3F];
    // Left, top, right, bottom on a grid of 24.
    let blocks = [
        ([3, 4, 8, 11], WHITE),
        ([3, 13, 8, 20], WHITE),
        ([10, 4, 15, 20], YELLOW),
        ([17, 4, 22, 14], WHITE),
        ([17, 16, 22, 20], WHITE),
    ];
    let scale = size / 24;
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (gx, gy) = (x / scale, y / scale);
            let color = blocks.iter().find(|([left, top, right, bottom], _)| {
                (*left..*right).contains(&gx) && (*top..*bottom).contains(&gy)
            });
            data.extend(match color {
                Some((_, [r, g, b])) => [255, *r, *g, *b],
                None => [0; 4],
            });
        }
    }
    ksni::Icon {
        width: size,
        height: size,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    #[test]
    fn the_menu_says_what_is_due() {
        let db = Db::memory();
        let today: NaiveDate = "2026-12-20".parse().unwrap();
        assert_eq!(summary(&db, today).unwrap(), "Nothing due today");
        let add = |date: &str, done| {
            let date = date.parse().unwrap();
            db.save_task(&Task {
                id: 0,
                title: "Task".into(),
                date,
                anchor: date,
                project: None,
                priority: Priority::None,
                repeat: Repeat::Never,
                done,
                next: None,
                alarm: Alarm::default(),
                notes: String::new(),
                steps: Vec::new(),
            })
            .unwrap();
        };
        add("2026-12-21", false);
        add("2026-12-20", true);
        add("2026-12-18", false);
        assert_eq!(summary(&db, today).unwrap(), "1 overdue");
        add("2026-12-20", false);
        assert_eq!(summary(&db, today).unwrap(), "1 due today, 1 overdue");
    }

    #[test]
    fn the_icon_fills_its_size() {
        for size in [24, 48] {
            assert_eq!(draw(size).data.len() as i32, size * size * 4);
        }
    }
}
