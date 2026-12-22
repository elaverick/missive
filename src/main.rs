use missive::archive::{Archive, MessageRecord, SearchQuery};
use missive::microsoft::{FetchedMessage, MicrosoftSession};
use missive::render::{
    blocked_remote_image_count, build_email_document_with_remote_images,
    consume_wry_html_navigation_allowance, navigation_policy, EmailRenderStyle,
    NavigationPolicy, ReaderFont,
};
use raw_window_handle::HasWindowHandle;
#[cfg(any(target_os = "linux", target_os = "windows"))]
use raw_window_handle::RawWindowHandle;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{NewWindowResponse, Rect as WryRect, WebView, WebViewBuilder};
use eframe::egui::{
    self, Align, Align2, Color32, FontFamily, FontId, Frame, Id, Layout, Margin, Pos2, Rect,
    RichText, Sense, Stroke, Vec2,
};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{SystemTime, UNIX_EPOCH};
#[cfg(target_os = "windows")]
use std::time::{Duration, Instant};

static DARK_MODE: AtomicBool = AtomicBool::new(false);
static COMPOSE_PLACEHOLDER_SEQUENCE: AtomicU64 = AtomicU64::new(0);

const COMPOSE_PLACEHOLDERS: [&str; 9] = [
    "put it into words...",
    "gather your thoughts...",
    "take a moment...",
    "leave it on the page...",
    "set it down here...",
    "say it plainly...",
    "when you are ready...",
    "a quiet place to begin...",
    "write it as it comes...",
];

#[derive(Clone)]
struct Email {
    sender: String,
    subject: String,
    preview: String,
    date: String,
    address: String,
    time: String,
    body: Vec<String>,
    body_html: Option<String>,
    remote_images_blocked: usize,
    unread: bool,
    message_id: String,
}

fn compact_list_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl From<MessageRecord> for Email {
    fn from(message: MessageRecord) -> Self {
        let body_html = message.body_html;
        let remote_images_blocked = body_html
            .as_deref()
            .and_then(|html| blocked_remote_image_count(html).ok())
            .unwrap_or(0);

        Self {
            sender: compact_list_text(&message.sender_name).to_lowercase(),
            subject: compact_list_text(&message.subject),
            preview: compact_list_text(&message.preview),
            date: message.display_date,
            address: message.sender_address,
            time: message.display_time,
            body: message.body_text.split("\n\n").map(str::to_string).collect(),
            body_html,
            remote_images_blocked,
            unread: message.unread,
            message_id: message.message_id,
        }
    }
}
const TOP_NAV_SECTIONS: [&str; 5] = ["inbox", "drafts", "archive", "sent", "settings"];



#[derive(Clone, Copy)]
enum WindowControl {
    Close,
    Maximize,
    Minimize,
}

#[derive(Clone)]
struct LinkedAccount {
    address: String,
    label: String,
    kind: String,
}

struct MissiveApp {
    selected: usize,
    list_column_ratio: f32,
    archive: Option<Archive>,
    emails: Vec<Email>,
    last_search: String,
    section: &'static str,
    search_open: bool,
    search: String,
    window_controls_open: bool,
    compose_open: bool,
    compose_placeholder: &'static str,
    compose_to: String,
    compose_cc_visible: bool,
    compose_bcc_visible: bool,
    compose_cc: String,
    compose_bcc: String,
    compose_subject: String,
    compose_body: String,
    reply: String,
    notice: Option<String>,

    settings_page: &'static str,
    profile_editing: bool,
    profile_name: String,
    profile_email: String,
    profile_signature: String,
    profile_status: String,
    profile_timezone: String,
    linked_accounts: Vec<LinkedAccount>,
    default_account: usize,
    account_dialog_open: bool,
    editing_account: Option<usize>,
    account_type: String,
    account_email: String,
    account_password: String,
    incoming_server: String,
    outgoing_server: String,
    account_label: String,
    microsoft_session: Option<MicrosoftSession>,
    microsoft_sign_in: Option<Receiver<Result<MicrosoftSession, String>>>,
    microsoft_sync: Option<Receiver<Result<(MicrosoftSession, Vec<FetchedMessage>), String>>>,
    microsoft_status: String,
    stillness_frequency: String,
    notifications_enabled: bool,
    quiet_hours_enabled: bool,
    quiet_hours_start: String,
    quiet_hours_end: String,
    reading_font: String,
    reading_size: String,
    dark_mode: bool,
    flow_auto_archive: bool,
    privacy_notice: Option<String>,
    remote_images_allowed: HashSet<String>,

    html_webview: Option<WebView>,
    html_webview_document: Option<String>,
    html_webview_message_id: Option<String>,
    html_webview_error: Option<String>,
    html_webview_bounds: Option<Rect>,
    html_webview_background: Option<(u8, u8, u8, u8)>,
    html_webview_navigation_allowance: Option<Arc<AtomicBool>>,
    #[cfg(target_os = "windows")]
    html_webview_create_after: Option<Instant>,
}

impl Default for MissiveApp {
    fn default() -> Self {
        let mut archive = None;
        let mut emails = Vec::new();
        let mut archive_notice = None;
        match Archive::open_default() {
            Ok(mut store) => {
                if let Err(error) = store.seed_if_empty() {
                    archive_notice = Some(format!("The local archive could not be seeded: {error}"));
                }
                match store.list_messages() {
                    Ok(messages) => emails = messages.into_iter().map(Email::from).collect(),
                    Err(error) => archive_notice = Some(format!("The local archive could not be read: {error}")),
                }
                archive = Some(store);
            }
            Err(error) => archive_notice = Some(format!("The local archive could not be opened: {error}")),
        }
        if std::env::var_os("MISSIVE_HTML_PREVIEW").is_some() {
            if let Some(email) = emails.first_mut() {
                email.body_html = Some(
                    r#"<p>This message is rendered by Missive's native <strong>Wry</strong> WebView.</p>
                       <p>The preview verifies real HTML layout, typography and scrolling.</p>
                       <img src="https://images.example.test/preview.jpg" alt="Remote image preview">
                       <p><a href="https://example.com/">External links open outside Missive.</a></p>"#
                        .to_string(),
                );
                email.remote_images_blocked = email
                    .body_html
                    .as_deref()
                    .and_then(|html| blocked_remote_image_count(html).ok())
                    .unwrap_or(0);
            }
        }
        Self {
            archive,
            emails,
            last_search: String::new(),
            selected: 0,
            list_column_ratio: 0.3022,
            section: if std::env::var_os("MISSIVE_SETTINGS_PREVIEW").is_some() {
                "settings"
            } else {
                "inbox"
            },
            search_open: false,
            search: String::new(),
            window_controls_open: false,
            compose_open: false,
            compose_placeholder: COMPOSE_PLACEHOLDERS[0],
            compose_to: String::new(),
            compose_cc_visible: false,
            compose_bcc_visible: false,
            compose_cc: String::new(),
            compose_bcc: String::new(),
            compose_subject: String::new(),
            compose_body: String::new(),
            reply: String::new(),
            notice: archive_notice,

            settings_page: "user",
            profile_editing: false,
            profile_name: "Julian Vance".to_string(),
            profile_email: "j.vance@archival.net".to_string(),
            profile_signature: "Warmly,\nJulian".to_string(),
            profile_status: "In the clearing • 09:00 – 17:00".to_string(),
            profile_timezone: "London, UK • GMT".to_string(),
            linked_accounts: vec![
                LinkedAccount {
                    address: "j.vance@archival.net".to_string(),
                    label: "personal".to_string(),
                    kind: "IMAP".to_string(),
                },
                LinkedAccount {
                    address: "j.vance@studio.co".to_string(),
                    label: "studio".to_string(),
                    kind: "IMAP".to_string(),
                },
            ],
            default_account: 0,
            account_dialog_open: false,
            editing_account: None,
            account_type: "IMAP".to_string(),
            account_email: String::new(),
            account_password: String::new(),
            incoming_server: String::new(),
            outgoing_server: String::new(),
            account_label: String::new(),
            microsoft_session: None,
            microsoft_sign_in: None,
            microsoft_sync: None,
            microsoft_status: "Connect a Microsoft account to fetch your Outlook or Hotmail inbox.".to_string(),
            stillness_frequency: "Every 15 minutes".to_string(),
            notifications_enabled: true,
            quiet_hours_enabled: false,
            quiet_hours_start: "18:00".to_string(),
            quiet_hours_end: "08:00".to_string(),
            reading_font: "Serif".to_string(),
            reading_size: "Default".to_string(),
            dark_mode: std::env::var_os("MISSIVE_DARK_PREVIEW").is_some(),
            flow_auto_archive: false,
            privacy_notice: None,
            remote_images_allowed: HashSet::new(),

            html_webview: None,
            html_webview_document: None,
            html_webview_message_id: None,
            html_webview_error: None,
            html_webview_bounds: None,
            html_webview_background: None,
            html_webview_navigation_allowance: None,
            #[cfg(target_os = "windows")]
            html_webview_create_after: None,
        }
    }
}

fn message_list_width(columns_width: f32, preferred_ratio: f32) -> f32 {
    const MIN_LIST_WIDTH: f32 = 270.0;
    const MAX_LIST_WIDTH: f32 = 520.0;
    const MIN_READING_WIDTH: f32 = 240.0;

    let maximum = (columns_width - MIN_READING_WIDTH)
        .max(MIN_LIST_WIDTH)
        .min(MAX_LIST_WIDTH);
    (columns_width * preferred_ratio).clamp(MIN_LIST_WIDTH, maximum)
}

fn missive_font_definitions() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "missive_noto_serif".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/fonts/NotoSerif-Regular.ttf"
        ))),
    );
    fonts.families.insert(
        FontFamily::Name("serif".into()),
        vec!["missive_noto_serif".to_owned()],
    );
    fonts
}

fn configure_egui_context(ctx: &egui::Context) {
    // Register the bundled serif font before any widgets are laid out.
    ctx.set_fonts(missive_font_definitions());
    ctx.set_visuals(egui::Visuals::light());
}

impl MissiveApp {
    fn ink() -> Color32 {
        if DARK_MODE.load(Ordering::Relaxed) {
            Color32::from_rgb(229, 226, 216)
        } else {
            Color32::from_rgb(42, 40, 35)
        }
    }
    fn muted() -> Color32 {
        if DARK_MODE.load(Ordering::Relaxed) {
            Color32::from_rgb(166, 163, 153)
        } else {
            Color32::from_rgb(119, 116, 107)
        }
    }
    fn faint() -> Color32 {
        if DARK_MODE.load(Ordering::Relaxed) {
            Color32::from_rgb(120, 117, 108)
        } else {
            Color32::from_rgb(164, 160, 149)
        }
    }
    fn line() -> Color32 {
        if DARK_MODE.load(Ordering::Relaxed) {
            Color32::from_rgb(68, 66, 59)
        } else {
            Color32::from_rgb(226, 222, 211)
        }
    }
    fn paper() -> Color32 {
        if DARK_MODE.load(Ordering::Relaxed) {
            Color32::from_rgb(34, 35, 33)
        } else {
            Color32::from_rgb(253, 251, 242)
        }
    }

    fn fade_color(color: Color32, y: f32, fade_start: f32, fade_end: f32) -> Color32 {
        let t = ((y - fade_start) / (fade_end - fade_start)).clamp(0.0, 1.0);
        let eased = t * t * (3.0 - 2.0 * t);
        let opacity = 1.0 - eased * 0.58;
        Color32::from_rgba_unmultiplied(
            color.r(),
            color.g(),
            color.b(),
            (color.a() as f32 * opacity) as u8,
        )
    }

    fn compose_button_visible(section: &str, search_expanded: bool) -> bool {
        section != "settings" && !search_expanded
    }

    fn pointer_over_search(
        pointer: Option<Pos2>,
        search_hover_zone: Rect,
        compose_rect: Option<Rect>,
    ) -> bool {
        pointer.is_some_and(|position| {
            search_hover_zone.contains(position)
                && !compose_rect.is_some_and(|rect| rect.contains(position))
        })
    }

    fn compose_placeholder_index(entropy: u64) -> usize {
        let mut value = entropy.wrapping_add(0x9E37_79B9_7F4A_7C15);
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((value ^ (value >> 31)) % COMPOSE_PLACEHOLDERS.len() as u64) as usize
    }

