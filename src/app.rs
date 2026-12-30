//! Application state and everything that changes it.

use crate::db::Db;
use crate::gitlab::{self, Config, Fetched, Review, Scope};
use crate::jira;
use crate::link::{self, Request};
use crate::model::*;
use crate::quick::{self, Quick};
use crate::search;
use crate::style::Look;
use chrono::{Datelike, Days, Months, NaiveDate, NaiveTime, Timelike, Weekday};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::operation::{self, AbsoluteOffset, RelativeOffset};
use iced::widget::text_editor;
use iced::{Event as UiEvent, Point, Size, Subscription, Task as Command, event, mouse, window};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const TITLE_INPUT: &str = "editor-title";
pub const SEARCH_INPUT: &str = "search";
pub const SEARCH_LIST: &str = "search-list";
pub const SCHEDULE: &str = "day-schedule";
/// What a new feature's notes start with.
const FEATURE_NOTES: &str =
    "## Requirement\n\n## Planning\n\n## Exploration\n\n## Designs\n\n## Dependencies\n";
/// Height of one hour in the day schedule.
pub const HOUR: f32 = 52.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Month,
    Week,
    Day,
    Team,
    Features,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Task,
    Event,
    Work,
    Action,
    Note,
    /// Days away: from `date` to `last`, with the note in `title`.
    Leave,
    Member,
    Feature,
    /// The connection settings: address in `title`, token in `contact`.
    Gitlab,
    /// The same for Jira.
    Jira,
}

/// The Jira connection and what it last answered.
#[derive(Default)]
pub struct Jira {
    pub config: Option<jira::Config>,
    /// Where the connection is stored.
    path: Option<PathBuf>,
    /// The last good answer, kept while offline.
    pub fetched: jira::Fetched,
    pub fetching: bool,
    pub error: Option<String>,
    pub at: Option<NaiveTime>,
    /// The sprint chosen on a developer's page, if not their current one.
    pub sprint: Option<i64>,
    request: u64,
    requested: Option<Instant>,
}

/// Which merge requests to list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Only {
    Any,
    Unresolved,
    Draft,
}

impl Only {
    pub const ALL: [Self; 3] = [Self::Any, Self::Unresolved, Self::Draft];

    pub fn label(self) -> &'static str {
        match self {
            Only::Any => "Any status",
            Only::Unresolved => "Unresolved",
            Only::Draft => "Drafts",
        }
    }

    pub fn includes(self, review: &Review) -> bool {
        match self {
            Only::Any => true,
            Only::Unresolved => review.unresolved > 0,
            Only::Draft => review.draft,
        }
    }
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
    /// Email or username, or the GitLab or Jira access token.
    pub contact: String,
    /// The address of a developer's timesheet.
    pub timesheet: String,
    /// The text of a 1:1 note, or a task's notes.
    pub note: text_editor::Content,
    pub steps: Vec<Step>,
    pub new_step: String,
    /// Leave any date and time in the title where they are.
    pub literal: bool,
    /// The last day of leave.
    pub last: NaiveDate,
    /// Whether the date picker sets that, rather than the first day. For work,
    /// whether it sets when that begins, rather than when it is due.
    pub picks_last: bool,
    /// Only used for a single day.
    pub part: DayPart,
    /// The feature some work belongs to.
    pub feature: Option<i64>,
    /// The ticket of some work, or the epic of a feature.
    pub ticket: String,
    /// When a feature is expected on each of `STAGES`.
    pub dates: [Option<NaiveDate>; 3],
    /// Which of those the date picker sets.
    pub stage: usize,
    /// Links to a feature's design and document.
    pub design: String,
    pub document: String,
    /// When work begins, if known.
    pub begins: Option<NaiveDate>,
    pub waits: Vec<Wait>,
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
            timesheet: String::new(),
            note: text_editor::Content::new(),
            steps: Vec::new(),
            new_step: String::new(),
            literal: false,
            last: date,
            picks_last: false,
            part: DayPart::Full,
            feature: None,
            ticket: String::new(),
            dates: [None; 3],
            stage: 0,
            design: String::new(),
            document: String::new(),
            begins: None,
            waits: Vec::new(),
        }
    }

    /// The date and time typed in a new item's title.
    pub fn quick(&self, today: NaiveDate) -> Option<Quick> {
        let reads = self.id == 0 && !self.literal && matches!(self.kind, Kind::Task | Kind::Event);
        reads.then(|| quick::parse(&self.title, today))?
    }

    /// Moves them from the title to their own fields. Picking another date or
    /// time after this wins, and the rest of the title is not read again.
    fn settle(&mut self, today: NaiveDate) {
        if let Some(quick) = self.quick(today) {
            self.title = quick.title;
            if let Some(date) = quick.date {
                self.set_date(date);
            }
            if let Some(time) = quick.time {
                self.start = time.format("%H:%M").to_string();
            }
            self.literal = true;
        }
    }

    fn set_date(&mut self, date: NaiveDate) {
        // "Weekly" on just the selected day follows the date.
        if self.repeat == Repeat::Weekly(DaySet::only(self.date.weekday())) {
            self.repeat = Repeat::Weekly(DaySet::only(date.weekday()));
        }
        self.date = date;
        self.month = date;
    }

    /// Sets the first or last day of leave and keeps them in order.
    fn set_leave_day(&mut self, day: NaiveDate) {
        if self.picks_last {
            self.last = day;
            self.date = self.date.min(day);
        } else {
            // A single day stays one when it moves.
            if self.last == self.date || self.last < day {
                self.last = day;
            }
            self.date = day;
        }
        self.month = day;
    }

    fn add_step(&mut self) {
        let title = std::mem::take(&mut self.new_step).trim().to_owned();
        if !title.is_empty() {
            self.steps.push(Step { title, done: false });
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
    /// The time it is over in the day's schedule.
    pub time: Option<NaiveTime>,
}

/// Markdown added around the selection, or at the start of the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Bold,
    Italic,
    Heading,
    List,
}

