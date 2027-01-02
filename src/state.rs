use crate::api::models::{Category, Channel, Member, MemberId, Message, Presence, RelationshipStatus, Role, Server, User, UserStatus};
pub use crate::config::{AccountConfig, AccountId, ContactAccountRef, ContactsConfig, LinkedContact, ScopedId};
use crate::config::Config;
use crate::ui::theme::Theme;
use crate::voice::{ActiveCallState, VoiceParticipant};
use chrono::Utc;
use fuzzy_matcher::skim::SkimMatcherV2;
use fuzzy_matcher::FuzzyMatcher;
use ratatui::layout::Rect;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

/// Isolated per-account state caches so raw IDs from different Stoat instances never collide.
#[derive(Debug, Clone)]
pub struct AccountState {
    pub current_user: Option<User>,
    pub gateway_status: GatewayStatus,
    pub autumn_url: String,
    pub servers: Vec<Server>,
    pub channels: HashMap<String, Channel>,
    pub dms: Vec<Channel>,
    pub users: HashMap<String, User>,
    pub members: HashMap<String, Vec<Member>>,
    pub messages: HashMap<String, Vec<Message>>,
    pub unread_counts: HashMap<String, usize>,
    pub mention_counts: HashMap<String, usize>,
}

impl Default for AccountState {
    fn default() -> Self {
        Self {
            current_user: None,
            gateway_status: GatewayStatus::Connecting,
            autumn_url: "https://cdn.stoatusercontent.com".to_string(),
            servers: Vec::new(),
            channels: HashMap::new(),
            dms: Vec::new(),
            users: HashMap::new(),
            members: HashMap::new(),
            messages: HashMap::new(),
            unread_counts: HashMap::new(),
            mention_counts: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsEditTarget {
    StatusText,
    DisplayName,
    Username,
    UsernamePassword,
    Bio,
    AvatarPath,
    BannerPath,
    FilePicker,
}

#[derive(Debug, Clone)]
pub struct PendingExternalPicker {
    pub command_template: String,
    pub account_id: String,
    pub autumn_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingAttachment {
    pub id: String,
    pub filename: String,
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Servers,
    Channels,
    Chat,
    Input,
    Members,
}

impl Focus {
    pub fn next(&self, member_rail_open: bool) -> Self {
        match self {
            Focus::Servers => Focus::Channels,
            Focus::Channels => Focus::Chat,
            Focus::Chat => Focus::Input,
            Focus::Input => {
                if member_rail_open {
                    Focus::Members
                } else {
                    Focus::Servers
                }
            }
            Focus::Members => Focus::Servers,
        }
    }

    pub fn prev(&self, member_rail_open: bool) -> Self {
        match self {
            Focus::Servers => {
                if member_rail_open {
                    Focus::Members
                } else {
                    Focus::Input
                }
            }
            Focus::Channels => Focus::Servers,
            Focus::Chat => Focus::Channels,
            Focus::Input => Focus::Chat,
            Focus::Members => Focus::Input,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveRail {
    DirectMessages,
    Server(String),
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum GatewayStatus {
    Disconnected(String),
    Connecting,
    Connected { latency_ms: u64 },
}

#[derive(Debug, Clone)]
pub struct PaletteItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub item_type: PaletteItemType,
    pub server_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteItemType {
    Server,
    Channel,
    DirectMessage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginTab {
    EmailPassword,
    Token,
    Demo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenPickerMode {
    ScreenShare,
    Camera,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginStep {
    Credentials,
    TotpChallenge { ticket: String },
}

pub struct AppState {
    pub config: Config,
    pub theme: Theme,
    pub focus: Focus,
    pub active_rail: ActiveRail,
    pub active_server_id: Option<String>,
    pub active_channel_id: Option<String>,

    // Lists selection
    pub selected_server_index: usize,
    pub selected_channel_index: usize,
    pub selected_member_index: usize,

    // Chat scroll (0 = bottom, >0 = scrolled up by N lines)
    pub chat_scroll_offset: usize,

    // Input buffer & pending uploads
    pub input_buffer: String,
    pub input_cursor: usize,
    pub pending_attachments: Vec<PendingAttachment>,

    // UI Toggles & Modals
    pub show_member_rail: bool,
    pub member_rail_explicitly_toggled: bool,
    pub left_sidebar_width: u16,
    pub show_command_palette: bool,
    pub command_palette_query: String,
    pub command_palette_selected: usize,

    pub show_settings_modal: bool,
    pub settings_selected_index: usize,
    pub settings_profile_account_id: String,
    pub settings_editing_field: Option<SettingsEditTarget>,
    pub settings_input_buffer: String,
    pub settings_pending_username: String,
    pub settings_profile_status: Option<String>,
    pub pending_presence_update: Option<(String, String, Presence, Option<String>, std::time::Instant)>,

    pub show_screen_picker_modal: bool,
    pub screen_picker_mode: ScreenPickerMode,
    pub screen_picker_targets: Vec<crate::voice::screen::ScreenShareTarget>,
    pub camera_picker_targets: Vec<crate::voice::screen::CameraDevice>,
    pub screen_picker_selected: usize,

    pub show_friends_modal: bool,
    pub friends_selected_index: usize,
    pub friends_account_id: String,
    pub friends_input_focused: bool,
    pub friends_input_buffer: String,
    pub friends_status: Option<String>,
    pub account_relationships: HashMap<(String, String), RelationshipStatus>,

    pub show_create_group_modal: bool,
    pub group_account_id: String,
    pub group_name_input: String,
    pub group_desc_input: String,
    pub group_focus_section: usize, // 0 = name, 1 = description, 2 = friends list
    pub group_member_cursor: usize,
    pub group_selected_users: HashSet<String>,
    pub group_status: Option<String>,
    pub pending_delete_channel: Option<(String, String, String, String)>, // (account_id, channel_id, name, action_verb)

    // Concord-style keyboard navigation & layout toggles
    pub leader_active: bool,
    pub leader_voice_mode: bool,
    pub pending_g: bool,
    pub show_servers_rail: bool,
    pub show_channels_rail: bool,
    pub needs_full_redraw: bool,
    pub pending_external_picker: Option<PendingExternalPicker>,
    pub external_picker_running: bool,
    pub staged_temp_files: Vec<std::path::PathBuf>,
    pub kitty_video_shm_enabled: bool,
    pub pending_kitty_video_rect: Option<Rect>,
    pub latest_video_frame_image: Option<image::DynamicImage>,

    pub show_login_modal: bool,
    pub is_demo_mode: bool,
    pub login_tab: LoginTab,
    pub login_step: LoginStep,
    pub login_field_index: usize, // 0 = email/token, 1 = password
    pub login_email_input: String,
    pub login_password_input: String,
    pub login_totp_input: String,
    pub login_mfa_methods: Vec<crate::api::models::MfaMethod>,
    pub login_mfa_selected: usize,
    pub login_token_input: String,
    pub login_api_input: String,
    pub login_add_account: bool,
    pub login_error: Option<String>,
    pub login_loading: bool,

    // Multi-Account / Multi-Instance Tracking
    pub active_account_id: String,
    pub active_account_filter: Option<AccountId>,
    pub selected_server: Option<ScopedId>,
    pub selected_channel: Option<ScopedId>,
    pub contacts: ContactsConfig,
    pub account_states: BTreeMap<AccountId, AccountState>,
    pub account_api_urls: HashMap<String, String>,
    pub account_labels: HashMap<String, Option<String>>,
    pub account_users: HashMap<String, User>,
    pub account_autumn_urls: HashMap<String, String>,
    pub account_livekit: HashMap<String, (Option<String>, Option<String>)>,
    pub account_gateway_statuses: HashMap<String, GatewayStatus>,
    pub server_accounts: HashMap<String, String>,
    pub channel_accounts: HashMap<String, String>,
    pub user_accounts: HashMap<String, String>,

    // Gateway / network
    pub gateway_status: GatewayStatus,
    pub status_message: Option<(String, chrono::DateTime<Utc>)>,
    pub cached_ws_url: Option<String>,

    // Data stores
    pub current_user: Option<User>,
    pub users: HashMap<String, User>,
    pub servers: Vec<Server>,
    pub channels: HashMap<String, Channel>,
    pub server_channels: HashMap<String, Vec<String>>,
    pub dms: Vec<Channel>,
    pub members: HashMap<String, Vec<Member>>,
    pub user_profiles: HashMap<String, crate::api::models::UserProfile>,
    pub messages: HashMap<String, Vec<Message>>,
    pub unread_counts: HashMap<String, usize>,
    pub mention_counts: HashMap<String, usize>,

    // Voice & Video Call Subsystem
    pub active_call: Option<ActiveCallState>,
    pub call_fullscreen: bool,
    pub voice_channel_participants: HashMap<String, Vec<VoiceParticipant>>,
    pub livekit_node_name: Option<String>,
    pub livekit_url: Option<String>,
    pub call_fallback_names: HashMap<String, String>,

    // Dynamic user resolution cache
    pub pending_user_fetches: Arc<Mutex<HashSet<String>>>,
    pub user_fetch_tx: Option<mpsc::UnboundedSender<(String, String)>>,

    // Custom emoji resolution cache (emoji_id -> name) + negative cache
    pub emoji_cache: HashMap<String, String>,
    pub account_emoji_caches: HashMap<String, HashMap<String, String>>,
    /// Active remote typing indicators: `channel_id -> (user_id -> expires_at)`.
    pub typing_users: HashMap<String, HashMap<String, std::time::Instant>>,
    /// Last outbound `BeginTyping` sent by us: `(account_id, channel_id, last_sent_at)`.
    pub local_typing_state: Option<(String, String, std::time::Instant)>,
    /// Latest unix timestamp (ms) at which each `(account_id, user_id)` was observed online/active.
    pub peer_last_seen_online: HashMap<(String, String), i64>,
    /// Server IDs for which `ClientMessage::Subscribe` has already been sent in this session.
    pub subscribed_servers: HashSet<String>,
    pub emoji_missing: HashSet<(String, String)>,
    pub emoji_retry_after: HashMap<(String, String), std::time::Instant>,
    pub pending_emoji_fetches: Arc<Mutex<HashSet<(String, String)>>>,
    pub emoji_fetch_tx: Option<mpsc::UnboundedSender<(String, String)>>,
    pub fetched_member_servers: HashSet<String>,
    pub fetched_emoji_servers: HashSet<String>,

    // Autumn CDN & Async Image Cache
    pub autumn_url: String,
    pub image_cache: Option<crate::ui::images::ImageCache>,
    pub image_fetch_tx: Option<mpsc::UnboundedSender<(String, String)>>, // (key, url)
    pub deferred_image_renders: Vec<(Rect, String)>,

    // Precision hit-test rects from last render frame
    pub rect_rail: Rect,
    pub rect_server_items: Vec<(Option<String>, Rect)>, // None = DMs button, Some(id) = server
    pub rect_channels: Rect,
    pub rect_channel_items: Vec<(String, Rect)>, // channel ID -> Rect
    pub rect_chat: Rect,
    pub rect_input: Rect,
    pub rect_members: Rect,
    pub rect_header: Rect,
    pub rect_endpoint_tabs: Vec<(String, Rect)>, // (channel_id, Rect)
    pub rect_call_banner: Option<Rect>,
    pub rect_member_toggle: Rect,
    pub rect_command_palette: Rect,

    // Chat panel height tracking for stale Kitty image cleanup
    pub last_chat_area_height: u16,

    // Login Modal Hit-Testing
    pub rect_login_tabs: Vec<(LoginTab, Rect)>,
    pub rect_login_fields: Vec<(usize, Rect)>,
    pub rect_login_submit_btn: Option<Rect>,

    // Should quit
    pub should_quit: bool,
}

impl AppState {
    pub fn new(mut config: Config) -> Self {
        config.migrate_legacy_account();
        let theme = Theme::from_config_with_options(
            &config.theme,
            config.transparent_bg,
            config.transparent_modals,
        );
        let has_token = !config.accounts.is_empty()
            || config.token.as_deref().map(|t| !t.trim().is_empty()).unwrap_or(false);
        let show_login = !has_token;
        let left_sidebar_width = config.left_sidebar_width.clamp(16, 52);
        let initial_api = config.api_url.clone();

        let active_account_id = config
            .accounts
            .first()
            .map(|a| a.id.clone())
            .unwrap_or_else(|| "primary".to_string());
        let mut account_api_urls = HashMap::new();
        let mut account_labels = HashMap::new();
        for acc in &config.accounts {
            account_api_urls.insert(acc.id.clone(), acc.api_url.clone());
            account_labels.insert(acc.id.clone(), crate::config::short_instance_label(&acc.api_url));
        }
        account_api_urls
            .entry(active_account_id.clone())
            .or_insert_with(|| initial_api.clone());
        account_labels
            .entry(active_account_id.clone())
            .or_insert_with(|| crate::config::short_instance_label(&initial_api));

        let mut account_states = BTreeMap::new();
        for acc in config.resolved_accounts() {
            account_states.insert(AccountId(acc.id), AccountState::default());
        }

        let mut state = Self {
            config,
            theme,
            focus: Focus::Chat,
            active_rail: ActiveRail::DirectMessages,
            active_server_id: None,
            active_channel_id: None,

            selected_server_index: 0,
            selected_channel_index: 0,
            selected_member_index: 0,

            chat_scroll_offset: 0,

            input_buffer: String::new(),
            input_cursor: 0,
            pending_attachments: Vec::new(),

            show_member_rail: true,
            member_rail_explicitly_toggled: false,
            left_sidebar_width,
            show_command_palette: false,
            command_palette_query: String::new(),
            command_palette_selected: 0,

            show_settings_modal: false,
            settings_selected_index: 0,
            settings_profile_account_id: active_account_id.clone(),
            settings_editing_field: None,
            settings_input_buffer: String::new(),
            settings_pending_username: String::new(),
            settings_profile_status: None,
            pending_presence_update: None,

            show_screen_picker_modal: false,
            screen_picker_mode: ScreenPickerMode::ScreenShare,
            screen_picker_targets: Vec::new(),
            camera_picker_targets: Vec::new(),
            screen_picker_selected: 0,

            show_friends_modal: false,
            friends_selected_index: 0,
            friends_account_id: active_account_id.clone(),
            friends_input_focused: false,
            friends_input_buffer: String::new(),
            friends_status: None,
            account_relationships: HashMap::new(),

            show_create_group_modal: false,
            group_account_id: active_account_id.clone(),
            group_name_input: String::new(),
            group_desc_input: String::new(),
            group_focus_section: 0,
            group_member_cursor: 0,
            group_selected_users: HashSet::new(),
            group_status: None,
            pending_delete_channel: None,
            leader_active: false,
            leader_voice_mode: false,
            pending_g: false,
            show_servers_rail: true,
            show_channels_rail: true,
            needs_full_redraw: false,
            pending_external_picker: None,
            external_picker_running: false,
            staged_temp_files: Vec::new(),
            kitty_video_shm_enabled: false,
            pending_kitty_video_rect: None,
            latest_video_frame_image: None,

            show_login_modal: show_login,
            is_demo_mode: false,
            login_tab: LoginTab::EmailPassword,
            login_step: LoginStep::Credentials,
            login_field_index: 0,
            login_email_input: String::new(),
            login_password_input: String::new(),
            login_totp_input: String::new(),
            login_mfa_methods: Vec::new(),
            login_mfa_selected: 0,
            login_token_input: String::new(),
            login_api_input: initial_api,
            login_add_account: has_token,
            login_error: None,
            login_loading: false,

            active_account_id,
            active_account_filter: None,
            selected_server: None,
            selected_channel: None,
            contacts: ContactsConfig::load(),
            account_states,
            account_api_urls,
            account_labels,
            account_users: HashMap::new(),
            account_autumn_urls: HashMap::new(),
            account_livekit: HashMap::new(),
            account_gateway_statuses: HashMap::new(),
            server_accounts: HashMap::new(),
            channel_accounts: HashMap::new(),
            user_accounts: HashMap::new(),

            gateway_status: if show_login {
                GatewayStatus::Disconnected("Not logged in".to_string())
            } else {
                GatewayStatus::Connecting
            },
            status_message: if show_login {
                Some(("Please log in to connect".to_string(), Utc::now()))
            } else {
                Some(("Connecting...".to_string(), Utc::now()))
            },
            cached_ws_url: None,

            current_user: None,
            users: HashMap::new(),
            servers: Vec::new(),
            channels: HashMap::new(),
            server_channels: HashMap::new(),
            dms: Vec::new(),
            members: HashMap::new(),
            user_profiles: HashMap::new(),
            messages: HashMap::new(),
            unread_counts: HashMap::new(),
            mention_counts: HashMap::new(),
            active_call: None,
            call_fullscreen: false,
            voice_channel_participants: HashMap::new(),
            livekit_node_name: None,
            livekit_url: None,
            call_fallback_names: HashMap::new(),
            pending_user_fetches: Arc::new(Mutex::new(HashSet::new())),
            user_fetch_tx: None,
            emoji_cache: HashMap::new(),
            account_emoji_caches: HashMap::new(),
            typing_users: HashMap::new(),
            local_typing_state: None,
            peer_last_seen_online: HashMap::new(),
            subscribed_servers: HashSet::new(),
            emoji_missing: HashSet::new(),
            emoji_retry_after: HashMap::new(),
            pending_emoji_fetches: Arc::new(Mutex::new(HashSet::new())),
            emoji_fetch_tx: None,
            fetched_member_servers: HashSet::new(),
            fetched_emoji_servers: HashSet::new(),

            autumn_url: "https://cdn.stoatusercontent.com".to_string(),
            image_cache: None,
            image_fetch_tx: None,
            deferred_image_renders: Vec::new(),
            last_chat_area_height: 0,

            rect_rail: Rect::default(),
            rect_server_items: Vec::new(),
            rect_channels: Rect::default(),
            rect_channel_items: Vec::new(),
            rect_chat: Rect::default(),
            rect_input: Rect::default(),
            rect_members: Rect::default(),
            rect_header: Rect::default(),
            rect_endpoint_tabs: Vec::new(),
            rect_call_banner: None,
            rect_member_toggle: Rect::default(),
            rect_command_palette: Rect::default(),

            rect_login_tabs: Vec::new(),
            rect_login_fields: Vec::new(),
            rect_login_submit_btn: None,

            should_quit: false,
        };

        if show_login {
            // Load demo data by default so the user sees a beautiful fully functional UI immediately
            state.load_demo_data();
        }

        state
    }

    pub fn set_status(&mut self, text: impl Into<String>) {
        self.status_message = Some((text.into(), Utc::now()));
    }

    pub fn active_mfa_method(&self) -> crate::api::models::MfaMethod {
        self.login_mfa_methods
            .get(self.login_mfa_selected)
            .copied()
            .unwrap_or(crate::api::models::MfaMethod::Totp)
    }

    pub fn cycle_mfa_method(&mut self, delta: i32) {
        let len = self.login_mfa_methods.len();
        if len <= 1 {
            return;
        }
        let next = (self.login_mfa_selected as i32 + delta).rem_euclid(len as i32) as usize;
        self.login_mfa_selected = next;
        self.login_totp_input.clear();
        self.login_error = None;
    }

    /// Explicitly zeros and clears all ephemeral login secrets from RAM.
    pub fn clear_login_secrets(&mut self) {
        self.login_password_input.clear();
        self.login_totp_input.clear();
        self.login_token_input.clear();
        self.login_mfa_methods.clear();
        self.login_mfa_selected = 0;
        if let LoginStep::TotpChallenge { ref mut ticket } = self.login_step {
            ticket.clear();
        }
    }

    /// Keeps `SavedMessages` ("Saved Notes") channels pinned at the top of `self.dms`
    /// while preserving the relative order of all other DMs/Groups.
    pub fn sort_dms_saved_notes_first(&mut self) {
        self.dms.sort_by_key(|ch| !ch.is_saved_messages());
    }

    pub fn account_state(&self, account_id: &AccountId) -> Option<&AccountState> {
        self.account_states.get(account_id)
    }

    pub fn account_state_mut(&mut self, account_id: &AccountId) -> &mut AccountState {
        self.account_states.entry(account_id.clone()).or_default()
    }

    pub fn insert_scoped_message(&mut self, target: &ScopedId, msg: Message) {
        let entry = self
            .account_state_mut(&target.account_id)
            .messages
            .entry(target.id.clone())
            .or_default();
        if let Some(pos) = entry.iter().position(|m| m.id == msg.id) {
            entry[pos] = msg;
        } else {
            entry.push(msg);
        }
    }

    pub fn scoped_messages(&self, target: &ScopedId) -> Option<&[Message]> {
        self.account_states
            .get(&target.account_id)
            .and_then(|s| s.messages.get(&target.id))
            .map(Vec::as_slice)
    }

    pub fn scoped_unread_count(&self, target: &ScopedId) -> usize {
        self.account_states
            .get(&target.account_id)
            .and_then(|s| s.unread_counts.get(&target.id).copied())
            .unwrap_or(0)
    }

    pub fn scoped_mention_count(&self, target: &ScopedId) -> usize {
        self.account_states
            .get(&target.account_id)
            .and_then(|s| s.mention_counts.get(&target.id).copied())
            .unwrap_or(0)
    }

    pub fn scoped_image_key(account_id: &str, kind: &str, asset_id: &str) -> String {
        format!("{}:{}:{}", kind, account_id, asset_id)
    }

    pub fn account_accent_color(&self, account_id: &str) -> ratatui::style::Color {
        let resolved = self.config.resolved_accounts();
        if let Some((idx, acc)) = resolved.iter().enumerate().find(|(_, a)| a.id == account_id) {
            if let Some(ref hex) = acc.accent_color {
                let c = crate::config::parse_hex_color(hex);
                if c != ratatui::style::Color::Reset {
                    return c;
                }
            }
            let hex = crate::config::DEFAULT_ACCOUNT_ACCENTS[idx % crate::config::DEFAULT_ACCOUNT_ACCENTS.len()];
            return crate::config::parse_hex_color(hex);
        }
        self.theme.accent
    }

    /// Returns the opt-in linked contact entry matching `(account_id, user_id)`, if any.
    pub fn linked_contact_for_dm(&self, account_id: &str, user_id: &str) -> Option<&LinkedContact> {
        self.contacts.contacts.iter().find(|c| {
            c.accounts
                .iter()
                .any(|r| r.account == account_id && r.user_id == user_id)
        })
    }

    /// Returns `(account_id, channel_id)` pairs for all configured/present 1-on-1 DMs
    /// belonging to `contact`. Unknown accounts or missing DMs are skipped gracefully.
    pub fn linked_dm_channels_for_contact(&self, contact: &LinkedContact) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for ref_acc in &contact.accounts {
            let acc_known = self.config.accounts.iter().any(|a| a.id == ref_acc.account)
                || self.account_states.contains_key(&AccountId(ref_acc.account.clone()));
            if !acc_known {
                continue;
            }
            if let Some(dm) = self.dms.iter().find(|d| {
                d.channel_type == "DirectMessage"
                    && self.account_for_channel(&d.id) == ref_acc.account
                    && d.recipients
                        .as_ref()
                        .map(|r| r.iter().any(|uid| uid == &ref_acc.user_id))
                        .unwrap_or(false)
            }) {
                if !out.iter().any(|(_, cid)| cid == &dm.id) {
                    out.push((ref_acc.account.clone(), dm.id.clone()));
                }
            }
        }
        out
    }

    /// If the active channel is a 1-on-1 DM belonging to a linked contact with 2+ live DM endpoints,
    /// returns those `(account_id, channel_id)` endpoint tabs; otherwise returns empty.
    pub fn active_linked_contact_tabs(&self) -> Vec<(String, String)> {
        let Some(ref active_cid) = self.active_channel_id else {
            return Vec::new();
        };
        let Some(ch) = self.channels.get(active_cid) else {
            return Vec::new();
        };
        if ch.channel_type != "DirectMessage" {
            return Vec::new();
        }
        let acc_id = self.account_for_channel(active_cid);
        let cur_uid = self.current_user_for_account(acc_id).map(|u| u.id.as_str());
        let other_uid = ch.recipients.as_ref().and_then(|r| {
            r.iter()
                .find(|&id| Some(id.as_str()) != cur_uid)
                .or_else(|| r.first())
                .map(String::as_str)
        });
        let Some(uid) = other_uid else {
            return Vec::new();
        };
        let Some(contact) = self.linked_contact_for_dm(acc_id, uid) else {
            return Vec::new();
        };
        let tabs = self.linked_dm_channels_for_contact(contact);
        if tabs.len() >= 2 {
            tabs
        } else {
            Vec::new()
        }
    }

    /// Returns `true` if `msg` directly @mentions the authenticated user on `account_id`
    /// (via `msg.mentions`, `<@id>`, role mentions, or word-bounded `@username`, `@everyone`, `@here`, `@online`).
    pub fn message_mentions_user(&self, account_id: &str, msg: &Message) -> bool {
        let Some(me) = self.current_user_for_account(account_id) else {
            return false;
        };
        if msg.author == me.id {
            return false;
        }
        if let Some(ref mentions) = msg.mentions {
            if mentions.iter().any(|id| id == &me.id) {
                return true;
            }
        }
        let user_roles: &[String] = self
            .channels
            .get(&msg.channel)
            .and_then(|c| c.server.as_deref())
            .and_then(|sid| self.members.get(sid))
            .and_then(|members| members.iter().find(|m| m.id.user == me.id))
            .and_then(|m| m.roles.as_deref())
            .unwrap_or(&[]);
        if !user_roles.is_empty() {
            if let Some(ref mentions) = msg.mentions {
                if mentions.iter().any(|id| user_roles.contains(id)) {
                    return true;
                }
            }
        }
        if let Some(ref content) = msg.content {
            if content.contains(&format!("<@{}>", me.id)) {
                return true;
            }
            for role_id in user_roles {
                if content.contains(&format!("<@&{}>", role_id)) {
                    return true;
                }
            }
            let lower = content.to_ascii_lowercase();
            let uname_needle = format!("@{}", me.username.to_ascii_lowercase());
            if contains_mention_token(&lower, &uname_needle)
                || contains_mention_token(&lower, "@everyone")
                || contains_mention_token(&lower, "@here")
                || contains_mention_token(&lower, "@online")
            {
                return true;
            }
        }
        false
    }

    pub fn resolve_call_participant_name(&self, user_id: &str) -> String {
        if let Some(u) = self.users.get(user_id) {
            return u.name().to_string();
        }
        if let Some(fb) = self.call_fallback_names.get(user_id) {
            let trimmed = fb.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        user_id.chars().take(6).collect()
    }

    pub fn current_accent_preset_index(&self) -> usize {
        crate::config::ACCENT_PRESETS
            .iter()
            .position(|(_, hex)| hex.eq_ignore_ascii_case(&self.config.theme.primary))
            .unwrap_or(0)
    }

    pub fn set_accent_preset(&mut self, index: usize) {
        let len = crate::config::ACCENT_PRESETS.len();
        if len == 0 {
            return;
        }
        let (_, hex) = crate::config::ACCENT_PRESETS[index % len];
        self.config.theme.primary = hex.to_string();
        self.theme = Theme::from_config(&self.config.theme);
    }

    /// Hydrate server/DM navigation lists and last active channel from disk cache for Frame 1 paint.
    pub fn hydrate_nav_cache(&mut self, cache: crate::config::NavCache) {
        if cache.api_url != self.config.api_url {
            return;
        }
        if let Some(ws) = cache.ws_url {
            if !ws.trim().is_empty() {
                self.cached_ws_url = Some(ws);
            }
        }
        if let Some(autumn) = cache.autumn_url {
            if !autumn.trim().is_empty() {
                self.autumn_url = autumn;
            }
        }

        self.users.clear();
        for u in cache.users {
            self.users.insert(u.id.clone(), u);
        }
        self.user_accounts = cache.user_accounts;

        self.servers = cache.servers;
        self.server_accounts = cache.server_accounts;
        self.channels.clear();
        self.server_channels.clear();
        for ch in cache.channels {
            if let Some(ref sid) = ch.server {
                if !sid.trim().is_empty() {
                    self.server_channels.entry(sid.clone()).or_default().push(ch.id.clone());
                }
            }
            self.channels.insert(ch.id.clone(), ch);
        }
        self.channel_accounts = cache.channel_accounts;
        for s in &self.servers {
            let entry = self.server_channels.entry(s.id.clone()).or_default();
            for cid in &s.channels {
                if !entry.contains(cid) {
                    entry.push(cid.clone());
                }
            }
        }
        self.dms = cache.dms;
        for dm in &self.dms {
            self.channels.entry(dm.id.clone()).or_insert_with(|| dm.clone());
        }

        // Restore last active rail & channel immediately for frame 1 header/sidebar
        if self.config.last_in_dm {
            self.active_rail = ActiveRail::DirectMessages;
            self.active_server_id = None;
            self.selected_server_index = 0;
            if let Some(ref lcid) = self.config.last_channel_id {
                if self.channels.contains_key(lcid) {
                    self.active_channel_id = Some(lcid.clone());
                }
            }
            if self.active_channel_id.is_none() {
                self.active_channel_id = self.dms.first().map(|d| d.id.clone());
            }
        } else if let Some(ref saved_sid) = self.config.last_server_id {
            if let Some(pos) = self.servers.iter().position(|s| &s.id == saved_sid) {
                self.active_rail = ActiveRail::Server(saved_sid.clone());
                self.active_server_id = Some(saved_sid.clone());
                self.selected_server_index = pos + 1;
                if let Some(ref lcid) = self.config.last_channel_id {
                    if self.channels.contains_key(lcid) {
                        self.active_channel_id = Some(lcid.clone());
                    }
                }
                if self.active_channel_id.is_none() {
                    if let Some(cids) = self.server_channels.get(saved_sid) {
                        self.active_channel_id = cids
                            .iter()
                            .find(|cid| {
                                self.channels
                                    .get(*cid)
                                    .map(|c| c.channel_type == "TextChannel")
                                    .unwrap_or(false)
                            })
                            .or_else(|| cids.first())
                            .cloned();
                    }
                }
            }
        }

        if self.active_channel_id.is_none() {
            if let Some(first_srv) = self.servers.first() {
                let sid = first_srv.id.clone();
                self.active_rail = ActiveRail::Server(sid.clone());
                self.active_server_id = Some(sid.clone());
                self.selected_server_index = 1;
                if let Some(cids) = self.server_channels.get(&sid) {
                    self.active_channel_id = cids.first().cloned();
                }
            } else if let Some(first_dm) = self.dms.first() {
                self.active_rail = ActiveRail::DirectMessages;
                self.active_server_id = None;
                self.selected_server_index = 0;
                self.active_channel_id = Some(first_dm.id.clone());
            }
        }
    }

    /// Build a compact `NavCache` snapshot (omitting bulky role/message maps).
    pub fn build_nav_cache(&self) -> crate::config::NavCache {
        let mut servers = Vec::with_capacity(self.servers.len());
        for s in &self.servers {
            let mut compact = s.clone();
            compact.roles = None;
            servers.push(compact);
        }
        let channels: Vec<Channel> = self
            .channels
            .values()
            .filter(|c| c.server.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false))
            .cloned()
            .collect();

        let mut dm_user_ids = HashSet::new();
        for dm in &self.dms {
            if let Some(ref recs) = dm.recipients {
                for r in recs {
                    dm_user_ids.insert(r.clone());
                }
            }
        }
        if let Some(ref me) = self.current_user {
            dm_user_ids.insert(me.id.clone());
        }
        let users: Vec<User> = dm_user_ids
            .iter()
            .filter_map(|uid| self.users.get(uid).cloned())
            .collect();

        crate::config::NavCache {
            api_url: self.config.api_url.clone(),
            ws_url: self.cached_ws_url.clone(),
            autumn_url: Some(self.autumn_url.clone()),
            servers,
            channels,
            dms: self.dms.clone(),
            users,
            server_accounts: self.server_accounts.clone(),
            channel_accounts: self.channel_accounts.clone(),
            user_accounts: self.user_accounts.clone(),
        }
    }

    pub fn account_for_channel(&self, channel_id: &str) -> &str {
        self.channel_accounts
            .get(channel_id)
            .map(String::as_str)
            .unwrap_or(self.active_account_id.as_str())
    }

    pub fn account_for_server(&self, server_id: &str) -> &str {
        self.server_accounts
            .get(server_id)
            .map(String::as_str)
            .unwrap_or(self.active_account_id.as_str())
    }

    pub fn account_for_user(&self, user_id: &str) -> &str {
        self.user_accounts
            .get(user_id)
            .map(String::as_str)
            .unwrap_or(self.active_account_id.as_str())
    }

    pub fn account_for_active_channel(&self) -> &str {
        if let Some(ref cid) = self.active_channel_id {
            self.account_for_channel(cid)
        } else if let Some(ref sid) = self.active_server_id {
            self.account_for_server(sid)
        } else {
            self.active_account_id.as_str()
        }
    }

    pub fn instance_tag_for_account(&self, account_id: &str) -> Option<&str> {
        self.account_labels
            .get(account_id)
            .and_then(|opt| opt.as_deref())
    }

    pub fn autumn_url_for_account(&self, account_id: &str) -> String {
        if let Some(acc) = self.config.accounts.iter().find(|a| a.id == account_id) {
            if let Some(ref cdn) = acc.cdn_url {
                if !cdn.trim().is_empty() {
                    return cdn.trim().trim_end_matches('/').to_string();
                }
            }
        }
        if let Some(u) = self.account_autumn_urls.get(account_id) {
            if !u.trim().is_empty() {
                return u.clone();
            }
        }
        if let Some(api_url) = self.account_api_urls.get(account_id) {
            let host = crate::config::instance_host(api_url);
            if !host.is_empty() && host != "api.stoat.chat" && host != "api.revolt.chat" {
                return crate::api::DeltaClient::resolve_autumn_url(api_url, None);
            }
        }
        self.autumn_url.clone()
    }

    pub fn api_url_for_account(&self, account_id: &str) -> &str {
        self.account_api_urls
            .get(account_id)
            .map(String::as_str)
            .unwrap_or(self.config.api_url.as_str())
    }

    pub fn current_user_for_account(&self, account_id: &str) -> Option<&User> {
        self.account_users
            .get(account_id)
            .or(self.current_user.as_ref())
    }

    /// Returns the peer user ID for a 1-on-1 `DirectMessage` channel by filtering
    /// `channel.recipients` against the owning account's `current_user.id`
    /// (never another account's ID and never blindly selecting self).
    pub fn insert_emoji_in_account(&mut self, account_id: &str, id: String, name: String) {
        let key = (account_id.to_string(), id.clone());
        self.emoji_missing.remove(&key);
        self.emoji_retry_after.remove(&key);
        self.emoji_cache.insert(id.clone(), name.clone());
        self.account_emoji_caches
            .entry(account_id.to_string())
            .or_default()
            .insert(id, name);
    }

    pub fn remove_emoji_in_account(&mut self, account_id: &str, id: &str) {
        let key = (account_id.to_string(), id.to_string());
        self.emoji_missing.remove(&key);
        self.emoji_retry_after.remove(&key);
        self.emoji_cache.remove(id);
        if let Some(map) = self.account_emoji_caches.get_mut(account_id) {
            map.remove(id);
        }
    }

    /// Safely queues an uncached custom emoji fetch scoped to `(account_id, emoji_id)`,
    /// skipping permanent 404 misses, active cooldowns, and in-flight requests.
    /// Removes from `pending_emoji_fetches` immediately if channel send fails.
    pub fn enqueue_emoji_fetch(&self, account_id: &str, emoji_id: &str) {
        let key = (account_id.to_string(), emoji_id.to_string());
        if self.emoji_missing.contains(&key) {
            return;
        }
        if let Some(until) = self.emoji_retry_after.get(&key) {
            if std::time::Instant::now() < *until {
                return;
            }
        }
        if let Some(ref tx) = self.emoji_fetch_tx {
            if let Ok(mut pending) = self.pending_emoji_fetches.lock() {
                if pending.insert(key.clone()) && tx.send((account_id.to_string(), emoji_id.to_string())).is_err() {
                    pending.remove(&key);
                }
            }
        }
    }

    /// Resolves `<@ULID>` user mention tokens in `text` using the channel's owning account
    /// (preferring server member nickname when present, falling back to cached user display/username).
    pub fn resolve_user_mentions_for_channel(
        &self,
        account_id: &str,
        channel_id: &str,
        text: &str,
    ) -> (String, Vec<String>) {
        let server_members = self
            .channels
            .get(channel_id)
            .and_then(|c| c.server.as_deref())
            .and_then(|sid| self.members.get(sid))
            .map(|v| v.as_slice());
        let (resolved, missing) =
            resolve_user_mentions_in_text(text, &self.users, server_members);
        if !missing.is_empty() {
            for uid in &missing {
                let _ = self.resolve_user_in_account(account_id, uid);
            }
        }
        (resolved, missing)
    }

    /// Returns the emoji cache scoped to `account_id` when populated,
    /// falling back to the global `emoji_cache` only when no account map exists.
    pub fn emoji_cache_for_account(&self, account_id: &str) -> &HashMap<String, String> {
        self.account_emoji_caches
            .get(account_id)
            .unwrap_or(&self.emoji_cache)
    }

    pub fn resolve_custom_emojis_for_account(
        &self,
        account_id: &str,
        text: &str,
    ) -> (String, Vec<String>) {
        resolve_custom_emojis_in_text(text, self.emoji_cache_for_account(account_id))
    }

    /// Returns display names of non-expired users currently typing in `channel_id`.
    pub fn active_typers_in_channel(&self, channel_id: &str) -> Vec<String> {
        let now = std::time::Instant::now();
        let acc_id = self.account_for_channel(channel_id);
        let cur_uid = self.current_user_for_account(acc_id).map(|u| u.id.as_str());
        let Some(map) = self.typing_users.get(channel_id) else {
            return Vec::new();
        };
        let mut names = Vec::new();
        for (uid, expires) in map {
            if *expires <= now || Some(uid.as_str()) == cur_uid {
                continue;
            }
            let name = self
                .users
                .get(uid)
                .map(|u| u.name().to_string())
                .unwrap_or_else(|| format!("User {}", &uid[..uid.len().min(6)]));
            names.push(name);
        }
        names.sort();
        names
    }

    pub fn prune_expired_typing(&mut self) {
        let now = std::time::Instant::now();
        self.typing_users.retain(|_, map| {
            map.retain(|_, exp| *exp > now);
            !map.is_empty()
        });
    }

    pub fn record_user_online_if_active(&mut self, account_id: &str, user_id: &str, presence: &Presence) {
        if !matches!(presence, Presence::Offline | Presence::Invisible | Presence::Idle) {
            self.peer_last_seen_online.insert(
                (account_id.to_string(), user_id.to_string()),
                chrono::Utc::now().timestamp_millis(),
            );
        }
    }

    /// Heuristic for 1-on-1 DMs: returns `true` for a self-sent message if the peer
    /// was observed online at or after the message's timestamp, or sent a later reply.
    pub fn is_dm_message_probably_viewed(&self, channel: &Channel, msg: &Message, channel_msgs: &[Message]) -> bool {
        if channel.channel_type != "DirectMessage" {
            return false;
        }
        let acc_id = self.account_for_channel(&channel.id);
        let cur_uid = match self.current_user_for_account(acc_id) {
            Some(u) => u.id.as_str(),
            None => return false,
        };
        if msg.author != cur_uid {
            return false;
        }
        let Some(peer_uid) = self.dm_peer_id_for_channel(channel) else {
            return false;
        };
        if channel_msgs
            .iter()
            .any(|m| m.author == peer_uid && m.id > msg.id)
        {
            return true;
        }
        let Some(msg_ts_ms) = crate::api::models::ulid_timestamp(&msg.id).map(|dt| dt.timestamp_millis()) else {
            return false;
        };
        if let Some(&last_seen) = self
            .peer_last_seen_online
            .get(&(acc_id.to_string(), peer_uid))
        {
            return last_seen >= msg_ts_ms;
        }
        false
    }

    pub fn dm_peer_id_for_channel(&self, channel: &Channel) -> Option<String> {
        if channel.channel_type != "DirectMessage" {
            return None;
        }
        let acc_id = self.account_for_channel(&channel.id);
        let cur_uid = self
            .current_user_for_account(acc_id)
            .map(|u| u.id.as_str());
        let recipients = channel.recipients.as_ref()?;
        recipients
            .iter()
            .find(|id| Some(id.as_str()) != cur_uid)
            .cloned()
            .or_else(|| recipients.first().cloned())
    }

    /// Returns the resolved peer `User` for a 1-on-1 `DirectMessage` channel.
    pub fn dm_peer_for_channel(&self, channel: &Channel) -> Option<User> {
        let peer_id = self.dm_peer_id_for_channel(channel)?;
        self.users.get(&peer_id).cloned()
    }

    pub fn sync_user_relationships(&mut self, account_id: &str, user: &User) {
        if let Some(ref rel) = user.relationship {
            let key = (account_id.to_string(), user.id.clone());
            match rel {
                RelationshipStatus::Friend
                | RelationshipStatus::Incoming
                | RelationshipStatus::Outgoing => {
                    self.account_relationships.insert(key, rel.clone());
                }
                RelationshipStatus::None
                | RelationshipStatus::Blocked
                | RelationshipStatus::BlockedOther => {
                    self.account_relationships.remove(&key);
                }
                _ => {}
            }
        }
        if let Some(ref rels) = user.relations {
            for r in rels {
                let key = (account_id.to_string(), r.id.clone());
                match r.status {
                    RelationshipStatus::Friend
                    | RelationshipStatus::Incoming
                    | RelationshipStatus::Outgoing => {
                        self.account_relationships.insert(key, r.status.clone());
                        self.user_accounts
                            .entry(r.id.clone())
                            .or_insert_with(|| account_id.to_string());
                    }
                    RelationshipStatus::None
                    | RelationshipStatus::Blocked
                    | RelationshipStatus::BlockedOther => {
                        self.account_relationships.remove(&key);
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn incoming_friend_request_count(&self) -> usize {
        self.account_relationships
            .values()
            .filter(|s| **s == RelationshipStatus::Incoming)
            .count()
    }

    /// Returns sorted friend user IDs (`RelationshipStatus::Friend`) belonging to `account_id`.
    pub fn friend_ids_for_account(&self, account_id: &str) -> Vec<String> {
        let mut ids: Vec<String> = self
            .account_relationships
            .iter()
            .filter(|((acc, _), st)| acc == account_id && **st == RelationshipStatus::Friend)
            .map(|((_, uid), _)| uid.clone())
            .collect();
        ids.sort_by(|a, b| {
            let na = self
                .users
                .get(a)
                .map(|u| u.name().to_ascii_lowercase())
                .unwrap_or_else(|| a.clone());
            let nb = self
                .users
                .get(b)
                .map(|u| u.name().to_ascii_lowercase())
                .unwrap_or_else(|| b.clone());
            na.cmp(&nb)
        });
        ids
    }

    /// Returns `(account_id, user_id, RelationshipStatus)` sorted: Incoming -> Outgoing -> Friend.
    pub fn sorted_friend_entries(&self) -> Vec<(String, String, RelationshipStatus)> {
        let mut items: Vec<(String, String, RelationshipStatus)> = self
            .account_relationships
            .iter()
            .filter(|(_, s)| {
                matches!(
                    s,
                    RelationshipStatus::Incoming
                        | RelationshipStatus::Outgoing
                        | RelationshipStatus::Friend
                )
            })
            .map(|((acc, uid), st)| (acc.clone(), uid.clone(), st.clone()))
            .collect();

        let rank = |s: &RelationshipStatus| -> u8 {
            match s {
                RelationshipStatus::Incoming => 0,
                RelationshipStatus::Outgoing => 1,
                RelationshipStatus::Friend => 2,
                _ => 3,
            }
        };
        items.sort_by(|a, b| {
            rank(&a.2).cmp(&rank(&b.2)).then_with(|| {
                let na = self
                    .users
                    .get(&a.1)
                    .map(|u| u.name().to_ascii_lowercase())
                    .unwrap_or_else(|| a.1.clone());
                let nb = self
                    .users
                    .get(&b.1)
                    .map(|u| u.name().to_ascii_lowercase())
                    .unwrap_or_else(|| b.1.clone());
                na.cmp(&nb)
            })
        });
        items
    }

    pub fn purge_account_items(&mut self, account_id: &str) {
        let active_acc = &self.active_account_id;
        let server_accounts = &self.server_accounts;
        let channel_accounts = &self.channel_accounts;

        let old_server_ids: Vec<String> = self
            .servers
            .iter()
            .filter(|s| {
                server_accounts
                    .get(&s.id)
                    .map(String::as_str)
                    .unwrap_or(active_acc.as_str())
                    == account_id
            })
            .map(|s| s.id.clone())
            .collect();

        self.servers.retain(|s| {
            server_accounts
                .get(&s.id)
                .map(String::as_str)
                .unwrap_or(active_acc.as_str())
                != account_id
        });
        for sid in old_server_ids {
            self.server_channels.remove(&sid);
            self.members.remove(&sid);
        }
        self.dms.retain(|d| {
            channel_accounts
                .get(&d.id)
                .map(String::as_str)
                .unwrap_or(active_acc.as_str())
                != account_id
        });
        self.channels.retain(|cid, _| {
            channel_accounts
                .get(cid)
                .map(String::as_str)
                .unwrap_or(active_acc.as_str())
                != account_id
        });
    }

    /// Resolve a user from the cache, or dispatch a non-blocking background fetch on a specific account.
    pub fn resolve_user_in_account(&self, account_id: &str, user_id: &str) -> Option<&User> {
        if let Some(user) = self.users.get(user_id) {
            return Some(user);
        }

        if let Ok(mut pending) = self.pending_user_fetches.lock() {
            if pending.insert(user_id.to_string()) {
                if let Some(ref tx) = self.user_fetch_tx {
                    let _ = tx.send((account_id.to_string(), user_id.to_string()));
                }
            }
        }

        None
    }

    /// Resolve a user from the cache, or dispatch a non-blocking background fetch if missing.
    pub fn resolve_user(&self, user_id: &str) -> Option<&User> {
        let acc = self.account_for_user(user_id);
        self.resolve_user_in_account(acc, user_id)
    }

    /// Clear all mock demo data (servers, channels, mock messages, demo users) on real authentication
    pub fn clear_mock_data(&mut self) {
        self.is_demo_mode = false;
        self.servers.retain(|s| s.id != "srv_stoat" && s.id != "srv_rust");
        self.channels.retain(|id, _| !id.starts_with("ch_stoat_") && !id.starts_with("ch_rust_") && id != "dm_alice" && id != "dm_bob");
        self.server_channels.retain(|sid, _| sid != "srv_stoat" && sid != "srv_rust");
        self.messages.retain(|cid, _| !cid.starts_with("ch_stoat_") && !cid.starts_with("ch_rust_") && cid != "dm_alice" && cid != "dm_bob");
        self.members.retain(|sid, _| sid != "srv_stoat" && sid != "srv_rust");
        self.dms.retain(|ch| ch.id != "dm_alice" && ch.id != "dm_bob");
        self.unread_counts.retain(|cid, _| !cid.starts_with("ch_stoat_") && !cid.starts_with("ch_rust_"));
        self.mention_counts.retain(|cid, _| !cid.starts_with("ch_stoat_") && !cid.starts_with("ch_rust_"));
        self.users.retain(|uid, _| uid != "user_me" && uid != "user_alice" && uid != "user_bob" && uid != "user_charlie" && uid != "user_dana" && uid != "user_eve");
        if let Some(ref sid) = self.active_server_id {
            if sid == "srv_stoat" || sid == "srv_rust" {
                self.active_server_id = None;
                self.active_channel_id = None;
            }
        }
    }

    pub fn next_nonce(&self) -> String {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NONCE_SEQ: AtomicU64 = AtomicU64::new(1);
        let seq = NONCE_SEQ.fetch_add(1, Ordering::Relaxed);
        format!("stoat_tui_{}_{}", Utc::now().timestamp_millis(), seq)
    }

    /// Upserts a message into `self.messages[channel_id]`, deduplicating by canonical `_id` and client `nonce`.
    pub fn upsert_message(&mut self, channel_id: &str, msg: Message) {
        let list = self.messages.entry(channel_id.to_string()).or_default();

        if !msg.id.is_empty() {
            if let Some(pos) = list.iter().position(|m| m.id == msg.id) {
                let prev_nonce = list[pos].nonce.clone();
                list[pos] = msg;
                if list[pos].nonce.is_none() {
                    list[pos].nonce = prev_nonce;
                }
                return;
            }
        }

        if let Some(ref n) = msg.nonce {
            if !n.is_empty() {
                let opt_id = format!("optimistic:{}", n);
                if let Some(pos) = list
                    .iter()
                    .position(|m| m.nonce.as_deref() == Some(n.as_str()) || m.id == opt_id)
                {
                    list[pos] = msg;
                    return;
                }
            }
        }

        list.push(msg);
    }

    pub fn active_channel(&self) -> Option<&Channel> {
        self.active_channel_id.as_ref().and_then(|id| self.channels.get(id))
    }

    #[allow(dead_code)]
    pub fn active_server(&self) -> Option<&Server> {
        self.active_server_id.as_ref().and_then(|id| self.servers.iter().find(|s| &s.id == id))
    }

    pub fn current_channel_ids(&self) -> Vec<String> {
        if let Some(ref sid) = self.active_server_id {
            self.server_channels.get(sid).cloned().unwrap_or_default()
        } else {
            self.dms.iter().map(|d| d.id.clone()).collect()
        }
    }

    pub fn select_server(&mut self, server_id: Option<String>) {
        if let Some(id) = server_id {
            self.active_rail = ActiveRail::Server(id.clone());
            self.active_server_id = Some(id.clone());

            // Switch to first channel of this server if available (preferring text channel)
            if let Some(chan_ids) = self.server_channels.get(&id) {
                let first_text = chan_ids.iter().find(|cid| {
                    self.channels.get(*cid).map(|c| c.channel_type == "TextChannel" || c.channel_type == "Text").unwrap_or(false)
                }).or_else(|| chan_ids.first());

                if let Some(first) = first_text {
                    self.active_channel_id = Some(first.clone());
                    self.chat_scroll_offset = 0;
                    self.selected_channel_index = 0;
                }
            }
        } else {
            self.active_rail = ActiveRail::DirectMessages;
            self.active_server_id = None;
            if let Some(first_dm) = self.dms.first() {
                self.active_channel_id = Some(first_dm.id.clone());
                self.chat_scroll_offset = 0;
                self.selected_channel_index = 0;
            }
        }
    }

    pub fn select_channel(&mut self, channel_id: String) {
        if self.channels.contains_key(&channel_id) {
            self.active_channel_id = Some(channel_id.clone());
            self.chat_scroll_offset = 0;
            // Clear unread and mention badges for this channel
            self.unread_counts.remove(&channel_id);
            self.mention_counts.remove(&channel_id);
        }
    }

    // Input handling
    pub fn input_insert_char(&mut self, c: char) {
        let mut byte_idx = 0;
        for (i, (b_idx, _)) in self.input_buffer.char_indices().enumerate() {
            if i == self.input_cursor {
                byte_idx = b_idx;
                break;
            }
            byte_idx = self.input_buffer.len();
        }
        self.input_buffer.insert(byte_idx, c);
        self.input_cursor += 1;
    }

    pub fn input_insert_str(&mut self, s: &str) {
        for c in s.chars() {
            self.input_insert_char(c);
        }
    }

    pub fn input_backspace(&mut self) {
        if self.input_cursor > 0 {
            self.input_cursor -= 1;
            let mut byte_idx = 0;
            for (i, (b_idx, _)) in self.input_buffer.char_indices().enumerate() {
                if i == self.input_cursor {
                    byte_idx = b_idx;
                    break;
                }
            }
            if byte_idx < self.input_buffer.len() {
                self.input_buffer.remove(byte_idx);
            }
        }
    }

    pub fn input_delete(&mut self) {
        let mut byte_idx = 0;
        let mut found = false;
        for (i, (b_idx, _)) in self.input_buffer.char_indices().enumerate() {
            if i == self.input_cursor {
                byte_idx = b_idx;
                found = true;
                break;
            }
        }
        if found && byte_idx < self.input_buffer.len() {
            self.input_buffer.remove(byte_idx);
        }
    }

    pub fn input_cursor_left(&mut self) {
        if self.input_cursor > 0 {
            self.input_cursor -= 1;
        }
    }

    pub fn input_cursor_right(&mut self) {
        let char_count = self.input_buffer.chars().count();
        if self.input_cursor < char_count {
            self.input_cursor += 1;
        }
    }

    pub fn input_cursor_home(&mut self) {
        self.input_cursor = 0;
    }

    pub fn input_cursor_end(&mut self) {
        self.input_cursor = self.input_buffer.chars().count();
    }

    pub fn input_clear(&mut self) -> String {
        let msg = self.input_buffer.clone();
        self.input_buffer.clear();
        self.input_cursor = 0;
        msg
    }

    // Palette searching (prefixing query with '*' filters servers only)
    pub fn get_palette_items(&self) -> Vec<PaletteItem> {
        let matcher = SkimMatcherV2::default();
        let raw_query = self.command_palette_query.trim();
        let (servers_only, query) = if let Some(rest) = raw_query.strip_prefix('*') {
            (true, rest.trim().to_lowercase())
        } else {
            (false, raw_query.to_lowercase())
        };

        let mut items = Vec::new();

        // 1. Direct Messages & Saved Notes (skipped in '*'-prefixed server mode)
        if !servers_only {
            for dm in &self.dms {
                let acc_id = self.account_for_channel(&dm.id);
                let cur_uid = self.current_user_for_account(acc_id).map(|u| u.id.as_str());
                let inst_tag = self.instance_tag_for_account(acc_id);
                let title = dm.display_name(&self.users, cur_uid);
                let (display_title, subtitle) = if dm.is_saved_messages() {
                    let t = match inst_tag {
                        Some(tag) => format!("📝 {} ({})", title, tag),
                        None => format!("📝 {}", title),
                    };
                    let sub = match inst_tag {
                        Some(tag) => format!("Saved Notes ({})", tag),
                        None => "Saved Notes".to_string(),
                    };
                    (t, sub)
                } else {
                    let t = match inst_tag {
                        Some(tag) => format!("@ {} ({})", title, tag),
                        None => format!("@ {}", title),
                    };
                    (t, "Direct Message".to_string())
                };
                items.push(PaletteItem {
                    id: dm.id.clone(),
                    title: display_title,
                    subtitle,
                    item_type: PaletteItemType::DirectMessage,
                    server_id: None,
                });
            }
        }

        // 2. Servers
        for server in &self.servers {
            items.push(PaletteItem {
                id: server.id.clone(),
                title: server.name.clone(),
                subtitle: "Server".to_string(),
                item_type: PaletteItemType::Server,
                server_id: Some(server.id.clone()),
            });

            // 3. Channels in servers (skipped in '*'-prefixed server mode)
            if !servers_only {
                if let Some(ch_ids) = self.server_channels.get(&server.id) {
                    for cid in ch_ids {
                        if let Some(ch) = self.channels.get(cid) {
                            let name = ch.name.as_deref().unwrap_or("channel");
                            let prefix = if ch.channel_type == "VoiceChannel" { "🔊" } else { "#" };
                            items.push(PaletteItem {
                                id: ch.id.clone(),
                                title: format!("{} {}", prefix, name),
                                subtitle: format!("in {}", server.name),
                                item_type: PaletteItemType::Channel,
                                server_id: Some(server.id.clone()),
                            });
                        }
                    }
                }
            }
        }

        if query.is_empty() {
            return items;
        }

        let mut scored_items: Vec<(i64, PaletteItem)> = items
            .into_iter()
            .filter_map(|item| {
                let score1 = matcher.fuzzy_match(&item.title.to_lowercase(), &query);
                let score2 = matcher.fuzzy_match(&item.subtitle.to_lowercase(), &query);
                let best = score1.max(score2);
                best.map(|score| (score, item))
            })
            .collect();

        scored_items.sort_by(|a, b| b.0.cmp(&a.0));
        scored_items.into_iter().map(|(_, item)| item).collect()
    }

    pub fn load_demo_data(&mut self) {
        self.is_demo_mode = true;
        self.users.clear();
        self.servers.clear();
        self.channels.clear();
        self.server_channels.clear();
        self.dms.clear();
        self.members.clear();
        self.messages.clear();
        self.unread_counts.clear();
        self.mention_counts.clear();

        // Current user
        self.current_user = Some(User {
            id: "user_me".to_string(),
            username: "rustacean".to_string(),
            display_name: Some("Ferris".to_string()),
            status: Some(UserStatus {
                text: Some("Hacking in Rust & Ratatui 🦀".to_string()),
                presence: Some(Presence::Online),
            }),
            online: Some(true),
            ..Default::default()
        });

        // Other users
        let users_data = vec![
            ("user_alice", "alice", "Alice Wonder", Presence::Online, "Building Stoat TUI client"),
            ("user_bob", "bob_dev", "Bob Builder", Presence::Idle, "Afk getting coffee ☕"),
            ("user_charlie", "charlie_z", "Charlie", Presence::Busy, "Do Not Disturb - Deep coding"),
            ("user_dana", "dana", "Dana Scully", Presence::Offline, ""),
            ("user_eve", "stoat_bot", "Stoat Gateway Bot", Presence::Online, "Automated CI/CD Assistant"),
        ];

        for (uid, uname, dname, presence, stext) in users_data {
            self.users.insert(
                uid.to_string(),
                User {
                    id: uid.to_string(),
                    username: uname.to_string(),
                    display_name: Some(dname.to_string()),
                    status: Some(UserStatus {
                        text: if stext.is_empty() { None } else { Some(stext.to_string()) },
                        presence: Some(presence.clone()),
                    }),
                    online: Some(presence != Presence::Offline),
                    ..Default::default()
                },
            );
        }

        // Servers
        let s1 = Server {
            id: "srv_stoat".to_string(),
            name: "Stoat Official".to_string(),
            description: Some("Official community server for the Stoat chat platform".to_string()),
            channels: vec!["ch_stoat_welcome".to_string(), "ch_stoat_general".to_string(), "ch_stoat_dev".to_string(), "ch_stoat_voice".to_string()],
            categories: Some(vec![
                Category {
                    id: "cat_welcome".to_string(),
                    title: "WELCOME".to_string(),
                    channels: vec!["ch_stoat_welcome".to_string()],
                },
                Category {
                    id: "cat_text".to_string(),
                    title: "TEXT CHANNELS".to_string(),
                    channels: vec!["ch_stoat_general".to_string(), "ch_stoat_dev".to_string()],
                },
                Category {
                    id: "cat_voice".to_string(),
                    title: "VOICE LOUNGE".to_string(),
                    channels: vec!["ch_stoat_voice".to_string()],
                },
            ]),
            roles: Some({
                let mut r = HashMap::new();
                r.insert("role_admin".to_string(), Role { name: "Core Team".to_string(), colour: Some("#FD6671".to_string()), rank: Some(10) });
                r.insert("role_mod".to_string(), Role { name: "Moderator".to_string(), colour: Some("#5970FD".to_string()), rank: Some(5) });
                r.insert("role_member".to_string(), Role { name: "Member".to_string(), colour: None, rank: Some(1) });
                r
            }),
            ..Default::default()
        };

        let s2 = Server {
            id: "srv_rust".to_string(),
            name: "Rustaceans Lounge".to_string(),
            description: Some("Async systems programming & terminal UI craftsmanship".to_string()),
            channels: vec!["ch_rust_general".to_string(), "ch_rust_ratatui".to_string()],
            categories: Some(vec![
                Category {
                    id: "cat_rust".to_string(),
                    title: "RUST DISCUSSIONS".to_string(),
                    channels: vec!["ch_rust_general".to_string(), "ch_rust_ratatui".to_string()],
                },
            ]),
            roles: None,
            ..Default::default()
        };

        // Channels
        let ch_list = vec![
            Channel {
                id: "ch_stoat_welcome".to_string(),
                channel_type: "TextChannel".to_string(),
                server: Some("srv_stoat".to_string()),
                name: Some("announcements".to_string()),
                description: Some("Official announcements, releases, and platform updates".to_string()),
                ..Default::default()
            },
            Channel {
                id: "ch_stoat_general".to_string(),
                channel_type: "TextChannel".to_string(),
                server: Some("srv_stoat".to_string()),
                name: Some("general".to_string()),
                description: Some("General discussion for all Stoat community members".to_string()),
                ..Default::default()
            },
            Channel {
                id: "ch_stoat_dev".to_string(),
                channel_type: "TextChannel".to_string(),
                server: Some("srv_stoat".to_string()),
                name: Some("development".to_string()),
                description: Some("Architecture, API discussion, and Bonfire gateway debugging".to_string()),
                ..Default::default()
            },
            Channel {
                id: "ch_stoat_voice".to_string(),
                channel_type: "VoiceChannel".to_string(),
                server: Some("srv_stoat".to_string()),
                name: Some("Lounge 🔊".to_string()),
                description: Some("Voice hangout for developers".to_string()),
                ..Default::default()
            },
            Channel {
                id: "ch_rust_general".to_string(),
                channel_type: "TextChannel".to_string(),
                server: Some("srv_rust".to_string()),
                name: Some("general-rust".to_string()),
                description: Some("Chat about Rust 2024 edition, tokio, and ownership".to_string()),
                ..Default::default()
            },
            Channel {
                id: "ch_rust_ratatui".to_string(),
                channel_type: "TextChannel".to_string(),
                server: Some("srv_rust".to_string()),
                name: Some("ratatui-dev".to_string()),
                description: Some("Building blazing fast, gorgeous terminal interfaces".to_string()),
                ..Default::default()
            },
            // DMs
            Channel {
                id: "dm_alice".to_string(),
                channel_type: "DirectMessage".to_string(),
                recipients: Some(vec!["user_me".to_string(), "user_alice".to_string()]),
                name: None,
                ..Default::default()
            },
            Channel {
                id: "dm_bob".to_string(),
                channel_type: "DirectMessage".to_string(),
                recipients: Some(vec!["user_me".to_string(), "user_bob".to_string()]),
                name: None,
                ..Default::default()
            },
        ];

        for ch in ch_list {
            if let Some(ref sid) = ch.server {
                self.server_channels.entry(sid.clone()).or_default().push(ch.id.clone());
            } else if ch.channel_type == "DirectMessage" {
                self.dms.push(ch.clone());
            }
            self.channels.insert(ch.id.clone(), ch);
        }

        self.servers = vec![s1, s2];

        // Members
        let s1_members = vec![
            Member {
                id: MemberId { server: "srv_stoat".to_string(), user: "user_alice".to_string() },
                nickname: Some("Alice [Core]".to_string()),
                roles: Some(vec!["role_admin".to_string()]),
                joined_at: Some("2026-01-01T00:00:00Z".to_string()),
                ..Default::default()
            },
            Member {
                id: MemberId { server: "srv_stoat".to_string(), user: "user_bob".to_string() },
                nickname: Some("Bob".to_string()),
                roles: Some(vec!["role_mod".to_string()]),
                ..Default::default()
            },
            Member {
                id: MemberId { server: "srv_stoat".to_string(), user: "user_charlie".to_string() },
                nickname: Some("Charlie".to_string()),
                roles: Some(vec!["role_member".to_string()]),
                ..Default::default()
            },
            Member {
                id: MemberId { server: "srv_stoat".to_string(), user: "user_dana".to_string() },
                nickname: Some("Dana".to_string()),
                roles: Some(vec!["role_member".to_string()]),
                ..Default::default()
            },
            Member {
                id: MemberId { server: "srv_stoat".to_string(), user: "user_eve".to_string() },
                nickname: Some("Stoat Bot [BOT]".to_string()),
                roles: Some(vec!["role_mod".to_string()]),
                ..Default::default()
            },
            Member {
                id: MemberId { server: "srv_stoat".to_string(), user: "user_me".to_string() },
                nickname: Some("Ferris 🦀".to_string()),
                roles: Some(vec!["role_admin".to_string()]),
                ..Default::default()
            },
        ];
        self.members.insert("srv_stoat".to_string(), s1_members);

        // Messages for ch_stoat_general
        let mut msg_reactions1 = HashMap::new();
        msg_reactions1.insert("🔥".to_string(), vec!["user_bob".to_string(), "user_charlie".to_string(), "user_me".to_string()]);
        msg_reactions1.insert("🦀".to_string(), vec!["user_me".to_string(), "user_alice".to_string()]);

        let msgs = vec![
            Message {
                id: "msg_1".to_string(),
                channel: "ch_stoat_general".to_string(),
                author: "user_alice".to_string(),
                content: Some("Welcome to **Stoat TUI**! Built with **Ratatui** + **Tokio** in 100% Rust.\n> Fast, responsive, keyboard-first, and fully mouse-accessible!".to_string()),
                reactions: Some(msg_reactions1),
                ..Default::default()
            },
            Message {
                id: "msg_2".to_string(),
                channel: "ch_stoat_general".to_string(),
                author: "user_bob".to_string(),
                content: Some("The layout is ultra slick! Love the 3-column Stoat desktop aesthetic.\nCheck out this snippet:\n```rust\nfn connect_gateway() -> Result<()> {\n    let ws = BonfireClient::connect(\"wss://ws.stoat.chat\");\n    println!(\"Connected!\");\n    Ok(())\n}\n```".to_string()),
                ..Default::default()
            },
            Message {
                id: "msg_3".to_string(),
                channel: "ch_stoat_general".to_string(),
                author: "user_charlie".to_string(),
                content: Some("You can cycle panes with `Tab` or jump directly with `Alt+1`, `Alt+2`, `Alt+3`.\nPress `Ctrl+P` anytime to open the fuzzy command palette!".to_string()),
                ..Default::default()
            },
            Message {
                id: "msg_4".to_string(),
                channel: "ch_stoat_general".to_string(),
                author: "user_eve".to_string(),
                content: Some("[BOT] Bonfire gateway heartbeat latency: **18ms**. All systems operational.\nVisit https://stoat.chat for documentation and API specifications.".to_string()),
                ..Default::default()
            },
        ];

        self.messages.insert("ch_stoat_general".to_string(), msgs);

        // Messages for announcement
        self.messages.insert("ch_stoat_welcome".to_string(), vec![
            Message {
                id: "msg_ann_1".to_string(),
                channel: "ch_stoat_welcome".to_string(),
                author: "user_alice".to_string(),
                content: Some("📢 **Stoat TUI v0.1.0 Released**\n\nFull mouse support, instant channel switching, markdown rendering, and live Bonfire sync enabled!".to_string()),
                ..Default::default()
            }
        ]);

        // Messages for DM
        self.messages.insert("dm_alice".to_string(), vec![
            Message {
                id: "msg_dm_1".to_string(),
                channel: "dm_alice".to_string(),
                author: "user_alice".to_string(),
                content: Some("Hey Ferris! Testing direct messages in the Stoat terminal client.".to_string()),
                ..Default::default()
            }
        ]);

        // Unread badge on dev channel
        self.unread_counts.insert("ch_stoat_dev".to_string(), 3);
        self.unread_counts.insert("dm_bob".to_string(), 1);

        // Default selection
        self.active_rail = ActiveRail::Server("srv_stoat".to_string());
        self.active_server_id = Some("srv_stoat".to_string());
        self.active_channel_id = Some("ch_stoat_general".to_string());
        self.gateway_status = GatewayStatus::Connected { latency_ms: 18 };
    }

    pub fn avatar_url_for_user_in_account(&self, account_id: &str, user: &User) -> String {
        let autumn_binding = self.autumn_url_for_account(account_id);
        let autumn = autumn_binding.trim_end_matches('/');
        if let Some(ref av) = user.avatar {
            if !av.id.is_empty() {
                return format!("{}/avatars/{}?max_side=128", autumn, av.id);
            }
        }
        let api = self.api_url_for_account(account_id).trim_end_matches('/');
        format!("{}/users/{}/default_avatar", api, user.id)
    }

    pub fn avatar_url_for_user(&self, user: &User) -> String {
        let acc = self.account_for_user(&user.id).to_string();
        self.avatar_url_for_user_in_account(&acc, user)
    }

    /// Returns an `ImageCache` key containing `account_id`, `user_id`, and `avatar._id`
    /// (or `"default"`) so a cached default avatar never shadows a real uploaded PFP.
    pub fn avatar_cache_key(&self, account_id: &str, user_id: &str, prefix: &str) -> String {
        let acc = if account_id.is_empty() {
            self.account_for_user(user_id)
        } else {
            account_id
        };
        let av_part = self
            .users
            .get(user_id)
            .and_then(|u| u.avatar.as_ref())
            .map(|av| av.id.trim())
            .filter(|id| !id.is_empty())
            .unwrap_or("default");
        format!("{}:{}:{}:{}", prefix, acc, user_id, av_part)
    }

    pub fn server_icon_url(&self, server: &Server) -> Option<String> {
        let acc = self.account_for_server(&server.id);
        let autumn_binding = self.autumn_url_for_account(acc);
        let autumn = autumn_binding.trim_end_matches('/');
        server.icon.as_ref().and_then(|ic| {
            if ic.id.is_empty() {
                None
            } else {
                Some(format!("{}/icons/{}?max_side=128", autumn, ic.id))
            }
        })
    }

    pub fn attachment_image_url(&self, file_id: &str) -> String {
        let acc = self.account_for_active_channel();
        self.attachment_image_url_in_account(acc, file_id)
    }

    pub fn attachment_image_url_in_account(&self, account_id: &str, file_id: &str) -> String {
        let autumn_binding = self.autumn_url_for_account(account_id);
        let autumn = autumn_binding.trim_end_matches('/');
        format!("{}/attachments/{}?max_side=800", autumn, file_id)
    }

    pub fn request_image(&mut self, key: String, url: String) {
        if let Some(ref mut cache) = self.image_cache {
            if !cache.contains(&key) && !cache.is_pending(&key) {
                cache.mark_pending(key.clone());
                if let Some(ref tx) = self.image_fetch_tx {
                    let _ = tx.send((key, url));
                }
            }
        }
    }

    pub fn request_user_avatar(&mut self, user_id: &str) {
        let acc = self.account_for_user(user_id).to_string();
        let key = self.avatar_cache_key(&acc, user_id, "avatar");
        self.request_user_avatar_with_key_in_account(&acc, user_id, &key);
    }

    pub fn request_user_avatar_with_key(&mut self, user_id: &str, key: &str) {
        let acc = self.account_for_user(user_id).to_string();
        self.request_user_avatar_with_key_in_account(&acc, user_id, key);
    }

    pub fn request_user_avatar_with_key_in_account(
        &mut self,
        account_id: &str,
        user_id: &str,
        key: &str,
    ) {
        let eff_acc = if account_id.is_empty() {
            self.account_for_user(user_id).to_string()
        } else {
            self.user_accounts
                .entry(user_id.to_string())
                .or_insert_with(|| account_id.to_string());
            account_id.to_string()
        };
        if let Some(user) = self.users.get(user_id).cloned() {
            let url = self.avatar_url_for_user_in_account(&eff_acc, &user);
            self.request_image(key.to_string(), url);
        } else {
            let _ = self.resolve_user_in_account(&eff_acc, user_id);
        }
    }
}

fn is_mention_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn contains_mention_token(haystack_lower: &str, needle_lower: &str) -> bool {
    if needle_lower.len() <= 1 {
        return false;
    }
    let mut start = 0;
    while let Some(rel) = haystack_lower[start..].find(needle_lower) {
        let idx = start + rel;
        let end = idx + needle_lower.len();
        let before_ok = haystack_lower[..idx]
            .chars()
            .next_back()
            .map(|c| !is_mention_word_char(c))
            .unwrap_or(true);
        let after_ok = haystack_lower[end..]
            .chars()
            .next()
            .map(|c| !is_mention_word_char(c))
            .unwrap_or(true);
        if before_ok && after_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

/// Returns `true` if `s` is a valid 26-character Crockford Base32 ULID.
pub fn is_ulid(s: &str) -> bool {
    const CROCKFORD: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    s.len() == 26
        && s.bytes()
            .all(|b| CROCKFORD.contains(&b.to_ascii_uppercase()))
}

/// Replaces `:ULID:` custom emoji tokens with `:{name}:` using `emoji_cache`,
/// skipping inline code (`` `...` ``) and fenced code blocks (```` ```...``` ````).
/// Unknown/loading ULIDs and Unicode emojis are left untouched.
/// Returns `(resolved_text, uncached_ulids_encountered)`.
pub fn resolve_custom_emojis_in_text(
    text: &str,
    emoji_cache: &HashMap<String, String>,
) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut missing = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut in_fenced = false;
    let mut in_inline = false;

    while i < bytes.len() {
        // Toggle fenced code block ```
        if !in_inline && text[i..].starts_with("```") {
            in_fenced = !in_fenced;
            out.push_str("```");
            i += 3;
            continue;
        }
        // Toggle inline code `
        if !in_fenced && bytes[i] == b'`' {
            in_inline = !in_inline;
            out.push('`');
            i += 1;
            continue;
        }
        // Check :ULID: when outside code
        if !in_fenced && !in_inline && bytes[i] == b':' && i + 27 < bytes.len() && bytes[i + 27] == b':' {
            let candidate = &text[i + 1..i + 27];
            if is_ulid(candidate) {
                if let Some(name) = emoji_cache.get(candidate) {
                    out.push(':');
                    out.push_str(name);
                    out.push(':');
                } else {
                    if !missing.iter().any(|m: &String| m == candidate) {
                        missing.push(candidate.to_string());
                    }
                    out.push_str(&text[i..i + 28]);
                }
                i += 28;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    (out, missing)
}

/// Replaces `<@ULID>` user mention tokens with `@{nickname_or_username}` outside
/// inline code (`` `...` ``) and fenced code blocks (```` ```...``` ````).
/// Non-ULID `<@...>` strings and uncached ULIDs are left untouched.
/// Returns `(resolved_text, uncached_user_ulids)`.
pub fn resolve_user_mentions_in_text(
    text: &str,
    users: &HashMap<String, User>,
    members: Option<&[Member]>,
) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut missing = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut in_fenced = false;
    let mut in_inline = false;

    while i < bytes.len() {
        if !in_inline && text[i..].starts_with("```") {
            in_fenced = !in_fenced;
            out.push_str("```");
            i += 3;
            continue;
        }
        if !in_fenced && bytes[i] == b'`' {
            in_inline = !in_inline;
            out.push('`');
            i += 1;
            continue;
        }
        // Check <@ULID> (2 + 26 + 1 = 29 bytes)
        if !in_fenced
            && !in_inline
            && bytes[i] == b'<'
            && i + 28 < bytes.len()
            && bytes[i + 1] == b'@'
            && bytes[i + 28] == b'>'
        {
            let candidate = &text[i + 2..i + 28];
            if is_ulid(candidate) {
                let nick = members.and_then(|list| {
                    list.iter()
                        .find(|m| m.id.user == candidate)
                        .and_then(|m| m.nickname.as_deref())
                        .map(str::trim)
                        .filter(|n| !n.is_empty())
                });
                let resolved_name = nick.or_else(|| users.get(candidate).map(|u| u.name()));
                if let Some(name) = resolved_name {
                    out.push('@');
                    out.push_str(name);
                } else {
                    if !missing.iter().any(|m: &String| m == candidate) {
                        missing.push(candidate.to_string());
                    }
                    out.push_str(&text[i..i + 29]);
                }
                i += 29;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    (out, missing)
}
