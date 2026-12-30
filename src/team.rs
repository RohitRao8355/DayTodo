//! The Team view: everyone at a glance, and one developer's page.

use crate::app::{App, Kind, Message, Mode, Only, REFRESH_MINUTES};
use crate::gitlab::Review;
use crate::model::*;
use crate::reminders::describe;
use crate::style;
use crate::view::{dot, scrolls, tick};
use chrono::{Datelike, Days, NaiveDate};
use iced::widget::markdown;
use iced::widget::{
    Column, Row, button, column, container, mouse_area, responsive, row, space, text,
};
use iced::{Center, Color, Element, Fill, FillPortion, Padding, mouse};

type El<'a> = Element<'a, Message>;

/// The narrowest page that fits reviews and work next to each other.
const SIDE_BY_SIDE: f32 = 700.0;
/// Below this, a merge request's dates go under its title.
const ROOMY_REVIEWS: f32 = 520.0;
/// Below this, the buttons go under the developer's name.
const ROOMY_HEADING: f32 = 520.0;
/// How the two columns share the width.
const COLUMNS: (u16, u16) = (11, 9);
/// Both columns together. Keeps a row's ends close enough to read as one in a
/// wide window: merge requests get up to 620.
const WIDEST_COLUMNS: f32 = 1143.0;
/// A longer list of merge requests scrolls on its own. About six and a half, so
/// that the cut-off one shows there is more.
const TALLEST_REVIEWS: f32 = 420.0;
/// How many 1:1 notes show before asking for the rest.
const LATEST_NOTES: usize = 3;
/// How far ahead the Team page lists leave.
const LEAVE_AHEAD: Days = Days::new(14);

impl App {
    pub fn team(&self) -> El<'_> {
        let mut roster = column![].push(self.away_soon()).spacing(6);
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
                scrolls(self.member_page(member, size.width))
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
                row![
                    button(text("Weekly report").size(13))
                        .padding([5, 10])
                        .style(style::outline)
                        .on_press(Message::Report),
                    button(text("Team leave").size(13))
                        .padding([5, 10])
                        .style(style::outline)
                        .on_press(Message::TeamLeave),
                ]
                .spacing(8),
                scrolls(roster).height(Fill),
                self.gitlab_status(),
                self.jira_status(),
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
        let blocked = self.work.iter().filter(|w| self.is_blocked(w)).count();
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