impl Format {
    pub fn apply(self, content: &mut text_editor::Content) {
        use text_editor::{Action, Edit, Motion};
        let paste = |content: &mut text_editor::Content, text: String| {
            content.perform(Action::Edit(Edit::Paste(std::sync::Arc::new(text))));
        };
        match self {
            Format::Bold | Format::Italic => {
                let mark = if self == Format::Bold { "**" } else { "*" };
                let selected = content.selection();
                paste(
                    content,
                    format!("{mark}{}{mark}", selected.as_deref().unwrap_or("")),
                );
                // With nothing selected, what is typed next goes between the marks.
                if selected.is_none() {
                    for _ in 0..mark.len() {
                        content.perform(Action::Move(Motion::Left));
                    }
                }
            }
            Format::Heading | Format::List => {
                content.perform(Action::Move(Motion::Home));
                paste(
                    content,
                    if self == Format::Heading { "## " } else { "- " }.into(),
                );
                content.perform(Action::Move(Motion::End));
            }
        }
    }
}

/// Text to look over, change and copy.
pub struct Sheet {
    pub title: String,
    pub text: text_editor::Content,
    pub copied: bool,
}

impl Sheet {
    fn new(title: String, text: &str) -> Self {
        Sheet {
            title,
            text: text_editor::Content::with_text(text),
            copied: false,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Deleted {
    Task(Task),
    Event(Event),
    Work(Work),
    Action(Action),
    Note(Note),
    Leave(Leave),
}

impl Deleted {
    pub fn title(&self) -> &str {
        match self {
            Deleted::Task(task) => &task.title,
            Deleted::Event(event) => &event.title,
            Deleted::Work(work) => &work.title,
            Deleted::Action(action) => &action.title,
            Deleted::Note(note) => note.text.lines().next().unwrap_or_default(),
            Deleted::Leave(leave) if leave.note.is_empty() => "Leave",
            Deleted::Leave(leave) => &leave.note,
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
    /// Do not read a date and time from the title.
    KeepTitle,
    NewStep(String),
    AddStep,
    ToggleStep(usize),
    RemoveStep(usize),
    OpenSearch,
    Search(String),
    OpenPicked,
    CloseSearch,
    /// Shows an item where it belongs, with its dialog.
    Open(Kind, i64),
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
    /// Over the day's schedule, this far down it.
    DragAt(NaiveDate, f32),
    LeaveHours,
    Agenda(i64),
    Format(Format),
    Report,
    TeamLeave,
    SheetAction(text_editor::Action),
    CopySheet,
    CloseSheet,
    Released,
    Key(Key, keyboard::Modifiers),
    Escape,
    Tick,
    SelectMember(i64),
    NewMember,
    EditMember(i64),
    Contact(String),
    Timesheet(String),
    GitlabSettings,
    Refresh,
    JiraSettings,
    RefreshJira,
    /// The answer to the numbered request.
    JiraFetched(u64, Result<jira::Fetched, String>),
    Sprint(i64),
    /// Fold or unfold a section of the developer's page.
    Fold(&'static str),
    NewestFirst(bool),
    /// Also list merge requests that are not for the user to review.
    Everyones(bool),
    Only(Only),
    /// The answer to the numbered request.
    Fetched(u64, Result<Fetched, String>),
    OpenLink(String),
    AskDeleteMember,
    DeleteMember(i64),
    SelectFeature(i64),
    NewFeature,
    EditFeature(i64),
    AskDeleteFeature,
    DeleteFeature(i64),
    /// The feature that the edited work belongs to.
    Feature(Option<i64>),
    Ticket(String),
    /// Which of a feature's dates the date picker sets.
    PickStage(usize),
    /// Also clears the day some work begins.
    ClearStage,
    Design(String),
    Document(String),
    AddWait(Wait),
    RemoveWait(Wait),
    /// Marks this stage of a feature delivered today, or takes that back.
    Deliver(i64, usize),
    Archive(i64, bool),
    ShowArchived(bool),
    /// Finished work in the timeline too.
    TimelineDone(bool),
    FeatureStatus(i64),
    /// Adds the tickets of a feature's epic as work.
    ImportEpic(i64),
    EpicFetched(i64, Result<Vec<jira::Child>, String>),
    /// Work, an action item, a note or leave for this member.
    NewFor(Kind, i64),
    EditWork(i64),
    EditAction(i64),
    EditNote(i64),
    EditLeave(i64),
    /// Whether the date picker sets the last day of leave.
    PickLast(bool),
    Part(DayPart),
    NoteText(text_editor::Action),
    ShowNotes(bool),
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
    Autostart(bool),
    Zoom(u16),
    Tested(Result<(), String>),
}

pub struct App {
    db: Db,
    pub today: NaiveDate,
    pub now: NaiveTime,
    pub mode: Mode,
    /// The view that closing Settings goes back to.
    before: Mode,
    /// The visible month, week or day is the one containing this day.
    pub focus: NaiveDate,
    pub projects: Vec<Project>,
    pub tasks: Vec<Task>,
    pub events: Vec<Event>,
    pub filter: Option<i64>,
    pub new_project: String,
    pub confirm_project: Option<i64>,
    pub editor: Option<Editor>,
    /// What is searched for, while the search is open.
    pub search: Option<String>,
    pub sheet: Option<Sheet>,
    /// Which of the results the arrow keys are on.
    pub picked: usize,
    pub drag: Option<Drag>,
    pub deleted: Option<Deleted>,
    pub error: Option<String>,
    pub look: Look,
    /// Text and everything else, in percent of the normal size.
    pub zoom: u16,
    pub notify: Notify,
    /// How the last test notification went.
    pub tested: Option<Result<(), String>>,
    /// Whether the window opens at login, read when Settings opens.
    pub autostart: bool,
    pub members: Vec<Member>,
    pub work: Vec<Work>,
    pub actions: Vec<Action>,
    /// Newest first.
    pub notes: Vec<Note>,
    /// Earliest first.
    pub leave: Vec<Leave>,
    /// Each note's text, read as Markdown.
    pub note_text: std::collections::HashMap<i64, Vec<iced::widget::markdown::Item>>,
    /// The first line of each task's notes, read as Markdown.
    pub task_text: std::collections::HashMap<i64, Vec<iced::widget::markdown::Item>>,
    /// The developer whose page is open.
    pub member: Option<i64>,
    pub confirm_member: bool,
    pub features: Vec<Feature>,
    /// Each feature's notes, read as Markdown.
    pub feature_text: std::collections::HashMap<i64, Vec<iced::widget::markdown::Item>>,
    /// The feature whose page is open.
    pub feature: Option<i64>,
    pub confirm_feature: bool,
    pub show_archived: bool,
    pub timeline_done: bool,
    /// The feature whose epic is being read.
    pub importing: Option<i64>,
    /// The feature last imported to, and how that went.
    pub imported: Option<(i64, String)>,
    pub show_done: bool,
    /// The sections of a developer's page that show only their heading.
    pub folded: Vec<String>,
    /// Older notes too, not only the latest.
    pub show_notes: bool,
    /// Also list merge requests that are not for the user to review.
    pub everyones: bool,
    pub only: Only,
    /// The day of the latest backup, read when Settings opens.
    pub last_backup: Option<NaiveDate>,
    pub window: Option<window::Id>,
    /// Where other launches can reach this one, unset in tests.
    pub socket: Option<PathBuf>,
    /// The database to check for reminders, unset in tests.
    pub reminders: Option<PathBuf>,
    pub jira: Jira,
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

/// The token to save. An empty field keeps the saved one, which the caller only
/// passes for the server it was made for.
fn typed_token(typed: &str, saved: Option<&str>) -> Result<String, &'static str> {
    match (typed.trim(), saved) {
        ("", Some(token)) => Ok(token.to_owned()),
        ("", None) => Err("Enter an access token for this address."),
        (token, _) if token.contains(|c: char| !c.is_ascii_graphic()) => {
            Err("The token has characters that do not belong in it.")
        }
        (token, _) => Ok(token.to_owned()),
    }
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
            before: Mode::Month,
            focus: today,
            projects: Vec::new(),
            tasks: Vec::new(),
            events: Vec::new(),
            filter: None,
            new_project: String::new(),
            confirm_project: None,
            editor: None,
            search: None,
            sheet: None,
            picked: 0,
            drag: None,
            deleted: None,
            error: None,
            look: Look::default(),
            zoom: 100,
            notify: Notify {
                on: true,
                deadlines: true,
                reviews: true,
            },
            tested: None,
            autostart: false,
            members: Vec::new(),
            work: Vec::new(),
            actions: Vec::new(),
            notes: Vec::new(),
            leave: Vec::new(),
            note_text: Default::default(),
            task_text: Default::default(),
            member: None,
            confirm_member: false,
            features: Vec::new(),
            feature_text: Default::default(),
            feature: None,
            confirm_feature: false,
            show_archived: false,
            timeline_done: false,
            importing: None,
            imported: None,
            show_done: false,
            folded: Vec::new(),
            show_notes: false,
            everyones: false,
            only: Only::Any,
            last_backup: None,
            window: None,
            socket: None,
            reminders: None,
            jira: Jira::default(),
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
        let settings = (|| {
            Ok((
                app.db.look()?,
                app.db.notify()?,
                app.db.zoom()?,
                app.db.folded()?,
            ))
        })();
        match settings {
            Ok((look, notify, zoom, folded)) => {
                (app.look, app.notify, app.zoom, app.folded) = (look, notify, zoom, folded);
            }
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
        let scope = if self.everyones {
            Scope::All
        } else {
            Scope::Mine
        };
        let tickets = self.ticket_links();
        std::thread::spawn(move || {
            let answer = gitlab::fetch(&config, &members, scope).map(|fetched| {
                let authors: Vec<String> = fetched.accounts.values().flatten().cloned().collect();
                Fetched {
                    tickets: gitlab::linked(&config, &tickets, &authors),
                    ..fetched
                }
            });
            let _ = send.send(answer);
        });
        Command::perform(receive, move |answer| {
            let answer = answer.unwrap_or_else(|_| Err("The GitLab check stopped early.".into()));
            Message::Fetched(request, answer)
        })
    }

    /// Loads the Jira connection and, if there is one, asks for sprints.
    pub fn connect_jira(mut self, path: Option<PathBuf>) -> (Self, Command<Message>) {
        match path.as_deref().map(jira::Config::load) {
            Some(Ok(config)) => self.jira.config = config,
            Some(Err(error)) => {
                self.error = Some(format!("The Jira connection could not be read: {error}"));
            }
            None => {}
        }
        self.jira.path = path;
        let command = self.refresh_jira();
        (self, command)
    }

    fn refresh_jira(&mut self) -> Command<Message> {
        // Also makes any answer still on its way out of date.
        self.jira.request += 1;
        let Some(config) = self.jira.config.clone() else {
            self.jira.fetching = false;
            return Command::none();
        };
        self.jira.fetching = true;
        self.jira.requested = Some(Instant::now());
        let request = self.jira.request;
        let members = self.members.clone();
        let (send, receive) = iced::futures::channel::oneshot::channel();
        let ids: Vec<String> = self.ticket_links().into_iter().map(|t| t.0).collect();
        std::thread::spawn(move || {
            let answer = jira::fetch(&config, &members).map(|fetched| jira::Fetched {
                tickets: jira::tickets(&config, &ids),
                ..fetched
            });
            let _ = send.send(answer);
        });
        Command::perform(receive, move |answer| {
            let answer = answer.unwrap_or_else(|_| Err("The Jira check stopped early.".into()));
            Message::JiraFetched(request, answer)
        })
    }

    /// The tickets to follow, with the merge requests Jira links to them.
    /// Work that is done is left alone, unless its feature is still going on.
    fn ticket_links(&self) -> Vec<(String, Vec<String>)> {
        let ids: std::collections::BTreeSet<&String> = self
            .work
            .iter()
            .filter(|w| !w.ticket.is_empty())
            .filter(|w| {
                let current = |f: &Feature| Some(f.id) == w.feature && !f.archived;
                w.status != Status::Done || self.features.iter().any(current)
            })
            .map(|w| &w.ticket)
            .collect();
        ids.into_iter()
            .map(|id| {
                let ticket = self.ticket(id);
                (id.clone(), ticket.map_or(Vec::new(), |t| t.links.clone()))
            })
            .collect()
    }

    /// What Jira last said about a ticket.
    pub fn ticket(&self, id: &str) -> Option<&jira::Ticket> {
        self.jira.fetched.tickets.get(id)?.as_ref().ok()
    }

    /// Gives work with a ticket the status it has in Jira, and its title if
    /// only the ticket was typed.
    fn follow_jira(&mut self) {
        let mut changed = Vec::new();
        for work in &self.work {
            let Some(ticket) = self.ticket(&work.ticket) else {
                continue;
            };
            let mut now = work.clone();
            now.status = ticket.progress;
            now.finished = self.finished(now.status == Status::Done, work.finished);
            now.begins = begun(now.status, work.begins, work.due, self.today);
            if now.title == now.ticket && !ticket.title.is_empty() {
                now.title.clone_from(&ticket.title);
            }
            if now != *work {
                changed.push(now);
            }
        }
        if !changed.is_empty() {
            let saved = changed
                .iter()
                .try_for_each(|w| self.db.save_work(w).map(drop));
            self.check(saved);
            self.reload();
        }
    }

    fn import_epic(&mut self, id: i64) -> Command<Message> {
        let feature = self.features.iter().find(|f| f.id == id);
        let (Some(feature), Some(config)) = (feature, self.jira.config.clone()) else {
            return Command::none();
        };
        let epic = feature.epic.clone();
        if epic.is_empty() {
            return Command::none();
        }
        let members = self.members.clone();
        self.importing = Some(id);
        self.imported = None;
        let (send, receive) = iced::futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let _ = send.send(jira::epic(&config, &epic, &members));
        });
        Command::perform(receive, move |answer| {
            let answer = answer.unwrap_or_else(|_| Err("The Jira check stopped early.".into()));
            Message::EpicFetched(id, answer)
        })
    }

    /// Adds what is new in the epic. Work that already has the ticket is kept
    /// as it is, and only joins the feature if it was in none.
    fn add_tickets(&mut self, feature: &Feature, found: Vec<jira::Child>) -> Command<Message> {
        let mut added = 0;
        let mut left_out = Vec::new();
        let mut save = Vec::new();
        for child in found {
            let mut known = self
                .work
                .iter()
                .filter(|w| w.ticket == child.key)
                .peekable();
            if known.peek().is_some() {
                save.extend(known.filter(|w| w.feature.is_none()).map(|w| Work {
                    feature: Some(feature.id),
                    ..w.clone()
                }));
                continue;
            }
            let Some(member) = child.member else {
                let who = match &*child.assignee {
                    "" => "nobody",
                    name => name,
                };
                left_out.push(format!("{} ({who})", child.key));
                continue;
            };
            let due = child
                .due
                .or(feature.next().map(|n| n.1))
                .unwrap_or(self.today + Days::new(7));
            added += 1;
            save.push(Work {
                id: 0,
                member,
                title: if child.title.is_empty() {
                    child.key.clone()
                } else {
                    child.title
                },
                status: child.progress,
                due,
                first_due: due,
                blocker: None,
                alarm: Alarm::default(),
                finished: child.finished,
                feature: Some(feature.id),
                ticket: child.key,
                begins: begun(child.progress, None, due, self.today),
                waits: Vec::new(),
            });
        }
        let saved = save.iter().try_for_each(|w| self.db.save_work(w).map(drop));
        if !self.stored(saved) {
            return Command::none();
        }
        let mut words = match added {
            0 => "No new tickets to add.".to_owned(),
            1 => "Added 1 ticket.".to_owned(),
            n => format!("Added {n} tickets."),
        };
        if !left_out.is_empty() {
            words.push_str(" Left out, as nobody on your team has them: ");
            words.push_str(&left_out.join(", "));
            words.push('.');
        }
        self.imported = Some((feature.id, words));
        if save.is_empty() {
            return Command::none();
        }
        Command::batch([self.refresh(), self.refresh_jira()])
    }

    fn save_jira(&mut self) -> Command<Message> {
        let Some(editor) = &mut self.editor else {
            return Command::none();
        };
        let Some(url) = gitlab::clean_url(&editor.title) else {
            editor.error = Some("Enter an address like https://jira.example.com.");
            return Command::none();
        };
        let saved = self.jira.config.as_ref().filter(|c| c.url == url);
        let token = match typed_token(&editor.contact, saved.map(|c| &*c.token)) {
            Ok(token) => token,
            Err(error) => {
                editor.error = Some(error);
                return Command::none();
            }
        };
        let config = jira::Config { url, token };
        let result = match &self.jira.path {
            Some(path) => config.save(path).map_err(|e| e.to_string()),
            None => Err("no settings folder was found".into()),
        };
        if let Err(error) = result {
            self.error = Some(format!("The connection could not be saved: {error}"));
            return Command::none();
        }
        self.editor = None;
        self.error = None;
        self.forget_sprints();
        self.jira.config = Some(config);
        self.refresh_jira()
    }

    fn disconnect_jira(&mut self) {
        let removed = match &self.jira.path {
            Some(path) => std::fs::remove_file(path),
            None => Ok(()),
        };
        if let Err(error) = removed
            && error.kind() != std::io::ErrorKind::NotFound
        {
            self.error = Some(format!("The saved token could not be removed: {error}"));
            return;
        }
        self.forget_sprints();
    }

    /// Back to not connected, ignoring any answer still on its way.
    fn forget_sprints(&mut self) {
        self.jira = Jira {
            path: self.jira.path.take(),
            request: self.jira.request + 1,
            ..Jira::default()
        };
    }

    fn save_gitlab(&mut self) -> Command<Message> {
        let Some(editor) = &mut self.editor else {
            return Command::none();
        };
        let Some(url) = gitlab::clean_url(&editor.title) else {
            editor.error = Some("Enter an address like https://gitlab.example.com.");
            return Command::none();
        };
        let saved = self.gitlab.as_ref().filter(|c| c.url == url);
        let token = match typed_token(&editor.contact, saved.map(|c| &*c.token)) {
            Ok(token) => token,
            Err(error) => {
                editor.error = Some(error);
                return Command::none();
            }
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
        let team = (|| {
            Ok((
                self.db.members()?,
                self.db.work()?,
                self.db.actions()?,
                self.db.notes()?,
                self.db.leave()?,
                self.db.features()?,
            ))
        })();
        if let Some((members, work, actions, notes, leave, features)) = self.check(team) {
            self.members = members;
            self.work = work;
            self.actions = actions;
            self.note_text = notes
                .iter()
                .map(|n| (n.id, iced::widget::markdown::parse(&n.text).collect()))
                .collect();
            self.notes = notes;
            self.leave = leave;
            if !self.members.iter().any(|m| Some(m.id) == self.member) {
                self.member = self.members.first().map(|m| m.id);
            }
            self.feature_text = features
                .iter()
                .map(|f| (f.id, iced::widget::markdown::parse(&f.notes).collect()))
                .collect();
            self.features = features;
            if !self.features.iter().any(|f| Some(f.id) == self.feature) {
                let mut current = self.features.iter().filter(|f| !f.archived);
                self.feature = current.next().map(|f| f.id);
            }
        }
        let loaded = (|| Ok((self.db.projects()?, self.db.tasks()?, self.db.events()?)))();
        if let Some((projects, tasks, events)) = self.check(loaded) {
            self.projects = projects;
            self.task_text = tasks
                .iter()
                .filter_map(|t| {
                    let line = t.notes.lines().find(|l| !l.trim().is_empty())?;
                    let items = iced::widget::markdown::parse(line.trim()).collect();
                    Some((t.id, items))
                })
                .collect();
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
                if self.mode != Mode::Settings {
                    self.before = self.mode;
                }
                self.mode = mode;
                self.tested = None;
                if mode == Mode::Settings {
                    self.autostart = crate::autostart::on();
                }
                if mode == Mode::Settings
                    && let Some(path) = &self.reminders
                {
                    let dir = crate::db::backup_dir(path);
                    self.last_backup = crate::db::backups(&dir).pop();
                }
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
                    Mode::Team | Mode::Features | Mode::Settings => self.focus,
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
            Message::Date(date) => {
                let today = self.today;
                self.edit(|e| {
                    if e.kind == Kind::Leave {
                        return e.set_leave_day(date);
                    }
                    if e.kind == Kind::Feature {
                        e.dates[e.stage] = Some(date);
                        e.month = date;
                        return;
                    }
                    if e.kind == Kind::Work && e.picks_last {
                        e.begins = Some(date);
                        e.month = date;
                        return;
                    }
                    e.settle(today);
                    e.set_date(date);
                });
            }
            Message::KeepTitle => self.edit(|e| e.literal = true),
            Message::NewStep(title) => self.edit(|e| e.new_step = title),
            Message::AddStep => self.edit(Editor::add_step),
            Message::ToggleStep(at) => self.edit(|e| {
                if let Some(step) = e.steps.get_mut(at) {
                    step.done = !step.done;
                }
            }),
            Message::RemoveStep(at) => self.edit(|e| {
                if at < e.steps.len() {
                    e.steps.remove(at);
                }
            }),
            Message::OpenSearch => {
                self.drag = None;
                self.search = Some(String::new());
                self.picked = 0;
                return operation::focus(SEARCH_INPUT);
            }
            Message::Search(query) => {
                self.search = Some(query);
                self.picked = 0;
                return operation::snap_to(SEARCH_LIST, RelativeOffset::START);
            }
            Message::OpenPicked => {
                if let Some((kind, id)) =
                    self.found().get(self.picked).map(|hit| (hit.kind, hit.id))
                {
                    return self.show_item(kind, id);
                }
            }
            Message::CloseSearch => self.search = None,
            Message::Open(kind, id) => return self.show_item(kind, id),
            Message::PickerStep(by) => self.edit(|e| e.month = step_month(e.month, by)),
            Message::Project(project) => self.edit(|e| e.project = project),
            Message::Priority(priority) => self.edit(|e| e.priority = priority),
            Message::Repeat(repeat) => self.edit(|e| e.repeat = repeat),
            Message::RepeatDay(day) => self.edit(|e| {
                if let Repeat::Weekly(days) = &mut e.repeat {
                    *days = days.toggled(day);
                }
            }),
            Message::Start(start) => {
                let today = self.today;
                self.edit(|e| {
                    e.settle(today);
                    e.start = start;
                });
            }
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
                    Some(Deleted::Note(note)) => self.db.save_note(&note),
                    Some(Deleted::Leave(leave)) => self.db.save_leave(&leave),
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
                    time: None,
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
                    drag.time = None;
                }
            }
            Message::DragOut(day) => {
                if let Some(drag) = &mut self.drag
                    && drag.over == Some(day)
                {
                    drag.over = None;
                }
            }
            Message::DragAt(day, y) => {
                if let Some(drag) = &mut self.drag {
                    drag.over = Some(day);
                    // To the quarter hour, and never past the end of the day.
                    let minutes = ((y / HOUR * 60.0) as u32 / 15 * 15).min(24 * 60 - 15);
                    drag.time = NaiveTime::from_hms_opt(minutes / 60, minutes % 60, 0);
                }
            }
            Message::LeaveHours => {
                if let Some(drag) = &mut self.drag {
                    drag.time = None;
                }
            }
            Message::Agenda(member) => {
                let name = self.members.iter().find(|m| m.id == member);
                let title = format!("1:1 agenda for {}", name.map_or("", |m| &m.name));
                self.sheet = Some(Sheet::new(title, &self.agenda(member)));
            }
            Message::Report => {
                self.sheet = Some(Sheet::new("Weekly team report".into(), &self.report()));
            }
            Message::TeamLeave => {
                self.sheet = Some(Sheet::new("Team leave".into(), &self.leave_list()));
            }
            Message::SheetAction(action) => {
                if let Some(sheet) = &mut self.sheet {
                    sheet.copied &= !action.is_edit();
                    sheet.text.perform(action);
                }
            }
            Message::CopySheet => {
                if let Some(sheet) = &mut self.sheet {
                    sheet.copied = true;
                    return iced::clipboard::write(sheet.text.text());
                }
            }
            Message::CloseSheet => self.sheet = None,
            Message::Released => return self.release(),
            Message::Escape => {
                if self.drag.take().is_none()
                    && self.editor.take().is_none()
                    && self.search.take().is_none()
                    && self.sheet.take().is_none()
                {
                    self.confirm_project = None;
                    if self.mode == Mode::Settings {
                        self.mode = self.before;
                        return self.scroll_schedule();
                    }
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
                            eprintln!("daytodo: {error}");
                        }
                    });
                }
                let due = |at: Option<Instant>| at.is_some_and(|t| t.elapsed() > REFRESH_EVERY);
                let mut checks = Vec::new();
                if !self.fetching && due(self.requested) {
                    checks.push(self.refresh());
                }
                if !self.jira.fetching && due(self.jira.requested) {
                    checks.push(self.refresh_jira());
                }
                return Command::batch(checks);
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
                        timesheet: member.timesheet.clone(),
                        ..Editor::blank(Kind::Member, self.today)
                    });
                }
            }
            Message::Contact(contact) => self.edit(|e| e.contact = contact),
            Message::Timesheet(link) => self.edit(|e| e.timesheet = link),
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
            Message::JiraSettings => {
                let config = self.jira.config.as_ref();
                return self.open(Editor {
                    title: config.map(|c| c.url.clone()).unwrap_or_default(),
                    // Offers "Disconnect" once there is something to undo.
                    id: config.is_some().into(),
                    ..Editor::blank(Kind::Jira, self.today)
                });
            }
            Message::RefreshJira => return self.refresh_jira(),
            Message::JiraFetched(request, answer) => {
                if request == self.jira.request {
                    self.jira.fetching = false;
                    match answer {
                        Ok(fetched) => {
                            let links = self.ticket_links();
                            self.jira.fetched = fetched;
                            self.jira.error = None;
                            self.jira.at = Some(chrono::Local::now().time());
                            // Before the work changes, which may drop tickets.
                            let linked = self.ticket_links() != links;
                            self.follow_jira();
                            if linked {
                                return self.refresh();
                            }
                        }
                        Err(error) => self.jira.error = Some(error),
                    }
                }
            }
            Message::Fold(key) => {
                let mut folded = self.folded.clone();
                folded.retain(|k| k != key);
                if folded.len() == self.folded.len() {
                    folded.push(key.to_owned());
                }
                let saved = self.db.save_folded(&folded);
                if self.check(saved).is_some() {
                    self.folded = folded;
                }
            }
            Message::Sprint(id) => self.jira.sprint = Some(id),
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
            Message::Everyones(everyones) => {
                let changed = self.everyones != everyones;
                self.everyones = everyones;
                // The others are only asked for once they are wanted.
                if changed && everyones {
                    return self.refresh();
                }
            }
            Message::Only(only) => self.only = only,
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
                self.jira.sprint = None;
                self.confirm_member = false;
                self.show_done = false;
                self.show_notes = false;
            }
            Message::AskDeleteMember => self.confirm_member = true,
            Message::DeleteMember(id) => {
                self.confirm_member = false;
                // An undo could otherwise bring back work for nobody.
                self.deleted = None;
                let result = self.db.delete_member(id);
                self.stored(result);
            }
            Message::SelectFeature(id) => {
                self.feature = Some(id);
                self.confirm_feature = false;
                self.timeline_done = false;
            }
            Message::NewFeature => {
                return self.open(Editor {
                    note: text_editor::Content::with_text(FEATURE_NOTES),
                    ..Editor::blank(Kind::Feature, self.today)
                });
            }
            Message::EditFeature(id) => {
                if let Some(feature) = self.features.iter().find(|f| f.id == id) {
                    return self.open(Editor {
                        id,
                        title: feature.name.clone(),
                        note: text_editor::Content::with_text(&feature.notes),
                        dates: feature.dates,
                        ticket: feature.epic.clone(),
                        design: feature.design.clone(),
                        document: feature.document.clone(),
                        month: feature.dates[0].unwrap_or(self.today),
                        ..Editor::blank(Kind::Feature, self.today)
                    });
                }
            }
            Message::AskDeleteFeature => self.confirm_feature = true,
            Message::DeleteFeature(id) => {
                self.confirm_feature = false;
                // Deleted work may point at this feature.
                self.deleted = None;
                let result = self.db.delete_feature(id);
                self.stored(result);
            }
            Message::Feature(feature) => self.edit(|e| {
                e.feature = feature;
                // Work cannot wait for the feature it is part of.
                e.waits
                    .retain(|w| !matches!(w, Wait::Feature(id) if Some(*id) == feature));
            }),
            Message::Ticket(ticket) => self.edit(|e| e.ticket = ticket),
            Message::PickStage(stage) => self.edit(|e| {
                e.stage = stage;
                e.month = e.dates[stage].unwrap_or(e.month);
            }),
            Message::ClearStage => self.edit(|e| {
                if e.kind == Kind::Work {
                    e.begins = None;
                } else {
                    e.dates[e.stage] = None;
                }
            }),
            Message::Design(link) => self.edit(|e| e.design = link),
            Message::Document(link) => self.edit(|e| e.document = link),
            Message::AddWait(wait) => self.edit(|e| {
                if !e.waits.contains(&wait) {
                    e.waits.push(wait);
                }
            }),
            Message::RemoveWait(wait) => self.edit(|e| e.waits.retain(|w| *w != wait)),
            Message::Deliver(id, stage) => {
                if let Some(feature) = self.features.iter().find(|f| f.id == id) {
                    let mut feature = feature.clone();
                    feature.delivered[stage] = match feature.delivered[stage] {
                        Some(_) => None,
                        None => Some(self.today),
                    };
                    let result = self.db.save_feature(&feature);
                    self.stored(result);
                }
            }
            Message::Archive(id, archived) => {
                if let Some(feature) = self.features.iter().find(|f| f.id == id) {
                    let result = self.db.save_feature(&Feature {
                        archived,
                        ..feature.clone()
                    });
                    self.confirm_feature = false;
                    self.stored(result);
                }
            }
            Message::ShowArchived(show) => self.show_archived = show,
            Message::TimelineDone(show) => self.timeline_done = show,
            Message::FeatureStatus(id) => {
                if let Some(feature) = self.features.iter().find(|f| f.id == id) {
                    let title = format!("Status of {}", feature.name);
                    self.sheet = Some(Sheet::new(title, &self.feature_report(feature)));
                }
            }
            Message::ImportEpic(id) => return self.import_epic(id),
            Message::EpicFetched(id, answer) => {
                self.importing = None;
                let feature = self.features.iter().find(|f| f.id == id).cloned();
                match (feature, answer) {
                    (Some(feature), Ok(found)) => return self.add_tickets(&feature, found),
                    (_, Err(error)) => self.imported = Some((id, error)),
                    (None, _) => {}
                }
            }
            Message::NewFor(kind, member) => {
                // Notes and leave start at today; the rest is due in a week.
                let days = if matches!(kind, Kind::Note | Kind::Leave) {
                    0
                } else {
                    7
                };
                let feature = self.feature.filter(|_| self.mode == Mode::Features);
                return self.open(Editor {
                    member,
                    feature,
                    ..Editor::blank(kind, self.today + Days::new(days))
                });
            }
            Message::EditWork(id) => {
                if let Some(work) = self.work.iter().find(|w| w.id == id) {
                    return self.open(Editor {
                        id,
                        title: work.title.clone(),
                        member: work.member,
                        status: work.status,
                        feature: work.feature,
                        ticket: work.ticket.clone(),
                        begins: work.begins,
                        waits: work.waits.clone(),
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
            Message::EditNote(id) => {
                if let Some(note) = self.notes.iter().find(|n| n.id == id) {
                    return self.open(Editor {
                        id,
                        member: note.member,
                        note: text_editor::Content::with_text(&note.text),
                        ..Editor::blank(Kind::Note, note.date)
                    });
                }
            }
            Message::EditLeave(id) => {
                if let Some(leave) = self.leave.iter().find(|l| l.id == id) {
                    return self.open(Editor {
                        id,
                        member: leave.member,
                        title: leave.note.clone(),
                        last: leave.last,
                        part: leave.part,
                        ..Editor::blank(Kind::Leave, leave.first)
                    });
                }
            }
            Message::PickLast(last) => self.edit(|e| {
                e.picks_last = last;
                e.month = match e.kind {
                    Kind::Work if last => e.begins.unwrap_or(e.date),
                    _ if last => e.last,
                    _ => e.date,
                };
            }),
            Message::Part(part) => self.edit(|e| e.part = part),
            Message::NoteText(action) => self.edit(|e| e.note.perform(action)),
            Message::Format(format) => self.edit(|e| format.apply(&mut e.note)),
            Message::ShowNotes(show) => self.show_notes = show,
            Message::SetStatus(id, status) => {
                if let Some(work) = self.work.iter().find(|w| w.id == id) {
                    let result = self.db.save_work(&Work {
                        status,
                        finished: self.finished(status == Status::Done, work.finished),
                        begins: begun(status, work.begins, work.due, self.today),
                        ..work.clone()
                    });
                    self.stored(result);
                }
            }
            Message::ToggleAction(id) => {
                if let Some(action) = self.actions.iter().find(|a| a.id == id) {
                    let result = self.db.save_action(&Action {
                        done: !action.done,
                        finished: self.finished(!action.done, action.finished),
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
                if self.editor.is_none() {
                    let _ = match request {
                        Request::Show => Command::none(),
                        Request::NewTask => self.update(Message::New(Kind::Task, self.today)),
                        Request::Open(kind, id) => self.show_item(kind, id),
                    };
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
            Message::Autostart(on) => {
                if let Err(error) = crate::autostart::set(on) {
                    self.error = Some(format!("Opening at login could not be changed: {error}"));
                }
                self.autostart = crate::autostart::on();
            }
            Message::Zoom(zoom) => {
                let saved = self.db.save_zoom(zoom);
                if self.stored(saved) {
                    self.zoom = zoom;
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

    /// Goes to where an item belongs and opens it.
    fn show_item(&mut self, kind: Kind, id: i64) -> Command<Message> {
        // It may come from a notification about something saved elsewhere.
        self.reload();
        self.search = None;
        if kind == Kind::Feature && self.features.iter().any(|f| f.id == id) {
            self.mode = Mode::Features;
            return self.update(Message::SelectFeature(id));
        }
        let day = match kind {
            Kind::Task => self.task(id).map(|t| t.date),
            Kind::Event => self.events.iter().find(|e| e.id == id).map(|e| {
                if e.occurs_on(self.today) {
                    self.today
                } else {
                    e.date
                }
            }),
            _ => None,
        };
        let member = match kind {
            Kind::Work => self.work.iter().find(|w| w.id == id).map(|w| w.member),
            Kind::Action => self.actions.iter().find(|a| a.id == id).map(|a| a.member),
            Kind::Note => self.notes.iter().find(|n| n.id == id).map(|n| n.member),
            _ => None,
        };
        if let Some(day) = day {
            self.focus = day;
            self.mode = Mode::Day;
        } else if let Some(member) = member {
            self.mode = Mode::Team;
            let _ = self.update(Message::SelectMember(member));
        } else {
            self.error = Some("That item has been deleted.".into());
            return Command::none();
        }
        let dialog = match kind {
            Kind::Event => self.update(Message::EditEvent(id)),
            Kind::Work => self.update(Message::EditWork(id)),
            Kind::Action => self.update(Message::EditAction(id)),
            Kind::Note => self.update(Message::EditNote(id)),
            _ => self.open_task(id),
        };
        Command::batch([self.scroll_schedule(), dialog])
    }

    fn open_task(&mut self, id: i64) -> Command<Message> {
        let Some(task) = self.task(id).cloned() else {
            return Command::none();
        };
        self.open(Editor {
            id: task.id,
            title: task.title.clone(),
            project: task.project,
            priority: task.priority,
            repeat: task.repeat,
            start: alarm_text(task.alarm),
            remind: task.alarm.time.map_or(Some(30), |_| task.alarm.remind),
            note: text_editor::Content::with_text(&task.notes),
            steps: task.steps.clone(),
            task: Some(task.clone()),
            ..Editor::blank(Kind::Task, task.date)
        })
    }

    fn open(&mut self, editor: Editor) -> Command<Message> {
        self.drag = None;
        self.search = None;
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

    /// When something done was finished: the day it first was, or today.
    fn finished(&self, done: bool, before: Option<NaiveDate>) -> Option<NaiveDate> {
        done.then(|| before.unwrap_or(self.today))
    }

    fn release(&mut self) -> Command<Message> {
        let Some(drag) = self.drag.take() else {
            return Command::none();
        };
        let Some(task) = self.task(drag.task).cloned() else {
            return Command::none();
        };
        if !drag.active {
            return self.open_task(task.id);
        }
        if let Some(day) = drag.over {
            let mut result = Ok(());
            if day != task.date {
                result = self.db.move_task(task.id, day);
            }
            if let Some(time) = drag.time {
                result = result.and_then(|()| self.db.set_task_time(task.id, time));
            }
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
        if editor.kind == Kind::Jira {
            return self.save_jira();
        }
        let timesheet = match editor.timesheet.trim() {
            "" => String::new(),
            link => match gitlab::web_link(link) {
                Some(link) => link,
                None => {
                    editor.error = Some("Enter a timesheet link that starts with https://.");
                    return Command::none();
                }
            },
        };
        let mut pages = [String::new(), String::new()];
        for (page, typed) in pages.iter_mut().zip([&editor.design, &editor.document]) {
            if !typed.trim().is_empty() {
                match gitlab::web_link(typed) {
                    Some(link) => *page = link,
                    None => {
                        editor.error = Some("Enter links that start with https://.");
                        return Command::none();
                    }
                }
            }
        }
        let ticket = match editor.ticket.trim() {
            "" => String::new(),
            typed => match ticket_id(typed) {
                Some(id) => id,
                None => {
                    editor.error = Some("Write the ticket like AB-101.");
                    return Command::none();
                }
            },
        };
        editor.settle(self.today);
        // Typed but not added yet.
        editor.add_step();
        // A note has no title, only text.
        let title = if editor.kind == Kind::Note {
            editor.note.text().trim().to_owned()
        } else if editor.title.trim().is_empty() && editor.kind == Kind::Work {
            // Jira fills in the title of a ticket.
            ticket.clone()
        } else {
            editor.title.trim().to_owned()
        };
        if title.is_empty() && editor.kind != Kind::Leave {
            editor.error = Some(match editor.kind {
                Kind::Member | Kind::Feature => "Enter a name.",
                Kind::Note => "Write a note.",
                _ => "Enter a title.",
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
        if editor.kind == Kind::Work && editor.begins.is_some_and(|b| b > date) {
            editor.error = Some("It cannot begin after it is due.");
            return Command::none();
        }
        let mut new_ticket = false;
        let today = self.today;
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
                    notes: editor.note.text().trim_end().to_owned(),
                    steps: editor.steps.clone(),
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
                let begins = begun(editor.status, editor.begins, date, today);
                let old = self.work.iter().find(|w| w.id == editor.id);
                let reason = editor.blocker.trim();
                new_ticket = !ticket.is_empty() && old.is_none_or(|w| w.ticket != ticket);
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
                    finished: (editor.status == Status::Done)
                        .then(|| old.and_then(|w| w.finished).unwrap_or(self.today)),
                    feature: editor.feature,
                    ticket,
                    begins,
                    waits: editor.waits.clone(),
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
                    finished: old.and_then(|a| a.finished),
                })
            }
            Kind::Note => self.db.save_note(&Note {
                id: editor.id,
                member: editor.member,
                date,
                text: title,
            }),
            Kind::Leave => self.db.save_leave(&Leave {
                id: editor.id,
                member: editor.member,
                first: editor.date,
                last: editor.last,
                part: if editor.last == editor.date {
                    editor.part
                } else {
                    DayPart::Full
                },
                note: title,
            }),
            Kind::Member => self.db.save_member(&Member {
                id: editor.id,
                name: title,
                contact: editor.contact.trim().to_owned(),
                timesheet,
            }),
            Kind::Feature => {
                let old = self.features.iter().find(|f| f.id == editor.id);
                let old = old.cloned().unwrap_or_default();
                new_ticket = !ticket.is_empty() && old.epic != ticket;
                let [design, document] = pages;
                self.db.save_feature(&Feature {
                    id: editor.id,
                    name: title,
                    notes: editor.note.text().trim_end().to_owned(),
                    dates: editor.dates,
                    first: std::array::from_fn(|at| old.first[at].or(editor.dates[at])),
                    epic: ticket,
                    design,
                    document,
                    ..old
                })
            }
            Kind::Gitlab | Kind::Jira => return Command::none(),
        };
        let kind = editor.kind;
        let id = result.as_ref().ok().copied();
        // Keep the dialog open on failure so nothing typed is lost.
        if self.stored(result) {
            self.editor = None;
            if kind == Kind::Member {
                self.member = id;
                self.confirm_member = false;
                return Command::batch([self.refresh(), self.refresh_jira()]);
            }
            if kind == Kind::Feature {
                self.feature = id;
                self.confirm_feature = false;
                return match id {
                    Some(id) if new_ticket => self.import_epic(id),
                    _ => Command::none(),
                };
            }
            if kind == Kind::Work {
                self.follow_jira();
            }
            if new_ticket {
                return Command::batch([self.refresh(), self.refresh_jira()]);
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
            Kind::Note => (
                self.notes
                    .iter()
                    .find(|n| n.id == editor.id)
                    .cloned()
                    .map(Deleted::Note),
                self.db.delete_note(editor.id),
            ),
            Kind::Leave => (
                self.leave
                    .iter()
                    .find(|l| l.id == editor.id)
                    .cloned()
                    .map(Deleted::Leave),
                self.db.delete_leave(editor.id),
            ),
            // Developers and features are removed on their page, after a confirmation.
            Kind::Member | Kind::Feature => return,
            Kind::Gitlab => return self.disconnect(),
            Kind::Jira => return self.disconnect_jira(),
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
        if self.search.is_some() {
            let last = self.found().len().min(search::MOST).saturating_sub(1);
            self.picked = match key {
                Key::Named(Named::ArrowUp) => self.picked.saturating_sub(1),
                Key::Named(Named::ArrowDown) => last.min(self.picked + 1),
                _ => return Command::none(),
            };
            // As far down the list as the result is in it, so always in sight.
            let y = self.picked as f32 / last.max(1) as f32;
            return operation::snap_to(SEARCH_LIST, RelativeOffset { x: 0.0, y });
        }
        if self.editor.is_some() || self.sheet.is_some() || modifiers.command() || modifiers.alt() {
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
            Key::Character("f") => Message::Show(Mode::Features),
            Key::Character("s") => Message::Show(Mode::Settings),
            Key::Character("t") => Message::GoToday,
            Key::Character("/") => Message::OpenSearch,
            _ => return Command::none(),
        };
        self.update(message)
    }

    /// Today when it is on screen, otherwise the start of what is.
    pub fn default_day(&self) -> NaiveDate {
        if matches!(self.mode, Mode::Team | Mode::Features | Mode::Settings) {
            return self.today;
        }
        let start: fn(NaiveDate) -> NaiveDate = match self.mode {
            Mode::Month => first_of_month,
            Mode::Week => week_start,
            Mode::Day | Mode::Team | Mode::Features | Mode::Settings => |day| day,
        };
        if start(self.focus) == start(self.today) {
            self.today
        } else {
            start(self.focus)
        }
    }
}

/// When some work began: the day already known, or today once it is under way.
/// It never begins after it is due.
fn begun(
    status: Status,
    before: Option<NaiveDate>,
    due: NaiveDate,
    today: NaiveDate,
) -> Option<NaiveDate> {
    let going = !matches!(status, Status::NotStarted | Status::Done);
    before.or_else(|| going.then(|| today.min(due)))
}

fn open_window(size: Size) -> Command<Message> {
    let settings = window::Settings {
        size,
        min_size: Some(Size::new(1000.0, 640.0)),
        // Matches daytodo.desktop, so the dock shows the right icon.
        #[cfg(target_os = "linux")]
        platform_specific: window::settings::PlatformSpecific {
            application_id: "daytodo".into(),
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
