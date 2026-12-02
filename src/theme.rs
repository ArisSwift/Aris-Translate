// Colours for the panel, one set per appearance.
//
// Straight alpha throughout: the renderer composites, and only the very last
// step premultiplies for the compositor.

use cosmic_text::Color;

#[derive(Clone, Copy)]
pub struct Rgba(pub [f32; 4]);

impl Rgba {
    const fn new(r: u8, g: u8, b: u8, a: f32) -> Self {
        Self([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a])
    }
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub panel: Rgba,
    pub border: Rgba,
    pub shadow: Rgba,
    pub text: Color,
    pub dim: Color,
    pub accent: Color,
    pub chip_bg: Rgba,
    pub chip_border: Rgba,
}

/// Blue at hue ~212, the one he picked. Deliberately not violet.
pub const ACCENT_DARK: (u8, u8, u8) = (0x3d, 0x8b, 0xff);
pub const ACCENT_LIGHT: (u8, u8, u8) = (0x1c, 0x6c, 0xe8);

pub fn dark() -> Theme {
    Theme {
        panel: Rgba::new(0x0b, 0x0b, 0x0d, 0.88),
        border: Rgba::new(ACCENT_DARK.0, ACCENT_DARK.1, ACCENT_DARK.2, 0.55),
        shadow: Rgba::new(0, 0, 0, 0.35),
        text: Color::rgb(0xf4, 0xf4, 0xf5),
        dim: Color::rgb(0x9a, 0x9a, 0xa4),
        accent: Color::rgb(ACCENT_DARK.0, ACCENT_DARK.1, ACCENT_DARK.2),
        chip_bg: Rgba::new(0x0b, 0x0b, 0x0d, 1.0),
        chip_border: Rgba::new(ACCENT_DARK.0, ACCENT_DARK.1, ACCENT_DARK.2, 0.7),
    }
}

pub fn light() -> Theme {
    Theme {
        panel: Rgba::new(0xfe, 0xfe, 0xff, 0.97),
        border: Rgba::new(ACCENT_LIGHT.0, ACCENT_LIGHT.1, ACCENT_LIGHT.2, 0.45),
        shadow: Rgba::new(0x10, 0x14, 0x20, 0.18),
        text: Color::rgb(0x14, 0x16, 0x1a),
        dim: Color::rgb(0x6b, 0x72, 0x80),
        accent: Color::rgb(ACCENT_LIGHT.0, ACCENT_LIGHT.1, ACCENT_LIGHT.2),
        chip_bg: Rgba::new(0xfe, 0xfe, 0xff, 1.0),
        chip_border: Rgba::new(ACCENT_LIGHT.0, ACCENT_LIGHT.1, ACCENT_LIGHT.2, 0.75),
    }
}

/// Whether the desktop says it is using the light appearance.
///
/// Asked through the settings portal, which is the one supported way to ask.
/// `ARIS_THEME=light|dark` answers instead when it is set.
pub fn system_is_light() -> bool {
    if let Ok(v) = std::env::var("ARIS_THEME") {
        return v == "light";
    }

    let out = std::process::Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.freedesktop.portal.Desktop",
            "--object-path",
            "/org/freedesktop/portal/desktop",
            "--method",
            "org.freedesktop.portal.Settings.Read",
            "org.freedesktop.appearance",
            "color-scheme",
        ])
        .output();

    // 1 is dark, 2 is light, 0 means no preference.
    matches!(out, Ok(o) if String::from_utf8_lossy(&o.stdout).contains("uint32 2"))
}
