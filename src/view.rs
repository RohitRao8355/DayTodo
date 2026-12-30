//! Everything drawn on screen.

use crate::app::{App, Editor, Format, HOUR, Kind, Message, Mode, SCHEDULE, TITLE_INPUT};
use crate::model::*;
use crate::reminders::describe;
use crate::style;
use chrono::{Datelike, Days, NaiveDate, Timelike};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::text::{Span, Wrapping};
use iced::widget::{
    Column, Row, button, column, container, hover, markdown, mouse_area, opaque, pick_list, pin,
    responsive, rich_text, row, scrollable, space, span, stack, text, text_editor, text_input,
};
use iced::{Center, Color, Element, Fill, Font, Padding, Shrink, mouse};
use std::fmt;

type El<'a> = Element<'a, Message>;

const CHIP: f32 = 22.0;

impl App {
    pub fn view(&self) -> El<'_> {
        style::wear(self.look);
        let body = match self.mode {
            Mode::Month => self.month(),
            Mode::Week => self.week(),
            Mode::Day => self.day(),
            Mode::Team => self.team(),
            Mode::Features => self.features_page(),
            Mode::Settings => self.settings(),
        };
        let main = column![self.header(), body]
            .spacing(18)
            .padding(Padding::from([20, 24]).bottom(16));
        let base = row![
            self.sidebar(),
            container(main)
                .width(Fill)
                .height(Fill)
                .style(style::fill(style::c().base, 0.0))
        ];

