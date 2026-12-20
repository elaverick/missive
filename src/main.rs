use eframe::egui::{
    self, Align, Align2, Color32, FontFamily, FontId, Frame, Id, Layout, Margin, Pos2, Rect,
    RichText, Sense, Stroke, Vec2,
};

#[derive(Clone)]
struct Email {
    sender: &'static str,
    subject: &'static str,
    preview: &'static str,
    date: &'static str,
    address: &'static str,
    time: &'static str,
    body: &'static [&'static str],
    unread: bool,
}

const EMAILS: &[Email] = &[
    Email { sender: "john benson", subject: "notes on silence", preview: "the quiet hour is beginning, a slow pause in the routine...", date: "14 nov", address: "j.benson@archival.co", time: "14 Nov, 08:42", body: &["We should consider the space between thoughts. The interface we inhabit ought to reflect this quietude—undisturbed by notifications, unrestrained by urgency.", "I have compiled the initial notes on environmental silence and minimal digital workspaces. Let us discuss how to cultivate this stillness.", "Warmly,\nJohn"], unread: true },
    Email { sender: "clara vance", subject: "the landscape project", preview: "attached are the preliminary site studies and sketches...", date: "12 nov", address: "clara@fieldwork.studio", time: "12 Nov, 16:18", body: &["I've attached the preliminary site studies and a first set of sketches for the landscape project.", "The eastern approach feels especially promising. There is a nice balance between the existing trees and the open space.", "Best,\nClara"], unread: true },
    Email { sender: "arthur pendleton", subject: "archival correspondence", preview: "reviewing the early transcriptions from the archive...", date: "11 nov", address: "arthur@pendleton.org", time: "11 Nov, 11:05", body: &["I've been reviewing the early transcriptions from the archive. A few of the letters offer a rather different account of the original project.", "I'll send across my annotations once I've checked the remaining references.", "Regards,\nArthur"], unread: true },
    Email { sender: "elena rostova", subject: "morning light", preview: "some notes on the natural illumination of the workspace...", date: "09 nov", address: "elena@atelier.example", time: "09 Nov, 09:30", body: &["Some notes on the natural illumination of the workspace.", "The morning light changes the room entirely. I'd like to preserve that softness in the next set of material studies.", "Elena"], unread: true },
    Email { sender: "liam asher", subject: "tactile prototypes", preview: "initial material studies of the linen-textured cover...", date: "08 nov", address: "liam@objects.example", time: "08 Nov, 14:22", body: &["The initial material studies of the linen-textured cover are ready.", "I've kept the palette restrained and focused on the feel of the surface rather than introducing additional detailing.", "Liam"], unread: true },
    Email { sender: "hannah choi", subject: "field recordings", preview: "audio drafts from the coastal clearing...", date: "07 nov", address: "hannah@fieldnotes.example", time: "07 Nov, 10:14", body: &["The audio drafts from the coastal clearing are ready for a first listen.", "There is a beautiful stretch of almost complete stillness in the middle. I think it belongs in the final edit.", "All the best,\nHannah"], unread: true },
    Email { sender: "marcus voas", subject: "reading room schedule", preview: "reserving the north alcove for the winter term...", date: "05 nov", address: "m.voas@readingroom.example", time: "05 Nov, 08:51", body: &["I'm reserving the north alcove for the winter term.", "The room is available on the dates we discussed. Let me know if you would like me to hold the adjoining table as well.", "Marcus"], unread: true },
    Email { sender: "sophia lind", subject: "typography review", preview: "notes on the restrained serif specimen...", date: "03 nov", address: "sophia@type.example", time: "03 Nov, 13:07", body: &["A few notes on the restrained serif specimen. The proportions are working beautifully.", "Sophia"], unread: false },
    Email { sender: "thomas keller", subject: "archival paper inquiry", preview: "a short update from the paper conservator...", date: "01 nov", address: "thomas@paper.example", time: "01 Nov, 09:12", body: &["A short update from the paper conservator. The samples should be with you shortly.", "Thomas"], unread: false },
    Email { sender: "mira solberg", subject: "studio visit", preview: "looking forward to seeing the finished space...", date: "29 oct", address: "mira@studio.example", time: "29 Oct, 15:42", body: &["Looking forward to seeing the finished space next week.", "Mira"], unread: false },
    Email { sender: "the archive", subject: "monthly collection notes", preview: "this month's additions to the reference collection...", date: "27 oct", address: "notes@archive.example", time: "27 Oct, 08:16", body: &["This month's additions to the reference collection are now catalogued.", "The Archive"], unread: false },
];

