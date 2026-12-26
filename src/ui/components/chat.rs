use crate::api::models::ulid_timestamp;
use crate::state::{AppState, Focus};
use crate::ui::markdown::MarkdownParser;
use chrono::{Datelike, Local};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Widget};

/// Resolves `:ULID:` custom emojis using `emoji_cache` **before** flattening newlines
/// and truncating to `max_chars`, so tokens near the truncation boundary never get
/// sliced into partial raw ULIDs.
pub fn format_reply_preview_snippet(
    raw: &str,
    emoji_cache: &std::collections::HashMap<String, String>,
    max_chars: usize,
) -> (String, Vec<String>) {
    let (resolved, missing) = crate::state::resolve_custom_emojis_in_text(raw, emoji_cache);
    let single_line = resolved
        .replace(['\r', '\n'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let chars: Vec<char> = single_line.chars().collect();
    let snippet = if chars.len() <= max_chars || max_chars == 0 {
        single_line
    } else if max_chars == 1 {
        "…".to_string()
    } else {
        let mut s: String = chars[..max_chars - 1].iter().collect();
        s.push('…');
        s
    };
    (snippet, missing)
}

/// Unicode-width-aware word wrapper that preserves per-character `Style` and
/// hard-breaks overly long unbroken tokens (URLs, raw ULIDs) so lines never
/// overflow `max_width` or clip into the right-hand `│` divider.
pub fn wrap_styled_line(
    line: &Line<'static>,
    max_width: usize,
    cont_indent: &str,
) -> Vec<Line<'static>> {
    use unicode_width::UnicodeWidthChar;

    if max_width == 0 {
        return vec![line.clone()];
    }

    let total_w: usize = line
        .spans
        .iter()
        .flat_map(|s| s.content.chars())
        .map(|c| c.width().unwrap_or(0))
        .sum();
    if total_w <= max_width {
        return vec![line.clone()];
    }

    // Flatten spans into (char, Style) pairs
    let mut cells: Vec<(char, Style)> = Vec::new();
    for sp in &line.spans {
        for ch in sp.content.chars() {
            cells.push((ch, sp.style));
        }
    }

    let indent_chars: Vec<(char, Style)> = cont_indent
        .chars()
        .map(|c| (c, Style::default()))
        .collect();
    let indent_w: usize = cont_indent
        .chars()
        .map(|c| c.width().unwrap_or(0))
        .sum();
    let usable_indent = indent_w < max_width.saturating_sub(4);

    let push_cells_as_line = |out: &mut Vec<Line<'static>>, row: &[(char, Style)]| {
        let mut spans: Vec<Span<'static>> = Vec::new();
        for &(ch, style) in row {
            if let Some(last) = spans.last_mut() {
                if last.style == style {
                    last.content.to_mut().push(ch);
                    continue;
                }
            }
            spans.push(Span::styled(ch.to_string(), style));
        }
        out.push(Line::from(spans));
    };

    let mut out: Vec<Line<'static>> = Vec::new();
    let mut cur: Vec<(char, Style)> = Vec::new();
    let mut cur_w: usize = 0;
    let mut i = 0;

    while i < cells.len() {
        // Measure next run (either whitespace or non-whitespace word)
        let is_ws = cells[i].0.is_whitespace();
        let mut j = i;
        while j < cells.len() && cells[j].0.is_whitespace() == is_ws {
            j += 1;
        }
        let run = &cells[i..j];
        let run_w: usize = run.iter().map(|(c, _)| c.width().unwrap_or(0)).sum();

        if cur_w + run_w <= max_width {
            cur.extend_from_slice(run);
            cur_w += run_w;
        } else if is_ws {
            // Break cleanly at whitespace without carrying leading spaces onto the next line
            push_cells_as_line(&mut out, &cur);
            cur.clear();
            cur_w = 0;
            if usable_indent {
                cur.extend_from_slice(&indent_chars);
                cur_w = indent_w;
            }
        } else {
            // Word doesn't fit on current line
            let has_non_indent_content = if out.is_empty() {
                !cur.is_empty() && cur.iter().any(|(c, _)| !c.is_whitespace())
            } else {
                cur_w > indent_w
            };
            if has_non_indent_content {
                push_cells_as_line(&mut out, &cur);
                cur.clear();
                cur_w = 0;
                if usable_indent {
                    cur.extend_from_slice(&indent_chars);
                    cur_w = indent_w;
                }
            }
            // If word still exceeds line width, hard-break character by character
            for &(ch, st) in run {
                let cw = ch.width().unwrap_or(0);
                if cur_w + cw > max_width && cur_w > (if usable_indent && !out.is_empty() { indent_w } else { 0 }) {
                    push_cells_as_line(&mut out, &cur);
                    cur.clear();
                    cur_w = 0;
                    if usable_indent {
                        cur.extend_from_slice(&indent_chars);
                        cur_w = indent_w;
                    }
                }
                cur.push((ch, st));
                cur_w += cw;
            }
        }
        i = j;
    }

    if !cur.is_empty() {
        push_cells_as_line(&mut out, &cur);
    }
    if out.is_empty() {
        out.push(Line::from(String::new()));
    }
    out
}