        // Always three layers, so opening one never resets the others.
        let overlay = match &self.editor {
            Some(editor) => self.dialog(editor),
            None => match (&self.sheet, &self.search) {
                (Some(sheet), _) => self.sheet_box(sheet),
                (_, Some(query)) => self.search_box(query),
                _ => self.ghost().unwrap_or_else(|| space().into()),
            },
        };
        let notice = self.notice().unwrap_or_else(|| space().into());
        stack![base, notice, overlay]
            .width(Fill)
            .height(Fill)
            .into()
    }

    fn sidebar(&self) -> El<'_> {
        let day = self.default_day();
        let late = self.overdue().len();

        let mut projects = column![
            container(text("Projects").size(13).color(style::c().muted))
                .padding(Padding::from([0, 10]).bottom(4)),
            self.project_row(None, "All tasks"),
        ]
        .spacing(2);
        for project in &self.projects {
            projects = projects.push(self.project_row(Some(project.id), &project.name));
        }
        let add = text_input("+  Add a project", &self.new_project)
            .on_input(Message::NewProjectInput)
            .on_submit(Message::AddProject)
            .size(14)
            .padding([7, 10])
            .style(style::side_input);

        let mut top = column![
            row![logo(), text("Daytodo").size(20).font(style::BOLD)]
                .spacing(10)
                .align_y(Center),
            column![
                button(with_key(
                    text("New task").size(14).font(style::BOLD),
                    "N",
                    style::c().on_today
                ))
                .width(Fill)
                .padding([9, 12])
                .style(style::primary)
                .on_press(Message::New(Kind::Task, day)),
                button(with_key(text("New event").size(14), "E", style::c().muted))
                    .width(Fill)
                    .padding([9, 12])
                    .style(style::outline)
                    .on_press(Message::New(Kind::Event, day)),
                button(with_key(text("Search").size(14), "/", style::c().muted))
                    .width(Fill)
                    .padding([9, 12])
                    .style(style::quiet)
                    .on_press(Message::OpenSearch),
            ]
            .spacing(8),
        ]
        .spacing(20);
        if late > 0 {
            top = top.push(
                button(row![
                    text("Overdue").size(14).width(Fill),
                    text(late).size(14).font(style::BOLD)
                ])
                .padding([8, 12])
                .style(style::warning)
                .on_press(Message::OpenWeek(self.today)),
            );
        }

        let keys = [
            ("M", "Month", Message::Show(Mode::Month)),
            ("W", "Week", Message::Show(Mode::Week)),
            ("D", "Day", Message::Show(Mode::Day)),
            ("P", "Team", Message::Show(Mode::Team)),
            ("F", "Features", Message::Show(Mode::Features)),
            ("T", "Today", Message::GoToday),
        ]
        .map(|(letter, name, message)| {
            button(
                row![key(letter, style::c().muted), text(name).size(12)]
                    .spacing(6)
                    .align_y(Center),
            )
            .width(90)
            .padding([3, 10])
            .style(style::quiet)
            .on_press(message)
            .into()
        });
        let footer = column![
            container(space())
                .width(Fill)
                .height(1)
                .style(style::fill(style::c().line, 0.0)),
            button(with_key(text("Settings").size(14), "S", style::c().muted))
                .width(Fill)
                .padding([7, 10])
                .style(style::choice(self.mode == Mode::Settings))
                .on_press(Message::Show(Mode::Settings)),
            Row::with_children(keys).wrap().vertical_spacing(2),
        ]
        .spacing(12);

        container(
            column![
                top,
                scrolls(column![projects, add].spacing(8)).height(Fill),
                footer,
            ]
            .spacing(20),
        )
        .padding(20)
        .width(230)
        .height(Fill)
        .style(style::fill(style::c().side, 0.0))
        .into()
    }

    fn project_row<'a>(&'a self, id: Option<i64>, name: &'a str) -> El<'a> {
        let open = self
            .tasks
            .iter()
            .filter(|t| !t.done && (id.is_none() || t.project == id))
            .count();
        let color = id.map_or(style::c().muted, style::project_color);
        let label = row![
            dot(color, 8.0),
            container(text(name).size(14).wrapping(Wrapping::None))
                .width(Fill)
                .clip(true),
        ]
        // Nothing open needs no number.
        .push((open > 0).then(|| text(open).size(13).color(style::c().muted)))
        .spacing(10)
        .align_y(Center);
        let select = button(label)
            .width(Fill)
            .padding([7, 10])
            .style(style::choice(self.filter == id))
            .on_press(Message::Filter(id));

        let Some(id) = id else {
            return select.into();
        };
        if self.confirm_project == Some(id) {
            return column![
                select,
                button(text("Delete project, keep its tasks").size(12))
                    .padding([5, 10])
                    .style(style::danger)
                    .on_press(Message::DeleteProject(id)),
            ]
            .into();
        }
        if self.filter == Some(id) {
            // Offered only on the selected project, away from casual clicks.
            return column![
                select,
                button(text("Delete project").size(12))
                    .padding([5, 10])
                    .style(style::quiet)
                    .on_press(Message::AskDeleteProject(id)),
            ]
            .into();
        }
        select.into()
    }

    fn header(&self) -> El<'_> {
        let title = match self.mode {
            Mode::Month => self.focus.format("%B %Y").to_string(),
            Mode::Week => week_title(week_start(self.focus)),
            Mode::Day => self.focus.format("%A, %-d %B %Y").to_string(),
            Mode::Team => "Team".into(),
            Mode::Features => "Features".into(),
            Mode::Settings => "Settings".into(),
        };
        // The same highlight today gets in the other views.
        let title = text(title).size(28).font(style::BOLD);
        let title = if self.mode == Mode::Day && self.focus == self.today {
            container(title.color(style::c().on_today))
                .padding([2, 12])
                .style(style::fill(style::c().today, 8.0))
        } else {
            container(title)
        };
        let switch = |label, mode| {
            button(text(label).size(14))
                .padding([6, 14])
                .style(style::choice(self.mode == mode))
                .on_press(Message::Show(mode))
        };
        // Only the calendar views have a date to step through.
        let steps =
            (!matches!(self.mode, Mode::Team | Mode::Features | Mode::Settings)).then(|| {
                row![
                    arrow("‹", Message::Step(-1)),
                    button(text("Today").size(14))
                        .padding([6, 12])
                        .style(style::quiet)
                        .on_press(Message::GoToday),
                    arrow("›", Message::Step(1)),
                ]
                .align_y(Center)
            });
        row![
            container(title).width(Fill),
            container(
                row![
                    switch("Month", Mode::Month),
                    switch("Week", Mode::Week),
                    switch("Day", Mode::Day),
                    switch("Team", Mode::Team),
                    switch("Features", Mode::Features)
                ]
                .spacing(2)
            )
            .padding(3)
            .style(style::fill(style::c().panel, 8.0)),
        ]
        .push(steps)
        .push((self.mode == Mode::Settings).then(|| arrow("×", Message::Escape)))
        .spacing(16)
        .align_y(Center)
        .into()
    }

    // ---- Month ----

    fn month(&self) -> El<'_> {
        let weeks = month_weeks(self.focus);
        let names = Row::with_children(weeks[0].iter().map(|day| {
            container(
                text(day.format("%a").to_string())
                    .size(13)
                    .color(style::c().muted),
            )
            .padding([0, 8])
            .width(Fill)
            .into()
        }))
        .spacing(4);

        let grid = responsive(move |size| {
            let gaps = 4.0 * (weeks.len() as f32 - 1.0);
            let height = (size.height - gaps) / weeks.len() as f32;
            // What is left under the date, in chips.
            let slots = ((height - 40.0) / (CHIP + 2.0)).floor().max(1.0) as usize;
            Column::with_children(weeks.iter().map(|week| {
                Row::with_children(week.iter().map(|day| self.month_cell(*day, slots)))
                    .spacing(4)
                    .height(Fill)
                    .into()
            }))
            .spacing(4)
            .into()
        });
        column![names, grid].spacing(8).height(Fill).into()
    }

    fn month_cell(&self, day: NaiveDate, slots: usize) -> El<'_> {
        let outside = day.month() != self.focus.month();
        let mut items: Vec<El<'_>> = Vec::new();
        if day == self.today {
            let late = self.overdue().len();
            if late > 0 {
                items.push(to_week(
                    day,
                    container(
                        text(format!("{late} overdue"))
                            .size(12)
                            .color(style::c().late),
                    )
                    .height(CHIP)
                    .padding([0, 6])
                    .align_y(Center),
                ));
            }
        }
        items.extend(self.events_on(day).map(event_chip));
        items.extend(self.tasks_on(day).map(|t| self.task_chip(t)));

        if items.len() > slots {
            let hidden = items.len() - (slots - 1);
            items.truncate(slots - 1);
            items.push(to_week(
                day,
                container(
                    text(format!("{hidden} more"))
                        .size(12)
                        .color(style::c().muted),
                )
                .height(CHIP)
                .padding([0, 6])
                .align_y(Center),
            ));
        }

        let number = text(day.day()).size(15).font(style::BOLD);
        let number = if day == self.today {
            container(number.color(style::c().on_today))
                .padding([2, 7])
                .style(style::fill(style::c().today, 5.0))
        } else {
            container(number.color(if outside {
                style::c().faint
            } else {
                style::c().text
            }))
            .padding([2, 6])
        };
        let number = to_week(day, number);

        let targeted = self.is_drop_target(day);
        let cell = container(
            column![number, Column::with_children(items).spacing(2)]
                .spacing(4)
                .width(Fill),
        )
        .padding(5)
        .width(Fill)
        .height(Fill)
        .clip(true)
        .style(if targeted {
            style::outlined(style::c().raised, style::c().today, 8.0)
        } else if outside {
            style::outlined(style::c().base, style::c().panel, 8.0)
        } else {
            style::outlined(style::c().panel, style::c().panel, 8.0)
        });

        let cell = self.drop_zone(day, cell);
        let expand = button(text("Expand").size(12))
            .padding([3, 8])
            .style(style::quiet)
            .on_press(Message::OpenWeek(day));
        hover(
            cell,
            container(expand)
                .width(Fill)
                .height(Fill)
                .padding(4)
                .align_x(Horizontal::Right),
        )
    }

    fn task_chip<'a>(&'a self, task: &'a Task) -> El<'a> {
        let color = self.title_color(task);
        let chip = container(
            row![
                check(task, 14.0),
                text(&task.title)
                    .size(13)
                    .color(color)
                    .wrapping(Wrapping::None)
            ]
            .spacing(6)
            .align_y(Center),
        )
        .height(CHIP)
        .width(Fill)
        .padding([0, 6])
        .align_y(Center)
        .clip(true)
        .style(style::fill(self.task_fill(task), 5.0));
        draggable(task, chip)
    }

    // ---- Week ----

    fn week(&self) -> El<'_> {
        let start = week_start(self.focus);
        Row::with_children((0..7).map(|i| self.day_column(start + Days::new(i))))
            .spacing(6)
            .height(Fill)
            .into()
    }

    fn day_column(&self, day: NaiveDate) -> El<'_> {
        let today = day == self.today;
        let color = match day.cmp(&self.today) {
            std::cmp::Ordering::Less => style::c().muted,
            std::cmp::Ordering::Equal => style::c().on_today,
            std::cmp::Ordering::Greater => style::c().text,
        };
        let heading = container(
            column![
                text(day.day())
                    .size(30)
                    .line_height(1.0)
                    .font(style::BOLD)
                    .color(color),
                text(day.format("%A").to_string()).size(13).color(color),
            ]
            .spacing(4),
        )
        .padding([10, 10])
        .width(Fill);
        let heading = if today {
            heading.style(style::fill(style::c().today, 8.0))
        } else {
            heading
        };

        let heading = mouse_area(heading)
            .on_press(Message::OpenDay(day))
            .interaction(mouse::Interaction::Pointer);

        let mut items = column![].spacing(6).width(Fill);
        for event in self.events_on(day) {
            items = items.push(event_card(event));
        }
        items = items.push(self.task_list(day));

        let targeted = self.is_drop_target(day);
        let column = container(column![
            heading,
            scrolls(container(items).padding(6)).height(Fill)
        ])
        .width(Fill)
        .height(Fill)
        .style(if targeted {
            style::outlined(style::c().raised, style::c().today, 8.0)
        } else {
            style::outlined(style::c().panel, style::c().panel, 8.0)
        });
        self.drop_zone(day, column).into()
    }

    /// Overdue tasks (today only), the day's tasks, and a way to add one.
    fn task_list(&self, day: NaiveDate) -> Column<'_, Message> {
        let mut items = column![].spacing(6).width(Fill);
        if day == self.today {
            let late = self.overdue();
            if !late.is_empty() {
                items = items.push(
                    row![
                        text("Overdue").size(13).color(style::c().late).width(Fill),
                        button(text("Do all today").size(12))
                            .padding([3, 6])
                            .style(style::quiet)
                            .on_press(Message::RescheduleOverdue),
                    ]
                    .align_y(Center),
                );
                for task in late {
                    items = items.push(self.task_card(task, true));
                }
                items = items.push(text("Today").size(13).color(style::c().muted));
            }
        }
        for task in self.tasks_on(day) {
            items = items.push(self.task_card(task, false));
        }
        items = items.push(
            button(text("Add task").size(13))
                .width(Fill)
                .padding([7, 10])
                .style(style::quiet)
                .on_press(Message::New(Kind::Task, day)),
        );
        items
    }

    // ---- Day ----

    fn day(&self) -> El<'_> {
        let day = self.focus;
        let targeted = self.is_drop_target(day);
        let tasks = container(
            scrolls(
                container(
                    column![self.task_list(day)]
                        .push(self.my_actions(day))
                        .spacing(14),
                )
                .padding(12),
            )
            .height(Fill),
        )
        .width(Fill)
        .height(Fill)
        .style(if targeted {
            style::outlined(style::c().raised, style::c().today, 8.0)
        } else {
            style::outlined(style::c().panel, style::c().panel, 8.0)
        });

        let mut schedule = column![].spacing(8);
        let all_day: Vec<_> = self.events_on(day).filter(|e| e.time.is_none()).collect();
        if !all_day.is_empty() {
            schedule = schedule.push(
                container(Column::with_children(all_day.into_iter().map(event_card)).spacing(4))
                    .padding(Padding::from([0, 12]).top(12)),
            );
        }
        schedule = schedule.push(scrolls(self.timeline(day)).id(SCHEDULE).height(Fill));
        let schedule = container(schedule)
            .width(Fill)
            .height(Fill)
            .style(style::fill(style::c().panel, 8.0));

        row![self.drop_zone(day, tasks), schedule]
            .spacing(10)
            .height(Fill)
            .into()
    }

    fn timeline(&self, day: NaiveDate) -> El<'_> {
        const GUTTER: f32 = 58.0;
        let height = |minutes: u32| minutes as f32 / 60.0 * HOUR;

        let hours = Column::with_children((0..24).map(|hour| {
            button(
                column![
                    container(space())
                        .width(Fill)
                        .height(1)
                        .style(style::fill(style::c().line, 0.0)),
                    text(format!("{hour:02}:00")).size(12),
                ]
                .spacing(4),
            )
            .width(Fill)
            .height(HOUR)
            .padding([0, 12])
            .style(style::hour)
            .on_press(Message::NewAt(day, hour))
            .into()
        }));

        // Short events, and planned tasks, are drawn and kept apart as if they
        // took half an hour.
        let minutes = |t: chrono::NaiveTime| t.hour() * 60 + t.minute();
        let span = |start, end| {
            let start = minutes(start).min(24 * 60 - 30);
            (start, minutes(end).max(start + 30))
        };
        let mut items: Vec<((u32, u32), Option<El<'_>>)> = Vec::new();
        for event in self.events_on(day) {
            if let Some((start, end)) = event.time {
                let (from, to) = span(start, end);
                items.push(((from, to), Some(event_block(event, height(to - from)))));
            }
        }
        for task in self.tasks_on(day) {
            if let Some(at) = task.alarm.time {
                let (from, to) = span(at, at);
                items.push(((from, to), Some(self.task_block(task, height(to - from)))));
            }
        }
        // Laying out needs them in order.
        items.sort_by_key(|item| item.0);
        let (spans, mut cards): (Vec<_>, Vec<_>) = items.into_iter().unzip();
        let mut blocks = column![];
        let mut at = 0;
        for cluster in lay_out(&spans) {
            blocks = blocks.push(space().height(height(cluster.start - at)));
            let mut end = cluster.start;
            let lanes = cluster.lanes.iter().map(|lane| {
                let mut column = column![].width(Fill);
                let mut at = cluster.start;
                for &i in lane {
                    let (from, to) = spans[i];
                    column = column
                        .push(space().height(height(from - at)))
                        .push(cards[i].take().unwrap_or_else(|| space().into()));
                    at = to;
                }
                end = end.max(at);
                column.into()
            });
            blocks = blocks.push(Row::with_children(lanes).spacing(4));
            at = end;
        }
        let blocks = container(blocks).padding(Padding::ZERO.left(GUTTER).right(12));

        let now: El<'_> = if day == self.today {
            let minutes = self.now.hour() * 60 + self.now.minute();
            column![
                space().height(height(minutes)),
                container(space())
                    .width(Fill)
                    .height(2)
                    .style(style::fill(style::c().today, 1.0)),
            ]
            .padding(Padding::ZERO.left(GUTTER - 6.0).right(12))
            .into()
        } else {
            space().into()
        };
        // Where a dragged task would go.
        let target: El<'_> = match &self.drag {
            Some(drag) if drag.active && drag.over == Some(day) && drag.time.is_some() => {
                let time = drag.time.unwrap_or_default();
                column![
                    space().height((height(minutes(time)) - 10.0).max(0.0)),
                    row![
                        container(space())
                            .width(Fill)
                            .height(2)
                            .style(style::fill(style::c().today, 1.0)),
                        container(
                            text(time.format("%H:%M").to_string())
                                .size(12)
                                .color(style::c().on_today)
                        )
                        .padding([2, 6])
                        .style(style::fill(style::c().today, 4.0)),
                    ]
                    .align_y(Center),
                ]
                .padding(Padding::ZERO.left(GUTTER - 6.0).right(12))
                .into()
            }
            _ => space().into(),
        };
        let timeline = stack![hours, blocks, now, target];
        if self.drag.is_some() {
            mouse_area(timeline)
                .on_move(move |at| Message::DragAt(day, at.y))
                .on_exit(Message::LeaveHours)
                .into()
        } else {
            timeline.into()
        }
    }

    /// A task planned for a time, in the day's schedule.
    fn task_block<'a>(&'a self, task: &'a Task, height: f32) -> El<'a> {
        let when = task.alarm.time.map(|t| t.format("%H:%M").to_string());
        let content = row![
            check(task, 14.0),
            text(&task.title)
                .size(14)
                .color(self.title_color(task))
                .wrapping(Wrapping::None),
            text(when.unwrap_or_default())
                .size(12)
                .color(style::c().muted)
                .wrapping(Wrapping::None),
        ]
        .spacing(8)
        .align_y(Center);
        let card = container(content)
            .width(Fill)
            .height(Fill)
            .padding([0, 9])
            .align_y(Center)
            .clip(true)
            .style(style::outlined(style::c().raised, style::c().line, 5.0));
        container(draggable(task, card))
            .height(height)
            .padding(Padding::ZERO.top(1).bottom(1))
            .into()
    }

    fn task_card<'a>(&'a self, task: &'a Task, in_overdue: bool) -> El<'a> {
        let mut details = column![title(task, 14.0, self.title_color(task))].spacing(5);
        if let Some(project) = self.projects.iter().find(|p| Some(p.id) == task.project) {
            details = details.push(
                row![
                    dot(style::project_color(project.id), 7.0),
                    text(&project.name).size(12).color(style::c().muted)
                ]
                .spacing(6)
                .align_y(Center),
            );
        }
        if task.repeat != Repeat::Never {
            details = details.push(
                text(task.repeat.to_string())
                    .size(12)
                    .color(style::c().muted),
            );
        }
        if let Some(when) = describe(task.alarm.time, task.alarm.remind) {
            details = details.push(text(when).size(12).color(style::c().muted));
        }
        if !task.steps.is_empty() {
            let done = task.steps.iter().filter(|s| s.done).count();
            let all = task.steps.len();
            details = details.push(
                text(format!("{done} of {all} subtasks"))
                    .size(12)
                    .color(style::c().muted),
            );
        }
        if let Some(items) = self.task_text.get(&task.id) {
            let mut look = markdown::Style::from(&style::theme(self.look));
            look.font = style::FONT;
            look.link_color = style::c().event;
            let size = 12.into();
            // A heading is no bigger than the rest: this is only a glimpse.
            let settings = markdown::Settings {
                h1_size: size,
                h2_size: size,
                h3_size: size,
                ..markdown::Settings::with_text_size(size, look)
            };
            details = details.push(
                container(markdown::view(items, settings).map(Message::OpenLink))
                    .max_height(34)
                    .clip(true),
            );
        }
        if in_overdue {
            details = details.push(
                text(task.date.format("%a %-d %b").to_string())
                    .size(12)
                    .color(style::c().late),
            );
            details = details.push(
                button(text("Do today").size(12))
                    .padding([4, 8])
                    .style(style::choice(true))
                    .on_press(Message::RescheduleToday(task.id)),
            );
        }
        let card = container(
            row![
                container(check(task, 16.0)).padding(Padding::ZERO.top(2)),
                details.width(Fill)
            ]
            .spacing(8),
        )
        .padding(9)
        .width(Fill)
        .style(style::fill(self.task_fill(task), 6.0));
        draggable(task, card)
    }

    fn task_fill(&self, task: &Task) -> Color {
        match task.project {
            _ if task.done => Color::TRANSPARENT,
            Some(project) => style::project_card(project),
            None => style::c().raised,
        }
    }

    // ---- Dragging ----

    fn is_drop_target(&self, day: NaiveDate) -> bool {
        self.drag
            .as_ref()
            .is_some_and(|d| d.active && d.over == Some(day))
    }

    /// Reports the pointer only while a task is held, so that ordinary mouse
    /// movement does not redraw the window.
    fn drop_zone<'a>(
        &self,
        day: NaiveDate,
        content: impl Into<El<'a>>,
    ) -> iced::widget::MouseArea<'a, Message> {
        // What is inside takes its own clicks, so this is the empty part.
        let area = mouse_area(content).on_press(Message::New(Kind::Task, day));
        if self.drag.is_some() {
            area.on_move(move |_| Message::DragOver(day))
                .on_exit(Message::DragOut(day))
        } else {
            area
        }
    }

    /// The card that follows the pointer.
    fn ghost(&self) -> Option<El<'_>> {
        let drag = self.drag.as_ref().filter(|d| d.active)?;
        let task = self.task(drag.task)?;
        let card = container(text(&task.title).size(14))
            .padding([8, 12])
            .max_width(220)
            .style(style::floating);
        Some(pin(card).x(drag.at.x + 10.0).y(drag.at.y + 8.0).into())
    }

    fn title_color(&self, task: &Task) -> Color {
        let held = self
            .drag
            .as_ref()
            .is_some_and(|d| d.active && d.task == task.id);
        if held || task.done {
            style::c().muted
        } else if self.is_overdue(task) {
            style::c().late
        } else {
            style::c().text
        }
    }

    // ---- Notices and dialog ----

    fn notice(&self) -> Option<El<'_>> {
        let content = if let Some(error) = &self.error {
            row![
                text(error).size(14).color(style::c().late),
                button(text("Dismiss").size(14))
                    .style(style::quiet)
                    .on_press(Message::DismissNotice),
            ]
        } else {
            let title = self.deleted.as_ref()?.title();
            row![
                text(format!("Deleted “{}”", shorten(title, 40))).size(14),
                button(text("Undo").size(14).font(style::BOLD))
                    .style(style::choice(true))
                    .on_press(Message::Undo),
                button(text("Dismiss").size(14))
                    .style(style::quiet)
                    .on_press(Message::DismissNotice),
            ]
        };
        let toast = container(content.spacing(10).align_y(Center))
            .padding([8, 14])
            .style(style::floating);
        Some(
            container(opaque(toast))
                .width(Fill)
                .height(Fill)
                .padding(24)
                .align_x(Horizontal::Center)
                .align_y(Vertical::Bottom)
                .into(),
        )
    }

    fn dialog<'a>(&'a self, editor: &'a Editor) -> El<'a> {
        let heading = match (editor.kind, editor.id) {
            (Kind::Task, 0) => "New task",
            (Kind::Task, _) => "Edit task",
            (Kind::Event, 0) => "New event",
            (Kind::Event, _) => "Edit event",
            (Kind::Work, 0) => "New work",
            (Kind::Work, _) => "Edit work",
            (Kind::Action, 0) => "New 1:1 action item",
            (Kind::Action, _) => "Edit 1:1 action item",
            (Kind::Note, 0) => "New 1:1 note",
            (Kind::Note, _) => "Edit 1:1 note",
            (Kind::Leave, 0) => "New leave",
            (Kind::Leave, _) => "Edit leave",
            (Kind::Member, 0) => "Add developer",
            (Kind::Member, _) => "Edit developer",
            (Kind::Feature, 0) => "New feature",
            (Kind::Feature, _) => "Edit feature",
            (Kind::Gitlab, 0) => "Connect GitLab",
            (Kind::Gitlab, _) => "GitLab connection",
            (Kind::Jira, 0) => "Connect Jira",
            (Kind::Jira, _) => "Jira connection",
        };
        let member = self
            .members
            .iter()
            .find(|m| m.id == editor.member)
            .map_or("Developer", |m| m.name.as_str());
        let hint = match editor.kind {
            Kind::Task if editor.id == 0 => "Send report tomorrow 5pm",
            Kind::Task | Kind::Action => "What needs doing?",
            Kind::Event => "What is happening?",
            Kind::Work => "What are they working on?",
            Kind::Feature => "Name of the feature",
            Kind::Note => "What did you talk about?",
            Kind::Leave => "Note, optional",
            Kind::Member => "Name",
            Kind::Gitlab => "https://gitlab.example.com",
            Kind::Jira => "https://jira.example.com",
        };
        let title: El<'_> = if editor.kind == Kind::Note {
            column![
                format_bar(),
                rich_editor(&editor.note, hint)
                    .id(TITLE_INPUT)
                    .size(15)
                    .padding([10, 12])
                    .height(300),
            ]
            .spacing(8)
            .into()
        } else {
            text_input(hint, &editor.title)
                .id(TITLE_INPUT)
                .on_input(Message::Title)
                .on_submit(Message::Save)
                .size(16)
                .padding([10, 12])
                .style(style::input)
                .into()
        };

        let mut fields = column![title].spacing(18).width(Fill);
        if let Some(quick) = editor.quick(self.today) {
            let date = quick.date.unwrap_or(editor.date);
            let time = quick.time.map(|t| t.format(" at %H:%M").to_string());
            fields = fields.push(
                row![
                    text(format!(
                        "“{}” on {}{}",
                        shorten(&quick.title, 30),
                        date.format("%a %-d %b"),
                        time.unwrap_or_default()
                    ))
                    .size(13)
                    .color(style::c().event)
                    .width(Fill),
                    button(text("Keep as typed").size(12))
                        .padding([4, 8])
                        .style(style::quiet)
                        .on_press(Message::KeepTitle),
                ]
                .spacing(8)
                .align_y(Center),
            );
        }
        match editor.kind {
            Kind::Task => {
                let mut options = vec![ProjectChoice(None, "No project".into())];
                options.extend(
                    self.projects
                        .iter()
                        .map(|p| ProjectChoice(Some(p.id), p.name.clone())),
                );
                let selected = options.iter().find(|o| o.0 == editor.project).cloned();
                fields = fields
                    .push(field(
                        "Project",
                        pick_list(options, selected, |c| Message::Project(c.0))
                            .width(Fill)
                            .text_size(14)
                            .padding([8, 12])
                            .style(style::select)
                            .menu_style(style::select_menu),
                    ))
                    .push(field(
                        "Priority",
                        Row::with_children(Priority::ALL.map(|p| {
                            button(
                                row![
                                    dot(style::priority_color(p), 8.0),
                                    text(p.to_string()).size(13)
                                ]
                                .spacing(6)
                                .align_y(Center),
                            )
                            .padding([6, 10])
                            .style(style::choice(editor.priority == p))
                            .on_press(Message::Priority(p))
                            .into()
                        }))
                        .spacing(2),
                    ));
            }
            Kind::Event => {
                let time = |hint, value, message: fn(String) -> Message| {
                    text_input(hint, value)
                        .on_input(message)
                        .on_submit(Message::Save)
                        .size(14)
                        .padding([8, 12])
                        .style(style::input)
                };
                fields = fields.push(field(
                    "Time, leave empty for all day",
                    row![
                        time("09:30", &editor.start, Message::Start),
                        text("to").size(14).color(style::c().muted),
                        time("10:30", &editor.end, Message::End),
                    ]
                    .spacing(10)
                    .align_y(Center),
                ));
            }
            Kind::Work => {
                let mut options = vec![ProjectChoice(None, "No feature".into())];
                options.extend(
                    self.features
                        .iter()
                        .filter(|f| !f.archived || Some(f.id) == editor.feature)
                        .map(|f| ProjectChoice(Some(f.id), f.name.clone())),
                );
                let selected = options.iter().find(|o| o.0 == editor.feature).cloned();
                let known = ticket_id(&editor.ticket).and_then(|id| self.ticket(&id));
                let status: El<'_> = match known {
                    Some(ticket) => text(format!("{}, from Jira", ticket.status))
                        .size(14)
                        .into(),
                    None => Row::with_children(Status::ALL.map(|s| {
                        button(text(s.to_string()).size(13))
                            .padding([6, 9])
                            .style(style::choice(editor.status == s))
                            .on_press(Message::Status(s))
                            .into()
                    }))
                    .spacing(2)
                    .into(),
                };
                fields = fields
                    .push(
                        row![
                            container(field(
                                "Ticket, optional",
                                text_input("AB-101", &editor.ticket)
                                    .on_input(Message::Ticket)
                                    .on_submit(Message::Save)
                                    .size(14)
                                    .padding([8, 12])
                                    .style(style::input),
                            ))
                            .width(Fill),
                            container(field(
                                "Feature",
                                pick_list(options, selected, |c| Message::Feature(c.0))
                                    .width(Fill)
                                    .text_size(14)
                                    .padding([8, 12])
                                    .style(style::select)
                                    .menu_style(style::select_menu),
                            ))
                            .width(Fill),
                        ]
                        .spacing(12),
                    )
                    .push(note(
                        "A ticket brings its status from Jira and its merge requests from GitLab. \
                         Leave the title empty to use the ticket's.",
                    ))
                    .push(field("Dates, choose one and then pick its day", {
                        let day = |label, day: Option<NaiveDate>, begins| {
                            let day = day.map_or("not set".into(), |d| day_text(d, self.today));
                            button(text(format!("{label} {day}")).size(13))
                                .padding([6, 12])
                                .style(style::choice(editor.picks_last == begins))
                                .on_press(Message::PickLast(begins))
                        };
                        row![
                            day("Begins", editor.begins, true),
                            day("Due", Some(editor.date), false),
                        ]
                        .spacing(2)
                    }))
                    .push(field("Status", status))
                    .push(field(
                        "Blocked by, leave empty if nothing is in the way",
                        text_input("Waiting for API access", &editor.blocker)
                            .on_input(Message::Blocker)
                            .on_submit(Message::Save)
                            .size(14)
                            .padding([8, 12])
                            .style(style::input),
                    ))
                    .push(field(
                        "Waits for other work or features, optional",
                        self.wait_picker(editor),
                    ));
            }
            Kind::Action => {
                let who = |label, mine| {
                    button(text(label).size(13))
                        .padding([6, 12])
                        .style(style::choice(editor.mine == mine))
                        .on_press(Message::Mine(mine))
                };
                fields = fields.push(field(
                    "Who will do it",
                    row![who(member, false), who("Me", true)].spacing(2),
                ));
            }
            Kind::Note => {}
            Kind::Feature => {
                let stages = Row::with_children([0, 1, 2].map(|at| {
                    let day = editor.dates[at];
                    let day = day.map_or("Not set".into(), |day| day_text(day, self.today));
                    field(
                        STAGES[at],
                        button(text(day).size(13))
                            .padding([6, 12])
                            .style(style::choice(editor.stage == at))
                            .on_press(Message::PickStage(at)),
                    )
                }));
                fields = fields
                    .push(stages.spacing(18))
                    .push(note("Choose one of these, then pick when it is expected."))
                    .push(line(
                        "Epic in Jira, optional",
                        "AB-100",
                        &editor.ticket,
                        Message::Ticket,
                    ))
                    .push(note(
                        "The epic's tickets are added as work for whoever has them in Jira.",
                    ))
                    .push(line(
                        "Design link, optional",
                        "https://",
                        &editor.design,
                        Message::Design,
                    ))
                    .push(line(
                        "Document link, optional",
                        "https://",
                        &editor.document,
                        Message::Document,
                    ))
                    .push(field(
                        "Notes",
                        column![
                            format_bar(),
                            rich_editor(&editor.note, "Requirement, planning, designs")
                                .size(14)
                                .padding([8, 12])
                                .height(240),
                        ]
                        .spacing(6),
                    ));
            }
            Kind::Leave => {
                let end = |label, day, last| {
                    let day = day_text(day, self.today);
                    field(
                        label,
                        button(text(day).size(13))
                            .padding([6, 12])
                            .style(style::choice(editor.picks_last == last))
                            .on_press(Message::PickLast(last)),
                    )
                };
                fields = fields
                    .push(
                        row![
                            end("First day", editor.date, false),
                            end("Last day", editor.last, true),
                        ]
                        .spacing(18),
                    )
                    .push(note("Choose one of these, then pick its date."));
                if editor.last == editor.date {
                    fields = fields.push(field(
                        "How much of the day",
                        Row::with_children(DayPart::ALL.map(|part| {
                            let label = match part {
                                DayPart::Full => "Full day",
                                DayPart::Morning => "Morning",
                                DayPart::Afternoon => "Afternoon",
                            };
                            button(text(label).size(13))
                                .padding([6, 12])
                                .style(style::choice(editor.part == part))
                                .on_press(Message::Part(part))
                                .into()
                        }))
                        .spacing(2),
                    ));
                }
            }
            Kind::Member => {
                fields = fields
                    .push(field(
                        "Email or GitLab username",
                        text_input("name@company.com", &editor.contact)
                            .on_input(Message::Contact)
                            .on_submit(Message::Save)
                            .size(14)
                            .padding([8, 12])
                            .style(style::input),
                    ))
                    .push(note(
                        "Used to find their merge requests in GitLab and their sprint in Jira. For Jira, an email works best.",
                    ))
                    .push(field(
                        "Timesheet link, optional",
                        text_input("https://", &editor.timesheet)
                            .on_input(Message::Timesheet)
                            .on_submit(Message::Save)
                            .size(14)
                            .padding([8, 12])
                            .style(style::input),
                    ));
            }
            Kind::Gitlab | Kind::Jira => {
                let hint = if editor.id == 0 {
                    "Paste your token"
                } else {
                    "Leave empty to keep the saved token"
                };
                fields = fields
                    .push(field(
                        "Personal access token",
                        text_input(hint, &editor.contact)
                            .secure(true)
                            .on_input(Message::Contact)
                            .on_submit(Message::Save)
                            .size(14)
                            .padding([8, 12])
                            .style(style::input),
                    ))
                    .push(note(if editor.kind == Kind::Jira {
                        "In Jira, open your profile, then Personal Access Tokens, and create one. \
                         It can do whatever your account can, but Daytodo only reads. The token is \
                         saved on this computer, readable only by you."
                    } else {
                        "In GitLab, open your profile preferences, then Access tokens, and make \
                         one with only the read_api scope. Daytodo never changes anything in \
                         GitLab. The token is saved on this computer, readable only by you."
                    }));
                if editor.title.trim_start().starts_with("http://") {
                    fields = fields.push(
                        text("This address is not encrypted, so others on the network could read your token. Use https if your server supports it.")
                            .size(13)
                            .color(style::c().late),
                    );
                }
            }
        }
        let reminds = !matches!(editor.kind, Kind::Member | Kind::Gitlab | Kind::Jira);
        if reminds && !editor.start.trim().is_empty() {
            fields = fields.push(field(
                "Remind me before",
                Row::with_children(REMIND_CHOICES.map(|minutes| {
                    button(text(remind_label(minutes)).size(13))
                        .padding([6, 9])
                        .style(style::choice(editor.remind == minutes))
                        .on_press(Message::Remind(minutes))
                        .into()
                }))
                .spacing(2)
                .wrap(),
            ));
        }
        if matches!(editor.kind, Kind::Task | Kind::Event) {
            fields = fields.push(field("Repeat", repeat_picker(editor)));
        }
        if editor.kind == Kind::Task {
            fields = fields.push(field("Subtasks", steps(editor))).push(field(
                "Notes",
                column![
                    format_bar(),
                    rich_editor(&editor.note, "Anything worth remembering")
                        .size(14)
                        .padding([8, 12])
                        .height(120),
                ]
                .spacing(6),
            ));
        }
        let first = editor.first_date();
        if first != editor.date {
            fields = fields.push(
                text(format!("Starts {}.", first.format("%A, %-d %B")))
                    .size(13)
                    .color(style::c().text),
            );
        }
        if editor.kind == Kind::Event && editor.id != 0 && editor.repeat != Repeat::Never {
            fields = fields.push(
                text("Changes apply to every occurrence.")
                    .size(12)
                    .color(style::c().muted),
            );
        }

        let mut actions = row![].spacing(8).align_y(Center);
        if editor.id != 0 && !matches!(editor.kind, Kind::Member | Kind::Feature) {
            let label = match editor.kind {
                Kind::Task => "Delete task",
                Kind::Event => "Delete event",
                Kind::Work => "Delete work",
                Kind::Action => "Delete item",
                Kind::Note => "Delete note",
                Kind::Leave => "Delete leave",
                Kind::Member | Kind::Feature => "",
                Kind::Gitlab | Kind::Jira => "Disconnect",
            };
            actions = actions.push(
                button(text(label).size(14))
                    .padding([9, 12])
                    .style(style::danger)
                    .on_press(Message::Delete),
            );
        }
        let save = match (editor.kind, editor.id) {
            (Kind::Task, 0) => "Add task",
            (Kind::Event, 0) => "Add event",
            (Kind::Work, 0) => "Add work",
            (Kind::Action, 0) => "Add action item",
            (Kind::Note, 0) => "Save note",
            (Kind::Leave, 0) => "Save leave",
            (Kind::Member, 0) => "Add to team",
            (Kind::Feature, 0) => "Add feature",
            (Kind::Gitlab | Kind::Jira, 0) => "Connect",
            _ => "Save changes",
        };
        actions = actions
            .push(
                text(editor.error.unwrap_or_default())
                    .size(13)
                    .color(style::c().late)
                    .width(Fill),
            )
            .push(
                button(text("Cancel").size(14))
                    .padding([9, 14])
                    .style(style::quiet)
                    .on_press(Message::CloseEditor),
            )
            .push(
                button(text(save).size(14).font(style::BOLD))
                    .padding([9, 16])
                    .style(style::primary)
                    .on_press(Message::Save),
            );

        // A task has the most to fill in, more than a small window is high.
        let fields: El<'_> = if matches!(editor.kind, Kind::Task | Kind::Work | Kind::Feature) {
            container(scrolls(container(fields).padding(Padding::ZERO.right(14))))
                .width(Fill)
                .max_height(470)
                .into()
        } else {
            fields.into()
        };
        let dated = !matches!(editor.kind, Kind::Member | Kind::Gitlab | Kind::Jira);
        let panel = container(
            column![
                text(heading).size(20).font(style::BOLD),
                row![fields]
                    .push(dated.then(|| self.date_picker(editor)))
                    .spacing(28),
                actions,
            ]
            .spacing(20),
        )
        .padding(24)
        .width(if dated { 740 } else { 480 })
        .style(|theme| container::Style {
            background: Some(style::c().panel.into()),
            ..style::floating(theme)
        });

        opaque(
            container(panel)
                .center(Fill)
                .style(style::fill(Color::BLACK.scale_alpha(0.55), 0.0)),
        )
    }

    /// What some work waits for, and a list to add more from.
    fn wait_picker<'a>(&'a self, editor: &'a Editor) -> El<'a> {
        let mut list = column![].spacing(4);
        for &wait in &editor.waits {
            list = list.push(
                row![
                    text(self.wait_name(wait)).size(14).width(Fill),
                    button(text("Remove").size(12))
                        .padding([3, 6])
                        .style(style::quiet)
                        .on_press(Message::RemoveWait(wait)),
                ]
                .spacing(10)
                .align_y(Center),
            );
        }
        let work = self.work.iter().map(|w| Wait::Work(w.id));
        let features = self
            .features
            .iter()
            .filter(|f| Some(f.id) != editor.feature);
        let options: Vec<_> = work
            .chain(features.map(|f| Wait::Feature(f.id)))
            .filter(|w| !editor.waits.contains(w) && !self.is_over(*w))
            // Two that wait for each other would never begin.
            .filter(|w| editor.id == 0 || !self.leads_to(*w, editor.id))
            .map(|w| WaitChoice(w, self.wait_name(w)))
            .collect();
        list.push(
            pick_list(options, None::<WaitChoice>, |c| Message::AddWait(c.0))
                .placeholder("Nothing to wait for, or choose here")
                .width(Fill)
                .text_size(14)
                .padding([8, 12])
                .style(style::select)
                .menu_style(style::select_menu),
        )
        .into()
    }

    fn date_picker<'a>(&'a self, editor: &'a Editor) -> El<'a> {
        let weeks = month_weeks(editor.month);
        let names = Row::with_children(weeks[0].map(|day| {
            text(day.format("%a").to_string()[..2].to_owned())
                .size(12)
                .color(style::c().muted)
                .width(34)
                .center()
                .into()
        }));
        let mut grid = column![names].spacing(2);
        for week in weeks {
            grid = grid.push(Row::with_children(week.map(|day| {
                button(text(day.day()).size(13).center().width(Fill))
                    .width(34)
                    .padding([6, 0])
                    .style(style::picker_day(
                        match editor.kind {
                            Kind::Leave => (editor.date..=editor.last).contains(&day),
                            Kind::Feature => editor.dates[editor.stage] == Some(day),
                            Kind::Work if editor.picks_last => editor.begins == Some(day),
                            _ => day == editor.date,
                        },
                        day == self.today,
                        day.month() != editor.month.month(),
                    ))
                    .on_press(Message::Date(day))
                    .into()
            })));
        }
        let quick = |label, day| {
            button(text(label).size(13))
                .padding([6, 9])
                .style(style::quiet)
                .on_press(Message::Date(day))
        };
        let chosen = editor.date.format("%A, %-d %B %Y");
        let chosen = match editor.kind {
            Kind::Work if editor.picks_last => match editor.begins {
                Some(day) => format!("Begins {}", day.format("%A, %-d %B %Y")),
                None => "No day to begin yet".into(),
            },
            Kind::Work | Kind::Action => format!("Due {chosen}"),
            Kind::Leave if editor.last != editor.date => {
                let days = (editor.last - editor.date).num_days() + 1;
                format!("{days} days, weekends included")
            }
            Kind::Feature => match editor.dates[editor.stage] {
                Some(day) => format!("{} on {}", STAGES[editor.stage], day.format("%a %-d %b %Y")),
                None => format!("No {} date yet", STAGES[editor.stage]),
            },
            _ => chosen.to_string(),
        };
        let clears = match editor.kind {
            Kind::Feature => editor.dates[editor.stage].is_some(),
            Kind::Work => editor.picks_last && editor.begins.is_some(),
            _ => false,
        };
        let clear = clears.then(|| {
            button(text("Clear this date").size(13))
                .padding([6, 9])
                .style(style::quiet)
                .on_press(Message::ClearStage)
        });
        let away = (editor.kind == Kind::Work)
            .then(|| self.away_label(editor.member, editor.date))
            .flatten();
        column![
            column![text(chosen).size(14)].push(away).spacing(4),
            row![
                text(editor.month.format("%B %Y").to_string())
                    .size(13)
                    .color(style::c().muted)
                    .width(Fill),
                arrow("‹", Message::PickerStep(-1)),
                arrow("›", Message::PickerStep(1)),
            ]
            .align_y(Center),
            grid,
            row![
                quick("Today", self.today),
                quick("Tomorrow", self.today + Days::new(1)),
                quick("Next week", week_start(self.today) + Days::new(7)),
            ],
        ]
        .push(clear)
        .push(
            (!matches!(
                editor.kind,
                Kind::Event | Kind::Note | Kind::Leave | Kind::Feature
            ))
            .then(|| {
                row![
                    text("Time").size(13).color(style::c().muted),
                    text_input("Optional, like 17:30", &editor.start)
                        .on_input(Message::Start)
                        .on_submit(Message::Save)
                        .size(14)
                        .padding([7, 10])
                        .style(style::input),
                ]
                .spacing(12)
                .align_y(Center)
            }),
        )
        .spacing(8)
        .width(238)
        .into()
    }
}