#[derive(Clone, Copy)]
enum WindowControl {
    Close,
    Maximize,
    Minimize,
}

struct MissiveApp {
    selected: usize,
    section: &'static str,
    search_open: bool,
    search: String,
    reply: String,
    notice: Option<String>,
}

impl Default for MissiveApp {
    fn default() -> Self {
        Self {
            selected: 0,
            section: "inbox",
            search_open: false,
            search: String::new(),
            reply: String::new(),
            notice: None,
        }
    }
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
        Color32::from_rgb(42, 40, 35)
    }
    fn muted() -> Color32 {
        Color32::from_rgb(119, 116, 107)
    }
    fn faint() -> Color32 {
        Color32::from_rgb(164, 160, 149)
    }
    fn line() -> Color32 {
        Color32::from_rgb(226, 222, 211)
    }
    fn paper() -> Color32 {
        Color32::from_rgb(253, 251, 242)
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

    fn window_control_button(
        ui: &mut egui::Ui,
        control: WindowControl,
        maximized: bool,
    ) -> bool {
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(40.0, 36.0), Sense::click());

        if response.hovered() {
            let background = if matches!(control, WindowControl::Close) {
                Color32::from_rgb(190, 72, 61)
            } else {
                Color32::from_rgb(240, 237, 227)
            };
            ui.painter().rect_filled(rect, 5.0, background);
        }

        let foreground = if matches!(control, WindowControl::Close) && response.hovered() {
            Color32::WHITE
        } else if response.hovered() {
            Self::ink()
        } else {
            Self::muted()
        };
        let stroke = Stroke::new(1.6, foreground);
        let center = rect.center();
        let painter = ui.painter();

        match control {
            WindowControl::Close => {
                painter.line_segment(
                    [center + Vec2::new(-5.5, -5.5), center + Vec2::new(5.5, 5.5)],
                    stroke,
                );
                painter.line_segment(
                    [center + Vec2::new(5.5, -5.5), center + Vec2::new(-5.5, 5.5)],
                    stroke,
                );
            }
            WindowControl::Maximize if maximized => {
                let back = Rect::from_center_size(
                    center + Vec2::new(-2.0, -2.0),
                    Vec2::splat(12.0),
                );
                let front = Rect::from_center_size(
                    center + Vec2::new(2.0, 2.0),
                    Vec2::splat(12.0),
                );
                Self::draw_outline(painter, back, stroke);
                Self::draw_outline(painter, front, stroke);
            }
            WindowControl::Maximize => {
                Self::draw_outline(
                    painter,
                    Rect::from_center_size(center, Vec2::splat(14.0)),
                    stroke,
                );
            }
            WindowControl::Minimize => {
                painter.line_segment(
                    [
                        Pos2::new(center.x - 6.0, center.y + 5.0),
                        Pos2::new(center.x + 6.0, center.y + 5.0),
                    ],
                    stroke,
                );
            }
        }
        response.clicked()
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
                for section in ["inbox", "drafts", "archive", "sent", "notes", "settings"] {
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
                // Keep the status dot at the far right, with three distinct,
                // generously-sized targets immediately to its left.
                ui.add_space(12.0);
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::new(16.0, 32.0), Sense::hover());
                ui.painter().circle_filled(
                    dot_rect.center(),
                    4.0,
                    Color32::from_rgb(222, 218, 204),
                );
                ui.add_space(5.0);

                if Self::window_control_button(ui, WindowControl::Close, false) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }

                let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
                if Self::window_control_button(ui, WindowControl::Maximize, maximized) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                }

                if Self::window_control_button(ui, WindowControl::Minimize, false) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }

                ui.add_space(8.0);
                if self.search_open {
                    let response = ui.add_sized(
                        Vec2::new(130.0, 32.0),
                        egui::TextEdit::singleline(&mut self.search)
                            .font(Self::sans(12.0))
                            .hint_text("search"),
                    );
                    if response.lost_focus() && self.search.is_empty() {
                        self.search_open = false;
                    }
                } else {
                    let search = ui.add_sized(
                        Vec2::new(82.0, 32.0),
                        egui::Button::new(
                            RichText::new("⌕  search")
                                .font(Self::sans(11.5))
                                .color(Self::muted()),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .corner_radius(3.0),
                    );
                    if search.clicked() {
                        self.search_open = true;
                    }
                }
                ui.add_space(18.0);
            });
        });
    }

    fn draw_message_list(&mut self, ui: &mut egui::Ui) {
        ui.set_width(ui.available_width());
        let query = self.search.to_lowercase();
        let scrollbar_visibility = if ui.rect_contains_pointer(ui.available_rect_before_wrap()) {
            egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
        } else {
            egui::scroll_area::ScrollBarVisibility::AlwaysHidden
        };
        egui::ScrollArea::vertical()
            .id_salt("message_list")
            .scroll_bar_visibility(scrollbar_visibility)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(27.0);
                for (index, email) in EMAILS.iter().enumerate() {
                    if !query.is_empty()
                        && !format!("{} {} {}", email.sender, email.subject, email.preview)
                            .to_lowercase()
                            .contains(&query)
                    {
                        continue;
                    }
                    let selected = self.selected == index;
                    let (rect, response) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 56.0), Sense::click());
                    if selected {
                        ui.painter().rect_filled(
                            rect.shrink2(Vec2::new(2.0, 1.0)),
                            4.0,
                            Color32::from_rgb(249, 247, 238),
                        );
                    } else if response.hovered() {
                        ui.painter().rect_filled(
                            rect.shrink2(Vec2::new(2.0, 1.0)),
                            4.0,
                            Color32::from_rgb(250, 248, 241),
                        );
                    }
                    let left = rect.left() + 13.0;
                    let top = rect.top() + 4.0;
                    ui.painter().text(
                        Pos2::new(left, top),
                        Align2::LEFT_TOP,
                        email.sender,
                        Self::sans(11.5),
                        if selected { Self::ink() } else { Self::muted() },
                    );
                    ui.painter().text(
                        Pos2::new(rect.right() - 3.0, top + 1.0),
                        Align2::RIGHT_TOP,
                        email.date,
                        Self::sans(11.0),
                        Self::muted(),
                    );
                    if email.unread {
                        ui.painter().circle_filled(
                            Pos2::new(rect.right() - 42.0, top + 6.0),
                            1.5,
                            Color32::from_rgb(190, 148, 130),
                        );
                    }
                    ui.painter().text(
                        Pos2::new(left, top + 14.0),
                        Align2::LEFT_TOP,
                        email.subject,
                        Self::sans(13.0),
                        Self::ink(),
                    );
                    ui.painter().text(
                        Pos2::new(left, top + 30.0),
                        Align2::LEFT_TOP,
                        email.preview,
                        Self::sans(11.2),
                        Self::muted(),
                    );
                    ui.painter().line_segment(
                        [
                            Pos2::new(left, rect.bottom()),
                            Pos2::new(rect.right() - 10.0, rect.bottom()),
                        ],
                        Stroke::new(0.7_f32, Self::line()),
                    );
                    if response.clicked() {
                        self.selected = index;
                        self.reply.clear();
                        self.notice = None;
                    }
                }
            });
    }

    fn draw_reading_pane(&mut self, ui: &mut egui::Ui) {
        let email = &EMAILS[self.selected];
        let inner = Frame::new()
            .fill(Color32::from_rgb(255, 254, 248))
            .stroke(Stroke::new(0.8_f32, Color32::from_rgb(232, 228, 217)))
            .corner_radius(12.0)
            .shadow(egui::Shadow {
                offset: [0, 5],
                blur: 18,
                spread: 0,
                color: Color32::from_rgba_unmultiplied(66, 59, 43, 22),
            })
            .inner_margin(Margin::ZERO);

        inner.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height(ui.available_height());
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.add_space(20.0);
                    for action in ["reply", "forward", "archive", "delete"] {
                        if Self::action_button(ui, action) {
                            self.notice = Some(match action {
                                "reply" => "Reply is ready to compose below.".to_string(),
                                "forward" => "Forwarding will be available when mail is connected."
                                    .to_string(),
                                "archive" => {
                                    "This sample message has been archived locally.".to_string()
                                }
                                "delete" => {
                                    "Sample messages are read-only in this UI preview.".to_string()
                                }
                                _ => String::new(),
                            });
                        }
                    }
                });
                ui.add_space(1.0);
                let divider_y = ui.cursor().top();
                ui.painter().line_segment(
                    [
                        Pos2::new(ui.min_rect().left(), divider_y),
                        Pos2::new(ui.min_rect().right(), divider_y),
                    ],
                    Stroke::new(0.8_f32, Self::line()),
                );
                let scrollbar_visibility =
                    if ui.rect_contains_pointer(ui.available_rect_before_wrap()) {
                        egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
                    } else {
                        egui::scroll_area::ScrollBarVisibility::AlwaysHidden
                    };
                egui::ScrollArea::vertical()
                    .id_salt("reading_pane")
                    .scroll_bar_visibility(scrollbar_visibility)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add_space(54.0);
                        ui.horizontal(|ui| {
                            ui.add_space(34.0);
                            ui.vertical(|ui| {
                                Self::text(ui, email.sender, Self::sans(13.0), Self::ink());
                                Self::text(
                                    ui,
                                    format!("<{}>", email.address).as_str(),
                                    Self::sans(11.5),
                                    Self::muted(),
                                );
                                Self::text(ui, email.time, Self::sans(11.5), Self::muted());
                            });
                        });
                        ui.add_space(25.0);
                        ui.horizontal(|ui| {
                            ui.add_space(34.0);
                            Self::text(
                                ui,
                                email.subject,
                                Self::serif(21.0),
                                Color32::from_rgb(26, 25, 22),
                            );
                        });
                        ui.add_space(21.0);
                        for paragraph in email.body {
                            ui.horizontal_top(|ui| {
                                ui.add_space(34.0);
                                ui.allocate_ui_with_layout(
                                    Vec2::new((ui.available_width() - 54.0).max(100.0), 1.0),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.label(
                                            RichText::new(*paragraph)
                                                .font(Self::serif(14.0))
                                                .color(Color32::from_rgb(31, 29, 25))
                                                .line_height(Some(20.0)),
                                        );
                                    },
                                );
                            });
                            ui.add_space(19.0);
                        }
                        ui.add_space(24.0);
                    });
                if let Some(notice) = &self.notice {
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        Self::text(ui, notice, Self::sans(10.5), Self::muted());
                    });
                }
                let available = ui.available_height();
                if available > 0.0 {
                    ui.add_space((available - 52.0).max(0.0));
                }
                ui.painter().line_segment(
                    [
                        Pos2::new(ui.min_rect().left(), ui.cursor().top()),
                        Pos2::new(ui.min_rect().right(), ui.cursor().top()),
                    ],
                    Stroke::new(0.8_f32, Self::line()),
                );
                ui.horizontal(|ui| {
                    ui.add_space(28.0);
                    let editor = ui.add_sized(
                        Vec2::new(ui.available_width() - 42.0, 42.0),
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
                            "Reply saved as a local draft (mail is not connected).".to_string(),
                        );
                        self.reply.clear();
                    }
                });
            });
        });
    }
}

