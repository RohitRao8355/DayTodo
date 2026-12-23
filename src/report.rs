//! Text to read out or paste: a 1:1 agenda and the week's team report.

use crate::app::{App, Message, Sheet};
use crate::model::*;
use crate::style;
use chrono::{Days, NaiveDate};
use iced::widget::{button, column, container, opaque, row, text, text_editor};
use iced::{Center, Color, Element, Fill};
use std::fmt::Write;

type El<'a> = Element<'a, Message>;

/// Without an earlier 1:1, "done" goes back this far.
const LOOK_BACK: Days = Days::new(14);

impl App {
    /// What to go through in the next 1:1 with this developer.
    pub fn agenda(&self, member: i64) -> String {
        let Some(m) = self.members.iter().find(|m| m.id == member) else {
            return String::new();
        };
        let today = self.today;
        let mut out = format!("1:1 with {}, {}\n", m.name, short(today));
        // Notes are kept newest first.
        let last = self.notes.iter().find(|n| n.member == member);

        let actions = self.actions.iter().filter(|a| a.member == member);
        let follow_up = actions
            .clone()
            .filter(|a| !a.done)
            .map(|a| {
                let who = if a.mine { "Me" } else { &m.name };
                format!("{who}: {}. {}.", a.title, due_text(a.due, today))
            })
            .collect();
        part(&mut out, "To follow up", follow_up);

        let work: Vec<_> = self.work.iter().filter(|w| w.member == member).collect();
        let open = work
            .iter()
            .filter(|w| w.status != Status::Done)
            .map(|w| work_line(w, today))
            .collect();
        part(&mut out, "Work", open);

        let mut reviews: Vec<String> = self
            .fetched
            .waiting
            .iter()
            .filter(|r| r.member == member)
            .map(|r| format!("Waiting on {}: {}", m.name, review_line(r)))
            .collect();
        reviews.extend(
            self.fetched
                .reviews
                .iter()
                .filter(|r| r.member == member)
                .map(|r| format!("Waiting for my review: {}", review_line(r))),
        );
        part(&mut out, "Merge requests", reviews);

        let since = last.map_or(today - LOOK_BACK, |n| n.date);
        let finished = |day: Option<NaiveDate>| day.is_some_and(|d| d >= since);
        let mut done: Vec<String> = work
            .iter()
            .filter(|w| w.status == Status::Done && finished(w.finished))
            .map(|w| w.title.clone())
            .collect();
        done.extend(
            actions
                .filter(|a| a.done && finished(a.finished))
                .map(|a| format!("1:1 item: {}", a.title)),
        );
        let title = match last {
            Some(note) => format!("Done since the last 1:1 on {}", short(note.date)),
            None => "Done in the last two weeks".to_owned(),
        };
        part(&mut out, &title, done);

        if let Some(note) = last {
            let _ = write!(
                out,
                "\nNotes from {}\n{}\n",
                short(note.date),
                note.text.trim()
            );
        }
        out
    }

    /// Per developer: done this week, then what is blocked, late or going on.
    pub fn report(&self) -> String {
        let today = self.today;
        let start = week_start(today);
        let mut out = format!("Team report, {} to {}\n", short(start), short(today));
        let mut empty = true;
        for m in &self.members {
            let work: Vec<_> = self.work.iter().filter(|w| w.member == m.id).collect();
            let this_week = |day: Option<NaiveDate>| day.is_some_and(|d| d >= start);
            let mut done: Vec<String> = work
                .iter()
                .filter(|w| w.status == Status::Done && this_week(w.finished))
                .map(|w| w.title.clone())
                .collect();
            done.extend(
                self.actions
                    .iter()
                    .filter(|a| a.member == m.id && a.done && this_week(a.finished))
                    .map(|a| format!("1:1 item: {}", a.title)),
            );
            let open: Vec<_> = work.iter().filter(|w| w.status != Status::Done).collect();
            let blocked = open
                .iter()
                .filter(|w| w.is_blocked())
                .map(|w| work_line(w, today))
                .collect();
            let late = open
                .iter()
                .filter(|w| !w.is_blocked() && w.is_late(today))
                .map(|w| work_line(w, today))
                .collect();
            let going: Vec<_> = open
                .iter()
                .filter(|w| !w.is_blocked() && !w.is_late(today))
                .map(|w| work_line(w, today))
                .collect();
            let mut section = String::new();
            part(&mut section, "Done", done);
            part(&mut section, "Blocked", blocked);
            part(&mut section, "Late", late);
            part(&mut section, "In progress", going);
            if !section.is_empty() {
                empty = false;
                let _ = write!(out, "\n## {}\n{}", m.name, section.trim_start());
            }
        }
        if empty {
            out.push_str("\nNothing done or open yet.\n");
        }
        out
    }