// ---- Small shared pieces ----

/// Scrolls down, with a thin bar in a wider strip that is easy to grab.
pub fn scrolls<'a>(content: impl Into<El<'a>>) -> scrollable::Scrollable<'a, Message> {
    let bar = scrollable::Scrollbar::new().width(8).scroller_width(4);
    scrollable(content)
        .direction(scrollable::Direction::Vertical(bar))
        .style(style::scroll)
}

#[derive(Debug, Clone, PartialEq)]
struct ProjectChoice(Option<i64>, String);

impl fmt::Display for ProjectChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.1)
    }
}

#[derive(Debug, Clone, PartialEq)]
struct WaitChoice(Wait, String);

impl fmt::Display for WaitChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.1)
    }
}

/// A labelled line to type in.
fn line<'a>(
    label: &'a str,
    hint: &'a str,
    value: &'a str,
    message: fn(String) -> Message,
) -> El<'a> {
    field(
        label,
        text_input(hint, value)
            .on_input(message)
            .on_submit(Message::Save)
            .size(14)
            .padding([8, 12])
            .style(style::input),
    )
}

fn note(message: &str) -> El<'_> {
    text(message).size(13).color(style::c().muted).into()
}

fn field<'a>(label: &'a str, content: impl Into<El<'a>>) -> El<'a> {
    column![text(label).size(13).color(style::c().muted), content.into()]
        .spacing(6)
        .into()
}