pub struct ChatFeed<'a> {
    state: &'a mut AppState,
}

impl<'a> ChatFeed<'a> {
    pub fn new(state: &'a mut AppState) -> Self {
        Self { state }
    }
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{} B", bytes)
    }
}

fn format_ulid_time(id: &str) -> String {
    if let Some(utc) = ulid_timestamp(id) {
        let local = utc.with_timezone(&Local);
        let now = Local::now();
        if local.year() == now.year() && local.ordinal() == now.ordinal() {
            local.format("%H:%M").to_string()
        } else {
            local.format("%d/%m %H:%M").to_string()
        }
    } else {
        "--:--".to_string()
    }
}

fn format_system_event(system: &serde_json::Value) -> String {
    let event_type = system.get("type").and_then(|t| t.as_str()).unwrap_or("");
    match event_type {
        "user_added" => {
            let u = system.get("user").and_then(|v| v.as_str()).unwrap_or("someone");
            format!("→ User {} was added to the channel", u)
        }
        "user_remove" => {
            let u = system.get("user").and_then(|v| v.as_str()).unwrap_or("someone");
            format!("← User {} was removed from the channel", u)
        }
        "user_joined" => {
            let u = system.get("id").or_else(|| system.get("user")).and_then(|v| v.as_str()).unwrap_or("someone");
            format!("→ User {} joined the server", u)
        }
        "user_left" => {
            let u = system.get("id").or_else(|| system.get("user")).and_then(|v| v.as_str()).unwrap_or("someone");
            format!("← User {} left the server", u)
        }
        "user_kicked" => {
            let u = system.get("id").or_else(|| system.get("user")).and_then(|v| v.as_str()).unwrap_or("someone");
            format!("🔨 User {} was kicked", u)
        }
        "user_banned" => {
            let u = system.get("id").or_else(|| system.get("user")).and_then(|v| v.as_str()).unwrap_or("someone");
            format!("⛔ User {} was banned", u)
        }
        "channel_renamed" => {
            let name = system.get("name").and_then(|v| v.as_str()).unwrap_or("channel");
            format!("✏️ Channel renamed to #{}", name)
        }
        "channel_description_changed" => "📝 Channel description updated".to_string(),
        "channel_icon_changed" => "🖼️ Channel icon updated".to_string(),
        "call_started" => "📞 Call started in channel".to_string(),
        other => {
            if !other.is_empty() {
                format!("ℹ️ System event: {}", other)
            } else {
                "ℹ️ System notice".to_string()
            }
        }
    }
}

enum ChatRenderItem {
    Line(Line<'static>),
    AuthorHeader {
        spans: Vec<Span<'static>>,
        author_id: String,
    },
    ImageAttachment {
        key: String,
        badge: String,
        render_cols: u16,
        render_rows: u16,
    },
}

impl<'a> Widget for ChatFeed<'a> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 {
            return;
        }

        let is_focused = self.state.focus == Focus::Chat;
        let theme = self.state.theme.clone();
        let parser = MarkdownParser::default();
        let is_compact = area.width < 24 || area.height < 8;

        // Detect chat panel height change — if the visible area height shifted,
        // any Kitty graphics from the previous layout may have ghosted into view.
        let was_height_changed = area.height != self.state.last_chat_area_height;
        if was_height_changed {
            if let Some(cache) = self.state.image_cache.as_mut() {
                cache.remove_matching("attachment_");
            }
        }
        self.state.last_chat_area_height = area.height;

        // Fill background
        for y in area.top()..area.bottom() {
            for x in area.left()..area.right() {
                buf[(x, y)]
                    .set_char(' ')
                    .set_bg(theme.bg);
            }
        }

