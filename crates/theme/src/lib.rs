use iced::border::Radius;
use iced::widget::button::{self, Status as ButtonStatus};
use iced::widget::container;
use iced::widget::text_input;
use iced::{Background, Border, Color, Font, Shadow, Theme, Vector};

pub const FONT_BYTES: &[u8] = include_bytes!("../assets/IBMPlexSans-Regular.ttf");
pub const FONT_NAME: &str = "IBM Plex Sans";

pub fn font() -> Font {
    Font::with_name(FONT_NAME)
}

pub fn font_semibold() -> Font {
    Font {
        family: iced::font::Family::Name(FONT_NAME),
        weight: iced::font::Weight::Semibold,
        stretch: iced::font::Stretch::Normal,
        style: iced::font::Style::Normal,
    }
}

pub const SLATE_950: Color = Color::from_rgb(0.008, 0.039, 0.086); // #020617-ish
pub const SLATE_900: Color = Color::from_rgb(0.059, 0.090, 0.165); // #0f172a
pub const SLATE_800: Color = Color::from_rgb(0.118, 0.161, 0.231); // #1e293b
pub const SLATE_700: Color = Color::from_rgb(0.200, 0.255, 0.333); // #334155
pub const SLATE_600: Color = Color::from_rgb(0.278, 0.333, 0.412); // #475569
pub const SLATE_400: Color = Color::from_rgb(0.580, 0.639, 0.722); // #94a3b8
pub const SLATE_200: Color = Color::from_rgb(0.886, 0.910, 0.941); // #e2e8f0
pub const SLATE_100: Color = Color::from_rgb(0.945, 0.961, 0.976); // #f1f5f9
pub const SKY_400: Color = Color::from_rgb(0.220, 0.741, 0.973); // #38bdf8
pub const SKY_300: Color = Color::from_rgb(0.490, 0.831, 0.984);
pub const EMERALD: Color = Color::from_rgb(0.204, 0.827, 0.600); // #34d399
pub const AMBER: Color = Color::from_rgb(0.984, 0.749, 0.141); // #fbbf24
pub const ROSE: Color = Color::from_rgb(0.984, 0.376, 0.463); // #fb6076

pub fn slate_theme() -> Theme {
    Theme::custom_with_fn(
        "WiniriFlow Slate".into(),
        iced::theme::Palette {
            background: SLATE_900,
            text: SLATE_100,
            primary: SKY_400,
            success: EMERALD,
            danger: ROSE,
        },
        |palette| {
            let mut ext = iced::theme::palette::Extended::generate(palette);
            ext.background.base.color = SLATE_900;
            ext.background.weak.color = SLATE_800;
            ext.background.strong.color = SLATE_700;
            ext.background.base.text = SLATE_100;
            ext.background.weak.text = SLATE_100;
            ext.primary.base.color = SKY_400;
            ext.primary.base.text = SLATE_950;
            ext.success.base.color = EMERALD;
            ext.danger.base.color = ROSE;
            ext
        },
    )
}

pub fn radius(r: f32) -> Radius {
    Radius::from(r)
}

pub fn hairline() -> Border {
    Border {
        color: SLATE_700,
        width: 1.0,
        radius: radius(12.0),
    }
}

pub fn card_style() -> impl Fn(&Theme) -> container::Style {
    |_| container::Style {
        background: Some(Background::Color(SLATE_800)),
        border: hairline(),
        text_color: Some(SLATE_100),
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.28),
            offset: Vector::new(0.0, 6.0),
            blur_radius: 18.0,
        },
    }
}

pub fn page_style() -> impl Fn(&Theme) -> container::Style {
    |_| container::Style {
        background: Some(Background::Color(SLATE_900)),
        text_color: Some(SLATE_100),
        ..container::Style::default()
    }
}

pub fn rail_style() -> impl Fn(&Theme) -> container::Style {
    |_| container::Style {
        background: Some(Background::Color(Color::from_rgb(0.086, 0.122, 0.184))),
        border: Border {
            color: SLATE_700,
            width: 1.0,
            radius: radius(0.0),
        },
        text_color: Some(SLATE_100),
        ..container::Style::default()
    }
}

pub fn footer_style() -> impl Fn(&Theme) -> container::Style {
    |_| container::Style {
        background: Some(Background::Color(SLATE_800)),
        border: Border {
            color: SLATE_700,
            width: 1.0,
            radius: radius(0.0),
        },
        text_color: Some(SLATE_400),
        ..container::Style::default()
    }
}

pub fn badge_style(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(Color {
            a: 0.16,
            ..color
        })),
        border: Border {
            color: Color { a: 0.55, ..color },
            width: 1.0,
            radius: radius(999.0),
        },
        text_color: Some(color),
        ..container::Style::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Ghost,
    Danger,
}

pub fn button_style(kind: ButtonKind) -> impl Fn(&Theme, ButtonStatus) -> button::Style {
    move |_, status| {
        let (bg, fg, border) = match (kind, status) {
            (ButtonKind::Primary, ButtonStatus::Hovered) => (SKY_300, SLATE_950, SKY_300),
            (ButtonKind::Primary, ButtonStatus::Pressed) => (SKY_400, SLATE_950, SKY_400),
            (ButtonKind::Primary, _) => (SKY_400, SLATE_950, SKY_400),
            (ButtonKind::Danger, ButtonStatus::Hovered) => {
                (Color::from_rgb(0.99, 0.45, 0.52), SLATE_950, ROSE)
            }
            (ButtonKind::Danger, _) => (ROSE, SLATE_950, ROSE),
            (ButtonKind::Ghost, ButtonStatus::Hovered) => (SLATE_700, SLATE_100, SLATE_600),
            (ButtonKind::Ghost, _) => (SLATE_800, SLATE_100, SLATE_700),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: border,
                width: 1.0,
                radius: radius(10.0),
            },
            shadow: Shadow::default(),
        }
    }
}

pub fn input_style() -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, status| {
        let border_color = match status {
            text_input::Status::Focused => SKY_400,
            text_input::Status::Hovered => SLATE_600,
            _ => SLATE_700,
        };
        text_input::Style {
            background: Background::Color(SLATE_950),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: radius(10.0),
            },
            icon: SLATE_400,
            placeholder: SLATE_600,
            value: SLATE_100,
            selection: Color { a: 0.35, ..SKY_400 },
        }
    }
}

pub fn muted() -> Color {
    SLATE_400
}

pub fn status_color(kind: StatusKind) -> Color {
    match kind {
        StatusKind::Connected => EMERALD,
        StatusKind::Waiting => AMBER,
        StatusKind::Error => ROSE,
        StatusKind::Idle => SLATE_400,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    Connected,
    Waiting,
    Idle,
    Error,
}
