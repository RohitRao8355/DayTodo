//! Colours and widget styles. In every theme one colour is
//! reserved for "today" and the primary action, and one for what is late.

use crate::model::Priority;
use iced::widget::{
    button, container, overlay::menu, pick_list, scrollable, text_editor, text_input,
};
use iced::{Background, Border, Color, Font, Shadow, Theme, Vector, border, color, theme};
use std::cell::Cell;

/// Included because Macs and Windows do not come with it.
pub const REGULAR_FILE: &[u8] = include_bytes!("../assets/fonts/Ubuntu-R.ttf");
pub const BOLD_FILE: &[u8] = include_bytes!("../assets/fonts/Ubuntu-B.ttf");
pub const FONT: Font = Font::with_name("Ubuntu");
pub const BOLD: Font = Font {
    weight: iced::font::Weight::Bold,
    ..FONT
};

/// Every colour of one theme.
pub struct Palette {
    pub base: Color,
    /// The sidebar.
    pub side: Color,
    pub panel: Color,
    pub raised: Color,
    pub line: Color,
    pub text: Color,
    pub muted: Color,
    /// Dates outside the visible month.
    pub faint: Color,
    pub today: Color,
    pub today_hover: Color,
    /// Text on `today`.
    pub on_today: Color,
    pub late: Color,
    /// Getting old, but not late yet.
    pub ageing: Color,
    pub event: Color,
    pub work: Color,
    pub action: Color,
    pub low: Color,
    pub projects: [Color; 6],
}

/// Deep sea green with mango.
static LAGOON: Palette = Palette {
    base: color!(0x04232A),
    side: color!(0x0A434B),
    panel: color!(0x0A2F37),
    raised: color!(0x113F49),
    line: color!(0x285F6A),
    text: color!(0xEFFAF7),
    muted: color!(0xA9D0CE),
    faint: color!(0x74A5A7),
    today: color!(0xFFC145),
    today_hover: color!(0xFFD27A),
    on_today: color!(0x2B1C00),
    late: color!(0xFFAA9B),
    ageing: color!(0xFFB66E),
    event: color!(0x8FD0FF),
    work: color!(0x84E3A8),
    action: color!(0xDBBCFF),
    low: color!(0x6FD6E8),
    projects: [
        color!(0x84E3A8),
        color!(0xDBBCFF),
        color!(0xFFB66E),
        color!(0x6FD6E8),
        color!(0xFFA3C7),
        color!(0xD3E07A),
    ],
};

/// Wine with pistachio.
static BERRY: Palette = Palette {
    base: color!(0x2B0E24),
    side: color!(0x4A173D),
    panel: color!(0x3A1531),
    raised: color!(0x4A1E40),
    line: color!(0x6E3661),
    text: color!(0xFFF1F7),
    muted: color!(0xDDB3CD),
    faint: color!(0xA87798),
    today: color!(0xC6EE6B),
    today_hover: color!(0xD8F58F),
    on_today: color!(0x1F2A00),
    late: color!(0xFFA794),
    ageing: color!(0xFFC37A),
    event: color!(0x9CCBFF),
    work: color!(0x7FE0BC),
    action: color!(0xDDB5FF),
    low: color!(0x7FD6EA),
    projects: [
        color!(0x7FE0BC),
        color!(0xDDB5FF),
        color!(0xFFC37A),
        color!(0x7FD6EA),
        color!(0xFF9CC8),
        color!(0xD9E06E),
    ],
};

/// Pale sky with cobalt.
static DAYLIGHT: Palette = Palette {
    base: color!(0xDDE6FA),
    side: color!(0xC6D5F8),
    panel: color!(0xEDF2FD),
    raised: color!(0xFFFFFF),
    line: color!(0xAFC0EA),
    text: color!(0x131A3A),
    muted: color!(0x465079),
    faint: color!(0x6C78A2),
    today: color!(0x2F3FD6),
    today_hover: color!(0x4655EA),
    on_today: color!(0xFFFFFF),
    late: color!(0xA81E2A),
    ageing: color!(0x8F4A00),
    event: color!(0x005D75),
    work: color!(0x17613D),
    action: color!(0x7E2FA3),
    low: color!(0x007A94),
    projects: [
        color!(0x178050),
        color!(0x8E3FB5),
        color!(0xB45600),
        color!(0x00809B),
        color!(0xC2317F),
        color!(0x6C7A00),
    ],
};