        // Draw border if focused (non-compact only; Borders::NONE is a no-op anyway)
        if is_focused && !is_compact {
            let block = Block::default()
                .borders(Borders::NONE)
                .border_style(theme.focused_border_style(is_focused));
            block.render(area, buf);
        }

        if area.width < 2 || area.height < 1 {
            return;
        }

        let pad_x: u16 = if is_compact && area.width <= 14 { 0 } else { 1 };
        let line_x = area.left() + pad_x;
        let max_line_w = area.width.saturating_sub(pad_x.saturating_mul(2));

        let channel_id = match &self.state.active_channel_id {
            Some(cid) => cid,
            None => {
                let msg = if is_compact { "No ch" } else { "No channel selected. Select a channel from the left sidebar." };
                let y = area.top() + if area.height >= 4 { 1 } else { 0 };
                if y < area.bottom() && max_line_w > 0 {
                    buf.set_line(line_x, y, &Line::from(Span::styled(msg, Style::default().fg(theme.muted))), max_line_w);
                }
                return;
            }
        };

        let messages = self.state.messages.get(channel_id);
        let empty_vec = Vec::new();
        let msgs = messages.unwrap_or(&empty_vec);

        if msgs.is_empty() {
            let ch_name = self.state.active_channel().map(|c| c.display_name(&self.state.users, self.state.current_user.as_ref().map(|u| u.id.as_str()))).unwrap_or_else(|| "this channel".to_string());
            let y1 = area.top() + if area.height >= 4 { 1 } else { 0 };
            if y1 < area.bottom() && max_line_w > 0 {
                let title = if is_compact { format!("#{}", ch_name) } else { format!("Welcome to #{}!", ch_name) };
                buf.set_line(
                    line_x,
                    y1,
                    &Line::from(Span::styled(title, Style::default().fg(Color::White).add_modifier(Modifier::BOLD))),
                    max_line_w,
                );
            }
            let y2 = y1 + 1;
            if y2 < area.bottom() && max_line_w > 0 {
                let sub = if is_compact { "No msgs" } else { "This is the start of the channel history. Send a message below to begin chatting!" };
                let sub_rect = Rect {
                    x: line_x,
                    y: y2,
                    width: max_line_w,
                    height: area.bottom().saturating_sub(y2),
                };
                ratatui::widgets::Paragraph::new(sub)
                    .style(Style::default().fg(theme.muted))
                    .wrap(ratatui::widgets::Wrap { trim: true })
                    .render(sub_rect, buf);
            }
            return;
        }

        // Pre-render all messages into formatted items
        let mut rendered_items: Vec<ChatRenderItem> = Vec::new();
        let mut prev_author: Option<String> = None;
        let mut prev_ts_ms: Option<u64> = None;

        let active_ch_opt = self.state.active_channel().cloned();
        let active_acc_for_ch = self.state.account_for_active_channel().to_string();
        let cur_uid_for_ch = self
            .state
            .current_user_for_account(&active_acc_for_ch)
            .map(|u| u.id.clone());
        let last_self_msg_id = cur_uid_for_ch.as_ref().and_then(|uid| {
            msgs.iter()
                .rev()
                .find(|m| &m.author == uid)
                .map(|m| m.id.clone())
        });

