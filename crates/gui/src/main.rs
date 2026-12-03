#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod monitor;

use dsp::IemProcessor;
use eframe::egui;
use installer::AudioDevice;
use shared::autoeq::{export_autoeq_txt, parse_autoeq_txt};
use shared::{AppConfig, EqBand, FilterType, MAX_EQ_BANDS, MAX_MIC_EQ_BANDS};
use std::time::{Duration, Instant};

// --- Fluent + Concentric Glass Design Tokens ---
const BG_CANVAS: egui::Color32 = egui::Color32::from_rgb(11, 15, 22);
const BG_NAV: egui::Color32 = egui::Color32::from_rgb(16, 21, 30);
const CARD_FILL: egui::Color32 = egui::Color32::from_rgb(20, 26, 37);
const RECESSED_FILL: egui::Color32 = egui::Color32::from_rgb(12, 16, 24);
const SURFACE_IDLE: egui::Color32 = egui::Color32::from_rgb(28, 36, 50);
const SURFACE_HOVER: egui::Color32 = egui::Color32::from_rgb(38, 49, 68);
const BORDER_SUBTLE: egui::Color32 = egui::Color32::from_rgb(38, 47, 64);
const BORDER_STRONG: egui::Color32 = egui::Color32::from_rgb(56, 70, 94);

const ACCENT: egui::Color32 = egui::Color32::from_rgb(56, 189, 248);
const ACCENT_PRIMARY: egui::Color32 = egui::Color32::from_rgb(14, 165, 233);
const ACCENT_DIM: egui::Color32 = egui::Color32::from_rgba_premultiplied(8, 47, 73, 180);
const EMERALD: egui::Color32 = egui::Color32::from_rgb(34, 197, 94);
const AMBER: egui::Color32 = egui::Color32::from_rgb(245, 158, 11);
const DANGER: egui::Color32 = egui::Color32::from_rgb(239, 68, 68);

const TEXT_PRIMARY: egui::Color32 = egui::Color32::from_rgb(236, 242, 249);
const TEXT_MUTED: egui::Color32 = egui::Color32::from_rgb(142, 158, 180);

// Concentric corner radii: Card (12) -> Recessed group (8) -> Controls (6)
const RADIUS_CARD: f32 = 12.0;
const RADIUS_GROUP: f32 = 8.0;
const RADIUS_CTRL: f32 = 6.0;

fn build_window_icon() -> egui::IconData {
    let size = 64u32;
    let w = size as i32;
    let h = size as i32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let bar_heights = [0.32_f32, 0.62, 0.85, 0.52, 0.72];
    let bar_w = (size as f32 * 0.10) as i32;
    let gap = (size as f32 * 0.05) as i32;
    let total_w = bar_heights.len() as i32 * bar_w + (bar_heights.len() as i32 - 1) * gap;
    let start_x = (w - total_w) / 2;

    for y in 0..h {
        for x in 0..w {
            let cx = (x as f32 + 0.5) - (w as f32 * 0.5);
            let cy = (y as f32 + 0.5) - (h as f32 * 0.5);
            let half = w as f32 * 0.46;
            let r = w as f32 * 0.22;
            let qx = cx.abs() - (half - r);
            let qy = cy.abs() - (half - r);
            let dist = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;

            let (mut red, mut green, mut blue, mut alpha) = (0u8, 0u8, 0u8, 0u8);
            if dist <= 0.5 {
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                let grad = y as f32 / h as f32;
                red = (15.0 + grad * 10.0) as u8;
                green = (22.0 + grad * 14.0) as u8;
                blue = (34.0 + grad * 20.0) as u8;
                alpha = (cov * 255.0) as u8;
                if dist > -1.8 {
                    red = 56;
                    green = 189;
                    blue = 248;
                }
                for (bi, &bh_frac) in bar_heights.iter().enumerate() {
                    let bx0 = start_x + bi as i32 * (bar_w + gap);
                    let bx1 = bx0 + bar_w;
                    let bh = (h as f32 * 0.62 * bh_frac) as i32;
                    let by0 = (h - bh) / 2;
                    let by1 = by0 + bh;
                    if x >= bx0 && x < bx1 && y >= by0 && y < by1 {
                        let t = (y - by0) as f32 / (bh.max(1) as f32);
                        red = (56.0 * (1.0 - t) + 34.0 * t) as u8;
                        green = (189.0 * (1.0 - t) + 197.0 * t) as u8;
                        blue = (248.0 * (1.0 - t) + 94.0 * t) as u8;
                    }
                }
            }
            let idx = (y as usize * w as usize + x as usize) * 4;
            rgba[idx] = red;
            rgba[idx + 1] = green;
            rgba[idx + 2] = blue;
            rgba[idx + 3] = alpha;
        }
    }
    egui::IconData {
        rgba,
        width: size,
        height: size,
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1260.0, 740.0])
            .with_min_inner_size([1000.0, 600.0])
            .with_icon(std::sync::Arc::new(build_window_icon()))
            .with_title("AetherEQ — Audio & AI Mic Studio"),
        ..Default::default()
    };
    eframe::run_native(
        "AetherEQ",
        options,
        Box::new(|cc| {
            apply_fluent_glass_theme(&cc.egui_ctx);
            Ok(Box::new(NewApoApp::new()))
        }),
    )
}

fn apply_fluent_glass_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.interaction.tooltip_delay = 0.25;

    let mut v = egui::Visuals::dark();
    v.panel_fill = BG_CANVAS;
    v.window_fill = BG_NAV;
    v.window_rounding = egui::Rounding::same(RADIUS_CARD);
    v.window_stroke = egui::Stroke::new(1.0_f32, BORDER_STRONG);
    v.window_shadow = egui::epaint::Shadow {
        offset: egui::vec2(0.0, 10.0),
        blur: 28.0,
        spread: 0.0,
        color: egui::Color32::from_black_alpha(160),
    };

    v.widgets.noninteractive.bg_fill = CARD_FILL;
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.noninteractive.rounding = egui::Rounding::same(RADIUS_GROUP);
    v.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, TEXT_PRIMARY);

    v.widgets.inactive.bg_fill = SURFACE_IDLE;
    v.widgets.inactive.weak_bg_fill = SURFACE_IDLE;
    v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.inactive.rounding = egui::Rounding::same(RADIUS_CTRL);
    v.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, TEXT_PRIMARY);

    v.widgets.hovered.bg_fill = SURFACE_HOVER;
    v.widgets.hovered.weak_bg_fill = SURFACE_HOVER;
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT);
    v.widgets.hovered.rounding = egui::Rounding::same(RADIUS_CTRL);
    v.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::WHITE);

    v.widgets.active.bg_fill = ACCENT_PRIMARY;
    v.widgets.active.weak_bg_fill = ACCENT_PRIMARY;
    v.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT);
    v.widgets.active.rounding = egui::Rounding::same(RADIUS_CTRL);
    v.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::WHITE);

    v.selection.bg_fill = ACCENT_DIM;
    v.selection.stroke = egui::Stroke::new(1.0_f32, ACCENT);
    v.extreme_bg_color = RECESSED_FILL;

    style.visuals = v;
    ctx.set_style(style);
}

fn surface_card() -> egui::Frame {
    egui::Frame::none()
        .fill(CARD_FILL)
        .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(RADIUS_CARD)
        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
}