/// The quiet greys Daytodo started with.
static GRAPHITE: Palette = Palette {
    base: color!(0x1B1A20),
    side: color!(0x232229),
    panel: color!(0x232229),
    raised: color!(0x2E2C36),
    line: color!(0x3A3844),
    text: color!(0xECEAF2),
    muted: color!(0xABA7B9),
    faint: color!(0x77738A),
    today: color!(0xFFD23F),
    today_hover: color!(0xFFDF73),
    on_today: color!(0x1B1A20),
    late: color!(0xFF8577),
    ageing: color!(0xFFB070),
    event: color!(0x86B6FF),
    work: color!(0x7FD1AE),
    action: color!(0xC9A2FF),
    low: color!(0x6FCBE0),
    projects: [
        color!(0x7FD1AE),
        color!(0xC9A2FF),
        color!(0xFFB070),
        color!(0x6FCBE0),
        color!(0xF29AC2),
        color!(0xB9CC6A),
    ],
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Look {
    #[default]
    Lagoon,
    Berry,
    Daylight,
    Graphite,
}

impl Look {
    pub const ALL: [Look; 4] = [Look::Lagoon, Look::Berry, Look::Daylight, Look::Graphite];

    /// Also how the choice is stored.
    pub fn name(self) -> &'static str {
        match self {
            Look::Lagoon => "Lagoon",
            Look::Berry => "Berry",
            Look::Daylight => "Daylight",
            Look::Graphite => "Graphite",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|look| look.name() == name)
    }

    pub fn about(self) -> &'static str {
        match self {
            Look::Lagoon => "Sea green and mango",
            Look::Berry => "Wine and pistachio",
            Look::Daylight => "Light, with cobalt",
            Look::Graphite => "Quiet greys",
        }
    }

    pub fn palette(self) -> &'static Palette {
        match self {
            Look::Lagoon => &LAGOON,
            Look::Berry => &BERRY,
            Look::Daylight => &DAYLIGHT,
            Look::Graphite => &GRAPHITE,
        }
    }
}

thread_local! {
    static CURRENT: Cell<Look> = const { Cell::new(Look::Lagoon) };
}

/// Called at the start of every `view`. The window is built and drawn on one
/// thread, so everything after it sees the same theme.
pub fn wear(look: Look) {
    CURRENT.set(look);
}

/// The colours in use.
pub fn c() -> &'static Palette {
    CURRENT.get().palette()
}

pub fn mix(a: Color, b: Color, amount: f32) -> Color {
    let part = |a: f32, b: f32| a + (b - a) * amount;
    Color::from_rgb(part(a.r, b.r), part(a.g, b.g), part(a.b, b.b))
}

pub fn project_color(id: i64) -> Color {
    let colors = &c().projects;
    colors[(id - 1).rem_euclid(colors.len() as i64) as usize]
}

/// A task card, tinted with its project's colour.
pub fn project_card(id: i64) -> Color {
    mix(c().raised, project_color(id), 0.10)
}

pub fn priority_color(priority: Priority) -> Color {
    match priority {
        Priority::None => c().faint,
        Priority::Low => c().low,
        Priority::Medium => c().ageing,
        Priority::High => c().late,
    }
}

pub fn theme(look: Look) -> Theme {
    let p = look.palette();
    Theme::custom(
        look.name(),
        theme::Palette {
            background: p.base,
            text: p.text,
            primary: p.today,
            success: p.work,
            warning: p.ageing,
            danger: p.late,
        },
    )
}

pub fn fill(color: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(color.into()),
        border: border::rounded(radius),
        ..Default::default()
    }
}

pub fn outlined(color: Color, line: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(color.into()),
        border: border::rounded(radius).color(line).width(1),
        ..Default::default()
    }
}

pub fn floating(_: &Theme) -> container::Style {
    container::Style {
        background: Some(c().raised.into()),
        border: border::rounded(10).color(c().line).width(1),
        shadow: Shadow {
            color: Color::BLACK.scale_alpha(0.45),
            offset: Vector::new(0.0, 8.0),
            blur_radius: 24.0,
        },
        ..Default::default()
    }
}

fn plain(background: Option<Color>, text_color: Color) -> button::Style {
    button::Style {
        background: background.map(Background::Color),
        text_color,
        border: border::rounded(6),
        ..Default::default()
    }
}

fn hovered(status: button::Status) -> bool {
    matches!(status, button::Status::Hovered | button::Status::Pressed)
}

pub fn primary(_: &Theme, status: button::Status) -> button::Style {
    let fill = if hovered(status) {
        c().today_hover
    } else {
        c().today
    };
    plain(Some(fill), c().on_today)
}

pub fn quiet(_: &Theme, status: button::Status) -> button::Style {
    if hovered(status) {
        plain(Some(c().raised), c().text)
    } else {
        plain(None, c().muted)
    }
}