fn steps(editor: &Editor) -> El<'_> {
    let mut list = column![].spacing(6);
    for (at, step) in editor.steps.iter().enumerate() {
        let color = if step.done {
            style::c().muted
        } else {
            style::c().text
        };
        list = list.push(
            row![
                tick(Priority::None, step.done, 16.0).on_press(Message::ToggleStep(at)),
                text(&step.title).size(14).color(color).width(Fill),
                button(text("Remove").size(12))
                    .padding([3, 6])
                    .style(style::quiet)
                    .on_press(Message::RemoveStep(at)),
            ]
            .spacing(10)
            .align_y(Center),
        );
    }
    list.push(
        text_input("Add a subtask, then press Enter", &editor.new_step)
            .on_input(Message::NewStep)
            .on_submit(Message::AddStep)
            .size(14)
            .padding([8, 12])
            .style(style::input),
    )
    .into()
}

/// Where Markdown is typed, with Ctrl+B and Ctrl+I.
fn rich_editor<'a>(
    content: &'a text_editor::Content,
    hint: &'a str,
) -> text_editor::TextEditor<'a, iced::advanced::text::highlighter::PlainText, Message> {
    text_editor(content)
        .placeholder(hint)
        .on_action(Message::NoteText)
        .key_binding(|press| {
            use iced::keyboard::Key;
            use text_editor::Binding;
            let format = match press.key.as_ref() {
                Key::Character("b") => Format::Bold,
                Key::Character("i") => Format::Italic,
                _ => return Binding::from_key_press(press),
            };
            if press.modifiers.command() {
                return Some(Binding::Custom(Message::Format(format)));
            }
            Binding::from_key_press(press)
        })
        .style(style::editor)
}

