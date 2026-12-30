//! Drives the real interface headlessly: clicks, typing and dragging.

use super::*;
use crate::style;
use iced::{Settings, Size};
use iced_test::{Simulator, simulator};

const SIZE: Size = Size::new(1320.0, 840.0);

fn d(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

fn empty() -> App {
    App::new(Db::memory(), d("2026-12-20"))
}

fn add(app: &mut App, title: &str, date: &str, change: impl FnOnce(&mut Task)) {
    let mut task = Task {
        id: 0,
        title: title.into(),
        date: d(date),
        anchor: d(date),
        project: None,
        priority: Priority::None,
        repeat: Repeat::Never,
        done: false,
        next: None,
        alarm: Alarm::default(),
        notes: String::new(),
        steps: Vec::new(),
    };
    change(&mut task);
    app.db.save_task(&task).unwrap();
    app.reload();
}

/// Runs an interaction against the current screen and applies its messages.
fn ui(app: &mut App, act: impl FnOnce(&mut Simulator<'_, Message>)) {
    let messages: Vec<_> = {
        let settings = Settings {
            default_font: style::FONT,
            fonts: vec![style::REGULAR_FILE.into(), style::BOLD_FILE.into()],
            ..Settings::default()
        };
        let mut ui = Simulator::with_size(settings, SIZE, app.view());
        act(&mut ui);
        ui.into_messages().collect()
    };
    for message in messages {
        let _ = app.update(message);
    }
}

fn click(app: &mut App, label: &str) {
    ui(app, |ui| {
        ui.click(label)
            .unwrap_or_else(|e| panic!("click {label:?}: {e}"));
    });
}

fn find(app: &App, title: &str) -> Task {
    app.tasks
        .iter()
        .find(|t| t.title == title)
        .unwrap_or_else(|| panic!("no task {title:?}"))
        .clone()
}

/// Presses on a task's title, moves in two steps, and lets go.
fn drag(app: &mut App, title: &str, to: Point) {
    let id = find(app, title).id;
    ui(app, |ui| {
        let target = ui.find(title).unwrap();
        ui.point_at(target.visible_bounds().unwrap().center());
        ui.simulate([UiEvent::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Left,
        ))]);
    });
    assert_eq!(app.drag.as_ref().map(|d| d.task), Some(id));
    let _ = app.update(Message::PointerMoved(Point::ORIGIN));
    let _ = app.update(Message::PointerMoved(to));
    // The floating card is now on top and must not block the day beneath it.
    ui(app, |ui| {
        ui.point_at(to);
        ui.simulate([UiEvent::Mouse(mouse::Event::CursorMoved { position: to })]);
    });
}

#[test]
fn add_a_task_by_typing() {
    let mut app = empty();
    click(&mut app, "New task");
    assert!(app.editor.is_some());
    click(&mut app, "Add task");
    assert_eq!(app.editor.as_ref().unwrap().error, Some("Enter a title."));

    ui(&mut app, |ui| {
        ui.click(iced_test::selector::id(TITLE_INPUT)).unwrap();
        ui.typewrite("B");
    });
    assert_eq!(app.editor.as_ref().unwrap().title, "B");
    let _ = app.update(Message::Title("Buy milk".into()));
    click(&mut app, "Tomorrow");
    click(&mut app, "High");
    click(&mut app, "Weekly");
    click(&mut app, "Add task");

    assert!(app.editor.is_none());
    let task = find(&app, "Buy milk");
    assert_eq!(task.date, d("2026-12-21"));
    assert_eq!(task.priority, Priority::High);
    // Monday, because the date is a Monday.
    assert_eq!(task.repeat.to_string(), "Every Mon");
}

#[test]
fn drag_between_days_in_both_views() {
    let mut app = empty();
    add(&mut app, "Move me", "2026-12-16", |_| ());
    app.mode = Mode::Week;

    // Far right column is Sunday the 20th.
    drag(&mut app, "Move me", Point::new(1250.0, 500.0));
    assert_eq!(app.drag.as_ref().unwrap().over, Some(d("2026-12-20")));
    let _ = app.update(Message::Released);
    assert_eq!(find(&app, "Move me").date, d("2026-12-20"));

    // Bottom left of the month grid is Monday the 28th.
    app.mode = Mode::Month;
    drag(&mut app, "Move me", Point::new(300.0, 780.0));
    let _ = app.update(Message::Released);
    assert_eq!(find(&app, "Move me").date, d("2026-12-28"));
    assert!(app.drag.is_none() && app.editor.is_none());
}

#[test]
fn dropping_outside_or_pressing_escape_cancels() {
    let mut app = empty();
    add(&mut app, "Stay", "2026-12-16", |_| ());
    app.mode = Mode::Week;
    drag(&mut app, "Stay", Point::new(100.0, 400.0));
    let _ = app.update(Message::Released);
    assert_eq!(find(&app, "Stay").date, d("2026-12-16"));

    drag(&mut app, "Stay", Point::new(1250.0, 500.0));
    let _ = app.update(Message::Escape);
    let _ = app.update(Message::Released);
    assert_eq!(find(&app, "Stay").date, d("2026-12-16"));
}

#[test]
fn click_opens_then_delete_and_undo() {
    let mut app = empty();
    add(&mut app, "Oops", "2026-12-20", |_| ());
    let before = find(&app, "Oops");
    click(&mut app, "Oops");
    let _ = app.update(Message::Released);
    click(&mut app, "Delete task");
    assert!(app.tasks.is_empty());
    click(&mut app, "Undo");
    assert_eq!(find(&app, "Oops"), before);
}

#[test]
fn overdue_tasks_can_be_moved_one_at_a_time_or_together() {
    let mut app = empty();
    for title in ["One", "Two", "Three"] {
        add(&mut app, title, "2026-12-01", |_| ());
    }
    add(&mut app, "Finished", "2026-12-01", |t| t.done = true);
    click(&mut app, "Overdue");
    assert_eq!(app.mode, Mode::Week);

    click(&mut app, "Do today");
    assert_eq!(app.overdue().len(), 2);
    click(&mut app, "Do all today");
    assert!(app.overdue().is_empty());
    assert_eq!(app.tasks_on(app.today).count(), 3);
    assert_eq!(find(&app, "Finished").date, d("2026-12-01"));
}

#[test]
fn clicking_a_date_opens_its_week() {
    let mut app = empty();
    click(&mut app, "9");
    assert_eq!((app.mode, app.focus), (Mode::Week, d("2026-12-09")));
    app.mode = Mode::Month;
    click(&mut app, "Expand");
    assert_eq!((app.mode, app.focus), (Mode::Week, d("2026-11-30")));
}

#[test]
fn clicking_the_empty_part_of_a_day_adds_a_task_there() {
    for (mode, label) in [(Mode::Month, "9"), (Mode::Week, "Wednesday")] {
        let mut app = empty();
        app.focus = d("2026-12-09");
        app.mode = mode;
        add(&mut app, "Lunch", "2026-12-09", |_| ());
        ui(&mut app, |ui| {
            let at = ui.find(label).unwrap().bounds().center();
            ui.point_at(at + iced::Vector::new(0.0, 100.0));
            let _ = ui.simulate(iced_test::simulator::click());
        });
        let editor = app.editor.as_ref().expect("a new task");
        assert_eq!((editor.id, editor.date), (0, d("2026-12-09")));
        assert_eq!(app.mode, mode);

        // A task in the same day still opens itself.
        let _ = app.update(Message::CloseEditor);
        click(&mut app, "Lunch");
        let _ = app.update(Message::Released);
        assert_eq!(app.editor.as_ref().unwrap().title, "Lunch");
    }
}

#[test]
fn day_view_opens_steps_and_adds_events_by_the_hour() {
    let mut app = empty();
    app.mode = Mode::Week;
    click(&mut app, "Friday");
    assert_eq!((app.mode, app.focus), (Mode::Day, d("2026-12-18")));
    click(&mut app, "›");
    assert_eq!(app.focus, d("2026-12-19"));

    click(&mut app, "03:00");
    let editor = app.editor.as_ref().unwrap();
    assert_eq!((editor.kind, editor.date), (Kind::Event, d("2026-12-19")));
    let _ = app.update(Message::Title("Night train".into()));
    click(&mut app, "Add event");
    assert_eq!(app.events[0].time.unwrap().0, parse_time("3").unwrap());

    // The event sits above its hour and takes the click.
    click(&mut app, "Night train");
    assert_eq!(app.editor.as_ref().unwrap().id, app.events[0].id);
}

#[test]
fn switching_to_day_lands_on_today_when_it_is_visible() {
    let mut app = empty();
    app.focus = d("2026-12-01");
    click(&mut app, "Day");
    assert_eq!(app.focus, app.today);
    app.mode = Mode::Month;
    app.focus = d("2027-02-10");
    click(&mut app, "Day");
    assert_eq!(app.focus, d("2027-02-01"));
}

#[test]
fn choose_which_weekdays_an_event_repeats_on() {
    let mut app = empty(); // today is a Sunday
    let _ = app.update(Message::New(Kind::Event, app.today));
    let _ = app.update(Message::Title("Standup".into()));
    click(&mut app, "Weekdays");
    // The editor is drawn over the month grid, whose headings are also "Tue"
    // and "Thu", so send these two directly.
    let _ = app.update(Message::RepeatDay(Weekday::Tue));
    let _ = app.update(Message::RepeatDay(Weekday::Thu));
    ui(&mut app, |ui| {
        assert!(ui.find("Starts Monday, 21 December.").is_ok());
    });
    click(&mut app, "Add event");

    let days: Vec<_> = (20..=27)
        .filter(|n| app.events_on(d(&format!("2026-12-{n}"))).count() > 0)
        .collect();
    assert_eq!(days, [21, 23, 25]);

    // Reopening shows the same choice.
    let _ = app.update(Message::EditEvent(app.events[0].id));
    assert_eq!(
        app.editor.as_ref().unwrap().repeat.to_string(),
        "Every Mon, Wed, Fri"
    );
}

#[test]
fn weekday_buttons_can_be_clicked() {
    let mut app = empty();
    app.mode = Mode::Day; // no "Tue" heading behind the dialog here
    let _ = app.update(Message::New(Kind::Task, app.today));
    click(&mut app, "Weekly");
    click(&mut app, "Tue");
    assert_eq!(
        app.editor.as_ref().unwrap().repeat.to_string(),
        "Every Tue, Sun"
    );
}

#[test]
fn renaming_a_dragged_occurrence_leaves_it_in_place() {
    let mut app = empty();
    add(&mut app, "Review", "2026-12-18", |t| {
        t.repeat = Repeat::Weekly(DaySet::only(Weekday::Fri));
        t.date = d("2026-12-20");
    });
    let _ = app.update(Message::Press(find(&app, "Review").id));
    let _ = app.update(Message::Released);
    let _ = app.update(Message::Title("Weekly review".into()));
    let _ = app.update(Message::Save);
    let task = find(&app, "Weekly review");
    assert_eq!((task.date, task.anchor), (d("2026-12-20"), d("2026-12-18")));
}

fn add_member(app: &mut App, name: &str) {
    let _ = app.update(Message::NewMember);
    let _ = app.update(Message::Title(format!(" {name} ")));
    let _ = app.update(Message::Contact(format!(
        "{}@example.com",
        name.to_lowercase()
    )));
    let _ = app.update(Message::Save);
}

