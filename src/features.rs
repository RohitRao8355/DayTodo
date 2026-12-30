//! The Features view: every feature at a glance, and one feature's page with
//! its dates, blockers, and each developer's work and merge requests.

use crate::app::{App, Kind, Message};
use crate::gitlab::Linked;
use crate::model::*;
use crate::style;
use crate::team::{blocked_line, empty, tag};
use crate::view::{dot, scrolls};
use chrono::{Days, NaiveDate};
use iced::widget::{
    Column, Row, button, column, container, markdown, mouse_area, responsive, row, space, stack,
    text, tooltip,
};
use iced::{Center, Color, Element, Fill, FillPortion, Length, Padding};

type El<'a> = Element<'a, Message>;

/// Below this, a merge request's dates go under its title.
const ROOMY: f32 = 560.0;
/// How the timeline shares its width between names and days.
const NAMES: u16 = 2;
const LANE: u16 = 3;

impl App {
    pub fn features_page(&self) -> El<'_> {
        let mut list = column![].spacing(6);
        for feature in self.features.iter().filter(|f| !f.archived) {
            list = list.push(self.feature_card(feature));
        }
        list = list.push(
            button(text("Add feature").size(14))
                .width(Fill)
                .padding([9, 12])
                .style(style::outline)
                .on_press(Message::NewFeature),
        );
        let archived: Vec<_> = self.features.iter().filter(|f| f.archived).collect();
        if !archived.is_empty() {
            let label = if self.show_archived {
                "Hide archived".to_owned()
            } else {
                format!("Show {} archived", archived.len())
            };
            list = list.push(
                button(text(label).size(13))
                    .style(style::quiet)
                    .on_press(Message::ShowArchived(!self.show_archived)),
            );
            if self.show_archived {
                for feature in archived {
                    list = list.push(self.feature_card(feature));
                }
            }
        }
        let selected = self.features.iter().find(|f| Some(f.id) == self.feature);
        let page: El<'_> = match selected {
            Some(feature) => responsive(move |size| {
                scrolls(self.feature_page(feature, size.width >= ROOMY))
                    .height(Fill)
                    .into()
            })
            .into(),
            None => container(
                column![
                    text("Add your first feature").size(18).font(style::BOLD),
                    text(
                        "See its dev, stage and prod dates, what is blocked, and each \
                         developer's work and merge requests in one place."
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
                scrolls(list).height(Fill),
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

    /// Soonest due first.
    pub fn feature_work(&self, feature: i64) -> impl Iterator<Item = &Work> {
        self.work.iter().filter(move |w| w.feature == Some(feature))
    }

    /// Whether something waited for is finished, or was deleted.
    pub fn is_over(&self, wait: Wait) -> bool {
        match wait {
            Wait::Work(id) => {
                let work = self.work.iter().find(|w| w.id == id);
                work.is_none_or(|w| w.status == Status::Done)
            }
            Wait::Feature(id) => {
                let Some(feature) = self.features.iter().find(|f| f.id == id) else {
                    return true;
                };
                let mut work = self.feature_work(id).peekable();
                feature.archived
                    || feature.delivered[STAGES.len() - 1].is_some()
                    || (work.peek().is_some() && work.all(|w| w.status == Status::Done))
            }
        }
    }

    pub fn wait_name(&self, wait: Wait) -> String {
        match wait {
            Wait::Work(id) => match self.work.iter().find(|w| w.id == id) {
                Some(work) => format!("{}: {}", self.owner(work), work.title),
                None => "Deleted work".into(),
            },
            Wait::Feature(id) => match self.features.iter().find(|f| f.id == id) {
                Some(feature) => format!("Feature: {}", feature.name),
                None => "Deleted feature".into(),
            },
        }
    }

    fn owner(&self, work: &Work) -> &str {
        let member = self.members.iter().find(|m| m.id == work.member);
        member.map_or("", |m| &m.name)
    }

    /// Whether this waits, directly or through others, for that work.
    pub fn leads_to(&self, from: Wait, target: i64) -> bool {
        let mut seen = std::collections::HashSet::new();
        let mut next = vec![from];
        while let Some(wait) = next.pop() {
            if !seen.insert(wait) {
                continue;
            }
            match wait {
                Wait::Work(id) if id == target => return true,
                Wait::Work(id) => {
                    let work = self.work.iter().find(|w| w.id == id);
                    next.extend(work.into_iter().flat_map(|w| &w.waits));
                }
                Wait::Feature(id) => {
                    next.extend(self.feature_work(id).map(|w| Wait::Work(w.id)));
                }
            }
        }
        false
    }

    /// What keeps some work from going on, and since when if that is known.
    pub fn in_the_way(&self, work: &Work) -> Option<(String, Option<NaiveDate>)> {
        if work.status == Status::Done {
            return None;
        }
        let mut reasons = Vec::new();
        if let Some((reason, _)) = &work.blocker {
            reasons.push(reason.clone());
        }
        let waits: Vec<_> = work
            .waits
            .iter()
            .filter(|w| !self.is_over(**w))
            .map(|w| self.wait_name(*w))
            .collect();
        if !waits.is_empty() {
            reasons.push(format!("Waits for {}", waits.join(", ")));
        }
        let since = work.blocker.as_ref().map(|b| b.1);
        (!reasons.is_empty()).then(|| (reasons.join("; "), since))
    }

    pub fn is_blocked(&self, work: &Work) -> bool {
        self.in_the_way(work).is_some()
    }

    /// Where the dates of a feature do not add up.
    pub fn warnings(&self, feature: &Feature) -> Vec<String> {
        let day = |day| day_text(day, self.today);
        let mut found = Vec::new();
        let dated: Vec<_> = (0..STAGES.len())
            .filter(|&at| feature.delivered[at].is_none())
            .filter_map(|at| Some((STAGES[at], feature.dates[at]?)))
            .collect();
        for pair in dated.windows(2) {
            let ((before, first), (after, second)) = (pair[0], pair[1]);
            if second < first {
                found.push(format!(
                    "{after} on {} is before {before} on {}",
                    day(second),
                    day(first)
                ));
            }
        }
        let open: Vec<_> = self
            .feature_work(feature.id)
            .filter(|w| w.status != Status::Done)
            .collect();
        if let Some((at, expected)) = feature.next() {
            let stage = STAGES[at];
            if expected < self.today {
                found.push(format!("{stage} was expected {}", day(expected)));
            }
            for work in open.iter().filter(|w| w.due > expected) {
                found.push(format!(
                    "{}: {} is due {}, after {stage} on {}",
                    self.owner(work),
                    work.title,
                    day(work.due),
                    day(expected)
                ));
            }
            for leave in &self.leave {
                if leave.last >= self.today
                    && leave.first <= expected
                    && let Some(work) = open.iter().find(|w| w.member == leave.member)
                {
                    found.push(format!(
                        "{} is away {}, before {stage} on {}",
                        self.owner(work),
                        leave.days(self.today),
                        day(expected)
                    ));
                }
            }
        }
        for work in &open {
            for wait in &work.waits {
                let Wait::Work(id) = wait else { continue };
                let other = self.work.iter().find(|w| w.id == *id);
                if let Some(other) = other
                    && other.status != Status::Done
                    && other.due > work.due
                {
                    found.push(format!(
                        "{}: {} is due {}, before {} that it waits for, due {}",
                        self.owner(work),
                        work.title,
                        day(work.due),
                        other.title,
                        day(other.due)
                    ));
                }
            }
        }
        found
    }

    pub fn merge_requests(&self, work: &Work) -> &[Linked] {
        match self.fetched.tickets.get(&work.ticket) {
            Some(Ok(found)) => found,
            _ => &[],
        }
    }

    /// How far along it is and what needs attention.
    fn feature_tags(&self, feature: i64) -> El<'_> {
        let work: Vec<_> = self.feature_work(feature).collect();
        let count = |test: &dyn Fn(&Work) -> bool| work.iter().filter(|w| test(w)).count();
        let done = count(&|w| w.status == Status::Done);
        let blocked = count(&|w| self.is_blocked(w));
        let late = count(&|w| w.is_late(self.today));
        // Two pieces of work may share a ticket.
        let open: std::collections::HashSet<_> = work
            .iter()
            .flat_map(|w| self.merge_requests(w))
            .filter(|l| l.is_open())
            .map(|l| &l.review.url)
            .collect();
        let requests = match open.len() {
            1 => "1 open merge request".to_owned(),
            n => format!("{n} open merge requests"),
        };
        let tags = [
            (
                !work.is_empty(),
                format!("{done} of {} done", work.len()),
                style::c().work,
            ),
            (blocked > 0, format!("{blocked} blocked"), style::c().late),
            (late > 0, format!("{late} late"), style::c().late),
            (!open.is_empty(), requests, style::c().event),
        ];
        let tags = tags.into_iter().filter(|t| t.0).map(|t| tag(t.1, t.2));
        Row::with_children(tags)
            .spacing(6)
            .wrap()
            .vertical_spacing(6)
            .into()
    }

    fn stage_color(&self, day: NaiveDate) -> Color {
        if day < self.today {
            style::c().late
        } else {
            style::c().text
        }
    }

    fn feature_card<'a>(&'a self, feature: &'a Feature) -> El<'a> {
        let next = feature.next().map(|(at, day)| {
            text(format!("{}: {}", STAGES[at], day_text(day, self.today)))
                .size(13)
                .color(self.stage_color(day))
        });
        button(
            column![text(&feature.name).size(16).font(style::BOLD)]
                .push(next)
                .push(self.feature_tags(feature.id))
                .spacing(8)
                .width(Fill),
        )
        .width(Fill)
        .padding([12, 14])
        .style(style::member(self.feature == Some(feature.id)))
        .on_press(Message::SelectFeature(feature.id))
        .into()
    }

    fn feature_page<'a>(&'a self, feature: &'a Feature, roomy: bool) -> El<'a> {
        let remove = if self.confirm_feature {
            button(text("Delete feature, keep its work").size(13))
                .style(style::danger)
                .on_press(Message::DeleteFeature(feature.id))
        } else {
            button(text("Delete").size(13))
                .style(style::quiet)
                .on_press(Message::AskDeleteFeature)
        };
        let heading = row![
            text(&feature.name).size(22).font(style::BOLD).width(Fill),
            button(text("Copy status").size(13))
                .style(style::quiet)
                .on_press(Message::FeatureStatus(feature.id)),
            button(text("Edit").size(13))
                .style(style::quiet)
                .on_press(Message::EditFeature(feature.id)),
            button(
                text(if feature.archived {
                    "Restore"
                } else {
                    "Archive"
                })
                .size(13)
            )
            .style(style::quiet)
            .on_press(Message::Archive(feature.id, !feature.archived)),
            remove,
        ]
        .align_y(Center);

        let stages = Row::with_children([0, 1, 2].map(|at| {
            let muted = |words: String| text(words).size(12).color(style::c().muted);
            let (day, color) = match (feature.delivered[at], feature.dates[at]) {
                (Some(day), _) => (day_text(day, self.today), style::c().text),
                (None, Some(day)) => (day_text(day, self.today), self.stage_color(day)),
                (None, None) => ("Not set".into(), style::c().muted),
            };
            let (label, action) = match feature.delivered[at] {
                Some(_) => (format!("{} delivered", STAGES[at]), "Not delivered"),
                None => (STAGES[at].to_owned(), "Mark delivered"),
            };
            // Against the first promise, so that moving the date hides nothing.
            let slip = feature.first[at].and_then(|first| {
                let now = feature.delivered[at].or(feature.dates[at])?;
                let slip = slip_text(now, first)?;
                Some(muted(format!(
                    "{slip} than {}",
                    day_text(first, self.today)
                )))
            });
            container(
                column![
                    muted(label),
                    text(day).size(16).font(style::BOLD).color(color),
                ]
                .push(slip)
                .push(
                    button(text(action).size(12))
                        .padding([3, 0])
                        .style(style::quiet)
                        .on_press(Message::Deliver(feature.id, at)),
                )
                .spacing(4),
            )
            .padding([10, 14])
            .width(Fill)
            .style(style::outlined(style::c().base, style::c().line, 8.0))
            .into()
        }))
        .spacing(10);

        let mut page = column![heading]
            .push(self.links(feature))
            .push(stages)
            .push(self.feature_tags(feature.id))
            .spacing(16);
        let blockers: Vec<_> = self
            .feature_work(feature.id)
            .filter(|w| self.is_blocked(w))
            .collect();
        if !blockers.is_empty() {
            page = page.push(self.blockers(blockers));
        }
        let warnings = self.warnings(feature);
        if !warnings.is_empty() {
            let warnings = warnings.into_iter().map(|w| text(w).size(14).into());
            page = page.push(panel(
                "Dates at risk",
                style::c().ageing,
                None,
                Column::with_children(warnings).spacing(8).padding(4),
            ));
        }
        page = page.push(self.schedule(feature));
        let mut others = row![].spacing(6);
        let mut any = false;
        for member in &self.members {
            let work: Vec<_> = self
                .feature_work(feature.id)
                .filter(|w| w.member == member.id)
                .collect();
            if work.is_empty() {
                any = true;
                others = others.push(
                    button(text(&member.name).size(13))
                        .padding([6, 12])
                        .style(style::choice(true))
                        .on_press(Message::NewFor(Kind::Work, member.id)),
                );
            } else {
                page = page.push(self.developer(member, work, roomy));
            }
        }
        if self.members.is_empty() {
            page = page.push(empty("Add developers in Team to give them work here."));
        } else if any {
            page = page.push(
                column![
                    text("Add work for").size(13).color(style::c().muted),
                    others.wrap().vertical_spacing(6),
                ]
                .spacing(6),
            );
        }

        let mut look = markdown::Style::from(&style::theme(self.look));
        look.font = style::FONT;
        look.link_color = style::c().event;
        let notes: El<'_> = match self.feature_text.get(&feature.id) {
            Some(items) if !items.is_empty() => {
                markdown::view(items, markdown::Settings::with_text_size(14, look))
                    .map(Message::OpenLink)
            }
            _ => empty("No notes yet."),
        };
        page = page.push(panel(
            "Notes",
            style::c().muted,
            None,
            column![notes].padding(4),
        ));
        container(page.width(Fill)).padding(22).into()
    }

    /// The feature's pages elsewhere, and how its import went.
    fn links<'a>(&'a self, feature: &'a Feature) -> Option<El<'a>> {
        let small = |label: String, message| {
            button(text(label).size(13).color(style::c().event))
                .padding([4, 0])
                .style(style::quiet)
                .on_press_maybe(message)
        };
        let mut links: Vec<El<'_>> = Vec::new();
        for (label, link) in [("Design", &feature.design), ("Document", &feature.document)] {
            if !link.is_empty() {
                links.push(small(label.into(), Some(Message::OpenLink(link.clone()))).into());
            }
        }
        if !feature.epic.is_empty() {
            let epic = format!("Epic {}", feature.epic);
            match &self.jira.config {
                Some(jira) => {
                    let page = format!("{}/browse/{}", jira.url, feature.epic);
                    links.push(small(epic, Some(Message::OpenLink(page))).into());
                    let (label, message) = match self.importing {
                        Some(_) => ("Reading the epic", None),
                        None => ("Get new tickets", Some(Message::ImportEpic(feature.id))),
                    };
                    links.push(small(label.into(), message).into());
                }
                None => links.push(
                    text(format!("{epic}. Connect Jira to get its tickets."))
                        .size(13)
                        .color(style::c().muted)
                        .into(),
                ),
            }
        }
        if links.is_empty() {
            return None;
        }
        let imported = self.imported.as_ref().filter(|(id, _)| *id == feature.id);
        let imported = imported.map(|(_, words)| text(words).size(13).color(style::c().muted));
        Some(
            column![Row::with_children(links).spacing(18).align_y(Center).wrap()]
                .push(imported)
                .spacing(4)
                .into(),
        )
    }

    /// Everyone's work as bars over the days, with a line for each stage.
    fn schedule<'a>(&'a self, feature: &'a Feature) -> Option<El<'a>> {
        let everything: Vec<_> = self.feature_work(feature.id).collect();
        if everything.is_empty() {
            return None;
        }
        let count_all = everything.len();
        let (done, mut work): (Vec<_>, Vec<_>) = everything
            .into_iter()
            .partition(|w| w.status == Status::Done);
        let toggle = (!done.is_empty()).then(|| {
            let label = if self.timeline_done {
                "Hide done".to_owned()
            } else {
                format!("Show {} done", done.len())
            };
            button(text(label).size(13))
                .padding([6, 12])
                .style(style::choice(true))
                .on_press(Message::TimelineDone(!self.timeline_done))
                .into()
        });
        if self.timeline_done {
            work.extend(done);
        }
        // From when it began to when it was finished, or is due.
        let days = |w: &Work| {
            let end = w.finished.unwrap_or(w.due);
            (w.begins.map(|b| b.min(end)), end)
        };
        let stages: Vec<_> = (0..STAGES.len())
            .filter_map(|at| {
                let day = feature.delivered[at].or(feature.dates[at])?;
                Some((STAGES[at], day))
            })
            .collect();
        let all = || {
            work.iter()
                .flat_map(|w| [days(w).0, Some(days(w).1)])
                .flatten()
                .chain(stages.iter().map(|s| s.1))
                .chain([self.today])
        };
        let (first, last) = (all().min()?, all().max()?);
        let count = |days: i64| u16::try_from(days).unwrap_or(u16::MAX);
        let at = |day: NaiveDate| count((day - first).num_days());
        let total = at(last).saturating_add(1);
        // A stage is reached at the end of its day, so work due then fits.
        let mut marks = vec![("Today", self.today, at(self.today), style::c().today)];
        for (stage, day) in stages {
            marks.push((stage, day, at(day).saturating_add(1), style::c().muted));
        }

        let mut lines = stack![];
        let mut rows = column![].spacing(6);
        let ticks = ticks(first, last);
        let mut scale = row![gap(ticks.first().map_or(total, |t| at(*t)))];
        for (i, &tick) in ticks.iter().enumerate() {
            let line = container(space())
                .width(1)
                .height(Fill)
                .style(style::fill(style::c().line, 0.0));
            lines = lines.push(row![gap(at(tick)), line, gap(total - at(tick))]);
            let until = ticks.get(i + 1).map_or(total, |next| at(*next));
            scale = scale.push(
                container(
                    text(tick.format("%-d %b").to_string())
                        .size(11)
                        .color(style::c().muted)
                        .wrapping(text::Wrapping::None),
                )
                .padding(Padding::ZERO.left(3))
                .width(FillPortion(until - at(tick))),
            );
        }
        rows = rows.push(row![
            name_cell("", style::c().muted),
            scale.width(FillPortion(LANE))
        ]);
        for (name, day, before, color) in marks {
            let line = container(space())
                .width(1)
                .height(Fill)
                .style(style::fill(color.scale_alpha(0.6), 0.0));
            lines = lines.push(row![gap(before), line, gap(total - before)]);
            // Its own background keeps other lines from crossing the date.
            let label = container(
                container(text(day_text(day, self.today)).size(12))
                    .padding([0, 6])
                    .style(style::fill(style::c().base, 0.0)),
            );
            // On the side of the line with more room.
            let lane = if before <= total / 2 {
                row![gap(before), label.width(FillPortion(total - before))]
            } else {
                row![
                    label.width(FillPortion(before)).align_x(iced::Right),
                    gap(total - before)
                ]
            };
            rows = rows.push(
                row![
                    name_cell(name, style::c().muted),
                    lane.width(FillPortion(LANE))
                ]
                .align_y(Center),
            );
        }
        for member in &self.members {
            let mut theirs = work.iter().filter(|w| w.member == member.id).peekable();
            if theirs.peek().is_none() {
                continue;
            }
            rows = rows.push(text(&member.name).size(13).font(style::BOLD));
            for item in theirs {
                let (begins, end) = days(item);
                let done = item.status == Status::Done;
                let color = if done {
                    style::c().muted
                } else if self.is_blocked(item) || item.is_late(self.today) {
                    style::c().late
                } else {
                    style::c().work
                };
                let bar = |width: Length| {
                    let bar = container(space())
                        .width(width)
                        .height(12)
                        .style(style::fill(color, 4.0));
                    let state = match self.in_the_way(item) {
                        Some((reason, since)) => blocked_line(&reason, since, self.today),
                        None => item.status.to_string(),
                    };
                    let from = begins.map_or(String::new(), |b| {
                        format!("{} to ", day_text(b, self.today))
                    });
                    let about = format!(
                        "{}\n{from}{}\n{state}",
                        item.title,
                        day_text(end, self.today)
                    );
                    tooltip(
                        mouse_area(bar)
                            .on_press(Message::EditWork(item.id))
                            .interaction(iced::mouse::Interaction::Pointer),
                        container(text(about).size(12))
                            .padding([6, 10])
                            .max_width(320)
                            .style(style::floating),
                        tooltip::Position::Top,
                    )
                };
                let after = gap(total - at(end) - 1);
                let lane = match begins {
                    Some(begins) => {
                        let before = at(begins);
                        let width = at(end) - before + 1;
                        row![gap(before), bar(FillPortion(width)), after]
                    }
                    // Only its end is known.
                    None => row![gap(at(end)), bar(Length::Fixed(12.0)), gap(total - at(end))],
                };
                let title = if done {
                    style::c().muted
                } else {
                    style::c().text
                };
                rows = rows.push(
                    row![name_cell(&item.title, title), lane.width(FillPortion(LANE))]
                        .align_y(Center),
                );
            }
        }
        let key = [
            ("On track", style::c().work),
            ("Blocked or late", style::c().late),
            ("Done", style::c().muted),
        ]
        .map(|(label, color)| {
            row![
                dot(color, 8.0),
                text(label).size(12).color(style::c().muted)
            ]
            .spacing(6)
            .align_y(Center)
            .into()
        });
        if work.is_empty() {
            rows = rows.push(text("All work is done.").size(13).color(style::c().muted));
        }
        let lines = row![
            space().width(FillPortion(NAMES)),
            lines.width(FillPortion(LANE))
        ];
        let chart = column![
            stack![rows.width(Fill)].push_under(lines.height(Fill)),
            Row::with_children(key).spacing(16),
        ]
        .spacing(12);
        Some(self.section(
            "timeline",
            "Timeline",
            count_all,
            style::c().event,
            toggle,
            container(chart).padding(14).into(),
        ))
    }

    /// Everything in the way, whoever it belongs to.
    fn blockers<'a>(&'a self, work: Vec<&'a Work>) -> El<'a> {
        let mut list = column![].spacing(2);
        for item in work {
            let Some((reason, since)) = self.in_the_way(item) else {
                continue;
            };
            let member = self.owner(item);
            let blocked = since.map_or("Blocked".into(), |s| blocked_text(s, self.today));
            list = list.push(
                button(
                    column![
                        text(reason).size(14),
                        text(format!("{member}, {}. {blocked}", item.title))
                            .size(12)
                            .color(style::c().muted),
                    ]
                    .spacing(3),
                )
                .width(Fill)
                .padding([8, 10])
                .style(style::list_row)
                .on_press(Message::EditWork(item.id)),
            );
        }
        panel("Blockers", style::c().late, None, list)
    }

    /// One developer's part: when it is expected, and their work with its
    /// merge requests. What is done comes last.
    fn developer<'a>(&'a self, member: &'a Member, work: Vec<&'a Work>, roomy: bool) -> El<'a> {
        let (done, open): (Vec<_>, Vec<_>) =
            work.into_iter().partition(|w| w.status == Status::Done);
        let expected = match open.last() {
            Some(last) => format!("Expected {}", day_text(last.due, self.today)),
            None => "All done".into(),
        };
        let late = open.last().is_some_and(|w| w.is_late(self.today));
        let expected = text(expected).size(13).color(if late {
            style::c().late
        } else {
            style::c().muted
        });
        let add = button(text("Add work").size(13))
            .padding([6, 12])
            .style(style::choice(true))
            .on_press(Message::NewFor(Kind::Work, member.id));
        let mut list = column![].spacing(12);
        for item in open.into_iter().chain(done) {
            list = list.push(
                // Done work has no fill of its own to tell it from the next.
                container(
                    column![self.work_card(item)]
                        .push(self.request_list(item, roomy))
                        .spacing(2),
                )
                .padding(1)
                .width(Fill)
                .style(style::outlined(style::c().base, style::c().line, 6.0)),
            );
        }
        panel(
            &member.name,
            style::c().work,
            Some(row![expected, add].spacing(12).align_y(Center).into()),
            list,
        )
    }

    /// The merge requests of a ticket: open ones in full, the rest by name.
    fn request_list<'a>(&'a self, work: &'a Work, roomy: bool) -> Option<El<'a>> {
        if let Some(Err(error)) = self.fetched.tickets.get(&work.ticket) {
            return Some(text(error).size(12).color(style::c().late).into());
        }
        let found = self.merge_requests(work);
        if found.is_empty() {
            return None;
        }
        let (open, closed): (Vec<_>, Vec<_>) = found.iter().partition(|l| l.is_open());
        let mut list = column![];
        for item in open {
            list = list.push(self.review_row(&item.review, roomy));
            if !item.pending.is_empty() {
                list = list.push(
                    container(text(&item.pending).size(12).color(style::c().ageing))
                        // In line with the title, past the age.
                        .padding(Padding::ZERO.left(86).right(14).bottom(8)),
                );
            }
        }
        if !closed.is_empty() {
            let closed = closed.into_iter().map(|l| {
                button(text(format!("{} {}", l.review.reference, l.state)).size(12))
                    .padding([5, 14])
                    .style(style::quiet)
                    .on_press(Message::OpenLink(l.review.url.clone()))
                    .into()
            });
            list = list.push(Row::with_children(closed).wrap());
        }
        Some(list.into())
    }
}