/// Buttons that add Markdown to a note.
fn format_bar<'a>() -> El<'a> {
    let mut bar = row![].spacing(4).align_y(Center);
    for (label, format) in [
        ("Bold", Format::Bold),
        ("Italic", Format::Italic),
        ("Heading", Format::Heading),
        ("List", Format::List),
    ] {
        bar = bar.push(
            button(text(label).size(12))
                .padding([4, 8])
                .style(style::quiet)
                .on_press(Message::Format(format)),
        );
    }
    bar.push(
        text("Or type Markdown, like **bold**")
            .size(12)
            .color(style::c().muted),
    )
    .into()
}

/// The kinds of repeat and, for weekly ones, which days.
fn repeat_picker(editor: &Editor) -> El<'_> {
    let weekly = match editor.repeat {
        Repeat::Weekly(days) if days != DaySet::WORK_WEEK => editor.repeat,
        _ => Repeat::Weekly(DaySet::only(editor.date.weekday())),
    };
    let kinds = [
        ("Never", Repeat::Never),
        ("Every day", Repeat::Daily),
        ("Weekdays", Repeat::WEEKDAYS),
        ("Weekly", weekly),
        ("Monthly", Repeat::Monthly),
    ];
    let kinds = Row::with_children(kinds.map(|(label, repeat)| {
        button(text(label).size(13))
            .padding([6, 9])
            .style(style::choice(editor.repeat == repeat))
            .on_press(Message::Repeat(repeat))
            .into()
    }))
    .spacing(2);

    let Repeat::Weekly(days) = editor.repeat else {
        return kinds.into();
    };
    let days = Row::with_children(DaySet::WEEK.map(|day| {
        button(text(day.to_string()).size(13).width(Fill).center())
            .width(48)
            .padding([7, 0])
            .style(style::day_toggle(days.contains(day)))
            .on_press(Message::RepeatDay(day))
            .into()
    }))
    .spacing(5);
    column![kinds, days].spacing(10).into()
}