fn recessed_box() -> egui::Frame {
    egui::Frame::none()
        .fill(RECESSED_FILL)
        .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
        .rounding(RADIUS_GROUP)
        .inner_margin(egui::Margin::same(4.0))
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Tab {
    Iems,
    Mic,
    Devices,
}

#[derive(Default)]
struct MeterState {
    smooth: f32,
    hold: f32,
    hold_until: Option<Instant>,
    db_display: f32,
    clipped: bool,
}

impl MeterState {
    fn update(&mut self, raw: f32, now: Instant, refresh_text: bool) {
        self.smooth = raw.max(self.smooth * 0.84);
        if raw >= 0.99 {
            self.clipped = true;
        }
        if self.smooth >= self.hold {
            self.hold = self.smooth;
            self.hold_until = Some(now + Duration::from_millis(1200));
        } else if self.hold_until.map(|t| now >= t).unwrap_or(true) {
            self.hold = (self.hold * 0.94).max(self.smooth);
        }
        if refresh_text {
            self.db_display = self.smooth;
        }
    }
}

struct NewApoApp {
    tab: Tab,
    config: AppConfig,
    last_applied: AppConfig,
    last_apply_time: Instant,
    devices: Vec<AudioDevice>,
    is_admin: bool,
    com_registered: bool,
    show_graph: bool,
    show_mic_graph: bool,
    meter_out: MeterState,
    meter_mic: MeterState,
    last_db_text_update: Instant,
    presets: Vec<String>,
    selected_preset: String,
    preset_name_input: String,
    confirm_delete_out: Option<Instant>,
    mic_presets: Vec<String>,
    selected_mic_preset: String,
    mic_preset_name_input: String,
    confirm_delete_mic: Option<Instant>,
    input_devices: Vec<String>,
    mic_monitor: Option<monitor::MicMonitor>,
    status: String,
    status_time: Option<Instant>,
}

impl NewApoApp {
    fn new() -> Self {
        let devices = installer::list_active_devices().unwrap_or_default();
        let is_admin = installer::is_elevated();
        let com_registered = installer::is_com_registered();
        let mut config = AppConfig::load();
        let presets = AppConfig::list_presets();
        let mic_presets = AppConfig::list_mic_presets();
        let input_devices = monitor::list_input_device_names();
        let output_names: Vec<String> = devices
            .iter()
            .filter(|d| !d.is_capture)
            .map(|d| d.name.clone())
            .collect();
        if config.selected_output.is_empty() || !output_names.contains(&config.selected_output) {
            if let Some(first) = output_names.first() {
                config.selected_output = first.clone();
            }
        }
        if config.selected_mic.is_empty() || !input_devices.contains(&config.selected_mic) {
            if let Some(first) = input_devices.first() {
                config.selected_mic = first.clone();
            }
        }
        let selected_preset = if presets.contains(&config.active_preset) {
            config.active_preset.clone()
        } else {
            presets.first().cloned().unwrap_or_default()
        };
        let preset_name_input = selected_preset.clone();
        let selected_mic_preset = if mic_presets.contains(&config.active_mic_preset) {
            config.active_mic_preset.clone()
        } else {
            mic_presets.first().cloned().unwrap_or_default()
        };
        let mic_preset_name_input = selected_mic_preset.clone();
        let now = Instant::now();
        Self {
            tab: Tab::Iems,
            last_applied: config.clone(),
            config,
            last_apply_time: now,
            devices,
            is_admin,
            com_registered,
            show_graph: false,
            show_mic_graph: false,
            meter_out: MeterState::default(),
            meter_mic: MeterState::default(),
            last_db_text_update: now,
            presets,
            selected_preset,
            preset_name_input,
            confirm_delete_out: None,
            mic_presets,
            selected_mic_preset,
            mic_preset_name_input,
            confirm_delete_mic: None,
            input_devices,
            mic_monitor: None,
            status: format!("Portable: {}", AppConfig::config_path().display()),
            status_time: None,
        }
    }

    fn set_status(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
        self.status_time = Some(Instant::now());
    }

    fn save_config(&mut self) {
        match self.config.save() {
            Ok(()) => {
                self.last_applied = self.config.clone();
                self.last_apply_time = Instant::now();
                self.set_status("Configuración guardada (Ctrl+S).");
            }
            Err(e) => self.set_status(format!("Error al guardar: {e}")),
        }
    }

    fn maybe_realtime_apply(&mut self) {
        if self.config != self.last_applied && self.last_apply_time.elapsed().as_millis() >= 60 {
            if self.config.save().is_ok() {
                self.last_applied = self.config.clone();
                self.last_apply_time = Instant::now();
            }
        }
    }

    fn selected_output_device(&self) -> Option<&AudioDevice> {
        self.devices
            .iter()
            .find(|d| !d.is_capture && d.name == self.config.selected_output)
    }

    fn selected_capture_device(&self) -> Option<&AudioDevice> {
        self.devices.iter().find(|d| {
            d.is_capture
                && (d.name == self.config.selected_mic
                    || self.config.selected_mic.contains(&d.name)
                    || d.name.contains(&self.config.selected_mic))
        })
    }
}

fn nav_pill_tab(ui: &mut egui::Ui, selected: bool, label: &str, badge_ok: Option<bool>) -> bool {
    let fill = if selected { ACCENT_DIM } else { egui::Color32::TRANSPARENT };
    let stroke = if selected {
        egui::Stroke::new(1.0_f32, ACCENT)
    } else {
        egui::Stroke::NONE
    };
    let text_col = if selected { egui::Color32::WHITE } else { TEXT_MUTED };

    let mut text = label.to_string();
    if let Some(ok) = badge_ok {
        if ok {
            text.push_str("  •");
        }
    }

    let resp = ui.add(
        egui::Button::new(egui::RichText::new(text).strong().color(text_col))
            .fill(fill)
            .stroke(stroke)
            .rounding(999.0)
            .min_size(egui::vec2(0.0, 28.0)),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Animated-feel pill toggle switch (track + circular knob).
fn fluent_switch(ui: &mut egui::Ui, enabled: &mut bool, tooltip: &str) {
    let size = egui::vec2(48.0, 24.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if resp.clicked() {
        *enabled = !*enabled;
        resp.mark_changed();
    }
    let painter = ui.painter_at(rect);
    let bg = if *enabled {
        EMERALD
    } else {
        egui::Color32::from_rgb(45, 55, 72)
    };
    let stroke = if resp.hovered() {
        egui::Stroke::new(1.2_f32, egui::Color32::WHITE)
    } else {
        egui::Stroke::new(1.0_f32, BORDER_STRONG)
    };
    painter.rect(rect, 999.0, bg, stroke);

    let r = 8.5_f32;
    let kx = if *enabled {
        rect.right() - r - 3.5
    } else {
        rect.left() + r + 3.5
    };
    painter.circle_filled(egui::pos2(kx, rect.center().y), r, egui::Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip);
}

fn apo_status_badge(ui: &mut egui::Ui, installed: bool) -> bool {
    let (fill, border, col, txt, tip) = if installed {
        (
            egui::Color32::from_rgba_premultiplied(12, 56, 32, 200),
            EMERALD,
            EMERALD,
            "APO ACTIVO",
            "El motor APO está instalado en este dispositivo (clic para ir a Dispositivos)",
        )
    } else {
        (
            egui::Color32::from_rgba_premultiplied(68, 44, 10, 200),
            AMBER,
            AMBER,
            "SIN APO • Instalar",
            "Este dispositivo aún no tiene el APO activo (clic para instalarlo en Dispositivos)",
        )
    };
    ui.add(
        egui::Button::new(egui::RichText::new(txt).small().strong().color(col))
            .fill(fill)
            .stroke(egui::Stroke::new(1.0_f32, border))
            .rounding(999.0)
            .min_size(egui::vec2(0.0, 22.0)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .on_hover_text(tip)
    .clicked()
}

impl eframe::App for NewApoApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Global keyboard shortcuts (Ctrl+S save, Ctrl+G graph)
        let (ctrl_s, ctrl_g) = ctx.input(|i| {
            (
                i.modifiers.command && i.key_pressed(egui::Key::S),
                i.modifiers.command && i.key_pressed(egui::Key::G),
            )
        });
        if ctrl_s {
            self.save_config();
        }
        if ctrl_g {
            match self.tab {
                Tab::Iems => self.show_graph = !self.show_graph,
                Tab::Mic => self.show_mic_graph = !self.show_mic_graph,
                Tab::Devices => {}
            }
        }

        // Expire 2-step delete confirmations after 3 seconds
        if self.confirm_delete_out.map(|t| t.elapsed().as_secs() >= 3).unwrap_or(false) {
            self.confirm_delete_out = None;
        }
        if self.confirm_delete_mic.map(|t| t.elapsed().as_secs() >= 3).unwrap_or(false) {
            self.confirm_delete_mic = None;
        }

        // Real-time Peak Metering (device-specific when matched, fallback to default)
        let now = Instant::now();
        let refresh_text = self.last_db_text_update.elapsed().as_millis() >= 250;
        if refresh_text {
            self.last_db_text_update = now;
        }
        match self.tab {
            Tab::Iems => {
                let raw = self
                    .selected_output_device()
                    .map(|d| installer::get_device_peak_level(&d.id))
                    .unwrap_or_else(|| installer::get_default_peak_level(false));
                self.meter_out.update(raw, now, refresh_text);
                ctx.request_repaint_after(Duration::from_millis(33));
            }
            Tab::Mic => {
                let raw = self
                    .selected_capture_device()
                    .map(|d| installer::get_device_peak_level(&d.id))
                    .unwrap_or_else(|| installer::get_default_peak_level(true));
                self.meter_mic.update(raw, now, refresh_text);
                ctx.request_repaint_after(Duration::from_millis(33));
            }
            Tab::Devices => {}
        }

        let out_has_apo = self.selected_output_device().map(|d| d.apo_installed);
        let mic_has_apo = self.selected_capture_device().map(|d| d.apo_installed);

        // --- Navigation Layer (Glass Header) ---
        egui::TopBottomPanel::top("top_bar")
            .frame(
                egui::Frame::none()
                    .fill(BG_NAV)
                    .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(16.0, 9.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("AetherEQ").size(16.5).strong().color(ACCENT));
                    ui.add_space(10.0);

                    if nav_pill_tab(ui, self.tab == Tab::Iems, "Auriculares / Altavoces", out_has_apo) {
                        self.tab = Tab::Iems;
                    }
                    if nav_pill_tab(ui, self.tab == Tab::Mic, "Micrófono (Sonar)", mic_has_apo) {
                        self.tab = Tab::Mic;
                    }
                    let installed_count = self.devices.iter().filter(|d| d.apo_installed).count();
                    let dev_lbl = if installed_count > 0 {
                        format!("Dispositivos ({installed_count})")
                    } else {
                        "Dispositivos / APO".to_string()
                    };
                    if nav_pill_tab(ui, self.tab == Tab::Devices, &dev_lbl, None) {
                        self.tab = Tab::Devices;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Primary CTA — only button in header with vibrant accent fill
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("Guardar").strong().color(egui::Color32::WHITE),
                                )
                                .fill(ACCENT_PRIMARY)
                                .rounding(RADIUS_CTRL)
                                .min_size(egui::vec2(86.0, 28.0)),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Guardar configuración (Ctrl+S)")
                            .clicked()
                        {
                            self.save_config();
                        }

                        if !self.is_admin {
                            ui.label(
                                egui::RichText::new("Modo Usuario")
                                    .small()
                                    .color(TEXT_MUTED),
                            )
                            .on_hover_text("Para instalar/desinstalar el APO en dispositivos usa Dispositivos -> Reiniciar como Admin");
                        }
                    });
                });
            });

        // --- Footer Status Bar ---
        egui::TopBottomPanel::bottom("status_bar")
            .frame(
                egui::Frame::none()
                    .fill(BG_NAV)
                    .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(16.0, 6.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let is_recent = self
                        .status_time
                        .map(|t| t.elapsed().as_secs() < 4)
                        .unwrap_or(false);
                    let status_col = if is_recent { ACCENT } else { TEXT_MUTED };
                    ui.label(egui::RichText::new(&self.status).small().color(status_col));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(
                                "Rueda: ±0.5 dB  •  Shift+Arrastrar: fino  •  Doble clic: 0 dB  •  Ctrl+G: Gráfica",
                            )
                            .small()
                            .color(TEXT_MUTED),
                        );
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG_CANVAS).inner_margin(egui::Margin::same(12.0)))
            .show(ctx, |ui| match self.tab {
                Tab::Iems => self.ui_iems_peace(ui),
                Tab::Mic => self.ui_mic(ui),
                Tab::Devices => self.ui_devices(ui),
            });

        self.maybe_realtime_apply();
    }
}

