//! Application state and everything that changes it.

use crate::db::Db;
use crate::gitlab::{self, Config, Fetched};
use crate::link::{self, Request};
use crate::model::*;
use crate::style::Look;
use chrono::{Datelike, Days, Months, NaiveDate, NaiveTime, Timelike, Weekday};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::operation::{self, AbsoluteOffset};
use iced::{Event as UiEvent, Point, Size, Subscription, Task as Command, event, mouse, window};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const TITLE_INPUT: &str = "editor-title";
pub const SCHEDULE: &str = "day-schedule";
/// Height of one hour in the day schedule.
pub const HOUR: f32 = 52.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Month,
    Week,
    Day,
    Team,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Task,
    Event,
    Work,
    Action,
    Member,
    /// The connection settings: address in `title`, token in `contact`.
    Gitlab,
}

/// The open dialog. Text fields hold raw input until saved.
#[derive(Debug, Clone)]
pub struct Editor {
    pub kind: Kind,
    /// The task being edited, `None` for a new one or an event.
    pub task: Option<Task>,
    /// 0 for a new item.
    pub id: i64,
    pub title: String,
    pub date: NaiveDate,
    /// Month shown in the date picker.
    pub month: NaiveDate,
    pub project: Option<i64>,
    pub priority: Priority,
    pub repeat: Repeat,
    pub start: String,
    pub end: String,
    /// Minutes before the time; only used when there is one.
    pub remind: Option<u32>,
    pub error: Option<&'static str>,
    /// Whose work or action item this is.
    pub member: i64,
    pub status: Status,
    pub blocker: String,
    pub mine: bool,
    /// Email or username, or the GitLab access token.
    pub contact: String,
}

impl Editor {
    fn blank(kind: Kind, date: NaiveDate) -> Self {
        Self {
            kind,
            task: None,
            id: 0,
            title: String::new(),
            date,
            month: date,
            project: None,
            priority: Priority::None,
            repeat: Repeat::Never,
            start: String::new(),
            end: String::new(),
            remind: Some(30),
            error: None,
            member: 0,
            status: Status::NotStarted,
            blocker: String::new(),
            mine: false,
            contact: String::new(),
        }
    }

    /// Where the item will be saved. Choosing weekdays that leave out the
    /// selected date moves the start to the first chosen day.
    pub fn first_date(&self) -> NaiveDate {
        if self.schedule_unchanged() {
            self.date
        } else {
            self.repeat.first_from(self.date)
        }
    }

    /// A single occurrence may have been dragged off its usual weekday;
    /// editing something else about it must not move it back.
    fn schedule_unchanged(&self) -> bool {
        self.task
            .as_ref()
            .is_some_and(|t| t.date == self.date && t.repeat == self.repeat)
    }
}

#[derive(Debug, Clone)]
pub struct Drag {
    pub task: i64,
    pub origin: Option<Point>,
    pub at: Point,
    /// False until the pointer has moved far enough to not be a click.
    pub active: bool,
    pub over: Option<NaiveDate>,
}

#[derive(Debug, Clone)]
pub enum Deleted {
    Task(Task),
    Event(Event),
    Work(Work),
    Action(Action),
}