    fn random_compose_placeholder() -> &'static str {
        let time_entropy = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        let sequence = COMPOSE_PLACEHOLDER_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let entropy = time_entropy ^ sequence.wrapping_mul(0xD6E8_FEB8_6659_FD93);
        COMPOSE_PLACEHOLDERS[Self::compose_placeholder_index(entropy)]
    }

    fn compose_placeholder_color(dark_mode: bool) -> Color32 {
        if dark_mode {
            Color32::from_rgb(157, 148, 129)
        } else {
            Color32::from_rgb(183, 170, 147)
        }
    }

    fn next_compose_recipient_visibility(
        cc_visible: bool,
        bcc_visible: bool,
        double_clicked_row: &str,
    ) -> (bool, bool) {
        match double_clicked_row {
            "to" => (true, bcc_visible),
            "cc" if cc_visible => (cc_visible, true),
            _ => (cc_visible, bcc_visible),
        }
    }

    fn compose_button_hover_fill(dark_mode: bool) -> Color32 {
        if dark_mode {
            // A warm, muted brown that remains distinct from the dark canvas.
            Color32::from_rgb(93, 81, 64)
        } else {
            // Soft taupe: visibly highlighted without turning the button pale.
            Color32::from_rgb(214, 202, 178)
        }
    }

    fn compose_button_hover_text(dark_mode: bool) -> Color32 {
        if dark_mode {
            Color32::from_rgb(244, 239, 226)
        } else {
            Color32::from_rgb(42, 40, 35)
        }
    }

    fn message_hover_color(dark_mode: bool, y: f32, fade_start: f32, fade_end: f32) -> Color32 {
        let background = if dark_mode {
            // Keep hover restrained in dark mode and distinct from the darker
            // selected-row treatment.
            Color32::from_rgb(26, 27, 25)
        } else {
            Color32::from_rgb(250, 248, 241)
        };
        Self::fade_color(background, y, fade_start, fade_end)
    }

    fn serif(size: f32) -> FontId {
        FontId::new(size, FontFamily::Name("serif".into()))
    }
    fn sans(size: f32) -> FontId {
        FontId::new(size, FontFamily::Proportional)
    }

    fn text(ui: &mut egui::Ui, text: &str, font: FontId, color: Color32) {
        ui.label(RichText::new(text).font(font).color(color));
    }

    fn sender_display_name(sender: &str) -> String {
        sender
            .split_whitespace()
            .map(|word| {
                let mut characters = word.chars();
                match characters.next() {
                    Some(first) => {
                        format!("{}{}", first.to_uppercase(), characters.as_str())
                    }
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn action_button(ui: &mut egui::Ui, label: &str) -> bool {
        let response = ui.add(
            egui::Button::new(
                RichText::new(label)
                    .font(Self::sans(11.5))
                    .color(Self::muted()),
            )
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .corner_radius(3.0)
            .min_size(Vec2::new(42.0, 26.0)),
        );
        if response.hovered() {
            ui.painter()
                .rect_filled(response.rect, 3.0, Color32::from_rgb(244, 241, 231));
        }
        response.clicked()
    }

    fn compose_action_button(ui: &mut egui::Ui, label: &str, dark_mode: bool) -> bool {
        // Keep egui's normal button sizing and hit target, but paint the label
        // ourselves after the hover fill so the highlight can never wash it out.
        let response = ui.add(
            egui::Button::new(
                RichText::new(label)
                    .font(Self::sans(11.5))
                    .color(Color32::TRANSPARENT),
            )
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .corner_radius(3.0)
            .min_size(Vec2::new(42.0, 26.0)),
        );
        let hovered = response.hovered();
        if hovered {
            ui.painter().rect_filled(
                response.rect,
                3.0,
                Self::compose_button_hover_fill(dark_mode),
            );
        }
        ui.painter().text(
            response.rect.center(),
            Align2::CENTER_CENTER,
            label,
            Self::sans(11.5),
            if hovered {
                Self::compose_button_hover_text(dark_mode)
            } else {
                Self::muted()
            },
        );
        response.clicked()
    }

    fn window_is_maximized(ctx: &egui::Context) -> bool {
        ctx.input(|input| input.viewport().maximized.unwrap_or(false))
    }

    fn toggle_window_maximized(ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(
            !Self::window_is_maximized(ctx),
        ));
    }

    fn window_control_button(
        ui: &mut egui::Ui,
        rect: Rect,
        control: WindowControl,
        maximized: bool,
        reveal: f32,
    ) -> bool {
        let response = ui.interact(
            rect,
            Id::new(("window_control", control as u8)),
            Sense::click(),
        );

        let reveal = reveal.clamp(0.0, 1.0);
        let scale = 0.62 + reveal * 0.38;
        let with_reveal = |color: Color32| {
            Color32::from_rgba_unmultiplied(
                color.r(),
                color.g(),
                color.b(),
                (color.a() as f32 * reveal) as u8,
            )
        };

        let is_close = matches!(control, WindowControl::Close);
        let dark_mode = DARK_MODE.load(Ordering::Relaxed);

        if response.hovered() && reveal > 0.8 {
            let background = if is_close {
                // Reuse the compose toolbar's restrained taupe/brown accent
                // instead of introducing a saturated warning red.
                Self::compose_button_hover_fill(dark_mode)
            } else {
                Color32::from_rgb(240, 237, 227)
            };
            ui.painter().rect_filled(rect, 5.0, with_reveal(background));
        }

        let foreground = if is_close && response.hovered() {
            Self::compose_button_hover_text(dark_mode)
        } else if response.hovered() {
            Self::ink()
        } else {
            Self::muted()
        };
        let foreground = with_reveal(foreground);
        let stroke = Stroke::new(1.6 * scale, foreground);
        let center = rect.center();
        let painter = ui.painter();

        match control {
            WindowControl::Close => {
                let arm = 5.5 * scale;
                painter.line_segment(
                    [center + Vec2::new(-arm, -arm), center + Vec2::new(arm, arm)],
                    stroke,
                );
                painter.line_segment(
                    [center + Vec2::new(arm, -arm), center + Vec2::new(-arm, arm)],
                    stroke,
                );
            }
            WindowControl::Maximize if maximized => {
                let offset = 2.0 * scale;
                let size = 12.0 * scale;
                let back =
                    Rect::from_center_size(center + Vec2::new(-offset, -offset), Vec2::splat(size));
                let front =
                    Rect::from_center_size(center + Vec2::new(offset, offset), Vec2::splat(size));
                Self::draw_outline(painter, back, stroke);
                Self::draw_outline(painter, front, stroke);
            }
            WindowControl::Maximize => {
                Self::draw_outline(
                    painter,
                    Rect::from_center_size(center, Vec2::splat(14.0 * scale)),
                    stroke,
                );
            }
            WindowControl::Minimize => {
                let half_width = 6.0 * scale;
                painter.line_segment(
                    [
                        Pos2::new(center.x - half_width, center.y + 5.0 * scale),
                        Pos2::new(center.x + half_width, center.y + 5.0 * scale),
                    ],
                    stroke,
                );
            }
        }
        response.clicked() && reveal >= 0.96
    }

    fn draw_outline(painter: &egui::Painter, rect: Rect, stroke: Stroke) {
        let top_left = rect.left_top();
        let top_right = rect.right_top();
        let bottom_left = rect.left_bottom();
        let bottom_right = rect.right_bottom();
        painter.line_segment([top_left, top_right], stroke);
        painter.line_segment([top_right, bottom_right], stroke);
        painter.line_segment([bottom_right, bottom_left], stroke);
        painter.line_segment([bottom_left, top_left], stroke);
    }

    fn draw_title_bar(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_space(22.0);
            Self::text(ui, "missive", Self::serif(19.0), Self::ink());
            Self::text(ui, "/", Self::sans(15.0), Self::faint());
            Self::text(ui, "mail", Self::serif(18.0), Self::muted());
            ui.add_space(30.0);

            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                for section in TOP_NAV_SECTIONS {
                    let selected = self.section == section;
                    let response = ui.add_sized(
                        Vec2::new(52.0, 36.0),
                        egui::Button::new(
                            RichText::new(section)
                                .font(Self::sans(12.5))
                                .color(if selected { Self::ink() } else { Self::muted() }),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .corner_radius(3.0),
                    );
                    if response.clicked() {
                        self.section = section;
                        if section == "settings" {
                            self.compose_open = false;
                        }
                    }
                    if selected {
                        ui.painter().circle_filled(
                            Pos2::new(response.rect.center().x, response.rect.bottom() - 2.0),
                            1.6,
                            Color32::from_rgb(196, 190, 174),
                        );
                    }
                }
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(18.0);

                // The close control uses the rightmost position, like native
                // Windows chrome. Maximise and minimise extend to its left.
                let (dot_slot, _) = ui.allocate_exact_size(Vec2::new(16.0, 32.0), Sense::hover());
                let dot_response =
                    ui.interact(dot_slot, Id::new("window_control_reveal"), Sense::hover());
                let button_size = Vec2::new(28.0, 28.0);
                let controls_zone = Rect::from_min_max(
                    Pos2::new(dot_slot.center().x - 78.0, dot_slot.top() - 3.0),
                    Pos2::new(dot_slot.right() + 3.0, dot_slot.bottom() + 3.0),
                );
                let pointer_inside_zone = ctx
                    .pointer_hover_pos()
                    .is_some_and(|position| controls_zone.contains(position));
                self.window_controls_open =
                    dot_response.hovered() || (self.window_controls_open && pointer_inside_zone);
                let reveal = ctx.animate_bool_responsive(
                    Id::new("window_controls_expansion"),
                    self.window_controls_open,
                );

                let center = dot_slot.center();
                let close_rect = Rect::from_center_size(center, button_size);
                let maximize_rect =
                    Rect::from_center_size(center + Vec2::new(-28.0, 0.0), button_size);
                let minimize_rect =
                    Rect::from_center_size(center + Vec2::new(-56.0, 0.0), button_size);

                if reveal > 0.01 {
                    if Self::window_control_button(
                        ui,
                        close_rect,
                        WindowControl::Close,
                        false,
                        reveal,
                    ) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }

                    let maximized = Self::window_is_maximized(ctx);
                    if Self::window_control_button(
                        ui,
                        maximize_rect,
                        WindowControl::Maximize,
                        maximized,
                        reveal,
                    ) {
                        Self::toggle_window_maximized(ctx);
                    }

                    if Self::window_control_button(
                        ui,
                        minimize_rect,
                        WindowControl::Minimize,
                        false,
                        reveal,
                    ) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                }

                if reveal < 0.99 {
                    let dot_alpha = ((1.0 - reveal) * 255.0) as u8;
                    ui.painter().circle_filled(
                        dot_slot.center(),
                        4.0 * (1.0 - reveal * 0.18),
                        Color32::from_rgba_unmultiplied(222, 218, 204, dot_alpha),
                    );
                }

                // Reserve the controls' footprint between the status dot and search.
                ui.add_space(78.0);
                ui.add_space(8.0);

                // A compact search affordance grows leftward into a rounded
                // input. egui's responsive boolean animation uses cubic easing.
                let (search_anchor, _) =
                    ui.allocate_exact_size(Vec2::new(82.0, 32.0), Sense::hover());
                let search_hover_zone = Rect::from_min_max(
                    Pos2::new(search_anchor.right() - 194.0, search_anchor.top()),
                    search_anchor.right_bottom(),
                );
                let compose_hover_exclusion = (self.section != "settings").then(|| {
                    Rect::from_min_max(
                        Pos2::new(search_anchor.left() - 14.0 - 82.0, search_anchor.top()),
                        Pos2::new(search_anchor.left() - 14.0, search_anchor.bottom()),
                    )
                });
                let pointer_position = ctx.pointer_hover_pos();
                let pointer_over_compose = pointer_position.is_some_and(|position| {
                    compose_hover_exclusion.is_some_and(|rect| rect.contains(position))
                });
                let pointer_over_search = Self::pointer_over_search(
                    pointer_position,
                    search_hover_zone,
                    compose_hover_exclusion,
                );
                // Compose wins when the pointer enters its own hit area, even
                // if the search field was previously focused.
                let search_target =
                    pointer_over_search || (self.search_open && !pointer_over_compose);
                let expansion = ui
                    .ctx()
                    .animate_bool_responsive(Id::new("search_expansion"), search_target);
                let search_width = 82.0 + expansion * 112.0;
                let search_rect = Rect::from_min_max(
                    Pos2::new(search_anchor.right() - search_width, search_anchor.top()),
                    search_anchor.right_bottom(),
                );
                if expansion > 0.01 {
                    ui.painter()
                        .rect_filled(search_rect, 10.0, Color32::from_rgb(249, 247, 239));
                    ui.painter().rect_stroke(
                        search_rect,
                        10.0,
                        Stroke::new(0.7_f32, Self::line()),
                        egui::StrokeKind::Inside,
                    );
                }

                let glass_center =
                    Pos2::new(search_rect.left() + 16.0, search_rect.center().y - 1.0);
                ui.painter()
                    .circle_stroke(glass_center, 4.5, Stroke::new(1.0_f32, Self::muted()));
                ui.painter().line_segment(
                    [
                        glass_center + Vec2::new(3.2, 3.2),
                        glass_center + Vec2::new(7.0, 7.0),
                    ],
                    Stroke::new(1.0_f32, Self::muted()),
                );

                if expansion > 0.62 {
                    let edit_rect = Rect::from_min_max(
                        Pos2::new(search_rect.left() + 31.0, search_rect.top() + 4.0),
                        Pos2::new(search_rect.right() - 9.0, search_rect.bottom() - 4.0),
                    );
                    let edit = ui.put(
                        edit_rect,
                        egui::TextEdit::singleline(&mut self.search)
                            .font(Self::sans(11.5))
                            .text_color(Self::ink())
                            .hint_text("search")
                            .frame(false),
                    );
                    self.search_open = edit.has_focus() && !pointer_over_compose;
                } else {
                    ui.painter().text(
                        Pos2::new(search_rect.left() + 31.0, search_rect.center().y),
                        Align2::LEFT_CENTER,
                        "search",
                        Self::sans(11.5),
                        Self::muted(),
                    );
                }

                if Self::compose_button_visible(self.section, search_target) {
                    ui.add_space(14.0);
                    let (compose_rect, compose) =
                        ui.allocate_exact_size(Vec2::new(82.0, 32.0), Sense::click());
                    if compose.hovered() {
                        ui.painter().rect_filled(
                            compose_rect.shrink2(Vec2::new(1.0, 1.0)),
                            6.0,
                            Self::compose_button_hover_fill(self.dark_mode),
                        );
                        ui.painter().rect_stroke(
                            compose_rect.shrink2(Vec2::new(1.0, 1.0)),
                            6.0,
                            Stroke::new(0.6_f32, Self::line()),
                            egui::StrokeKind::Inside,
                        );
                    }
                    ui.painter().text(
                        compose_rect.center(),
                        Align2::CENTER_CENTER,
                        "+  compose",
                        Self::sans(11.5),
                        if compose.hovered() {
                            Self::ink()
                        } else {
                            Self::muted()
                        },
                    );
                    if compose.clicked() {
                        self.compose_placeholder = Self::random_compose_placeholder();
                        self.compose_to.clear();
                        self.compose_cc.clear();
                        self.compose_bcc.clear();
                        self.compose_cc_visible = false;
                        self.compose_bcc_visible = false;
                        self.compose_subject.clear();
                        self.compose_body.clear();
                        self.compose_open = true;
                        self.notice = None;
                    }
                }

                ui.add_space(18.0);
            });
        });
    }

    fn settings_rule(ui: &mut egui::Ui) {
        ui.painter().line_segment(
            [
                ui.cursor().left_top(),
                Pos2::new(ui.cursor().right(), ui.cursor().top()),
            ],
            Stroke::new(0.7_f32, Self::line()),
        );
    }

    fn settings_heading(ui: &mut egui::Ui, title: &str) {
        Self::text(ui, title, Self::serif(19.0), Self::ink());
        ui.add_space(16.0);
        Self::settings_rule(ui);
        ui.add_space(14.0);
    }

    fn settings_nav_button(&mut self, ui: &mut egui::Ui, page: &'static str) {
        let active = self.settings_page == page;
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            let (dot_rect, _) = ui.allocate_exact_size(Vec2::new(5.0, 28.0), Sense::hover());
            if active {
                ui.painter().circle_filled(
                    Pos2::new(dot_rect.center().x, dot_rect.center().y),
                    2.0,
                    Color32::from_rgb(204, 197, 181),
                );
            }
            let response = ui.add_sized(
                Vec2::new(132.0, 28.0),
                egui::Button::new(RichText::new(page).font(Self::sans(12.5)).color(if active {
                    Self::ink()
                } else {
                    Self::muted()
                }))
                .fill(Color32::TRANSPARENT)
                .stroke(Stroke::NONE)
                .corner_radius(3.0),
            );
            if response.clicked() {
                self.settings_page = page;
                self.privacy_notice = None;
            }
        });
    }

    fn settings_field(
        ui: &mut egui::Ui,
        label: &str,
        value: &mut String,
        editable: bool,
        multiline: bool,
    ) {
        let row_height = if multiline { 76.0 } else { 44.0 };
        let (row, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), row_height), Sense::hover());
        let value_x = row.left() + 114.0;

        ui.painter().text(
            Pos2::new(row.left(), row.center().y),
            Align2::LEFT_CENTER,
            label,
            Self::sans(11.5),
            Self::muted(),
        );

        if editable {
            let editor_rect = if multiline {
                Rect::from_min_max(
                    Pos2::new(value_x, row.top() + 5.0),
                    Pos2::new(row.right(), row.bottom() - 5.0),
                )
            } else {
                Rect::from_min_max(
                    Pos2::new(value_x, row.center().y - 15.0),
                    Pos2::new(row.right(), row.center().y + 15.0),
                )
            };
            if multiline {
                ui.put(
                    editor_rect,
                    egui::TextEdit::multiline(value)
                        .font(Self::sans(12.5))
                        .text_color(Self::ink())
                        .frame(false),
                );
            } else {
                ui.put(
                    editor_rect,
                    egui::TextEdit::singleline(value)
                        .font(Self::sans(12.5))
                        .text_color(Self::ink())
                        .frame(false),
                );
            }
        } else {
            ui.painter().text(
                Pos2::new(
                    value_x,
                    if multiline {
                        row.top() + 7.0
                    } else {
                        row.center().y
                    },
                ),
                if multiline {
                    Align2::LEFT_TOP
                } else {
                    Align2::LEFT_CENTER
                },
                value,
                Self::sans(12.5),
                Self::ink(),
            );
        }
        Self::settings_rule(ui);
    }

    fn draw_user_settings(&mut self, ui: &mut egui::Ui) {
        Self::settings_heading(ui, "User Profile");
        ui.horizontal(|ui| {
            let (avatar, _) = ui.allocate_exact_size(Vec2::new(42.0, 42.0), Sense::hover());
            ui.painter()
                .rect_filled(avatar, 9.0, Color32::from_rgb(244, 241, 231));
            ui.painter().text(
                avatar.center(),
                Align2::CENTER_CENTER,
                self.profile_name
                    .split_whitespace()
                    .filter_map(|part| part.chars().next())
                    .take(2)
                    .collect::<String>(),
                Self::sans(16.0),
                Self::ink(),
            );
            ui.add_space(8.0);
            let _ = Self::action_button(ui, "update photo");
        });
        ui.add_space(18.0);
        Self::settings_rule(ui);
        Self::settings_field(
            ui,
            "display name",
            &mut self.profile_name,
            self.profile_editing,
            false,
        );
        Self::settings_field(
            ui,
            "primary email",
            &mut self.profile_email,
            self.profile_editing,
            false,
        );
        Self::settings_field(
            ui,
            "signature",
            &mut self.profile_signature,
            self.profile_editing,
            true,
        );
        Self::settings_field(
            ui,
            "status",
            &mut self.profile_status,
            self.profile_editing,
            false,
        );
        Self::settings_field(
            ui,
            "timezone",
            &mut self.profile_timezone,
            self.profile_editing,
            false,
        );
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if Self::action_button(
                ui,
                if self.profile_editing {
                    "cancel"
                } else {
                    "edit profile"
                },
            ) {
                self.profile_editing = !self.profile_editing;
            }
            if self.profile_editing && Self::action_button(ui, "save changes") {
                self.profile_editing = false;
                self.privacy_notice = Some("Profile changes saved locally.".to_string());
            }
            if let Some(message) = &self.privacy_notice {
                ui.add_space(10.0);
                Self::text(ui, message, Self::sans(11.0), Self::muted());
            }
        });
    }

    fn open_account_dialog(&mut self, editing: Option<usize>) {
        self.editing_account = editing;
        if let Some(index) = editing {
            if let Some(account) = self.linked_accounts.get(index) {
                self.account_email = account.address.clone();
                self.account_label = account.label.clone();
                self.account_type = account.kind.clone();
            }
        } else {
            self.account_type = "IMAP".to_string();
            self.account_email.clear();
            self.account_password.clear();
            self.incoming_server.clear();
            self.outgoing_server.clear();
            self.account_label.clear();
        }
        self.account_dialog_open = true;
    }

    fn draw_accounts_settings(&mut self, ui: &mut egui::Ui) {
        Self::settings_heading(ui, "Accounts");
        Self::text(ui, "Linked email accounts", Self::sans(11.5), Self::muted());
        ui.add_space(4.0);
        Self::text(ui, &self.microsoft_status, Self::sans(10.5), Self::faint());
        ui.add_space(10.0);
        for index in 0..self.linked_accounts.len() {
            let account = self.linked_accounts[index].clone();
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), 44.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    let address =
                        format!("{} — {} ({})", account.address, account.label, account.kind);
                    Self::text(ui, &address, Self::sans(12.0), Self::ink());
                    ui.add_space(12.0);
                    Self::text(ui, "•", Self::sans(10.0), Self::faint());
                    ui.add_space(8.0);
                    Self::text(ui, "connected", Self::sans(11.5), Self::muted());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if Self::action_button(ui, "remove") {
                            let removed = self.linked_accounts.remove(index);
                            if removed.kind == "Microsoft" {
                                self.microsoft_session = None;
                                self.microsoft_status = "Microsoft account disconnected. Its archived messages remain available.".to_string();
                            }
                            if self.default_account >= self.linked_accounts.len() {
                                self.default_account = self.linked_accounts.len().saturating_sub(1);
                            }
                        }
                        if Self::action_button(ui, "settings") {
                            self.open_account_dialog(Some(index));
                        }
                    });
                },
            );
            Self::settings_rule(ui);
        }

        ui.add_space(28.0);
        Self::text(
            ui,
            "Default sending identity",
            Self::sans(11.5),
            Self::muted(),
        );
        ui.add_space(8.0);
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), 44.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                if self.linked_accounts.is_empty() {
                    Self::text(ui, "No linked accounts", Self::sans(12.0), Self::muted());
                } else {
                    let selected = self.default_account.min(self.linked_accounts.len() - 1);
                    let label = format!(
                        "Primary address — {} ({})",
                        self.linked_accounts[selected].address,
                        self.linked_accounts[selected].label
                    );
                    Self::text(ui, &label, Self::sans(12.0), Self::ink());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if Self::action_button(ui, "change") {
                            self.default_account =
                                (self.default_account + 1) % self.linked_accounts.len();
                        }
                    });
                }
            },
        );
        Self::settings_rule(ui);
        ui.add_space(18.0);
        if Self::action_button(ui, "+ link another account") {
            self.open_account_dialog(None);
        }

        if self.account_dialog_open {
            let mut open = self.account_dialog_open;
            egui::Window::new("")
                .id(Id::new("account_configuration_dialog"))
                .title_bar(false)
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .frame(
                    Frame::new()
                        .fill(Self::paper())
                        .stroke(Stroke::new(0.8_f32, Self::line()))
                        .corner_radius(12.0)
                        .shadow(egui::Shadow {
                            offset: [0, 8],
                            blur: 28,
                            spread: 1,
                            color: Color32::from_rgba_unmultiplied(62, 57, 44, 38),
                        })
                        .inner_margin(Margin::same(18)),
                )
                .fixed_size(Vec2::new(390.0, 430.0))
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ui.ctx(), |ui| {
                    ui.horizontal(|ui| {
                        Self::text(ui, "Account", Self::serif(19.0), Self::ink());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if Self::action_button(ui, "×") {
                                self.account_dialog_open = false;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    Self::text(
                        ui,
                        "Connect and configure an existing mailbox.",
                        Self::sans(11.5),
                        Self::muted(),
                    );
                    ui.add_space(14.0);
                    Self::text(ui, "account type", Self::sans(11.0), Self::ink());
                    egui::ComboBox::from_id_salt("account_type")
                        .selected_text(&self.account_type)
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.account_type, "IMAP".to_string(), "IMAP");
                            ui.selectable_value(&mut self.account_type, "POP3".to_string(), "POP3");
                            ui.selectable_value(&mut self.account_type, "Microsoft".to_string(), "Microsoft account");
                        });
                    if self.account_type == "Microsoft" {
                        ui.add_space(18.0);
                        Self::text(ui, "Connect your Microsoft account", Self::serif(16.0), Self::ink());
                        ui.add_space(8.0);
                        Self::text(ui, "Missive will open your OS default browser for Microsoft sign-in. Your password stays with Microsoft; Missive receives permission to read your mail.", Self::sans(11.5), Self::muted());
                        ui.add_space(14.0);
                        let waiting = self.microsoft_sign_in.is_some();
                        if waiting {
                            Self::text(ui, "Waiting for Microsoft sign-in…", Self::sans(11.5), Self::muted());
                        } else if self.microsoft_sync.is_some() {
                            Self::text(ui, "Fetching your inbox…", Self::sans(11.5), Self::muted());
                        } else if Self::action_button(ui, "continue with Microsoft") {
                            self.begin_microsoft_sign_in();
                        }
                        ui.add_space(10.0);
                        Self::text(ui, &self.microsoft_status, Self::sans(10.5), Self::faint());
                        ui.add_space(14.0);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if Self::action_button(ui, "close") && !waiting {
                                self.account_dialog_open = false;
                            }
                        });
                    } else {
                    let input_width = ui.available_width();
                    for (label, value, hint, password) in [
                        (
                            "email address",
                            &mut self.account_email,
                            "address@domain.com",
                            false,
                        ),
                        ("password", &mut self.account_password, "app password", true),
                        (
                            "incoming server (imap)",
                            &mut self.incoming_server,
                            "imap.domain.com",
                            false,
                        ),
                        (
                            "outgoing server (smtp)",
                            &mut self.outgoing_server,
                            "smtp.domain.com",
                            false,
                        ),
                        (
                            "account label",
                            &mut self.account_label,
                            "e.g., archival, journal",
                            false,
                        ),
                    ] {
                        ui.add_space(8.0);
                        Self::text(ui, label, Self::sans(11.0), Self::ink());
                        let mut edit = egui::TextEdit::singleline(value).hint_text(hint);
                        if password {
                            edit = edit.password(true);
                        }
                        ui.add_sized(Vec2::new(input_width, 28.0), edit);
                    }
                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if Self::action_button(ui, "save") {
                            let address = self.account_email.trim().to_string();
                            if !address.is_empty() {
                                let account = LinkedAccount {
                                    address,
                                    label: if self.account_label.trim().is_empty() {
                                        "mailbox".to_string()
                                    } else {
                                        self.account_label.trim().to_string()
                                    },
                                    kind: self.account_type.clone(),
                                };
                                if let Some(index) = self.editing_account {
                                    if index < self.linked_accounts.len() {
                                        self.linked_accounts[index] = account;
                                    }
                                } else {
                                    self.linked_accounts.push(account);
                                    self.default_account = self.linked_accounts.len() - 1;
                                }
                                self.account_dialog_open = false;
                            }
                        }
                        if Self::action_button(ui, "cancel") {
                            self.account_dialog_open = false;
                        }
                    });
                    }
                });
            self.account_dialog_open = open && self.account_dialog_open;
        }
    }

    fn begin_microsoft_sign_in(&mut self) {
        let client_id = missive::microsoft::configured_client_id();
        match missive::microsoft::begin_sign_in(client_id) {
            Ok(receiver) => {
                self.microsoft_sign_in = Some(receiver);
                self.microsoft_status = "Waiting for Microsoft sign-in in your default browser…".to_string();
            }
            Err(error) => {
                self.microsoft_status = error;
                self.notice = Some("Microsoft sign-in could not be started.".to_string());
            }
        }
    }

    fn process_microsoft_events(&mut self) {
        let sign_in_result = self.microsoft_sign_in.as_ref().and_then(|receiver| {
            match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => Some(Err("Microsoft sign-in ended unexpectedly.".to_string())),
                Err(TryRecvError::Empty) => None,
            }
        });

        if let Some(result) = sign_in_result {
            self.microsoft_sign_in = None;
            match result {
                Ok(session) => {
                    let account = LinkedAccount {
                        address: session.email.clone(),
                        label: "personal".to_string(),
                        kind: "Microsoft".to_string(),
                    };
                    if let Some(existing) = self.linked_accounts.iter_mut().find(|item| {
                        item.kind == "Microsoft" && item.address.eq_ignore_ascii_case(&account.address)
                    }) {
                        *existing = account;
                    } else {
                        self.linked_accounts.push(account);
                        self.default_account = self.linked_accounts.len() - 1;
                    }
                    self.microsoft_status = format!("Connected as {}. Fetching the latest messages…", session.email);
                    match missive::microsoft::begin_inbox_fetch(session.clone(), 25) {
                        Ok(receiver) => {
                            self.microsoft_session = Some(session);
                            self.microsoft_sync = Some(receiver);
                        }
                        Err(error) => {
                            self.microsoft_session = Some(session);
                            self.microsoft_status = format!("Connected, but inbox sync could not start: {error}");
                        }
                    }
                }
                Err(error) => {
                    self.microsoft_status = error.clone();
                    self.notice = Some(error);
                }
            }
        }

        let sync_result = self.microsoft_sync.as_ref().and_then(|receiver| {
            match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => Some(Err("Microsoft inbox sync ended unexpectedly.".to_string())),
                Err(TryRecvError::Empty) => None,
            }
        });

        if let Some(result) = sync_result {
            self.microsoft_sync = None;
            match result {
                Ok((session, messages)) => {
                    self.microsoft_session = Some(session);
                    let mut imported = 0usize;
                    let mut failure = None;
                    if let Some(archive) = self.archive.as_mut() {
                        for message in messages {
                            match archive.ingest_mime(
                                &message.raw_mime,
                                message.unread,
                                vec![("folder".to_string(), "inbox".to_string())],
                            ) {
                                Ok(_) => imported += 1,
                                Err(error) => {
                                    failure = Some(error.to_string());
                                    break;
                                }
                            }
                        }
                    } else {
                        failure = Some("The local message archive is unavailable.".to_string());
                    }
                    if let Some(error) = failure {
                        self.microsoft_status = format!("Microsoft is connected, but some messages could not be archived: {error}");
                    } else {
                        self.microsoft_status = format!("Connected · {imported} inbox messages fetched and archived.");
                    }
                    self.last_search = "\0".to_string();
                    self.refresh_emails();
                    self.account_dialog_open = false;
                }
                Err(error) => {
                    self.microsoft_status = format!("Microsoft is connected, but the inbox could not be fetched: {error}");
                    self.notice = Some(error);
                }
            }
        }
    }

    fn draw_stillness_settings(&mut self, ui: &mut egui::Ui) {
        Self::settings_heading(ui, "Stillness");
        Self::text(
            ui,
            "Choose when Missive checks for new messages and how it lets you know.",
            Self::sans(12.5),
            Self::muted(),
        );
        ui.add_space(28.0);

        Self::text(ui, "Checking for new mail", Self::serif(16.0), Self::ink());
        ui.add_space(8.0);
        Self::text(
            ui,
            "How often should Missive look for new messages?",
            Self::sans(11.5),
            Self::muted(),
        );
        ui.add_space(8.0);
        egui::ComboBox::from_id_salt("mail_check_frequency")
            .selected_text(&self.stillness_frequency)
            .width(250.0)
            .show_ui(ui, |ui| {
                for frequency in [
                    "Every 5 minutes",
                    "Every 15 minutes",
                    "Every 30 minutes",
                    "Hourly",
                    "Manually",
                ] {
                    ui.selectable_value(
                        &mut self.stillness_frequency,
                        frequency.to_string(),
                        frequency,
                    );
                }
            });
        ui.add_space(28.0);
        Self::settings_rule(ui);
        ui.add_space(20.0);

        Self::text(ui, "Notifications", Self::serif(16.0), Self::ink());
        ui.add_space(10.0);
        ui.checkbox(
            &mut self.notifications_enabled,
            "Notify me when new mail arrives",
        );
        ui.add_space(6.0);
        ui.checkbox(
            &mut self.quiet_hours_enabled,
            "Keep notifications quiet during certain hours",
        );
        if self.quiet_hours_enabled {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                Self::text(ui, "From", Self::sans(11.5), Self::muted());
                ui.add_sized(
                    Vec2::new(90.0, 28.0),
                    egui::TextEdit::singleline(&mut self.quiet_hours_start),
                );
                ui.add_space(12.0);
                Self::text(ui, "until", Self::sans(11.5), Self::muted());
                ui.add_sized(
                    Vec2::new(90.0, 28.0),
                    egui::TextEdit::singleline(&mut self.quiet_hours_end),
                );
            });
        }
        ui.add_space(24.0);
        Self::settings_rule(ui);
        ui.add_space(12.0);
        Self::text(
            ui,
            "These preferences will control background checks and notifications when an email account is connected.",
            Self::sans(11.0),
            Self::faint(),
        );
    }

    fn draw_reading_settings(&mut self, ui: &mut egui::Ui) {
        Self::settings_heading(ui, "Reading & Type");
        Self::text(
            ui,
            "Shape the reading experience to suit your eyes and your pace.",
            Self::sans(12.5),
            Self::muted(),
        );
        ui.add_space(28.0);

        Self::text(ui, "Typography", Self::serif(16.0), Self::ink());
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            Self::text(ui, "Reading font", Self::sans(11.5), Self::muted());
            ui.add_space(26.0);
            egui::ComboBox::from_id_salt("reading_font")
                .selected_text(&self.reading_font)
                .width(190.0)
                .show_ui(ui, |ui| {
                    for font in ["Serif", "Sans serif", "System"] {
                        ui.selectable_value(&mut self.reading_font, font.to_string(), font);
                    }
                });
        });
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            Self::text(ui, "Text size", Self::sans(11.5), Self::muted());
            ui.add_space(39.0);
            egui::ComboBox::from_id_salt("reading_size")
                .selected_text(&self.reading_size)
                .width(190.0)
                .show_ui(ui, |ui| {
                    for size in ["Small", "Default", "Large", "Extra large"] {
                        ui.selectable_value(&mut self.reading_size, size.to_string(), size);
                    }
                });
        });
        ui.add_space(28.0);
        Self::settings_rule(ui);
        ui.add_space(20.0);
        Self::text(ui, "Appearance", Self::serif(16.0), Self::ink());
        ui.add_space(8.0);
        let theme_changed = ui.checkbox(&mut self.dark_mode, "Use dark appearance");
        if theme_changed.changed() {
            DARK_MODE.store(self.dark_mode, Ordering::Relaxed);
        }
        Self::text(
            ui,
            "The dark appearance preference applies in this preview; it is not yet saved across restarts.",
            Self::sans(11.0),
            Self::faint(),
        );
        ui.add_space(24.0);
        Self::settings_rule(ui);
        ui.add_space(16.0);
        Self::text(ui, "Reading preview", Self::sans(11.5), Self::muted());
        ui.add_space(8.0);
        let preview_size = match self.reading_size.as_str() {
            "Small" => 18.0,
            "Large" => 24.0,
            "Extra large" => 27.0,
            _ => 21.0,
        };
        ui.label(
            RichText::new("A quieter way to read.")
                .font(if self.reading_font == "Serif" {
                    Self::serif(preview_size)
                } else {
                    Self::sans(preview_size)
                })
                .color(Self::ink()),
        );
        Self::text(
            ui,
            "A little space around each thought makes room for the message itself.",
            Self::sans(12.0),
            Self::muted(),
        );
    }

    fn draw_flow_settings(&mut self, ui: &mut egui::Ui) {
        Self::settings_heading(ui, "Flow & Archive");
        Self::text(
            ui,
            "Decide what happens to messages as your inbox settles into order.",
            Self::sans(12.5),
            Self::muted(),
        );
        ui.add_space(28.0);
        Self::text(ui, "Inbox flow", Self::serif(16.0), Self::ink());
        ui.add_space(8.0);
        ui.checkbox(
            &mut self.flow_auto_archive,
            "Archive messages after they are marked as read",
        );
        Self::text(
            ui,
            "More archive rules and retention options will be available here.",
            Self::sans(11.0),
            Self::faint(),
        );
    }

    fn draw_privacy_settings(&mut self, ui: &mut egui::Ui) {
        Self::settings_heading(ui, "Data & Privacy");
        Self::text(
            ui,
            "Your correspondence belongs to you. These controls will make data handling visible and deliberate.",
            Self::sans(12.5),
            Self::muted(),
        );
        ui.add_space(28.0);
        Self::text(ui, "Your data", Self::serif(16.0), Self::ink());
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if Self::action_button(ui, "export settings") {
                self.privacy_notice =
                    Some("Settings export will be available with local storage.".to_string());
            }
            if Self::action_button(ui, "view local data") {
                self.privacy_notice =
                    Some("No account data is stored by this interface preview.".to_string());
            }
        });
        if let Some(message) = &self.privacy_notice {
            ui.add_space(12.0);
            Self::text(ui, message, Self::sans(11.5), Self::muted());
        }
        ui.add_space(22.0);
        Self::settings_rule(ui);
        ui.add_space(12.0);
        Self::text(
            ui,
            "Account credentials and message content are not connected or persisted in this UI-only build.",
            Self::sans(11.0),
            Self::faint(),
        );
    }

    fn draw_settings(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let available = ui.available_size();
        ui.allocate_ui_with_layout(available, Layout::left_to_right(Align::Min), |ui| {
            let sidebar_width = 170.0;
            ui.allocate_ui_with_layout(
                Vec2::new(sidebar_width, available.y),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.add_space(26.0);
                    for page in [
                        "user",
                        "accounts",
                        "stillness",
                        "reading & type",
                        "flow & archive",
                        "data & privacy",
                    ] {
                        self.settings_nav_button(ui, page);
                        ui.add_space(8.0);
                    }
                },
            );
            let divider_x = ui.cursor().left();
            ui.painter().line_segment(
                [
                    Pos2::new(divider_x, ui.min_rect().top()),
                    Pos2::new(divider_x, ui.min_rect().bottom()),
                ],
                Stroke::new(0.8_f32, Self::line()),
            );
            ui.add_space(54.0);
            let content_width = (ui.available_width() - 60.0).max(250.0);
            ui.allocate_ui_with_layout(
                Vec2::new(content_width, available.y),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.add_space(34.0);
                    match self.settings_page {
                        "user" => self.draw_user_settings(ui),
                        "accounts" => self.draw_accounts_settings(ui),
                        "stillness" => self.draw_stillness_settings(ui),
                        "reading & type" => self.draw_reading_settings(ui),
                        "flow & archive" => self.draw_flow_settings(ui),
                        "data & privacy" => self.draw_privacy_settings(ui),
                        _ => self.draw_user_settings(ui),
                    }
                },
            );
        });
        if self.account_dialog_open {
            // The accounts page owns the modal; redraw the small dialog when
            // the user switches away before closing it.
            let _ = ctx;
        }
    }

    fn refresh_emails(&mut self) {
        if self.search == self.last_search {
            return;
        }
        let result = if let Some(archive) = &self.archive {
            if self.search.trim().is_empty() {
                archive.list_messages()
            } else {
                archive.search(&SearchQuery::parse(&self.search))
            }
        } else {
            self.emails.clear();
            self.last_search = self.search.clone();
            return;
        };
        match result {
            Ok(messages) => {
                self.emails = messages.into_iter().map(Email::from).collect();
                self.selected = self.selected.min(self.emails.len().saturating_sub(1));
            }
            Err(error) => {
                self.notice = Some(format!("Search could not be completed: {error}"));
            }
        }
        self.last_search = self.search.clone();
    }

    fn draw_empty_reading_pane(&self, ui: &mut egui::Ui) {
        let available = ui.available_size();
        Frame::new()
            .fill(if DARK_MODE.load(Ordering::Relaxed) {
                Color32::from_rgb(43, 44, 41)
            } else {
                Color32::from_rgb(255, 254, 248)
            })
            .stroke(Stroke::new(0.8_f32, Self::line()))
            .corner_radius(12.0)
            .show(ui, |ui| {
                ui.set_min_size(available);
                ui.vertical_centered(|ui| {
                    ui.add_space((available.y * 0.34).max(36.0));
                    Self::text(ui, "a little room to breathe", Self::serif(19.0), Self::muted());
                    ui.add_space(10.0);
                    let message = if let Some(notice) = &self.notice {
                        notice.as_str()
                    } else if self.search.trim().is_empty() {
                        "There are no messages in this view."
                    } else {
                        "No messages found. Try another search."
                    };
                    Self::text(ui, message, Self::sans(11.5), Self::faint());
                });
            });
    }

    fn draw_message_list(&mut self, ui: &mut egui::Ui) {
        // The parent layout reserves a permanent scrollbar gutter to the right
        // of the message content. Keep the solid scrollbar allocated whenever
        // content overflows, and animate only its handle opacity on hover.
        let reveal_scrollbar = ui.ctx().animate_bool_responsive(
            Id::new("message_list_scrollbar_reveal"),
            ui.rect_contains_pointer(ui.available_rect_before_wrap()),
        );
        let mut scroll_style = egui::style::ScrollStyle::solid();
        scroll_style.bar_width = 5.0;
        scroll_style.bar_inner_margin = 8.0;
        scroll_style.bar_outer_margin = 6.0;
        scroll_style.foreground_color = true;
        ui.spacing_mut().scroll = scroll_style;

        let visuals = ui.visuals_mut();
        visuals.extreme_bg_color = Self::paper();
        let handle_color = Self::faint().gamma_multiply(reveal_scrollbar);
        for widget in [
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
        ] {
            widget.corner_radius = egui::CornerRadius::same(4);
            widget.fg_stroke.color = handle_color;
        }
        ui.set_width(ui.available_width());
        let scrollbar_visibility = egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded;
        let mut mark_read = None;
        egui::ScrollArea::vertical()
            .id_salt("message_list")
            .scroll_bar_visibility(scrollbar_visibility)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(6.0);
                for (index, email) in self.emails.iter().enumerate() {
                    let selected = self.selected == index;
                    let (rect, response) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 64.0), Sense::click());
                    let fade_end = ui.clip_rect().bottom();
                    let fade_start = fade_end - 116.0;
                    if selected {
                        ui.painter().rect_filled(
                            rect.shrink2(Vec2::new(2.0, 1.0)),
                            4.0,
                            if self.dark_mode {
                                // A deliberately near-black selection contrasts
                                // with the charcoal canvas without washing out text.
                                Color32::from_rgb(16, 17, 16)
                            } else {
                                Self::fade_color(
                                    Color32::from_rgb(249, 247, 238),
                                    rect.center().y,
                                    fade_start,
                                    fade_end,
                                )
                            },
                        );
                    } else if response.hovered() {
                        ui.painter().rect_filled(
                            rect.shrink2(Vec2::new(2.0, 1.0)),
                            4.0,
                            Self::message_hover_color(
                                self.dark_mode,
                                rect.center().y,
                                fade_start,
                                fade_end,
                            ),
                        );
                    }

                    let left = rect.left() + 16.0;
                    let top = rect.top() + 6.0;
                    let sender_clip = Rect::from_min_max(
                        Pos2::new(left, rect.top()),
                        Pos2::new((rect.right() - 58.0).max(left), rect.bottom()),
                    );
                    ui.painter().with_clip_rect(sender_clip).text(
                        Pos2::new(left, top),
                        Align2::LEFT_TOP,
                        email.sender.as_str(),
                        Self::sans(11.5),
                        Self::fade_color(
                            if selected { Self::ink() } else { Self::muted() },
                            top,
                            fade_start,
                            fade_end,
                        ),
                    );
                    ui.painter().text(
                        // Keep metadata clear of the inset scrollbar gutter.
                        Pos2::new(rect.right() - 3.0, top + 1.0),
                        Align2::RIGHT_TOP,
                        email.date.as_str(),
                        Self::sans(11.0),
                        Self::fade_color(Self::muted(), top + 1.0, fade_start, fade_end),
                    );
                    if email.unread {
                        ui.painter().circle_filled(
                            Pos2::new(rect.right() - 42.0, top + 6.0),
                            1.5,
                            Self::fade_color(
                                Color32::from_rgb(190, 148, 130),
                                top + 6.0,
                                fade_start,
                                fade_end,
                            ),
                        );
                    }
                    let subject_clip = Rect::from_min_max(
                        Pos2::new(left, top + 17.0),
                        Pos2::new((rect.right() - 12.0).max(left), top + 34.0),
                    );
                    ui.painter().with_clip_rect(subject_clip).text(
                        Pos2::new(left, top + 17.0),
                        Align2::LEFT_TOP,
                        email.subject.as_str(),
                        Self::sans(13.0),
                        Self::fade_color(Self::ink(), top + 17.0, fade_start, fade_end),
                    );
                    let preview_clip = Rect::from_min_max(
                        Pos2::new(left, top + 36.0),
                        Pos2::new((rect.right() - 12.0).max(left), rect.bottom() - 3.0),
                    );
                    ui.painter().with_clip_rect(preview_clip).text(
                        Pos2::new(left, top + 36.0),
                        Align2::LEFT_TOP,
                        email.preview.as_str(),
                        Self::sans(11.2),
                        Self::fade_color(Self::muted(), top + 36.0, fade_start, fade_end),
                    );
                    ui.painter().line_segment(
                        [
                            Pos2::new(left, rect.bottom()),
                            Pos2::new(rect.right() - 10.0, rect.bottom()),
                        ],
                        Stroke::new(
                            0.7_f32,
                            Self::fade_color(Self::line(), rect.bottom(), fade_start, fade_end),
                        ),
                    );
                    if response.clicked() {
                        self.selected = index;
                        mark_read = Some(email.message_id.clone());
                        self.reply.clear();
                        self.notice = None;
                    }
                }
            });
        if let Some(message_id) = mark_read {
            if let Some(archive) = self.archive.as_mut() {
                if let Err(error) = archive.mark_read(&message_id) {
                    self.notice = Some(format!("Message state could not be saved: {error}"));
                }
            }
            if let Some(email) = self.emails.get_mut(self.selected) {
                email.unread = false;
            }
        }
    }

    fn draw_remote_image_disclosure(
        ui: &mut egui::Ui,
        count: usize,
        images_allowed: bool,
        dark_mode: bool,
    ) -> bool {
        if count == 0 {
            return false;
        }

        let background = if dark_mode {
            Color32::from_rgb(48, 47, 42)
        } else {
            // A restrained, desaturated taupe against the warmer reading paper.
            Color32::from_rgb(246, 243, 236)
        };
        let ink = if dark_mode {
            Color32::from_rgb(177, 172, 160)
        } else {
            Color32::from_rgb(112, 105, 91)
        };
        let action_ink = if dark_mode {
            Color32::from_rgb(194, 167, 125)
        } else {
            Color32::from_rgb(128, 106, 76)
        };
        let count_label = if count == 1 { "image" } else { "images" };
        let message = if images_allowed {
            "Remote images enabled for this message".to_string()
        } else {
            format!("{count} remote {count_label} withheld")
        };

        let disclosure = Frame::new()
            .fill(background)
            .inner_margin(Margin::symmetric(34, 7))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(Vec2::new(14.0, 14.0), Sense::hover());
                    let center = icon_rect.center();
                    let painter = ui.painter();
                    let eye = vec![
                        Pos2::new(center.x - 6.0, center.y),
                        Pos2::new(center.x - 3.0, center.y - 4.0),
                        Pos2::new(center.x, center.y - 5.0),
                        Pos2::new(center.x + 3.0, center.y - 4.0),
                        Pos2::new(center.x + 6.0, center.y),
                        Pos2::new(center.x + 3.0, center.y + 4.0),
                        Pos2::new(center.x, center.y + 5.0),
                        Pos2::new(center.x - 3.0, center.y + 4.0),
                        Pos2::new(center.x - 6.0, center.y),
                    ];
                    painter.add(egui::Shape::line(eye, Stroke::new(1.0_f32, ink)));
                    painter.circle_filled(center, 1.4, ink);
                    if !images_allowed {
                        painter.line_segment(
                            [
                                Pos2::new(center.x - 6.0, center.y + 6.0),
                                Pos2::new(center.x + 6.0, center.y - 6.0),
                            ],
                            Stroke::new(1.0_f32, ink),
                        );
                    }
                    ui.add_space(9.0);
                    Self::text(ui, &message, Self::sans(11.0), ink);

                    let mut clicked = false;
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = if images_allowed { "Hide images" } else { "Show images" };
                        let response = ui.add(
                            egui::Label::new(
                                RichText::new(label)
                                    .font(Self::sans(11.0))
                                    .color(action_ink),
                            )
                            .sense(Sense::click()),
                        );
                        if response.clicked() {
                            clicked = true;
                        }
                        response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    });
                    clicked
                })
                .inner
            });

        let rect = disclosure.response.rect;
        // Cast only a soft, dark shadow onto the disclosure surface. There is
        // deliberately no edge stroke: the graduated falloff should read as
        // depth from the overhang, not as a dividing rule.
        let shadow_rgb = if dark_mode { (0, 0, 0) } else { (44, 37, 27) };
        let shadow_alpha = if dark_mode {
            [42, 32, 23, 16, 10, 6, 3, 1]
        } else {
            [34, 27, 21, 15, 10, 6, 3, 1]
        };
        for (offset, alpha) in shadow_alpha.into_iter().enumerate() {
            let top = rect.top() + offset as f32 * 1.25;
            ui.painter().rect_filled(
                Rect::from_min_max(
                    Pos2::new(rect.left(), top),
                    Pos2::new(rect.right(), top + 1.5),
                ),
                0.0,
                Color32::from_rgba_unmultiplied(
                    shadow_rgb.0,
                    shadow_rgb.1,
                    shadow_rgb.2,
                    alpha,
                ),
            );
        }

        disclosure.inner
    }

    fn draw_reading_pane(&mut self, ui: &mut egui::Ui, webview_bounds: &mut Option<Rect>) {
        if self.emails.is_empty() {
            self.draw_empty_reading_pane(ui);
            return;
        }
        let email = &self.emails[self.selected.min(self.emails.len() - 1)];
        let email_id = email.message_id.clone();
        let remote_images_blocked = email.remote_images_blocked;
        let remote_images_allowed = self.remote_images_allowed.contains(&email_id);
        let mut image_permission_change = None;
        let reading_body_size = match self.reading_size.as_str() {
            "Small" => 12.0,
            "Large" => 15.0,
            "Extra large" => 17.0,
            _ => 13.0,
        };
        let reading_body_font = if self.reading_font == "Serif" {
            Self::serif(reading_body_size)
        } else {
            Self::sans(reading_body_size)
        };
        let reading_subject_font = if self.reading_font == "Serif" {
            Self::serif(21.0)
        } else {
            Self::sans(21.0)
        };
        let pane_size = ui.available_size();
        let pane_bounds = ui.available_rect_before_wrap();
        let inner = Frame::new()
            .fill(if DARK_MODE.load(Ordering::Relaxed) {
                Color32::from_rgb(43, 44, 41)
            } else {
                Color32::from_rgb(255, 254, 248)
            })
            .stroke(Stroke::new(0.8_f32, Self::line()))
            .corner_radius(12.0)
            .shadow(egui::Shadow {
                offset: [0, 8],
                blur: 30,
                spread: 1,
                color: Color32::from_rgba_unmultiplied(66, 59, 43, 42),
            })
            .inner_margin(Margin::ZERO);

        inner.show(ui, |ui| {
            ui.set_min_size(pane_size);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                let toolbar_height = 44.0;
                let footer_height = 58.0;
                let toolbar = ui.allocate_ui_with_layout(
                    Vec2::new(pane_size.x, toolbar_height),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add_space(22.0);
                        for action in ["reply", "forward", "archive", "delete"] {
                            if Self::action_button(ui, action) {
                                self.notice = Some(match action {
                                    "reply" => "Reply is ready to compose below.".to_string(),
                                    "forward" => {
                                        "Forwarding will be available when mail is connected."
                                            .to_string()
                                    }
                                    "archive" => {
                                        "This sample message has been archived locally.".to_string()
                                    }
                                    "delete" => "Sample messages are read-only in this UI preview."
                                        .to_string(),
                                    _ => String::new(),
                                });
                            }
                        }
                    },
                );
                let toolbar_y = toolbar.response.rect.bottom();
                ui.painter().line_segment(
                    [
                        Pos2::new(pane_bounds.left(), toolbar_y),
                        Pos2::new(pane_bounds.right(), toolbar_y),
                    ],
                    Stroke::new(0.8_f32, Self::line()),
                );

                let body_height = (ui.available_height() - footer_height).max(120.0);
                let body_slot = ui.allocate_ui_with_layout(
                    Vec2::new(pane_size.x, body_height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.add_space(20.0);
                        ui.horizontal(|ui| {
                            ui.add_space(34.0);
                            Self::text(
                                ui,
                                Self::sender_display_name(email.sender.as_str()).as_str(),
                                Self::sans(13.0),
                                Self::ink(),
                            );
                            ui.add_space(4.0);
                            Self::text(
                                ui,
                                format!("<{}>", email.address).as_str(),
                                Self::sans(11.5),
                                Self::muted(),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.add_space(34.0);
                            Self::text(ui, email.time.as_str(), Self::sans(11.5), Self::muted());
                        });
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            ui.add_space(34.0);
                            Self::text(
                                ui,
                                email.subject.as_str(),
                                reading_subject_font.clone(),
                                Self::ink(),
                            );
                        });
                        ui.add_space(14.0);
                        if remote_images_blocked > 0
                            && self.html_webview_error.is_none()
                        {
                            if Self::draw_remote_image_disclosure(
                                ui,
                                remote_images_blocked,
                                remote_images_allowed,
                                self.dark_mode,
                            ) {
                                image_permission_change = Some(!remote_images_allowed);
                            }
                        }

                        let content_size = ui.available_size();
                        if email.body_html.is_some() && self.html_webview_error.is_none() {
                            let (rect, _) = ui.allocate_exact_size(content_size, Sense::hover());
                            *webview_bounds = Some(rect.shrink(1.0));
                        } else {
                            egui::ScrollArea::vertical()
                                .id_salt("reading_pane_plain_text")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    for paragraph in &email.body {
                                        ui.horizontal_top(|ui| {
                                            ui.add_space(34.0);
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(
                                                    (ui.available_width() - 22.0).max(100.0),
                                                    1.0,
                                                ),
                                                Layout::top_down(Align::Min),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(paragraph.as_str())
                                                            .font(reading_body_font.clone())
                                                            .color(Self::ink())
                                                            .line_height(Some(
                                                                reading_body_size * 1.46,
                                                            )),
                                                    );
                                                },
                                            );
                                        });
                                        ui.add_space(22.0);
                                    }
                                    if self.html_webview_error.is_some() {
                                        ui.horizontal(|ui| {
                                            ui.add_space(34.0);
                                            Self::text(
                                                ui,
                                                "HTML preview unavailable; showing plain text.",
                                                Self::sans(10.5),
                                                Self::muted(),
                                            );
                                        });
                                    }
                                    if let Some(notice) = &self.notice {
                                        ui.add_space(10.0);
                                        ui.horizontal(|ui| {
                                            ui.add_space(34.0);
                                            Self::text(ui, notice, Self::sans(10.5), Self::muted());
                                        });
                                    }
                                    ui.add_space(24.0);
                                });
                        }
                    },
                );
                let _ = body_slot;

                let footer = ui.allocate_ui_with_layout(
                    Vec2::new(pane_size.x, footer_height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        let top = ui.cursor().top();
                        ui.painter().line_segment(
                            [
                                Pos2::new(pane_bounds.left(), top),
                                Pos2::new(pane_bounds.right(), top),
                            ],
                            Stroke::new(0.8_f32, Self::line()),
                        );
                        ui.horizontal(|ui| {
                            ui.add_space(28.0);
                            ui.add_space(0.0);
                            let editor = ui.add_sized(
                                Vec2::new((ui.available_width() - 48.0).max(80.0), 48.0),
                                egui::TextEdit::singleline(&mut self.reply)
                                    .font(Self::sans(12.0))
                                    .text_color(Self::ink())
                                    .hint_text("reply...")
                                    .frame(false),
                            );
                            if editor.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                && !self.reply.trim().is_empty()
                            {
                                self.notice = Some(
                                    "Reply saved as a local draft (mail is not connected)."
                                        .to_string(),
                                );
                                self.reply.clear();
                            }
                        });
                    },
                );
                let _ = footer;
                ui.painter().line_segment(
                    [
                        Pos2::new(pane_bounds.left(), pane_bounds.bottom() - 1.0),
                        Pos2::new(pane_bounds.right(), pane_bounds.bottom() - 1.0),
                    ],
                    Stroke::new(0.8_f32, Self::line()),
                );
            });
        });
        if let Some(allowed) = image_permission_change {
            if allowed {
                self.remote_images_allowed.insert(email_id);
            } else {
                self.remote_images_allowed.remove(&email_id);
            }
        }
    }

    fn draw_compose_pane(&mut self, ui: &mut egui::Ui) {
        let pane_size = ui.available_size();
        let pane_bounds = ui.available_rect_before_wrap();
        let inner = Frame::new()
            .fill(if DARK_MODE.load(Ordering::Relaxed) {
                Color32::from_rgb(43, 44, 41)
            } else {
                Color32::from_rgb(255, 254, 248)
            })
            .stroke(Stroke::new(0.8_f32, Self::line()))
            .corner_radius(12.0)
            .shadow(egui::Shadow {
                offset: [0, 8],
                blur: 30,
                spread: 1,
                color: Color32::from_rgba_unmultiplied(66, 59, 43, 42),
            })
            .inner_margin(Margin::ZERO);

        inner.show(ui, |ui| {
            ui.set_min_size(pane_size);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                let toolbar_height = 50.0;
                let toolbar = ui.allocate_ui_with_layout(
                    Vec2::new(pane_size.x, toolbar_height),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add_space(22.0);
                        let mut action = None;
                        if Self::compose_action_button(ui, "send", self.dark_mode) {
                            action = Some("send");
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(22.0);
                            if Self::compose_action_button(ui, "discard", self.dark_mode) {
                                action = Some("discard");
                            }
                            ui.add_space(10.0);
                            if Self::compose_action_button(ui, "save draft", self.dark_mode) {
                                action = Some("save draft");
                            }
                        });
                        action
                    },
                );
                let toolbar_y = toolbar.response.rect.bottom();
                ui.painter().line_segment(
                    [
                        Pos2::new(pane_bounds.left(), toolbar_y),
                        Pos2::new(pane_bounds.right(), toolbar_y),
                    ],
                    Stroke::new(0.8_f32, Self::line()),
                );

                match toolbar.inner {
                    Some("discard") => {
                        self.compose_open = false;
                        self.compose_to.clear();
                        self.compose_cc.clear();
                        self.compose_bcc.clear();
                        self.compose_cc_visible = false;
                        self.compose_bcc_visible = false;
                        self.compose_subject.clear();
                        self.compose_body.clear();
                        self.notice = None;
                    }
                    Some("save draft") => {
                        self.notice = Some(
                            "Draft retained in this preview; mail storage is not connected."
                                .to_string(),
                        );
                    }
                    Some("send") => {
                        self.notice =
                            Some("Sending will be available when mail is connected.".to_string());
                    }
                    _ => {}
                }

                ui.add_space(24.0);
                let to_row = ui.horizontal(|ui| {
                    ui.add_space(34.0);
                    let label = ui.add(
                        egui::Label::new(
                            RichText::new("to")
                                .font(Self::sans(11.5))
                                .color(Self::muted()),
                        )
                        .sense(Sense::click()),
                    );
                    ui.add_space(30.0);
                    let editor = ui.add_sized(
                        Vec2::new((ui.available_width() - 82.0).max(100.0), 30.0),
                        egui::TextEdit::singleline(&mut self.compose_to)
                            .font(Self::sans(12.5))
                            .text_color(Self::ink())
                            .hint_text("recipient@example.com")
                            .frame(false),
                    );
                    (label, editor)
                });
                if to_row.inner.0.double_clicked() || to_row.inner.1.double_clicked() {
                    let visibility = Self::next_compose_recipient_visibility(
                        self.compose_cc_visible,
                        self.compose_bcc_visible,
                        "to",
                    );
                    self.compose_cc_visible = visibility.0;
                    self.compose_bcc_visible = visibility.1;
                }

                if self.compose_cc_visible {
                    ui.add_space(6.0);
                    let cc_row = ui.horizontal(|ui| {
                        ui.add_space(34.0);
                        let label = ui.add(
                            egui::Label::new(
                                RichText::new("cc")
                                    .font(Self::sans(11.5))
                                    .color(Self::muted()),
                            )
                            .sense(Sense::click()),
                        );
                        ui.add_space(30.0);
                        let editor = ui.add_sized(
                            Vec2::new((ui.available_width() - 82.0).max(100.0), 30.0),
                            egui::TextEdit::singleline(&mut self.compose_cc)
                                .font(Self::sans(12.5))
                                .text_color(Self::ink())
                                .hint_text("carbon copy")
                                .frame(false),
                        );
                        (label, editor)
                    });
                    if cc_row.inner.0.double_clicked() || cc_row.inner.1.double_clicked() {
                        let visibility = Self::next_compose_recipient_visibility(
                            self.compose_cc_visible,
                            self.compose_bcc_visible,
                            "cc",
                        );
                        self.compose_cc_visible = visibility.0;
                        self.compose_bcc_visible = visibility.1;
                    }
                }

                if self.compose_bcc_visible {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add_space(34.0);
                        Self::text(ui, "bcc", Self::sans(11.5), Self::muted());
                        ui.add_space(30.0);
                        ui.add_sized(
                            Vec2::new((ui.available_width() - 82.0).max(100.0), 30.0),
                            egui::TextEdit::singleline(&mut self.compose_bcc)
                                .font(Self::sans(12.5))
                                .text_color(Self::ink())
                                .hint_text("blind carbon copy")
                                .frame(false),
                        );
                    });
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(34.0);
                    Self::text(ui, "subject", Self::sans(11.5), Self::muted());
                    ui.add_space(8.0);
                    ui.add_sized(
                        Vec2::new((ui.available_width() - 82.0).max(100.0), 30.0),
                        egui::TextEdit::singleline(&mut self.compose_subject)
                            .font(Self::sans(12.5))
                            .text_color(Self::ink())
                            .hint_text("subject")
                            .frame(false),
                    );
                });

                ui.add_space(12.0);
                let rule_y = ui.cursor().top();
                ui.painter().line_segment(
                    [
                        Pos2::new(pane_bounds.left(), rule_y),
                        Pos2::new(pane_bounds.right(), rule_y),
                    ],
                    Stroke::new(0.8_f32, Self::line()),
                );
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    ui.add_space(34.0);
                    let body_height = (ui.available_height() - 70.0).max(90.0);
                    let editor_size =
                        Vec2::new((ui.available_width() - 58.0).max(100.0), body_height);
                    let (_, editor_rect) = ui.allocate_space(editor_size);
                    if self.compose_body.is_empty() {
                        ui.painter().text(
                            Pos2::new(editor_rect.left() + 5.0, editor_rect.top() + 4.0),
                            Align2::LEFT_TOP,
                            self.compose_placeholder,
                            Self::serif(13.0),
                            Self::compose_placeholder_color(self.dark_mode),
                        );
                    }
                    ui.put(
                        editor_rect,
                        egui::TextEdit::multiline(&mut self.compose_body)
                            .font(Self::serif(13.0))
                            .text_color(Self::ink())
                            .desired_rows(12)
                            .frame(false),
                    );
                });
                if let Some(notice) = &self.notice {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.add_space(34.0);
                        Self::text(ui, notice, Self::sans(10.5), Self::muted());
                    });
                }
            });
            ui.painter().line_segment(
                [
                    Pos2::new(pane_bounds.left(), pane_bounds.bottom() - 1.0),
                    Pos2::new(pane_bounds.right(), pane_bounds.bottom() - 1.0),
                ],
                Stroke::new(0.8_f32, Self::line()),
            );
        });
    }
}