/// Vertical fader (-30..+30 dB) with scroll wheel, Shift fine-drag, double-click reset & live tooltip.
fn peace_vertical_fader(
    ui: &mut egui::Ui,
    value: &mut f32,
    band_enabled: bool,
    height: f32,
) -> egui::Response {
    let width = 34.0;
    let (rect, mut response) =
        ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click_and_drag());

    let min_db = -30.0_f32;
    let max_db = 30.0_f32;
    let track_top = rect.top() + 8.0;
    let track_bottom = rect.bottom() - 8.0;
    let track_h = (track_bottom - track_top).max(1.0);
    let mid_y = track_top + track_h * 0.5;

    let shift = ui.input(|i| i.modifiers.shift);

    if response.dragged() {
        if shift {
            let dy = response.drag_delta().y;
            let delta_db = (-dy / track_h) * (max_db - min_db) * 0.22;
            *value = ((*value + delta_db).clamp(min_db, max_db) * 10.0).round() / 10.0;
            response.mark_changed();
        } else if let Some(pos) = response.interact_pointer_pos() {
            let t = ((track_bottom - pos.y) / track_h).clamp(0.0, 1.0);
            let new_val = min_db + t * (max_db - min_db);
            *value = (new_val * 10.0).round() / 10.0;
            response.mark_changed();
        }
    } else if response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            let t = ((track_bottom - pos.y) / track_h).clamp(0.0, 1.0);
            let new_val = min_db + t * (max_db - min_db);
            *value = (new_val * 10.0).round() / 10.0;
            response.mark_changed();
        }
    }

    // Mouse wheel adjustment when hovering fader
    if response.hovered() {
        let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.5 {
            let step = if shift { 0.1 } else { 0.5 };
            let dir = if scroll_y > 0.0 { 1.0 } else { -1.0 };
            *value = ((*value + dir * step).clamp(min_db, max_db) * 10.0).round() / 10.0;
            response.mark_changed();
        }
    }

    if response.double_clicked() {
        *value = 0.0;
        response.mark_changed();
    }

    let painter = ui.painter_at(rect);
    let cx = rect.center().x;

    // Subtle tick marks
    let tick_color = egui::Color32::from_rgb(44, 55, 74);
    let zero_tick = egui::Color32::from_rgb(86, 104, 132);
    for step in 0..=10 {
        let ty = track_top + (step as f32 / 10.0) * track_h;
        let len = if step == 5 { 13.0 } else { 7.0 };
        let col = if step == 5 { zero_tick } else { tick_color };
        painter.line_segment(
            [egui::pos2(cx - len, ty), egui::pos2(cx - 5.0, ty)],
            egui::Stroke::new(1.0_f32, col),
        );
        painter.line_segment(
            [egui::pos2(cx + 5.0, ty), egui::pos2(cx + len, ty)],
            egui::Stroke::new(1.0_f32, col),
        );
    }

    // Recessed rail
    let rail_rect =
        egui::Rect::from_center_size(egui::pos2(cx, rect.center().y), egui::vec2(5.0, track_h));
    painter.rect_filled(rail_rect, 3.0, RECESSED_FILL);

    // Active fill from 0 dB to thumb
    let norm = ((*value - min_db) / (max_db - min_db)).clamp(0.0, 1.0);
    let thumb_y = track_bottom - norm * track_h;
    let fill_top = thumb_y.min(mid_y);
    let fill_bottom = thumb_y.max(mid_y);
    let bar_col = if band_enabled {
        ACCENT_PRIMARY
    } else {
        egui::Color32::from_rgb(64, 76, 96)
    };
    if (fill_bottom - fill_top) > 1.0 {
        let active_rect = egui::Rect::from_min_max(
            egui::pos2(cx - 2.5, fill_top),
            egui::pos2(cx + 2.5, fill_bottom),
        );
        painter.rect_filled(active_rect, 2.5, bar_col);
    }

    // Pill thumb
    let thumb_rect = egui::Rect::from_center_size(egui::pos2(cx, thumb_y), egui::vec2(22.0, 11.0));
    let thumb_fill = if !band_enabled {
        egui::Color32::from_rgb(75, 88, 110)
    } else if response.hovered() || response.dragged() {
        ACCENT
    } else {
        ACCENT_PRIMARY
    };
    let thumb_border = if response.dragged() {
        egui::Color32::WHITE
    } else {
        egui::Color32::from_rgb(186, 230, 253)
    };
    painter.rect(
        thumb_rect,
        4.0,
        thumb_fill,
        egui::Stroke::new(1.0_f32, thumb_border),
    );

    if response.dragged() {
        egui::show_tooltip_at_pointer(
            ui.ctx(),
            ui.layer_id(),
            response.id.with("drag_tip"),
            |ui| {
                ui.monospace(format!("{:+.1} dB", *value));
            },
        );
    }

    response.on_hover_cursor(egui::CursorIcon::ResizeVertical)
}

fn draw_peak_meter(ui: &mut egui::Ui, label: &str, meter: &mut MeterState) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).small().color(TEXT_MUTED));
        let reserve = if meter.clipped { 112.0 } else { 68.0 };
        let w = (ui.available_width() - reserve).max(120.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 12.0), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect(
            rect,
            6.0,
            RECESSED_FILL,
            egui::Stroke::new(1.0_f32, BORDER_SUBTLE),
        );

        let inner_w = rect.width() - 2.0;
        let fill_w = inner_w * meter.smooth.clamp(0.0, 1.0);
        if fill_w > 1.5 {
            let color = if meter.smooth > 0.92 {
                DANGER
            } else if meter.smooth > 0.72 {
                AMBER
            } else {
                EMERALD
            };
            let fill_rect = egui::Rect::from_min_size(
                egui::pos2(rect.min.x + 1.0, rect.min.y + 1.0),
                egui::vec2(fill_w, rect.height() - 2.0),
            );
            painter.rect_filled(fill_rect, 5.0, color);
        }

        // Peak-hold marker tick
        if meter.hold > 0.02 {
            let hx = rect.min.x + 1.0 + inner_w * meter.hold.clamp(0.0, 1.0);
            painter.line_segment(
                [
                    egui::pos2(hx, rect.top() + 1.5),
                    egui::pos2(hx, rect.bottom() - 1.5),
                ],
                egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(226, 232, 240)),
            );
        }

        let db = if meter.db_display > 1e-4 {
            format!("{:+.1} dB", 20.0 * meter.db_display.log10())
        } else {
            "-∞ dB".to_string()
        };
        ui.add_sized(
            [58.0, 14.0],
            egui::Label::new(egui::RichText::new(db).monospace().small().color(TEXT_MUTED)),
        );

        if meter.clipped {
            if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new("CLIP")
                            .small()
                            .strong()
                            .color(egui::Color32::WHITE),
                    )
                    .fill(DANGER)
                    .rounding(4.0)
                    .min_size(egui::vec2(38.0, 16.0)),
                )
                .on_hover_text("Se detectó pico >= 0 dBFS (clic para limpiar)")
                .clicked()
            {
                meter.clipped = false;
            }
        }
    });
}