impl Deleted {
    pub fn title(&self) -> &str {
        match self {
            Deleted::Task(task) => &task.title,
            Deleted::Event(event) => &event.title,
            Deleted::Work(work) => &work.title,
            Deleted::Action(action) => &action.title,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Show(Mode),
    OpenWeek(NaiveDate),
    OpenDay(NaiveDate),
    Step(i32),
    GoToday,
    Filter(Option<i64>),
    NewProjectInput(String),
    AddProject,
    AskDeleteProject(i64),
    DeleteProject(i64),
    Toggle(i64),
    RescheduleToday(i64),
    RescheduleOverdue,
    New(Kind, NaiveDate),
    /// An event starting at this hour.
    NewAt(NaiveDate, u32),
    EditEvent(i64),
    Title(String),
    Date(NaiveDate),
    PickerStep(i32),
    Project(Option<i64>),
    Priority(Priority),
    Repeat(Repeat),
    RepeatDay(Weekday),
    Start(String),
    End(String),
    Save,
    Delete,
    CloseEditor,
    Undo,
    DismissNotice,
    Press(i64),
    PointerMoved(Point),
    DragOver(NaiveDate),
    DragOut(NaiveDate),
    Released,
    Key(Key, keyboard::Modifiers),
    Escape,
    Tick,
    SelectMember(i64),
    NewMember,
    EditMember(i64),
    Contact(String),
    GitlabSettings,
    Refresh,
    NewestFirst(bool),
    /// The answer to the numbered request.
    Fetched(u64, Result<Fetched, String>),
    OpenLink(String),
    AskDeleteMember,
    DeleteMember(i64),
    /// Work or an action item for this member.
    NewFor(Kind, i64),
    EditWork(i64),
    EditAction(i64),
    SetStatus(i64, Status),
    ToggleAction(i64),
    ShowDone(bool),
    Status(Status),
    Blocker(String),
    Mine(bool),
    Remind(Option<u32>),
    /// From the top bar icon or another launch.
    Asked(Request),
    WindowOpened(window::Id),
    WindowClosed(window::Id),
    Look(Look),
    Notify(Notify),
    TestNotification,
    Tested(Result<(), String>),
}

pub struct App {
    db: Db,
    pub today: NaiveDate,
    pub now: NaiveTime,
    pub mode: Mode,
    /// The visible month, week or day is the one containing this day.
    pub focus: NaiveDate,
    pub projects: Vec<Project>,
    pub tasks: Vec<Task>,
    pub events: Vec<Event>,
    pub filter: Option<i64>,
    pub new_project: String,
    pub confirm_project: Option<i64>,
    pub editor: Option<Editor>,
    pub drag: Option<Drag>,
    pub deleted: Option<Deleted>,
    pub error: Option<String>,
    pub look: Look,
    pub notify: Notify,
    /// How the last test notification went.
    pub tested: Option<Result<(), String>>,
    pub members: Vec<Member>,
    pub work: Vec<Work>,
    pub actions: Vec<Action>,
    /// The developer whose page is open.
    pub member: Option<i64>,
    pub confirm_member: bool,
    pub show_done: bool,
    pub window: Option<window::Id>,
    /// Where other launches can reach this one, unset in tests.
    pub socket: Option<PathBuf>,
    /// The database to check for reminders, unset in tests.
    pub reminders: Option<PathBuf>,
    pub gitlab: Option<Config>,
    /// Where the connection is stored.
    gitlab_path: Option<PathBuf>,
    /// The last good answer, kept while offline.
    pub fetched: Fetched,
    pub fetching: bool,
    pub fetch_error: Option<String>,
    pub fetched_at: Option<NaiveTime>,
    request: u64,
    requested: Option<Instant>,
}

pub const REFRESH_MINUTES: u64 = 5;
const REFRESH_EVERY: Duration = Duration::from_secs(REFRESH_MINUTES * 60);

impl App {
    pub fn new(db: Db, today: NaiveDate) -> Self {
        let mut app = Self {
            db,
            today,
            now: chrono::Local::now().time(),
            mode: Mode::Month,
            focus: today,
            projects: Vec::new(),
            tasks: Vec::new(),
            events: Vec::new(),
            filter: None,
            new_project: String::new(),
            confirm_project: None,
            editor: None,
            drag: None,
            deleted: None,
            error: None,
            look: Look::default(),
            notify: Notify {
                on: true,
                deadlines: true,
                reviews: true,
            },
            tested: None,
            members: Vec::new(),
            work: Vec::new(),
            actions: Vec::new(),
            member: None,
            confirm_member: false,
            show_done: false,
            window: None,
            socket: None,
            reminders: None,
            gitlab: None,
            gitlab_path: None,
            fetched: Fetched::default(),
            fetching: false,
            fetch_error: None,
            fetched_at: None,
            request: 0,
            requested: None,
        };
        app.reload();
        let settings = (|| Ok((app.db.look()?, app.db.notify()?)))();
        match settings {
            Ok((look, notify)) => (app.look, app.notify) = (look, notify),
            Err::<_, rusqlite::Error>(error) => {
                app.error = Some(format!("Your settings could not be read: {error}"));
            }
        }
        app
    }

    /// Loads the GitLab connection and, if there is one, asks for reviews.
    pub fn connect(mut self, path: Option<PathBuf>) -> (Self, Command<Message>) {
        match path.as_deref().map(Config::load) {
            Some(Ok(config)) => self.gitlab = config,
            Some(Err(error)) => {
                self.error = Some(format!("The GitLab connection could not be read: {error}"));
            }
            None => {}
        }
        self.gitlab_path = path;
        let command = self.refresh();
        (self, command)
    }

    fn refresh(&mut self) -> Command<Message> {
        // Also makes any answer still on its way out of date.
        self.request += 1;
        let Some(config) = self.gitlab.clone() else {
            self.fetching = false;
            return Command::none();
        };
        self.fetching = true;
        self.requested = Some(Instant::now());
        let request = self.request;
        let members = self.members.clone();
        let (send, receive) = iced::futures::channel::oneshot::channel();
        std::thread::spawn(move || send.send(gitlab::fetch(&config, &members)));
        Command::perform(receive, move |answer| {
            let answer = answer.unwrap_or_else(|_| Err("The GitLab check stopped early.".into()));
            Message::Fetched(request, answer)
        })
    }

    fn save_gitlab(&mut self) -> Command<Message> {
        let Some(editor) = &mut self.editor else {
            return Command::none();
        };
        let Some(url) = gitlab::clean_url(&editor.title) else {
            editor.error = Some("Enter an address like https://gitlab.example.com.");
            return Command::none();
        };
        // Keep the saved token only for the server it was made for.
        let saved = self.gitlab.as_ref().filter(|c| c.url == url);
        let token = match (editor.contact.trim(), saved) {
            ("", Some(config)) => config.token.clone(),
            ("", None) => {
                editor.error = Some("Enter an access token for this address.");
                return Command::none();
            }
            (token, _) if token.contains(|c: char| !c.is_ascii_graphic()) => {
                editor.error = Some("The token has characters that do not belong in it.");
                return Command::none();
            }
            (token, _) => token.to_owned(),
        };
        let config = Config {
            url,
            token,
            newest_first: self.gitlab.as_ref().is_some_and(|c| c.newest_first),
        };
        let result = match &self.gitlab_path {
            Some(path) => config.save(path).map_err(|e| e.to_string()),
            None => Err("no settings folder was found".into()),
        };
        if let Err(error) = result {
            self.error = Some(format!("The connection could not be saved: {error}"));
            return Command::none();
        }
        self.editor = None;
        self.error = None;
        self.forget_reviews();
        self.gitlab = Some(config);
        self.refresh()
    }

    fn disconnect(&mut self) {
        let removed = match &self.gitlab_path {
            Some(path) => std::fs::remove_file(path),
            None => Ok(()),
        };
        if let Err(error) = removed
            && error.kind() != std::io::ErrorKind::NotFound
        {
            self.error = Some(format!("The saved token could not be removed: {error}"));
            return;
        }
        self.gitlab = None;
        self.request += 1;
        self.fetching = false;
        self.forget_reviews();
    }

    fn forget_reviews(&mut self) {
        self.fetched = Fetched::default();
        self.fetch_error = None;
        self.fetched_at = None;
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let always = event::listen_with(|event, status, _| match event {
            UiEvent::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                Some(Message::Released)
            }
            UiEvent::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                if key == Key::Named(Named::Escape) {
                    Some(Message::Escape)
                } else if status == event::Status::Ignored {
                    Some(Message::Key(key, modifiers))
                } else {
                    None
                }
            }
            // The clock may be stale after the laptop wakes up.
            UiEvent::Window(window::Event::Focused) => Some(Message::Tick),
            _ => None,
        });
        let pointer = if self.drag.is_some() {
            event::listen_with(|event, _, _| match event {
                UiEvent::Mouse(mouse::Event::CursorMoved { position }) => {
                    Some(Message::PointerMoved(position))
                }
                _ => None,
            })
        } else {
            Subscription::none()
        };
        let asked = match &self.socket {
            Some(path) => Subscription::run_with(path.clone(), link::listen).map(Message::Asked),
            None => Subscription::none(),
        };
        Subscription::batch([
            always,
            asked,
            window::close_events().map(Message::WindowClosed),
            pointer,
            iced::time::every(Duration::from_secs(30)).map(|_| Message::Tick),
        ])
    }