fn with_member(name: &str) -> (App, i64) {
    let mut app = empty();
    app.mode = Mode::Team;
    add_member(&mut app, name);
    let id = app.member.unwrap();
    (app, id)
}

#[test]
fn track_work_from_start_to_blocked_to_done() {
    let (mut app, _) = with_member("Maya");
    click(&mut app, "Add work");
    let _ = app.update(Message::Title("Login page".into()));
    click(&mut app, "Tomorrow");
    // The dialog's own button is the last one drawn with this label.
    let _ = app.update(Message::Save);
    assert_eq!(app.work[0].due, d("2026-12-21"));

    click(&mut app, "In review");
    assert_eq!(app.work[0].status, Status::InReview);

    // Block it, then look three days later.
    let _ = app.update(Message::EditWork(app.work[0].id));
    let _ = app.update(Message::Blocker("API access".into()));
    let _ = app.update(Message::Date(d("2026-12-22")));
    click(&mut app, "Save changes");
    app.set_today(d("2026-12-23"));
    let _ = app.update(Message::EditWork(app.work[0].id));
    let _ = app.update(Message::Blocker("API access from Ops".into()));
    let _ = app.update(Message::Save);
    let work = app.work[0].clone();
    assert_eq!(work.first_due, d("2026-12-21"));
    assert_eq!(work.blocker.as_ref().unwrap().1, d("2026-12-20"));
    ui(&mut app, |ui| {
        assert!(ui.find("1 blocked, 1 late").is_ok());
        assert!(
            ui.find("Blocked for 3 days: API access from Ops").is_ok(),
            "in the list and on the page"
        );
        assert!(ui.find("First due Mon 21 Dec").is_ok());
    });

    click(&mut app, "Done");
    ui(&mut app, |ui| {
        assert!(ui.find("Nothing blocked or late").is_ok());
        assert!(ui.find("Login page").is_err(), "done work is folded away");
    });
    click(&mut app, "Show 1 done");
    ui(&mut app, |ui| assert!(ui.find("Login page").is_ok()));
}

#[test]
fn action_items_record_who_and_can_be_undone() {
    let (mut app, id) = with_member("Maya");
    let _ = app.update(Message::NewFor(Kind::Action, id));
    let _ = app.update(Message::Title("Share testing guide".into()));
    click(&mut app, "Me");
    click(&mut app, "Add action item");
    let action = app.actions[0].clone();
    assert!(action.mine && !action.done);

    let _ = app.update(Message::ToggleAction(action.id));
    assert!(app.actions[0].done);
    let _ = app.update(Message::ToggleAction(action.id));

    click(&mut app, "Share testing guide");
    click(&mut app, "Delete item");
    assert!(app.actions.is_empty());
    click(&mut app, "Undo");
    assert_eq!(app.actions, [action]);
}

#[test]
fn leave_shows_who_is_away_and_marks_work_due_then() {
    let (mut app, id) = with_member("Maya");
    let sees = |app: &mut App, label: &str| {
        let mut found = false;
        ui(app, |ui| found = ui.find(label).is_ok());
        found
    };
    assert!(sees(&mut app, "Nobody away in the next 14 days"));

    // Today is Sunday 20 December. The first day moves the single day along.
    click(&mut app, "Add leave");
    let _ = app.update(Message::Date(d("2026-12-28")));
    let _ = app.update(Message::Part(DayPart::Morning));
    let _ = app.update(Message::PickLast(true));
    let _ = app.update(Message::Date(d("2027-01-02")));
    click(&mut app, "Save leave");
    let trip = app.leave[0].clone();
    assert_eq!(
        (trip.member, trip.first, trip.last, trip.part),
        (id, d("2026-12-28"), d("2027-01-02"), DayPart::Full),
        "half days are for single days"
    );
    let away = "Away Mon 28 Dec to Sat 2 Jan 2027";
    assert!(sees(&mut app, away), "on the card");
    assert!(sees(&mut app, &format!("Maya: {away}")), "in the list");

    // Both halves of a day make a full one.
    for (part, expected) in [
        (DayPart::Morning, DayPart::Morning),
        (DayPart::Afternoon, DayPart::Full),
    ] {
        let _ = app.update(Message::NewFor(Kind::Leave, id));
        let _ = app.update(Message::Part(part));
        let _ = app.update(Message::Save);
        assert_eq!(app.away(id, app.today), Some(expected));
    }
    assert!(sees(&mut app, "Maya: Away this morning"));
    assert_eq!(app.away(id, d("2026-12-27")), None);
    assert_eq!(app.away(id, d("2027-01-02")), Some(DayPart::Full));
    assert_eq!(app.away(id, d("2027-01-03")), None);

    add_member(&mut app, "Asha");
    let asha = app.member.unwrap();
    for (first, note) in [("2026-12-01", ""), ("2026-12-10", "Dentist")] {
        let _ = app.update(Message::NewFor(Kind::Leave, asha));
        let _ = app.update(Message::Date(d(first)));
        let _ = app.update(Message::Title(note.into()));
        let _ = app.update(Message::Save);
    }
    click(&mut app, "Team leave");
    assert_eq!(
        app.sheet.take().unwrap().text.text().trim_end(),
        "Team leave on Sun 20 Dec\n\
         \nAway today\n- Maya: Sun 20 Dec, morning\n- Maya: Sun 20 Dec, afternoon\n\
         \nComing up\n- Maya: Mon 28 Dec to Sat 2 Jan 2027\n\
         \nPast\n- Asha: Thu 10 Dec (Dentist)\n- Asha: Tue 1 Dec"
    );
    let _ = app.update(Message::DeleteMember(asha));

    // Work is still saved, with a warning in the dialog and on the card.
    let _ = app.update(Message::NewFor(Kind::Work, id));
    let _ = app.update(Message::Title("Login page".into()));
    assert!(!sees(&mut app, "Away that day"));
    let _ = app.update(Message::Date(d("2026-12-30")));
    assert!(sees(&mut app, "Away that day"));
    let _ = app.update(Message::Save);
    assert_eq!(app.work[0].due, d("2026-12-30"));
    assert!(sees(&mut app, "Away that day"));
    let _ = app.update(Message::SetStatus(app.work[0].id, Status::Done));
    let _ = app.update(Message::ShowDone(true));
    assert!(!sees(&mut app, "Away that day"), "done work is not at risk");

    // A last day before the first moves both.
    let _ = app.update(Message::EditLeave(trip.id));
    let _ = app.update(Message::PickLast(true));
    let _ = app.update(Message::Date(d("2026-12-24")));
    let editor = app.editor.as_ref().unwrap();
    assert_eq!(
        (editor.date, editor.last),
        (d("2026-12-24"), d("2026-12-24"))
    );
    click(&mut app, "Delete leave");
    assert_eq!(app.leave.len(), 2);
    click(&mut app, "Undo");
    assert!(app.leave.contains(&trip));

    let _ = app.update(Message::DeleteMember(id));
    assert!(app.leave.is_empty());
}

#[test]
fn notes_are_kept_per_developer_newest_first() {
    let (mut app, id) = with_member("Maya");
    click(&mut app, "Add note");
    let _ = app.update(Message::Save);
    assert_eq!(app.editor.as_ref().unwrap().error, Some("Write a note."));
    let typed = "Wants more backend work\nHappy with the team";
    let paste = text_editor::Edit::Paste(std::sync::Arc::new(typed.into()));
    let _ = app.update(Message::NoteText(text_editor::Action::Edit(paste)));
    click(&mut app, "Save note");
    let note = app.notes[0].clone();
    assert_eq!((&*note.text, note.date), (typed, app.today));

    for day in ["2026-12-01", "2026-12-08", "2026-12-15"] {
        app.db
            .save_note(&Note {
                id: 0,
                member: id,
                date: d(day),
                text: format!("Talk on {day}"),
            })
            .unwrap();
    }
    app.reload();
    assert_eq!(app.notes[0], note);
    // Note text is drawn as Markdown, which tests cannot search.
    ui(&mut app, |ui| {
        assert!(ui.find("Show 1 earlier").is_ok(), "folded away")
    });
    let _ = app.update(Message::ShowNotes(true));
    ui(&mut app, |ui| {
        assert!(ui.find("Show only the latest notes").is_ok())
    });

    let _ = app.update(Message::EditNote(note.id));
    assert_eq!(app.editor.as_ref().unwrap().note.text().trim(), typed);
    click(&mut app, "Delete note");
    assert_eq!(app.notes.len(), 3);
    click(&mut app, "Undo");
    assert_eq!(app.notes[0], note);

    add_member(&mut app, "Asha");
    ui(&mut app, |ui| {
        assert!(ui.find("No notes from your 1:1s yet.").is_ok())
    });
    let _ = app.update(Message::DeleteMember(id));
    assert!(app.notes.is_empty());
}

#[test]
fn my_action_items_show_in_the_day_view() {
    let (mut app, member) = with_member("Maya");
    for (title, mine, due, done) in [
        ("Share the guide", true, "2026-12-18", false),
        ("Ask Ops for access", true, "2026-12-20", false),
        ("Book the next 1:1", true, "2026-12-22", false),
        ("Sent feedback", true, "2026-12-18", true),
        ("Read the docs", false, "2026-12-20", false),
    ] {
        app.db
            .save_action(&Action {
                id: 0,
                member,
                title: title.into(),
                mine,
                due: d(due),
                done,
                alarm: Alarm::default(),
                finished: None,
            })
            .unwrap();
    }
    app.reload();
    let titles = |app: &App, day: &str| -> Vec<String> {
        app.my_actions_on(d(day)).map(|a| a.title.clone()).collect()
    };
    assert_eq!(
        titles(&app, "2026-12-20"),
        ["Share the guide", "Ask Ops for access"]
    );
    assert_eq!(
        titles(&app, "2026-12-18"),
        ["Share the guide", "Sent feedback"]
    );
    assert_eq!(titles(&app, "2026-12-22"), ["Book the next 1:1"]);

    app.mode = Mode::Day;
    ui(&mut app, |ui| {
        assert!(ui.find("From your 1:1s").is_ok());
        assert!(ui.find("1:1 with Maya").is_ok());
        assert!(ui.find("2 days late").is_ok());
        assert!(ui.find("Read the docs").is_err(), "theirs, not mine");
    });
    click(&mut app, "Ask Ops for access");
    assert_eq!(app.editor.as_ref().unwrap().kind, Kind::Action);
    let _ = app.update(Message::CloseEditor);

    app.focus = d("2026-12-21");
    ui(&mut app, |ui| {
        assert!(ui.find("From your 1:1s").is_err(), "no empty heading");
    });
}

#[test]
fn current_work_prefers_what_is_under_way() {
    let (mut app, member) = with_member("Asha");
    for (title, status, due) in [
        ("Later", Status::InProgress, "2026-12-30"),
        ("Sooner", Status::InProgress, "2026-12-28"),
        ("Not begun", Status::NotStarted, "2026-12-21"),
        ("Finished", Status::Done, "2026-12-01"),
    ] {
        app.db
            .save_work(&Work {
                id: 0,
                member,
                title: title.into(),
                status,
                due: d(due),
                first_due: d(due),
                blocker: None,
                alarm: Alarm::default(),
                finished: None,
                feature: None,
                ticket: String::new(),
                begins: None,
                waits: Vec::new(),
            })
            .unwrap();
    }
    app.reload();
    assert_eq!(app.current_work(member).unwrap().title, "Sooner");
}