    /// Everyone's leave: who is away today, what is coming up, and what is over.
    pub fn leave_list(&self) -> String {
        let today = self.today;
        let lines = |list: Vec<&Leave>| {
            list.into_iter()
                .filter_map(|l| {
                    let m = self.members.iter().find(|m| m.id == l.member)?;
                    let mut line = format!("{}: {}", m.name, l.days(today));
                    if !l.note.is_empty() {
                        let _ = write!(line, " ({})", l.note);
                    }
                    Some(line)
                })
                .collect()
        };
        let (past, ahead): (Vec<_>, Vec<_>) = self.leave.iter().partition(|l| l.last < today);
        let (now, next): (Vec<_>, Vec<_>) = ahead.into_iter().partition(|l| l.covers(today));
        let mut out = format!("Team leave on {}\n", short(today));
        if now.is_empty() {
            out.push_str("\nNobody is away today.\n");
        }
        part(&mut out, "Away today", lines(now));
        part(&mut out, "Coming up", lines(next));
        // Most recent first.
        part(&mut out, "Past", lines(past.into_iter().rev().collect()));
        out
    }

    pub fn sheet_box<'a>(&'a self, sheet: &'a Sheet) -> El<'a> {
        let copy = if sheet.copied { "Copied" } else { "Copy" };
        let panel = container(
            column![
                row![
                    text(&sheet.title).size(18).font(style::BOLD).width(Fill),
                    button(text(copy).size(14))
                        .padding([8, 14])
                        .style(style::primary)
                        .on_press(Message::CopySheet),
                    button(text("Close").size(14))
                        .padding([8, 12])
                        .style(style::quiet)
                        .on_press(Message::CloseSheet),
                ]
                .spacing(8)
                .align_y(Center),
                text("Change anything you like before copying it.")
                    .size(13)
                    .color(style::c().muted),
                text_editor(&sheet.text)
                    .on_action(Message::SheetAction)
                    .size(14)
                    .padding([10, 12])
                    .height(460)
                    .style(style::editor),
            ]
            .spacing(12),
        )
        .padding(18)
        .width(680)
        .style(|theme| container::Style {
            background: Some(style::c().panel.into()),
            ..style::floating(theme)
        });
        opaque(
            container(panel)
                .center_x(Fill)
                .height(Fill)
                .padding([70, 0])
                .style(style::fill(Color::BLACK.scale_alpha(0.55), 0.0)),
        )
    }
}

fn short(day: NaiveDate) -> String {
    day.format("%a %-d %b").to_string()
}

fn part(out: &mut String, title: &str, lines: Vec<String>) {
    if !lines.is_empty() {
        let _ = writeln!(out, "\n{title}");
        for line in lines {
            let _ = writeln!(out, "- {line}");
        }
    }
}

fn work_line(w: &Work, today: NaiveDate) -> String {
    let mut line = match &w.blocker {
        Some((reason, since)) if w.is_blocked() => {
            format!("{}: {}, {reason}.", w.title, blocked_text(*since, today))
        }
        _ => format!("{}: {}. {}.", w.title, w.status, due_text(w.due, today)),
    };
    if w.due != w.first_due {
        let _ = write!(line, " First agreed for {}.", short(w.first_due));
    }
    line
}

fn review_line(r: &crate::gitlab::Review) -> String {
    let mut line = format!("{} ({})", r.title, r.reference);
    match r.unresolved {
        0 => {}
        1 => line.push_str(", 1 open thread"),
        n => {
            let _ = write!(line, ", {n} open threads");
        }
    }
    line
}
