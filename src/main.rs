// No console window behind the app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod autostart;
mod db;
mod features;
mod gitlab;
mod jira;
mod link;
mod model;
mod paths;
mod quick;
mod reminders;
mod report;
mod search;
mod settings;
mod style;
mod team;
#[cfg(target_os = "linux")]
mod tray;
mod view;

use link::Request;
use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(path) = db::default_path() else {
        eprintln!("daytodo: no folder was found to save tasks in; is HOME set?");
        return ExitCode::FAILURE;
    };
    let argument = std::env::args().nth(1);
    // What the background timer runs.
    if argument.as_deref() == Some("--remind") {
        return finish(reminders::check(&path, gitlab::default_path().as_deref()));
    }
    #[cfg(target_os = "linux")]
    if argument.as_deref() == Some("--tray") {
        return finish(tray::run(&path));
    }
    let request = match argument.as_deref() {
        Some("--new-task") => Request::NewTask,
        // Waits with the notification and goes on as the window if clicked.
        #[cfg(target_os = "linux")]
        Some(reminders::interactive::ARGUMENT) => {
            let packed = std::env::args().nth(2).unwrap_or_default();
            match reminders::interactive::run(&path, &packed) {
                Ok(Some(request)) => request,
                answer => return finish(answer.map(drop)),
            }
        }
        _ => Request::Show,
    };
    let socket = link::path(&path);
    if link::send(&socket, request) {
        return ExitCode::SUCCESS;
    }
    // Report storage problems here, before a window exists.
    if let Err(error) = db::Db::open(&path) {
        eprintln!("daytodo: could not open the task database: {error}");
        return ExitCode::FAILURE;
    }

    let boot = move || {
        let db = db::Db::open(&path).expect("the database opened a moment ago");
        let mut app = app::App::new(db, chrono::Local::now().date_naive());
        app.reminders = Some(path.clone());
        app.socket = Some(socket.clone());
        let (app, connect) = app.connect(gitlab::default_path());
        let (mut app, sprints) = app.connect_jira(jira::default_path());
        let open = app.update(app::Message::Asked(request));
        (app, iced::Task::batch([open, connect, sprints]))
    };
    // A daemon may swap its window for a new one; it ends when that is closed.
    let result = iced::daemon(boot, app::App::update, view)
        .title(|_: &app::App, _| "Daytodo".to_owned())
        .theme(|app: &app::App, _| style::theme(app.look))
        .scale_factor(|app: &app::App, _| f32::from(app.zoom) / 100.0)
        .subscription(app::App::subscription)
        .font(style::REGULAR_FILE)
        .font(style::BOLD_FILE)
        .default_font(style::FONT)
        .antialiasing(true)
        .run();
    finish(result.map_err(|e| e.to_string()))
}

fn view(app: &app::App, _: iced::window::Id) -> iced::Element<'_, app::Message> {
    app.view()
}

fn finish(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("daytodo: {error}");
            ExitCode::FAILURE
        }
    }
}