fn filter_name(ft: FilterType) -> &'static str {
    match ft {
        FilterType::Peaking => "Peak (PK)",
        FilterType::LowShelf => "Low Shelf (LS)",
        FilterType::HighShelf => "High Shelf (HS)",
        FilterType::LowPass => "Low Pass (LP)",
        FilterType::HighPass => "High Pass (HP)",
    }
}

fn paint_filter_curve(painter: &egui::Painter, rect: egui::Rect, ft: FilterType, enabled: bool) {
    let r = rect.shrink2(egui::vec2(5.0, 3.0));
    let base_y = r.bottom() - 1.0;
    let top_y = r.top() + 1.0;
    let mid_y = r.center().y;

    painter.line_segment(
        [egui::pos2(r.left(), base_y), egui::pos2(r.right(), base_y)],
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(64, 78, 98)),
    );

    let pts: Vec<egui::Pos2> = match ft {
        FilterType::Peaking => (0..=16)
            .map(|i| {
                let t = i as f32 / 16.0;
                let x = r.left() + t * r.width();
                let d = (t - 0.5) * 4.5;
                let bell = (-d * d).exp();
                let y = base_y - bell * (base_y - top_y);
                egui::pos2(x, y)
            })
            .collect(),
        FilterType::LowShelf => vec![
            egui::pos2(r.left(), top_y),
            egui::pos2(r.left() + r.width() * 0.35, top_y),
            egui::pos2(r.left() + r.width() * 0.65, base_y),
            egui::pos2(r.right(), base_y),
        ],
        FilterType::HighShelf => vec![
            egui::pos2(r.left(), base_y),
            egui::pos2(r.left() + r.width() * 0.35, base_y),
            egui::pos2(r.left() + r.width() * 0.65, top_y),
            egui::pos2(r.right(), top_y),
        ],
        FilterType::LowPass => vec![
            egui::pos2(r.left(), mid_y),
            egui::pos2(r.left() + r.width() * 0.55, mid_y),
            egui::pos2(r.left() + r.width() * 0.78, mid_y + (base_y - mid_y) * 0.35),
            egui::pos2(r.right(), r.bottom()),
        ],
        FilterType::HighPass => vec![
            egui::pos2(r.left(), r.bottom()),
            egui::pos2(r.left() + r.width() * 0.22, mid_y + (base_y - mid_y) * 0.35),
            egui::pos2(r.left() + r.width() * 0.45, mid_y),
            egui::pos2(r.right(), mid_y),
        ],
    };

    let curve_col = if enabled {
        ACCENT
    } else {
        egui::Color32::from_rgb(90, 104, 126)
    };
    painter.add(egui::Shape::line(pts, egui::Stroke::new(1.8_f32, curve_col)));
}

fn filter_icon_dropdown(ui: &mut egui::Ui, id: egui::Id, band: &mut EqBand) {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(42.0, 20.0), egui::Sense::click());
    if response.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
    }

    let painter = ui.painter_at(rect);
    let bg = if response.hovered() { SURFACE_HOVER } else { SURFACE_IDLE };
    let border = if response.hovered() { ACCENT } else { BORDER_SUBTLE };
    painter.rect(rect, RADIUS_CTRL, bg, egui::Stroke::new(1.0_f32, border));
    paint_filter_curve(&painter, rect, band.filter_type, band.enabled);

    let all_types = [
        FilterType::Peaking,
        FilterType::LowShelf,
        FilterType::HighShelf,
        FilterType::LowPass,
        FilterType::HighPass,
    ];

    egui::popup_below_widget(
        ui,
        id,
        &response,
        egui::PopupCloseBehavior::CloseOnClick,
        |ui| {
            ui.set_min_width(146.0);
            for ft in all_types {
                let is_sel = band.filter_type == ft;
                ui.horizontal(|ui| {
                    let (icon_rect, icon_resp) =
                        ui.allocate_exact_size(egui::vec2(32.0, 16.0), egui::Sense::click());
                    paint_filter_curve(&ui.painter_at(icon_rect), icon_rect, ft, true);
                    let lbl_resp = ui.selectable_label(is_sel, filter_name(ft));
                    if icon_resp.clicked() || lbl_resp.clicked() {
                        band.filter_type = ft;
                        if matches!(ft, FilterType::HighPass | FilterType::LowPass)
                            && (band.q - 1.41).abs() < 0.05
                        {
                            band.q = 0.71;
                        }
                    }
                });
            }
        },
    );

    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(filter_name(band.filter_type));
}

/// Small per-band active/bypass indicator dot above each column.
fn band_enable_dot(ui: &mut egui::Ui, enabled: &mut bool, idx: usize) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(42.0, 14.0), egui::Sense::click());
    if resp.clicked() {
        *enabled = !*enabled;
    }
    let p = ui.painter_at(rect);
    let dot_col = if *enabled {
        EMERALD
    } else {
        egui::Color32::from_rgb(71, 85, 105)
    };
    let dot_pos = egui::pos2(rect.left() + 8.0, rect.center().y);
    p.circle_filled(dot_pos, 3.5, dot_col);
    p.text(
        egui::pos2(rect.left() + 16.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        format!("{}", idx + 1),
        egui::FontId::proportional(10.0),
        if *enabled { TEXT_MUTED } else { egui::Color32::from_rgb(82, 95, 115) },
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if *enabled {
            "Banda activa (clic para silenciar esta banda)"
        } else {
            "Banda en bypass (clic para activar)"
        });
}

fn draw_peace_eq_bank(
    ui: &mut egui::Ui,
    id_prefix: &str,
    bands: &mut [EqBand],
    fader_h: f32,
    sliders_area_w: f32,
) {
    // Left labels column — exact matching row heights & 6px vertical spacing
    ui.vertical(|ui| {
        ui.set_width(74.0);
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.add_sized(
            [72.0, 14.0],
            egui::Label::new(egui::RichText::new("Band").small().color(TEXT_MUTED)),
        );
        ui.add_sized(
            [72.0, 20.0],
            egui::Label::new(egui::RichText::new("Freq (Hz)").small().color(TEXT_MUTED)),
        );

        let (scale_rect, _) =
            ui.allocate_exact_size(egui::vec2(72.0, fader_h), egui::Sense::hover());
        let p = ui.painter_at(scale_rect);
        p.text(
            egui::pos2(scale_rect.left(), scale_rect.top() + 8.0),
            egui::Align2::LEFT_CENTER,
            "+30 dB",
            egui::FontId::proportional(11.0),
            TEXT_MUTED,
        );
        p.text(
            egui::pos2(scale_rect.left(), scale_rect.center().y),
            egui::Align2::LEFT_CENTER,
            "0 dB",
            egui::FontId::proportional(11.0),
            ACCENT,
        );
        p.text(
            egui::pos2(scale_rect.left(), scale_rect.bottom() - 8.0),
            egui::Align2::LEFT_CENTER,
            "-30 dB",
            egui::FontId::proportional(11.0),
            TEXT_MUTED,
        );

        ui.add_sized(
            [72.0, 20.0],
            egui::Label::new(egui::RichText::new("Gain (dB)").small().color(TEXT_MUTED)),
        );
        ui.add_sized(
            [72.0, 20.0],
            egui::Label::new(egui::RichText::new("Quality (Q)").small().color(TEXT_MUTED)),
        );
        ui.add_sized(
            [72.0, 20.0],
            egui::Label::new(egui::RichText::new("Filter").small().color(TEXT_MUTED)),
        );
    });

    let col_h = fader_h + 128.0;
    egui::ScrollArea::horizontal()
        .id_salt(format!("{id_prefix}_scroll"))
        .max_width(sliders_area_w)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(3.0, 6.0);
            ui.horizontal_top(|ui| {
                for (i, band) in bands.iter_mut().enumerate() {
                    ui.allocate_ui_with_layout(
                        egui::vec2(44.0, col_h),
                        egui::Layout::top_down(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 6.0;
                            band_enable_dot(ui, &mut band.enabled, i);

                            ui.add_sized(
                                [42.0, 20.0],
                                egui::DragValue::new(&mut band.freq_hz)
                                    .range(10.0..=24000.0)
                                    .speed(10.0)
                                    .max_decimals(0),
                            );

                            peace_vertical_fader(ui, &mut band.gain_db, band.enabled, fader_h);

                            ui.add_sized(
                                [42.0, 20.0],
                                egui::DragValue::new(&mut band.gain_db)
                                    .range(-30.0..=30.0)
                                    .speed(0.1)
                                    .fixed_decimals(1),
                            );

                            ui.add_sized(
                                [42.0, 20.0],
                                egui::DragValue::new(&mut band.q)
                                    .range(0.1..=20.0)
                                    .speed(0.05)
                                    .fixed_decimals(2),
                            );

                            let popup_id = ui.make_persistent_id(format!("{id_prefix}_ft_pop_{i}"));
                            filter_icon_dropdown(ui, popup_id, band);
                        },
                    );
                }
            });
        });
}

