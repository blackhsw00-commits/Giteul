//! 화면 디자인 값. 4/8pt 간격, 무채색 배경, 강조색은 한 가지만 사용한다.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Vec2};

static LIGHT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// 평면 작도 화면을 밝은 배경으로 바꾼다.
pub fn set_light(on: bool) {
    LIGHT.store(on, std::sync::atomic::Ordering::Relaxed)
}
fn light() -> bool {
    LIGHT.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn canvas() -> Color32 {
    if light() { Color32::WHITE } else { Color32::from_rgb(0, 0, 0) }
}
pub fn ink() -> Color32 {
    if light() { Color32::from_rgb(28, 28, 30) } else { Color32::from_rgb(235, 235, 240) }
}
pub fn grid() -> Color32 {
    Color32::from_gray(if light() { 228 } else { 24 })
}
pub const PANEL: Color32 = Color32::from_rgb(28, 28, 30);
pub const CARD: Color32 = Color32::from_rgb(44, 44, 46);
pub const ACCENT: Color32 = Color32::from_rgb(10, 132, 255);
/// 패널의 글자색
pub const TEXT: Color32 = Color32::from_rgb(235, 235, 240);
pub const MUTED: Color32 = Color32::from_rgb(152, 152, 159);
/// 3D·입면 배경
pub const SKY: Color32 = Color32::from_rgb(12, 12, 14);

fn hairline() -> Stroke {
    Stroke::new(1.0, Color32::from_white_alpha(20))
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::new(18.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
            (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
        ]
        .into();
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.button_padding = Vec2::new(12.0, 4.0);
        style.spacing.interact_size.y = 28.0;
        style.spacing.menu_margin = Margin::same(8);
        style.animation_time = 0.22;

        let v = &mut style.visuals;
        v.panel_fill = PANEL;
        v.window_fill = Color32::from_rgb(44, 44, 46);
        v.window_stroke = hairline();
        v.window_corner_radius = CornerRadius::same(16);
        v.menu_corner_radius = CornerRadius::same(12);
        v.extreme_bg_color = Color32::from_rgb(18, 18, 20);
        v.faint_bg_color = Color32::from_white_alpha(6);
        v.selection.bg_fill = ACCENT;
        v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        v.hyperlink_color = ACCENT;
        let w = &mut v.widgets;
        for (state, fill, border) in [
            (&mut w.noninteractive, PANEL, hairline()),
            (&mut w.inactive, CARD, Stroke::NONE),
            (&mut w.hovered, Color32::from_rgb(58, 58, 60), Stroke::NONE),
            (&mut w.active, Color32::from_rgb(72, 72, 74), Stroke::NONE),
            (&mut w.open, CARD, Stroke::NONE),
        ] {
            state.corner_radius = CornerRadius::same(8);
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = border;
            // 누를 때 크기 변화 대신 배경색으로 반응한다.
            state.expansion = 0.0;
        }
        w.noninteractive.fg_stroke = Stroke::new(1.0, MUTED);
        w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    });
}

/// 둥근 모서리의 묶음 상자
pub fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new().fill(Color32::from_rgb(36, 36, 38)).corner_radius(16).inner_margin(16).stroke(hairline()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

/// 테두리 없는 도구 단추. 선택된 것만 강조색으로 표시한다.
pub fn tool(ui: &mut egui::Ui, selected: bool, label: &str) -> egui::Response {
    // "벽 (WA)"처럼 붙은 단축키는 설명 풍선으로 옮긴다.
    let (name, key) = label.split_once(" (").map_or((label, None), |(n, k)| (n, k.strip_suffix(')')));
    let response = ui.add(egui::Button::selectable(selected, name).frame_when_inactive(selected).min_size(Vec2::new(48.0, 32.0)));
    match key {
        Some(k) => response.on_hover_text(crate::settings::shortcut_label(k)),
        None => response,
    }
}

/// 길이 입력칸. 값은 mm이고 표시·입력은 설정한 단위를 따른다.
pub fn length(value: &mut f64) -> egui::DragValue<'_> {
    egui::DragValue::new(value)
        .custom_formatter(|v, _| format!("{} {}", crate::model::format_length(v), crate::model::unit().1))
        .custom_parser(crate::model::parse_length)
}