pub fn danger(_: &Theme, status: button::Status) -> button::Style {
    plain(
        hovered(status).then_some(c().late.scale_alpha(0.16)),
        c().late,
    )
}

/// Something that needs attention, also before the pointer is on it.
pub fn warning(_: &Theme, status: button::Status) -> button::Style {
    let tint = if hovered(status) { 0.24 } else { 0.14 };
    plain(Some(c().late.scale_alpha(tint)), c().late)
}

/// One option out of several, such as the Month and Week switch.
pub fn choice(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        if selected {
            plain(Some(c().line), c().text)
        } else {
            quiet(theme, status)
        }
    }
}

/// A day in the date picker.
pub fn picker_day(
    selected: bool,
    today: bool,
    outside: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        if selected {
            return plain(Some(c().text), c().base);
        }
        let text = match (today, outside) {
            (true, _) => c().today,
            (_, true) => c().muted.scale_alpha(0.6),
            _ => c().text,
        };
        plain(hovered(status).then_some(c().line), text)
    }
}

/// The tinted strip at the top of a team section.
pub fn section_head(color: Color, open: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(color.scale_alpha(0.12).into()),
        border: border::rounded(if open {
            border::top(7)
        } else {
            border::radius(7)
        }),
        ..Default::default()
    }
}

/// A heading to click, which only its text gives away.
pub fn heading(_: &Theme, status: button::Status) -> button::Style {
    plain(None, if hovered(status) { c().today } else { c().text })
}

/// A row in a list, with no box of its own until the pointer is on it.
pub fn list_row(_: &Theme, status: button::Status) -> button::Style {
    button::Style {
        border: Border::default(),
        ..plain(hovered(status).then_some(c().raised), c().text)
    }
}

/// An outlined button, set apart from the filled cards around it.
pub fn outline(theme: &Theme, status: button::Status) -> button::Style {
    button::Style {
        border: border::rounded(8).color(c().line).width(1),
        ..quiet(theme, status)
    }
}

/// A theme to choose in Settings.
pub fn tile(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        border: border::rounded(10)
            .color(if selected {
                c().today
            } else if hovered(status) {
                c().muted
            } else {
                c().line
            })
            .width(if selected { 2 } else { 1 }),
        ..plain(Some(c().panel), c().text)
    }
}

/// The groove of an on and off switch.
pub fn track(on: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        if on {
            outlined(c().today, c().today, 12.0)(&Theme::Dark)
        } else {
            outlined(c().base, c().muted, 12.0)(&Theme::Dark)
        }
    }
}

/// A developer in the team list.
pub fn member(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        border: border::rounded(8)
            .color(if selected { c().muted } else { c().panel })
            .width(1),
        ..plain(
            Some(if selected || hovered(status) {
                c().raised
            } else {
                c().panel
            }),
            c().text,
        )
    }
}

/// A weekday that can be switched on or off.
pub fn day_toggle(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let style = if on {
            plain(Some(c().text), c().base)
        } else {
            plain(hovered(status).then_some(c().raised), c().muted)
        };
        button::Style {
            border: border::rounded(6)
                .color(if on { c().text } else { c().line })
                .width(1),
            ..style
        }
    }
}

/// The round checkbox on a task.
pub fn check(color: Color, done: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(
            if done {
                color
            } else if hovered(status) {
                color.scale_alpha(0.35)
            } else {
                color.scale_alpha(0.08)
            }
            .into(),
        ),
        border: border::rounded(20).color(color).width(1.5),
        ..Default::default()
    }
}

pub fn event(_: &Theme, status: button::Status) -> button::Style {
    let alpha = if hovered(status) { 0.24 } else { 0.13 };
    button::Style {
        border: border::rounded(4),
        ..plain(Some(c().event.scale_alpha(alpha)), c().event)
    }
}

/// Opaque, so the hour lines do not run through the text.
pub fn event_block(_: &Theme, status: button::Status) -> button::Style {
    button::Style {
        border: border::rounded(4),
        ..plain(
            Some(if hovered(status) {
                mix(c().panel, c().event, 0.28)
            } else {
                mix(c().panel, c().event, 0.16)
            }),
            c().event,
        )
    }
}

/// An empty hour in the day schedule.
pub fn hour(_: &Theme, status: button::Status) -> button::Style {
    button::Style {
        border: Border::default(),
        ..plain(hovered(status).then_some(c().raised), c().muted)
    }
}