/// The days to write above a timeline: at most six, on Mondays once they are a
/// week or more apart.
fn ticks(first: NaiveDate, last: NaiveDate) -> Vec<NaiveDate> {
    let total = (last - first).num_days() + 1;
    let mut step = 1;
    while total > step * 6 {
        step = match step {
            1 | 2 => step + 1,
            3 => 7,
            _ => step * 2,
        };
    }
    let start = if step >= 7 && week_start(first) != first {
        week_start(first) + Days::new(7)
    } else {
        first
    };
    let mut ticks: Vec<_> = start
        .iter_days()
        .step_by(step as usize)
        .take_while(|day| *day <= last)
        .collect();
    // Too close to the edge to fit its label.
    if ticks.len() > 1
        && ticks
            .last()
            .is_some_and(|t| (last - *t).num_days() * 2 < step)
    {
        ticks.pop();
    }
    ticks
}

/// So many days wide, or nothing.
fn gap(days: u16) -> Option<iced::widget::Space> {
    (days > 0).then(|| space().width(FillPortion(days)))
}

fn name_cell(name: &str, color: Color) -> El<'_> {
    container(
        text(name)
            .size(12)
            .color(color)
            .wrapping(text::Wrapping::WordOrGlyph),
    )
    .padding(Padding::ZERO.right(14))
    .width(FillPortion(NAMES))
    .into()
}

