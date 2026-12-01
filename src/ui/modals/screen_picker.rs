use crate::state::{AppState, ScreenPickerMode};
use crate::ui::theme::Theme;
use crate::voice::screen::camera_device_label;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Widget};

pub struct ScreenPickerModal<'a> {
    pub state: &'a AppState,
}

impl<'a> ScreenPickerModal<'a> {
    pub fn new(state: &'a AppState) -> Self {
        Self { state }
    }
}

impl<'a> Widget for ScreenPickerModal<'a> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if !self.state.show_screen_picker_modal || area.width == 0 || area.height == 0 {
            return;
        }

        let theme = Theme::from_config(&self.state.config.theme);
        Clear.render(area, buf);

        let is_camera = self.state.screen_picker_mode == ScreenPickerMode::Camera;
        let title = if is_camera {
            " Select Camera Source "
        } else {
            " 🖥 Select Screen Share Source "
        };

        let block = Block::default()
            .title(title)
            .title_style(Style::default().fg(theme.primary).add_modifier(Modifier::BOLD))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.accent))
            .style(Style::default().bg(theme.sidebar_bg));
        let inner = block.inner(area);
        block.render(area, buf);

        if inner.width < 4 || inner.height < 2 {
            return;
        }

        let start_x = inner.left() + 1;
        let mut cur_y = inner.top();
        let footer_y = inner.bottom().saturating_sub(1);

        let empty_msg = if is_camera {
            "No V4L2 capture devices found"
        } else {
            "No capture sources available"
        };

        let total_items = if is_camera {
            self.state.camera_picker_targets.len()
        } else {
            self.state.screen_picker_targets.len()
        };

        if total_items == 0 {
            crate::ui::write_str(
                buf,
                inner,
                start_x,
                cur_y,
                empty_msg,
                Style::default().fg(theme.muted),
            );
        } else {
            let max_rows = footer_y.saturating_sub(cur_y) as usize;
            let sel = self.state.screen_picker_selected.min(total_items - 1);
            let scroll = if max_rows > 0 && sel >= max_rows {
                sel + 1 - max_rows
            } else {
                0
            };

            if is_camera {
                for (idx, dev) in self
                    .state
                    .camera_picker_targets
                    .iter()
                    .enumerate()
                    .skip(scroll)
                    .take(max_rows)
                {
                    let is_sel = idx == sel;
                    let row_style = if is_sel {
                        Style::default()
                            .fg(Color::Black)
                            .bg(theme.primary)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(theme.text).bg(theme.sidebar_bg)
                    };
                    for x in inner.left()..inner.right() {
                        crate::ui::put_cell(buf, inner, x, cur_y, ' ', row_style);
                    }
                    let prefix = if is_sel { "▸ " } else { "  " };
                    let line = format!("{}{}", prefix, camera_device_label(dev));
                    crate::ui::write_str(buf, inner, start_x, cur_y, &line, row_style);
                    cur_y += 1;
                    if cur_y >= footer_y {
                        break;
                    }
                }
            } else {
                for (idx, target) in self
                    .state
                    .screen_picker_targets
                    .iter()
                    .enumerate()
                    .skip(scroll)
                    .take(max_rows)
                {
                    let is_sel = idx == sel;
                    let row_style = if is_sel {
                        Style::default()
                            .fg(Color::Black)
                            .bg(theme.primary)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(theme.text).bg(theme.sidebar_bg)
                    };
                    for x in inner.left()..inner.right() {
                        crate::ui::put_cell(buf, inner, x, cur_y, ' ', row_style);
                    }
                    let prefix = if is_sel { "▸ " } else { "  " };
                    let line = format!("{}{}", prefix, target.label);
                    crate::ui::write_str(buf, inner, start_x, cur_y, &line, row_style);
                    cur_y += 1;
                    if cur_y >= footer_y {
                        break;
                    }
                }
            }
        }

        if footer_y >= inner.top() && footer_y < inner.bottom() {
            let footer_text = if is_camera {
                "[↑/↓ or j/k] Select   [Enter] Start Camera   [Esc] Cancel"
            } else {
                "[↑/↓ or j/k] Select   [Enter] Share   [Esc] Cancel"
            };
            crate::ui::write_str(
                buf,
                inner,
                start_x,
                footer_y,
                footer_text,
                Style::default().fg(theme.muted),
            );
        }
    }
}