impl MissiveApp {
    fn update_html_webview(
        &mut self,
        frame: &eframe::Frame,
        ctx: &egui::Context,
        bounds: Option<Rect>,
    ) {
        let Some(email) = self.emails.get(self.selected).cloned() else {
            self.hide_html_webview();
            pump_webview_events();
            return;
        };

        if self.html_webview_message_id.as_deref() != Some(email.message_id.as_str()) {
            self.html_webview_message_id = Some(email.message_id.clone());
            self.html_webview_error = None;
        }

        let Some(bounds) = bounds.filter(|_| !self.compose_open && self.section != "settings") else {
            self.hide_html_webview();
            pump_webview_events();
            return;
        };
        let Some(fragment) = email.body_html.as_deref() else {
            self.hide_html_webview();
            pump_webview_events();
            return;
        };
        if self.html_webview_error.is_some() {
            self.hide_html_webview();
            pump_webview_events();
            return;
        }

        let font = if self.reading_font == "Serif" {
            ReaderFont::Serif
        } else {
            ReaderFont::Sans
        };
        let font_size_px = match self.reading_size.as_str() {
            "Small" => 12,
            "Large" => 15,
            "Extra large" => 17,
            _ => 13,
        };
        let allow_remote_images = self.remote_images_allowed.contains(&email.message_id);
        let document = match build_email_document_with_remote_images(
            fragment,
            EmailRenderStyle {
                dark_mode: self.dark_mode,
                font,
                font_size_px,
            },
            allow_remote_images,
        ) {
            Ok(document) => document,
            Err(error) => {
                self.fail_html_webview(format!("Message HTML could not be rendered: {error}"), ctx);
                return;
            }
        };
        let child_bounds = WryRect {
            position: LogicalPosition::new(bounds.left() as f64, bounds.top() as f64).into(),
            size: LogicalSize::new(
                bounds.width().max(1.0) as f64,
                bounds.height().max(1.0) as f64,
            )
            .into(),
        };
        let webview_background = if self.dark_mode {
            (34, 35, 33, 255)
        } else {
            (255, 254, 248, 255)
        };

        // WebView2 can initialize against a parent HWND before the first
        // top-level frame has been presented. Delay first creation briefly so
        // the eframe window is visible and has completed its initial paint.
        #[cfg(target_os = "windows")]
        if self.html_webview.is_none() {
            let create_after = *self
                .html_webview_create_after
                .get_or_insert_with(|| Instant::now() + Duration::from_millis(750));
            if Instant::now() < create_after {
                ctx.request_repaint_after(create_after.saturating_duration_since(Instant::now()));
                return;
            }
            self.html_webview_create_after = None;
        }

        let webview_error = if let Some(webview) = self.html_webview.as_ref() {
            let mut failure = None;
            if self.html_webview_background != Some(webview_background) {
                match webview.set_background_color(webview_background) {
                    Ok(()) => self.html_webview_background = Some(webview_background),
                    Err(error) => {
                        failure = Some(format!("Message view background could not be updated: {error}"))
                    }
                }
            }
            if failure.is_none()
                && self.html_webview_document.as_deref() != Some(document.as_str())
            {
                // Wry routes load_html through its internal data:text/html URL on
                // WebView2. Re-arm exactly one such navigation for this update;
                // the navigation handler consumes it and keeps other data URLs blocked.
                if let Some(allowance) = self.html_webview_navigation_allowance.as_ref() {
                    allowance.store(true, Ordering::Release);
                }
                match webview.load_html(&document) {
                    Ok(()) => self.html_webview_document = Some(document.clone()),
                    Err(error) => {
                        if let Some(allowance) = self.html_webview_navigation_allowance.as_ref() {
                            allowance.store(false, Ordering::Release);
                        }
                        failure = Some(format!("Message HTML could not be loaded: {error}"));
                    }
                }
            }
            if failure.is_none() && self.html_webview_bounds != Some(bounds) {
                match webview.set_bounds(child_bounds) {
                    Ok(()) => self.html_webview_bounds = Some(bounds),
                    Err(error) => failure = Some(format!("Message view could not be resized: {error}")),
                }
            }
            #[cfg(not(target_os = "windows"))]
            if failure.is_none() {
                if let Err(error) = webview.set_visible(true) {
                    failure = Some(format!("Message view could not be shown: {error}"));
                }
            }
            failure
        } else {
            match initialize_webview_platform(frame) {
                Err(error) => Some(error),
                Ok(()) => {
                    let repaint_context = ctx.clone();
                    let navigation_allowance = Arc::new(AtomicBool::new(true));
                    let builder = WebViewBuilder::new()
                        .with_bounds(child_bounds)
                        .with_background_color(webview_background)
                        .with_visible(true)
                        .with_focused(false)
                        .with_html(document.clone())
                        .with_on_page_load_handler(move |event, url| {
                            let event = match event {
                                wry::PageLoadEvent::Started => "started",
                                wry::PageLoadEvent::Finished => "finished",
                            };
                            eprintln!("Missive HTML view page load {event}: {url}");
                            // WebView2 renders in a native child HWND. Request a
                            // parent repaint after navigation so the compositor
                            // presents the child surface without requiring an
                            // unrelated user interaction to invalidate the host.
                            repaint_context.request_repaint();
                        })
                        .with_javascript_disabled()
                        .with_autoplay(false)
                        .with_general_autofill_enabled(false)
                        .with_clipboard(true)
                        .with_incognito(true)
                        .with_download_started_handler(|_, _| false)
                        .with_navigation_handler({
                            // Wry uses a data:text/html;charset=utf-8;base64,
                            // URL internally for each load_html() operation.
                            // Only an app-armed navigation is permitted; arbitrary
                            // data URLs and unrequested document changes stay blocked.
                            let handler_allowance = Arc::clone(&navigation_allowance);
                            move |url| {
                                let initial_wry_document =
                                    consume_wry_html_navigation_allowance(&handler_allowance, &url);
                                let policy = if initial_wry_document {
                                    NavigationPolicy::AllowInView
                                } else {
                                    navigation_policy(&url)
                                };
                                match policy {
                                    NavigationPolicy::AllowInView => true,
                                    NavigationPolicy::OpenExternally => {
                                        let _ = webbrowser::open(&url);
                                        false
                                    }
                                    NavigationPolicy::Block => false,
                                }
                            }
                        })
                        .with_new_window_req_handler(|url, _| {
                            if navigation_policy(&url) == NavigationPolicy::OpenExternally {
                                let _ = webbrowser::open(&url);
                            }
                            NewWindowResponse::Deny
                        });

                    match builder.build_as_child(frame) {
                        Ok(webview) => {
                            self.html_webview = Some(webview);
                            self.html_webview_document = Some(document);
                            self.html_webview_bounds = Some(bounds);
                            self.html_webview_background = Some(webview_background);
                            self.html_webview_navigation_allowance = Some(navigation_allowance);
                            None
                        }
                        Err(error) => Some(format!("Native HTML rendering is unavailable: {error}")),
                    }
                }
            }
        };

        if let Some(error) = webview_error {
            self.fail_html_webview(error, ctx);
            return;
        }

        pump_webview_events();
    }