fn arrow<'a>(glyph: &'a str, message: Message) -> El<'a> {
    button(text(glyph).size(20).line_height(1.0))
        .padding([4, 10])
        .style(style::quiet)
        .on_press(message)
        .into()
}

/// The app icon's three columns, in the theme's colours.
fn logo<'a>() -> El<'a> {
    let bar = |color, height: f32| {
        container(space())
            .width(6)
            .height(height)
            .style(style::fill(color, 2.0))
    };
    row![
        bar(style::c().muted, 13.0),
        bar(style::c().today, 20.0),
        bar(style::c().muted, 9.0),
    ]
    .spacing(3)
    .into()
}

/// A keyboard shortcut, drawn like a key.
fn key<'a>(letter: &'a str, color: Color) -> El<'a> {
    container(text(letter).size(11).color(color))
        .center_x(18)
        .padding([2, 0])
        .style(style::fill(color.scale_alpha(0.14), 4.0))
        .into()
}

fn with_key<'a>(label: iced::widget::Text<'a>, letter: &'a str, color: Color) -> El<'a> {
    row![label.width(Fill), key(letter, color)]
        .align_y(Center)
        .into()
}

pub fn dot<'a>(color: Color, size: f32) -> El<'a> {
    container(space())
        .width(size)
        .height(size)
        .style(style::fill(color, size / 2.0))
        .into()
}