    /// Who is away today and in the next two weeks.
    fn away_soon(&self) -> Option<El<'_>> {
        let mut list = column![].spacing(4);
        let mut any = false;
        for leave in &self.leave {
            if leave.last < self.today || leave.first > self.today + LEAVE_AHEAD {
                continue;
            }
            let Some(member) = self.members.iter().find(|m| m.id == leave.member) else {
                continue;
            };
            any = true;
            let color = if leave.covers(self.today) {
                style::c().ageing
            } else {
                style::c().muted
            };
            list = list.push(
                text(format!("{}: {}", member.name, leave.away_text(self.today)))
                    .size(13)
                    .color(color),
            );
        }
        if !any && !self.members.is_empty() {
            list = list.push(
                text("Nobody away in the next 14 days")
                    .size(13)
                    .color(style::c().muted),
            );
        }
        (!self.members.is_empty()).then(|| container(list).padding([2, 0]).into())
    }

    /// How much of the day the developer is away, if at all.
    pub fn away(&self, member: i64, day: NaiveDate) -> Option<DayPart> {
        self.leave
            .iter()
            .filter(|l| l.member == member && l.covers(day))
            .map(|l| l.part)
            // A morning and an afternoon make a full day.
            .reduce(|a, b| if a == b { a } else { DayPart::Full })
    }

    /// Warns that something is due while the developer is away.
    pub fn away_label<'a>(&self, member: i64, due: NaiveDate) -> Option<El<'a>> {
        let part = self.away(member, due)?;
        Some(tag(format!("Away that {}", part.noun()), style::c().ageing))
    }

    /// A framed block with a coloured heading, so that merge requests, work and
    /// action items cannot be mistaken for one another. Clicking the heading
    /// folds it, for every developer; `key` is what that is remembered by.
    pub fn section<'a>(
        &self,
        key: &'static str,
        title: impl text::IntoFragment<'a>,
        count: usize,
        color: Color,
        control: Option<El<'a>>,
        body: El<'a>,
    ) -> El<'a> {
        let open = !self.folded.iter().any(|k| k == key);
        let fold = button(
            row![
                dot(color, 10.0),
                text(title).size(16).font(style::BOLD),
                text(count).size(15).color(color),
                space().width(Fill),
                // The bundled font has no triangles.
                text(if open { "\u{2212}" } else { "+" })
                    .size(18)
                    .color(style::c().muted),
            ]
            .spacing(10)
            .align_y(Center)
            .height(32),
        )
        .width(Fill)
        .padding(0)
        .style(style::heading)
        .on_press(Message::Fold(key));
        let head = row![fold].push(control).spacing(10).align_y(Center);
        container(
            column![
                container(head)
                    .padding([7, 14])
                    .style(style::section_head(color, open)),
            ]
            .push(open.then_some(body)),
        )
        .padding(1)
        .width(Fill)
        .style(style::outlined(style::c().base, style::c().line, 8.0))
        .into()
    }

    /// How fresh the merge requests are, or a way to connect.
    pub fn gitlab_status(&self) -> El<'_> {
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

    /// How fresh the sprints are, or a way to connect.
    pub fn jira_status(&self) -> El<'_> {
        let small = |label, message| {
            button(text(label).size(12))
                .padding([4, 8])
                .style(style::quiet)
                .on_press(message)
        };
        if self.jira.config.is_none() {
            return button(text("Connect Jira to see sprints").size(13))
                .width(Fill)
                .padding([9, 12])
                .style(style::quiet)
                .on_press(Message::JiraSettings)
                .into();
        }
        let state = if self.jira.fetching {
            "Checking Jira".to_owned()
        } else if let Some(at) = self.jira.at {
            format!("Jira checked at {}", at.format("%H:%M"))
        } else {
            "Jira not checked yet".to_owned()
        };
        let error = self.jira.error.as_ref();
        column![]
            .push(error.map(|e| text(e).size(13).color(style::c().late)))
            .push(
                row![
                    text(state).size(12).color(style::c().muted).width(Fill),
                    small("Refresh", Message::RefreshJira),
                    small("Connection", Message::JiraSettings),
                ]
                .align_y(Center),
            )
            .spacing(6)
            .into()
    }

    /// The member's issues and story points in one sprint, once Jira knows who
    /// this is.
    fn sprint_section(&self, member: i64) -> Option<El<'_>> {
        let jira = &self.jira.fetched;
        if !matches!(jira.accounts.get(&member), Some(Ok(_))) {
            return None;
        }
        let sprints = jira.sprints(member);
        let chosen = sprints
            .iter()
            .find(|s| Some(s.id) == self.jira.sprint)
            .or(sprints.first());
        let Some(&sprint) = chosen else {
            let body = container(empty("Nothing in a current or recent sprint.")).padding(14);
            return Some(self.section("Sprint", "Sprint", 0, style::c().today, None, body.into()));
        };

        let picks = Row::with_children(sprints.iter().map(|s| {
            button(text(s.name.clone()).size(13))
                .padding([5, 10])
                .style(style::choice(s.id == sprint.id))
                .on_press(Message::Sprint(s.id))
                .into()
        }))
        .spacing(2)
        .wrap()
        .vertical_spacing(6);
        let points = jira.points(member, sprint);
        let mut facts = row![
            text(format!("{} of {} points done", points.done, points.total))
                .size(15)
                .font(style::BOLD)
        ]
        .spacing(12)
        .align_y(Center);
        if let Some(end) = sprint.end {
            let verb = if !sprint.active {
                "Ended"
            } else if end < self.today {
                "Was due to end"
            } else {
                "Ends"
            };
            facts = facts.push(
                text(format!("{verb} {}", end.format("%a %-d %b")))
                    .size(12)
                    .color(style::c().muted),
            );
        }
        if points.missing > 0 {
            facts = facts.push(
                text(format!("{} not estimated", points.missing))
                    .size(12)
                    .color(style::c().ageing),
            );
        }

        let mut list = column![];
        let mut count = 0;
        for issue in jira.issues_in(member, sprint.id) {
            count += 1;
            let (status, color) = if issue.carried_over(sprint) {
                ("Carried over", style::c().ageing)
            } else if issue.done {
                (&*issue.status, style::c().today)
            } else {
                (&*issue.status, style::c().muted)
            };
            let estimate = column![
                text(issue.points.map_or("-".into(), |p| p.to_string()))
                    .size(18)
                    .font(style::BOLD),
                text(if issue.points == Some(1.0) {
                    "point"
                } else {
                    "points"
                })
                .size(11)
                .color(style::c().muted),
            ]
            .width(48)
            .align_x(Center);
            let details = column![
                text(&issue.title).size(14),
                row![
                    text(&issue.key)
                        .size(12)
                        .font(style::BOLD)
                        .color(style::c().event),
                    text(status).size(12).color(color),
                ]
                .spacing(12),
            ]
            .spacing(4)
            .width(Fill);
            list = list
                .push(
                    container(space())
                        .width(Fill)
                        .height(1)
                        .style(style::fill(style::c().line, 0.0)),
                )
                .push(
                    button(row![estimate, details].spacing(12).align_y(Center))
                        .width(Fill)
                        .padding([9, 14])
                        .style(style::list_row)
                        .on_press(Message::OpenLink(issue.url.clone())),
                );
        }
        let body = column![
            container(column![picks, facts.wrap()].spacing(10)).padding([12, 14]),
            container(scrolls(list)).max_height(TALLEST_REVIEWS),
        ];
        Some(self.section(
            "Sprint",
            "Sprint",
            count,
            style::c().today,
            None,
            body.into(),
        ))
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

    /// Whose sprint is shown, or why there is none.
    fn jira_account(&self, member: i64) -> Option<El<'_>> {
        let account = self.jira.fetched.accounts.get(&member)?;
        let (label, color) = match account {
            Ok(name) => (format!("{name} in Jira"), style::c().muted),
            Err(problem) => (problem.clone(), style::c().late),
        };
        Some(text(label).size(13).color(color).into())
    }

    /// Newest and oldest are by the date the merge request was opened.
    pub fn sorted_reviews(&self, member: i64) -> Vec<&Review> {
        self.sorted(&self.fetched.reviews, member)
    }

    fn sorted<'a>(&self, list: &'a [Review], member: i64) -> Vec<&'a Review> {
        let mut reviews: Vec<_> = list
            .iter()
            .filter(|r| r.member == member && self.only.includes(r))
            .collect();
        reviews.sort_by_key(|r| r.opened);
        if self.newest_first() {
            reviews.reverse();
        }
        reviews
    }

    fn newest_first(&self) -> bool {
        self.gitlab.as_ref().is_some_and(|c| c.newest_first)
    }

    /// What the developer has to act on, or nothing if that list is empty.
    fn waiting_section(&self, member: &Member, roomy: bool) -> Option<El<'_>> {
        let waiting = self.sorted(&self.fetched.waiting, member.id);
        let count = waiting.len();
        (count > 0).then(|| {
            self.section(
                "Waiting on",
                format!("Waiting on {}", member.name),
                count,
                style::c().ageing,
                None,
                self.review_list(waiting, roomy),
            )
        })
    }

    /// Filters and order, for every list of merge requests on the page.
    fn review_filter(&self) -> El<'_> {
        let pick = |label, on, message| {
            button(text(label).size(13))
                .padding([5, 10])
                .style(style::choice(on))
                .on_press(message)
        };
        let newest = self.newest_first();
        row![
            row![
                pick("For me", !self.everyones, Message::Everyones(false)),
                pick("All", self.everyones, Message::Everyones(true)),
            ]
            .spacing(2),
            Row::with_children(
                Only::ALL
                    .map(|only| pick(only.label(), self.only == only, Message::Only(only)).into())
            )
            .spacing(2),
            row![
                pick("Newest", newest, Message::NewestFirst(true)),
                pick("Oldest", !newest, Message::NewestFirst(false)),
            ]
            .spacing(2),
        ]
        .spacing(18)
        .wrap()
        .vertical_spacing(6)
        .into()
    }

    fn no_reviews<'a>(&self, message: &'a str) -> El<'a> {
        let message = if self.only == Only::Any {
            message
        } else {
            "Nothing here matches the filter."
        };
        container(empty(message)).padding(14).into()
    }

    /// Open merge requests that need nothing from the user.
    fn others_section(&self, member: i64, roomy: bool) -> El<'_> {
        let others = self.fetched.others.as_deref();
        let reviews = self.sorted(others.unwrap_or_default(), member);
        let count = reviews.len();
        let list = if others.is_none() {
            container(empty(if self.fetching {
                "Checking GitLab"
            } else {
                "Not loaded yet. Press Refresh to try again."
            }))
            .padding(14)
            .into()
        } else if reviews.is_empty() {
            self.no_reviews("No other open merge requests.")
        } else {
            self.review_list(reviews, roomy)
        };
        self.section(
            "Other open",
            "Other open",
            count,
            style::c().muted,
            None,
            list,
        )
    }

    fn review_section(&self, member: i64, roomy: bool) -> El<'_> {
        let reviews = self.sorted_reviews(member);
        let count = reviews.len();
        let list = if reviews.is_empty() {
            self.no_reviews("No merge requests need your review.")
        } else {
            self.review_list(reviews, roomy)
        };
        self.section(
            "To review",
            "To review",
            count,
            style::c().event,
            None,
            list,
        )
    }

    fn review_list<'a>(&'a self, reviews: Vec<&'a Review>, roomy: bool) -> El<'a> {
        let mut list = column![];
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
        container(scrolls(list)).max_height(TALLEST_REVIEWS).into()
    }

    pub fn review_row<'a>(&'a self, review: &'a Review, roomy: bool) -> El<'a> {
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
        if let Some(verdict) = review.verdict {
            facts = facts.push(text(verdict).size(12).color(style::c().muted));
        }
        if review.pipeline_failed {
            facts = facts.push(text("Pipeline failed").size(12).color(style::c().late));
        }
        if review.unresolved > 0 {
            let comments = if review.unresolved == 1 {
                "comment"
            } else {
                "comments"
            };
            facts = facts.push(
                text(format!("{} unresolved {comments}", review.unresolved))
                    .size(12)
                    .color(style::c().ageing),
            );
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
        let current = self.current_work(member.id);
        let status = current.map(|work| tag(work.status.to_string(), style::c().muted));
        let mut details = column![
            row![text(&member.name).size(16).font(style::BOLD).width(Fill)]
                .push(status)
                .spacing(8)
                .align_y(Center)
        ]
        .spacing(8);
        details = details.push(match current {
            Some(work) => row![
                text(&work.title).size(14).width(Fill),
                self.due_label(work.due, work.is_late(self.today)),
            ]
            .spacing(10)
            .align_y(Center),
            None => row![text("No open work").size(13).color(style::c().muted)],
        });
        // The earliest that is not over: what they are on, or their next.
        if let Some(leave) = self
            .leave
            .iter()
            .find(|l| l.member == member.id && l.last >= self.today)
        {
            details = details.push(tag(leave.away_text(self.today), style::c().ageing));
        }
        // Any blocked work counts, not only the current piece.
        for work in &self.work {
            if work.member == member.id
                && let Some((reason, since)) = self.in_the_way(work)
            {
                let blocked = blocked_line(&reason, since, self.today);
                details = details.push(container(tag(blocked, style::c().late)).width(Fill));
            }
        }

        for sprint in self.jira.fetched.sprints(member.id) {
            if sprint.active {
                let points = self.jira.fetched.points(member.id, sprint);
                let label = format!(
                    "{}: {} of {} points",
                    sprint.name, points.done, points.total
                );
                details = details.push(tag(label, style::c().today));
            }
        }

        let theirs = || {
            self.fetched
                .waiting
                .iter()
                .filter(|r| r.member == member.id)
        };
        let failed = self
            .reviews(member.id)
            .chain(theirs())
            .filter(|r| r.pipeline_failed)
            .count();
        let open = self
            .actions
            .iter()
            .filter(|a| a.member == member.id && !a.done)
            .count();
        let counts: Vec<El<'_>> = [
            (
                self.reviews(member.id).count(),
                "to review",
                style::c().event,
            ),
            (
                failed,
                if failed == 1 {
                    "failed pipeline"
                } else {
                    "failed pipelines"
                },
                style::c().late,
            ),
            (theirs().count(), "waiting on them", style::c().ageing),
            (
                open,
                if open == 1 { "1:1 item" } else { "1:1 items" },
                style::c().action,
            ),
        ]
        .into_iter()
        .filter(|(count, ..)| *count > 0)
        .map(|(count, label, color)| tag(format!("{count} {label}"), color))
        .collect();
        if !counts.is_empty() {
            details = details.push(
                Row::with_children(counts)
                    .spacing(6)
                    .wrap()
                    .vertical_spacing(6),
            );
        }
        button(details.width(Fill))
            .width(Fill)
            .padding([12, 14])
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
        let notes: Vec<_> = self
            .notes
            .iter()
            .filter(|n| n.member == member.id)
            .collect();
        let (past, ahead): (Vec<_>, Vec<_>) = self
            .leave
            .iter()
            .filter(|l| l.member == member.id)
            .partition(|l| l.last < self.today);
        let count = done.len()
            + open.len()
            + finished.len()
            + agreed.len()
            + notes.len()
            + past.len()
            + ahead.len();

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
        let work = self.section(
            "Work",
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
        let actions = self.section(
            "1:1 action items",
            "1:1 action items",
            agreed_count,
            style::c().action,
            Some(add("Add item", Kind::Action).into()),
            actions.into(),
        );

        let note_count = notes.len();
        let mut list = column![].spacing(8).padding(10);
        if notes.is_empty() {
            list = list.push(container(empty("No notes from your 1:1s yet.")).padding(4));
        }
        let shown = if self.show_notes {
            note_count
        } else {
            LATEST_NOTES
        };
        for note in notes.into_iter().take(shown) {
            list = list.push(self.note_card(note));
        }
        if note_count > LATEST_NOTES {
            let label = if self.show_notes {
                "Show only the latest notes".to_owned()
            } else {
                format!("Show {} earlier", note_count - LATEST_NOTES)
            };
            list = list.push(
                button(text(label).size(13))
                    .style(style::quiet)
                    .on_press(Message::ShowNotes(!self.show_notes)),
            );
        }
        let notes = self.section(
            "1:1 notes",
            "1:1 notes",
            note_count,
            style::c().muted,
            Some(add("Add note", Kind::Note).into()),
            list.into(),
        );

        let ahead_count = ahead.len();
        let mut list = column![].spacing(8).padding(10);
        if ahead.is_empty() {
            list = list.push(container(empty("No leave planned.")).padding(4));
        }
        // What is over comes last, most recent first.
        for leave in ahead.into_iter().chain(past.into_iter().rev()) {
            list = list.push(self.leave_card(leave));
        }
        let leave = self.section(
            "Leave",
            "Leave",
            ahead_count,
            style::c().ageing,
            Some(add("Add leave", Kind::Leave).into()),
            list.into(),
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
            let roomy = width * share >= ROOMY_REVIEWS;
            column![self.review_filter(), self.review_section(member.id, roomy)]
                .push(self.waiting_section(member, roomy))
                .push(
                    self.everyones
                        .then(|| self.others_section(member.id, roomy)),
                )
                .spacing(if beside { 16 } else { 22 })
        });
        let sprint = self.sprint_section(member.id);
        let sections: El<'_> = if beside {
            // On the columns themselves a maximum would do nothing: their share
            // of the row is also their minimum.
            container(
                row![
                    container(column![].push(reviews)).width(FillPortion(COLUMNS.0)),
                    column![]
                        .push(sprint)
                        .push(work)
                        .push(actions)
                        .push(notes)
                        .push(leave)
                        .spacing(16)
                        .width(FillPortion(COLUMNS.1)),
                ]
                .spacing(16),
            )
            .max_width(WIDEST_COLUMNS)
            .into()
        } else {
            column![]
                .push(sprint)
                .push(reviews)
                .push(work)
                .push(actions)
                .push(notes)
                .push(leave)
                .spacing(22)
                .into()
        };

        let timesheet = (!member.timesheet.is_empty()).then(|| {
            button(text("Timesheet").size(13))
                .style(style::quiet)
                .on_press(Message::OpenLink(member.timesheet.clone()))
        });
        let buttons = row![]
            .push(timesheet)
            .push(
                button(text("1:1 agenda").size(13))
                    .style(style::quiet)
                    .on_press(Message::Agenda(member.id)),
            )
            .push(
                button(text("Edit").size(13))
                    .style(style::quiet)
                    .on_press(Message::EditMember(member.id)),
            )
            .push(remove);
        let name = text(&member.name).size(22).font(style::BOLD).width(Fill);
        let heading: El<'_> = if width >= ROOMY_HEADING {
            row![name, buttons].align_y(Center).into()
        } else {
            column![name, buttons.wrap()].spacing(4).into()
        };
        let mut page = column![
            column![heading, self.contact(member),]
                .push(self.jira_account(member.id))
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

    pub fn work_card<'a>(&'a self, work: &'a Work) -> El<'a> {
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
        // The feature's own page needs no reminder of which one it is.
        let feature = self
            .features
            .iter()
            .find(|f| Some(f.id) == work.feature && self.mode != Mode::Features);
        dates = dates.push(feature.map(|f| text(&f.name).size(12).color(style::c().event)));
        let ticket = self.ticket(&work.ticket);
        let mut details = column![text(&work.title).size(15).color(color), dates.wrap()].spacing(6);
        if !work.ticket.is_empty() {
            let id = text(&work.ticket).size(12).font(style::BOLD);
            let id: El<'_> = match &self.jira.config {
                Some(jira) => button(id.color(style::c().event))
                    .padding([3, 0])
                    .style(style::quiet)
                    .on_press(Message::OpenLink(format!(
                        "{}/browse/{}",
                        jira.url, work.ticket
                    )))
                    .into(),
                None => id.color(style::c().muted).into(),
            };
            let error = self.jira.fetched.tickets.get(&work.ticket);
            let error = error.and_then(|t| t.as_ref().err());
            details = details.push(
                row![id]
                    .push(ticket.map(|t| tag(format!("{} in Jira", t.status), style::c().muted)))
                    .push(error.map(|e| text(e).size(12).color(style::c().late)))
                    .spacing(10)
                    .align_y(Center),
            );
        }
        if !done {
            details = details.push(self.away_label(work.member, work.due));
        }
        if let Some((reason, since)) = self.in_the_way(work) {
            details = details.push(
                container(
                    text(blocked_line(&reason, since, self.today))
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
        // With a ticket the status is Jira's to change.
        let statuses = ticket.is_none().then_some(statuses);
        card(
            details.push(statuses).width(Fill),
            done,
            Message::EditWork(work.id),
        )
    }

    fn action_card<'a>(&'a self, action: &'a Action, who: String) -> El<'a> {
        let late = !action.done && action.due < self.today;
        let check =
            tick(Priority::None, action.done, 16.0).on_press(Message::ToggleAction(action.id));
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

    fn note_card<'a>(&'a self, note: &'a Note) -> El<'a> {
        card(
            column![
                text(day_text(note.date, self.today))
                    .size(12)
                    .color(style::c().muted),
                self.note_text(note)
            ]
            .spacing(5),
            false,
            Message::EditNote(note.id),
        )
    }

    fn leave_card<'a>(&'a self, leave: &'a Leave) -> El<'a> {
        let over = leave.last < self.today;
        let color = if over {
            style::c().muted
        } else {
            style::c().text
        };
        let reason =
            (!leave.note.is_empty()).then(|| text(&leave.note).size(12).color(style::c().muted));
        card(
            column![text(leave.days(self.today)).size(14).color(color)]
                .push(reason)
                .spacing(5),
            over,
            Message::EditLeave(leave.id),
        )
    }

    /// The note's Markdown, formatted.
    fn note_text<'a>(&'a self, note: &'a Note) -> El<'a> {
        let Some(items) = self.note_text.get(&note.id) else {
            return text(&note.text).size(14).into();
        };
        let mut look = markdown::Style::from(&style::theme(self.look));
        look.font = style::FONT;
        look.link_color = style::c().event;
        markdown::view(items, markdown::Settings::with_text_size(14, look)).map(Message::OpenLink)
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

pub fn blocked_line(reason: &str, since: Option<NaiveDate>, today: NaiveDate) -> String {
    let blocked = since.map_or("Blocked".into(), |since| blocked_text(since, today));
    format!("{blocked}: {reason}")
}

/// A short fact on a tint of its own colour.
pub fn tag<'a>(label: String, color: Color) -> El<'a> {
    container(text(label).size(12).color(color))
        .padding([3, 8])
        .style(style::fill(color.scale_alpha(0.12), 5.0))
        .into()
}

pub fn empty(message: &str) -> El<'_> {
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