    fn hide_html_webview(&mut self) {
        #[cfg(target_os = "windows")]
        {
            // Do not hide and later re-show a WebView2 child. Some WebView2
            // runtimes leave the native surface blank after IsVisible toggles.
            // Drop the child instead; the next HTML message receives a fresh,
            // initially-visible controller.
            self.html_webview = None;
            self.html_webview_document = None;
            self.html_webview_bounds = None;
            self.html_webview_background = None;
            self.html_webview_navigation_allowance = None;
            self.html_webview_create_after = None;
        }

        #[cfg(not(target_os = "windows"))]
        {
            if let Some(webview) = self.html_webview.as_ref() {
                let _ = webview.set_visible(false);
            }
            self.html_webview_bounds = None;
        }
    }

    fn fail_html_webview(&mut self, message: String, ctx: &egui::Context) {
        self.html_webview_error = Some(message);
        self.html_webview = None;
        self.html_webview_document = None;
        self.html_webview_bounds = None;
        self.html_webview_background = None;
        self.html_webview_navigation_allowance = None;
        #[cfg(target_os = "windows")]
        {
            self.html_webview_create_after = None;
        }
        ctx.request_repaint();
    }
}

impl eframe::App for MissiveApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.process_microsoft_events();
        let mut html_webview_bounds = None;
        // Missive fills the native client area directly. The reading pane is
        // the only card in the interface; do not wrap the whole client in a
        // second rounded/shadowed container.
        egui::CentralPanel::default()
            .frame(Frame::new().fill(Self::paper()).inner_margin(Margin::ZERO))
            .show(ctx, |ui| {
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    let header_height = 64.0;
                    let header_rect = Rect::from_min_size(
                        ui.cursor().min,
                        Vec2::new(ui.available_width(), header_height),
                    );
                    // The frameless title bar supports both native-style
                    // dragging and the standard double-click maximise/restore.
                    let drag = ui.interact(
                        header_rect,
                        Id::new("window_drag_region"),
                        Sense::click_and_drag(),
                    );
                    if drag.double_clicked() {
                        Self::toggle_window_maximized(ctx);
                    } else if drag.drag_started_by(egui::PointerButton::Primary) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }

                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), header_height),
                        Layout::left_to_right(Align::Center),
                        |ui| self.draw_title_bar(ctx, ui),
                    );
                    ui.painter().line_segment(
                        [header_rect.left_bottom(), header_rect.right_bottom()],
                        Stroke::new(0.8_f32, Self::line()),
                    );
                    self.refresh_emails();

                    if self.section == "settings" {
                        self.draw_settings(ctx, ui);
                    } else {
                        let content_height = (ui.available_height() - 72.0).max(140.0);
                        ui.add_space(34.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(ui.available_width(), content_height),
                            Layout::left_to_right(Align::Min),
                            |ui| {
                                ui.add_space(26.0);
                                // Keep the list width proportional as the window
                                // resizes, while preserving the existing scrollbar
                                // gutter and a useful minimum reading width.
                                const SCROLLBAR_GUTTER: f32 = 19.0;
                                const SPLITTER_GAP: f32 = 21.0;
                                const READING_RIGHT_MARGIN: f32 = 42.0;
                                let columns_left = ui.cursor().left();
                                let columns_width = (ui.available_width()
                                    - SCROLLBAR_GUTTER
                                    - SPLITTER_GAP
                                    - READING_RIGHT_MARGIN)
                                    .max(1.0);
                                let list_width =
                                    message_list_width(columns_width, self.list_column_ratio);

                                ui.allocate_ui_with_layout(
                                    Vec2::new(list_width + SCROLLBAR_GUTTER, content_height),
                                    Layout::top_down(Align::Min),
                                    |ui| self.draw_message_list(ui),
                                );

                                // The gap itself is the handle: no permanent
                                // visual affordance, just a resize cursor and a
                                // small muted marker while hovered or dragging.
                                let (splitter_rect, splitter_response) = ui.allocate_exact_size(
                                    Vec2::new(SPLITTER_GAP, content_height),
                                    Sense::click_and_drag(),
                                );
                                let splitter_response = splitter_response
                                    .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                                if splitter_response.dragged() {
                                    if let Some(pointer_x) = ui
                                        .input(|input| input.pointer.interact_pos())
                                        .map(|position| position.x)
                                    {
                                        let dragged_width = pointer_x
                                            - columns_left
                                            - SCROLLBAR_GUTTER
                                            - SPLITTER_GAP * 0.5;
                                        self.list_column_ratio =
                                            (dragged_width / columns_width).clamp(0.0, 1.0);
                                    }
                                }

                                if splitter_response.hovered() || splitter_response.dragged() {
                                    let active = splitter_response.dragged()
                                        || splitter_response.is_pointer_button_down_on();
                                    let marker_alpha = if active { 112 } else { 58 };
                                    let marker_color = if self.dark_mode {
                                        Color32::from_rgba_unmultiplied(
                                            190, 181, 163, marker_alpha,
                                        )
                                    } else {
                                        Color32::from_rgba_unmultiplied(
                                            119, 106, 84, marker_alpha,
                                        )
                                    };
                                    let marker_x = splitter_rect.center().x;
                                    let marker_half_height = if active { 22.0 } else { 13.0 };
                                    ui.painter().line_segment(
                                        [
                                            Pos2::new(
                                                marker_x,
                                                splitter_rect.center().y - marker_half_height,
                                            ),
                                            Pos2::new(
                                                marker_x,
                                                splitter_rect.center().y + marker_half_height,
                                            ),
                                        ],
                                        Stroke::new(if active { 1.4_f32 } else { 1.0_f32 }, marker_color),
                                    );
                                }

                                let reading_width =
                                    (ui.available_width() - READING_RIGHT_MARGIN).max(220.0);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(reading_width, content_height),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        if self.compose_open {
                                            self.draw_compose_pane(ui);
                                        } else {
                                            self.draw_reading_pane(ui, &mut html_webview_bounds);
                                        }
                                    },
                                );
                                ui.add_space(42.0);
                            },
                        );
                        ui.add_space(38.0);
                    }
                });
            });

        self.update_html_webview(frame, ctx, html_webview_bounds);

        DARK_MODE.store(self.dark_mode, Ordering::Relaxed);
        ctx.set_visuals(if self.dark_mode {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        });
        ctx.request_repaint_after(std::time::Duration::from_millis(120));
    }
}