    pub fn task(&self, id: i64) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }

    fn passes_filter(&self, task: &Task) -> bool {
        self.filter.is_none() || task.project == self.filter
    }

    pub fn tasks_on(&self, day: NaiveDate) -> impl Iterator<Item = &Task> {
        self.tasks
            .iter()
            .filter(move |t| t.date == day && self.passes_filter(t))
    }

    pub fn is_overdue(&self, task: &Task) -> bool {
        !task.done && task.date < self.today
    }

    /// Oldest first.
    pub fn overdue(&self) -> Vec<&Task> {
        let mut late: Vec<_> = self
            .tasks
            .iter()
            .filter(|t| self.is_overdue(t) && self.passes_filter(t))
            .collect();
        late.sort_by_key(|t| t.date);
        late
    }

    pub fn events_on(&self, day: NaiveDate) -> impl Iterator<Item = &Event> {
        self.events.iter().filter(move |e| e.occurs_on(day))
    }

    fn reload(&mut self) {
        let team = (|| Ok((self.db.members()?, self.db.work()?, self.db.actions()?)))();
        if let Some((members, work, actions)) = self.check(team) {
            self.members = members;
            self.work = work;
            self.actions = actions;
            if !self.members.iter().any(|m| Some(m.id) == self.member) {
                self.member = self.members.first().map(|m| m.id);
            }
        }
        let loaded = (|| Ok((self.db.projects()?, self.db.tasks()?, self.db.events()?)))();
        if let Some((projects, tasks, events)) = self.check(loaded) {
            self.projects = projects;
            self.tasks = tasks;
            self.events = events;
        }
    }

    /// Surfaces storage errors in the window instead of losing them.
    fn check<T>(&mut self, result: rusqlite::Result<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.error = Some(format!("Your change could not be saved: {error}"));
                None
            }
        }
    }

    /// Finishes a write: reports failure, refreshes from disk.
    fn stored<T>(&mut self, result: rusqlite::Result<T>) -> bool {
        self.error = None;
        let ok = self.check(result).is_some();
        self.reload();
        ok
    }

    pub fn update(&mut self, message: Message) -> Command<Message> {
        match message {
            Message::Show(mode) => {
                if mode == Mode::Day && self.mode != Mode::Day {
                    self.focus = self.default_day();
                }
                self.mode = mode;
                self.tested = None;
                return self.scroll_schedule();
            }
            Message::OpenDay(day) => {
                self.focus = day;
                self.mode = Mode::Day;
                return self.scroll_schedule();
            }
            Message::OpenWeek(day) => {
                self.focus = day;
                self.mode = Mode::Week;
            }
            Message::Step(by) => {
                self.focus = match self.mode {
                    Mode::Month => step_month(self.focus, by),
                    Mode::Week if by < 0 => self.focus - Days::new(7),
                    Mode::Week => self.focus + Days::new(7),
                    Mode::Day if by < 0 => self.focus - Days::new(1),
                    Mode::Day => self.focus + Days::new(1),
                    Mode::Team | Mode::Settings => self.focus,
                };
                return self.scroll_schedule();
            }
            Message::GoToday => {
                self.focus = self.today;
                return self.scroll_schedule();
            }
            Message::Filter(project) => {
                self.filter = project;
                self.confirm_project = None;
            }
            Message::NewProjectInput(name) => self.new_project = name,
            Message::AddProject => {
                let name = self.new_project.trim().to_owned();
                if !name.is_empty() {
                    let added = self.db.add_project(&name);
                    if self.stored(added) {
                        self.new_project.clear();
                    }
                }
            }
            Message::AskDeleteProject(id) => self.confirm_project = Some(id),
            Message::DeleteProject(id) => {
                self.confirm_project = None;
                if self.filter == Some(id) {
                    self.filter = None;
                }
                // A deleted task may point at this project.
                self.deleted = None;
                let result = self.db.delete_project(id);
                self.stored(result);
            }
            Message::Toggle(id) => {
                if let Some(task) = self.task(id).cloned() {
                    let result = if task.done {
                        self.db.reopen(&task)
                    } else {
                        self.db.complete(&task, self.today)
                    };
                    self.stored(result);
                }
            }
            Message::RescheduleToday(id) => {
                let result = self.db.move_task(id, self.today);
                self.stored(result);
            }
            Message::RescheduleOverdue => {
                let result = self.db.move_overdue(self.filter, self.today);
                self.stored(result);
            }
            Message::New(kind, date) => {
                return self.open(Editor {
                    project: self.filter,
                    ..Editor::blank(kind, date)
                });
            }
            Message::NewAt(date, hour) => {
                let command = self.update(Message::New(Kind::Event, date));
                self.edit(|e| e.start = format!("{hour:02}:00"));
                return command;
            }
            Message::EditEvent(id) => {
                if let Some(event) = self.events.iter().find(|e| e.id == id) {
                    let time = |t: chrono::NaiveTime| t.format("%H:%M").to_string();
                    return self.open(Editor {
                        id,
                        title: event.title.clone(),
                        repeat: event.repeat,
                        start: event.time.map(|t| time(t.0)).unwrap_or_default(),
                        end: event.time.map(|t| time(t.1)).unwrap_or_default(),
                        remind: event.time.map_or(Some(30), |_| event.remind),
                        ..Editor::blank(Kind::Event, event.date)
                    });
                }
            }
            Message::Title(title) => self.edit(|e| e.title = title),
            Message::Date(date) => self.edit(|e| {
                // "Weekly" on just the selected day follows the date.
                if e.repeat == Repeat::Weekly(DaySet::only(e.date.weekday())) {
                    e.repeat = Repeat::Weekly(DaySet::only(date.weekday()));
                }
                e.date = date;
                e.month = date;
            }),
            Message::PickerStep(by) => self.edit(|e| e.month = step_month(e.month, by)),
            Message::Project(project) => self.edit(|e| e.project = project),
            Message::Priority(priority) => self.edit(|e| e.priority = priority),
            Message::Repeat(repeat) => self.edit(|e| e.repeat = repeat),
            Message::RepeatDay(day) => self.edit(|e| {
                if let Repeat::Weekly(days) = &mut e.repeat {
                    *days = days.toggled(day);
                }
            }),
            Message::Start(start) => self.edit(|e| e.start = start),
            Message::End(end) => self.edit(|e| e.end = end),
            Message::Save => return self.save(),
            Message::Delete => self.delete(),
            Message::CloseEditor => self.editor = None,
            Message::Undo => {
                let result = match self.deleted.take() {
                    Some(Deleted::Task(task)) => self.db.save_task(&task),
                    Some(Deleted::Event(event)) => self.db.save_event(&event),
                    Some(Deleted::Work(work)) => self.db.save_work(&work),
                    Some(Deleted::Action(action)) => self.db.save_action(&action),
                    None => return Command::none(),
                };
                self.stored(result);
            }
            Message::DismissNotice => {
                self.deleted = None;
                self.error = None;
            }
            Message::Press(task) => {
                self.drag = Some(Drag {
                    task,
                    origin: None,
                    at: Point::ORIGIN,
                    active: false,
                    over: None,
                })
            }
            Message::PointerMoved(at) => {
                if let Some(drag) = &mut self.drag {
                    let origin = *drag.origin.get_or_insert(at);
                    drag.at = at;
                    drag.active |= origin.distance(at) > 6.0;
                }
            }
            Message::DragOver(day) => {
                if let Some(drag) = &mut self.drag {
                    drag.over = Some(day);
                }
            }
            Message::DragOut(day) => {
                if let Some(drag) = &mut self.drag
                    && drag.over == Some(day)
                {
                    drag.over = None;
                }
            }
            Message::Released => return self.release(),
            Message::Escape => {
                if self.drag.take().is_none() && self.editor.take().is_none() {
                    self.confirm_project = None;
                }
            }
            Message::Key(key, modifiers) => return self.key(key, modifiers),
            Message::Tick => {
                let now = chrono::Local::now();
                self.now = now.time();
                self.set_today(now.date_naive());
                if let Some(path) = self.reminders.clone() {
                    let gitlab = self.gitlab_path.clone();
                    std::thread::spawn(move || {
                        if let Err(error) = crate::reminders::check(&path, gitlab.as_deref()) {
                            eprintln!("dayboard: {error}");
                        }
                    });
                }
                if !self.fetching && self.requested.is_some_and(|t| t.elapsed() > REFRESH_EVERY) {
                    return self.refresh();
                }
            }
            Message::NewMember => {
                return self.open(Editor::blank(Kind::Member, self.today));
            }
            Message::EditMember(id) => {
                if let Some(member) = self.members.iter().find(|m| m.id == id) {
                    return self.open(Editor {
                        id,
                        title: member.name.clone(),
                        contact: member.contact.clone(),
                        ..Editor::blank(Kind::Member, self.today)
                    });
                }
            }
            Message::Contact(contact) => self.edit(|e| e.contact = contact),
            Message::GitlabSettings => {
                return self.open(Editor {
                    title: self
                        .gitlab
                        .as_ref()
                        .map(|c| c.url.clone())
                        .unwrap_or_default(),
                    // Offers "Disconnect" once there is something to undo.
                    id: self.gitlab.is_some().into(),
                    ..Editor::blank(Kind::Gitlab, self.today)
                });
            }
            Message::Refresh => return self.refresh(),
            Message::NewestFirst(newest_first) => {
                if let Some(config) = &mut self.gitlab {
                    config.newest_first = newest_first;
                    if let Some(path) = &self.gitlab_path
                        && let Err(error) = config.save(path)
                    {
                        self.error = Some(format!("The sort order could not be saved: {error}"));
                    }
                }
            }
            Message::Fetched(request, answer) => {
                if request == self.request {
                    self.fetching = false;
                    match answer {
                        Ok(fetched) => {
                            self.fetched = fetched;
                            self.fetch_error = None;
                            self.fetched_at = Some(chrono::Local::now().time());
                        }
                        Err(error) => self.fetch_error = Some(error),
                    }
                }
            }
            Message::OpenLink(url) => {
                if let Err(error) = gitlab::open(&url) {
                    self.error = Some(format!("The browser could not be opened: {error}"));
                }
            }
            Message::SelectMember(id) => {
                self.member = Some(id);
                self.confirm_member = false;
                self.show_done = false;
            }
            Message::AskDeleteMember => self.confirm_member = true,
            Message::DeleteMember(id) => {
                self.confirm_member = false;
                // An undo could otherwise bring back work for nobody.
                self.deleted = None;
                let result = self.db.delete_member(id);
                self.stored(result);
            }
            Message::NewFor(kind, member) => {
                return self.open(Editor {
                    member,
                    ..Editor::blank(kind, self.today + Days::new(7))
                });
            }
            Message::EditWork(id) => {
                if let Some(work) = self.work.iter().find(|w| w.id == id) {
                    return self.open(Editor {
                        id,
                        title: work.title.clone(),
                        member: work.member,
                        status: work.status,
                        blocker: work.blocker.clone().map(|b| b.0).unwrap_or_default(),
                        start: alarm_text(work.alarm),
                        remind: work.alarm.time.map_or(Some(30), |_| work.alarm.remind),
                        ..Editor::blank(Kind::Work, work.due)
                    });
                }
            }
            Message::EditAction(id) => {
                if let Some(action) = self.actions.iter().find(|a| a.id == id) {
                    return self.open(Editor {
                        id,
                        title: action.title.clone(),
                        member: action.member,
                        mine: action.mine,
                        start: alarm_text(action.alarm),
                        remind: action.alarm.time.map_or(Some(30), |_| action.alarm.remind),
                        ..Editor::blank(Kind::Action, action.due)
                    });
                }
            }
            Message::SetStatus(id, status) => {
                if let Some(work) = self.work.iter().find(|w| w.id == id) {
                    let result = self.db.save_work(&Work {
                        status,
                        ..work.clone()
                    });
                    self.stored(result);
                }
            }
            Message::ToggleAction(id) => {
                if let Some(action) = self.actions.iter().find(|a| a.id == id) {
                    let result = self.db.save_action(&Action {
                        done: !action.done,
                        ..action.clone()
                    });
                    self.stored(result);
                }
            }
            Message::ShowDone(show) => self.show_done = show,
            Message::Status(status) => self.edit(|e| e.status = status),
            Message::Blocker(reason) => self.edit(|e| e.blocker = reason),
            Message::Asked(request) => {
                // Do not throw away a dialog that is being filled in.
                if request == Request::NewTask && self.editor.is_none() {
                    let _ = self.update(Message::New(Kind::Task, self.today));
                }
                // Wayland does not let a window raise itself, but a new one
                // opens in front. It shows this same state.
                return match self.window {
                    Some(old) => window::size(old).then(open_window),
                    None => open_window(Size::new(1320.0, 840.0)),
                };
            }
            Message::WindowOpened(id) => {
                let old = self.window.replace(id);
                let close = old.map_or_else(Command::none, window::close);
                return Command::batch([close, self.scroll_schedule()]);
            }
            Message::WindowClosed(id) => {
                if self.window == Some(id) {
                    return iced::exit();
                }
            }
            Message::Look(look) => {
                let saved = self.db.save_look(look);
                if self.stored(saved) {
                    self.look = look;
                }
            }
            Message::Notify(notify) => {
                let saved = self.db.save_notify(notify);
                if self.stored(saved) {
                    self.notify = notify;
                }
            }
            Message::TestNotification => {
                self.tested = None;
                let (send, receive) = iced::futures::channel::oneshot::channel();
                std::thread::spawn(move || send.send(crate::reminders::test()));
                return Command::perform(receive, |answer| {
                    let stopped = || Err("The test stopped early.".into());
                    Message::Tested(answer.unwrap_or_else(|_| stopped()))
                });
            }
            Message::Tested(result) => self.tested = Some(result),
            Message::Remind(remind) => self.edit(|e| e.remind = remind),
            Message::Mine(mine) => self.edit(|e| e.mine = mine),
        }
        Command::none()
    }

    /// Follows the calendar past midnight, unless the user has navigated away.
    fn set_today(&mut self, today: NaiveDate) {
        if self.focus == self.today {
            self.focus = today;
        }
        self.today = today;
    }

    /// Brings the useful part of the day into view: shortly before now, or
    /// before the first event on other days.
    fn scroll_schedule(&self) -> Command<Message> {
        if self.mode != Mode::Day {
            return Command::none();
        }
        let hour = if self.focus == self.today {
            self.now.hour()
        } else {
            self.events_on(self.focus)
                .filter_map(|e| e.time)
                .map(|t| t.0.hour())
                .min()
                .unwrap_or(9)
        };
        let y = hour.saturating_sub(1) as f32 * HOUR;
        operation::scroll_to(SCHEDULE, AbsoluteOffset { x: 0.0, y })
    }

    fn open(&mut self, editor: Editor) -> Command<Message> {
        self.drag = None;
        self.deleted = None;
        self.editor = Some(editor);
        operation::focus(TITLE_INPUT)
    }

    fn edit(&mut self, change: impl FnOnce(&mut Editor)) {
        if let Some(editor) = &mut self.editor {
            editor.error = None;
            change(editor);
        }
    }

    fn release(&mut self) -> Command<Message> {
        let Some(drag) = self.drag.take() else {
            return Command::none();
        };
        let Some(task) = self.task(drag.task).cloned() else {
            return Command::none();
        };
        if !drag.active {
            return self.open(Editor {
                id: task.id,
                title: task.title.clone(),
                project: task.project,
                priority: task.priority,
                repeat: task.repeat,
                task: Some(task.clone()),
                start: alarm_text(task.alarm),
                remind: task.alarm.time.map_or(Some(30), |_| task.alarm.remind),
                ..Editor::blank(Kind::Task, task.date)
            });
        }
        if let Some(day) = drag.over
            && day != task.date
        {
            let result = self.db.move_task(task.id, day);
            self.stored(result);
        }
        Command::none()
    }

    fn save(&mut self) -> Command<Message> {
        let Some(editor) = &mut self.editor else {
            return Command::none();
        };
        if editor.kind == Kind::Gitlab {
            return self.save_gitlab();
        }
        let title = editor.title.trim().to_owned();
        if title.is_empty() {
            editor.error = Some(if editor.kind == Kind::Member {
                "Enter a name."
            } else {
                "Enter a title."
            });
            return Command::none();
        }
        let date = editor.first_date();
        let alarm = match editor.start.trim() {
            "" => Alarm::default(),
            time => match parse_time(time) {
                Some(time) => Alarm {
                    time: Some(time),
                    remind: editor.remind,
                },
                None => {
                    editor.error = Some("Write the time like 17:30.");
                    return Command::none();
                }
            },
        };
        let result = match editor.kind {
            Kind::Task => {
                let old = editor.task.as_ref();
                // Changing the date or the rule here restarts the series.
                let anchor = old
                    .filter(|_| editor.schedule_unchanged())
                    .map_or(date, |t| t.anchor);
                self.db.save_task(&Task {
                    id: editor.id,
                    title,
                    date,
                    anchor,
                    project: editor.project,
                    priority: editor.priority,
                    repeat: editor.repeat,
                    done: old.is_some_and(|t| t.done),
                    next: old.and_then(|t| t.next),
                    alarm,
                })
            }
            Kind::Event => {
                let time = match event_time(&editor.start, &editor.end) {
                    Ok(time) => time,
                    Err(error) => {
                        editor.error = Some(error);
                        return Command::none();
                    }
                };
                self.db.save_event(&Event {
                    id: editor.id,
                    title,
                    date,
                    remind: time.and(editor.remind),
                    time,
                    repeat: editor.repeat,
                })
            }
            Kind::Work => {
                let old = self.work.iter().find(|w| w.id == editor.id);
                let reason = editor.blocker.trim();
                // Rewording a blocker does not restart its clock.
                let since = old
                    .and_then(|w| w.blocker.as_ref())
                    .map_or(self.today, |b| b.1);
                self.db.save_work(&Work {
                    id: editor.id,
                    member: editor.member,
                    title,
                    status: editor.status,
                    due: date,
                    first_due: old.map_or(date, |w| w.first_due),
                    blocker: (!reason.is_empty()).then(|| (reason.to_owned(), since)),
                    alarm,
                })
            }
            Kind::Action => {
                let old = self.actions.iter().find(|a| a.id == editor.id);
                self.db.save_action(&Action {
                    id: editor.id,
                    member: editor.member,
                    title,
                    mine: editor.mine,
                    due: date,
                    done: old.is_some_and(|a| a.done),
                    alarm,
                })
            }
            Kind::Member => self.db.save_member(&Member {
                id: editor.id,
                name: title,
                contact: editor.contact.trim().to_owned(),
            }),
            Kind::Gitlab => return Command::none(),
        };
        let kind = editor.kind;
        let id = result.as_ref().ok().copied();
        // Keep the dialog open on failure so nothing typed is lost.
        if self.stored(result) {
            self.editor = None;
            if kind == Kind::Member {
                self.member = id;
                self.confirm_member = false;
                return self.refresh();
            }
        }
        Command::none()
    }

    fn delete(&mut self) {
        let Some(editor) = self.editor.take() else {
            return;
        };
        let (deleted, result) = match editor.kind {
            Kind::Task => (
                editor.task.map(Deleted::Task),
                self.db.delete_task(editor.id),
            ),
            Kind::Event => (
                self.events
                    .iter()
                    .find(|e| e.id == editor.id)
                    .cloned()
                    .map(Deleted::Event),
                self.db.delete_event(editor.id),
            ),
            Kind::Work => (
                self.work
                    .iter()
                    .find(|w| w.id == editor.id)
                    .cloned()
                    .map(Deleted::Work),
                self.db.delete_work(editor.id),
            ),
            Kind::Action => (
                self.actions
                    .iter()
                    .find(|a| a.id == editor.id)
                    .cloned()
                    .map(Deleted::Action),
                self.db.delete_action(editor.id),
            ),
            // Developers are removed on their page, after a confirmation.
            Kind::Member => return,
            Kind::Gitlab => return self.disconnect(),
        };
        if self.stored(result) {
            self.deleted = deleted;
        }
    }

    fn key(&mut self, key: Key, modifiers: keyboard::Modifiers) -> Command<Message> {
        if key == Key::Named(Named::Tab) {
            return if modifiers.shift() {
                operation::focus_previous()
            } else {
                operation::focus_next()
            };
        }
        if self.editor.is_some() || modifiers.command() || modifiers.alt() {
            return Command::none();
        }
        let message = match key.as_ref() {
            Key::Named(Named::ArrowLeft) => Message::Step(-1),
            Key::Named(Named::ArrowRight) => Message::Step(1),
            Key::Character("n") => Message::New(Kind::Task, self.default_day()),
            Key::Character("e") => Message::New(Kind::Event, self.default_day()),
            Key::Character("m") => Message::Show(Mode::Month),
            Key::Character("w") => Message::Show(Mode::Week),
            Key::Character("d") => Message::Show(Mode::Day),
            Key::Character("p") => Message::Show(Mode::Team),
            Key::Character("s") => Message::Show(Mode::Settings),
            Key::Character("t") => Message::GoToday,
            _ => return Command::none(),
        };
        self.update(message)
    }

    /// Today when it is on screen, otherwise the start of what is.
    pub fn default_day(&self) -> NaiveDate {
        if matches!(self.mode, Mode::Team | Mode::Settings) {
            return self.today;
        }
        let start: fn(NaiveDate) -> NaiveDate = match self.mode {
            Mode::Month => first_of_month,
            Mode::Week => week_start,
            Mode::Day | Mode::Team | Mode::Settings => |day| day,
        };
        if start(self.focus) == start(self.today) {
            self.today
        } else {
            start(self.focus)
        }
    }
}

