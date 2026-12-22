use crate::state::{AppState, Focus};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::widgets::{Block, BorderType, Borders, Widget};

pub struct MessageInput<'a> {
    state: &'a AppState,
}

impl<'a> MessageInput<'a> {
    pub fn new(state: &'a AppState) -> Self {
        Self { state }
    }
}

impl<'a> Widget for MessageInput<'a> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 {
            return;
        }

        let is_focused = self.state.focus == Focus::Input;
        let theme = &self.state.theme;
        let borderless = area.width < 24 || area.height < 3;
        let active_acc_id = self.state.account_for_active_channel();
        let multi_account = self.state.config.accounts.len() > 1;
        let acc_color = self.state.account_accent_color(active_acc_id);
        let acc_label = self
            .state
            .config
            .accounts
            .iter()
            .find(|a| a.id == active_acc_id)
            .map(|a| a.label.as_str())
            .unwrap_or(active_acc_id);

        let (ch_prefix, ch_name) = if let Some(ch) = self.state.active_channel() {
            if ch.channel_type == "DirectMessage" {
                let peer_name = self
                    .state
                    .dm_peer_for_channel(ch)
                    .map(|u| u.name().to_string())
                    .or_else(|| {
                        self.state.dm_peer_id_for_channel(ch)
                    })
                    .unwrap_or_else(|| "DM".to_string());
                ("@", peer_name)
            } else {
                let acc_id = self.state.account_for_channel(&ch.id);
                let cur_uid = self.state.current_user_for_account(acc_id).map(|u| u.id.as_str());
                ("#", ch.display_name(&self.state.users, cur_uid))
            }
        } else {
            ("#", "chat".to_string())
        };
        let placeholder = if area.width < 24 {
            format!("> {}{}", ch_prefix, ch_name)
        } else {
            format!("Message {}{}... (Enter to send)", ch_prefix, ch_name)
        };

        let surface_bg = if theme.bg == Color::Reset {
            Color::Reset
        } else {
            Color::Rgb(32, 34, 37)
        };
        let border_style = if is_focused {
            ratatui::style::Style::default().fg(if multi_account { acc_color } else { theme.accent })
        } else {
            ratatui::style::Style::default().fg(theme.border_unfocused)
        };

        let inner = if borderless {
            area
        } else {
            let char_count = self.state.input_buffer.chars().count();
            let counter_text = format!(" {}/2000 ", char_count);
            let title_top = if multi_account {
                if is_focused {
                    format!(" ✎ Message → {} ", acc_label)
                } else {
                    format!(" → {} ", acc_label)
                }
            } else if is_focused {
                " ✎ Message ".to_string()
            } else {
                String::new()
            };
            let block = Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(border_style)
                .style(ratatui::style::Style::default().bg(surface_bg))
                .title_top(title_top)
                .title_bottom(ratatui::text::Line::from(counter_text).right_aligned());
            let inner = block.inner(area);
            block.render(area, buf);
            inner
        };

        if inner.height < 1 || inner.width < 1 {
            return;
        }

        // Fill inner background with subtle dark surface
        for y in inner.top()..inner.bottom() {
            for x in inner.left()..inner.right() {
                buf[(x, y)]
                    .set_char(' ')
                    .set_bg(surface_bg);
            }
        }

        let has_attachments = !self.state.pending_attachments.is_empty();
        let mut input_y = inner.top();

        if has_attachments && inner.height >= 2 {
            let mut chip_str = String::from("📎 ");
            for (idx, att) in self.state.pending_attachments.iter().enumerate() {
                if idx > 0 {
                    chip_str.push_str(", ");
                }
                chip_str.push_str(&att.filename);
            }
            crate::ui::write_str(
                buf,
                inner,
                inner.left(),
                input_y,
                &chip_str,
                ratatui::style::Style::default().fg(Color::Rgb(100, 200, 255)),
            );
            input_y += 1;
        }

        if input_y >= inner.bottom() {
            return;
        }

        let start_x = inner.left();
        let max_w = inner.width as usize;

        if self.state.input_buffer.is_empty() {
            if !is_focused {
                crate::ui::write_str(
                    buf,
                    inner,
                    start_x,
                    input_y,
                    &placeholder,
                    ratatui::style::Style::default().fg(theme.muted),
                );
            } else {
                crate::ui::put_cell(
                    buf,
                    inner,
                    start_x,
                    input_y,
                    ' ',
                    ratatui::style::Style::default().bg(Color::White).fg(Color::Black),
                );
                if borderless && inner.width >= 5 {
                    crate::ui::write_str(
                        buf,
                        inner,
                        start_x + 1,
                        input_y,
                        &format!(" {}{}", ch_prefix, ch_name),
                        ratatui::style::Style::default().fg(theme.muted),
                    );
                }
            }
        } else {
            let buffer = &self.state.input_buffer;
            let cursor_pos = self.state.input_cursor;

            let offset = if cursor_pos >= max_w {
                cursor_pos.saturating_sub(max_w) + 1
            } else {
                0
            };

            let chars: Vec<char> = buffer.chars().collect();
            let mut cur_col = start_x;

            for (idx, &ch) in chars.iter().enumerate().skip(offset) {
                if cur_col >= inner.right() {
                    break;
                }
                let is_cursor = is_focused && idx == cursor_pos;
                let style = if is_cursor {
                    ratatui::style::Style::default().bg(Color::White).fg(Color::Black)
                } else {
                    ratatui::style::Style::default().fg(Color::White)
                };
                crate::ui::put_cell(buf, inner, cur_col, input_y, ch, style);
                cur_col += 1;
            }

            if is_focused && cursor_pos == chars.len() && cur_col < inner.right() {
                crate::ui::put_cell(
                    buf,
                    inner,
                    cur_col,
                    input_y,
                    ' ',
                    ratatui::style::Style::default().bg(Color::White).fg(Color::Black),
                );
            }
        }
    }
}