#[test]
fn removing_a_developer_asks_first_and_takes_only_their_items() {
    let (mut app, first) = with_member("Asha");
    let _ = app.update(Message::NewFor(Kind::Work, first));
    let _ = app.update(Message::Title("Asha's work".into()));
    let _ = app.update(Message::Save);
    add_member(&mut app, "Maya");
    let second = app.member.unwrap();
    let _ = app.update(Message::NewFor(Kind::Work, second));
    let _ = app.update(Message::Title("Maya's work".into()));
    let _ = app.update(Message::Save);

    click(&mut app, "Remove from team");
    assert_eq!(app.members.len(), 2);
    click(&mut app, "Remove Maya and 1 item for good");
    assert_eq!(app.members.len(), 1);
    assert_eq!(app.member, Some(first));
    assert_eq!(app.work.len(), 1);
    assert_eq!(app.work[0].title, "Asha's work");
}

#[test]
fn editing_a_developer_keeps_their_items() {
    let (mut app, id) = with_member("Asha");
    let _ = app.update(Message::NewFor(Kind::Work, id));
    let _ = app.update(Message::Title("Orders".into()));
    let _ = app.update(Message::Save);
    click(&mut app, "Edit");
    let _ = app.update(Message::Contact("asha.k".into()));
    click(&mut app, "Save changes");
    assert_eq!(app.members[0].contact, "asha.k");
    assert_eq!(app.members[0].id, id);
    assert_eq!(app.work.len(), 1);
}

