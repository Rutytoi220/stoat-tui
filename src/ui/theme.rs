use crate::config::{parse_hex_color, ThemeConfig};
use ratatui::style::{Color, Modifier, Style};

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct Theme {
    pub primary: Color,
    pub accent: Color,
    pub bg: Color,
    pub bg_surface: Color,
    pub sidebar_bg: Color,
    pub rail_bg: Color,
    pub modal_bg: Color,
    pub text: Color,
    pub muted: Color,

    pub border_focused: Color,
    pub border_unfocused: Color,
    pub item_selected_bg: Color,
    pub unread_badge: Color,

    // Status colors
    pub status_online: Color,
    pub status_idle: Color,
    pub status_dnd: Color,
    pub status_offline: Color,
}

impl Theme {
    pub fn from_config(cfg: &ThemeConfig) -> Self {
        Self::from_config_with_transparency(cfg, false)
    }

    pub fn from_config_with_transparency(cfg: &ThemeConfig, transparent_bg: bool) -> Self {
        Self::from_config_with_options(cfg, transparent_bg, false)
    }

    pub fn from_config_with_options(
        cfg: &ThemeConfig,
        transparent_bg: bool,
        transparent_modals: bool,
    ) -> Self {
        let primary = parse_hex_color(&cfg.primary);
        let accent = parse_hex_color(&cfg.accent);
        let parsed_sidebar = parse_hex_color(&cfg.sidebar_bg);
        let modal_bg = if transparent_modals {
            Color::Reset
        } else if parsed_sidebar == Color::Reset {
            Color::Rgb(32, 32, 38)
        } else {
            parsed_sidebar
        };
        let (bg, bg_surface, sidebar_bg, rail_bg) = if transparent_bg {
            (Color::Reset, Color::Reset, Color::Reset, Color::Reset)
        } else {
            let bg = parse_hex_color(&cfg.background);
            let rail_bg = parse_hex_color(&cfg.rail_bg);
            (bg, parsed_sidebar, parsed_sidebar, rail_bg)
        };
        let text = parse_hex_color(&cfg.text);
        let muted = parse_hex_color(&cfg.muted);

        Self {
            primary,
            accent,
            bg,
            bg_surface,
            sidebar_bg,
            rail_bg,
            modal_bg,
            text,
            muted,
            border_focused: primary,
            border_unfocused: Color::Rgb(45, 47, 52),
            item_selected_bg: Color::Rgb(45, 45, 55),
            unread_badge: primary,
            status_online: Color::Rgb(46, 204, 113),
            status_idle: Color::Rgb(241, 196, 15),
            status_dnd: Color::Rgb(231, 76, 60),
            status_offline: Color::Rgb(127, 140, 141),
        }
    }

    pub fn role_color(&self, user_id: &str) -> Color {
        // Deterministic hash to generate pleasant role colors
        let mut hash: u32 = 5381;
        for b in user_id.bytes() {
            hash = ((hash << 5).wrapping_add(hash)).wrapping_add(b as u32);
        }

        const PALETTE: [Color; 8] = [
            Color::Rgb(253, 102, 113), // Coral
            Color::Rgb(89, 112, 253),  // Stoat Blue
            Color::Rgb(52, 152, 219),  // Sky Blue
            Color::Rgb(155, 89, 182),  // Purple
            Color::Rgb(230, 126, 34),  // Orange
            Color::Rgb(26, 188, 156),  // Turquoise
            Color::Rgb(241, 196, 15),  // Sunflower
            Color::Rgb(231, 76, 60),   // Crimson
        ];

        PALETTE[(hash as usize) % PALETTE.len()]
    }

    pub fn user_initials_color(&self, user_id: &str) -> (Color, Color) {
        // Background color and foreground text color for avatar initials badge
        let bg = self.role_color(user_id);
        (bg, Color::White)
    }

    pub fn focused_border_style(&self, is_focused: bool) -> Style {
        if is_focused {
            Style::default().fg(self.border_focused).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(self.border_unfocused)
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::from_config(&ThemeConfig::default())
    }
}
