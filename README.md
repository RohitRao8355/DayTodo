# Daytodo

A day planner for the desktop, written in Rust with [Iced](https://iced.rs).
Month, week and day views, tasks with projects, priorities and repeats, and calendar
events. Everything is stored locally in SQLite.

**Watch the one-minute tour** (with sound): what the Team page, 1:1 agenda,
weekly report, hour planning, search and typed dates do.

[![Play the Daytodo tour video](docs/demo.png)](docs/daytodo-demo.mp4)

## Install

| System | Download |
|---|---|
| Ubuntu 22.04 or newer (Intel/AMD) | [daytodo-ubuntu-amd64.deb](https://github.com/RohitRao8355/dayboard/releases/latest/download/daytodo-ubuntu-amd64.deb) |
| macOS 11 or newer (Apple silicon and Intel) | [Daytodo-mac.dmg](https://github.com/RohitRao8355/dayboard/releases/latest/download/Daytodo-mac.dmg) |
| Windows 10 or 11 (Intel/AMD) | [Daytodo-windows.exe](https://github.com/RohitRao8355/dayboard/releases/latest/download/Daytodo-windows.exe) |

These links always give the newest version. The [release page](https://github.com/RohitRao8355/dayboard/releases/latest) says what it is
and has checksums.

**Ubuntu:** in the folder you downloaded it to, run

    sudo apt install ./daytodo-ubuntu-amd64.deb

Then open Daytodo from Activities. Log out and back in once to
start the top bar icon and the reminders that work while the window is closed.

**Mac:** open `Daytodo-mac.dmg` and drag Daytodo to
Applications. The app is not signed with an Apple developer certificate, so the
first time macOS will refuse to open it. Go to System Settings > Privacy & Security,
find the message about Daytodo, and click Open Anyway.

**Windows:** open `Daytodo-windows.exe`; there is nothing to install. It is not signed, so if Windows shows "Windows protected your PC", click
More info, then Run anyway. Notifications appear under the name Windows PowerShell.

On Mac and Windows, notifications appear only while Daytodo is open, and there is no
top bar icon.

**To update,** download the new file and install it the same way. Your tasks are kept.

Each person's tasks stay on their own computer; nothing is shared between users.

| System | Tasks | GitLab and Jira connections |
|---|---|---|
| Ubuntu | `~/.local/share/daytodo` | `~/.config/daytodo` |
| Mac | `~/Library/Application Support/daytodo` | the same folder |
| Windows | `%APPDATA%\daytodo` | the same folder |

Daytodo saves a copy once a day in `backups` in the tasks folder and keeps the last
14. They are on the same disk, so also copy that folder somewhere else now and then.
To restore one, close Daytodo, stop the top bar icon and the timer on Ubuntu
(`systemctl --user stop daytodo-tray.service daytodo-remind.timer`), and copy the
backup over `daytodo.db`. Then log out and back in.

## Using it

- Click a date or Expand in the month to open its week, and a day's heading in the week to
  open that day. Click an hour in the day's schedule to add an event there.
- Click the empty part of a day to add a task to it.
- Type the date and time as part of a new title, such as "Send report tomorrow 5pm",
  "Call Asha next friday" or "Trip 3 jan". They are read at the start or the end of the
  title, and the dialog shows what it understood before you save.
- A task can have notes and subtasks. A repeating task starts its subtasks again.
- Drag a task onto an hour in the day's schedule to plan it for that time.
- Press `/` to search tasks, events, work, 1:1 items and notes.
- Click a task to edit it, or drag it to another day.
- Dragging a repeating task moves only that occurrence. Changing its date in the
  edit dialog moves the whole schedule.
- Pick Weekdays or Weekly under Repeat to choose exactly which days it repeats on.
- Team keeps a page per developer: their work with status, due date and blockers,
  and the action items and dated notes from your 1:1s. Your own items also appear in the day view.
- Connect GitLab in Team to list developers' merge requests that wait for your
  review. It needs a personal access token with the read_api scope, kept in
  `~/.config/daytodo/gitlab.json`, readable only by you. It checks every five
  minutes while open and only reads. Sort them by the date they were opened.
  It also marks failed pipelines and unresolved comments, and lists what you have
  reviewed that now waits on the developer. For me lists only merge requests where
  you are a reviewer; All adds the developer's other open ones. You can also filter
  by unresolved comments or drafts.
- Connect Jira in Team to see each developer's sprint: their issues, statuses and
  story points done out of the total, for the current sprint and the last three. An
  issue that moved on to a later sprint shows as carried over in the earlier one.
  It works with a company-hosted Jira (8.14 or newer, not Jira Cloud) and needs a
  personal access token, kept in `~/.config/daytodo/jira.json`, readable only by you.
  It checks every five minutes while open and only reads. Developers are found by
  their email or username in Jira, or else by their exact full name.
- Edit a developer to add a link to their timesheet. Timesheet at the top of their page
  then opens it in your browser.
- Features keeps a page per feature: its expected dev, stage and prod dates, what is
  blocked, and each developer's work, due dates and merge requests, with links to its
  design and document and Markdown notes. Work added there is the same work as on the
  developer's Team page, and Edit work can move it to a feature.
- When a feature's date moves, the page keeps showing the one first agreed. Mark
  delivered records the day it got to a stage. Dates at risk lists work due after the
  next stage, developers who are away before it, and dates in the wrong order. The
  timeline shows everyone's work as bars against the three dates; click a bar to edit it.
  Finished work is left out until you choose Show done.
- Work can wait for other work or for a feature, and is blocked until that is done. A
  feature counts as done once all its work is, or when it is on prod or archived.
- Copy status on a feature writes its dates, blockers, open merge requests and what is
  left, to change and copy. Archive takes a finished feature out of the list.
- Give work a ticket such as AB-101 to follow it. Its status then comes from Jira, and
  its title too if you leave that empty. Merge requests are those that name the ticket in
  their title, description or branch in GitLab, and those on the ticket's page in Jira,
  including its Development panel. Branches are only checked in the latest 100 merge
  requests of each developer. Open ones show who still has to review or approve them.
- Give a feature its epic in Jira to add the epic's tickets as work for whoever has them.
  Get new tickets adds later ones. Tickets of people outside your team are listed instead.
- Add leave on a developer's page: a day, a range of days, or a morning or afternoon,
  with an optional note. The Team page lists who is away today and in the next 14 days,
  and work due while its developer is away is marked. Team leave lists everyone's
  leave, past and planned, to read or copy. Leave stays on this computer.
- Click a section's heading on a developer's page to fold it. It stays folded for every
  developer until you click it again.
- Give a task, work or 1:1 item a time to be reminded before it, from 5 minutes to
  a day ahead. Events with a time can remind you too. `install.sh` adds a timer
  (`daytodo-remind.timer`) so this works while the window is closed. With GitLab
  connected it also looks every five minutes for new review requests.
- On the Team page, Weekly report writes what each developer finished this week and
  what is blocked, late or in progress. 1:1 agenda on a developer's page lists what
  to follow up, their work, merge requests and what was done since the last 1:1.
  Both can be changed and copied.
- Notes from a 1:1 and notes on a task can use Markdown: Bold, Italic, Heading and List buttons, or Ctrl+B and Ctrl+I.
- On Ubuntu, click a notification to open the item or merge request, or snooze a
  reminder for 10 minutes or an hour.
- Settings has a text size (90% to 150%) that scales the whole window, four themes and switches for notifications: all of them, deadlines
  and events, or review requests. Switched off, the timer skips them too.
  Its Open at login switch opens the window when you log in (an autostart entry on
  Ubuntu, a launch agent on Mac, a Run value in the registry on Windows).
- `install.sh` also puts an icon in the top bar (`daytodo-tray.service`), with what
  is due today, Open Daytodo and New task. Opening Daytodo again brings the open
  window to the front instead of starting a second one.
- Completing a repeating task creates the next one, always after today.
- Unfinished tasks from earlier days are listed under Overdue on today.

Keys: `N` new task, `E` new event, `M` month, `W` week, `D` day, `P` team, `F` features, `S` settings, `T` today,
`/` search (then `↑` `↓` and `Enter`), `←` `→` previous and next, `Esc` close a dialog or Settings, or cancel a drag.

## Building it yourself

With [Rust](https://rustup.rs) installed:

    cargo run --release
    cargo test
    ./install.sh            # Linux: build and add to the app menu; run again to update
    ./install.sh --remove   # take it out again, keeping your tasks

To publish a version, change `version` in `Cargo.toml`, run `cargo build` so that
`Cargo.lock` follows, commit, and push a matching tag such as `v0.2.0`. GitHub then
builds and publishes the files for all three systems.

## Code


- `src/model.rs`: data types, recurrence and date arithmetic
- `src/db.rs`: SQLite storage
- `src/gitlab.rs`: reading merge requests from GitLab
- `src/jira.rs`: reading sprints and story points from Jira
- `src/reminders.rs`: desktop notifications
- `src/paths.rs`: where each system keeps the files
- `src/tray.rs`: the top bar icon (Linux)
- `src/quick.rs`: dates and times typed in a title
- `src/search.rs`: search
- `src/report.rs`: the 1:1 agenda, weekly report and feature status
- `src/link.rs`: reaching the open window from another launch
- `src/app.rs`: state and updates
- `src/view.rs`, `src/team.rs`, `src/features.rs`, `src/settings.rs`, `src/style.rs`: interface
- `src/tests.rs`: headless interface tests; `DAYTODO_SHOTS=/some/dir cargo test shots`
  also saves a picture of each screen

The [Ubuntu fonts](assets/fonts) are included under the
[Ubuntu Font Licence](assets/fonts/LICENCE.txt).