        for msg in msgs {
            let has_content = msg.content.as_ref().map(|c| !c.trim().is_empty()).unwrap_or(false);
            let has_attachments = msg.attachments.as_ref().map(|a| !a.is_empty()).unwrap_or(false);
            let has_embeds = msg.embeds.as_ref().map(|e| !e.is_empty()).unwrap_or(false);
            let is_system = msg.author == "00000000000000000000000000" || msg.system.is_some();

            // Skip rendering completely empty ghost messages
            if !has_content && !has_attachments && !has_embeds && !is_system {
                continue;
            }

            let time_str = format_ulid_time(&msg.id);
            let msg_ts_ms = crate::api::models::ulid_timestamp(&msg.id)
                .map(|dt| dt.timestamp_millis().max(0) as u64);

            // Handle system messages specially with subtle muted rule
            if is_system {
                prev_author = None;
                prev_ts_ms = None;
                let notice = if let Some(ref sys) = msg.system {
                    format_system_event(sys)
                } else if let Some(ref c) = msg.content {
                    c.clone()
                } else {
                    "ℹ️ System event".to_string()
                };

                let sys_spans = vec![
                    Span::styled("─── ", Style::default().fg(Color::Rgb(62, 65, 74))),
                    Span::styled(
                        format!("{} • {}", notice, time_str),
                        Style::default().fg(Color::Rgb(150, 155, 170)),
                    ),
                    Span::styled(" ───", Style::default().fg(Color::Rgb(62, 65, 74))),
                ];
                rendered_items.push(ChatRenderItem::Line(Line::from(sys_spans)));
                rendered_items.push(ChatRenderItem::Line(Line::from(String::new())));
                continue;
            }

            // Consecutive message grouping: same author within 5 minutes (when not compact_mode)
            let is_grouped = !is_compact
                && msg.masquerade.is_none()
                && prev_author.as_deref() == Some(msg.author.as_str())
                && match (prev_ts_ms, msg_ts_ms) {
                    (Some(p), Some(c)) => c.saturating_sub(p) <= 5 * 60 * 1000,
                    _ => false,
                };

            prev_author = Some(msg.author.clone());
            prev_ts_ms = msg_ts_ms;

            let msg_acc = self.state.account_for_channel(&msg.channel).to_string();

            // 0. Reply previews (resolved with account-scoped custom emojis BEFORE flattening/truncation)
            if let Some(ref reply_ids) = msg.replies {
                if !reply_ids.is_empty() {
                    let preview_budget = (max_line_w as usize).saturating_sub(if is_compact { 10 } else { 14 }).max(12);
                    for rid in reply_ids.iter().take(2) {
                        let (r_author, r_snippet) = if let Some(ref_msg) = msgs.iter().find(|m| &m.id == rid) {
                            let r_user = self.state.resolve_user(&ref_msg.author).cloned();
                            let a_name = if let Some(ref m) = ref_msg.masquerade {
                                m.name.clone().unwrap_or_else(|| "Anonymous".to_string())
                            } else if let Some(ref u) = r_user {
                                u.name().to_string()
                            } else {
                                format!("User {}", &ref_msg.author[..ref_msg.author.len().min(6)])
                            };
                            let raw_reply = ref_msg.content.as_deref().unwrap_or("");
                            let snippet = if raw_reply.trim().is_empty() {
                                if ref_msg.attachments.as_ref().map(|a| !a.is_empty()).unwrap_or(false) {
                                    "[attachment]".to_string()
                                } else {
                                    "(empty message)".to_string()
                                }
                            } else {
                                let (with_mentions, _missing_uids) =
                                    self.state.resolve_user_mentions_for_channel(
                                        &msg_acc,
                                        &msg.channel,
                                        raw_reply,
                                    );
                                let (sn, missing_eids) = format_reply_preview_snippet(
                                    &with_mentions,
                                    self.state.emoji_cache_for_account(&msg_acc),
                                    preview_budget,
                                );
                                for eid in missing_eids {
                                    self.state.enqueue_emoji_fetch(&msg_acc, &eid);
                                }
                                sn
                            };
                            (a_name, snippet)
                        } else {
                            ("Reply".to_string(), "Original message unavailable".to_string())
                        };
                        let leader = if is_compact { " ↪ " } else { "    ╭─ " };
                        rendered_items.push(ChatRenderItem::Line(Line::from(vec![
                            Span::styled(leader, Style::default().fg(Color::Rgb(85, 88, 100))),
                            Span::styled(
                                format!("@{}: ", r_author),
                                Style::default().fg(theme.accent).add_modifier(Modifier::BOLD),
                            ),
                            Span::styled(
                                r_snippet,
                                Style::default().fg(theme.muted).add_modifier(Modifier::ITALIC),
                            ),
                        ])));
                    }
                }
            }

            if !is_grouped {
                // 1. Author header line (resolved from cache or fetched asynchronously)
                let user = self.state.resolve_user(&msg.author).cloned();
                let author_name = if let Some(ref m) = msg.masquerade {
                    m.name.clone().unwrap_or_else(|| "Anonymous".to_string())
                } else if let Some(ref u) = user {
                    u.name().to_string()
                } else {
                    format!("User {}", &msg.author[..msg.author.len().min(6)])
                };

                let author_color = theme.role_color(&msg.author);

                let mut header_spans = if is_compact {
                    vec![Span::styled(author_name, Style::default().fg(author_color).add_modifier(Modifier::BOLD))]
                } else {
                    vec![
                        Span::styled(format!("[{}] ", time_str), Style::default().fg(Color::Rgb(95, 98, 110))),
                        Span::styled(author_name, Style::default().fg(author_color).add_modifier(Modifier::BOLD)),
                    ]
                };

                // Bot badge
                if !is_compact {
                    if let Some(ref u) = user {
                        if u.bot.is_some() {
                            header_spans.push(Span::styled(" BOT", Style::default().fg(Color::White).bg(theme.accent).add_modifier(Modifier::BOLD)));
                        }
                    }
                }

                rendered_items.push(ChatRenderItem::AuthorHeader {
                    spans: header_spans,
                    author_id: msg.author.clone(),
                });
            }

            // 2. Content lines (resolve <@ULID> user mentions & :ULID: custom emojis, then wrap to inner width)
            let content = msg.content.as_deref().unwrap_or("");
            if !content.trim().is_empty() {
                let (with_mentions, _missing_uids) =
                    self.state.resolve_user_mentions_for_channel(&msg_acc, &msg.channel, content);
                let (resolved_content, uncached_emojis) =
                    self.state.resolve_custom_emojis_for_account(&msg_acc, &with_mentions);
                for eid in uncached_emojis {
                    self.state.enqueue_emoji_fetch(&msg_acc, &eid);
                }
                let content_lines = parser.parse_message(&resolved_content);
                let indent = if is_compact { " " } else { "    " };
                for mut cl in content_lines {
                    let mut prefixed = vec![Span::styled(indent, Style::default())];
                    prefixed.append(&mut cl.spans);
                    let wrapped = wrap_styled_line(
                        &Line::from(prefixed),
                        max_line_w as usize,
                        indent,
                    );
                    for wl in wrapped {
                        rendered_items.push(ChatRenderItem::Line(wl));
                    }
                }
            }

            // 3. Attachments & Images
            if let Some(ref attachments) = msg.attachments {
                for att in attachments {
                    let name = att.filename.as_deref().unwrap_or("file");
                    let size_str = att.size.map(format_bytes).unwrap_or_else(|| "unknown size".to_string());
                    let prefix_str = if is_compact { " 📎 " } else { "    📎 " };
                    let suffix_str = format!(" ({})", size_str);
                    // Reserve >= 1 cell right padding so size suffix never clips into │ border
                    let max_badge_w = (max_line_w as usize).saturating_sub(1);
                    let fixed_w = unicode_width::UnicodeWidthStr::width(prefix_str) + suffix_str.chars().count();
                    let name_budget = max_badge_w.saturating_sub(fixed_w).max(4);
                    let disp_name = crate::ui::components::input::truncate_filename_middle(name, name_budget);
                    let badge = format!("{}{}{}", prefix_str, disp_name, suffix_str);

                    // Check if attachment is an image
                    let is_image = att.content_type.as_deref().map(|c| c.starts_with("image/")).unwrap_or(false)
                        || att.metadata.as_ref().and_then(|m| m.file_type.as_deref()) == Some("Image")
                        || name.ends_with(".png")
                        || name.ends_with(".jpg")
                        || name.ends_with(".jpeg")
                        || name.ends_with(".webp")
                        || name.ends_with(".gif");

                    if is_image {
                        let msg_acc = self.state.account_for_channel(&msg.channel).to_string();
                        let key = crate::state::AppState::scoped_image_key(&msg_acc, "attachment", &att.id);
                        let url = self.state.attachment_image_url_in_account(&msg_acc, &att.id);
                        let mut is_cached = false;
                        if let Some(ref mut cache) = self.state.image_cache {
                            if cache.contains(&key) {
                                is_cached = true;
                            } else if !cache.is_pending(&key) {
                                cache.mark_pending(key.clone());
                                if let Some(ref tx) = self.state.image_fetch_tx {
                                    let _ = tx.send((key.clone(), url));
                                }
                            }
                        }

                        if is_cached {
                            let (font_w, font_h) = self
                                .state
                                .image_cache
                                .as_ref()
                                .map(|c| c.font_size())
                                .unwrap_or((8, 16));
                            let (dw, dh) = self
                                .state
                                .image_cache
                                .as_ref()
                                .and_then(|c| c.dimensions(&key))
                                .unwrap_or((560, 320));
                            let msg_left = if is_compact { area.left() } else { area.left() + 4 };
                            let right_limit = area.right().saturating_sub(2);
                            let inner_width = right_limit.saturating_sub(msg_left);
                            let max_cols = inner_width.saturating_sub(2).min(56).max(1);
                            let max_rows = 14u16;
                            let (render_cols, render_rows) =
                                crate::ui::images::fit_image_to_cells(dw, dh, max_cols, max_rows, font_w, font_h);
                            rendered_items.push(ChatRenderItem::ImageAttachment {
                                key: key.clone(),
                                badge: badge.clone(),
                                render_cols,
                                render_rows,
                            });
                        } else {
                            rendered_items.push(ChatRenderItem::Line(Line::from(vec![
                                Span::styled(badge.clone(), Style::default().fg(Color::Rgb(100, 200, 255)).add_modifier(Modifier::BOLD)),
                            ])));
                            rendered_items.push(ChatRenderItem::Line(Line::from(vec![
                                Span::styled("    [🖼️ Loading image...]", Style::default().fg(Color::Rgb(140, 140, 150)).add_modifier(Modifier::ITALIC)),
                            ])));
                        }
                    } else {
                        rendered_items.push(ChatRenderItem::Line(Line::from(vec![
                            Span::styled(badge, Style::default().fg(Color::Rgb(100, 200, 255)).add_modifier(Modifier::BOLD)),
                        ])));
                    }
                }
            }

            // 4. Embeds
            if let Some(ref embeds) = msg.embeds {
                for emb in embeds {
                    let title = emb.get("title").and_then(|t| t.as_str()).unwrap_or("Embed").to_string();
                    let url = emb.get("url").and_then(|u| u.as_str()).unwrap_or("").to_string();
                    let desc = emb.get("description").and_then(|d| d.as_str()).unwrap_or("").to_string();
                    let mut embed_spans = vec![
                        Span::styled("    ┌ ", Style::default().fg(Color::Rgb(120, 120, 150))),
                        Span::styled(title, Style::default().fg(Color::Rgb(220, 220, 255)).add_modifier(Modifier::BOLD)),
                    ];
                    if !url.is_empty() {
                        embed_spans.push(Span::styled(format!(" ({})", url), Style::default().fg(Color::Rgb(100, 150, 240))));
                    }
                    rendered_items.push(ChatRenderItem::Line(Line::from(embed_spans)));
                    if !desc.is_empty() {
                        rendered_items.push(ChatRenderItem::Line(Line::from(vec![
                            Span::styled("    │ ", Style::default().fg(Color::Rgb(120, 120, 150))),
                            Span::styled(desc, Style::default().fg(Color::Rgb(180, 180, 190))),
                        ])));
                    }
                }
            }

            // 5. Reactions (resolve bare ULID custom emojis via account-scoped cache & wrap pills cleanly)
            if let Some(ref reactions) = msg.reactions {
                if !reactions.is_empty() {
                    use unicode_width::UnicodeWidthStr;

                    let emoji_map = self.state.emoji_cache_for_account(&msg_acc);
                    let rx_indent = if is_compact { " " } else { "    " };
                    let rx_indent_w = UnicodeWidthStr::width(rx_indent);
                    let max_rx_w = (max_line_w as usize).max(rx_indent_w + 1);
                    let mut rx_spans = vec![Span::styled(rx_indent, Style::default())];
                    let mut cur_rx_w = rx_indent_w;

                    for (emoji, uids) in reactions {
                        let disp = if crate::state::is_ulid(emoji) {
                            if let Some(name) = emoji_map.get(emoji) {
                                format!(":{}:", name)
                            } else {
                                self.state.enqueue_emoji_fetch(&msg_acc, emoji);
                                emoji.clone()
                            }
                        } else {
                            emoji.clone()
                        };
                        let rx_str = format!(" [ {} {} ] ", disp, uids.len());
                        let pill_w = UnicodeWidthStr::width(rx_str.as_str());
                        if cur_rx_w > rx_indent_w && cur_rx_w + pill_w > max_rx_w {
                            rendered_items.push(ChatRenderItem::Line(Line::from(rx_spans)));
                            rx_spans = vec![Span::styled(rx_indent, Style::default())];
                            cur_rx_w = rx_indent_w;
                        }
                        if rx_indent_w + pill_w > max_rx_w {
                            let pill_line = Line::from(vec![
                                Span::styled(rx_indent, Style::default()),
                                Span::styled(
                                    rx_str,
                                    Style::default().fg(Color::White).bg(Color::Rgb(40, 40, 50)),
                                ),
                            ]);
                            for wl in wrap_styled_line(&pill_line, max_rx_w, rx_indent) {
                                rendered_items.push(ChatRenderItem::Line(wl));
                            }
                            rx_spans = vec![Span::styled(rx_indent, Style::default())];
                            cur_rx_w = rx_indent_w;
                        } else {
                            rx_spans.push(Span::styled(
                                rx_str,
                                Style::default().fg(Color::White).bg(Color::Rgb(40, 40, 50)),
                            ));
                            cur_rx_w += pill_w;
                        }
                    }
                    if rx_spans.len() > 1 {
                        rendered_items.push(ChatRenderItem::Line(Line::from(rx_spans)));
                    }
                }
            }

            // 6. Subtle "Viewed (probably)" indicator on the latest self-sent DM message
            if last_self_msg_id.as_deref() == Some(msg.id.as_str()) {
                if let Some(ref ch) = active_ch_opt {
                    if self.state.is_dm_message_probably_viewed(ch, msg, msgs) {
                        let indent = if is_compact { " " } else { "    " };
                        rendered_items.push(ChatRenderItem::Line(Line::from(vec![
                            Span::styled(
                                format!("{}✓ Viewed (probably)", indent),
                                Style::default()
                                    .fg(Color::Rgb(110, 120, 138))
                                    .add_modifier(Modifier::ITALIC),
                            ),
                        ])));
                    }
                }
            }

            // Message separator spacing (skipped in compact/dense chat mode)
            if !self.state.config.compact_mode {
                rendered_items.push(ChatRenderItem::Line(Line::from(String::new())));
            }
        }