#[cfg(target_os = "linux")]
static GTK_WEBVIEW_INIT: OnceLock<Result<(), String>> = OnceLock::new();

#[cfg(target_os = "linux")]
fn initialize_webview_platform(frame: &eframe::Frame) -> Result<(), String> {
    let handle = frame
        .window_handle()
        .map_err(|error| format!("Cannot access the native window handle: {error}"))?;

    match handle.as_raw() {
        RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_) => {}
        RawWindowHandle::Wayland(_) => {
            return Err(
                "Wry child rendering currently requires an X11 window. Plain-text reading remains available on Wayland."
                    .to_string(),
            );
        }
        _ => {
            return Err(
                "Wry could not use this Linux window backend. Plain-text reading remains available."
                    .to_string(),
            );
        }
    }

    GTK_WEBVIEW_INIT
        .get_or_init(|| {
            gtk::init().map_err(|error| format!("GTK could not initialize for Wry: {error}"))
        })
        .clone()
}

#[cfg(target_os = "windows")]
fn initialize_webview_platform(frame: &eframe::Frame) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_STYLE, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_CLIPCHILDREN,
    };

    let handle = frame
        .window_handle()
        .map_err(|error| format!("Cannot access the native Windows window: {error}"))?;
    let hwnd = match handle.as_raw() {
        RawWindowHandle::Win32(handle) => handle.hwnd.get() as windows_sys::Win32::Foundation::HWND,
        _ => return Err("Missive did not expose a Win32 HWND for its WebView2 parent.".to_string()),
    };

    // The eframe/Glow window is a native renderer parent. Without
    // WS_CLIPCHILDREN, its paint region can include the WebView2 child HWND,
    // allowing the OpenGL parent to overwrite the child surface with black.
    unsafe {
        let current_style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        if current_style & WS_CLIPCHILDREN as isize == 0 {
            SetWindowLongPtrW(
                hwnd,
                GWL_STYLE,
                current_style | WS_CLIPCHILDREN as isize,
            );

            let updated_style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            if updated_style & WS_CLIPCHILDREN as isize == 0 {
                return Err("Windows did not apply WS_CLIPCHILDREN to the Missive parent window.".to_string());
            }

            if SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            ) == 0
            {
                return Err("Windows could not refresh the Missive parent window styles.".to_string());
            }
        }
    }

    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn initialize_webview_platform(_frame: &eframe::Frame) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "linux")]