fn check<'a>(task: &Task, size: f32) -> El<'a> {
    tick(task.priority, task.done, size)
        .on_press(Message::Toggle(task.id))
        .into()
}

/// An empty circle, or a filled one with a tick in it.
pub fn tick<'a>(priority: Priority, done: bool, size: f32) -> iced::widget::Button<'a, Message> {
    // The font and letter that iced draws its own checkboxes with.
    let mark = text(if done { "\u{f00c}" } else { "" })
        .font(Font::with_name("Iced-Icons"))
        .size(size * 0.6)
        .line_height(1.0)
        .color(style::c().base);
    button(container(mark).center(Fill))
        .width(size)
        .height(size)
        .padding(0)
        .style(style::check(style::priority_color(priority), done))
}

/// Part of a day in the month that opens its week.
fn to_week<'a>(day: NaiveDate, content: impl Into<El<'a>>) -> El<'a> {
    mouse_area(content)
        .on_press(Message::OpenWeek(day))
        .interaction(mouse::Interaction::Pointer)
        .into()
}

/// Wraps freely. Month cells use plain text instead, because a strikethrough
/// is not cut off at the edge of its cell.
fn title<'a>(task: &'a Task, size: f32, color: Color) -> El<'a> {
    if !task.done {
        return text(&task.title)
            .size(size)
            .color(color)
            .wrapping(Wrapping::WordOrGlyph)
            .into();
    }
    let title: Span<'a, (), Font> = span(task.title.as_str()).strikethrough(true);
    rich_text([title])
        .size(size)
        .color(color)
        .wrapping(Wrapping::WordOrGlyph)
        .into()
}