impl NewApoApp {
    fn ui_iems_peace(&mut self, ui: &mut egui::Ui) {
        let out_installed = self
            .selected_output_device()
            .map(|d| d.apo_installed)
            .unwrap_or(false);
        let mut go_devices = false;

        // Top Card: Output Device + APO Badge + Preamp + Peak Meter
        surface_card().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Salida:");
                egui::ComboBox::from_id_salt("out_device_combo")
                    .selected_text(if self.config.selected_output.is_empty() {
                        "Predeterminado"
                    } else {
                        &self.config.selected_output
                    })
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        for dev in self.devices.iter().filter(|d| !d.is_capture) {
                            ui.selectable_value(
                                &mut self.config.selected_output,
                                dev.name.clone(),
                                &dev.name,
                            );
                        }
                    });
                if apo_status_badge(ui, out_installed) {
                    go_devices = true;
                }
                ui.separator();
                ui.strong("Preamp");
                ui.add(
                    egui::DragValue::new(&mut self.config.iem.preamp_db)
                        .range(-30.0..=30.0)
                        .speed(0.1)
                        .fixed_decimals(1)
                        .suffix(" dB"),
                )
                .on_hover_text("Ganancia previa global (doble clic para editar)");
                let slider_w = (ui.available_width() - 95.0).max(100.0);
                ui.spacing_mut().slider_width = slider_w;
                ui.add(
                    egui::Slider::new(&mut self.config.iem.preamp_db, -30.0..=30.0)
                        .show_value(false),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    fluent_switch(
                        ui,
                        &mut self.config.iem.enabled,
                        "Activar / desactivar procesamiento de salida",
                    );
                });
            });
            ui.add_space(6.0);
            draw_peak_meter(ui, "Output:", &mut self.meter_out);
        });

        if go_devices {
            self.tab = Tab::Devices;
            return;
        }

        ui.add_space(8.0);

        let avail_h = (ui.available_height() - 4.0).max(320.0);
        let card_inner_h = avail_h - 22.0;
        let fader_h = (avail_h - 175.0).clamp(150.0, 340.0);
        let right_w = 228.0;

        ui.horizontal_top(|ui| {
            let eq_card_w = (ui.available_width() - right_w - 72.0).max(320.0);
            surface_card().show(ui, |ui| {
                ui.set_width(eq_card_w);
                ui.set_max_width(eq_card_w);
                ui.set_min_height(card_inner_h);
                ui.horizontal_top(|ui| {
                    let sliders_w = (eq_card_w - 90.0).max(200.0);
                    draw_peace_eq_bank(ui, "iem", &mut self.config.iem.bands, fader_h, sliders_w);
                });
            });

            surface_card().show(ui, |ui| {
                ui.set_width(right_w);
                ui.set_min_height(card_inner_h);
                ui.vertical(|ui| {
                        let full_w = right_w - 6.0;
                        let half_w = (full_w - 8.0) * 0.5;

                        ui.strong("Ecualizador");
                        ui.add_space(2.0);
                        if ui
                            .add_sized([full_w, 26.0], egui::Button::new("Flatten (0 dB)"))
                            .clicked()
                        {
                            for b in &mut self.config.iem.bands {
                                b.gain_db = 0.0;
                            }
                            self.config.iem.preamp_db = 0.0;
                        }
                        ui.horizontal(|ui| {
                            if ui.add_sized([half_w, 24.0], egui::Button::new("Expand")).clicked() {
                                for b in &mut self.config.iem.bands {
                                    b.gain_db = (b.gain_db * 1.1).clamp(-30.0, 30.0);
                                }
                            }
                            if ui
                                .add_sized([half_w, 24.0], egui::Button::new("Compress"))
                                .clicked()
                            {
                                for b in &mut self.config.iem.bands {
                                    b.gain_db = (b.gain_db * 0.9).clamp(-30.0, 30.0);
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            if ui.add_sized([half_w, 24.0], egui::Button::new("+ Banda")).clicked()
                                && self.config.iem.bands.len() < MAX_EQ_BANDS
                            {
                                self.config.iem.bands.push(EqBand {
                                    enabled: true,
                                    ..Default::default()
                                });
                            }
                            if ui.add_sized([half_w, 24.0], egui::Button::new("- Banda")).clicked()
                                && self.config.iem.bands.len() > 1
                            {
                                self.config.iem.bands.pop();
                            }
                        });

                        ui.add_space(4.0);
                        ui.label(egui::RichText::new("Balance L / R").small().color(TEXT_MUTED));
                        ui.add(
                            egui::Slider::new(&mut self.config.iem.balance, -1.0..=1.0)
                                .show_value(true),
                        );
                        ui.checkbox(&mut self.config.iem.limiter_enabled, "Limitador (-0.3 dBFS)");

                        ui.add_space(6.0);
                        ui.separator();
                        ui.strong("Presets");

                        let prev_sel = self.selected_preset.clone();
                        recessed_box().show(ui, |ui| {
                            ui.set_width(full_w - 8.0);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            egui::ScrollArea::vertical()
                                .id_salt("presets_list_scroll")
                                .max_height(92.0)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    if self.presets.is_empty() {
                                        ui.label(
                                            egui::RichText::new("Sin presets guardados")
                                                .small()
                                                .color(TEXT_MUTED),
                                        );
                                    } else {
                                        for name in &self.presets {
                                            let is_sel = self.selected_preset == *name;
                                            let fill = if is_sel {
                                                ACCENT_PRIMARY
                                            } else {
                                                egui::Color32::TRANSPARENT
                                            };
                                            let text = if is_sel {
                                                egui::RichText::new(name)
                                                    .small()
                                                    .strong()
                                                    .color(egui::Color32::WHITE)
                                            } else {
                                                egui::RichText::new(name)
                                                    .small()
                                                    .color(TEXT_PRIMARY)
                                            };
                                            let btn = egui::Button::new(text)
                                                .fill(fill)
                                                .stroke(egui::Stroke::NONE)
                                                .rounding(4.0)
                                                .min_size(egui::vec2(full_w - 18.0, 19.0));
                                            if ui
                                                .add(btn)
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                self.selected_preset = name.clone();
                                                self.confirm_delete_out = None;
                                            }
                                        }
                                    }
                                });
                        });
                        if self.selected_preset != prev_sel && !self.selected_preset.is_empty() {
                            match AppConfig::load_preset(&self.selected_preset) {
                                Ok(iem) => {
                                    self.config.iem = iem;
                                    self.config.active_preset = self.selected_preset.clone();
                                    self.preset_name_input = self.selected_preset.clone();
                                    self.set_status(format!(
                                        "Preset cargado: {}",
                                        self.selected_preset
                                    ));
                                }
                                Err(e) => self.set_status(format!("Error cargando preset: {e}")),
                            }
                        }

                        ui.add_sized(
                            [full_w, 22.0],
                            egui::TextEdit::singleline(&mut self.preset_name_input)
                                .hint_text("Nombre del preset..."),
                        );
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("Guardar")
                                            .strong()
                                            .color(egui::Color32::WHITE),
                                    )
                                    .fill(ACCENT_PRIMARY)
                                    .min_size(egui::vec2(half_w, 24.0)),
                                )
                                .clicked()
                            {
                                let name = self.preset_name_input.trim().to_string();
                                match AppConfig::save_preset(&name, &self.config.iem) {
                                    Ok(()) => {
                                        self.presets = AppConfig::list_presets();
                                        self.selected_preset = name.clone();
                                        self.config.active_preset = name.clone();
                                        self.set_status(format!("Preset guardado: {name}"));
                                    }
                                    Err(e) => self.set_status(format!("Error: {e}")),
                                }
                            }

                            let confirming = self.confirm_delete_out.is_some();
                            let del_btn = if confirming {
                                egui::Button::new(
                                    egui::RichText::new("¿Seguro?")
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(DANGER)
                                .min_size(egui::vec2(half_w, 24.0))
                            } else {
                                egui::Button::new("Borrar").min_size(egui::vec2(half_w, 24.0))
                            };
                            if ui.add(del_btn).clicked() && !self.selected_preset.is_empty() {
                                if confirming {
                                    if AppConfig::delete_preset(&self.selected_preset).is_ok() {
                                        self.set_status(format!(
                                            "Preset borrado: {}",
                                            self.selected_preset
                                        ));
                                        self.selected_preset.clear();
                                        self.presets = AppConfig::list_presets();
                                    }
                                    self.confirm_delete_out = None;
                                } else {
                                    self.confirm_delete_out = Some(Instant::now());
                                }
                            }
                        });

                        ui.horizontal(|ui| {
                            if ui.add_sized([half_w, 24.0], egui::Button::new("Importar")).clicked()
                            {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("AutoEQ / Peace / JSON", &["txt", "peace", "json"])
                                    .pick_file()
                                {
                                    if let Ok(content) = std::fs::read_to_string(&path) {
                                        let parsed = if path.extension().and_then(|s| s.to_str())
                                            == Some("json")
                                        {
                                            serde_json::from_str(&content).unwrap_or_default()
                                        } else {
                                            parse_autoeq_txt(&content)
                                        };
                                        if parsed.bands.is_empty() {
                                            self.set_status(format!(
                                                "Sin filtros válidos en {}",
                                                path.display()
                                            ));
                                        } else {
                                            self.config.iem = parsed;
                                            if let Some(stem) =
                                                path.file_stem().and_then(|s| s.to_str())
                                            {
                                                self.preset_name_input = stem.to_string();
                                            }
                                            self.set_status(format!(
                                                "Importado ({} bandas): {}",
                                                self.config.iem.bands.len(),
                                                path.display()
                                            ));
                                        }
                                    }
                                }
                            }
                            if ui.add_sized([half_w, 24.0], egui::Button::new("Exportar")).clicked()
                            {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("AutoEQ (.txt)", &["txt"])
                                    .set_file_name("preset.txt")
                                    .save_file()
                                {
                                    let txt = export_autoeq_txt(&self.config.iem);
                                    match std::fs::write(&path, txt) {
                                        Ok(()) => {
                                            self.set_status(format!("Exportado: {}", path.display()))
                                        }
                                        Err(e) => {
                                            self.set_status(format!("Error exportando: {e}"))
                                        }
                                    }
                                }
                            }
                        });

                        ui.add_space(4.0);
                        let graph_lbl = if self.show_graph {
                            "Ocultar Gráfica EQ"
                        } else {
                            "Mostrar Gráfica EQ (Ctrl+G)"
                        };
                        if ui.add_sized([full_w, 26.0], egui::Button::new(graph_lbl)).clicked() {
                            self.show_graph = !self.show_graph;
                        }
                });
            });
        });

        if self.show_graph {
            let mut open = self.show_graph;
            egui::Window::new("Gráfica de Respuesta EQ (Auriculares / Altavoces)")
                .open(&mut open)
                .default_size([680.0, 270.0])
                .resizable(true)
                .show(ui.ctx(), |ui| {
                    self.draw_eq_curve_for(ui, &self.config.iem.bands, self.config.iem.preamp_db);
                });
            self.show_graph = open;
        }
    }

    /// Interactive EQ curve with translucent fill, band node markers & cursor frequency/dB readout.
    fn draw_eq_curve_for(&self, ui: &mut egui::Ui, bands: &[EqBand], preamp_db: f32) {
        let mut proc = IemProcessor::new(48000.0);
        let temp_cfg = shared::IemConfig {
            enabled: true,
            preamp_db,
            balance: 0.0,
            limiter_enabled: false,
            bands: bands.to_vec(),
        };
        proc.update_config(&temp_cfg);

        let size = egui::vec2(ui.available_width().max(320.0), ui.available_height().max(170.0));
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect(
            rect,
            RADIUS_GROUP,
            RECESSED_FILL,
            egui::Stroke::new(1.0_f32, BORDER_SUBTLE),
        );

        let mid_y = rect.center().y;
        let max_db = 24.0_f32;
        let zero_y = mid_y;

        // Horizontal dB grid
        for db_line in [-18.0_f32, -12.0, -6.0, 0.0, 6.0, 12.0, 18.0] {
            let y = mid_y - (db_line / max_db) * (rect.height() * 0.45);
            let is_zero = db_line == 0.0;
            let col = if is_zero {
                egui::Color32::from_rgb(71, 88, 114)
            } else {
                egui::Color32::from_rgb(24, 32, 46)
            };
            painter.line_segment(
                [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
                egui::Stroke::new(1.0_f32, col),
            );
            if db_line == -12.0 || db_line == 0.0 || db_line == 12.0 {
                painter.text(
                    egui::pos2(rect.left() + 6.0, y - 2.0),
                    egui::Align2::LEFT_BOTTOM,
                    format!("{db_line:+.0} dB"),
                    egui::FontId::proportional(10.0),
                    TEXT_MUTED,
                );
            }
        }

        // Vertical frequency grid
        for (freq, lbl) in [
            (50.0_f64, "50"),
            (100.0, "100"),
            (250.0, "250"),
            (500.0, "500"),
            (1000.0, "1k"),
            (2000.0, "2k"),
            (4000.0, "4k"),
            (8000.0, "8k"),
            (16000.0, "16k"),
        ] {
            let t = ((freq / 20.0).log10() / 3.0) as f32;
            let x = rect.left() + t * rect.width();
            painter.line_segment(
                [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(24, 32, 46)),
            );
            painter.text(
                egui::pos2(x + 3.0, rect.bottom() - 3.0),
                egui::Align2::LEFT_BOTTOM,
                lbl,
                egui::FontId::proportional(10.0),
                TEXT_MUTED,
            );
        }

        // Curve + vertical glow fill bars from 0 dB
        let steps = 220;
        let mut points = Vec::with_capacity(steps);
        let fill_stroke = egui::Stroke::new(
            (rect.width() / steps as f32) + 0.8,
            egui::Color32::from_rgba_premultiplied(8, 52, 82, 70),
        );
        for s in 0..steps {
            let t = s as f64 / (steps - 1) as f64;
            let freq = 20.0 * (1000.0f64).powf(t);
            let db = proc
                .response_db(freq, preamp_db)
                .clamp(-max_db as f64, max_db as f64);
            let x = rect.left() + (t as f32) * rect.width();
            let y = mid_y - (db as f32 / max_db) * (rect.height() * 0.45);
            if (y - zero_y).abs() > 1.0 {
                painter.line_segment([egui::pos2(x, zero_y), egui::pos2(x, y)], fill_stroke);
            }
            points.push(egui::pos2(x, y));
        }
        painter.add(egui::Shape::line(points, egui::Stroke::new(2.2_f32, ACCENT)));

        // Band node dots
        for b in bands.iter().filter(|b| b.enabled) {
            let f = (b.freq_hz as f64).clamp(20.0, 20000.0);
            let t = ((f / 20.0).log10() / 3.0) as f32;
            let db = proc
                .response_db(f, preamp_db)
                .clamp(-max_db as f64, max_db as f64);
            let x = rect.left() + t * rect.width();
            let y = mid_y - (db as f32 / max_db) * (rect.height() * 0.45);
            painter.circle(
                egui::pos2(x, y),
                3.2,
                ACCENT_PRIMARY,
                egui::Stroke::new(1.0_f32, egui::Color32::WHITE),
            );
        }

        // Live hover crosshair readout
        if let Some(pos) = response.hover_pos() {
            if rect.contains(pos) {
                let t = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64;
                let freq = 20.0 * (1000.0f64).powf(t);
                let db = proc.response_db(freq, preamp_db);
                let cy = mid_y
                    - ((db.clamp(-max_db as f64, max_db as f64) as f32) / max_db)
                        * (rect.height() * 0.45);
                painter.line_segment(
                    [egui::pos2(pos.x, rect.top()), egui::pos2(pos.x, rect.bottom())],
                    egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(76, 95, 125)),
                );
                painter.circle_filled(egui::pos2(pos.x, cy), 4.0, egui::Color32::WHITE);
                let freq_str = if freq >= 1000.0 {
                    format!("{:.2} kHz", freq / 1000.0)
                } else {
                    format!("{:.0} Hz", freq)
                };
                painter.text(
                    egui::pos2(rect.right() - 8.0, rect.top() + 6.0),
                    egui::Align2::RIGHT_TOP,
                    format!("{freq_str}  •  {db:+.1} dB"),
                    egui::FontId::monospace(11.5),
                    TEXT_PRIMARY,
                );
            }
        }
    }

    fn ui_mic(&mut self, ui: &mut egui::Ui) {
        let mut monitor_toggle = false;
        let mut mic_changed = false;
        let mut go_devices = false;
        let is_monitoring = self.mic_monitor.is_some();
        let mic_installed = self
            .selected_capture_device()
            .map(|d| d.apo_installed)
            .unwrap_or(false);

        surface_card().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Micrófono:");
                let prev_mic = self.config.selected_mic.clone();
                egui::ComboBox::from_id_salt("mic_device_combo")
                    .selected_text(if self.config.selected_mic.is_empty() {
                        "Predeterminado"
                    } else {
                        &self.config.selected_mic
                    })
                    .width(210.0)
                    .show_ui(ui, |ui| {
                        for name in &self.input_devices {
                            ui.selectable_value(&mut self.config.selected_mic, name.clone(), name);
                        }
                    });
                if self.config.selected_mic != prev_mic {
                    mic_changed = true;
                }
                if apo_status_badge(ui, mic_installed) {
                    go_devices = true;
                }

                ui.separator();
                ui.checkbox(&mut self.config.mic.ai_noise_suppression, "AI Noise");
                ui.spacing_mut().slider_width = 86.0;
                ui.add(
                    egui::Slider::new(&mut self.config.mic.ai_strength, 0.0..=1.0).show_value(true),
                )
                .on_hover_text("Intensidad de supresión RNNoise (alineado en fase)");
                ui.checkbox(&mut self.config.mic.ai_dual_pass, "Ultra (2x)")
                    .on_hover_text("Doble pasada RNNoise en el mismo bloque de 10 ms (cero latencia extra, más agresivo contra ruido de fondo)");
                ui.separator();

                let (mon_fill, mon_lbl) = if is_monitoring {
                    (EMERALD, "Escuchando (ON)")
                } else {
                    (SURFACE_IDLE, "Escuchar Mic")
                };
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(mon_lbl)
                                .small()
                                .strong()
                                .color(egui::Color32::WHITE),
                        )
                        .fill(mon_fill)
                        .rounding(999.0)
                        .min_size(egui::vec2(118.0, 24.0)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    monitor_toggle = true;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    fluent_switch(
                        ui,
                        &mut self.config.mic.enabled,
                        "Activar / desactivar cadena Sonar de micrófono",
                    );
                });
            });
            ui.add_space(6.0);
            draw_peak_meter(ui, "Mic Input:", &mut self.meter_mic);
        });

        if go_devices {
            self.tab = Tab::Devices;
            return;
        }

        if monitor_toggle {
            if self.mic_monitor.is_some() {
                self.mic_monitor = None;
                self.set_status("Monitor de micrófono desactivado.");
            } else {
                match monitor::MicMonitor::start(Some(&self.config.selected_mic)) {
                    Ok(m) => {
                        self.mic_monitor = Some(m);
                        self.set_status(format!("Escuchando: {}", self.config.selected_mic));
                    }
                    Err(e) => self.set_status(e),
                }
            }
        } else if mic_changed && self.mic_monitor.is_some() {
            self.mic_monitor = None;
            if let Ok(m) = monitor::MicMonitor::start(Some(&self.config.selected_mic)) {
                self.mic_monitor = Some(m);
                self.set_status(format!("Escuchando: {}", self.config.selected_mic));
            }
        }

        ui.add_space(8.0);

        let avail_h = (ui.available_height() - 4.0).max(320.0);
        let card_inner_h = avail_h - 22.0;
        let fader_h = (avail_h - 175.0).clamp(150.0, 340.0);
        let right_w = 228.0;

        ui.horizontal_top(|ui| {
            let eq_card_w = (ui.available_width() - right_w - 72.0).max(320.0);
            surface_card().show(ui, |ui| {
                ui.set_width(eq_card_w);
                ui.set_max_width(eq_card_w);
                ui.set_min_height(card_inner_h);
                ui.horizontal_top(|ui| {
                    let sliders_w = (eq_card_w - 90.0).max(200.0);
                    draw_peace_eq_bank(ui, "mic", &mut self.config.mic.bands, fader_h, sliders_w);
                });
            });

            surface_card().show(ui, |ui| {
                ui.set_width(right_w);
                ui.set_min_height(card_inner_h);
                ui.vertical(|ui| {
                        let full_w = right_w - 6.0;
                        let half_w = (full_w - 8.0) * 0.5;
                        let third_w = (full_w - 16.0) / 3.0;

                        ui.horizontal(|ui| {
                            if ui.add_sized([third_w, 24.0], egui::Button::new("Flat")).clicked() {
                                for b in &mut self.config.mic.bands {
                                    b.gain_db = 0.0;
                                }
                            }
                            if ui.add_sized([third_w, 24.0], egui::Button::new("+")).clicked()
                                && self.config.mic.bands.len() < MAX_MIC_EQ_BANDS
                            {
                                self.config.mic.bands.push(EqBand {
                                    enabled: true,
                                    ..Default::default()
                                });
                            }
                            if ui.add_sized([third_w, 24.0], egui::Button::new("-")).clicked()
                                && self.config.mic.bands.len() > 1
                            {
                                self.config.mic.bands.pop();
                            }
                        });

                        ui.add_space(4.0);
                        recessed_box().show(ui, |ui| {
                            ui.set_width(full_w - 8.0);
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.config.mic.vad_gate_enabled, "AI VAD");
                                ui.add(
                                    egui::Slider::new(
                                        &mut self.config.mic.vad_threshold,
                                        0.05..=0.95,
                                    )
                                    .show_value(true),
                                )
                                .on_hover_text("Umbral neuronal de voz humana (bloquea clics/teclado y cierra entre palabras)");
                            });
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.strong("Noise Gate (dB)");
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.checkbox(&mut self.config.mic.gate_enabled, "");
                                    },
                                );
                            });
                            ui.add(
                                egui::Slider::new(
                                    &mut self.config.mic.gate_threshold_db,
                                    -70.0..=-10.0,
                                )
                                .text("Umbral")
                                .suffix(" dB"),
                            );
                            ui.add(
                                egui::Slider::new(&mut self.config.mic.gate_attack_ms, 1.0..=50.0)
                                    .text("Attack")
                                    .suffix(" ms"),
                            );
                            ui.add(
                                egui::Slider::new(
                                    &mut self.config.mic.gate_release_ms,
                                    20.0..=500.0,
                                )
                                .text("Release")
                                .suffix(" ms"),
                            );
                        });

                        ui.add_space(4.0);
                        recessed_box().show(ui, |ui| {
                            ui.set_width(full_w - 8.0);
                            ui.horizontal(|ui| {
                                ui.strong("Compresor");
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.checkbox(&mut self.config.mic.compressor_enabled, "");
                                    },
                                );
                            });
                            ui.add(
                                egui::Slider::new(
                                    &mut self.config.mic.comp_threshold_db,
                                    -40.0..=0.0,
                                )
                                .text("Umbral")
                                .suffix(" dB"),
                            );
                            ui.add(
                                egui::Slider::new(&mut self.config.mic.comp_ratio, 1.0..=10.0)
                                    .text("Ratio"),
                            );
                            ui.add(
                                egui::Slider::new(&mut self.config.mic.comp_makeup_db, 0.0..=15.0)
                                    .text("Gain")
                                    .suffix(" dB"),
                            );
                            ui.checkbox(
                                &mut self.config.mic.limiter_enabled,
                                "Limitador (-0.3 dBFS)",
                            );
                        });

                        ui.add_space(4.0);
                        ui.strong("Presets Mic");

                        let prev_mic_p = self.selected_mic_preset.clone();
                        recessed_box().show(ui, |ui| {
                            ui.set_width(full_w - 8.0);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            egui::ScrollArea::vertical()
                                .id_salt("mic_presets_list_scroll")
                                .max_height(72.0)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    if self.mic_presets.is_empty() {
                                        ui.label(
                                            egui::RichText::new("Sin presets guardados")
                                                .small()
                                                .color(TEXT_MUTED),
                                        );
                                    } else {
                                        for name in &self.mic_presets {
                                            let is_sel = self.selected_mic_preset == *name;
                                            let fill = if is_sel {
                                                ACCENT_PRIMARY
                                            } else {
                                                egui::Color32::TRANSPARENT
                                            };
                                            let text = if is_sel {
                                                egui::RichText::new(name)
                                                    .small()
                                                    .strong()
                                                    .color(egui::Color32::WHITE)
                                            } else {
                                                egui::RichText::new(name)
                                                    .small()
                                                    .color(TEXT_PRIMARY)
                                            };
                                            let btn = egui::Button::new(text)
                                                .fill(fill)
                                                .stroke(egui::Stroke::NONE)
                                                .rounding(4.0)
                                                .min_size(egui::vec2(full_w - 18.0, 18.0));
                                            if ui
                                                .add(btn)
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                self.selected_mic_preset = name.clone();
                                                self.confirm_delete_mic = None;
                                            }
                                        }
                                    }
                                });
                        });
                        if self.selected_mic_preset != prev_mic_p
                            && !self.selected_mic_preset.is_empty()
                        {
                            match AppConfig::load_mic_preset(&self.selected_mic_preset) {
                                Ok(m) => {
                                    self.config.mic = m;
                                    self.config.active_mic_preset =
                                        self.selected_mic_preset.clone();
                                    self.mic_preset_name_input = self.selected_mic_preset.clone();
                                    self.set_status(format!(
                                        "Preset mic cargado: {}",
                                        self.selected_mic_preset
                                    ));
                                }
                                Err(e) => {
                                    self.set_status(format!("Error cargando preset mic: {e}"))
                                }
                            }
                        }

                        ui.add_sized(
                            [full_w, 22.0],
                            egui::TextEdit::singleline(&mut self.mic_preset_name_input)
                                .hint_text("Nombre del preset..."),
                        );
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("Guardar")
                                            .strong()
                                            .color(egui::Color32::WHITE),
                                    )
                                    .fill(ACCENT_PRIMARY)
                                    .min_size(egui::vec2(half_w, 22.0)),
                                )
                                .clicked()
                            {
                                let name = self.mic_preset_name_input.trim().to_string();
                                match AppConfig::save_mic_preset(&name, &self.config.mic) {
                                    Ok(()) => {
                                        self.mic_presets = AppConfig::list_mic_presets();
                                        self.selected_mic_preset = name.clone();
                                        self.config.active_mic_preset = name.clone();
                                        self.set_status(format!("Preset mic guardado: {name}"));
                                    }
                                    Err(e) => self.set_status(format!("Error: {e}")),
                                }
                            }

                            let confirming = self.confirm_delete_mic.is_some();
                            let del_btn = if confirming {
                                egui::Button::new(
                                    egui::RichText::new("¿Seguro?")
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(DANGER)
                                .min_size(egui::vec2(half_w, 22.0))
                            } else {
                                egui::Button::new("Borrar").min_size(egui::vec2(half_w, 22.0))
                            };
                            if ui.add(del_btn).clicked() && !self.selected_mic_preset.is_empty() {
                                if confirming {
                                    if AppConfig::delete_mic_preset(&self.selected_mic_preset)
                                        .is_ok()
                                    {
                                        self.set_status(format!(
                                            "Preset mic borrado: {}",
                                            self.selected_mic_preset
                                        ));
                                        self.selected_mic_preset.clear();
                                        self.mic_presets = AppConfig::list_mic_presets();
                                    }
                                    self.confirm_delete_mic = None;
                                } else {
                                    self.confirm_delete_mic = Some(Instant::now());
                                }
                            }
                        });

                        ui.horizontal(|ui| {
                            if ui.add_sized([half_w, 22.0], egui::Button::new("Importar")).clicked()
                            {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter(
                                        "Mic Preset JSON / AutoEQ / Peace",
                                        &["json", "txt", "peace"],
                                    )
                                    .pick_file()
                                {
                                    if let Ok(content) = std::fs::read_to_string(&path) {
                                        if path.extension().and_then(|s| s.to_str()) == Some("json")
                                        {
                                            if let Ok(m) = serde_json::from_str(&content) {
                                                self.config.mic = m;
                                                if let Some(stem) =
                                                    path.file_stem().and_then(|s| s.to_str())
                                                {
                                                    self.mic_preset_name_input = stem.to_string();
                                                }
                                                self.set_status(format!(
                                                    "Preset mic importado: {}",
                                                    path.display()
                                                ));
                                            }
                                        } else {
                                            let parsed = parse_autoeq_txt(&content);
                                            if !parsed.bands.is_empty() {
                                                self.config.mic.bands = parsed.bands;
                                                self.set_status(format!(
                                                    "EQ mic importado: {}",
                                                    path.display()
                                                ));
                                            }
                                        }
                                    }
                                }
                            }
                            if ui.add_sized([half_w, 22.0], egui::Button::new("Exportar")).clicked()
                            {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("Mic Preset (.json)", &["json"])
                                    .set_file_name("mic_preset.json")
                                    .save_file()
                                {
                                    if let Ok(json) = serde_json::to_string_pretty(&self.config.mic)
                                    {
                                        match std::fs::write(&path, json) {
                                            Ok(()) => self.set_status(format!(
                                                "Exportado: {}",
                                                path.display()
                                            )),
                                            Err(e) => {
                                                self.set_status(format!("Error exportando: {e}"))
                                            }
                                        }
                                    }
                                }
                            }
                        });

                        ui.add_space(4.0);
                        let mic_graph_lbl = if self.show_mic_graph {
                            "Ocultar Gráfica EQ"
                        } else {
                            "Mostrar Gráfica EQ (Ctrl+G)"
                        };
                        if ui
                            .add_sized([full_w, 24.0], egui::Button::new(mic_graph_lbl))
                            .clicked()
                        {
                            self.show_mic_graph = !self.show_mic_graph;
                        }
                });
            });
        });

        if self.show_mic_graph {
            let mut open = self.show_mic_graph;
            egui::Window::new("Gráfica de Respuesta EQ (Micrófono)")
                .open(&mut open)
                .default_size([680.0, 270.0])
                .resizable(true)
                .show(ui.ctx(), |ui| {
                    self.draw_eq_curve_for(ui, &self.config.mic.bands, 0.0);
                });
            self.show_mic_graph = open;
        }
    }

    fn ui_devices(&mut self, ui: &mut egui::Ui) {
        // Admin warning banner if running un-elevated
        if !self.is_admin {
            egui::Frame::none()
                .fill(egui::Color32::from_rgba_premultiplied(64, 42, 10, 210))
                .stroke(egui::Stroke::new(1.0_f32, AMBER))
                .rounding(RADIUS_CARD)
                .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(
                                "Registrar la DLL COM o instalar el APO en dispositivos requiere permisos de Administrador.",
                            )
                            .color(AMBER),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("Reiniciar como Administrador")
                                            .strong()
                                            .color(egui::Color32::BLACK),
                                    )
                                    .fill(AMBER),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                match installer::relaunch_as_admin() {
                                    Ok(()) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                                    Err(e) => self.set_status(e),
                                }
                            }
                        });
                    });
                });
            ui.add_space(8.0);
        }

        // COM DLL Registration card
        surface_card().show(ui, |ui| {
            ui.horizontal(|ui| {
                let (com_col, com_txt) = if self.com_registered {
                    (EMERALD, "COM DLL: REGISTRADA")
                } else {
                    (AMBER, "COM DLL: NO REGISTRADA")
                };
                egui::Frame::none()
                    .fill(RECESSED_FILL)
                    .stroke(egui::Stroke::new(1.0_f32, com_col))
                    .rounding(999.0)
                    .inner_margin(egui::Margin::symmetric(10.0, 3.0))
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(com_txt).small().strong().color(com_col));
                    });

                ui.add_space(6.0);
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new("Registrar / Actualizar DLL COM")
                                .strong()
                                .color(egui::Color32::WHITE),
                        )
                        .fill(ACCENT_PRIMARY),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    let dll = std::env::current_exe()
                        .ok()
                        .and_then(|p| p.parent().map(|d| d.join("new_apo.dll")))
                        .unwrap_or_else(|| "new_apo.dll".into());
                    match installer::register_com_dll(&dll) {
                        Ok(()) => {
                            let _ = installer::restart_audio_service();
                            self.com_registered = installer::is_com_registered();
                            self.set_status(format!(
                                "DLL registrada y servicio de audio reiniciado ({})",
                                dll.display()
                            ));
                        }
                        Err(e) => self.set_status(e),
                    }
                }
                if ui.button("Desregistrar DLL").clicked() {
                    match installer::unregister_com_dll() {
                        Ok(()) => {
                            self.com_registered = installer::is_com_registered();
                            self.set_status("DLL desregistrada.");
                        }
                        Err(e) => self.set_status(e),
                    }
                }
                if ui.button("Refrescar dispositivos").clicked() {
                    self.devices = installer::list_active_devices().unwrap_or_default();
                    self.com_registered = installer::is_com_registered();
                }
            });
        });

        ui.add_space(10.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            let devices = self.devices.clone();
            let outputs: Vec<&AudioDevice> = devices.iter().filter(|d| !d.is_capture).collect();
            let inputs: Vec<&AudioDevice> = devices.iter().filter(|d| d.is_capture).collect();

            for (section_title, list, badge, badge_color) in [
                (
                    "Auriculares / Altavoces (Salida)",
                    outputs,
                    "SALIDA",
                    ACCENT_PRIMARY,
                ),
                ("Micrófonos (Entrada)", inputs, "MIC", EMERALD),
            ] {
                ui.label(egui::RichText::new(section_title).strong().color(TEXT_MUTED));
                ui.add_space(4.0);
                for dev in list {
                    let border_col = if dev.apo_installed {
                        EMERALD
                    } else {
                        BORDER_SUBTLE
                    };
                    egui::Frame::none()
                        .fill(CARD_FILL)
                        .stroke(egui::Stroke::new(1.2_f32, border_col))
                        .rounding(RADIUS_CARD)
                        .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                egui::Frame::none()
                                    .fill(badge_color)
                                    .rounding(999.0)
                                    .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                                    .show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(badge)
                                                .small()
                                                .strong()
                                                .color(egui::Color32::WHITE),
                                        );
                                    });
                                if dev.apo_installed {
                                    egui::Frame::none()
                                        .fill(EMERALD)
                                        .rounding(999.0)
                                        .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                                        .show(ui, |ui| {
                                            ui.label(
                                                egui::RichText::new("INSTALADO")
                                                    .small()
                                                    .strong()
                                                    .color(egui::Color32::WHITE),
                                            );
                                        });
                                }
                                ui.add_space(6.0);
                                ui.label(egui::RichText::new(&dev.name).strong());
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if dev.apo_installed {
                                            if ui
                                                .button("Desconectar")
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                match installer::detach_from_device(dev) {
                                                    Ok(()) => {
                                                        let _ = installer::restart_audio_service();
                                                        self.devices =
                                                            installer::list_active_devices()
                                                                .unwrap_or_default();
                                                        self.set_status(format!(
                                                            "Desconectado de {} y audio reiniciado.",
                                                            dev.name
                                                        ));
                                                    }
                                                    Err(e) => self.set_status(e),
                                                }
                                            }
                                        } else if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("Instalar APO")
                                                        .strong()
                                                        .color(egui::Color32::WHITE),
                                                )
                                                .fill(ACCENT_PRIMARY),
                                            )
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            match installer::attach_to_device(dev) {
                                                Ok(()) => {
                                                    let msg =
                                                        match installer::restart_audio_service() {
                                                            Ok(()) => format!(
                                                                "APO instalado en {} y audio reiniciado.",
                                                                dev.name
                                                            ),
                                                            Err(e) => {
                                                                format!("APO instalado, pero: {e}")
                                                            }
                                                        };
                                                    self.devices = installer::list_active_devices()
                                                        .unwrap_or_default();
                                                    self.set_status(msg);
                                                }
                                                Err(e) => self.set_status(e),
                                            }
                                        }
                                    },
                                );
                            });
                        });
                    ui.add_space(6.0);
                }
                ui.add_space(10.0);
            }
        });
    }
}
