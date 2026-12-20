//! The Team view: everyone at a glance, and one developer's page.

use crate::app::{App, Kind, Message, REFRESH_MINUTES};
use crate::gitlab::Review;
use crate::model::*;
use crate::reminders::describe;
use crate::style;
use crate::view::dot;
use chrono::{Datelike, NaiveDate};
use iced::widget::{
    Column, Row, button, column, container, mouse_area, responsive, row, scrollable, space, text,
};
use iced::{Center, Color, Element, Fill, FillPortion, Padding, mouse};

type El<'a> = Element<'a, Message>;

/// The narrowest page that fits reviews and work next to each other.
const SIDE_BY_SIDE: f32 = 700.0;
/// Below this, a merge request's dates go under its title.
const ROOMY_REVIEWS: f32 = 520.0;
/// How the two columns share the width.
const COLUMNS: (u16, u16) = (11, 9);

impl App {
    pub fn team(&self) -> El<'_> {
        let mut roster = column![].spacing(6);
        for member in &self.members {
            roster = roster.push(self.member_card(member));
        }
        roster = roster.push(
            button(text("Add developer").size(14))
                .width(Fill)
                .padding([9, 12])
                .style(style::outline)
                .on_press(Message::NewMember),
        );

        let selected = self.members.iter().find(|m| Some(m.id) == self.member);
        let page: El<'_> = match selected {
            Some(member) => responsive(move |size| {
                scrollable(self.member_page(member, size.width))
                    .style(style::scroll)
                    .height(Fill)
                    .into()
            })
            .into(),
            None => container(
                column![
                    text("Add your first developer").size(18).font(style::BOLD),
                    text(
                        "Track their work, status, due dates, blockers, 1:1 action items, and the \
                         merge requests waiting for your review."
                    )
                    .size(14)
                    .color(style::c().muted),
                ]
                .spacing(8)
                .max_width(420),
            )
            .padding(24)
            .into(),
        };

        row![
            column![
                self.team_summary(),
                scrollable(roster).style(style::scroll).height(Fill),
                self.gitlab_status(),
            ]
            .spacing(12)
            .width(290),
            container(page)
                .width(Fill)
                .height(Fill)
                .style(style::fill(style::c().panel, 8.0)),
        ]
        .spacing(14)
        .height(Fill)
        .into()
    }

    fn team_summary(&self) -> El<'_> {
        let blocked = self.work.iter().filter(|w| w.is_blocked()).count();
        let late = self.work.iter().filter(|w| w.is_late(self.today)).count();
        let mut parts = Vec::new();
        for (count, label) in [
            (blocked, "blocked"),
            (late, "late"),
            (self.fetched.reviews.len(), "to review"),
        ] {
            if count > 0 {
                parts.push(format!("{count} {label}"));
            }
        }
        let summary = if self.members.is_empty() {
            "No developers yet".into()
        } else if parts.is_empty() {
            "Nothing blocked or late".into()
        } else {
            parts.join(", ")
        };
        let color = if blocked + late > 0 {
            style::c().late
        } else {
            style::c().muted
        };
        text(summary).size(14).color(color).into()
    }

    /// How fresh the merge requests are, or a way to connect.
    fn gitlab_status(&self) -> El<'_> {
        let small = |label, message| {
            button(text(label).size(12))
                .padding([4, 8])
                .style(style::quiet)
                .on_press(message)
        };
        if self.gitlab.is_none() {
            return button(text("Connect GitLab to see merge requests").size(13))
                .width(Fill)
                .padding([9, 12])
                .style(style::quiet)
                .on_press(Message::GitlabSettings)
                .into();
        }
        let state = if self.fetching {
            "Checking GitLab".to_owned()
        } else if let Some(at) = self.fetched_at {
            format!("GitLab checked at {}", at.format("%H:%M"))
        } else {
            "GitLab not checked yet".to_owned()
        };
        let mut status = column![].spacing(6);
        if let Some(error) = &self.fetch_error {
            status = status.push(text(error).size(13).color(style::c().late));
        }
        status
            .push(
                text(format!(
                    "Checked every {REFRESH_MINUTES} minutes while open"
                ))
                .size(12)
                .color(style::c().muted),
            )
            .push(
                row![
                    text(state).size(12).color(style::c().muted).width(Fill),
                    small("Refresh", Message::Refresh),
                    small("Connection", Message::GitlabSettings),
                ]
                .align_y(Center),
            )
            .into()
    }

    fn reviews(&self, member: i64) -> impl Iterator<Item = &Review> {
        self.fetched
            .reviews
            .iter()
            .filter(move |r| r.member == member)
    }

    /// The email, and which GitLab account it led to.
    fn contact<'a>(&'a self, member: &'a Member) -> El<'a> {
        if member.contact.is_empty() {
            return text("No email or GitLab username")
                .size(13)
                .color(style::c().muted)
                .into();
        }
        let contact = text(&member.contact).size(13).color(style::c().muted);
        match self.fetched.accounts.get(&member.id) {
            Some(Ok(username)) => row![
                contact,
                text(format!("@{username} on GitLab"))
                    .size(13)
                    .color(style::c().muted)
            ]
            .spacing(14)
            .into(),
            Some(Err(problem)) => column![contact, text(problem).size(13).color(style::c().late)]
                .spacing(4)
                .into(),
            None => contact.into(),
        }
    }

    /// Newest and oldest are by the date the merge request was opened.
    pub fn sorted_reviews(&self, member: i64) -> Vec<&Review> {
        let mut reviews: Vec<_> = self.reviews(member).collect();
        reviews.sort_by_key(|r| r.opened);
        if self.newest_first() {
            reviews.reverse();
        }
        reviews
    }

    fn newest_first(&self) -> bool {
        self.gitlab.as_ref().is_some_and(|c| c.newest_first)
    }

    fn review_section(&self, member: i64, roomy: bool) -> El<'_> {
        let reviews = self.sorted_reviews(member);
        let count = reviews.len();
        let order = |label, newest| {
            button(text(label).size(13))
                .padding([5, 10])
                .style(style::choice(self.newest_first() == newest))
                .on_press(Message::NewestFirst(newest))
        };
        let sort = row![order("Newest", true), order("Oldest", false)].spacing(2);
        let mut list = column![];
        if reviews.is_empty() {
            list = list.push(container(empty("No merge requests need your review.")).padding(14));
        }
        for (i, review) in reviews.into_iter().enumerate() {
            if i > 0 {
                list = list.push(
                    container(space())
                        .width(Fill)
                        .height(1)
                        .style(style::fill(style::c().line, 0.0)),
                );
            }
            list = list.push(self.review_row(review, roomy));
        }
        section(
            "To review",
            count,
            style::c().event,
            (count > 1).then(|| sort.into()),
            list.into(),
        )
    }

    fn review_row<'a>(&'a self, review: &'a Review, roomy: bool) -> El<'a> {
        let opened = review.opened.date_naive();
        let days = (self.today - opened).num_days().max(0);
        let color = match days {
            0..=2 => style::c().text,
            3..=7 => style::c().ageing,
            _ => style::c().late,
        };
        let age = column![
            text(days).size(20).font(style::BOLD).color(color),
            text(if days == 1 { "day old" } else { "days old" })
                .size(11)
                .color(style::c().muted),
        ]
        .width(58)
        .align_x(Center);

        let (ticket, title) = split_ticket(&review.title);
        let mut facts = row![].spacing(12);
        if let Some(ticket) = ticket {
            facts = facts.push(
                text(ticket)
                    .size(12)
                    .font(style::BOLD)
                    .color(style::c().event),
            );
        }
        facts = facts.push(text(&review.reference).size(12).color(style::c().muted));
        if review.draft {
            facts = facts.push(text("Draft").size(12).color(style::c().ageing));
        }

        let date = |day: NaiveDate| {
            if day.year() == self.today.year() {
                day.format("%-d %b").to_string()
            } else {
                day.format("%-d %b %Y").to_string()
            }
        };
        let asked = (review.since != opened).then(|| {
            text(format!("Review asked {}", date(review.since)))
                .size(12)
                .color(style::c().muted)
        });
        let opened = text(format!("Opened {}", date(opened)));
        let mut details = column![text(title).size(15), facts.wrap()]
            .spacing(5)
            .width(Fill);
        let mut dates = None;
        if roomy {
            dates = Some(
                column![opened.size(13)]
                    .push(asked)
                    .spacing(4)
                    .align_x(iced::Right),
            );
        } else {
            details = details.push(row![opened.size(12)].push(asked).spacing(12).wrap());
        }
        button(row![age, details].push(dates).spacing(14).align_y(Center))
            .width(Fill)
            .padding([11, 14])
            .style(style::list_row)
            .on_press(Message::OpenLink(review.url.clone()))
            .into()
    }

    /// What the member is on now: work under way first, then the nearest due.
    pub fn current_work(&self, member: i64) -> Option<&Work> {
        let rank = |w: &Work| match w.status {
            Status::InProgress => 0,
            Status::InReview => 1,
            Status::Testing => 2,
            Status::NotStarted => 3,
            Status::Done => 4,
        };
        // `work` is sorted by due date, and the first minimum wins.
        self.work
            .iter()
            .filter(|w| w.member == member && w.status != Status::Done)
            .min_by_key(|w| rank(w))
    }

    fn member_card<'a>(&'a self, member: &'a Member) -> El<'a> {
        let mut details = column![text(&member.name).size(15).font(style::BOLD)].spacing(4);
        match self.current_work(member.id) {
            Some(work) => {
                details = details.push(text(&work.title).size(14)).push(
                    row![
                        text(work.status.to_string())
                            .size(12)
                            .color(style::c().muted),
                        self.due_label(work.due, work.is_late(self.today)),
                    ]
                    .spacing(12),
                );
            }
            None => {
                details = details.push(text("No open work").size(13).color(style::c().muted));
            }
        }
        // Any blocked work counts, not only the current piece.
        for work in &self.work {
            if work.member == member.id
                && work.is_blocked()
                && let Some((reason, since)) = &work.blocker
            {
                details = details.push(
                    text(format!("{}: {reason}", blocked_text(*since, self.today)))
                        .size(12)
                        .color(style::c().late),
                );
            }
        }
        let waiting = self.reviews(member.id).count();
        if waiting > 0 {
            let requests = if waiting == 1 {
                "merge request"
            } else {
                "merge requests"
            };
            details = details.push(
                text(format!("{waiting} {requests} to review"))
                    .size(12)
                    .color(style::c().event),
            );
        }
        let open = self
            .actions
            .iter()
            .filter(|a| a.member == member.id && !a.done)
            .count();
        if open > 0 {
            let items = if open == 1 { "item" } else { "items" };
            details = details.push(
                text(format!("{open} open 1:1 {items}"))
                    .size(12)
                    .color(style::c().muted),
            );
        }
        button(details.width(Fill))
            .width(Fill)
            .padding(12)
            .style(style::member(self.member == Some(member.id)))
            .on_press(Message::SelectMember(member.id))
            .into()
    }

    fn member_page<'a>(&'a self, member: &'a Member, width: f32) -> El<'a> {
        let (done, open): (Vec<_>, Vec<_>) = self
            .work
            .iter()
            .filter(|w| w.member == member.id)
            .partition(|w| w.status == Status::Done);
        let (finished, agreed): (Vec<_>, Vec<_>) = self
            .actions
            .iter()
            .filter(|a| a.member == member.id)
            .partition(|a| a.done);
        let count = done.len() + open.len() + finished.len() + agreed.len();

        let remove = if self.confirm_member {
            let label = match count {
                0 => format!("Remove {}", member.name),
                1 => format!("Remove {} and 1 item for good", member.name),
                _ => format!("Remove {} and {count} items for good", member.name),
            };
            button(text(label).size(13))
                .style(style::danger)
                .on_press(Message::DeleteMember(member.id))
        } else {
            button(text("Remove from team").size(13))
                .style(style::quiet)
                .on_press(Message::AskDeleteMember)
        };

        let add = |label, kind| {
            button(text(label).size(13))
                .padding([6, 12])
                .style(style::choice(true))
                .on_press(Message::NewFor(kind, member.id))
        };

        let open_count = open.len();
        let mut work = column![].spacing(8).padding(10);
        if open.is_empty() {
            work = work.push(container(empty("No open work.")).padding(4));
        }
        for item in open {
            work = work.push(self.work_card(item));
        }
        let work = section(
            "Work",
            open_count,
            style::c().work,
            Some(add("Add work", Kind::Work).into()),
            work.into(),
        );

        let who = |action: &Action| {
            if action.mine {
                "Me".to_owned()
            } else {
                member.name.clone()
            }
        };
        let agreed_count = agreed.len();
        let mut actions = column![].spacing(8).padding(10);
        if agreed.is_empty() {
            actions = actions.push(container(empty("Nothing open from your 1:1s.")).padding(4));
        }
        for action in agreed {
            actions = actions.push(self.action_card(action, who(action)));
        }
        let actions = section(
            "1:1 action items",
            agreed_count,
            style::c().action,
            Some(add("Add item", Kind::Action).into()),
            actions.into(),
        );

        // Shown once GitLab knows who this is, so an empty list means "none".
        let known = matches!(self.fetched.accounts.get(&member.id), Some(Ok(_)));
        let beside = known && width >= SIDE_BY_SIDE;
        let reviews = known.then(|| {
            let (left, right) = COLUMNS;
            let share = if beside {
                f32::from(left) / f32::from(left + right)
            } else {
                1.0
            };
            self.review_section(member.id, width * share >= ROOMY_REVIEWS)
        });
        let sections: El<'_> = if beside {
            row![
                container(column![].push(reviews)).width(FillPortion(COLUMNS.0)),
                column![work, actions]
                    .spacing(16)
                    .width(FillPortion(COLUMNS.1)),
            ]
            .spacing(16)
            .into()
        } else {
            column![]
                .push(reviews)
                .push(work)
                .push(actions)
                .spacing(22)
                .into()
        };

        let mut page = column![
            column![
                row![
                    text(&member.name).size(22).font(style::BOLD).width(Fill),
                    button(text("Edit").size(13))
                        .style(style::quiet)
                        .on_press(Message::EditMember(member.id)),
                    remove
                ]
                .align_y(Center),
                self.contact(member),
            ]
            .spacing(4),
        ]
        .push(sections)
        .spacing(22)
        .width(Fill);

        let closed = done.len() + finished.len();
        if closed > 0 {
            let label = if self.show_done {
                "Hide done".to_owned()
            } else {
                format!("Show {closed} done")
            };
            let mut section = column![
                button(text(label).size(13))
                    .style(style::quiet)
                    .on_press(Message::ShowDone(!self.show_done))
            ]
            .spacing(8);
            if self.show_done {
                // Most recent first.
                for item in done.into_iter().rev() {
                    section = section.push(self.work_card(item));
                }
                for action in finished.into_iter().rev() {
                    section = section.push(self.action_card(action, who(action)));
                }
            }
            page = page.push(section);
        }
        container(page).padding(22).into()
    }

    fn work_card<'a>(&'a self, work: &'a Work) -> El<'a> {
        let done = work.status == Status::Done;
        let color = if done {
            style::c().muted
        } else {
            style::c().text
        };
        let mut dates = row![self.due_label(work.due, work.is_late(self.today))].spacing(12);
        dates = dates.push(when(work.alarm));
        if work.due != work.first_due {
            dates = dates.push(
                text(work.first_due.format("First due %a %-d %b").to_string())
                    .size(12)
                    .color(style::c().muted),
            );
        }
        let mut details = column![text(&work.title).size(15).color(color), dates].spacing(6);
        if work.is_blocked()
            && let Some((reason, since)) = &work.blocker
        {
            details = details.push(
                container(
                    text(format!("{}: {reason}", blocked_text(*since, self.today)))
                        .size(13)
                        .color(style::c().late),
                )
                .padding([6, 10])
                .style(style::fill(style::c().late.scale_alpha(0.12), 5.0)),
            );
        }
        let statuses = Row::with_children(Status::ALL.map(|status| {
            button(text(status.to_string()).size(12))
                .padding([5, 9])
                .style(style::choice(work.status == status))
                .on_press(Message::SetStatus(work.id, status))
                .into()
        }))
        .spacing(2)
        .wrap();
        card(
            details.push(statuses).width(Fill),
            done,
            Message::EditWork(work.id),
        )
    }

    fn action_card<'a>(&'a self, action: &'a Action, who: String) -> El<'a> {
        let late = !action.done && action.due < self.today;
        let check = button(space())
            .width(16)
            .height(16)
            .padding(0)
            .style(style::check(
                style::priority_color(Priority::None),
                action.done,
            ))
            .on_press(Message::ToggleAction(action.id));
        let color = if action.done {
            style::c().muted
        } else {
            style::c().text
        };
        let details: Column<'_, Message> = column![
            text(&action.title).size(14).color(color),
            row![
                // Your own promises stand out from theirs.
                dot(
                    if action.mine {
                        style::c().event
                    } else {
                        style::c().muted
                    },
                    7.0
                ),
                text(who).size(12).color(style::c().muted),
                self.due_label(action.due, late),
            ]
            .push(when(action.alarm))
            .spacing(8)
            .align_y(Center),
        ]
        .spacing(5);
        card(
            row![
                container(check).padding(Padding::ZERO.top(2)),
                details.width(Fill)
            ]
            .spacing(10),
            action.done,
            Message::EditAction(action.id),
        )
    }

    /// The mentor's own action items for the day view, if there are any.
    pub fn my_actions(&self, day: NaiveDate) -> Option<El<'_>> {
        let mut list = column![text("From your 1:1s").size(13).color(style::c().muted)].spacing(6);
        let mut any = false;
        for action in self.my_actions_on(day) {
            any = true;
            let name = self
                .members
                .iter()
                .find(|m| m.id == action.member)
                .map_or("", |m| m.name.as_str());
            list = list.push(self.action_card(action, format!("1:1 with {name}")));
        }
        any.then(|| list.into())
    }

    /// Those due on the day and, like tasks, anything overdue on today.
    pub fn my_actions_on(&self, day: NaiveDate) -> impl Iterator<Item = &Action> {
        self.actions.iter().filter(move |a| {
            a.mine && (a.due == day || (day == self.today && !a.done && a.due < day))
        })
    }

    fn due_label<'a>(&self, due: NaiveDate, late: bool) -> El<'a> {
        let open_text = due_text(due, self.today);
        // Finished work is not "late", whatever its date.
        let label = if due < self.today && !late {
            due.format("Was due %a %-d %b").to_string()
        } else {
            open_text
        };
        text(label)
            .size(12)
            .color(if late {
                style::c().late
            } else {
                style::c().muted
            })
            .into()
    }
}