impl eframe::App for MissiveApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default()
            .frame(Frame::new().fill(Self::paper()).inner_margin(Margin::ZERO))
            .show(ctx, |ui| {
                // CentralPanel's default layout is not a top-left anchored
                // application layout. Set it explicitly so the header stays
                // at the top and the message area consumes the remaining
                // client height.
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    let header_rect =
                        Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), 58.0));
                    let drag = ui.interact(
                        header_rect,
                        Id::new("window_drag_region"),
                        Sense::click_and_drag(),
                    );
                    if drag.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }

                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), 58.0),
                        Layout::left_to_right(Align::Center),
                        |ui| self.draw_title_bar(ctx, ui),
                    );
                    ui.painter().line_segment(
                        [header_rect.left_bottom(), header_rect.right_bottom()],
                        Stroke::new(0.8_f32, Self::line()),
                    );

                    let content_size = ui.available_size();
                    ui.allocate_ui_with_layout(
                        content_size,
                        Layout::left_to_right(Align::Min),
                        |ui| {
                            ui.add_space(22.0);
                            let content_height = ui.available_height();
                            let list_width = (ui.available_width() * 0.34).clamp(270.0, 350.0);

                            ui.allocate_ui_with_layout(
                                Vec2::new(list_width, content_height),
                                Layout::top_down(Align::Min),
                                |ui| self.draw_message_list(ui),
                            );

                            ui.add_space(24.0);
                            let reading_width = (ui.available_width() - 22.0).max(200.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(reading_width, content_height),
                                Layout::top_down(Align::Min),
                                |ui| self.draw_reading_pane(ui),
                            );
                            ui.add_space(22.0);
                        },
                    );
                });
            });

        ctx.request_repaint_after(std::time::Duration::from_millis(120));
    }
}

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
    fn sample_inbox_has_content_and_valid_selection() {
        assert!(EMAILS.len() >= 8);
        assert_eq!(EMAILS[0].subject, "notes on silence");
        assert_eq!(EMAILS[0].sender, "john benson");
        assert!(!EMAILS.iter().any(|email| email.subject.is_empty()));
    }

    #[test]
    fn sample_messages_have_sender_and_body() {
        for email in EMAILS {
            assert!(!email.sender.trim().is_empty());
            assert!(!email.address.trim().is_empty());
            assert!(!email.body.is_empty());
        }
    }
}
