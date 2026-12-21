use crate::state::AppState;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Widget};

pub struct LeaderHintModal<'a> {
    state: &'a AppState,
}

impl<'a> LeaderHintModal<'a> {
    pub fn new(state: &'a AppState) -> Self {
        Self { state }
    }
}

impl<'a> Widget for LeaderHintModal<'a> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if !self.state.leader_active || area.width < 12 || area.height < 4 {
            return;
        }

        let theme = &self.state.theme;
        Clear.render(area, buf);
        for y in area.top()..area.bottom() {
            for x in area.left()..area.right() {
                buf[(x, y)].set_char(' ').set_bg(theme.modal_bg);
            }
        }

        let (title, entries): (&str, &[(&str, &str)]) = if self.state.leader_voice_mode {
            (
                " Voice Shortcuts (Space+v) ",
                &[
                    ("c", "Join / Leave call"),
                    ("m", "Mute / Unmute mic"),
                    ("d", "Deafen / Undeafen"),
                    ("s", "Screen share"),
                    ("v", "Camera toggle"),
                    ("f", "Fullscreen call stage"),
                    ("Esc", "Close"),
                ],
            )
        } else {
            (
                " Leader (Space) ",
                &[
                    ("Space", "Fuzzy switcher (* = servers)"),
                    ("1", "Toggle Servers rail"),
                    ("2", "Toggle Channels rail"),
                    ("4", "Toggle Members rail"),
                    ("v", "Voice shortcuts"),
                    ("r", "Force redraw"),
                    ("Esc", "Cancel"),
                ],
            )
        };

        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.accent).add_modifier(Modifier::BOLD))
            .title(title);
        let inner = block.inner(area);
        block.render(area, buf);

        for (i, (key, desc)) in entries.iter().enumerate() {
            let y = inner.top() + i as u16;
            if y >= inner.bottom() {
                break;
            }
            let kx = inner.left() + 1;
            let key_label = format!(" {:<5} ", key);
            let next_x = crate::ui::write_str(
                buf,
                inner,
                kx,
                y,
                &key_label,
                Style::default()
                    .fg(Color::White)
                    .bg(Color::Rgb(50, 54, 68))
                    .add_modifier(Modifier::BOLD),
            );
            crate::ui::write_str(
                buf,
                inner,
                next_x + 1,
                y,
                desc,
                Style::default().fg(theme.text).bg(theme.modal_bg),
            );
        }
    }
}