fn when<'a>(alarm: Alarm) -> Option<El<'a>> {
    describe(alarm.time, alarm.remind).map(|t| text(t).size(12).color(style::c().muted).into())
}

/// A framed block with a coloured heading, so that merge requests, work and
/// action items cannot be mistaken for one another.
fn section<'a>(
    title: &'a str,
    count: usize,
    color: Color,
    control: Option<El<'a>>,
    body: El<'a>,
) -> El<'a> {
    let head = row![
        dot(color, 10.0),
        text(title).size(16).font(style::BOLD),
        text(count).size(15).color(color),
        space().width(Fill),
    ]
    .push(control)
    .spacing(10)
    .align_y(Center)
    .height(32);
    container(column![
        container(head)
            .padding([7, 14])
            .style(style::section_head(color)),
        body
    ])
    .padding(1)
    .width(Fill)
    .style(style::outlined(style::c().base, style::c().line, 8.0))
    .into()
}

fn empty(message: &str) -> El<'_> {
    text(message).size(14).color(style::c().muted).into()
}

fn card<'a>(content: impl Into<El<'a>>, done: bool, open: Message) -> El<'a> {
    let fill = if done {
        Color::TRANSPARENT
    } else {
        style::c().raised
    };
    mouse_area(
        container(content)
            .padding(12)
            .width(Fill)
            .style(style::fill(fill, 6.0)),
    )
    .on_press(open)
    .interaction(mouse::Interaction::Pointer)
    .into()
}
