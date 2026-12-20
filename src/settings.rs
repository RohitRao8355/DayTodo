//! The Settings page: theme and notifications.

use crate::app::{App, Message};
use crate::model::Notify;
use crate::style::{self, Look};
use crate::view::dot;
use iced::widget::{Row, button, column, container, row, scrollable, space, text};
use iced::{Center, Element, Fill};

/// Only Linux has the timer that checks while the window is closed.
pub const ABOUT_NOTIFICATIONS: &str = if cfg!(target_os = "linux") {
    "Show desktop notifications, also while this window is closed."
} else {
    "Show desktop notifications while Daytodo is open."
};
/// What to try when the test notification did not show.
const NOT_SEEN: &str = if cfg!(target_os = "linux") {
    "Sent. If you did not see it, turn off Do Not Disturb in Ubuntu."
} else {
    "Sent. If you did not see it, check Do Not Disturb and the notification settings."
};

type El<'a> = Element<'a, Message>;

impl App {
    pub fn settings(&self) -> El<'_> {
        let themes = Row::with_children(Look::ALL.map(|look| self.theme_tile(look))).spacing(14);

        let notify = self.notify;
        let mut switches = column![switch(
            "Notifications",
            ABOUT_NOTIFICATIONS,
            notify.on,
            Message::Notify(Notify {
                on: !notify.on,
                ..notify
            }),
        )]
        .spacing(4);
        if notify.on {
            switches = switches
                .push(switch(
                    "Deadlines and events",
                    "The reminders you set on tasks, events, work and 1:1 items.",
                    notify.deadlines,
                    Message::Notify(Notify {
                        deadlines: !notify.deadlines,
                        ..notify
                    }),
                ))
                .push(switch(
                    "Review requests",
                    "When a developer on your team asks for your review in GitLab.",
                    notify.reviews,
                    Message::Notify(Notify {
                        reviews: !notify.reviews,
                        ..notify
                    }),
                ));
            let mut test = row![
                button(text("Send a test notification").size(14))
                    .padding([8, 12])
                    .style(style::outline)
                    .on_press(Message::TestNotification)
            ]
            .spacing(14)
            .align_y(Center);
            test = test.push(match &self.tested {
                None => text(""),
                Some(Ok(())) => text(NOT_SEEN).size(13).color(style::c().muted),
                Some(Err(error)) => text(error).size(13).color(style::c().late),
            });
            switches = switches.push(container(test).padding([10, 14]));
        }

        scrollable(
            column![
                group("Theme", themes.into()),
                group("Text size", self.zoom_picker()),
                group(
                    "Notifications",
                    container(switches)
                        .padding(8)
                        .width(Fill)
                        .style(style::fill(style::c().panel, 10.0))
                        .into()
                ),
                group(
                    "Startup",
                    container(switch(
                        "Open at login",
                        "Open this window when you log in to your computer.",
                        self.autostart,
                        Message::Autostart(!self.autostart),
                    ))
                    .padding(8)
                    .width(Fill)
                    .style(style::fill(style::c().panel, 10.0))
                    .into()
                ),
                group("Backups", self.backup_status()),
            ]
            .spacing(32)
            .max_width(900),
        )
        .style(style::scroll)
        .height(Fill)
        .width(Fill)
        .into()
    }

    /// Scales the whole window, so text and the space around it grow together.
    fn zoom_picker(&self) -> El<'_> {
        let sizes = Row::with_children(crate::db::ZOOMS.map(|zoom| {
            button(text(format!("{zoom}%")).size(14))
                .padding([6, 14])
                .style(style::choice(self.zoom == zoom))
                .on_press(Message::Zoom(zoom))
                .into()
        }))
        .spacing(2);
        row![
            container(sizes)
                .padding(3)
                .style(style::fill(style::c().panel, 8.0)),
            text("Makes text and everything around it bigger or smaller.")
                .size(13)
                .color(style::c().muted),
        ]
        .spacing(16)
        .align_y(Center)
        .into()
    }

    fn backup_status(&self) -> El<'_> {
        let folder = self.reminders.as_deref().map(crate::db::backup_dir);
        let last = match self.last_backup {
            Some(day) => format!("Last backup: {}", day.format("%A, %-d %B %Y")),
            None => "No backup yet".to_owned(),
        };
        let about = format!(
            "A copy is saved once a day and the last {} are kept. They are on this computer, so \
             also copy the folder somewhere else to be safe if the disk fails.",
            crate::db::BACKUPS
        );
        let small = |words: String| text(words).size(13).color(style::c().muted);
        container(
            column![text(last).size(15), small(about)]
                .push(folder.map(|f| small(f.display().to_string())))
                .spacing(6),
        )
        .padding([18, 22])
        .width(Fill)
        .style(style::fill(style::c().panel, 10.0))
        .into()
    }

    /// A small drawing of the app in that theme's own colours.
    fn theme_tile(&self, look: Look) -> El<'_> {
        let p = look.palette();
        let block = |color, height: f32| {
            container(space())
                .width(Fill)
                .height(height)
                .style(style::fill(color, 3.0))
        };
        let day = |head, cards: [iced::Color; 2]| {
            container(
                column![
                    block(head, 16.0),
                    block(cards[0], 12.0),
                    block(cards[1], 12.0)
                ]
                .spacing(4),
            )
            .padding(4)
            .width(Fill)
            .height(Fill)
            .style(style::fill(p.panel, 4.0))
        };
        let drawing = container(row![
            container(
                column![
                    block(p.today, 9.0),
                    dot(p.projects[0], 6.0),
                    dot(p.projects[1], 6.0),
                    dot(p.projects[2], 6.0)
                ]
                .spacing(7)
            )
            .padding(8)
            .width(38)
            .height(Fill)
            .style(style::fill(p.side, 0.0)),
            container(
                row![
                    day(p.raised, [p.event, p.raised]),
                    day(p.today, [p.work, p.action]),
                    day(p.raised, [p.raised, p.late]),
                ]
                .spacing(4)
            )
            .padding(8)
            .width(Fill)
            .height(Fill)
            .style(style::fill(p.base, 0.0)),
        ])
        .height(104)
        .width(Fill);
        button(
            column![
                drawing,
                column![
                    text(look.name()).size(15).font(style::BOLD),
                    text(look.about()).size(12).color(style::c().muted)
                ]
                .spacing(2)
            ]
            .spacing(10),
        )
        .width(Fill)
        .padding(10)
        .style(style::tile(self.look == look))
        .on_press(Message::Look(look))
        .into()
    }
}

fn group<'a>(title: &'a str, content: El<'a>) -> El<'a> {
    column![text(title).size(18).font(style::BOLD), content]
        .spacing(12)
        .into()
}

/// The whole row can be clicked, not only the switch at its end.
fn switch<'a>(title: &'a str, about: &'a str, on: bool, next: Message) -> El<'a> {
    let knob = container(dot(
        if on {
            style::c().on_today
        } else {
            style::c().muted
        },
        16.0,
    ))
    .width(42)
    .height(24)
    .padding(4)
    .align_x(if on { iced::Right } else { iced::Left })
    .style(style::track(on));
    button(
        row![
            column![
                text(title).size(15),
                text(about).size(13).color(style::c().muted)
            ]
            .spacing(3)
            .width(Fill),
            text(if on { "On" } else { "Off" })
                .size(13)
                .color(style::c().muted),
            knob,
        ]
        .spacing(12)
        .align_y(Center),
    )
    .width(Fill)
    .padding([10, 14])
    .style(style::list_row)
    .on_press(next)
    .into()
}