/// A framed block with a coloured heading.
fn panel<'a>(
    title: &'a str,
    color: Color,
    control: Option<El<'a>>,
    body: Column<'a, Message>,
) -> El<'a> {
    let head = row![
        dot(color, 10.0),
        text(title).size(16).font(style::BOLD).width(Fill)
    ]
    .push(control)
    .spacing(10)
    .height(32)
    .align_y(Center);
    container(column![
        container(head)
            .padding([7, 14])
            .style(style::section_head(color, true)),
        container(body).padding(10),
    ])
    .padding(1)
    .width(Fill)
    .style(style::outlined(style::c().base, style::c().line, 8.0))
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timeline_has_a_few_evenly_spaced_dates() {
        let day = |s: &str| s.parse::<NaiveDate>().unwrap();
        let first = day("2026-12-16");
        assert_eq!(ticks(first, first), [first]);
        for length in 1..800 {
            let last = first + Days::new(length);
            let ticks = ticks(first, last);
            assert!((1..=6).contains(&ticks.len()), "{length}: {ticks:?}");
            assert!(ticks.iter().all(|t| (first..=last).contains(t)));
        }
        assert_eq!(ticks(first, day("2027-01-01")).len(), 5, "every third day");
        let weeks = ticks(first, day("2027-01-15"));
        assert_eq!(weeks[..2], [day("2026-12-21"), day("2026-12-28")]);
    }
}
