//! Search across everything that has a title.

use crate::app::{App, Kind, Message, SEARCH_INPUT, SEARCH_LIST};
use crate::model::Status;
use crate::style;
use crate::view::scrolls;
use chrono::{Datelike, NaiveDate};
use iced::widget::{button, column, container, opaque, row, text, text_input};
use iced::{Center, Color, Element, Fill};

type El<'a> = Element<'a, Message>;

/// More than this is better narrowed down by typing more.
pub const MOST: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit<'a> {
    pub kind: Kind,
    pub id: i64,
    pub title: &'a str,
    /// The project or developer.
    pub about: &'a str,
    pub date: NaiveDate,
    pub done: bool,
}

impl App {
    /// Items with every word of the search in them: open ones first, then
    /// those closest to today.
    pub fn found(&self) -> Vec<Hit<'_>> {
        let query = self.search.as_deref().unwrap_or_default().to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }
        let matches = |parts: &[&str]| {
            let all = parts.join("\n").to_lowercase();
            words.iter().all(|word| all.contains(word))
        };
        let member = |id| {
            let found = self.members.iter().find(|m| m.id == id);
            found.map_or("", |m| m.name.as_str())
        };
        let mut hits = Vec::new();
        for t in &self.tasks {
            let project = self.projects.iter().find(|p| Some(p.id) == t.project);
            let about = project.map_or("", |p| p.name.as_str());
            let mut parts = vec![t.title.as_str(), about, &t.notes];
            parts.extend(t.steps.iter().map(|s| s.title.as_str()));
            if matches(&parts) {
                hits.push(Hit {
                    kind: Kind::Task,
                    id: t.id,
                    title: &t.title,
                    about,
                    date: t.date,
                    done: t.done,
                });
            }
        }
        for e in self.events.iter().filter(|e| matches(&[&e.title])) {
            hits.push(Hit {
                kind: Kind::Event,
                id: e.id,
                title: &e.title,
                about: "",
                date: e.date,
                done: false,
            });
        }
        for w in &self.work {
            let about = member(w.member);
            let blocker = w.blocker.as_ref().map_or("", |b| b.0.as_str());
            if matches(&[&w.title, about, blocker, &w.ticket]) {
                hits.push(Hit {
                    kind: Kind::Work,
                    id: w.id,
                    title: &w.title,
                    about,
                    date: w.due,
                    done: w.status == Status::Done,
                });
            }
        }
        for f in &self.features {
            if matches(&[&f.name, &f.notes, &f.epic]) {
                let day = f
                    .next()
                    .map(|n| n.1)
                    .or(f.dates.into_iter().flatten().last());
                hits.push(Hit {
                    kind: Kind::Feature,
                    id: f.id,
                    title: &f.name,
                    about: if f.archived { "Archived" } else { "" },
                    date: day.unwrap_or(self.today),
                    done: f.archived,
                });
            }
        }
        for a in &self.actions {
            let about = member(a.member);
            if matches(&[&a.title, about]) {
                hits.push(Hit {
                    kind: Kind::Action,
                    id: a.id,
                    title: &a.title,
                    about,
                    date: a.due,
                    done: a.done,
                });
            }
        }
        for n in &self.notes {
            let about = member(n.member);
            if matches(&[&n.text, about]) {
                // The line that matched says more than the first one.
                let line = n.text.lines().find(|line| {
                    let line = line.to_lowercase();
                    words.iter().any(|word| line.contains(word))
                });
                hits.push(Hit {
                    kind: Kind::Note,
                    id: n.id,
                    title: line.or(n.text.lines().next()).unwrap_or_default(),
                    about,
                    date: n.date,
                    done: false,
                });
            }
        }
        hits.sort_by_key(|h| (h.done, (h.date - self.today).num_days().abs()));
        hits
    }

    pub fn search_box<'a>(&'a self, query: &'a str) -> El<'a> {
        let hits = self.found();
        let count = hits.len();
        let muted = |words: String| text(words).size(13).color(style::c().muted);
        let mut list = column![].spacing(2);
        for (at, hit) in hits.into_iter().take(MOST).enumerate() {
            list = list.push(self.hit_row(hit, at == self.picked));
        }
        let summary = match count {
            _ if query.trim().is_empty() => {
                "Looks through tasks, events, work, features, 1:1 items and notes.".to_owned()
            }
            0 => "Nothing found.".to_owned(),
            1..=MOST => "Up and down to choose, Enter to open.".to_owned(),
            _ => format!("The first {MOST} of {count}. Type more to narrow it down."),
        };
        let panel = container(
            column![
                row![
                    text_input("Search", query)
                        .id(SEARCH_INPUT)
                        .on_input(Message::Search)
                        .on_submit(Message::OpenPicked)
                        .size(16)
                        .padding([10, 12])
                        .style(style::input),
                    button(text("Close").size(14))
                        .padding([9, 12])
                        .style(style::quiet)
                        .on_press(Message::CloseSearch),
                ]
                .spacing(8)
                .align_y(Center),
                muted(summary),
                container(scrolls(list).id(SEARCH_LIST)).max_height(420),
            ]
            .spacing(12),
        )
        .padding(18)
        .width(620)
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

    fn hit_row<'a>(&self, hit: Hit<'a>, picked: bool) -> El<'a> {
        let (label, color) = match hit.kind {
            Kind::Event => ("Event", style::c().event),
            Kind::Work => ("Work", style::c().work),
            Kind::Feature => ("Feature", style::c().work),
            Kind::Action => ("1:1 item", style::c().action),
            Kind::Note => ("1:1 note", style::c().ageing),
            _ => ("Task", style::c().muted),
        };
        let date = if hit.date.year() == self.today.year() {
            hit.date.format("%a %-d %b").to_string()
        } else {
            hit.date.format("%-d %b %Y").to_string()
        };
        let mut facts = row![text(date).size(12).color(style::c().muted)].spacing(12);
        if !hit.about.is_empty() {
            facts = facts.push(text(hit.about).size(12).color(style::c().muted));
        }
        if hit.done {
            facts = facts.push(text("Done").size(12).color(style::c().muted));
        }
        let title = text(hit.title).size(14).color(if hit.done {
            style::c().muted
        } else {
            style::c().text
        });
        button(
            row![
                text(label).size(12).color(color).width(62),
                column![title, facts].spacing(3).width(Fill),
            ]
            .spacing(10)
            .align_y(Center),
        )
        .width(Fill)
        .padding([8, 10])
        .style(move |theme, status| {
            let status = if picked {
                button::Status::Hovered
            } else {
                status
            };
            style::list_row(theme, status)
        })
        .on_press(Message::Open(hit.kind, hit.id))
        .into()
    }
}
