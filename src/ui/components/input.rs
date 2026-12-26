use crate::state::{AppState, Focus};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::widgets::{Block, BorderType, Borders, Widget};

use unicode_width::UnicodeWidthStr;

/// Middle-truncates a filename to fit within `max_chars` while keeping the extension visible.
pub fn truncate_filename_middle(name: &str, max_chars: usize) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= max_chars {
        return name.to_string();
    }
    if max_chars <= 3 {
        return "…".repeat(max_chars.min(1));
    }
    let ext_chars = match name.rfind('.') {
        Some(dot) if dot > 0 && name.len() - dot <= 6 => name[dot..].chars().count(),
        _ => 0,
    };
    let tail_len = ext_chars.max(4).min(max_chars.saturating_sub(2));
    let head_len = max_chars.saturating_sub(tail_len + 1);
    let head: String = chars[..head_len].iter().collect();
    let tail: String = chars[chars.len() - tail_len..].iter().collect();
    format!("{}…{}", head, tail)
}

/// Formats pending attachments into a single chip line that never exceeds `max_width`
/// and preserves trailing file-size suffixes like `(926 KB)` without clipping.
pub fn format_attachment_chip_line(attachments: &[crate::state::PendingAttachment], max_width: usize) -> String {
    if attachments.is_empty() || max_width == 0 {
        return String::new();
    }
    let prefix = "📎 ";
    let prefix_w = UnicodeWidthStr::width(prefix);
    let avail = max_width.saturating_sub(prefix_w);
    if avail == 0 {
        return "📎".to_string();
    }

    if attachments.len() == 1 {
        let att = &attachments[0];
        let size_suffix = match att.size_bytes {
            Some(b) => format!(" ({})", format_bytes_short(b)),
            None => String::new(),
        };
        let suffix_w = size_suffix.chars().count();
        let name_budget = avail.saturating_sub(suffix_w);
        if name_budget == 0 {
            return format!("{}{}", prefix, size_suffix.trim_start());
        }
        let trunc_name = truncate_filename_middle(&att.filename, name_budget);
        return format!("{}{}{}", prefix, trunc_name, size_suffix);
    }

    let mut joined = String::new();
    for (idx, att) in attachments.iter().enumerate() {
        let piece = if idx > 0 {
            format!(", {}", att.filename)
        } else {
            att.filename.clone()
        };
        if joined.chars().count() + piece.chars().count() <= avail {
            joined.push_str(&piece);
        } else {
            let rem = attachments.len() - idx;
            let more = format!(" (+{} more)", rem);
            let keep = avail.saturating_sub(more.chars().count());
            let head: String = joined.chars().take(keep).collect();
            return format!("{}{}{}", prefix, head.trim_end_matches([',', ' ']), more);
        }
    }
    format!("{}{}", prefix, joined)
}

fn format_bytes_short(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{} KB", (bytes + 512) / 1024)
    } else {
        format!("{} B", bytes)
    }
}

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
            let typing_title = self
                .state
                .active_channel_id
                .as_deref()
                .map(|cid| self.state.active_typers_in_channel(cid))
                .and_then(|typers| match typers.len() {
                    0 => None,
                    1 => Some(format!(" ✎ {} is typing... ", typers[0])),
                    2 => Some(format!(" ✎ {} and {} are typing... ", typers[0], typers[1])),
                    n => Some(format!(" ✎ {} people are typing... ", n)),
                });
            let mut block = Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(border_style)
                .style(ratatui::style::Style::default().bg(surface_bg))
                .title_top(title_top)
                .title_bottom(ratatui::text::Line::from(counter_text).right_aligned());
            if let Some(t) = typing_title {
                block = block.title_bottom(
                    ratatui::text::Line::from(ratatui::text::Span::styled(
                        t,
                        ratatui::style::Style::default()
                            .fg(theme.accent)
                            .add_modifier(ratatui::style::Modifier::ITALIC),
                    ))
                    .left_aligned(),
                );
            }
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
            // Reserve 1 cell of right padding so text/sizes never collide with │ border
            let chip_max_w = inner.width.saturating_sub(1) as usize;
            let chip_str = format_attachment_chip_line(&self.state.pending_attachments, chip_max_w);
            let chip_area = Rect {
                x: inner.left(),
                y: input_y,
                width: inner.width.saturating_sub(1),
                height: 1,
            };
            crate::ui::write_str(
                buf,
                chip_area,
                chip_area.left(),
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