#[test]
fn connect_to_gitlab_and_see_what_waits_for_review() {
    let dir = std::env::temp_dir().join(format!("daytodo-connect-{}", std::process::id()));
    let path = dir.join("gitlab.json");
    let (mut app, maya) = with_member("Maya");
    app = app.connect(Some(path.clone())).0;
    assert!(!app.fetching, "nothing is sent before connecting");

    let (url, _) = crate::gitlab::tests::server(crate::gitlab::tests::sample);
    click(&mut app, "Connect GitLab to see merge requests");
    let _ = app.update(Message::Title(format!("{url}/")));
    click(&mut app, "Connect");
    assert!(
        app.editor.as_ref().unwrap().error.is_some(),
        "needs a token"
    );
    let _ = app.update(Message::Contact("secret".into()));
    click(&mut app, "Connect");
    assert!(app.editor.is_none() && app.fetching && path.exists());

    let answer = gitlab::fetch(app.gitlab.as_ref().unwrap(), &app.members, Scope::Mine);
    let _ = app.update(Message::Fetched(app.request - 1, Err("old".into())));
    assert!(app.fetching, "an outdated answer is ignored");
    let _ = app.update(Message::Fetched(app.request, answer));
    ui(&mut app, |ui| {
        assert!(ui.find("1 to review").is_ok());
        assert!(ui.find("1 to review").is_ok());
        assert!(ui.find("Login validation").is_ok());
        assert!(ui.find("Opened 8 Dec").is_ok());
        assert!(ui.find("Review asked 17 Dec").is_ok());
        assert!(ui.find("@maya on GitLab").is_ok());
        assert!(ui.find("1 failed pipeline").is_ok());
        assert!(ui.find("Pipeline failed").is_ok());
        assert!(ui.find("1 waiting on them").is_ok());
        assert!(ui.find("Waiting on Maya").is_ok());
        assert!(ui.find("Needs another look").is_ok());
        assert!(ui.find("You requested changes").is_ok());
        assert!(ui.find("1 unresolved comment").is_ok());
    });

    // Oldest first until told otherwise, and the choice is remembered.
    let titles = |app: &App| -> Vec<String> {
        let sorted = app.sorted_reviews(maya);
        sorted.iter().map(|r| r.title.clone()).collect()
    };
    let mut newer = app.fetched.reviews[0].clone();
    newer.title = "AB-7: Newer".into();
    newer.opened += chrono::TimeDelta::hours(1);
    app.fetched.reviews.insert(0, newer);
    assert_eq!(titles(&app), ["Login validation", "AB-7: Newer"]);
    click(&mut app, "Newest");
    assert_eq!(titles(&app), ["AB-7: Newer", "Login validation"]);
    ui(&mut app, |ui| assert!(ui.find("AB-7").is_ok()));
    let saved = Config::load(&path).unwrap().unwrap();
    assert!(saved.newest_first && saved.token == "secret");

    // Going offline keeps the last answer on screen.
    let _ = app.update(Message::Fetched(app.request, Err("No network".into())));
    ui(&mut app, |ui| {
        assert!(ui.find("No network").is_ok());
        assert!(ui.find("Login validation").is_ok());
    });

    // A saved token is never sent to a different address.
    click(&mut app, "Connection");
    let _ = app.update(Message::Title("https://other.example.com".into()));
    click(&mut app, "Save changes");
    assert!(app.editor.as_ref().unwrap().error.is_some());
    click(&mut app, "Disconnect");
    assert!(app.gitlab.is_none() && !path.exists());
    assert_eq!(
        app.fetched
            .reviews
            .iter()
            .filter(|r| r.member == maya)
            .count(),
        0
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn connect_to_jira_and_see_points_by_sprint() {
    let dir = std::env::temp_dir().join(format!("daytodo-jira-{}", std::process::id()));
    let path = dir.join("jira.json");
    let (mut app, _) = with_member("Maya");
    app = app.connect_jira(Some(path.clone())).0;
    assert!(!app.jira.fetching, "nothing is sent before connecting");

    let (url, _) = crate::gitlab::tests::server(crate::jira::tests::sample);
    click(&mut app, "Connect Jira to see sprints");
    let _ = app.update(Message::Title(format!("{url}/")));
    click(&mut app, "Connect");
    assert!(app.editor.as_ref().unwrap().error.is_some());
    let _ = app.update(Message::Contact("secret".into()));
    click(&mut app, "Connect");
    assert!(app.editor.is_none() && app.jira.fetching && path.exists());

    let answer = jira::fetch(app.jira.config.as_ref().unwrap(), &app.members);
    let old = app.jira.request - 1;
    let _ = app.update(Message::JiraFetched(old, Err("old".into())));
    assert!(app.jira.fetching, "an outdated answer is ignored");
    let _ = app.update(Message::JiraFetched(app.jira.request, answer));
    ui(&mut app, |ui| {
        assert!(ui.find("Maya Lee in Jira").is_ok());
        assert!(ui.find("Sprint 5: 5 of 7.5 points").is_ok());
        assert!(ui.find("5 of 7.5 points done").is_ok());
        assert!(ui.find("1 not estimated").is_ok());
        assert!(ui.find("Cart total").is_ok());
        assert!(ui.find("Finished before").is_err());
    });
    click(&mut app, "Sprint 4, web");
    ui(&mut app, |ui| {
        assert!(ui.find("3 of 8 points done").is_ok());
        assert!(ui.find("Carried over").is_ok());
        assert!(ui.find("Cart total").is_err());
    });

    // A saved token is never sent to a different address.
    let _ = app.update(Message::JiraSettings);
    let _ = app.update(Message::Title("https://other.example.com".into()));
    click(&mut app, "Save changes");
    assert!(app.editor.as_ref().unwrap().error.is_some());
    click(&mut app, "Disconnect");
    assert!(app.jira.config.is_none() && !path.exists());
    ui(&mut app, |ui| assert!(ui.find("Cart total").is_err()));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_timesheet_link_is_saved_and_offered() {
    let (mut app, id) = with_member("Maya");
    ui(&mut app, |ui| assert!(ui.find("Timesheet").is_err()));
    let _ = app.update(Message::EditMember(id));
    let _ = app.update(Message::Timesheet("file:///etc/passwd".into()));
    let _ = app.update(Message::Save);
    assert!(app.editor.as_ref().unwrap().error.is_some());
    let _ = app.update(Message::Timesheet("sheets.example.com/a#gid=7".into()));
    let _ = app.update(Message::Save);
    let link = "https://sheets.example.com/a#gid=7";
    assert_eq!(app.members[0].timesheet, link);
    // Not clicked for real: that would open a browser.
    let mut ui = simulator(app.view());
    ui.click("Timesheet").unwrap();
    let sent: Vec<_> = ui.into_messages().collect();
    assert!(matches!(&sent[..], [Message::OpenLink(url)] if url == link));
}

#[test]
fn sections_fold_and_stay_folded() {
    let (mut app, _) = with_member("Maya");
    click(&mut app, "Work");
    ui(&mut app, |ui| {
        assert!(ui.find("No open work.").is_err());
        assert!(ui.find("Add work").is_ok(), "still at hand");
        assert!(ui.find("No notes from your 1:1s yet.").is_ok());
    });
    let mut app = App::new(app.db, app.today);
    app.mode = Mode::Team;
    assert_eq!(app.folded, ["Work"]);
    click(&mut app, "Work");
    ui(&mut app, |ui| assert!(ui.find("No open work.").is_ok()));
}

#[test]
fn merge_requests_can_be_filtered() {
    let (mut app, _) = with_member("Maya");
    let (url, _) = crate::gitlab::tests::server(crate::gitlab::tests::sample);
    app.gitlab = Some(Config {
        url,
        token: "secret".into(),
        newest_first: false,
    });
    let answer = |app: &App, scope| {
        let fetched = gitlab::fetch(app.gitlab.as_ref().unwrap(), &app.members, scope);
        Message::Fetched(app.request, fetched)
    };
    let message = answer(&app, Scope::Mine);
    let _ = app.update(message);

    click(&mut app, "Unresolved");
    ui(&mut app, |ui| {
        assert!(ui.find("Login validation").is_err());
        assert!(ui.find("Nothing here matches the filter.").is_ok());
        assert!(ui.find("Needs another look").is_ok());
    });
    click(&mut app, "Drafts");
    ui(&mut app, |ui| {
        assert!(ui.find("Needs another look").is_err());
        assert!(ui.find("1 waiting on them").is_ok(), "still told");
    });
    click(&mut app, "Any status");

    click(&mut app, "All");
    assert!(app.fetching, "the others are asked for now");
    ui(&mut app, |ui| {
        assert!(ui.find("Other open").is_ok());
        assert!(ui.find("No other open merge requests.").is_err());
    });
    let message = answer(&app, Scope::All);
    let _ = app.update(message);
    ui(&mut app, |ui| {
        assert!(ui.find("Somebody else reviews this").is_ok());
        assert!(ui.find("Login validation").is_ok());
    });
    click(&mut app, "For me");
    assert!(!app.fetching);
    ui(&mut app, |ui| {
        assert!(ui.find("Somebody else reviews this").is_err())
    });
}

#[test]
fn reminders_fire_once_and_again_after_moving() {
    use crate::reminders::{due, run};
    let (mut app, member) = with_member("Asha");
    let at = |s: &str| {
        format!("2026-12-{s}:00")
            .parse::<chrono::NaiveDateTime>()
            .unwrap()
    };
    for (kind, title) in [
        (Kind::Task, "Report"),
        (Kind::Action, "Guide"),
        (Kind::Work, "Cart"),
    ] {
        let _ = app.update(Message::NewFor(kind, member));
        let _ = app.update(Message::Title(title.into()));
        let _ = app.update(Message::Date(d("2026-12-21")));
        let _ = app.update(Message::Start("17:00".into()));
        if kind == Kind::Task {
            click(&mut app, "1 hour");
        }
        let _ = app.update(Message::Save);
        assert!(app.editor.is_none());
    }
    let titles = |app: &App, now| -> Vec<String> {
        due(&app.db, at(now))
            .unwrap()
            .into_iter()
            .map(|r| r.title)
            .collect()
    };
    assert!(titles(&app, "21T15:59").is_empty());
    assert_eq!(titles(&app, "21T16:00"), ["Report"]);
    assert_eq!(titles(&app, "21T16:30"), ["Report", "Cart", "Guide"]);
    assert!(titles(&app, "21T17:15").is_empty(), "too late to help");
    let bodies: Vec<_> = due(&app.db, at("21T16:30")).unwrap();
    assert_eq!(bodies[0].body, "Task due at 17:00, in 30 minutes");
    assert_eq!(bodies[1].body, "Asha: work due at 17:00, in 30 minutes");

    let shown = std::cell::RefCell::new(0);
    let count = |_: &crate::reminders::Reminder| {
        *shown.borrow_mut() += 1;
        Ok(())
    };
    // A failure is retried; success is not repeated.
    assert!(run(&app.db, at("21T16:00"), |_| Err("no desktop".into())).is_err());
    run(&app.db, at("21T16:00"), count).unwrap();
    run(&app.db, at("21T16:01"), count).unwrap();
    assert_eq!(*shown.borrow(), 1);
    app.db
        .move_task(find(&app, "Report").id, d("2026-12-22"))
        .unwrap();
    run(&app.db, at("22T16:00"), count).unwrap();
    assert_eq!(*shown.borrow(), 2);

    app.reload();
    let _ = app.update(Message::Toggle(find(&app, "Report").id));
    assert!(titles(&app, "22T16:30").is_empty(), "done");
}

#[test]
fn a_date_and_time_in_the_title_are_used_unless_told_otherwise() {
    let mut app = empty();
    let start = |app: &mut App, kind, title: &str| {
        let _ = app.update(Message::New(kind, app.today));
        let _ = app.update(Message::Title(title.into()));
    };
    start(&mut app, Kind::Task, "Send report tomorrow 5pm");
    ui(&mut app, |ui| {
        assert!(ui.find("“Send report” on Mon 21 Dec at 17:00").is_ok());
    });
    let _ = app.update(Message::Save);
    let task = find(&app, "Send report");
    assert_eq!(task.date, d("2026-12-21"));
    assert_eq!(task.alarm.time, parse_time("17:00"));

    start(&mut app, Kind::Task, "Watch Friday");
    click(&mut app, "Keep as typed");
    let _ = app.update(Message::Save);
    assert_eq!(find(&app, "Watch Friday").date, app.today);

    // A date picked by hand wins.
    start(&mut app, Kind::Task, "Call Asha friday");
    let _ = app.update(Message::Date(d("2026-12-30")));
    let _ = app.update(Message::Save);
    assert_eq!(find(&app, "Call Asha").date, d("2026-12-30"));

    start(&mut app, Kind::Event, "Demo monday 3pm");
    let _ = app.update(Message::Save);
    let time = |t| parse_time(t).unwrap();
    assert_eq!(app.events[0].time, Some((time("15"), time("16"))));

    // Renaming an old task must not move it.
    let _ = app.update(Message::Open(Kind::Task, task.id));
    let _ = app.update(Message::Title("Send report friday".into()));
    let _ = app.update(Message::Save);
    assert_eq!(find(&app, "Send report friday").date, d("2026-12-21"));
}

#[test]
fn tasks_have_notes_and_subtasks() {
    let mut app = empty();
    let _ = app.update(Message::New(Kind::Task, app.today));
    let _ = app.update(Message::Title("Release".into()));
    for step in ["Changelog", "Tag", "Announce"] {
        let _ = app.update(Message::NewStep(step.into()));
        if step != "Announce" {
            let _ = app.update(Message::AddStep);
        }
    }
    let _ = app.update(Message::ToggleStep(0));
    let _ = app.update(Message::RemoveStep(1));
    let paste = text_editor::Edit::Paste(std::sync::Arc::new("Ask Ops first".into()));
    let _ = app.update(Message::NoteText(text_editor::Action::Edit(paste)));
    let _ = app.update(Message::NoteText(text_editor::Action::SelectAll));
    let _ = app.update(Message::Format(Format::Bold));
    let _ = app.update(Message::Save);
    let task = find(&app, "Release");
    assert_eq!(task.notes, "**Ask Ops first**");
    let steps: Vec<_> = task.steps.iter().map(|s| (&*s.title, s.done)).collect();
    // The last one was typed but never added.
    assert_eq!(steps, [("Changelog", true), ("Announce", false)]);
    app.mode = Mode::Day;
    ui(&mut app, |ui| {
        assert!(ui.find("1 of 2 subtasks").is_ok());
    });
    // Drawn as Markdown, which tests cannot search.
    assert_eq!(app.task_text[&task.id].len(), 1);

    // Opening and saving changes nothing, and undo brings everything back.
    click(&mut app, "Release");
    let _ = app.update(Message::Save);
    assert_eq!(find(&app, "Release"), task);
    click(&mut app, "Release");
    let _ = app.update(Message::Delete);
    let _ = app.update(Message::Undo);
    assert_eq!(find(&app, "Release"), task);
}

#[test]
fn search_finds_everything_and_opens_it() {
    let (mut app, member) = with_member("Maya");
    add(&mut app, "Cart budget", "2026-12-28", |_| ());
    add(&mut app, "Old cart", "2026-12-20", |t| t.done = true);
    add(&mut app, "Shopping", "2026-12-22", |t| {
        t.notes = "cart wheels".into()
    });
    for (kind, title) in [
        (Kind::Event, "Cart demo"),
        (Kind::Work, "Cart page"),
        (Kind::Action, "Read cart docs"),
    ] {
        let _ = app.update(Message::NewFor(kind, member));
        let _ = app.update(Message::Title(title.into()));
        let _ = app.update(Message::Date(d("2026-12-24")));
        let _ = app.update(Message::Save);
    }
    app.db
        .save_note(&Note {
            id: 0,
            member,
            date: d("2026-12-19"),
            text: "Went well\nCart is hard".into(),
        })
        .unwrap();
    app.reload();

    let _ = app.update(Message::Key(Key::Character("/".into()), Default::default()));
    ui(&mut app, |ui| {
        ui.click(iced_test::selector::id(SEARCH_INPUT)).unwrap();
        ui.typewrite("c");
    });
    assert_eq!(app.search.as_deref(), Some("c"));
    let _ = app.update(Message::Search("CART".into()));
    let titles: Vec<_> = app.found().iter().map(|h| h.title).collect();
    assert_eq!(
        titles,
        [
            "Cart is hard",
            "Shopping",
            "Cart demo",
            "Cart page",
            "Read cart docs",
            "Cart budget",
            "Old cart"
        ]
    );
    let press = |app: &mut App, key| {
        let _ = app.update(Message::Key(Key::Named(key), Default::default()));
        app.picked
    };
    assert_eq!(press(&mut app, Named::ArrowUp), 0);
    assert_eq!(press(&mut app, Named::ArrowDown), 1);
    let _ = app.update(Message::OpenPicked);
    assert_eq!(app.editor.as_ref().unwrap().title, "Shopping");
    let _ = app.update(Message::Escape);
    let _ = app.update(Message::OpenSearch);
    let _ = app.update(Message::Search("CART".into()));
    for _ in 0..20 {
        press(&mut app, Named::ArrowDown);
    }
    assert_eq!(app.picked, 6, "stops at the last one");
    let _ = app.update(Message::Search("maya page".into()));
    assert_eq!(app.picked, 0);
    let _ = app.update(Message::OpenPicked);
    let editor = app.editor.as_ref().unwrap();
    assert_eq!((editor.kind, &*editor.title), (Kind::Work, "Cart page"));
    assert!(app.search.is_none() && app.mode == Mode::Team);
    let _ = app.update(Message::Escape);

    let _ = app.update(Message::OpenSearch);
    let _ = app.update(Message::Search("wheels".into()));
    click(&mut app, "Shopping");
    assert_eq!((app.mode, app.focus), (Mode::Day, d("2026-12-22")));
    let _ = app.update(Message::Escape);

    let _ = app.update(Message::OpenSearch);
    let _ = app.update(Message::Search("nowhere".into()));
    let _ = app.update(Message::OpenPicked);
    assert!(app.editor.is_none());
    let _ = app.update(Message::Escape);
    assert!(app.search.is_none());

    let _ = app.update(Message::Open(Kind::Task, 999));
    assert!(app.error.is_some() && app.editor.is_none());
}

#[cfg(target_os = "linux")]
#[test]
fn a_notification_can_be_snoozed_or_opened() {
    use crate::reminders::{Reminder, due, interactive, run};
    let mut app = empty();
    // Snoozing counts from the real time.
    let now = chrono::Local::now().naive_local();
    let at = now + chrono::TimeDelta::minutes(5);
    add(&mut app, "Pay $HOME & co", &at.date().to_string(), |t| {
        t.alarm = Alarm {
            time: parse_time(&at.format("%H:%M").to_string()),
            remind: Some(15),
        }
    });
    let shown = std::cell::RefCell::new(Vec::new());
    let check = |app: &App, minutes| {
        let now = now + chrono::TimeDelta::minutes(minutes);
        run(&app.db, now, |r: &Reminder| {
            shown.borrow_mut().push(r.clone());
            Ok(())
        })
        .unwrap();
        shown.take()
    };
    let first = check(&app, 0).remove(0);
    let packed = interactive::pack(&first);
    assert!(packed.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(interactive::unpack(&packed), Some(first.clone()));
    assert_eq!(interactive::unpack("zz"), None);

    assert_eq!(interactive::act(&app.db, &first.key, "10"), Ok(None));
    assert!(check(&app, 9).is_empty());
    let second = check(&app, 12).remove(0);
    assert!(second.body.ends_with("minutes ago"), "{}", second.body);
    assert!(check(&app, 13).is_empty(), "only once");
    // Again, for longer, from the second notification.
    assert_eq!(interactive::act(&app.db, &second.key, "60"), Ok(None));
    assert!(check(&app, 58).is_empty());
    assert_eq!(check(&app, 62).len(), 1);

    let id = app.tasks[0].id;
    let open = interactive::act(&app.db, &second.key, "default").unwrap();
    assert_eq!(open, Some(Request::Open(Kind::Task, id)));
    assert_eq!(interactive::act(&app.db, &first.key, ""), Ok(None));
    let _ = app.update(Message::Asked(open.unwrap()));
    assert_eq!(app.editor.as_ref().unwrap().id, id);

    let _ = app.update(Message::CloseEditor);
    assert_eq!(interactive::act(&app.db, &first.key, "10"), Ok(None));
    let _ = app.update(Message::Toggle(id));
    let later = now + chrono::TimeDelta::minutes(12);
    assert!(due(&app.db, later).unwrap().is_empty(), "done");
}

#[test]
fn a_task_dropped_on_the_schedule_is_planned_for_that_time() {
    let mut app = empty();
    app.mode = Mode::Day;
    add(&mut app, "Write the plan", "2026-12-19", |_| ());
    add(&mut app, "Lunch", "2026-12-20", |_| ());
    let mut five = Point::ORIGIN;
    ui(&mut app, |ui| {
        let label = ui.find("05:00").unwrap().bounds();
        // The hour starts at its line, just above the label.
        five = Point::new(label.center_x(), label.y - 5.0);
    });
    drag(
        &mut app,
        "Lunch",
        five + iced::Vector::new(0.0, HOUR * 0.5 + 2.0),
    );
    assert_eq!(app.drag.as_ref().unwrap().time, parse_time("05:30"));
    ui(&mut app, |ui| {
        assert!(ui.find("05:30").is_ok(), "where it will go")
    });
    let _ = app.update(Message::Released);
    let lunch = find(&app, "Lunch");
    assert_eq!(
        (lunch.date, lunch.alarm.time),
        (app.today, parse_time("05:30"))
    );

    // A late task moves to today as well, and leaving the hours drops only the time.
    let late = find(&app, "Write the plan").id;
    let _ = app.update(Message::Press(late));
    let _ = app.update(Message::PointerMoved(Point::ORIGIN));
    let _ = app.update(Message::PointerMoved(Point::new(50.0, 50.0)));
    let _ = app.update(Message::DragAt(app.today, HOUR * 30.0));
    assert_eq!(app.drag.as_ref().unwrap().time, parse_time("23:45"));
    let _ = app.update(Message::DragAt(app.today, HOUR * 9.0 + 20.0));
    let _ = app.update(Message::Released);
    let plan = find(&app, "Write the plan");
    assert_eq!(
        (plan.date, plan.alarm.time),
        (app.today, parse_time("09:15"))
    );

    let _ = app.update(Message::Press(late));
    let _ = app.update(Message::PointerMoved(Point::ORIGIN));
    let _ = app.update(Message::PointerMoved(Point::new(50.0, 50.0)));
    let _ = app.update(Message::DragAt(app.today, HOUR * 11.0));
    let _ = app.update(Message::LeaveHours);
    let _ = app.update(Message::Released);
    assert_eq!(find(&app, "Write the plan").alarm.time, parse_time("09:15"));

    // Its block can be clicked open like any card.
    click(&mut app, "Lunch");
    let _ = app.update(Message::Released);
    assert_eq!(app.editor.as_ref().unwrap().title, "Lunch");
}

#[test]
fn an_agenda_and_a_weekly_report_can_be_copied() {
    let (mut app, maya) = with_member("Maya");
    add_member(&mut app, "Ravi");
    let work = |app: &mut App, member, title: &str, status, due: &str| {
        let _ = app.update(Message::NewFor(Kind::Work, member));
        let _ = app.update(Message::Title(title.into()));
        let _ = app.update(Message::Date(d(due)));
        let _ = app.update(Message::Status(status));
        let _ = app.update(Message::Save);
        app.work.iter().find(|w| w.title == title).unwrap().id
    };
    let page = work(
        &mut app,
        maya,
        "Cart page",
        Status::InProgress,
        "2026-12-18",
    );
    work(&mut app, maya, "Search box", Status::Testing, "2026-12-23");
    let api = work(&mut app, maya, "Cart API", Status::InProgress, "2026-12-22");
    let _ = app.update(Message::EditWork(api));
    let _ = app.update(Message::Blocker("waiting for keys".into()));
    let _ = app.update(Message::Save);
    let _ = app.update(Message::SetStatus(page, Status::Done));
    assert_eq!(find_work(&app, "Cart page").finished, Some(app.today));
    // An old one, done before this week.
    let old = work(&mut app, maya, "Login", Status::InProgress, "2026-12-01");
    let mut login = find_work(&app, "Login");
    login.status = Status::Done;
    login.finished = Some(d("2026-12-02"));
    app.db.save_work(&login).unwrap();
    let _ = app.update(Message::NewFor(Kind::Action, maya));
    let _ = app.update(Message::Title("Read the docs".into()));
    let _ = app.update(Message::Date(d("2026-12-22")));
    let _ = app.update(Message::Save);
    app.db
        .save_note(&Note {
            id: 0,
            member: maya,
            date: d("2026-12-01"),
            text: "Slow reviews.".into(),
        })
        .unwrap();
    app.reload();

    let agenda = app.agenda(maya);
    for line in [
        "1:1 with Maya, Sun 20 Dec",
        "To follow up\n- Maya: Read the docs. Due Tue 22 Dec.",
        "- Cart API: Blocked since today, waiting for keys.",
        "- Search box: Testing. Due Wed 23 Dec.",
        "Done since the last 1:1 on Tue 1 Dec\n- Login\n- Cart page\n",
        "Notes from Tue 1 Dec\nSlow reviews.",
    ] {
        assert!(agenda.contains(line), "{line:?} in\n{agenda}");
    }
    let report = app.report();
    for line in [
        "Team report, Mon 14 Dec to Sun 20 Dec",
        "## Maya\nDone\n- Cart page\n\nBlocked\n- Cart API",
        "In progress\n- Search box",
    ] {
        assert!(report.contains(line), "{line:?} in\n{report}");
    }
    assert!(
        !report.contains("Login") && !report.contains("Ravi"),
        "{report}"
    );

    // Undone, it is no longer finished.
    let _ = app.update(Message::SetStatus(old, Status::InProgress));
    assert_eq!(find_work(&app, "Login").finished, None);

    click(&mut app, "Weekly report");
    assert!(
        app.sheet
            .as_ref()
            .unwrap()
            .text
            .text()
            .starts_with("Team report")
    );
    click(&mut app, "Copy");
    ui(&mut app, |ui| assert!(ui.find("Copied").is_ok()));
    let _ = app.update(Message::Escape);
    assert!(app.sheet.is_none());
    app.member = Some(maya);
    click(&mut app, "1:1 agenda");
    assert_eq!(app.sheet.as_ref().unwrap().title, "1:1 agenda for Maya");
}

fn find_work(app: &App, title: &str) -> Work {
    app.work.iter().find(|w| w.title == title).unwrap().clone()
}

#[test]
fn notes_can_be_formatted() {
    use text_editor::{Action, Content, Edit, Motion};
    let typed = |content: &mut Content, text: &str| {
        let paste = Edit::Paste(std::sync::Arc::new(text.to_owned()));
        content.perform(Action::Edit(paste));
    };
    let mut content = Content::new();
    Format::Bold.apply(&mut content);
    typed(&mut content, "Ready");
    content.perform(Action::Move(Motion::DocumentEnd));
    typed(&mut content, " for review\nslow builds");
    Format::List.apply(&mut content);
    typed(&mut content, "\nTopics");
    Format::Heading.apply(&mut content);
    content.perform(Action::Move(Motion::DocumentStart));
    content.perform(Action::Select(Motion::End));
    Format::Italic.apply(&mut content);
    assert_eq!(
        content.text(),
        "***Ready** for review*\n- slow builds\n## Topics"
    );

    let (mut app, member) = with_member("Maya");
    let _ = app.update(Message::NewFor(Kind::Note, member));
    let _ = app.update(Message::NoteText(Action::Edit(Edit::Paste(
        std::sync::Arc::new("**Ready** to lead".into()),
    ))));
    click(&mut app, "Bold");
    let _ = app.update(Message::Save);
    assert_eq!(app.notes[0].text, "**Ready** to lead****");
    // A paragraph, not a list or heading, so it reads as formatted text.
    let items = &app.note_text[&app.notes[0].id];
    assert!(matches!(
        items[..],
        [iced::widget::markdown::Item::Paragraph(_)]
    ));
}

#[test]
fn repeating_events_remind_for_each_day_even_across_midnight() {
    let mut app = empty();
    let _ = app.update(Message::New(Kind::Event, app.today));
    let _ = app.update(Message::Title("Deploy".into()));
    let _ = app.update(Message::Start("00:10".into()));
    let _ = app.update(Message::Repeat(Repeat::Daily));
    let _ = app.update(Message::Save);
    let body = |now: &str| {
        let now = format!("2026-12-{now}:00").parse().unwrap();
        let due = crate::reminders::due(&app.db, now).unwrap();
        due.into_iter().map(|r| r.body).collect::<Vec<_>>()
    };
    assert_eq!(
        body("22T23:40"),
        ["Starts at 00:10 on Wed 23 Dec, in 30 minutes"]
    );
    assert_eq!(body("23T00:10"), ["Starts at 00:10, now"]);
    assert!(body("23T12:00").is_empty());
}

#[test]
fn review_requests_are_announced_once_until_asked_again() {
    use crate::reminders::{Reminder, announce};
    let (mut app, member) = with_member("Leo");
    let fetched = |numbers: &[(i32, bool)]| Fetched {
        tickets: Default::default(),
        waiting: Vec::new(),
        others: None,
        accounts: [(member, Ok("leo".into()))].into(),
        reviews: numbers
            .iter()
            .map(|&(n, draft)| crate::gitlab::Review {
                member,
                title: format!("Change {n}"),
                reference: format!("web/app!{n}"),
                url: format!("https://x/{n}"),
                draft,
                opened: chrono::Local::now(),
                since: d("2026-12-20"),
                verdict: None,
                pipeline_failed: false,
                unresolved: 0,
            })
            .collect(),
    };
    let mut told = |now: &Fetched| {
        let shown = std::cell::RefCell::new(Vec::new());
        announce(&mut app.db, "https://x", now, |r: &Reminder| {
            shown.borrow_mut().push(r.clone());
            Ok(())
        })
        .unwrap();
        shown.into_inner()
    };
    assert!(
        told(&fetched(&[(1, false), (2, false)])).is_empty(),
        "already waiting"
    );
    let new = told(&fetched(&[(1, false), (2, false), (3, false), (4, true)]));
    assert_eq!(new.len(), 1, "not the draft");
    assert_eq!(new[0].title, "Leo requests your review");
    assert_eq!(new[0].body, "Change 3\nweb/app!3");
    let ready = fetched(&[(1, false), (2, false), (3, false), (4, false)]);
    assert_eq!(told(&ready).len(), 1, "the draft is ready");
    assert!(told(&ready).is_empty());

    // An account GitLab could not find this time changes nothing.
    let unknown = Fetched {
        tickets: Default::default(),
        waiting: Vec::new(),
        others: None,
        accounts: [(member, Err("hidden".into()))].into(),
        reviews: Vec::new(),
    };
    assert!(told(&unknown).is_empty());
    assert!(told(&ready).is_empty());

    // Reviewed, then requested again.
    told(&fetched(&[(2, false), (3, false), (4, false)]));
    assert_eq!(told(&ready).len(), 1);

    let more = fetched(&[(1, false), (2, false), (3, false), (4, false), (5, false)]);
    let failed = announce(
        &mut app.db,
        "https://x",
        &more,
        |_| Err("no desktop".into()),
    );
    assert!(failed.is_err());
    let retried = app.db.new_reviews("https://x", &more).unwrap();
    assert_eq!(retried.len(), 1);

    assert!(app.db.claim_review_check(1000, 290).unwrap());
    assert!(!app.db.claim_review_check(1060, 290).unwrap());
    assert!(app.db.claim_review_check(1300, 290).unwrap());
}

#[test]
fn closing_settings_goes_back_to_where_you_were() {
    let mut app = empty();
    let _ = app.update(Message::OpenDay(d("2026-12-25")));
    for close in ["×", "Esc"] {
        click(&mut app, "Settings");
        // Choosing it again must not make it its own way back.
        let _ = app.update(Message::Show(Mode::Settings));
        if close == "×" {
            click(&mut app, close);
        } else {
            // A dialog on top closes first.
            let _ = app.update(Message::New(Kind::Task, app.today));
            let _ = app.update(Message::Escape);
            assert_eq!(app.mode, Mode::Settings);
            let _ = app.update(Message::Escape);
        }
        assert_eq!((app.mode, app.focus), (Mode::Day, d("2026-12-25")));
    }
}

#[test]
fn settings_are_remembered() {
    let mut app = empty();
    click(&mut app, "Settings");
    assert_eq!(app.mode, Mode::Settings);
    click(&mut app, "Daylight");
    assert_eq!(
        (app.look, app.db.look().unwrap()),
        (Look::Daylight, Look::Daylight)
    );

    click(&mut app, "Review requests");
    assert!(app.notify.wants_deadlines() && !app.notify.wants_reviews());
    // The main switch hides the others and keeps their state.
    ui(&mut app, |ui| {
        ui.click(crate::settings::ABOUT_NOTIFICATIONS).unwrap();
    });
    assert!(!app.notify.wants_deadlines());
    ui(&mut app, |ui| assert!(ui.find("Review requests").is_err()));

    let reopened = App::new(std::mem::replace(&mut app.db, Db::memory()), app.today);
    assert_eq!((reopened.look, reopened.notify), (app.look, app.notify));
    assert!(reopened.notify.deadlines && !reopened.notify.reviews);
}

#[test]
fn review_requests_missed_while_off_do_not_pile_up() {
    let (mut app, member) = with_member("Leo");
    let fetched = |count: i32| Fetched {
        tickets: Default::default(),
        waiting: Vec::new(),
        others: None,
        accounts: [(member, Ok("leo".into()))].into(),
        reviews: (0..count)
            .map(|n| crate::gitlab::Review {
                member,
                title: format!("Change {n}"),
                reference: format!("web/app!{n}"),
                url: format!("https://x/{n}"),
                draft: false,
                opened: chrono::Local::now(),
                since: d("2026-12-20"),
                verdict: None,
                pipeline_failed: false,
                unresolved: 0,
            })
            .collect(),
    };
    let new = |app: &mut App, count| {
        app.db
            .new_reviews("https://x", &fetched(count))
            .unwrap()
            .len()
    };
    assert_eq!((new(&mut app, 1), new(&mut app, 2)), (0, 1));
    assert!(app.db.claim_review_check(1000, 290).unwrap());
    let on = app.notify;
    let _ = app.update(Message::Notify(Notify { on: false, ..on }));
    let _ = app.update(Message::Notify(on));
    assert!(
        app.db.claim_review_check(1001, 290).unwrap(),
        "checked right away"
    );
    assert_eq!(new(&mut app, 5), 0);
    assert_eq!(new(&mut app, 6), 1);
    // Switching something else leaves what is known alone.
    let _ = app.update(Message::Notify(Notify {
        deadlines: false,
        ..on
    }));
    assert_eq!(new(&mut app, 7), 1);
}

#[test]
fn text_size_is_saved() {
    let mut app = App::new(Db::memory(), d("2026-12-21"));
    assert_eq!(app.zoom, 100);
    let _ = app.update(Message::Zoom(125));
    assert_eq!((app.zoom, app.db.zoom().unwrap()), (125, 125));
    // A size Settings no longer offers falls back to normal.
    app.db.save_zoom(333).unwrap();
    assert_eq!(app.db.zoom().unwrap(), 100);
}

#[test]
fn asking_for_a_new_task_keeps_one_being_written() {
    let mut app = empty();
    let _ = app.update(Message::Asked(Request::Show));
    assert!(app.editor.is_none());
    let _ = app.update(Message::Asked(Request::NewTask));
    assert_eq!(app.editor.as_ref().unwrap().date, app.today);
    let _ = app.update(Message::Title("Half written".into()));
    let _ = app.update(Message::Asked(Request::NewTask));
    assert_eq!(app.editor.as_ref().unwrap().title, "Half written");

    let (first, second) = (window::Id::unique(), window::Id::unique());
    let _ = app.update(Message::WindowOpened(first));
    let _ = app.update(Message::WindowOpened(second));
    assert_eq!(app.window, Some(second));
}

#[test]
fn projects_filter_and_delete() {
    let mut app = empty();
    let _ = app.update(Message::NewProjectInput("  Work ".into()));
    let _ = app.update(Message::AddProject);
    let work = app.projects[0].id;
    add(&mut app, "Report", "2026-12-20", |t| t.project = Some(work));
    add(&mut app, "Laundry", "2026-12-20", |_| ());

    click(&mut app, "Work");
    assert_eq!(app.tasks_on(app.today).count(), 1);
    click(&mut app, "Delete project");
    assert_eq!(app.projects.len(), 1, "needs confirmation");
    click(&mut app, "Delete project, keep its tasks");
    assert!(app.projects.is_empty());
    assert_eq!(app.tasks_on(app.today).count(), 2);
}

#[test]
fn event_times_are_checked() {
    let mut app = empty();
    let _ = app.update(Message::New(Kind::Event, app.today));
    let _ = app.update(Message::Title("Standup".into()));
    let _ = app.update(Message::Start("11".into()));
    let _ = app.update(Message::End("10".into()));
    let _ = app.update(Message::Save);
    assert!(app.editor.as_ref().unwrap().error.is_some());
    let _ = app.update(Message::End(String::new()));
    let _ = app.update(Message::Repeat(Repeat::WEEKDAYS));
    let _ = app.update(Message::Save);
    assert_eq!(
        app.events[0].time,
        Some((parse_time("11").unwrap(), parse_time("12").unwrap()))
    );
    assert_eq!(app.events_on(d("2026-12-21")).count(), 1);
    assert_eq!(app.events_on(d("2026-12-26")).count(), 0);
    assert!(event_time("23:30", "").unwrap().is_some());
}

#[test]
fn midnight_moves_today_without_losing_your_place() {
    let mut app = empty();
    app.set_today(d("2026-12-21"));
    assert_eq!(app.focus, d("2026-12-21"));
    app.focus = d("2027-03-01");
    app.set_today(d("2026-12-22"));
    assert_eq!(app.focus, d("2027-03-01"));
}

/// `DAYTODO_SHOTS=/some/dir cargo test shots` writes PNGs of each screen.
#[test]
fn a_feature_gathers_blockers_dates_and_merge_requests_per_developer() {
    let (mut app, maya) = with_member("Maya");
    add_member(&mut app, "Asha");
    app.mode = Mode::Month;
    click(&mut app, "Features");
    click(&mut app, "Add feature");
    let _ = app.update(Message::Title("Checkout".into()));
    let _ = app.update(Message::Date(d("2026-12-24")));
    let _ = app.update(Message::PickStage(2));
    let _ = app.update(Message::Date(d("2026-12-31")));
    let _ = app.update(Message::Save);
    let feature = app.features[0].clone();
    assert_eq!(
        feature.dates,
        [Some(d("2026-12-24")), None, Some(d("2026-12-31"))]
    );
    assert!(feature.notes.contains("## Dependencies"));

    // Only a ticket, typed as its address. Jira gives the rest.
    click(&mut app, "Maya");
    let _ = app.update(Message::Ticket("nonsense".into()));
    let _ = app.update(Message::Save);
    assert!(app.editor.as_ref().unwrap().error.is_some());
    let _ = app.update(Message::Ticket(
        "https://jira.example.com/browse/AB-1".into(),
    ));
    let _ = app.update(Message::Blocker("API access".into()));
    let _ = app.update(Message::Save);
    assert_eq!(
        (&*app.work[0].title, &*app.work[0].ticket),
        ("AB-1", "AB-1")
    );
    assert_eq!(app.work[0].feature, Some(feature.id));

    let mut answer = jira::Fetched::default();
    answer.tickets.insert(
        "AB-1".into(),
        Ok(jira::Ticket {
            title: "Payment form".into(),
            status: "Code Review".into(),
            progress: Status::InReview,
            links: Vec::new(),
        }),
    );
    let _ = app.update(Message::JiraFetched(app.jira.request, Ok(answer)));
    let work = app.work[0].clone();
    assert_eq!(
        (&*work.title, work.status),
        ("Payment form", Status::InReview)
    );

    let request = |number: i32, state: &str| gitlab::Linked {
        state: state.into(),
        pending: "Waiting for Asha".into(),
        review: Review {
            member: 0,
            title: format!("AB-1 Part {number}"),
            reference: format!("web/app!{number}"),
            url: format!("https://git/{number}"),
            draft: false,
            opened: chrono::Local::now(),
            since: app.today,
            verdict: None,
            pipeline_failed: false,
            unresolved: 0,
        },
    };
    let mut fetched = Fetched::default();
    let found = vec![request(2, "opened"), request(1, "merged")];
    fetched.tickets.insert("AB-1".into(), Ok(found));
    let _ = app.update(Message::Fetched(app.request, Ok(fetched)));
    ui(&mut app, |ui| {
        for label in [
            "Blockers",
            "API access",
            "Code Review in Jira",
            "1 open merge request",
            "Part 2",
            "Waiting for Asha",
            "web/app!1 merged",
            "Expected Sun 27 Dec",
            "0 of 1 done",
            "Thu 31 Dec",
        ] {
            assert!(ui.find(label).is_ok(), "{label}");
        }
        assert!(ui.find("Testing").is_err(), "the status is Jira's");
    });
    if let Some(dir) = std::env::var_os("DAYTODO_SHOTS") {
        let dir = std::path::PathBuf::from(dir);
        snap(&app, &dir.join("features"), SIZE);
        let _ = app.update(Message::EditFeature(feature.id));
        snap(&app, &dir.join("feature-dialog"), SIZE);
        let _ = app.update(Message::EditWork(work.id));
        snap(&app, &dir.join("feature-work"), Size::new(1000.0, 640.0));
        let _ = app.update(Message::CloseEditor);
        for (title, status) in [("Second", Status::Done), ("Third", Status::Done)] {
            app.db
                .save_work(&Work {
                    id: 0,
                    title: title.into(),
                    status,
                    ..app.work[0].clone()
                })
                .unwrap();
        }
        let before = app.work.clone();
        app.reload();
        snap(&app, &dir.join("feature-tasks"), Size::new(1320.0, 1700.0));
        for work in app.work.iter().filter(|w| !before.contains(w)) {
            app.db.delete_work(work.id).unwrap();
        }
        app.reload();
    }

    // Editing the feature keeps its work, and so does deleting it.
    let _ = app.update(Message::EditFeature(feature.id));
    let _ = app.update(Message::Title("New checkout".into()));
    let _ = app.update(Message::Save);
    assert_eq!(app.work[0].feature, Some(feature.id));
    click(&mut app, "Delete");
    click(&mut app, "Delete feature, keep its work");
    assert!(app.features.is_empty());
    assert_eq!((app.work[0].member, app.work[0].feature), (maya, None));
}

#[test]
fn a_feature_warns_about_dates_waits_and_can_be_delivered_and_archived() {
    let (mut app, maya) = with_member("Maya");
    add_member(&mut app, "Asha");
    let asha = app.members[1].id;
    app.mode = Mode::Features;
    let _ = app.update(Message::NewFeature);
    let _ = app.update(Message::Title("Checkout".into()));
    let _ = app.update(Message::Date(d("2026-12-24")));
    let _ = app.update(Message::PickStage(2));
    let _ = app.update(Message::Date(d("2026-12-31")));
    let _ = app.update(Message::Design("not a link".into()));
    let _ = app.update(Message::Save);
    assert!(app.editor.as_ref().unwrap().error.is_some());
    let _ = app.update(Message::Design("https://design.example.com/1".into()));
    let _ = app.update(Message::Save);
    let feature = app.features[0].id;

    let new_work = |app: &mut App, member, title: &str, begins, due| {
        let _ = app.update(Message::NewFor(Kind::Work, member));
        let _ = app.update(Message::Title(title.into()));
        let _ = app.update(Message::Date(d(due)));
        let _ = app.update(Message::PickLast(true));
        let _ = app.update(Message::Date(d(begins)));
    };
    new_work(&mut app, maya, "Payment API", "2026-12-15", "2026-12-28");
    let _ = app.update(Message::Save);
    let api = find_work(&app, "Payment API");
    assert_eq!(api.begins, Some(d("2026-12-15")));

    // It cannot begin after it is due.
    new_work(&mut app, asha, "Payment form", "2026-12-30", "2026-12-23");
    let _ = app.update(Message::AddWait(Wait::Work(api.id)));
    let _ = app.update(Message::Save);
    assert!(app.editor.as_ref().unwrap().error.is_some());
    let _ = app.update(Message::Date(d("2026-12-21")));
    let _ = app.update(Message::Save);
    let form = find_work(&app, "Payment form");
    assert!(app.is_blocked(&form) && !app.is_blocked(&api));
    // Asking for the opposite as well would block both for good.
    assert!(app.leads_to(Wait::Work(form.id), api.id));
    assert!(app.leads_to(Wait::Feature(feature), api.id));
    assert!(!app.leads_to(Wait::Work(api.id), form.id));

    app.db
        .save_leave(&Leave {
            id: 0,
            member: asha,
            first: d("2026-12-22"),
            last: d("2026-12-22"),
            part: DayPart::Full,
            note: String::new(),
        })
        .unwrap();
    app.reload();
    let warnings = app.warnings(&app.features[0]);
    assert_eq!(
        warnings,
        [
            "Maya: Payment API is due Mon 28 Dec, after Dev on Thu 24 Dec",
            "Asha is away Tue 22 Dec, before Dev on Thu 24 Dec",
            "Asha: Payment form is due Wed 23 Dec, before Payment API that it waits for, \
             due Mon 28 Dec",
        ]
    );

    // The first promise stays after the date moves.
    let _ = app.update(Message::EditFeature(feature));
    let _ = app.update(Message::Date(d("2026-12-29")));
    let _ = app.update(Message::Save);
    assert_eq!(app.features[0].first[0], Some(d("2026-12-24")));
    ui(&mut app, |ui| {
        for label in [
            "Design",
            "Dates at risk",
            "5 days later than Thu 24 Dec",
            "Waits for Maya: Payment API",
            "Timeline",
            "On track",
        ] {
            assert!(ui.find(label).is_ok(), "{label}");
        }
    });
    if let Some(dir) = std::env::var_os("DAYTODO_SHOTS") {
        let dir = std::path::PathBuf::from(dir);
        snap(&app, &dir.join("feature-page"), Size::new(1320.0, 1500.0));
        snap(&app, &dir.join("feature-small"), Size::new(1000.0, 900.0));
        let _ = app.update(Message::EditWork(form.id));
        snap(&app, &dir.join("work-dialog"), Size::new(1000.0, 640.0));
        let _ = app.update(Message::EditFeature(feature));
        snap(&app, &dir.join("feature-edit"), Size::new(1000.0, 640.0));
        let _ = app.update(Message::CloseEditor);
    }

    click(&mut app, "Copy status");
    let report = app.sheet.as_ref().unwrap().text.text();
    for line in [
        "0 of 2 pieces of work done",
        "- Dev: expected Tue 29 Dec, 5 days later than first agreed (Thu 24 Dec)",
        "- Asha: Payment form. Blocked: Waits for Maya: Payment API",
        "- Maya: Payment API. Not started. Due Mon 28 Dec",
    ] {
        assert!(report.contains(line), "{line}\n{report}");
    }
    let _ = app.update(Message::CloseSheet);

    // Finishing what it waits for frees it.
    let _ = app.update(Message::SetStatus(api.id, Status::Done));
    assert!(!app.is_blocked(&find_work(&app, "Payment form")));

    // The timeline leaves out what is done until asked.
    click(&mut app, "Show 1 done");
    let _ = app.update(Message::EditWork(api.id));
    let _ = app.update(Message::Title(
        "Payment API with refunds, partial payments and several currencies per order".into(),
    ));
    let _ = app.update(Message::Save);
    if let Some(dir) = std::env::var_os("DAYTODO_SHOTS") {
        let dir = std::path::PathBuf::from(dir);
        snap(&app, &dir.join("timeline"), Size::new(1320.0, 1100.0));
        snap(&app, &dir.join("timeline-small"), Size::new(1000.0, 1100.0));
    }
    click(&mut app, "Hide done");
    assert!(!app.timeline_done);

    let _ = app.update(Message::Deliver(feature, 0));
    assert_eq!(app.features[0].delivered[0], Some(app.today));
    assert_eq!(app.features[0].next(), Some((2, d("2026-12-31"))));
    let _ = app.update(Message::Deliver(feature, 0));
    assert_eq!(app.features[0].delivered[0], None);

    // Archived features leave the list, but search still finds them.
    click(&mut app, "Archive");
    click(&mut app, "Show 1 archived");
    let _ = app.update(Message::Show(Mode::Month));
    let _ = app.update(Message::OpenSearch);
    let _ = app.update(Message::Search("checkout".into()));
    let _ = app.update(Message::OpenPicked);
    assert_eq!((app.mode, app.feature), (Mode::Features, Some(feature)));
    click(&mut app, "Restore");
    assert!(!app.features[0].archived);
}

#[test]
fn an_epic_adds_its_tickets_once() {
    let (mut app, maya) = with_member("Maya");
    let _ = app.update(Message::NewFeature);
    let _ = app.update(Message::Title("Checkout".into()));
    let _ = app.update(Message::Ticket("ab-9".into()));
    let _ = app.update(Message::Save);
    let feature = app.features[0].clone();
    assert_eq!(feature.epic, "AB-9");
    let child = |key: &str, member, assignee: &str, progress| jira::Child {
        key: key.into(),
        title: format!("Part {key}"),
        progress,
        member,
        assignee: assignee.into(),
        due: None,
        finished: (progress == Status::Done).then(|| d("2026-12-01")),
    };
    let found = vec![
        child("AB-1", Some(maya), "Maya Lee", Status::InProgress),
        child("AB-2", Some(maya), "Maya Lee", Status::Done),
        child("AB-3", None, "Ravi", Status::NotStarted),
        child("AB-4", None, "", Status::NotStarted),
    ];
    let _ = app.update(Message::EpicFetched(feature.id, Ok(found.clone())));
    assert_eq!(app.work.len(), 2);
    let done = find_work(&app, "Part AB-2");
    assert_eq!(done.finished, Some(d("2026-12-01")), "not this week");
    assert_eq!(find_work(&app, "Part AB-1").begins, Some(app.today));
    let words = &app.imported.as_ref().unwrap().1;
    assert!(words.contains("AB-3 (Ravi), AB-4 (nobody)"), "{words}");

    // Work that was already there keeps its changes.
    let _ = app.update(Message::EditWork(done.id));
    let _ = app.update(Message::Title("Renamed".into()));
    let _ = app.update(Message::Save);
    let _ = app.update(Message::EpicFetched(feature.id, Ok(found)));
    assert_eq!(app.work.len(), 2);
    assert_eq!(find_work(&app, "Renamed").feature, Some(feature.id));
}

/// Saves a picture of the current screen.
fn snap(app: &App, path: &std::path::Path, size: Size) {
    let settings = Settings {
        default_font: style::FONT,
        fonts: vec![style::REGULAR_FILE.into(), style::BOLD_FILE.into()],
        ..Settings::default()
    };
    let mut ui: Simulator<'_, Message> = Simulator::with_size(settings, size, app.view());
    let image = ui.snapshot(&style::theme(app.look)).unwrap();
    assert!(image.matches_image(path).unwrap());
}

#[test]
fn shots() {
    let Some(dir) = std::env::var_os("DAYTODO_SHOTS").map(std::path::PathBuf::from) else {
        return;
    };
    let mut app = empty();
    for name in ["Work", "Home", "Reading"] {
        app.db.add_project(name).unwrap();
    }
    let events = [
        ("Office", "2026-12-14", None, Repeat::WEEKDAYS),
        (
            "Morning Standup",
            "2026-12-14",
            Some(("11", "12")),
            Repeat::WEEKDAYS,
        ),
        (
            "Dinner with Asha",
            "2026-12-20",
            Some(("19:30", "21")),
            Repeat::Never,
        ),
    ];
    for (title, date, time, repeat) in events {
        app.db
            .save_event(&Event {
                remind: None,
                id: 0,
                title: title.into(),
                date: d(date),
                time: time.map(|(a, b)| (parse_time(a).unwrap(), parse_time(b).unwrap())),
                repeat,
            })
            .unwrap();
    }
    add(&mut app, "Write the weekly report", "2026-12-18", |t| {
        t.repeat = Repeat::Weekly(DaySet::only(Weekday::Fri));
        t.project = Some(1);
    });
    add(
        &mut app,
        "Review the release checklist",
        "2026-12-16",
        |t| {
            t.done = true;
            t.project = Some(1);
        },
    );
    add(&mut app, "Renew passport", "2026-12-20", |t| {
        t.priority = Priority::High;
        t.project = Some(2);
    });
    add(&mut app, "Finish chapter 4", "2026-12-20", |t| {
        t.project = Some(3);
        t.priority = Priority::Low;
    });
    add(&mut app, "Pay rent", "2026-12-31", |t| {
        t.repeat = Repeat::Monthly;
        t.priority = Priority::Medium;
    });
    for i in 1..=7 {
        add(&mut app, &format!("Packing item {i}"), "2026-12-23", |_| ());
    }

    let shot_at = |app: &App, name: &str, size: Size| snap(app, &dir.join(name), size);
    let shot = |app: &App, name: &str| shot_at(app, name, SIZE);
    shot(&app, "month");
    app.mode = Mode::Week;
    shot(&app, "week");
    for (title, from, to) in [
        ("Early run", "01:00", "01:20"),
        ("Call home", "02:00", "04:00"),
        ("Plan the trip", "03:00", "05:00"),
        ("Breakfast", "06:00", "07:00"),
    ] {
        app.db
            .save_event(&Event {
                remind: None,
                id: 0,
                title: title.into(),
                date: app.today,
                time: Some((parse_time(from).unwrap(), parse_time(to).unwrap())),
                repeat: Repeat::Never,
            })
            .unwrap();
    }
    app.db
        .save_event(&Event {
            remind: None,
            id: 0,
            title: "Holiday".into(),
            date: app.today,
            time: None,
            repeat: Repeat::Never,
        })
        .unwrap();
    app.reload();
    app.now = parse_time("5:30").unwrap();
    app.mode = Mode::Day;
    shot(&app, "day");
    app.mode = Mode::Week;
    drag(&mut app, "Renew passport", Point::new(760.0, 520.0));
    shot(&app, "drag");
    let _ = app.update(Message::Escape);
    let mut passport = find(&app, "Renew passport");
    passport.notes = "Bring **two photos** and the *old passport*\n- Form\n- Fee".into();
    app.db.save_task(&passport).unwrap();
    app.reload();
    shot(&app, "week-notes");
    let id = passport.id;
    let _ = app.update(Message::Press(id));
    let _ = app.update(Message::Released);
    shot(&app, "task");
    let _ = app.update(Message::Delete);
    shot(&app, "undo");
    let _ = app.update(Message::New(Kind::Task, app.today));
    let _ = app.update(Message::Title("Send the report".into()));
    let _ = app.update(Message::Start("17:00".into()));
    let _ = app.update(Message::Repeat(Repeat::WEEKDAYS));
    shot(&app, "remind");
    let _ = app.update(Message::New(Kind::Task, app.today));
    let _ = app.update(Message::Title("Send report tomorrow 5pm".into()));
    for step in ["Collect the numbers", "Write the summary"] {
        let _ = app.update(Message::NewStep(step.into()));
        let _ = app.update(Message::AddStep);
    }
    let _ = app.update(Message::ToggleStep(0));
    shot(&app, "quick");
    shot_at(&app, "quick-small", Size::new(1000.0, 640.0));
    let _ = app.update(Message::CloseEditor);
    let _ = app.update(Message::OpenSearch);
    let _ = app.update(Message::Search("re".into()));
    let _ = app.update(Message::Key(
        Key::Named(Named::ArrowDown),
        Default::default(),
    ));
    shot(&app, "search");
    let _ = app.update(Message::CloseSearch);
    let _ = app.update(Message::Report);
    shot(&app, "report");
    let _ = app.update(Message::CloseSheet);
    let _ = app.update(Message::CloseSearch);
    let _ = app.update(Message::New(Kind::Event, app.today));
    let _ = app.update(Message::Save);
    shot(&app, "event");
    let _ = app.update(Message::Title("Standup".into()));
    let _ = app.update(Message::Repeat(Repeat::WEEKDAYS));
    let _ = app.update(Message::RepeatDay(Weekday::Tue));
    shot(&app, "repeat");

    let _ = app.update(Message::CloseEditor);
    app.mode = Mode::Team;
    shot(&app, "team-empty");
    for name in ["Maya", "Asha", "Dev"] {
        app.db
            .save_member(&Member {
                id: 0,
                name: name.into(),
                contact: format!("{}@example.com", name.to_lowercase()),
                timesheet: "https://sheets.example.com".into(),
            })
            .unwrap();
    }
    let work = [
        (
            1,
            "Login page validation",
            Status::InProgress,
            "2026-12-18",
            "2026-12-16",
            Some("waiting for API access from Ops"),
        ),
        (
            1,
            "Write tests for the cart",
            Status::NotStarted,
            "2026-12-28",
            "2026-12-28",
            None,
        ),
        (
            1,
            "Fix header on mobile",
            Status::Done,
            "2026-12-11",
            "2026-12-11",
            None,
        ),
        (
            2,
            "Order history page",
            Status::InReview,
            "2026-12-21",
            "2026-12-21",
            None,
        ),
    ];
    for (member, title, status, due, first_due, blocker) in work {
        app.db
            .save_work(&Work {
                id: 0,
                member,
                title: title.into(),
                status,
                due: d(due),
                first_due: d(first_due),
                blocker: blocker.map(|b: &str| (b.into(), d("2026-12-17"))),
                alarm: Alarm::default(),
                finished: None,
                feature: None,
                ticket: String::new(),
                begins: None,
                waits: Vec::new(),
            })
            .unwrap();
    }
    for (title, mine, due) in [
        ("Share the testing guide", true, "2026-12-19"),
        ("Read the React docs on effects", false, "2026-12-23"),
    ] {
        app.db
            .save_action(&Action {
                id: 0,
                member: 1,
                title: title.into(),
                mine,
                due: d(due),
                done: false,
                alarm: Alarm::default(),
                finished: None,
            })
            .unwrap();
    }
    for (day, text) in [
        ("2026-12-07", "Settling in well. Reviews feel slow."),
        (
            "2026-12-14",
            "Wants to try more backend work.\nAgreed to pair on the cart API.",
        ),
    ] {
        app.db
            .save_note(&Note {
                id: 0,
                member: 1,
                date: d(day),
                text: text.into(),
            })
            .unwrap();
    }
    for (member, first, last, part, note) in [
        (1, "2026-12-28", "2027-01-02", DayPart::Full, "Family trip"),
        (1, "2026-12-03", "2026-12-03", DayPart::Afternoon, ""),
        (2, "2026-12-18", "2026-12-18", DayPart::Morning, "Dentist"),
    ] {
        app.db
            .save_leave(&Leave {
                id: 0,
                member,
                first: d(first),
                last: d(last),
                part,
                note: note.into(),
            })
            .unwrap();
    }
    app.member = Some(1);
    app.reload();
    let (url, _) = crate::gitlab::tests::server(crate::gitlab::tests::sample);
    app.gitlab = Some(Config {
        url,
        token: "secret".into(),
        newest_first: true,
    });
    app.fetched = gitlab::fetch(app.gitlab.as_ref().unwrap(), &app.members, Scope::Mine).unwrap();
    app.fetched_at = parse_time("17:40");
    for (title, days, number) in [
        ("AB-101: Search: add filters to the results page", 80, 201),
        (
            "Checkout | Create a container for the order summary",
            67,
            214,
        ),
        (
            "AB-118: Disable fields and hide the footer for closed orders",
            24,
            263,
        ),
        (
            "AB-142: Cleanup: Remove unused files in the cart module",
            2,
            318,
        ),
        (
            "AB-137: Add a quantity field for individual products",
            5,
            305,
        ),
    ] {
        let mut review = app.fetched.reviews[0].clone();
        review.member = 1;
        review.title = title.into();
        review.reference = format!("web/app!{number}");
        review.opened += chrono::TimeDelta::days(12 - days);
        review.since = review.opened.date_naive();
        app.fetched.reviews.push(review);
    }
    let (url, _) = crate::gitlab::tests::server(crate::jira::tests::sample);
    app.jira.config = Some(jira::Config {
        url,
        token: "secret".into(),
    });
    app.jira.fetched = jira::fetch(app.jira.config.as_ref().unwrap(), &app.members).unwrap();
    app.jira.at = parse_time("17:40");
    shot(&app, "team");
    app.folded = vec!["To review".into(), "Sprint".into()];
    shot(&app, "team-folded");
    app.folded.clear();
    shot_at(&app, "team-wide", Size::new(1860.0, 1000.0));
    shot_at(&app, "team-small", Size::new(1000.0, 640.0));
    let mine = app.fetched.clone();
    app.everyones = true;
    app.fetched.others = gitlab::fetch(app.gitlab.as_ref().unwrap(), &app.members, Scope::All)
        .unwrap()
        .others;
    shot_at(&app, "team-all", Size::new(1320.0, 1300.0));
    app.everyones = false;
    app.fetched = mine;
    for look in Look::ALL {
        app.look = look;
        for (name, mode) in [
            ("month", Mode::Month),
            ("week", Mode::Week),
            ("team", Mode::Team),
            ("settings", Mode::Settings),
        ] {
            app.mode = mode;
            shot(&app, &format!("{}-{name}", look.name().to_lowercase()));
        }
    }
    app.look = Look::default();
    app.mode = Mode::Day;
    shot(&app, "day-actions");
    app.mode = Mode::Team;
    app.member = Some(3);
    shot(&app, "team-unknown");
    app.gitlab = None;
    let _ = app.update(Message::GitlabSettings);
    shot(&app, "connect");
    let _ = app.update(Message::NewMember);
    shot(&app, "member");
    let _ = app.update(Message::EditWork(
        app.work.iter().find(|w| w.blocker.is_some()).unwrap().id,
    ));
    shot(&app, "work");
    let _ = app.update(Message::EditNote(app.notes[0].id));
    shot(&app, "note");
    let _ = app.update(Message::EditLeave(1));
    shot(&app, "leave");
    app.editor = None;
    app.member = Some(1);
    shot_at(&app, "team-leave", Size::new(SIZE.width, 1700.0));
    let _ = app.update(Message::TeamLeave);
    shot(&app, "leave-list");
    app.sheet = None;

    // Frames for a short video of the newest features.
    if std::env::var_os("DAYTODO_TOUR").is_none() {
        return;
    }
    let _ = app.update(Message::CloseEditor);
    let tour = |app: &App, name: &str| shot_at(app, &format!("tour-{name}"), SIZE);
    app.mode = Mode::Team;
    app.member = Some(1);
    let mut done = app
        .work
        .iter()
        .find(|w| w.member == 1 && w.blocker.is_none())
        .unwrap()
        .clone();
    done.status = Status::Done;
    done.finished = Some(d("2026-12-17"));
    app.db.save_work(&done).unwrap();
    app.reload();
    tour(&app, "01-team");
    let _ = app.update(Message::Agenda(1));
    tour(&app, "02-agenda");
    let _ = app.update(Message::Report);
    tour(&app, "03-report");
    let _ = app.update(Message::CloseSheet);
    let _ = app.update(Message::NewFor(Kind::Note, 1));
    let paste = text_editor::Edit::Paste(std::sync::Arc::new(
        "## Career\n- Wants more **backend** work\n- Pair on the *cart API* next week".into(),
    ));
    let _ = app.update(Message::NoteText(text_editor::Action::Edit(paste)));
    tour(&app, "04-note");
    let _ = app.update(Message::Save);
    shot_at(&app, "tour-05-notes", Size::new(SIZE.width, 1500.0));
    app.mode = Mode::Day;
    let task = app
        .tasks
        .iter()
        .find(|t| t.date == app.today && !t.done)
        .unwrap()
        .id;
    let _ = app.update(Message::Press(task));
    let _ = app.update(Message::PointerMoved(Point::ORIGIN));
    let over = Point::new(1500.0, 120.0 + 9.0 * HOUR);
    let _ = app.update(Message::PointerMoved(over));
    let _ = app.update(Message::DragAt(app.today, 9.0 * HOUR + 10.0));
    tour(&app, "06-drag");
    let _ = app.update(Message::Released);
    tour(&app, "07-planned");
    let _ = app.update(Message::OpenSearch);
    let _ = app.update(Message::Search("cart".into()));
    let _ = app.update(Message::Key(
        Key::Named(Named::ArrowDown),
        Default::default(),
    ));
    tour(&app, "08-search");
    let _ = app.update(Message::CloseSearch);
    let _ = app.update(Message::New(Kind::Task, app.today));
    let _ = app.update(Message::Title("Send report tomorrow 5pm".into()));
    tour(&app, "09-quick");
}

#[test]
fn renders_with_nothing_in_it() {
    let app = empty();
    let mut ui = simulator(app.view());
    assert!(ui.find("December 2026").is_ok());
}