pub fn input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let line = match status {
        text_input::Status::Focused { .. } => c().text,
        text_input::Status::Hovered => c().muted,
        _ => c().line,
    };
    text_input::Style {
        background: c().base.into(),
        border: border::rounded(6).color(line).width(1),
        icon: c().muted,
        placeholder: c().muted,
        value: c().text,
        selection: c().event.scale_alpha(0.4),
    }
}

/// Blends into the sidebar until it is used.
pub fn side_input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let style = input(theme, status);
    match status {
        text_input::Status::Focused { .. } => style,
        _ => text_input::Style {
            background: Color::TRANSPARENT.into(),
            border: style
                .border
                .color(if status == text_input::Status::Hovered {
                    c().line
                } else {
                    Color::TRANSPARENT
                }),
            ..style
        },
    }
}

/// Like `input`, for text of several lines.
pub fn editor(_: &Theme, status: text_editor::Status) -> text_editor::Style {
    let line = match status {
        text_editor::Status::Focused { .. } => c().text,
        text_editor::Status::Hovered => c().muted,
        _ => c().line,
    };
    text_editor::Style {
        background: c().base.into(),
        border: border::rounded(6).color(line).width(1),
        placeholder: c().muted,
        value: c().text,
        selection: c().event.scale_alpha(0.4),
    }
}

pub fn select(_: &Theme, status: pick_list::Status) -> pick_list::Style {
    pick_list::Style {
        text_color: c().text,
        placeholder_color: c().muted,
        handle_color: c().muted,
        background: c().base.into(),
        border: border::rounded(6)
            .color(if status == pick_list::Status::Active {
                c().line
            } else {
                c().muted
            })
            .width(1),
    }
}

pub fn select_menu(_: &Theme) -> menu::Style {
    menu::Style {
        background: c().raised.into(),
        border: border::rounded(6).color(c().line).width(1),
        text_color: c().text,
        selected_text_color: c().text,
        selected_background: c().line.into(),
        shadow: Shadow::default(),
    }
}

/// A scrollbar that only appears under the pointer.
pub fn scroll(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let mut style = scrollable::default(theme, status);
    let color = match status {
        scrollable::Status::Active { .. } => Color::TRANSPARENT,
        _ => c().line,
    };
    for rail in [&mut style.vertical_rail, &mut style.horizontal_rail] {
        rail.background = None;
        rail.border = Border::default();
        rail.scroller.background = color.into();
        rail.scroller.border = border::rounded(2);
    }
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Color, b: Color) -> f32 {
        let (a, b) = (a.relative_luminance(), b.relative_luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_is_readable_in_every_theme() {
        let mut problems = Vec::new();
        for look in Look::ALL {
            wear(look);
            let p = look.palette();
            assert_eq!(Look::from_name(look.name()), Some(look));
            let mut check = |what: String, front, back, least: f32| {
                let ratio = contrast(front, back);
                if ratio < least {
                    problems.push(format!("{} {what}: {ratio:.2} < {least}", look.name()));
                }
            };
            let mut backs = vec![
                ("base".to_owned(), p.base),
                ("side".to_owned(), p.side),
                ("panel".to_owned(), p.panel),
                ("raised".to_owned(), p.raised),
            ];
            backs.extend((1..=6).map(|id| (format!("project {id}"), project_card(id))));
            for (name, back) in &backs {
                check(format!("text on {name}"), p.text, *back, 7.0);
                check(format!("muted on {name}"), p.muted, *back, 4.5);
                check(format!("late on {name}"), p.late, *back, 4.5);
            }
            check("selected".into(), p.text, p.line, 4.5);
            check("on today".into(), p.on_today, p.today, 4.5);
            check("on today, hovered".into(), p.on_today, p.today_hover, 4.5);
            check("outside dates".into(), p.faint, p.base, 3.0);
            check(
                "event chip".into(),
                p.event,
                mix(p.panel, p.event, 0.13),
                4.5,
            );
            check(
                "event block".into(),
                p.event,
                mix(p.panel, p.event, 0.16),
                4.5,
            );
            check("blocker".into(), p.late, mix(p.raised, p.late, 0.12), 4.5);
            for (name, color) in [("event", p.event), ("work", p.work), ("action", p.action)] {
                check(
                    format!("{name} heading"),
                    color,
                    mix(p.base, color, 0.12),
                    4.5,
                );
            }
            check("ageing".into(), p.ageing, p.base, 4.5);
            for (i, color) in p.projects.into_iter().enumerate() {
                check(format!("project dot {i}"), color, p.side, 3.0);
            }
        }
        assert!(problems.is_empty(), "{problems:#?}");
    }
}