fn pump_webview_events() {
    if matches!(GTK_WEBVIEW_INIT.get(), Some(Ok(()))) {
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn pump_webview_events() {}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Missive")
            .with_inner_size([1200.0, 760.0])
            .with_min_inner_size([760.0, 520.0])
            .with_decorations(false)
            .with_transparent(false)
            .with_resizable(true),
        ..Default::default()
    };
    eframe::run_native(
        "Missive",
        options,
        Box::new(|cc| {
            configure_egui_context(&cc.egui_ctx);
            Ok(Box::new(MissiveApp::default()))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_list_width_respects_minimum_maximum_and_reader_space() {
        assert_eq!(message_list_width(1_000.0, 0.30), 300.0);
        assert!((message_list_width(1_092.0, 0.3022) - 330.0).abs() < 0.1);
        assert_eq!(message_list_width(600.0, 0.30), 270.0);
        assert_eq!(message_list_width(1_000.0, 0.80), 520.0);
        assert_eq!(message_list_width(700.0, 0.70), 460.0);
    }

    #[test]
    fn serif_font_family_is_registered() {
        let fonts = missive_font_definitions();
        let serif = FontFamily::Name("serif".into());
        assert!(fonts.families.contains_key(&serif));
        assert_eq!(fonts.families[&serif], vec!["missive_noto_serif"]);
        assert!(fonts.font_data.contains_key("missive_noto_serif"));
    }

    #[test]
    fn egui_can_layout_text_with_the_bundled_serif_font() {
        let ctx = egui::Context::default();
        configure_egui_context(&ctx);

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let galley = ctx.fonts(|fonts| {
                fonts.layout_no_wrap(
                    "Missive font smoke test".to_owned(),
                    FontId::new(16.0, FontFamily::Name("serif".into())),
                    Color32::BLACK,
                )
            });
            assert!(galley.size().x > 0.0);
        });
    }

    #[test]
    fn list_fade_reduces_opacity_smoothly_over_two_rows() {
        let start = 100.0;
        let end = 216.0;
        let paper = Color32::WHITE;
        let top = MissiveApp::fade_color(paper, start, start, end).a();
        let middle = MissiveApp::fade_color(paper, 158.0, start, end).a();
        let lower = MissiveApp::fade_color(paper, 190.0, start, end).a();
        let bottom = MissiveApp::fade_color(paper, end, start, end).a();

        assert_eq!(top, 255);
        assert!(top > middle);
        assert!(middle > lower);
        assert!(lower > bottom);
        assert!(bottom >= 100);
    }

    #[test]
    fn message_list_text_collapses_embedded_line_breaks() {
        assert_eq!(
            compact_list_text("first line\r\nsecond line\tthird line"),
            "first line second line third line"
        );
    }

    #[test]
    fn top_navigation_no_longer_contains_notes() {
        assert_eq!(
            TOP_NAV_SECTIONS,
            ["inbox", "drafts", "archive", "sent", "settings"]
        );
        assert!(!TOP_NAV_SECTIONS.contains(&"notes"));
    }

    #[test]
    fn compose_button_is_hidden_on_settings_and_during_search() {
        assert!(!MissiveApp::compose_button_visible("settings", false));
        assert!(!MissiveApp::compose_button_visible("inbox", true));
        assert!(MissiveApp::compose_button_visible("inbox", false));
        assert!(MissiveApp::compose_button_visible("drafts", false));
        assert!(MissiveApp::compose_button_visible("archive", false));
        assert!(MissiveApp::compose_button_visible("sent", false));
    }

    #[test]
    fn search_hover_target_excludes_the_compose_button_hit_area() {
        let search_zone = Rect::from_min_size(Pos2::new(800.0, 10.0), Vec2::new(194.0, 32.0));
        let compose_rect = Rect::from_min_size(Pos2::new(830.0, 10.0), Vec2::new(82.0, 32.0));

        assert!(MissiveApp::pointer_over_search(
            Some(Pos2::new(810.0, 26.0)),
            search_zone,
            Some(compose_rect),
        ));
        assert!(!MissiveApp::pointer_over_search(
            Some(Pos2::new(850.0, 26.0)),
            search_zone,
            Some(compose_rect),
        ));
    }

    #[test]
    fn compose_placeholder_options_are_curated_and_indexed_safely() {
        assert_eq!(COMPOSE_PLACEHOLDERS.len(), 9);
        for entropy in 0..10_000 {
            let index = MissiveApp::compose_placeholder_index(entropy);
            assert!(index < COMPOSE_PLACEHOLDERS.len());
            assert!(!COMPOSE_PLACEHOLDERS[index].is_empty());
        }
    }

    #[test]
    fn compose_placeholder_colours_are_warm_and_theme_appropriate() {
        assert_eq!(
            MissiveApp::compose_placeholder_color(false),
            Color32::from_rgb(183, 170, 147)
        );
        assert_eq!(
            MissiveApp::compose_placeholder_color(true),
            Color32::from_rgb(157, 148, 129)
        );
    }

    #[test]
    fn compose_toolbar_hover_uses_warm_high_contrast_colours() {
        assert_eq!(
            MissiveApp::compose_button_hover_fill(false),
            Color32::from_rgb(214, 202, 178)
        );
        assert_eq!(
            MissiveApp::compose_button_hover_text(false),
            Color32::from_rgb(42, 40, 35)
        );
        assert_eq!(
            MissiveApp::compose_button_hover_fill(true),
            Color32::from_rgb(93, 81, 64)
        );
        assert_eq!(
            MissiveApp::compose_button_hover_text(true),
            Color32::from_rgb(244, 239, 226)
        );

        assert!(contrast_ratio(
            MissiveApp::compose_button_hover_text(false),
            MissiveApp::compose_button_hover_fill(false),
        ) >= 4.5);
        assert!(contrast_ratio(
            MissiveApp::compose_button_hover_text(true),
            MissiveApp::compose_button_hover_fill(true),
        ) >= 4.5);
    }

    fn contrast_ratio(foreground: Color32, background: Color32) -> f32 {
        fn luminance(color: Color32) -> f32 {
            let channel = |value: u8| {
                let value = value as f32 / 255.0;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(color.r())
                + 0.7152 * channel(color.g())
                + 0.0722 * channel(color.b())
        }

        let lighter = luminance(foreground).max(luminance(background));
        let darker = luminance(foreground).min(luminance(background));
        (lighter + 0.05) / (darker + 0.05)
    }

    #[test]
    fn double_clicking_to_then_cc_reveals_cc_and_bcc_in_order() {
        let after_to = MissiveApp::next_compose_recipient_visibility(false, false, "to");
        assert_eq!(after_to, (true, false));

        let after_cc = MissiveApp::next_compose_recipient_visibility(after_to.0, after_to.1, "cc");
        assert_eq!(after_cc, (true, true));
    }

    #[test]
    fn double_clicking_cc_without_cc_visible_does_not_reveal_bcc() {
        assert_eq!(
            MissiveApp::next_compose_recipient_visibility(false, false, "cc"),
            (false, false)
        );
    }

    #[test]
    fn dark_message_hover_is_subtle_and_distinct_from_selection() {
        let hover = MissiveApp::message_hover_color(true, 100.0, 100.0, 216.0);
        let selected = Color32::from_rgb(16, 17, 16);
        let paper = Color32::from_rgb(34, 35, 33);

        assert_eq!(hover, Color32::from_rgb(26, 27, 25));
        assert!(hover.r() > selected.r());
        assert!(hover.r() < paper.r());
    }

    #[test]
    fn light_message_hover_retains_its_existing_palette() {
        let hover = MissiveApp::message_hover_color(false, 100.0, 100.0, 216.0);
        assert_eq!(hover, Color32::from_rgb(250, 248, 241));
    }

    fn seeded_sample_records() -> Vec<MessageRecord> {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let blob_root = std::env::temp_dir().join(format!(
            "missive-ui-samples-{}-{nonce}",
            std::process::id()
        ));
        let mut archive = Archive::open_in_memory(blob_root.clone()).unwrap();
        assert_eq!(archive.seed_if_empty().unwrap(), 11);
        let messages = archive.list_messages().unwrap();
        drop(archive);
        let _ = std::fs::remove_dir_all(blob_root);
        messages
    }

    #[test]
    fn sample_inbox_has_content_and_valid_selection() {
        let messages = seeded_sample_records();
        assert_eq!(messages.len(), 11);
        assert_eq!(messages[0].subject, "notes on silence");
        assert_eq!(messages[0].sender_address, "j.benson@archival.co");
        assert!(!messages.iter().any(|message| message.subject.is_empty()));
    }

    #[test]
    fn sample_messages_have_sender_and_body() {
        for message in seeded_sample_records() {
            assert!(!message.sender_address.trim().is_empty());
            assert!(!message.body_text.trim().is_empty());
            assert!(!message.message_id.trim().is_empty());
        }
    }
}