        // Expand items to lines count for scrolling calculation
        struct PositionedItem<'b> {
            y_offset: usize,
            height: usize,
            item: &'b ChatRenderItem,
        }

        let mut positioned_items = Vec::new();
        let mut total_lines = 0;
        for item in &rendered_items {
            let h = match item {
                ChatRenderItem::Line(_) => 1,
                ChatRenderItem::AuthorHeader { .. } => 1,
                ChatRenderItem::ImageAttachment { render_rows, .. } => *render_rows as usize + 1, // image + badge line
            };
            positioned_items.push(PositionedItem {
                y_offset: total_lines,
                height: h,
                item,
            });
            total_lines += h;
        }

        let visible_height = area.height as usize;
        let offset = self.state.chat_scroll_offset.min(total_lines.saturating_sub(visible_height));
        let view_start = total_lines.saturating_sub(offset + visible_height);
        let view_end = total_lines.saturating_sub(offset);

        for pos in &positioned_items {
            let item_top = pos.y_offset;
            let item_bottom = pos.y_offset + pos.height;

            // Check if item overlaps viewport [view_start, view_end)
            if item_bottom <= view_start || item_top >= view_end {
                continue;
            }

            match pos.item {
                ChatRenderItem::Line(line) => {
                    let screen_y = area.top() + (item_top.saturating_sub(view_start)) as u16;
                    if screen_y < area.bottom() && max_line_w > 0 {
                        buf.set_line(line_x, screen_y, line, max_line_w);
                    }
                }
                ChatRenderItem::AuthorHeader { spans, author_id } => {
                    let screen_y = area.top() + (item_top.saturating_sub(view_start)) as u16;
                    if screen_y < area.bottom() {
                        if !is_compact && area.width >= 10 {
                            // Render 2x1 PFP thumbnail on the left
                            let pfp_rect = Rect {
                                x: area.left() + 1,
                                y: screen_y,
                                width: 2,
                                height: 1,
                            };

                            // Fallback initials badge
                            let initials: String = self.state.users.get(author_id)
                                .map(|u| u.name())
                                .unwrap_or(author_id.as_str())
                                .chars()
                                .take(2)
                                .collect::<String>()
                                .to_uppercase();
                            let (badge_bg, badge_fg) = theme.user_initials_color(author_id);
                            let mut init_chars = initials.chars();
                            let c1 = init_chars.next().unwrap_or('?');
                            let c2 = init_chars.next().unwrap_or(' ');
                            crate::ui::put_cell(buf, area, area.left() + 1, screen_y, c1, Style::default().fg(badge_fg).bg(badge_bg).add_modifier(Modifier::BOLD));
                            crate::ui::put_cell(buf, area, area.left() + 2, screen_y, c2, Style::default().fg(badge_fg).bg(badge_bg).add_modifier(Modifier::BOLD));

                            let acc_id = self.state.account_for_user(author_id).to_string();
                            let key = self.state.avatar_cache_key(&acc_id, author_id, "avatar");
                            self.state.deferred_image_renders.push((pfp_rect, key.clone()));
                            self.state.request_user_avatar_with_key_in_account(&acc_id, author_id, &key);

                            let header_line = Line::from(spans.clone());
                            buf.set_line(area.left() + 4, screen_y, &header_line, area.width.saturating_sub(5));
                        } else if max_line_w > 0 {
                            let header_line = Line::from(spans.clone());
                            buf.set_line(line_x, screen_y, &header_line, max_line_w);
                        }
                    }
                }
                ChatRenderItem::ImageAttachment { key, badge, render_cols: _, render_rows } => {
                    let badge_line = Line::from(vec![Span::styled(
                        badge.clone(),
                        Style::default()
                            .fg(Color::Rgb(100, 200, 255))
                            .add_modifier(Modifier::BOLD),
                    )]);

                    let item_screen_y = area.top() as i32 + item_top as i32 - view_start as i32;
                    let rr_i32 = *render_rows as i32;
                    let fully_visible = item_screen_y >= area.top() as i32
                        && item_screen_y + rr_i32 + 1 <= area.bottom() as i32;

                    if fully_visible {
                        let img_screen_y = item_screen_y as u16;
                        let msg_left = if is_compact { area.left() } else { area.left() + 4 };
                        let right_limit = area.right().saturating_sub(2); // keep clear of border/scrollbar
                        let inner_width = right_limit.saturating_sub(msg_left);
                        let max_cols = inner_width.saturating_sub(2).min(56);
                        let max_rows: u16 = 14;

                        let (font_w, font_h) = self
                            .state
                            .image_cache
                            .as_ref()
                            .map(|c| c.font_size())
                            .unwrap_or((8, 16));
                        let (dw, dh) = self
                            .state
                            .image_cache
                            .as_ref()
                            .and_then(|c| c.dimensions(key))
                            .unwrap_or((max_cols.max(1) as u32 * font_w.max(1) as u32, max_rows as u32 * font_h.max(1) as u32));

                        let (rc, rr) = crate::ui::images::fit_image_to_cells(dw, dh, max_cols.max(1), max_rows, font_w, font_h);
                        let render_cols = rc.min(inner_width.max(1));
                        let render_rows_u16 = rr.min(max_rows).max(1);

                        if render_cols >= 1 && render_rows_u16 >= 1 && msg_left < right_limit {
                            let img_rect = Rect {
                                x: msg_left,
                                y: img_screen_y,
                                width: render_cols.min(right_limit.saturating_sub(msg_left)),
                                height: render_rows_u16,
                            };

                            Block::default()
                                .style(Style::default().bg(theme.bg_surface))
                                .render(img_rect, buf);

                            if img_rect.width >= 1
                                && img_rect.height >= 1
                                && img_rect.right() <= right_limit
                            {
                                self.state
                                    .deferred_image_renders
                                    .push((img_rect, key.clone()));
                            }
                        }

                        let badge_screen_y = img_screen_y + render_rows_u16;
                        if badge_screen_y < area.bottom() && max_line_w > 0 {
                            buf.set_line(line_x, badge_screen_y, &badge_line, max_line_w);
                        }
                    }
                }
            }
        }

        // Draw scrollbar indicator on the right edge if backlog is scrollable
        if total_lines > visible_height && area.width >= 6 {
            let scrollbar_x = area.right().saturating_sub(1);
            let track_height = area.height as usize;
            let thumb_height = ((visible_height as f32 / total_lines as f32) * track_height as f32).max(1.0) as usize;
            let max_scroll = total_lines.saturating_sub(visible_height);
            let thumb_pos = if max_scroll == 0 {
                0
            } else {
                ((max_scroll.saturating_sub(offset) as f32 / max_scroll as f32) * (track_height.saturating_sub(thumb_height)) as f32) as usize
            };

            for y_off in 0..track_height {
                let y = area.top() + y_off as u16;
                let is_thumb = y_off >= thumb_pos && y_off < thumb_pos + thumb_height;
                let ch = if is_thumb { '┃' } else { '│' };
                let color = if is_thumb {
                    Color::Rgb(120, 124, 136)
                } else {
                    Color::Rgb(52, 54, 62)
                };
                crate::ui::put_cell(buf, area, scrollbar_x, y, ch, Style::default().fg(color));
            }
        }
    }
}