fn open_window(size: Size) -> Command<Message> {
    let settings = window::Settings {
        size,
        min_size: Some(Size::new(1000.0, 640.0)),
        // Matches dayboard.desktop, so the dock shows the right icon.
        #[cfg(target_os = "linux")]
        platform_specific: window::settings::PlatformSpecific {
            application_id: "dayboard".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    window::open(settings).1.map(Message::WindowOpened)
}

fn alarm_text(alarm: Alarm) -> String {
    alarm
        .time
        .map(|t| t.format("%H:%M").to_string())
        .unwrap_or_default()
}

fn step_month(day: NaiveDate, by: i32) -> NaiveDate {
    let first = first_of_month(day);
    if by < 0 {
        first - Months::new(1)
    } else {
        first + Months::new(1)
    }
}

type Span = (chrono::NaiveTime, chrono::NaiveTime);

fn event_time(start: &str, end: &str) -> Result<Option<Span>, &'static str> {
    match (start.trim(), end.trim()) {
        ("", "") => Ok(None),
        ("", _) => Err("Add a start time, or clear the end time for an all-day event."),
        (start, end) => {
            let start = parse_time(start).ok_or("Write the start time like 09:30.")?;
            let end = if end.is_empty() {
                // An hour by default, without running past midnight.
                let later = start.overflowing_add_signed(chrono::TimeDelta::hours(1));
                if later.1 == 0 {
                    later.0
                } else {
                    chrono::NaiveTime::from_hms_opt(23, 59, 0).unwrap_or(start)
                }
            } else {
                parse_time(end).ok_or("Write the end time like 10:30.")?
            };
            if end <= start {
                return Err("The end time must be after the start time.");
            }
            Ok(Some((start, end)))
        }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