/// A press starts a possible drag; released in place, it opens the task.
fn draggable<'a>(task: &Task, content: impl Into<El<'a>>) -> El<'a> {
    mouse_area(content)
        .on_press(Message::Press(task.id))
        .interaction(mouse::Interaction::Pointer)
        .into()
}

fn event_chip(event: &Event) -> El<'_> {
    let label = match event.time {
        Some((start, _)) => format!("{} {}", start.format("%H:%M"), event.title),
        None => event.title.clone(),
    };
    button(
        container(text(label).size(13).wrapping(Wrapping::None))
            .height(Fill)
            .align_y(Center),
    )
    .width(Fill)
    .height(CHIP)
    .padding([0, 6])
    .clip(true)
    .style(style::event)
    .on_press(Message::EditEvent(event.id))
    .into()
}

fn event_card(event: &Event) -> El<'_> {
    let when = match event.time {
        Some((start, end)) => format!("{} to {}", start.format("%H:%M"), end.format("%H:%M")),
        None => "All day".into(),
    };
    button(
        column![
            text(&event.title).size(14).color(style::c().text),
            text(when).size(12)
        ]
        .spacing(3)
        .width(Fill),
    )
    .width(Fill)
    .height(Shrink)
    .padding([7, 9])
    .style(style::event)
    .on_press(Message::EditEvent(event.id))
    .into()
}

/// An event drawn to scale in the day schedule.
fn event_block(event: &Event, height: f32) -> El<'_> {
    let when = event.time.map_or(String::new(), |(start, end)| {
        format!("{} to {}", start.format("%H:%M"), end.format("%H:%M"))
    });
    let title = text(&event.title)
        .size(14)
        .color(style::c().text)
        .wrapping(Wrapping::None);
    let when = text(when).size(12).wrapping(Wrapping::None);
    let content: El<'_> = if height < 44.0 {
        row![title, when].spacing(8).align_y(Center).into()
    } else {
        column![title, when].spacing(2).into()
    };
    // A sliver of space keeps back-to-back events apart.
    container(
        button(content)
            .width(Fill)
            .height(Fill)
            .padding([3, 9])
            .clip(true)
            .style(style::event_block)
            .on_press(Message::EditEvent(event.id)),
    )
    .height(height)
    .padding(Padding::ZERO.top(1).bottom(1))
    .into()
}

fn week_title(start: NaiveDate) -> String {
    let end = start + Days::new(6);
    let from = if start.year() != end.year() {
        start.format("%-d %B %Y")
    } else if start.month() != end.month() {
        start.format("%-d %B")
    } else {
        start.format("%-d")
    };
    format!("{from} – {}", end.format("%-d %B %Y"))
}

fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        text.chars().take(max - 1).chain(['…']).collect()
    }
}
