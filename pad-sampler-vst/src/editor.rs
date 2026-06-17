use nih_plug::prelude::*;
use nih_plug_egui::create_egui_editor;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU16, Ordering};
use nih_plug_egui::egui::{self, Color32, Frame, Stroke, Pos2, Vec2, Rect};
use crate::{PadSamplerParams, FftSize};
pub struct SamplerEditorState {
    pub selected_file_path: Option<String>,
    pub background_texture: Option<egui::TextureHandle>,
    pub knob_texture: Option<egui::TextureHandle>,
    pub octave: i32,
    pub keys_pressed: std::collections::HashSet<u8>,
    pub view_start: f32,
    pub view_end: f32,
    pub vertical_scale: f32,
}

fn note_to_name(note: i32) -> String {
    let note = note.clamp(0, 127);
    let names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let pitch = (note % 12) as usize;
    let octave = note / 12 - 1;
    format!("{}{}", names[pitch], octave)
}

fn format_value(value: f32, suffix: &str, decimal_places: usize) -> String {
    format!("{:.*}{}", decimal_places, value, suffix)
}

fn format_int_value(value: i32, suffix: &str) -> String {
    format!("{}{}", value, suffix)
}

fn draw_rotated_image(
    painter: &egui::Painter,
    center: egui::Pos2,
    size: egui::Vec2,
    angle: f32,
    texture_id: egui::TextureId,
) {
    let cos_a = angle.cos();
    let sin_a = angle.sin();

    let rotate_scale = |x: f32, y: f32| {
        let rx = x * size.x;
        let ry = y * size.y;
        egui::Pos2::new(
            center.x + rx * cos_a - ry * sin_a,
            center.y + rx * sin_a + ry * cos_a,
        )
    };

    let tl_pos = rotate_scale(-0.5, -0.5);
    let tr_pos = rotate_scale(0.5, -0.5);
    let br_pos = rotate_scale(0.5, 0.5);
    let bl_pos = rotate_scale(-0.5, 0.5);

    let vertices = vec![
        egui::epaint::Vertex {
            pos: tl_pos,
            uv: egui::Pos2::new(0.0, 0.0),
            color: Color32::WHITE,
        },
        egui::epaint::Vertex {
            pos: tr_pos,
            uv: egui::Pos2::new(1.0, 0.0),
            color: Color32::WHITE,
        },
        egui::epaint::Vertex {
            pos: br_pos,
            uv: egui::Pos2::new(1.0, 1.0),
            color: Color32::WHITE,
        },
        egui::epaint::Vertex {
            pos: bl_pos,
            uv: egui::Pos2::new(0.0, 1.0),
            color: Color32::WHITE,
        },
    ];

    let indices = vec![
        0, 1, 2,
        0, 2, 3,
    ];

    let mut mesh = egui::Mesh::with_texture(texture_id);
    mesh.vertices = vertices;
    mesh.indices = indices;
    painter.add(egui::Shape::mesh(mesh));
}

fn draw_knob_gui(
    ui: &mut egui::Ui,
    knob_texture: Option<&egui::TextureHandle>,
    label: &str,
    normalized_value: f32,
    value_text: String,
    color: egui::Color32,
) -> (egui::Response, f32) {
    ui.allocate_ui_with_layout(
        Vec2::new(80.0, 90.0),
        egui::Layout::top_down(egui::Align::Center),
        |ui| {
            ui.set_min_width(80.0);
            ui.set_max_width(80.0);

            // 1. Label
            ui.add(egui::Label::new(
                egui::RichText::new(label)
                    .size(13.0)
                    .color(Color32::from_rgb(170, 170, 175))
                    .strong()
            ));
            
            ui.add_space(2.0);
            
            // 2. Knob graphic
            let knob_size = 50.0;
            let (rect, response) = ui.allocate_exact_size(
                Vec2::new(knob_size, knob_size),
                egui::Sense::click_and_drag()
            );
            
            // Handle drag delta to calculate new normalized value
            let mut new_normalized = normalized_value;
            if response.dragged() {
                let delta_y = response.drag_delta().y;
                let speed = 1.0 / 150.0;
                let modifier_speed = if ui.input(|i| i.modifiers.shift) { 0.1 } else { 1.0 };
                new_normalized = (normalized_value - delta_y * speed * modifier_speed).clamp(0.0, 1.0);
            }
            
            let painter = ui.painter();
            let center = rect.center();
            
            // Draw knob shadow (non-rotating, slightly shifted down, with soft multi-layered blur)
            let shadow_center = center + Vec2::new(0.0, 3.0);
            let base_r = knob_size / 2.0;
            painter.circle_filled(shadow_center, base_r + 4.0, Color32::from_black_alpha(10));
            painter.circle_filled(shadow_center, base_r + 2.0, Color32::from_black_alpha(24));
            painter.circle_filled(shadow_center, base_r, Color32::from_black_alpha(50));
            painter.circle_filled(shadow_center, base_r - 2.0, Color32::from_black_alpha(90));
            painter.circle_filled(shadow_center, base_r - 4.0, Color32::from_black_alpha(135));
            
            if let Some(tex) = knob_texture {
                // Render custom WebP knob sprite texture rotated by normalized value
                let angle = (-135.0 + new_normalized * 270.0).to_radians();
                draw_rotated_image(&painter, center, Vec2::new(knob_size, knob_size), angle, tex.id());
            } else {
                // Fallback vector drawing if texture is missing
                let radius = knob_size / 2.0 - 2.0;
                let min_angle = 135.0f32.to_radians();
                let max_angle = 405.0f32.to_radians();
                let active_angle = min_angle + new_normalized * (max_angle - min_angle);
                
                let num_segments = 32;
                let track_radius = radius - 1.0;
                
                let mut bg_points = Vec::new();
                for i in 0..=num_segments {
                    let t = i as f32 / num_segments as f32;
                    let a = active_angle + t * (max_angle - active_angle);
                    bg_points.push(center + Vec2::new(a.cos(), a.sin()) * track_radius);
                }
                for pair in bg_points.windows(2) {
                    painter.line_segment([pair[0], pair[1]], Stroke::new(1.5, Color32::from_rgb(50, 50, 55)));
                }
                
                if new_normalized > 0.0 {
                    let mut active_points = Vec::new();
                    for i in 0..=num_segments {
                        let t = i as f32 / num_segments as f32;
                        let a = min_angle + t * (active_angle - min_angle);
                        active_points.push(center + Vec2::new(a.cos(), a.sin()) * track_radius);
                    }
                    for pair in active_points.windows(2) {
                        painter.line_segment([pair[0], pair[1]], Stroke::new(2.0, color));
                    }
                }
                
                let body_color = if response.hovered() {
                    Color32::from_rgb(32, 32, 36)
                } else {
                    Color32::from_rgb(24, 24, 28)
                };
                painter.circle_filled(center, radius - 3.0, body_color);
                painter.circle_stroke(center, radius - 3.0, Stroke::new(1.0, Color32::from_rgb(60, 60, 68)));
                
                let needle_length = radius - 6.0;
                let needle_end = center + Vec2::new(active_angle.cos(), active_angle.sin()) * needle_length;
                painter.line_segment([center, needle_end], Stroke::new(2.0, Color32::from_rgb(230, 230, 235)));
            }
            
            ui.add_space(2.0);
            
            // 3. Value text
            ui.add(egui::Label::new(
                egui::RichText::new(value_text)
                    .size(12.0)
                    .color(Color32::from_rgb(220, 220, 225))
                    .monospace()
            ));
            
            (response, new_normalized)
        }
    ).inner
}

fn add_knob_float(
    ui: &mut egui::Ui,
    knob_texture: Option<&egui::TextureHandle>,
    setter: &ParamSetter,
    label: &str,
    param: &FloatParam,
    range: std::ops::RangeInclusive<f32>,
    default_value: f32,
    color: egui::Color32,
    suffix: &str,
    decimal_places: usize,
) {
    let min = *range.start();
    let max = *range.end();
    let value = param.value();
    
    let normalized = ((value - min) / (max - min)).clamp(0.0, 1.0);
    
    let (response, new_normalized) = draw_knob_gui(
        ui,
        knob_texture,
        label,
        normalized,
        format_value(value, suffix, decimal_places),
        color,
    );
    
    if response.double_clicked() {
        setter.begin_set_parameter(param);
        setter.set_parameter(param, default_value);
        setter.end_set_parameter(param);
    } else {
        if response.drag_started() {
            setter.begin_set_parameter(param);
        }
        if response.dragged() && response.drag_delta().y != 0.0 {
            let new_val = min + new_normalized * (max - min);
            let new_val = new_val.clamp(min, max);
            setter.set_parameter(param, new_val);
        }
        if response.drag_stopped() {
            setter.end_set_parameter(param);
        }
    }
}

fn add_knob_float_param(
    ui: &mut egui::Ui,
    knob_texture: Option<&egui::TextureHandle>,
    setter: &ParamSetter,
    label: &str,
    param: &FloatParam,
    default_value: f32,
    color: egui::Color32,
    suffix: &str,
) {
    let value = param.value();
    let normalized = param.preview_normalized(value);
    
    let value_text = if value >= 1000.0 {
        format!("{:.1}k{}", value / 1000.0, suffix)
    } else {
        format!("{:.0}{}", value, suffix)
    };
    
    let (response, new_normalized) = draw_knob_gui(
        ui,
        knob_texture,
        label,
        normalized,
        value_text,
        color,
    );
    
    if response.double_clicked() {
        setter.begin_set_parameter(param);
        setter.set_parameter(param, default_value);
        setter.end_set_parameter(param);
    } else {
        if response.drag_started() {
            setter.begin_set_parameter(param);
        }
        if response.dragged() && response.drag_delta().y != 0.0 {
            let new_plain = param.preview_plain(new_normalized);
            setter.set_parameter(param, new_plain);
        }
        if response.drag_stopped() {
            setter.end_set_parameter(param);
        }
    }
}

fn add_knob_int(
    ui: &mut egui::Ui,
    knob_texture: Option<&egui::TextureHandle>,
    setter: &ParamSetter,
    label: &str,
    param: &IntParam,
    range: std::ops::RangeInclusive<i32>,
    default_value: i32,
    color: egui::Color32,
    suffix: &str,
) {
    let min = *range.start() as f32;
    let max = *range.end() as f32;
    let value = param.value() as f32;
    
    let normalized_from_param = ((value - min) / (max - min)).clamp(0.0, 1.0);
    
    let id = ui.make_persistent_id(label);
    let normalized = ui.memory(|mem| mem.data.get_temp::<f32>(id))
        .unwrap_or(normalized_from_param);
        
    let (response, new_normalized) = draw_knob_gui(
        ui,
        knob_texture,
        label,
        normalized,
        format_int_value(param.value(), suffix),
        color,
    );
    
    if response.double_clicked() {
        setter.begin_set_parameter(param);
        setter.set_parameter(param, default_value);
        setter.end_set_parameter(param);
        let default_norm = ((default_value as f32 - min) / (max - min)).clamp(0.0, 1.0);
        ui.memory_mut(|mem| mem.data.insert_temp(id, default_norm));
    } else {
        if response.drag_started() {
            setter.begin_set_parameter(param);
        }
        if response.dragged() {
            ui.memory_mut(|mem| mem.data.insert_temp(id, new_normalized));
            if response.drag_delta().y != 0.0 {
                let new_val = (min + new_normalized * (max - min)).round() as i32;
                let new_val = new_val.clamp(*range.start(), *range.end());
                setter.set_parameter(param, new_val);
            }
        }
        if response.drag_stopped() {
            setter.end_set_parameter(param);
        }
    }
    
    if !response.dragged() && !response.double_clicked() {
        ui.memory_mut(|mem| mem.data.insert_temp(id, normalized_from_param));
    }
}

fn add_knob_fft_size(
    ui: &mut egui::Ui,
    knob_texture: Option<&egui::TextureHandle>,
    setter: &ParamSetter,
    label: &str,
    param: &EnumParam<FftSize>,
    color: egui::Color32,
) {
    let variants = [
        FftSize::Fft512,
        FftSize::Fft1024,
        FftSize::Fft2048,
        FftSize::Fft4096,
        FftSize::Fft8192,
        FftSize::Fft16384,
    ];
    let current_val = param.value();
    let current_idx = variants.iter().position(|&v| v == current_val).unwrap_or(4) as f32;
    
    let max = (variants.len() - 1) as f32;
    let normalized_from_param = current_idx / max;
    
    let id = ui.make_persistent_id(label);
    let normalized = ui.memory(|mem| mem.data.get_temp::<f32>(id))
        .unwrap_or(normalized_from_param);
    
    let (response, new_normalized) = draw_knob_gui(
        ui,
        knob_texture,
        label,
        normalized,
        format!("{}", current_val.to_size()),
        color,
    );
    
    if response.double_clicked() {
        setter.begin_set_parameter(param);
        setter.set_parameter(param, FftSize::Fft8192);
        setter.end_set_parameter(param);
        ui.memory_mut(|mem| mem.data.insert_temp(id, 4.0 / max));
    } else {
        if response.drag_started() {
            setter.begin_set_parameter(param);
        }
        if response.dragged() {
            ui.memory_mut(|mem| mem.data.insert_temp(id, new_normalized));
            if response.drag_delta().y != 0.0 {
                let idx = (new_normalized * max).round() as usize;
                let idx = idx.clamp(0, variants.len() - 1);
                setter.set_parameter(param, variants[idx]);
            }
        }
        if response.drag_stopped() {
            setter.end_set_parameter(param);
        }
    }
    
    if !response.dragged() && !response.double_clicked() {
        ui.memory_mut(|mem| mem.data.insert_temp(id, normalized_from_param));
    }
}

pub fn create_editor(
    params: Arc<PadSamplerParams>,
    pad_buffer: Arc<Mutex<Option<Arc<Vec<f32>>>>>,
    pad_sample_rate: Arc<AtomicU32>,
    pad_channels: Arc<AtomicU16>,
    is_generating: Arc<AtomicBool>,
    status_message: Arc<Mutex<String>>,
    active_voice_count: Arc<AtomicU32>,
    gui_note_queue: Arc<Mutex<Vec<crate::GuiNoteEvent>>>,
    playhead_ratios: Arc<Mutex<Vec<(u8, f32)>>>,
    crop_start_percent: Arc<AtomicU32>,
    crop_end_percent: Arc<AtomicU32>,
    detected_bpm: Arc<AtomicU32>,
    host_bpm: Arc<AtomicU32>,
    grid_offset: Arc<AtomicU32>,
    trigger_generation: impl Fn(String, bool) + Send + Sync + 'static,
) -> Option<Box<dyn Editor>> {
    crate::trace_log("create_editor() - start");
    let trigger_generation = Arc::new(trigger_generation);
    let shared_file_path = Arc::new(Mutex::new(None::<String>));
    let res = create_egui_editor(
        params.editor_state.clone(),
        SamplerEditorState {
            selected_file_path: None,
            background_texture: None,
            knob_texture: None,
            octave: 4,
            keys_pressed: std::collections::HashSet::new(),
            view_start: 0.0,
            view_end: 1.0,
            vertical_scale: 1.0,
        },
        // on_open: closure arguments are (egui_ctx, state)
        {
            let params = params.clone();
            let shared_file_path = shared_file_path.clone();
            move |egui_ctx, state| {
                crate::trace_log("create_editor::on_open() - start");
                
                egui_extras::install_image_loaders(egui_ctx);
                let svg_bytes = include_bytes!("../../pad-sampler-app/src/assets/IPD_logo2.svg");
                let svg_str = String::from_utf8_lossy(svg_bytes);
                
                let base_svg_str = svg_str
                    .replace("rgb(1,1,1)", "rgb(49,45,40)")
                    .replace("rgb(1,2,1)", "rgb(49,45,40)")
                    .replace("rgb(0,0,0)", "rgb(49,45,40)");
                egui_ctx.include_bytes(
                    "bytes://IPD_logo_base.svg",
                    base_svg_str.into_bytes(),
                );

                let hover_svg_str = svg_str
                    .replace("rgb(1,1,1)", "rgb(57,52,46)")
                    .replace("rgb(1,2,1)", "rgb(57,52,46)")
                    .replace("rgb(0,0,0)", "rgb(57,52,46)");
                egui_ctx.include_bytes(
                    "bytes://IPD_logo_hover.svg",
                    hover_svg_str.into_bytes(),
                );

                let white_svg_str = svg_str
                    .replace("rgb(1,1,1)", "rgb(255,255,255)")
                    .replace("rgb(1,2,1)", "rgb(255,255,255)")
                    .replace("rgb(0,0,0)", "rgb(255,255,255)");
                egui_ctx.include_bytes(
                    "bytes://IPD_logo_white.svg",
                    white_svg_str.into_bytes(),
                );
                
                // 1. Sync path
                let path = params.persisted_state.lock().unwrap().file_path.clone();
                state.selected_file_path = path.clone();
                if let Ok(mut guard) = shared_file_path.lock() {
                    *guard = path;
                }
                
                // 2. Load background image texture
                let bg_bytes = include_bytes!("../../pad-sampler-app/src/assets/skin-body.webp");
                match image::load_from_memory_with_format(bg_bytes, image::ImageFormat::WebP) {
                    Ok(img) => {
                        let rgba = img.to_rgba8();
                        let size = [rgba.width() as usize, rgba.height() as usize];
                        let pixels = rgba.into_raw();
                        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
                        state.background_texture = Some(egui_ctx.load_texture(
                            "skin-body",
                            color_image,
                            egui::TextureOptions::default(),
                        ));
                    }
                    Err(e) => {
                        crate::trace_log(&format!("Failed to load skin-body.webp: {}", e));
                    }
                }
                
                // 3. Load knob sprite texture
                let knob_bytes = include_bytes!("../../pad-sampler-app/src/assets/knob-sprite.webp");
                match image::load_from_memory_with_format(knob_bytes, image::ImageFormat::WebP) {
                    Ok(img) => {
                        let rgba = img.to_rgba8();
                        let size = [rgba.width() as usize, rgba.height() as usize];
                        let pixels = rgba.into_raw();
                        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
                        state.knob_texture = Some(egui_ctx.load_texture(
                            "knob-sprite",
                            color_image,
                            egui::TextureOptions::default(),
                        ));
                    }
                    Err(e) => {
                        crate::trace_log(&format!("Failed to load knob-sprite.webp: {}", e));
                    }
                }
                
                // 4. Register custom fonts
                let mut fonts = egui::FontDefinitions::default();
                
                fonts.font_data.insert(
                    "Tiny5".to_owned(),
                    std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
                        "../../pad-sampler-app/src/fonts/Tiny5-Regular.ttf"
                    ))),
                );
                
                fonts.font_data.insert(
                    "Zelda".to_owned(),
                    std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
                        "../../pad-sampler-app/src/fonts/zelda.ttf"
                    ))),
                );
                
                fonts.families
                    .get_mut(&egui::FontFamily::Proportional)
                    .unwrap()
                    .insert(0, "Tiny5".to_owned());
                
                fonts.families
                    .get_mut(&egui::FontFamily::Monospace)
                    .unwrap()
                    .insert(0, "Tiny5".to_owned());
                
                fonts.families.insert(
                    egui::FontFamily::Name("Zelda".into()),
                    vec!["Zelda".to_owned()],
                );
                
                egui_ctx.set_fonts(fonts);
                
                crate::trace_log("create_editor::on_open() - end");
            }
        },
        // draw
        {
            let trigger_generation = trigger_generation.clone();
            let shared_file_path = shared_file_path.clone();
            let active_voice_count = active_voice_count.clone();
            let is_generating = is_generating.clone();
            let gui_note_queue = gui_note_queue.clone();
            let crop_start_percent = crop_start_percent.clone();
            let crop_end_percent = crop_end_percent.clone();
            let detected_bpm = detected_bpm.clone();
            let host_bpm = host_bpm.clone();
            let grid_offset = grid_offset.clone();
            move |ctx, setter, state| {
                // Detect and fix project load parameter mismatch
                let crop_start = f32::from_bits(crop_start_percent.load(Ordering::Relaxed));
                let crop_end = f32::from_bits(crop_end_percent.load(Ordering::Relaxed));
                if crop_start > 0.0 || crop_end < 1.0 {
                    let start_pct = params.start_percent.value();
                    let end_pct = params.end_percent.value();
                    if (start_pct - crop_start).abs() < 1e-3 && (end_pct - crop_end).abs() < 1e-3 {
                        setter.begin_set_parameter(&params.start_percent);
                        setter.set_parameter(&params.start_percent, 0.0);
                        setter.end_set_parameter(&params.start_percent);

                        setter.begin_set_parameter(&params.end_percent);
                        setter.set_parameter(&params.end_percent, 1.0);
                        setter.end_set_parameter(&params.end_percent);

                        crop_start_percent.store(0.0f32.to_bits(), Ordering::Relaxed);
                        crop_end_percent.store(1.0f32.to_bits(), Ordering::Relaxed);

                        if let Ok(mut persisted) = params.persisted_state.lock() {
                            persisted.crop_start_percent = Some(0.0);
                            persisted.crop_end_percent = Some(1.0);
                        }
                    }
                }

                let offset = Vec2::new(10.0, 10.0);
                let child_ui_new = |ui: &mut egui::Ui, rect: Rect, layout: egui::Layout| -> egui::Ui {
                    let shifted_rect = rect.translate(offset);
                    ui.new_child(egui::UiBuilder::new().max_rect(shifted_rect).layout(layout))
                };

                static DRAW_LOG_COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
                let count = DRAW_LOG_COUNT.fetch_add(1, Ordering::Relaxed);
                if count < 5 {
                    crate::trace_log(&format!("create_editor::draw() - call {}", count));
                }
                
                // Sync background-picked file path back to egui state
                if let Ok(guard) = shared_file_path.try_lock() {
                    if *guard != state.selected_file_path {
                        state.selected_file_path = guard.clone();
                    }
                }

                let mut style = (*ctx.style()).clone();
                style.visuals.dark_mode = true;
                style.visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(30, 30, 30);
                style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(45, 45, 45);
                style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(55, 55, 58);
                style.visuals.widgets.active.bg_fill = Color32::from_rgb(65, 65, 70);
                style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, Color32::from_rgb(200, 200, 200));
                style.visuals.selection.bg_fill = Color32::from_rgb(255, 208, 67); // Gold
                style.visuals.selection.stroke = Stroke::new(1.0, Color32::from_rgb(15, 15, 15)); // Dark text for high contrast on gold background
                ctx.set_style(style);

                egui::CentralPanel::default()
                    .frame(Frame::default().fill(Color32::from_rgb(25, 25, 25)))
                    .show(ctx, |ui| {
                        let has_pad = pad_buffer.lock().unwrap().is_some();

                        // Drop file detection
                        ctx.input(|i| {
                            if let Some(file) = i.raw.dropped_files.first() {
                                if let Some(path) = &file.path {
                                    if let Some(path_str) = path.to_str() {
                                        state.selected_file_path = Some(path_str.to_string());
                                        trigger_generation(path_str.to_string(), false);
                                    }
                                }
                            }
                        });

                        // Draw background skin texture first
                        if let Some(bg_tex) = &state.background_texture {
                            let skin_rect = Rect::from_min_size(Pos2::new(offset.x, offset.y), Vec2::new(955.0, 704.0));
                            ui.painter().image(
                                bg_tex.id(),
                                skin_rect,
                                egui::Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }

                        // 1. HEADER SECTION (Absolute: [49.0, 27.0] to [919.0, 70.0])
                        let header_rect = Rect::from_min_max(Pos2::new(49.0, 27.0), Pos2::new(919.0, 70.0));
                        let mut header_ui = child_ui_new(ui, header_rect, egui::Layout::left_to_right(egui::Align::Center));
                        header_ui.vertical(|ui| {
                            ui.add(egui::Label::new(
                                egui::RichText::new("SPECTRAL PAD SAMPLER")
                                    .font(egui::FontId::new(18.0, egui::FontFamily::Name("Zelda".into())))
                                    .color(Color32::from_rgb(253, 246, 226))
                            ));
                            ui.horizontal(|ui| {
                                ui.add(egui::Label::new(
                                    egui::RichText::new("v3.0 (Grunge Edition)")
                                        .font(egui::FontId::proportional(13.5))
                                        .color(Color32::from_rgb(136, 136, 136))
                                ));
                                
                                ui.add_space(15.0);
                                
                                // Status LED
                                let is_gen = is_generating.load(Ordering::Relaxed);
                                let status = status_message.lock().unwrap().clone();
                                let led_color = if is_gen {
                                    Color32::from_rgb(255, 156, 58)
                                } else if status.starts_with("Error") {
                                    Color32::from_rgb(255, 139, 148)
                                } else if status == "Ready" || status.starts_with("Ready") {
                                    Color32::from_rgb(255, 156, 58)
                                } else {
                                    Color32::from_rgb(71, 58, 56)
                                };
                                
                                let text_color = if is_gen {
                                    Color32::from_rgb(255, 156, 58)
                                } else if status.starts_with("Error") {
                                    Color32::from_rgb(255, 139, 148)
                                } else if status == "Ready" || status.starts_with("Ready") {
                                    Color32::from_rgb(255, 156, 58)
                                } else {
                                    Color32::from_rgb(136, 136, 136)
                                };
                                
                                if is_gen {
                                    ui.add(egui::widgets::Spinner::new().size(10.0));
                                } else {
                                    let (led_rect, _) = ui.allocate_exact_size(Vec2::new(10.0, 10.0), egui::Sense::hover());
                                    ui.painter().circle_filled(led_rect.center(), 4.0, led_color);
                                }
                                
                                ui.add(egui::Label::new(
                                    egui::RichText::new(status)
                                        .size(11.0)
                                        .color(text_color)
                                ));
                            });
                        });

                        // Visual ADSR Graph in Header (Absolute: [380.0, 24.0] to [763.0, 66.0] - shifted and compressed)
                         let header_graph_rect = Rect::from_min_max(Pos2::new(380.0, 24.0), Pos2::new(763.0, 66.0));
                         let mut header_graph_ui = child_ui_new(ui, header_graph_rect, egui::Layout::top_down(egui::Align::Center));
                         let (graph_resp, graph_painter) = header_graph_ui.allocate_painter(Vec2::new(383.0, 42.0), egui::Sense::hover());
                         let r = graph_resp.rect;
 
                         let a = params.attack.value() / 8.0;
                         let d = params.decay.value() / 8.0;
                         let s = params.sustain.value();
                         let rel = params.release.value() / 10.0;
                         
                         let total_weight = a + d + 0.3 + rel;
                         let scale_x = r.width() / total_weight;
                         
                         let start = Pos2::new(r.left(), r.bottom());
                         let peak = Pos2::new(r.left() + a * scale_x, r.top() + 3.0);
                         let sustain_start = Pos2::new(r.left() + (a + d) * scale_x, r.bottom() - (s * (r.height() - 6.0)));
                         let sustain_end = Pos2::new(r.left() + (a + d + 0.3) * scale_x, r.bottom() - (s * (r.height() - 6.0)));
                         let end = Pos2::new(r.left() + total_weight * scale_x, r.bottom());
                         
                         let fill_color = Color32::from_rgba_unmultiplied(211, 122, 107, 20);
                         
                         graph_painter.add(egui::Shape::convex_polygon(
                             vec![start, peak, Pos2::new(peak.x, r.bottom())],
                             fill_color,
                             Stroke::NONE,
                         ));
                         
                         graph_painter.add(egui::Shape::convex_polygon(
                             vec![Pos2::new(peak.x, r.bottom()), peak, sustain_start, Pos2::new(sustain_start.x, r.bottom())],
                             fill_color,
                             Stroke::NONE,
                         ));
                         
                         graph_painter.add(egui::Shape::convex_polygon(
                             vec![Pos2::new(sustain_start.x, r.bottom()), sustain_start, sustain_end, Pos2::new(sustain_end.x, r.bottom())],
                             fill_color,
                             Stroke::NONE,
                         ));
                         
                         graph_painter.add(egui::Shape::convex_polygon(
                             vec![Pos2::new(sustain_end.x, r.bottom()), sustain_end, end],
                             fill_color,
                             Stroke::NONE,
                         ));
                         
                         graph_painter.line_segment([start, peak], Stroke::new(2.0, Color32::from_rgb(211, 122, 107)));
                         graph_painter.line_segment([peak, sustain_start], Stroke::new(1.5, Color32::from_rgb(255, 156, 58)));
                         graph_painter.line_segment([sustain_start, sustain_end], Stroke::new(1.5, Color32::from_rgb(255, 156, 58)));
                         graph_painter.line_segment([sustain_end, end], Stroke::new(2.0, Color32::from_rgb(255, 211, 182)));
                         
                         graph_painter.circle_filled(peak, 2.5, Color32::WHITE);
                         graph_painter.circle_filled(sustain_start, 2.0, Color32::WHITE);
                         graph_painter.circle_filled(sustain_end, 2.0, Color32::WHITE);
 
                         // Developer logo with engraving and shine effects (Absolute: [883.0, 27.0] to [919.0, 55.0] - shifted to right edge)
                         ui.push_id("developer_logo", |ui| {
                             let logo_rect = Rect::from_min_max(Pos2::new(883.0, 27.0), Pos2::new(919.0, 55.0));
                             let logo_id = ui.make_persistent_id("dev_logo_link");
                             let mut logo_ui = child_ui_new(ui, logo_rect, egui::Layout::left_to_right(egui::Align::Center));
                             
                             let (logo_resp, _logo_painter) = logo_ui.allocate_painter(Vec2::new(36.0, 28.0), egui::Sense::click());
                             let is_logo_hovered = logo_resp.hovered();
                             
                             if logo_resp.clicked() {
                                 ui.ctx().open_url(egui::OpenUrl::new_tab("https://github.com/mantukin/spectral-pad-sampler"));
                             }
                             
                             if is_logo_hovered {
                                 ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                             }
                             
                             // Animate the shine progress (1.0 second duration)
                             let progress = if is_logo_hovered {
                                 ui.ctx().animate_value_with_time(logo_id, 1.0, 1.0)
                             } else {
                                 ui.ctx().animate_value_with_time(logo_id, 0.0, 0.0)
                             };
                             
                             if is_logo_hovered && progress < 1.0 {
                                 ui.ctx().request_repaint();
                             }
                             
                             // 1. Draw engraving shadow (black shadow shifted top-left)
                             let shadow_rect = logo_rect.translate(Vec2::new(-1.0, -1.0));
                             let mut shadow_ui = child_ui_new(ui, shadow_rect, egui::Layout::left_to_right(egui::Align::Center));
                             shadow_ui.add(egui::Image::new("bytes://IPD_logo_white.svg")
                                 .fit_to_exact_size(Vec2::new(36.0, 28.0))
                                 .tint(Color32::from_rgba_unmultiplied(0, 0, 0, 242))
                             );
                             
                             // 2. Draw engraving highlight (cream highlight shifted bottom-right)
                             let highlight_rect = logo_rect.translate(Vec2::new(1.0, 1.0));
                             let mut highlight_ui = child_ui_new(ui, highlight_rect, egui::Layout::left_to_right(egui::Align::Center));
                             let highlight_alpha = if is_logo_hovered { 64 } else { 38 };
                             highlight_ui.add(egui::Image::new("bytes://IPD_logo_white.svg")
                                 .fit_to_exact_size(Vec2::new(36.0, 28.0))
                                 .tint(Color32::from_rgba_unmultiplied(255, 230, 200, highlight_alpha))
                             );
                             
                             // 3. Draw base logo using pre-baked sepia colors
                             let base_opacity = if is_logo_hovered { 20 } else { 190 };
                             let base_svg_name = if is_logo_hovered { "bytes://IPD_logo_hover.svg" } else { "bytes://IPD_logo_base.svg" };
                             let mut base_ui = child_ui_new(ui, logo_rect, egui::Layout::left_to_right(egui::Align::Center));
                             base_ui.add(egui::Image::new(base_svg_name)
                                 .fit_to_exact_size(Vec2::new(36.0, 28.0))
                                 .tint(Color32::from_rgba_unmultiplied(255, 255, 255, base_opacity))
                             );
                             
                             // 4. Draw running shine glare (clipped diagonally and feathered)
                             if progress > 0.0 && progress < 1.0 {
                                 let stripe_width = 18.0;
                                 let x_center = logo_rect.left() - stripe_width + progress * (logo_rect.width() + 2.0 * stripe_width);
                                 let shine_alpha = ((progress * std::f32::consts::PI).sin() * 140.0) as u8;

                                 let n_slices = 14;
                                 let slice_h = logo_rect.height() / n_slices as f32;
                                 for i in 0..n_slices {
                                     let y_top = logo_rect.top() + i as f32 * slice_h;
                                     let y_bottom = y_top + slice_h;
                                     let y_mid = y_top + slice_h / 2.0;
                                     
                                     // Diagonal tilt: slope is -0.36
                                     let x_shift = (y_mid - logo_rect.center().y) * -0.36;
                                     let x_center_i = x_center + x_shift;

                                     // Draw narrow center core of shine (high alpha)
                                     {
                                         let w_narrow = 6.0;
                                         let clip_rect = Rect::from_min_max(
                                             Pos2::new(x_center_i - w_narrow / 2.0, y_top),
                                             Pos2::new(x_center_i + w_narrow / 2.0, y_bottom),
                                         );
                                         let shifted_logo_rect = logo_rect.translate(offset);
                                         let shifted_clip_rect = clip_rect.translate(offset);
                                         let intersect = shifted_logo_rect.intersect(shifted_clip_rect);
                                         if !intersect.is_negative() {
                                             let mut shine_ui = ui.new_child(egui::UiBuilder::new()
                                                 .max_rect(shifted_logo_rect)
                                                 .layout(egui::Layout::left_to_right(egui::Align::Center))
                                             );
                                             shine_ui.set_clip_rect(intersect);
                                             let alpha = (shine_alpha as f32 * 0.6) as u8;
                                             shine_ui.add(egui::Image::new("bytes://IPD_logo_white.svg")
                                                 .fit_to_exact_size(Vec2::new(36.0, 28.0))
                                                 .tint(Color32::from_rgba_unmultiplied(255, 255, 255, alpha))
                                             );
                                         }
                                     }

                                     // Draw wider outer halo of shine (low alpha)
                                     {
                                         let w_wide = 18.0;
                                         let clip_rect = Rect::from_min_max(
                                             Pos2::new(x_center_i - w_wide / 2.0, y_top),
                                             Pos2::new(x_center_i + w_wide / 2.0, y_bottom),
                                         );
                                         let shifted_logo_rect = logo_rect.translate(offset);
                                         let shifted_clip_rect = clip_rect.translate(offset);
                                         let intersect = shifted_logo_rect.intersect(shifted_clip_rect);
                                         if !intersect.is_negative() {
                                             let mut shine_ui = ui.new_child(egui::UiBuilder::new()
                                                 .max_rect(shifted_logo_rect)
                                                 .layout(egui::Layout::left_to_right(egui::Align::Center))
                                             );
                                             shine_ui.set_clip_rect(intersect);
                                             let alpha = (shine_alpha as f32 * 0.4) as u8;
                                             shine_ui.add(egui::Image::new("bytes://IPD_logo_white.svg")
                                                 .fit_to_exact_size(Vec2::new(36.0, 28.0))
                                                 .tint(Color32::from_rgba_unmultiplied(255, 255, 255, alpha))
                                             );
                                         }
                                     }
                                 }
                             }
                         });

                        // 2. CONSOLE PANEL (Absolute positioning of dropzone, waveform, and action section)
                        // A. Load Audio Drop-zone
                        let dropzone_rect = Rect::from_min_max(Pos2::new(49.0, 96.0), Pos2::new(265.0, 148.0));
                        let mut dropzone_ui = child_ui_new(ui, dropzone_rect, egui::Layout::top_down(egui::Align::Center));
                        
                        let is_dragover = ctx.input(|i| !i.raw.hovered_files.is_empty());
                        let (rect, response) = dropzone_ui.allocate_exact_size(Vec2::new(216.0, 52.0), egui::Sense::click());
                        let is_zone_hovered = response.hovered();
                        
                        let bg_color = if is_dragover || is_zone_hovered {
                            Color32::from_rgba_unmultiplied(255, 156, 58, 20)
                        } else {
                            Color32::TRANSPARENT
                        };
                        let border_color = if is_dragover || is_zone_hovered {
                            Color32::from_rgb(255, 156, 58)
                        } else {
                            Color32::TRANSPARENT
                        };
                        
                        let painter = dropzone_ui.painter_at(rect);
                        painter.rect(rect, 4.0, bg_color, Stroke::new(1.0, border_color), egui::StrokeKind::Inside);
                        
                        let file_text = if let Some(path) = &state.selected_file_path {
                            std::path::Path::new(path)
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or(path)
                                .to_string()
                        } else {
                            "Click/Drop Source Audio".to_string()
                        };
                        
                        painter.text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            file_text,
                            egui::FontId::monospace(11.0),
                            if state.selected_file_path.is_some() { Color32::WHITE } else { Color32::from_rgb(136, 136, 136) }
                        );
                        
                        if response.clicked() {
                            let trigger_gen = trigger_generation.clone();
                            let shared_file_path = shared_file_path.clone();
                            std::thread::spawn(move || {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("Audio Files", &["wav", "mp3", "flac", "ogg", "m4a"])
                                    .pick_file() 
                                {
                                    if let Some(path_str) = path.to_str() {
                                        if let Ok(mut guard) = shared_file_path.lock() {
                                            *guard = Some(path_str.to_string());
                                        }
                                        trigger_gen(path_str.to_string(), false);
                                    }
                                }
                            });
                        }

                        // B. Waveform Visualizer
                        let wave_rect = Rect::from_min_max(Pos2::new(277.0, 96.0), Pos2::new(673.0, 148.0));
                        let mut wave_ui = child_ui_new(ui, wave_rect, egui::Layout::top_down(egui::Align::Center));
                        let (wave_response, wave_painter) = wave_ui.allocate_painter(Vec2::new(396.0, 52.0), egui::Sense::click_and_drag());
                        let wave_alloc_rect = wave_response.rect;

                        wave_painter.rect(wave_alloc_rect, 4.0, Color32::from_rgba_unmultiplied(0, 0, 0, 50), Stroke::NONE, egui::StrokeKind::Inside);

                        let visible_width = wave_alloc_rect.width();
                        let start_pct = params.start_percent.value();
                        let end_pct = params.end_percent.value();
                        
                        let view_start = state.view_start;
                        let view_end = state.view_end;
                        let view_width = view_end - view_start;

                        // Zooming with scroll wheel
                        if wave_response.hovered() {
                            let scroll_delta = ui.input(|i| i.raw_scroll_delta.y);
                            if scroll_delta != 0.0 {
                                let ctrl_pressed = ui.input(|i| i.modifiers.ctrl);
                                if ctrl_pressed {
                                    // Vertical Zoom
                                    if scroll_delta > 0.0 {
                                        state.vertical_scale *= 1.15;
                                    } else {
                                        state.vertical_scale /= 1.15;
                                    }
                                    state.vertical_scale = state.vertical_scale.clamp(0.2, 50.0);
                                } else {
                                    // Horizontal Zoom centered on mouse
                                    if let Some(hover_pos) = wave_response.hover_pos() {
                                        let mouse_x_rel = hover_pos.x - wave_alloc_rect.left();
                                        let mouse_pct = mouse_x_rel / visible_width;
                                        
                                        let actual_pct = view_start + mouse_pct * view_width;
                                        let zoom_ratio = if scroll_delta > 0.0 { 0.85 } else { 1.15 };
                                        let mut new_w = view_width * zoom_ratio;
                                        
                                        new_w = new_w.clamp(0.005, 1.0);
                                        
                                        let mut new_start = actual_pct - mouse_pct * new_w;
                                        let mut new_end = new_start + new_w;
                                        
                                        if new_start < 0.0 {
                                            new_start = 0.0;
                                            new_end = new_w;
                                        }
                                        if new_end > 1.0 {
                                            new_end = 1.0;
                                            new_start = 1.0 - new_w;
                                        }
                                        
                                        state.view_start = new_start.clamp(0.0, 1.0 - new_w);
                                        state.view_end = new_end.clamp(new_w, 1.0);
                                    }
                                }
                            }
                        }

                        // Calculate X coordinates for trim handles
                        let x_start = wave_alloc_rect.left() + ((start_pct - view_start) / view_width) * visible_width;
                        let x_end = wave_alloc_rect.left() + ((end_pct - view_start) / view_width) * visible_width;

                        // Create interactable handles
                        let handle_start_rect = Rect::from_min_max(
                            Pos2::new(x_start - 6.0, wave_alloc_rect.top()),
                            Pos2::new(x_start + 6.0, wave_alloc_rect.bottom()),
                        );
                        let handle_end_rect = Rect::from_min_max(
                            Pos2::new(x_end - 6.0, wave_alloc_rect.top()),
                            Pos2::new(x_end + 6.0, wave_alloc_rect.bottom()),
                        );

                        let handle_start_id = ui.make_persistent_id("wave_handle_start");
                        let handle_end_id = ui.make_persistent_id("wave_handle_end");

                        let start_response = ui.interact(handle_start_rect, handle_start_id, egui::Sense::drag());
                        let end_response = ui.interact(handle_end_rect, handle_end_id, egui::Sense::drag());

                        // Handle drag start/percent updates
                        let total_frames = {
                            let buf_guard = pad_buffer.lock().unwrap();
                            buf_guard.as_ref().map(|b| b.len() / (pad_channels.load(Ordering::Relaxed) as usize).max(1)).unwrap_or(44100)
                        };
                        let min_gap = 100.0 / total_frames as f32; // Minimum gap of 100 samples

                        let sr = pad_sample_rate.load(Ordering::Relaxed) as f32;
                        let bpm = f32::from_bits(detected_bpm.load(Ordering::Relaxed));
                        let grid_div = params.grid_division.value() as f32;
                        let offset_sec = f32::from_bits(grid_offset.load(Ordering::Relaxed));
                        let (step_pct, offset_pct) = if sr > 0.0 && total_frames > 0 && bpm > 0.0 {
                            let total_duration_sec = total_frames as f32 / sr;
                            let beat_sec = 60.0 / bpm;
                            let step_sec = beat_sec / grid_div;
                            (step_sec / total_duration_sec, offset_sec / total_duration_sec)
                        } else {
                            (0.0, 0.0)
                        };
                        let snap_enabled = params.granular_mode.value() && params.grid_snap.value() && step_pct > 0.0;

                        if start_response.drag_started() {
                            setter.begin_set_parameter(&params.start_percent);
                        }
                        if start_response.dragged() && start_response.drag_delta().x != 0.0 {
                            let new_start = if snap_enabled {
                                if let Some(pointer_pos) = start_response.interact_pointer_pos() {
                                    let mouse_x_rel = pointer_pos.x - wave_alloc_rect.left();
                                    let mouse_pct = view_start + (mouse_x_rel / visible_width) * view_width;
                                    let relative_pct = mouse_pct - offset_pct;
                                    let snapped = offset_pct + (relative_pct / step_pct).round() * step_pct;
                                    snapped.clamp(0.0, end_pct - min_gap)
                                } else {
                                    let delta_pct = start_response.drag_delta().x / visible_width * view_width;
                                    (start_pct + delta_pct).clamp(0.0, end_pct - min_gap)
                                }
                            } else {
                                let delta_pct = start_response.drag_delta().x / visible_width * view_width;
                                (start_pct + delta_pct).clamp(0.0, end_pct - min_gap)
                            };
                            setter.set_parameter(&params.start_percent, new_start);
                        }
                        if start_response.drag_stopped() {
                            setter.end_set_parameter(&params.start_percent);
                        }

                        if end_response.drag_started() {
                            setter.begin_set_parameter(&params.end_percent);
                        }
                        if end_response.dragged() && end_response.drag_delta().x != 0.0 {
                            let new_end = if snap_enabled {
                                if let Some(pointer_pos) = end_response.interact_pointer_pos() {
                                    let mouse_x_rel = pointer_pos.x - wave_alloc_rect.left();
                                    let mouse_pct = view_start + (mouse_x_rel / visible_width) * view_width;
                                    let relative_pct = mouse_pct - offset_pct;
                                    let snapped = offset_pct + (relative_pct / step_pct).round() * step_pct;
                                    snapped.clamp(start_pct + min_gap, 1.0)
                                } else {
                                    let delta_pct = end_response.drag_delta().x / visible_width * view_width;
                                    (end_pct + delta_pct).clamp(start_pct + min_gap, 1.0)
                                }
                            } else {
                                let delta_pct = end_response.drag_delta().x / visible_width * view_width;
                                (end_pct + delta_pct).clamp(start_pct + min_gap, 1.0)
                            };
                            setter.set_parameter(&params.end_percent, new_end);
                        }
                        if end_response.drag_stopped() {
                            setter.end_set_parameter(&params.end_percent);
                        }

                        // Set mouse cursor shape for handles
                        if start_response.hovered() || start_response.dragged() || end_response.hovered() || end_response.dragged() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                        }

                        // Handle Panning if main waveform is dragged but not the handles
                        if wave_response.dragged() && !start_response.dragged() && !end_response.dragged() {
                            let delta_x = wave_response.drag_delta().x;
                            if delta_x != 0.0 {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                                let delta_pct = delta_x / visible_width * view_width;
                                let mut new_start = view_start - delta_pct;
                                let mut new_end = view_end - delta_pct;
                                
                                if new_start < 0.0 {
                                    new_start = 0.0;
                                    new_end = view_width;
                                }
                                if new_end > 1.0 {
                                    new_end = 1.0;
                                    new_start = 1.0 - view_width;
                                }
                                
                                state.view_start = new_start.clamp(0.0, 1.0 - view_width);
                                state.view_end = new_end.clamp(view_width, 1.0);
                            }
                        }

                        // Draw Waveform and overlays
                        {
                            let buf_guard = pad_buffer.lock().unwrap();
                            if let Some(buf) = &*buf_guard {
                                let ch = pad_channels.load(Ordering::Relaxed) as usize;
                                let samples_data: &Vec<f32> = buf.as_ref();
                                let sample_count = samples_data.len();
                                
                                if sample_count > 0 && ch > 0 {
                                    let frames = sample_count / ch;
                                    
                                    let start_frame = (state.view_start * frames as f32) as usize;
                                    let end_frame = ((state.view_end * frames as f32) as usize).min(frames);
                                    let visible_frames = end_frame.saturating_sub(start_frame);

                                    if visible_frames > 0 {
                                        let points_count = (wave_alloc_rect.width() as usize).min(visible_frames).max(10);
                                        let samples_per_pixel = visible_frames as f32 / points_count as f32;
                                        
                                        let mid_y = wave_alloc_rect.center().y;
                                        let half_height = wave_alloc_rect.height() * 0.5;

                                        if samples_per_pixel > 1.0 {
                                            for i in 0..points_count {
                                                let x = wave_alloc_rect.left() + i as f32;
                                                let pixel_start_frame = start_frame + (i as f32 * samples_per_pixel) as usize;
                                                let pixel_end_frame = start_frame + ((i + 1) as f32 * samples_per_pixel) as usize;
                                                
                                                let mut min = 0.0f32;
                                                let mut max = 0.0f32;
                                                for f in pixel_start_frame..pixel_end_frame {
                                                    if f < frames {
                                                        let mut val = 0.0;
                                                        for c in 0..ch {
                                                            let idx = f * ch + c;
                                                            if idx < sample_count {
                                                                val += samples_data[idx];
                                                            }
                                                        }
                                                        val /= ch as f32;
                                                        if val < min { min = val; }
                                                        if val > max { max = val; }
                                                    }
                                                }
                                                
                                                let scaled_min = min * state.vertical_scale;
                                                let scaled_max = max * state.vertical_scale;
                                                let top = mid_y - (scaled_max * half_height * 0.95);
                                                let bottom = mid_y - (scaled_min * half_height * 0.95);
                                                let top = top.clamp(wave_alloc_rect.top(), wave_alloc_rect.bottom());
                                                let bottom = bottom.clamp(wave_alloc_rect.top(), wave_alloc_rect.bottom());
                                                
                                                wave_painter.line_segment(
                                                    [Pos2::new(x, top), Pos2::new(x, bottom)],
                                                    Stroke::new(1.0, Color32::from_rgb(255, 156, 58))
                                                );
                                            }
                                        } else {
                                            let mut last_point: Option<Pos2> = None;
                                            for i in 0..points_count {
                                                let x = wave_alloc_rect.left() + i as f32;
                                                let f = start_frame + (i as f32 * samples_per_pixel) as usize;
                                                if f < frames {
                                                    let mut val = 0.0;
                                                    for c in 0..ch {
                                                        let idx = f * ch + c;
                                                        if idx < sample_count {
                                                            val += samples_data[idx];
                                                        }
                                                    }
                                                    val /= ch as f32;
                                                    
                                                    let scaled_val = val * state.vertical_scale;
                                                    let y = mid_y - (scaled_val * half_height * 0.95);
                                                    let y = y.clamp(wave_alloc_rect.top(), wave_alloc_rect.bottom());
                                                    let current_point = Pos2::new(x, y);
                                                    
                                                    if let Some(prev) = last_point {
                                                        wave_painter.line_segment(
                                                            [prev, current_point],
                                                            Stroke::new(1.5, Color32::from_rgb(255, 156, 58))
                                                        );
                                                    }
                                                    last_point = Some(current_point);
                                                }
                                            }
                                        }
                                    }
                                }
                            } else {
                                wave_painter.text(
                                    wave_alloc_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "No pad synthesized",
                                    egui::FontId::proportional(11.0),
                                    Color32::from_rgb(255, 156, 58)
                                );
                            }
                        }

                        // Draw Inactive Out-of-Range Overlays
                        if start_pct > state.view_start {
                            let overlay_left = wave_alloc_rect.left();
                            let overlay_right = x_start.min(wave_alloc_rect.right());
                            if overlay_right > overlay_left {
                                let overlay_rect = Rect::from_min_max(
                                    Pos2::new(overlay_left, wave_alloc_rect.top()),
                                    Pos2::new(overlay_right, wave_alloc_rect.bottom())
                                );
                                wave_painter.rect_filled(
                                    overlay_rect,
                                    0.0,
                                    Color32::from_rgba_unmultiplied(0, 0, 0, 150)
                                );
                            }
                        }
                        if end_pct < state.view_end {
                            let overlay_left = x_end.max(wave_alloc_rect.left());
                            let overlay_right = wave_alloc_rect.right();
                            if overlay_right > overlay_left {
                                let overlay_rect = Rect::from_min_max(
                                    Pos2::new(overlay_left, wave_alloc_rect.top()),
                                    Pos2::new(overlay_right, wave_alloc_rect.bottom())
                                );
                                wave_painter.rect_filled(
                                    overlay_rect,
                                    0.0,
                                    Color32::from_rgba_unmultiplied(0, 0, 0, 150)
                                );
                            }
                        }

                        // Draw Grid Lines (STRETCH mode + Grid Snap enabled)
                        let gran_mode = params.granular_mode.value();
                        let snap_enabled = params.grid_snap.value();
                        if gran_mode && snap_enabled {
                            let sr = pad_sample_rate.load(Ordering::Relaxed) as f32;
                            let bpm = f32::from_bits(detected_bpm.load(Ordering::Relaxed));
                            let grid_div = params.grid_division.value() as f32;
                            if sr > 0.0 && total_frames > 0 && bpm > 0.0 {
                                let total_duration_sec = total_frames as f32 / sr;
                                let beat_sec = 60.0 / bpm;
                                let step_sec = beat_sec / grid_div;
                                let step_pct = step_sec / total_duration_sec;
                                
                                if step_pct > 0.0 {
                                    let offset_sec = f32::from_bits(grid_offset.load(Ordering::Relaxed));
                                    let offset_pct = offset_sec / total_duration_sec;
                                    
                                    let start_k = ((view_start - offset_pct) / step_pct).floor() as i32;
                                    let end_k = ((view_end - offset_pct) / step_pct).ceil() as i32;
                                    
                                    for k in start_k..=end_k {
                                        let pct = offset_pct + k as f32 * step_pct;
                                        if pct >= view_start && pct <= view_end && pct >= 0.0 && pct <= 1.0 {
                                            let x = wave_alloc_rect.left() + ((pct - view_start) / view_width) * visible_width;
                                            wave_painter.line_segment(
                                                [Pos2::new(x, wave_alloc_rect.top()), Pos2::new(x, wave_alloc_rect.bottom())],
                                                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 30))
                                            );
                                        }
                                    }
                                }
                            }
                        }

                        // Draw trim handles
                        let start_handle_color = if start_response.dragged() {
                            Color32::from_rgb(255, 208, 67)
                        } else if start_response.hovered() {
                            Color32::from_rgb(255, 156, 58)
                        } else {
                            Color32::from_rgb(180, 180, 180)
                        };

                        let end_handle_color = if end_response.dragged() {
                            Color32::from_rgb(255, 208, 67)
                        } else if end_response.hovered() {
                            Color32::from_rgb(255, 156, 58)
                        } else {
                            Color32::from_rgb(180, 180, 180)
                        };

                        if x_start >= wave_alloc_rect.left() && x_start <= wave_alloc_rect.right() {
                            wave_painter.line_segment(
                                [Pos2::new(x_start, wave_alloc_rect.top()), Pos2::new(x_start, wave_alloc_rect.bottom())],
                                Stroke::new(2.0, start_handle_color)
                            );
                            let thumb_rect = Rect::from_center_size(
                                Pos2::new(x_start, wave_alloc_rect.top() + 6.0),
                                Vec2::new(10.0, 12.0)
                            );
                            wave_painter.rect_filled(thumb_rect, 2.0, start_handle_color);
                            wave_painter.text(
                                Pos2::new(x_start, wave_alloc_rect.top() + 6.0),
                                egui::Align2::CENTER_CENTER,
                                "▶",
                                egui::FontId::proportional(8.0),
                                Color32::BLACK
                            );
                        }

                        if x_end >= wave_alloc_rect.left() && x_end <= wave_alloc_rect.right() {
                            wave_painter.line_segment(
                                [Pos2::new(x_end, wave_alloc_rect.top()), Pos2::new(x_end, wave_alloc_rect.bottom())],
                                Stroke::new(2.0, end_handle_color)
                            );
                            let thumb_rect = Rect::from_center_size(
                                Pos2::new(x_end, wave_alloc_rect.bottom() - 6.0),
                                Vec2::new(10.0, 12.0)
                            );
                            wave_painter.rect_filled(thumb_rect, 2.0, end_handle_color);
                            wave_painter.text(
                                Pos2::new(x_end, wave_alloc_rect.bottom() - 6.0),
                                egui::Align2::CENTER_CENTER,
                                "◀",
                                egui::FontId::proportional(8.0),
                                Color32::BLACK
                            );
                        }

                        // Draw Colored Playhead Cursors
                        let playhead_colors = [
                            Color32::from_rgb(255, 156, 58), // warm amber
                            Color32::from_rgb(255, 208, 67), // gold/yellow
                            Color32::from_rgb(211, 122, 107), // terracotta
                            Color32::from_rgb(255, 211, 182), // coral
                            Color32::from_rgb(95, 232, 212), // cyan-mint
                            Color32::from_rgb(179, 156, 255), // light purple
                            Color32::from_rgb(255, 125, 162), // pink
                            Color32::from_rgb(156, 240, 109), // lime
                        ];

                        if let Ok(ratios) = playhead_ratios.try_lock() {
                            for &(note, ratio) in &*ratios {
                                if ratio >= state.view_start && ratio <= state.view_end {
                                    let x = wave_alloc_rect.left() + ((ratio - state.view_start) / view_width) * visible_width;
                                    
                                    let color = playhead_colors[note as usize % playhead_colors.len()];
                                    wave_painter.line_segment(
                                        [Pos2::new(x, wave_alloc_rect.top()), Pos2::new(x, wave_alloc_rect.bottom())],
                                        Stroke::new(1.5, color)
                                    );

                                    // Draw note label helper
                                    let note_name = note_to_name(note as i32);
                                    wave_painter.text(
                                        Pos2::new(x, wave_alloc_rect.top() + 12.0),
                                        egui::Align2::CENTER_CENTER,
                                        &note_name,
                                        egui::FontId::monospace(9.0),
                                        color
                                    );
                                }
                            }
                        }
                        let action_rect = Rect::from_min_max(Pos2::new(690.0, 97.0), Pos2::new(906.0, 175.0));
                        let mut action_ui = child_ui_new(ui, action_rect, egui::Layout::top_down(egui::Align::Min));
                        
                        // Set standard button style sizes (restoring normal size)
                        action_ui.spacing_mut().button_padding = egui::Vec2::new(8.0, 3.0);
                        action_ui.spacing_mut().item_spacing.y = 5.0; // The spacing between rows
                        
                        // Row 1: Generate & Export Buttons (laid out horizontally, pushed to the right)
                        action_ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.add_space(13.0); // Push buttons to the right edge (216 total width - 203 buttons width)
                            
                            let is_gen = is_generating.load(Ordering::Relaxed);
                            
                            // Generate button
                            let has_file = state.selected_file_path.is_some();
                            let btn_gen_color = if has_file && !is_gen {
                                Color32::from_rgb(105, 70, 38)
                            } else {
                                Color32::from_rgb(35, 35, 35)
                            };
                            let btn_gen_stroke = if has_file && !is_gen {
                                Stroke::new(1.0, Color32::from_rgb(255, 156, 58))
                            } else {
                                Stroke::new(1.0, Color32::from_rgb(60, 60, 60))
                            };
                            let btn_gen = ui.add_enabled(
                                has_file && !is_gen,
                                egui::Button::new(
                                    egui::RichText::new("⚡ GENERATE")
                                        .strong()
                                        .size(11.0)
                                        .color(if has_file && !is_gen { Color32::from_rgb(255, 156, 58) } else { Color32::from_rgb(136, 136, 136) })
                                )
                                .fill(btn_gen_color)
                                .stroke(btn_gen_stroke)
                                .min_size(Vec2::new(110.0, 22.0))
                            );
                            if btn_gen.clicked() {
                                if let Some(path) = &state.selected_file_path {
                                    trigger_generation(path.clone(), false);
                                }
                            }
                            
                            // Export button
                            let btn_exp_color = if has_pad {
                                Color32::from_rgb(96, 58, 48)
                            } else {
                                Color32::from_rgb(35, 35, 35)
                            };
                            let btn_exp_stroke = if has_pad {
                                Stroke::new(1.0, Color32::from_rgb(255, 211, 182))
                            } else {
                                Stroke::new(1.0, Color32::from_rgb(60, 60, 60))
                            };
                            let btn_exp = ui.add_enabled(
                                has_pad,
                                egui::Button::new(
                                    egui::RichText::new("EXPORT...")
                                        .strong()
                                        .size(11.0)
                                        .color(if has_pad { Color32::from_rgb(255, 211, 182) } else { Color32::from_rgb(136, 136, 136) })
                                )
                                .fill(btn_exp_color)
                                .stroke(btn_exp_stroke)
                                .min_size(Vec2::new(85.0, 22.0))
                            );
                            if btn_exp.clicked() {
                                let pad_buffer = pad_buffer.clone();
                                let pad_sample_rate = pad_sample_rate.clone();
                                let pad_channels = pad_channels.clone();
                                std::thread::spawn(move || {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .add_filter("WAV Audio", &["wav"])
                                        .set_file_name("ambient_pad.wav")
                                        .save_file()
                                    {
                                        if let Some(path_str) = path.to_str() {
                                            let buf_lock = pad_buffer.lock().unwrap();
                                            if let Some(samples) = &*buf_lock {
                                                let sr = pad_sample_rate.load(Ordering::Relaxed);
                                                let ch = pad_channels.load(Ordering::Relaxed);
                                                let spec = hound::WavSpec {
                                                    channels: ch,
                                                    sample_rate: sr,
                                                    bits_per_sample: 16,
                                                    sample_format: hound::SampleFormat::Int,
                                                };
                                                if let Ok(mut writer) = hound::WavWriter::create(path_str, spec) {
                                                    let samples_data: &Vec<f32> = samples.as_ref();
                                                    for &sample in samples_data.iter() {
                                                        let val = (sample * 32767.0).clamp(-32768.0, 32767.0) as i16;
                                                        let _ = writer.write_sample(val);
                                                    }
                                                    let _ = writer.finalize();
                                                }
                                            }
                                        }
                                    }
                                });
                            }
                        });
                        
                        // Row 2: Invert button on the left, and USE RAW Button on the far right
                        action_ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.add_space(13.0); // Align left edge of INVERT with GENERATE button's left edge
                            
                            let has_file = state.selected_file_path.is_some();
                            let is_gen = is_generating.load(Ordering::Relaxed);
                            
                            // Reverse button
                            let reverse_value = params.reverse.value();
                            let btn_reverse_color = if reverse_value {
                                Color32::from_rgb(90, 45, 45) // dark red-ish for active reverse
                            } else {
                                Color32::from_rgb(35, 35, 35) // standard dark
                            };
                            let btn_reverse_stroke = if reverse_value {
                                Stroke::new(1.0, Color32::from_rgb(255, 100, 100))
                            } else {
                                Stroke::new(1.0, Color32::from_rgb(60, 60, 60))
                            };
                            
                            let btn_reverse = ui.add(
                                egui::Button::new(
                                    egui::RichText::new("◀ REVERSE")
                                        .strong()
                                        .size(11.0)
                                        .color(if reverse_value { Color32::from_rgb(255, 100, 100) } else { Color32::from_rgb(180, 180, 180) })
                                )
                                .fill(btn_reverse_color)
                                .stroke(btn_reverse_stroke)
                                .min_size(Vec2::new(110.0, 22.0))
                            );
                            if btn_reverse.clicked() {
                                setter.begin_set_parameter(&params.reverse);
                                setter.set_parameter(&params.reverse, !reverse_value);
                                setter.end_set_parameter(&params.reverse);
                            }
                            
                            // USE RAW button
                            let btn_raw_color = if has_file && !is_gen {
                                Color32::from_rgb(50, 40, 76)
                            } else {
                                Color32::from_rgb(35, 35, 35)
                            };
                            let btn_raw_stroke = if has_file && !is_gen {
                                Stroke::new(1.0, Color32::from_rgb(179, 156, 255))
                            } else {
                                Stroke::new(1.0, Color32::from_rgb(60, 60, 60))
                            };
                            let btn_raw = ui.add_enabled(
                                has_file && !is_gen,
                                egui::Button::new(
                                    egui::RichText::new("🎵 USE RAW")
                                        .strong()
                                        .size(11.0)
                                        .color(if has_file && !is_gen { Color32::from_rgb(179, 156, 255) } else { Color32::from_rgb(136, 136, 136) })
                                )
                                .fill(btn_raw_color)
                                .stroke(btn_raw_stroke)
                                .min_size(Vec2::new(85.0, 22.0))
                            );
                            if btn_raw.clicked() {
                                if let Some(path) = &state.selected_file_path {
                                    trigger_generation(path.clone(), true);
                                }
                            }
                        });

                        // 3. HORIZONTAL TOGGLES / SELECT BAR
                        // A. Left Panel Header (Absolute: [67.0, 180.0] to [494.0, 205.0] - Inset 18px from borders, lowered 5px)
                        let left_header_rect = Rect::from_min_max(Pos2::new(67.0, 180.0), Pos2::new(494.0, 205.0));
                        let mut left_header_ui = child_ui_new(ui, left_header_rect, egui::Layout::left_to_right(egui::Align::Center));
                        left_header_ui.add(egui::Label::new(
                            egui::RichText::new("SPECTRAL AVERAGE")
                                .font(egui::FontId::new(14.0, egui::FontFamily::Name("Zelda".into())))
                                .color(Color32::from_rgb(253, 246, 226))
                        ));
                        left_header_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            
                            // Contrast
                            let contrast = params.contrast.value();
                            let btn_contrast_color = if contrast { Color32::from_rgb(76, 40, 34) } else { Color32::from_rgb(26, 26, 26) };
                            let btn_contrast = ui.add(egui::Button::new(
                                egui::RichText::new(if contrast { "ON" } else { "OFF" })
                                    .size(11.0)
                                    .color(if contrast { Color32::from_rgb(211, 122, 107) } else { Color32::from_rgb(136, 136, 136) })
                            ).fill(btn_contrast_color));
                            if btn_contrast.clicked() {
                                setter.begin_set_parameter(&params.contrast);
                                setter.set_parameter(&params.contrast, !contrast);
                                setter.end_set_parameter(&params.contrast);
                            }
                            ui.label(egui::RichText::new("Contrast:").size(12.0).color(Color32::from_rgb(136, 136, 136)));
                            
                            ui.add_space(6.0);
                            
                            // Mode
                            let rms = params.mode_rms.value();
                            let mean_color = if !rms { Color32::from_rgb(89, 60, 32) } else { Color32::from_rgb(26, 26, 26) };
                            let rms_color = if rms { Color32::from_rgb(89, 60, 32) } else { Color32::from_rgb(26, 26, 26) };
                            
                            let btn_rms = ui.add(egui::Button::new(
                                egui::RichText::new("RMS")
                                    .size(11.0)
                                    .color(if rms { Color32::from_rgb(255, 156, 58) } else { Color32::from_rgb(136, 136, 136) })
                            ).fill(rms_color));
                            let btn_mean = ui.add(egui::Button::new(
                                egui::RichText::new("MEAN")
                                    .size(11.0)
                                    .color(if !rms { Color32::from_rgb(255, 156, 58) } else { Color32::from_rgb(136, 136, 136) })
                            ).fill(mean_color));
                            if btn_rms.clicked() && !rms {
                                setter.begin_set_parameter(&params.mode_rms);
                                setter.set_parameter(&params.mode_rms, true);
                                setter.end_set_parameter(&params.mode_rms);
                            }
                            if btn_mean.clicked() && rms {
                                setter.begin_set_parameter(&params.mode_rms);
                                setter.set_parameter(&params.mode_rms, false);
                                setter.end_set_parameter(&params.mode_rms);
                            }
                            ui.label(egui::RichText::new("Mode:").size(12.0).color(Color32::from_rgb(136, 136, 136)));
                        });

                        // B. Right Panel Header (Absolute: [570.0, 180.0] to [893.0, 205.0] - Inset 18px from borders, lowered 5px)
                        let right_header_rect = Rect::from_min_max(Pos2::new(570.0, 180.0), Pos2::new(893.0, 205.0));
                        let mut right_header_ui = child_ui_new(ui, right_header_rect, egui::Layout::left_to_right(egui::Align::Center));
                        right_header_ui.add(egui::Label::new(
                            egui::RichText::new("SAMPLER")
                                .font(egui::FontId::new(14.0, egui::FontFamily::Name("Zelda".into())))
                                .color(Color32::from_rgb(253, 246, 226))
                        ));
                        right_header_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            // Direct styling of both regular and weak button widgets (like ComboBoxes) via style_mut
                            let widgets = &mut ui.style_mut().visuals.widgets;
                            
                            widgets.inactive.bg_fill = Color32::from_rgb(15, 15, 15);
                            widgets.inactive.weak_bg_fill = Color32::from_rgb(15, 15, 15);
                            widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(50, 50, 50));
                            
                            widgets.hovered.bg_fill = Color32::from_rgb(25, 25, 25);
                            widgets.hovered.weak_bg_fill = Color32::from_rgb(25, 25, 25);
                            widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(70, 70, 70));
                            
                            widgets.active.bg_fill = Color32::from_rgb(10, 10, 10);
                            widgets.active.weak_bg_fill = Color32::from_rgb(10, 10, 10);
                            widgets.active.bg_stroke = Stroke::new(1.0, Color32::from_rgb(40, 40, 40));
                            
                            widgets.noninteractive.bg_fill = Color32::from_rgb(12, 12, 12);
                            widgets.noninteractive.weak_bg_fill = Color32::from_rgb(12, 12, 12);
                            widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(30, 30, 30));
                            
                            ui.spacing_mut().item_spacing.x = 6.0;
                            
                            // Loop crossfade select combobox (on the right of LOOP button)
                            let mut fade_ms = params.loop_fade_ms.value();
                            let fade_options = [0.0, 10.0, 25.0, 50.0, 100.0, 200.0, 500.0];
                            let loop_val = params.loop_enabled.value();
                            
                            ui.add_enabled_ui(loop_val, |ui| {
                                egui::ComboBox::from_id_salt("loop_fade_combo")
                                    .selected_text(egui::RichText::new(format!("{:.0}ms", fade_ms)).size(11.0).color(if loop_val { Color32::from_rgb(255, 208, 67) } else { Color32::from_rgb(100, 100, 100) }))
                                    .width(60.0)
                                    .show_ui(ui, |ui| {
                                        for &opt in &fade_options {
                                            if ui.selectable_value(&mut fade_ms, opt, format!("{:.0}ms", opt)).clicked() {
                                                setter.begin_set_parameter(&params.loop_fade_ms);
                                                setter.set_parameter(&params.loop_fade_ms, opt);
                                                setter.end_set_parameter(&params.loop_fade_ms);
                                            }
                                        }
                                    });
                            });
                            
                            // LOOP Toggle Button (on the left of loop crossfade combobox)
                            let btn_loop_color = if loop_val { Color32::from_rgb(89, 60, 32) } else { Color32::from_rgb(26, 26, 26) };
                            let btn_loop = ui.add(egui::Button::new(
                                egui::RichText::new("LOOP")
                                    .size(11.0)
                                    .color(if loop_val { Color32::from_rgb(255, 156, 58) } else { Color32::from_rgb(136, 136, 136) })
                            ).fill(btn_loop_color));
                            if btn_loop.clicked() {
                                setter.begin_set_parameter(&params.loop_enabled);
                                setter.set_parameter(&params.loop_enabled, !loop_val);
                                setter.end_set_parameter(&params.loop_enabled);
                            }
                            
                            ui.add_space(8.0);
                            
                            // Root Key
                            let mut root_val = params.root_note.value();
                            egui::ComboBox::from_id_salt("root_note_combo")
                                .selected_text(egui::RichText::new(note_to_name(root_val)).size(11.0).color(Color32::from_rgb(255, 208, 67)))
                                .width(55.0)
                                .show_ui(ui, |ui| {
                                    for note in 24..=96 {
                                        if ui.selectable_value(&mut root_val, note, note_to_name(note)).clicked() {
                                            setter.begin_set_parameter(&params.root_note);
                                            setter.set_parameter(&params.root_note, note);
                                            setter.end_set_parameter(&params.root_note);
                                        }
                                    }
                                });

                            ui.add_space(8.0);

                            // Mono (non-destructive real-time summing)
                            let mono = params.mono.value();
                            let btn_mono_color = if mono { Color32::from_rgb(89, 60, 32) } else { Color32::from_rgb(26, 26, 26) };
                            let btn_mono = ui.add(egui::Button::new(
                                egui::RichText::new("MONO")
                                    .size(11.0)
                                    .color(if mono { Color32::from_rgb(255, 156, 58) } else { Color32::from_rgb(136, 136, 136) })
                            ).fill(btn_mono_color));
                            if btn_mono.clicked() {
                                setter.begin_set_parameter(&params.mono);
                                setter.set_parameter(&params.mono, !mono);
                                setter.end_set_parameter(&params.mono);
                            }
                        });

                        // Left Panel Column Centers (x): 105.0, 216.7, 328.3, 440.0
                        // Row 1 (y = 278.0), Row 2 (y = 370.0)
                                               // FFT Size
                        let mut k_fft = child_ui_new(ui, Rect::from_center_size(Pos2::new(105.0, 278.0), Vec2::new(80.0, 90.0)), egui::Layout::top_down(egui::Align::Center));
                        add_knob_fft_size(&mut k_fft, state.knob_texture.as_ref(), setter, "FFT Size", &params.fft_size, Color32::from_rgb(255, 156, 58));
                        
                        // Duration
                        let mut k_dur = child_ui_new(ui, Rect::from_center_size(Pos2::new(216.7, 278.0), Vec2::new(80.0, 90.0)), egui::Layout::top_down(egui::Align::Center));
                        add_knob_float(&mut k_dur, state.knob_texture.as_ref(), setter, "Duration", &params.duration, 3.0..=45.0, 10.0, Color32::from_rgb(255, 156, 58), "s", 0);
                        
                        // Hop %
                        let mut k_hop = child_ui_new(ui, Rect::from_center_size(Pos2::new(328.3, 278.0), Vec2::new(80.0, 90.0)), egui::Layout::top_down(egui::Align::Center));
                        add_knob_float(&mut k_hop, state.knob_texture.as_ref(), setter, "Hop %", &params.hop_percent, 5.0..=100.0, 25.0, Color32::from_rgb(255, 156, 58), "%", 0);
                        
                        // Threshold
                        let mut k_thresh = child_ui_new(ui, Rect::from_center_size(Pos2::new(440.0, 278.0), Vec2::new(80.0, 90.0)), egui::Layout::top_down(egui::Align::Center));
                        add_knob_float(&mut k_thresh, state.knob_texture.as_ref(), setter, "Threshold", &params.threshold, 1.0..=99.0, 30.0, Color32::from_rgb(255, 156, 58), "%", 0);
 
                        // Row 2 Left
                        // Boost Exp
                        let mut k_boost = child_ui_new(ui, Rect::from_center_size(Pos2::new(105.0, 370.0), Vec2::new(80.0, 90.0)), egui::Layout::top_down(egui::Align::Center));
                        add_knob_float(&mut k_boost, state.knob_texture.as_ref(), setter, "Boost Exp", &params.boost_exp, 0.2..=2.0, 1.0, Color32::from_rgb(255, 156, 58), "", 2);
                        
                        // Suppress Exp
                        let mut k_supp = child_ui_new(ui, Rect::from_center_size(Pos2::new(216.7, 370.0), Vec2::new(80.0, 90.0)), egui::Layout::top_down(egui::Align::Center));
                        add_knob_float(&mut k_supp, state.knob_texture.as_ref(), setter, "Suppress Exp", &params.suppress_exp, 1.0..=5.0, 1.5, Color32::from_rgb(255, 156, 58), "", 2);
                        
                        // Fade
                        let mut k_fade = child_ui_new(ui, Rect::from_center_size(Pos2::new(328.3, 370.0), Vec2::new(80.0, 90.0)), egui::Layout::top_down(egui::Align::Center));
                        add_knob_float(&mut k_fade, state.knob_texture.as_ref(), setter, "Fade", &params.fade, 0.0..=15.0, 0.0, Color32::from_rgb(255, 156, 58), "s", 1);
                        
                        // Seed
                        let mut k_seed = child_ui_new(ui, Rect::from_center_size(Pos2::new(440.0, 370.0), Vec2::new(80.0, 90.0)), egui::Layout::top_down(egui::Align::Center));
                        add_knob_int(&mut k_seed, state.knob_texture.as_ref(), setter, "Seed", &params.seed, 1..=99, 7, Color32::from_rgb(255, 156, 58), "");
 
 
                        // Right Panel Column Centers (x): 604.7, 690.8, 776.8, 862.9
                        // Row 1 (y = 279.0), Row 2 (y = 371.0)
                        
                        // Attack
                        let mut k_att = child_ui_new(ui, Rect::from_center_size(Pos2::new(604.7, 279.0), Vec2::new(80.0, 90.0)), egui::Layout::top_down(egui::Align::Center));
                        add_knob_float(&mut k_att, state.knob_texture.as_ref(), setter, "Attack", &params.attack, 0.01..=8.0, 0.2, Color32::from_rgb(211, 122, 107), "s", 2);
                        
                        // Decay
                        let mut k_dec = child_ui_new(ui, Rect::from_center_size(Pos2::new(690.8, 279.0), Vec2::new(80.0, 90.0)), egui::Layout::top_down(egui::Align::Center));
                        add_knob_float(&mut k_dec, state.knob_texture.as_ref(), setter, "Decay", &params.decay, 0.01..=8.0, 1.0, Color32::from_rgb(211, 122, 107), "s", 2);
                        
                        // Sustain
                        let mut k_sust = child_ui_new(ui, Rect::from_center_size(Pos2::new(776.8, 279.0), Vec2::new(80.0, 90.0)), egui::Layout::top_down(egui::Align::Center));
                        add_knob_float(&mut k_sust, state.knob_texture.as_ref(), setter, "Sustain", &params.sustain, 0.0..=1.0, 0.8, Color32::from_rgb(211, 122, 107), "", 2);
                        
                        // Release
                        let mut k_rel = child_ui_new(ui, Rect::from_center_size(Pos2::new(862.9, 279.0), Vec2::new(80.0, 90.0)), egui::Layout::top_down(egui::Align::Center));
                        add_knob_float(&mut k_rel, state.knob_texture.as_ref(), setter, "Release", &params.release, 0.05..=10.0, 2.0, Color32::from_rgb(211, 122, 107), "s", 2);
 
                        // Row 2 Right
                        // HPF
                        let mut k_hpf = child_ui_new(ui, Rect::from_center_size(Pos2::new(604.7, 371.0), Vec2::new(80.0, 90.0)), egui::Layout::top_down(egui::Align::Center));
                        add_knob_float_param(&mut k_hpf, state.knob_texture.as_ref(), setter, "HPF", &params.hpf_cutoff, 20.0, Color32::from_rgb(255, 208, 67), "Hz");
                        
                        // LPF
                        let mut k_lpf = child_ui_new(ui, Rect::from_center_size(Pos2::new(690.8, 371.0), Vec2::new(80.0, 90.0)), egui::Layout::top_down(egui::Align::Center));
                        add_knob_float_param(&mut k_lpf, state.knob_texture.as_ref(), setter, "LPF", &params.lpf_cutoff, 20000.0, Color32::from_rgb(255, 156, 58), "Hz");
                        
                        // Filter Env
                        let mut k_fltenv = child_ui_new(ui, Rect::from_center_size(Pos2::new(776.8, 371.0), Vec2::new(80.0, 90.0)), egui::Layout::top_down(egui::Align::Center));
                        add_knob_float(&mut k_fltenv, state.knob_texture.as_ref(), setter, "Flt Env", &params.filter_env, 0.0..=1.0, 0.0, Color32::from_rgb(211, 122, 107), "", 2);
                        
                        // Master Volume
                        let mut k_vol = child_ui_new(ui, Rect::from_center_size(Pos2::new(862.9, 371.0), Vec2::new(80.0, 90.0)), egui::Layout::top_down(egui::Align::Center));
                        add_knob_float(&mut k_vol, state.knob_texture.as_ref(), setter, "Volume", &params.volume, 0.0..=2.0, 0.8, Color32::from_rgb(255, 211, 182), "", 2);

                        // 5. OCTAVE & TITLE BAR (Absolute: [51.0, 458.0] to [911.0, 493.0] - Centered vertically in the background strip)
                        let octave_rect = Rect::from_min_max(Pos2::new(51.0, 458.0), Pos2::new(911.0, 493.0));
                        let mut octave_ui = child_ui_new(ui, octave_rect, egui::Layout::left_to_right(egui::Align::Center));
                        
                        octave_ui.add(egui::Label::new(
                                    egui::RichText::new("KEYBOARD")
                                        .font(egui::FontId::new(14.0, egui::FontFamily::Name("Zelda".into())))
                                        .color(Color32::from_rgb(253, 246, 226))
                                ));
                        

                        
                        octave_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            
                            // Oct+ Button
                            let btn_oct_up = ui.add(egui::Button::new(
                                egui::RichText::new("Oct + ▶")
                                    .size(12.0)
                                    .color(Color32::WHITE)
                            ).fill(Color32::from_rgb(26, 26, 26)).min_size(Vec2::new(55.0, 22.0)));
                            if btn_oct_up.clicked() && state.octave < 7 {
                                if let Ok(mut queue) = gui_note_queue.lock() {
                                    for &note_offset in &state.keys_pressed {
                                        let note = (state.octave * 12) as u8 + note_offset;
                                        queue.push(crate::GuiNoteEvent::NoteOff { note });
                                    }
                                }
                                state.keys_pressed.clear();
                                state.octave += 1;
                            }
                            
                            // Octave range display
                            let note_names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
                            let start_note = format!("{} {}", note_names[0], state.octave);
                            let end_note = format!("{} {}", note_names[0], state.octave + 2);
                            ui.add(egui::Label::new(
                                egui::RichText::new(format!(" {} - {} ", start_note, end_note))
                                    .size(12.0)
                                    .color(Color32::from_rgb(255, 208, 67))
                                    .strong()
                                    .monospace()
                            ));
                            
                            // Oct- Button
                            let btn_oct_down = ui.add(egui::Button::new(
                                egui::RichText::new("◀ Oct -")
                                    .size(12.0)
                                    .color(Color32::WHITE)
                            ).fill(Color32::from_rgb(26, 26, 26)).min_size(Vec2::new(55.0, 22.0)));
                            if btn_oct_down.clicked() && state.octave > 1 {
                                if let Ok(mut queue) = gui_note_queue.lock() {
                                    for &note_offset in &state.keys_pressed {
                                        let note = (state.octave * 12) as u8 + note_offset;
                                        queue.push(crate::GuiNoteEvent::NoteOff { note });
                                    }
                                }
                                state.keys_pressed.clear();
                                state.octave -= 1;
                            }
 
                            // Spacing
                            ui.add_space(15.0);
                            
                            // Mode / Stretch controls from right-to-left:
                            let gran_mode = params.granular_mode.value();
                            
                            // SPEED controls: always visible, disabled if RESAMPLE mode active
                            let mut speed_val = params.granular_speed.value();
                            ui.add_enabled_ui(gran_mode, |ui| {
                                ui.label(egui::RichText::new(format!("{:.2}x", speed_val))
                                    .size(12.0)
                                    .color(if gran_mode { Color32::from_rgb(255, 208, 67) } else { Color32::from_rgb(136, 136, 136) })
                                    .strong()
                                    .monospace()
                                );
                                
                                let slider_resp = draw_custom_slider(ui, &mut speed_val, 0.1..=3.0, gran_mode);
                                
                                // Track interaction state to correctly group click-jumps and drags for host automation
                                let speed_slider_active_id = ui.make_persistent_id("speed_slider_active");
                                let was_active = ui.memory(|mem| mem.data.get_temp::<bool>(speed_slider_active_id)).unwrap_or(false);
                                let is_active = slider_resp.dragged() || (slider_resp.hovered() && ui.input(|i| i.pointer.primary_down()));
                                
                                if is_active && !was_active {
                                    setter.begin_set_parameter(&params.granular_speed);
                                    ui.memory_mut(|mem| mem.data.insert_temp(speed_slider_active_id, true));
                                }
                                if is_active && slider_resp.changed() {
                                    setter.set_parameter(&params.granular_speed, speed_val);
                                }
                                if !is_active && was_active {
                                    setter.end_set_parameter(&params.granular_speed);
                                    ui.memory_mut(|mem| mem.data.insert_temp(speed_slider_active_id, false));
                                }
                                
                                ui.label(egui::RichText::new("SPEED:").size(12.0).color(Color32::from_rgb(136, 136, 136)));

                                ui.add_space(8.0);

                                // BPM DragValue (editable when sync is off, shows host BPM when sync is on)
                                let bpm_val = f32::from_bits(detected_bpm.load(Ordering::Relaxed));
                                let host_bpm_val = f32::from_bits(host_bpm.load(Ordering::Relaxed));
                                let sync_active = params.bpm_sync.value();

                                ui.add_enabled_ui(gran_mode && !sync_active, |ui| {
                                    // Override styles for DragValue to make it dark and fit other widgets
                                    ui.style_mut().visuals.extreme_bg_color = Color32::from_rgb(26, 26, 26);
                                    ui.style_mut().visuals.selection.bg_fill = Color32::from_rgb(70, 70, 70); // Dark gray selection background for readable gold text
                                    let widgets = &mut ui.style_mut().visuals.widgets;
                                    widgets.inactive.bg_fill = Color32::from_rgb(26, 26, 26);
                                    widgets.inactive.weak_bg_fill = Color32::from_rgb(26, 26, 26);
                                    widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(60, 60, 60));
                                    widgets.inactive.fg_stroke = Stroke::new(1.0, Color32::from_rgb(255, 208, 67)); // Gold text when inactive

                                    widgets.hovered.bg_fill = Color32::from_rgb(35, 35, 35);
                                    widgets.hovered.weak_bg_fill = Color32::from_rgb(35, 35, 35);
                                    widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(80, 80, 80));
                                    widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::from_rgb(255, 220, 100)); // Lighter gold when hovered

                                    widgets.active.bg_fill = Color32::from_rgb(20, 20, 20);
                                    widgets.active.weak_bg_fill = Color32::from_rgb(20, 20, 20);
                                    widgets.active.bg_stroke = Stroke::new(1.0, Color32::from_rgb(50, 50, 50));
                                    widgets.active.fg_stroke = Stroke::new(1.0, Color32::from_rgb(255, 208, 67));

                                    let mut display_val = if sync_active { host_bpm_val } else { bpm_val };
                                    let resp = ui.add(egui::DragValue::new(&mut display_val)
                                        .speed(1.0)
                                        .suffix(" BPM")
                                    );
                                    if !sync_active && resp.changed() {
                                        let clamped = display_val.clamp(20.0, 300.0).round();
                                        detected_bpm.store(clamped.to_bits(), Ordering::Relaxed);
                                    }
                                });

                                ui.add_space(5.0);

                                // SYNC Button
                                let sync_color = if sync_active && gran_mode { Color32::from_rgb(89, 60, 32) } else { Color32::from_rgb(26, 26, 26) };
                                let old_sync_padding = ui.spacing().button_padding;
                                ui.spacing_mut().button_padding = egui::vec2(4.0, 2.0);
                                let btn_sync = ui.add(egui::Button::new(
                                    egui::RichText::new("SYNC")
                                        .size(11.0)
                                        .color(if sync_active && gran_mode { Color32::from_rgb(255, 156, 58) } else { Color32::from_rgb(136, 136, 136) })
                                ).fill(sync_color).min_size(Vec2::new(36.0, 20.0)));
                                ui.spacing_mut().button_padding = old_sync_padding;

                                if btn_sync.clicked() {
                                    setter.begin_set_parameter(&params.bpm_sync);
                                    setter.set_parameter(&params.bpm_sync, !sync_active);
                                    setter.end_set_parameter(&params.bpm_sync);
                                }

                                ui.add_space(4.0);

                                // Grid Division ComboBox
                                let mut grid_div_val = params.grid_division.value();
                                let old_grid_div = grid_div_val;

                                let widgets = &mut ui.style_mut().visuals.widgets;
                                widgets.inactive.bg_fill = Color32::from_rgb(15, 15, 15);
                                widgets.inactive.weak_bg_fill = Color32::from_rgb(15, 15, 15);
                                widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(50, 50, 50));
                                widgets.hovered.bg_fill = Color32::from_rgb(25, 25, 25);
                                widgets.hovered.weak_bg_fill = Color32::from_rgb(25, 25, 25);
                                widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(70, 70, 70));
                                widgets.active.bg_fill = Color32::from_rgb(10, 10, 10);
                                widgets.active.weak_bg_fill = Color32::from_rgb(10, 10, 10);
                                widgets.active.bg_stroke = Stroke::new(1.0, Color32::from_rgb(40, 40, 40));

                                ui.add_enabled_ui(gran_mode, |ui| {
                                    egui::ComboBox::from_id_salt("grid_division")
                                        .selected_text(egui::RichText::new(match grid_div_val {
                                            1 => "1/4",
                                            2 => "1/8",
                                            3 => "1/12",
                                            4 => "1/16",
                                            _ => "1/4",
                                        }).size(11.0).color(if gran_mode { Color32::from_rgb(255, 208, 67) } else { Color32::from_rgb(100, 100, 100) }))
                                        .width(50.0)
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(&mut grid_div_val, 1, "1/4");
                                            ui.selectable_value(&mut grid_div_val, 2, "1/8");
                                            ui.selectable_value(&mut grid_div_val, 3, "1/12");
                                            ui.selectable_value(&mut grid_div_val, 4, "1/16");
                                        });
                                    if grid_div_val != old_grid_div {
                                        setter.begin_set_parameter(&params.grid_division);
                                        setter.set_parameter(&params.grid_division, grid_div_val);
                                        setter.end_set_parameter(&params.grid_division);
                                    }
                                });

                                ui.add_space(4.0);

                                // SNAP Button
                                let snap_active = params.grid_snap.value();
                                let snap_color = if snap_active && gran_mode { Color32::from_rgb(89, 60, 32) } else { Color32::from_rgb(26, 26, 26) };
                                let old_snap_padding = ui.spacing().button_padding;
                                ui.spacing_mut().button_padding = egui::vec2(4.0, 2.0);
                                let btn_snap = ui.add(egui::Button::new(
                                    egui::RichText::new("SNAP")
                                        .size(11.0)
                                        .color(if snap_active && gran_mode { Color32::from_rgb(255, 156, 58) } else { Color32::from_rgb(136, 136, 136) })
                                ).fill(snap_color).min_size(Vec2::new(36.0, 20.0)));
                                ui.spacing_mut().button_padding = old_snap_padding;

                                if btn_snap.clicked() {
                                    setter.begin_set_parameter(&params.grid_snap);
                                    setter.set_parameter(&params.grid_snap, !snap_active);
                                    setter.end_set_parameter(&params.grid_snap);
                                }

                                ui.add_space(4.0);

                                // Grid Offset DragValue (manual adjustment in ms)
                                ui.add_enabled_ui(gran_mode, |ui| {
                                    let mut offset_ms = (f32::from_bits(grid_offset.load(Ordering::Relaxed)) * 1000.0).round() as i32;

                                    // Styling to match other dark drag value inputs
                                    ui.style_mut().visuals.extreme_bg_color = Color32::from_rgb(26, 26, 26);
                                    ui.style_mut().visuals.selection.bg_fill = Color32::from_rgb(70, 70, 70);
                                    let widgets = &mut ui.style_mut().visuals.widgets;
                                    widgets.inactive.bg_fill = Color32::from_rgb(26, 26, 26);
                                    widgets.inactive.weak_bg_fill = Color32::from_rgb(26, 26, 26);
                                    widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(60, 60, 60));
                                    widgets.inactive.fg_stroke = Stroke::new(1.0, if gran_mode { Color32::from_rgb(255, 208, 67) } else { Color32::from_rgb(100, 100, 100) });

                                    widgets.hovered.bg_fill = Color32::from_rgb(35, 35, 35);
                                    widgets.hovered.weak_bg_fill = Color32::from_rgb(35, 35, 35);
                                    widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(80, 80, 80));
                                    widgets.hovered.fg_stroke = Stroke::new(1.0, if gran_mode { Color32::from_rgb(255, 220, 100) } else { Color32::from_rgb(100, 100, 100) });

                                    widgets.active.bg_fill = Color32::from_rgb(20, 20, 20);
                                    widgets.active.weak_bg_fill = Color32::from_rgb(20, 20, 20);
                                    widgets.active.bg_stroke = Stroke::new(1.0, Color32::from_rgb(50, 50, 50));
                                    widgets.active.fg_stroke = Stroke::new(1.0, if gran_mode { Color32::from_rgb(255, 208, 67) } else { Color32::from_rgb(100, 100, 100) });

                                    let resp = ui.add(egui::DragValue::new(&mut offset_ms)
                                        .speed(1.0)
                                        .suffix(" ms")
                                    );
                                    if resp.changed() {
                                        let clamped = offset_ms.clamp(-5000, 5000);
                                        grid_offset.store((clamped as f32 / 1000.0).to_bits(), Ordering::Relaxed);
                                        if let Ok(mut persisted) = params.persisted_state.try_lock() {
                                            persisted.grid_offset = Some(clamped as f32 / 1000.0);
                                        }
                                    }
                                });
                            });
                            
                            let stretch_color = if gran_mode { Color32::from_rgb(89, 60, 32) } else { Color32::from_rgb(26, 26, 26) };
                            let btn_str = ui.add(egui::Button::new(
                                egui::RichText::new("STRETCH")
                                    .size(12.0)
                                    .color(if gran_mode { Color32::from_rgb(255, 156, 58) } else { Color32::from_rgb(136, 136, 136) })
                            ).fill(stretch_color).min_size(Vec2::new(65.0, 22.0)));
                            if btn_str.clicked() && !gran_mode {
                                setter.begin_set_parameter(&params.granular_mode);
                                setter.set_parameter(&params.granular_mode, true);
                                setter.end_set_parameter(&params.granular_mode);
                            }
                            
                            let resample_color = if !gran_mode { Color32::from_rgb(89, 60, 32) } else { Color32::from_rgb(26, 26, 26) };
                            let btn_res = ui.add(egui::Button::new(
                                egui::RichText::new("RESAMPLE")
                                    .size(12.0)
                                    .color(if !gran_mode { Color32::from_rgb(255, 156, 58) } else { Color32::from_rgb(136, 136, 136) })
                            ).fill(resample_color).min_size(Vec2::new(65.0, 22.0)));
                            if btn_res.clicked() && gran_mode {
                                setter.begin_set_parameter(&params.granular_mode);
                                setter.set_parameter(&params.granular_mode, false);
                                setter.end_set_parameter(&params.granular_mode);
                            }
                            
                        });


                        // 6. VIRTUAL PIANO KEYBOARD (Absolute: [51.0, 503.0] to [911.0, 638.0])
                        let keyboard_rect = Rect::from_min_max(Pos2::new(51.0, 503.0), Pos2::new(911.0, 638.0));
                        let mut keyboard_ui = child_ui_new(ui, keyboard_rect, egui::Layout::top_down(egui::Align::Min));
                        
                        let (rect, response) = keyboard_ui.allocate_exact_size(Vec2::new(860.0, 135.0), egui::Sense::click_and_drag());
                        let painter = keyboard_ui.painter_at(rect);

                        // Determine note offset under mouse
                        let mut current_hovered_note = None;
                        let primary_down = ui.input(|i| i.pointer.primary_down()) || response.clicked() || response.dragged();
                        let pointer_pos = response.interact_pointer_pos().or_else(|| ui.input(|i| i.pointer.hover_pos()));
                        
                        let get_note_offset_at = |mx: f32, my: f32| -> Option<u8> {
                            if mx < 0.0 || mx > 860.0 || my < 0.0 || my > 135.0 {
                                return None;
                            }
                            
                            if my <= 81.0 {
                                let black_keys_hit = [
                                    (1, 92.27f32 - 51.0, 34.4f32),
                                    (3, 149.89f32 - 51.0, 34.4f32),
                                    (6, 264.27f32 - 51.0, 34.4f32),
                                    (8, 321.89f32 - 51.0, 34.4f32),
                                    (10, 379.52f32 - 51.0, 34.4f32),
                                    (13, 493.89f32 - 51.0, 34.4f32),
                                    (15, 551.52f32 - 51.0, 34.4f32),
                                    (18, 665.89f32 - 51.0, 34.4f32),
                                    (20, 723.52f32 - 51.0, 34.4f32),
                                    (22, 780.27f32 - 51.0, 34.4f32),
                                ];
                                
                                for &(offset, left, width) in &black_keys_hit {
                                    if mx >= left && mx <= left + width {
                                        return Some(offset);
                                    }
                                }

                                // Sliced upper white keys boundaries (aligned to centers of corresponding black keys):
                                let white_offsets = [0, 2, 4, 5, 7, 9, 11, 12, 14, 16, 17, 19, 21, 23, 24];
                                let white_index = if mx < 58.47 {
                                    0
                                } else if mx < 116.09 {
                                    1
                                } else if mx < 172.0 {
                                    2
                                } else if mx < 230.47 {
                                    3
                                } else if mx < 288.09 {
                                    4
                                } else if mx < 345.72 {
                                    5
                                } else if mx < 401.33 {
                                    6
                                } else if mx < 460.09 {
                                    7
                                } else if mx < 517.72 {
                                    8
                                } else if mx < 573.33 {
                                    9
                                } else if mx < 632.09 {
                                    10
                                } else if mx < 689.72 {
                                    11
                                } else if mx < 746.47 {
                                    12
                                } else if mx < 802.67 {
                                    13
                                } else {
                                    14
                                };
                                return Some(white_offsets[white_index]);
                            }
                            
                            let white_width = 860.0 / 15.0;
                            let white_index = (mx / white_width) as usize;
                            let white_offsets = [0, 2, 4, 5, 7, 9, 11, 12, 14, 16, 17, 19, 21, 23, 24];
                            if white_index < white_offsets.len() {
                                return Some(white_offsets[white_index]);
                            }
                            
                            None
                        };

                        if primary_down {
                            if let Some(pos) = pointer_pos {
                                if rect.contains(pos) {
                                    let local_pos = pos - rect.min;
                                    if let Some(note_offset) = get_note_offset_at(local_pos.x, local_pos.y) {
                                        current_hovered_note = Some(note_offset);
                                    }
                                }
                            }
                        }

                        // Handle note triggering
                        if let Some(hovered_offset) = current_hovered_note {
                            if !state.keys_pressed.contains(&hovered_offset) {
                                let note = (state.octave * 12) as u8 + hovered_offset;
                                if let Ok(mut queue) = gui_note_queue.lock() {
                                    queue.push(crate::GuiNoteEvent::NoteOn { note, velocity: 0.8 });
                                }
                                state.keys_pressed.insert(hovered_offset);
                            }
                            
                            let mut to_release = Vec::new();
                            for &pressed_offset in &state.keys_pressed {
                                if pressed_offset != hovered_offset {
                                    to_release.push(pressed_offset);
                                }
                            }
                            
                            if !to_release.is_empty() {
                                if let Ok(mut queue) = gui_note_queue.lock() {
                                    for pressed_offset in to_release {
                                        let note = (state.octave * 12) as u8 + pressed_offset;
                                        queue.push(crate::GuiNoteEvent::NoteOff { note });
                                        state.keys_pressed.remove(&pressed_offset);
                                    }
                                }
                            }
                        } else {
                            if !state.keys_pressed.is_empty() {
                                if let Ok(mut queue) = gui_note_queue.lock() {
                                    for pressed_offset in state.keys_pressed.drain() {
                                        let note = (state.octave * 12) as u8 + pressed_offset;
                                        queue.push(crate::GuiNoteEvent::NoteOff { note });
                                    }
                                }
                            }
                        }

                        // 1. Draw white keys pressed overlays & text
                        let white_offsets = [0, 2, 4, 5, 7, 9, 11, 12, 14, 16, 17, 19, 21, 23, 24];
                        let white_labels = [
                            ("C", "A"), ("D", "S"), ("E", "D"), ("F", "F"), ("G", "G"),
                            ("A", "H"), ("B", "J"), ("C", "K"), ("D", "L"), ("E", ";"),
                            ("F", ""),  ("G", ""),  ("A", ""),  ("B", ""),  ("C", ""),
                        ];
                        let white_top_intervals = [
                            (0.0f32, 41.27f32),
                            (75.67f32, 98.89f32),
                            (133.29f32, 172.0f32),
                            (172.0f32, 213.27f32),
                            (247.67f32, 270.89f32),
                            (305.29f32, 328.52f32),
                            (362.92f32, 401.33f32),
                            (401.33f32, 442.89f32),
                            (477.29f32, 500.52f32),
                            (534.92f32, 573.33f32),
                            (573.33f32, 614.89f32),
                            (649.29f32, 672.52f32),
                            (706.92f32, 729.27f32),
                            (763.67f32, 802.67f32),
                            (802.67f32, 860.0f32),
                        ];
                        let white_width = 860.0 / 15.0;
                        for i in 0..15 {
                            let left = rect.left() + i as f32 * white_width;
                            let right = left + white_width;
                            let key_rect = egui::Rect::from_min_max(Pos2::new(left, rect.top()), Pos2::new(right, rect.bottom()));
                            
                            if state.keys_pressed.contains(&white_offsets[i]) {
                                // Draw bottom part of white key (from y = 81.0 to bottom)
                                let bottom_rect = egui::Rect::from_min_max(
                                    Pos2::new(left, rect.top() + 81.0),
                                    Pos2::new(right, rect.bottom())
                                );
                                painter.rect_filled(bottom_rect, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 80));
                                
                                // Draw top part of white key (from y = 0.0 to 81.0, with narrower width interval)
                                let (top_l, top_r) = white_top_intervals[i];
                                let top_rect = egui::Rect::from_min_max(
                                    Pos2::new(rect.left() + top_l, rect.top()),
                                    Pos2::new(rect.left() + top_r, rect.top() + 81.0)
                                );
                                painter.rect_filled(top_rect, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 80));
                            }
                            
                            let (name, mapping) = white_labels[i];
                            let label_text = if mapping.is_empty() { name.to_string() } else { format!("{}\n{}", name, mapping) };
                            let label_pos = Pos2::new(key_rect.center().x, key_rect.bottom() - 25.0);
                            
                            // Draw shadow for readability
                            painter.text(
                                label_pos + Vec2::new(0.0, 1.0),
                                egui::Align2::CENTER_CENTER,
                                &label_text,
                                egui::FontId::proportional(11.0),
                                Color32::from_rgba_unmultiplied(255, 255, 255, 200)
                            );
                            
                            // Draw main text
                            painter.text(
                                label_pos,
                                egui::Align2::CENTER_CENTER,
                                &label_text,
                                egui::FontId::proportional(11.0),
                                Color32::from_rgb(26, 15, 10)
                            );
                        }

                        // 2. Draw black keys pressed overlays & text
                        let black_keys = [
                            (1, 92.27f32, 34.4f32, "C#", "W"),
                            (3, 149.89f32, 34.4f32, "D#", "E"),
                            (6, 264.27f32, 34.4f32, "F#", "T"),
                            (8, 321.89f32, 34.4f32, "G#", "Y"),
                            (10, 379.52f32, 34.4f32, "A#", "U"),
                            (13, 493.89f32, 34.4f32, "C#", "O"),
                            (15, 551.52f32, 34.4f32, "D#", "P"),
                            (18, 665.89f32, 34.4f32, "F#", ""),
                            (20, 723.52f32, 34.4f32, "G#", ""),
                            (22, 780.27f32, 34.4f32, "A#", ""),
                        ];
                        for &(offset, left_coord, width_val, name, mapping) in &black_keys {
                            let left = rect.left() + (left_coord - 51.0);
                            let right = left + width_val;
                            let black_rect = egui::Rect::from_min_max(Pos2::new(left, rect.top()), Pos2::new(right, rect.top() + 81.0));
                            
                            if state.keys_pressed.contains(&offset) {
                                painter.rect_filled(black_rect, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 140));
                            }
                            
                            let label_text = if mapping.is_empty() { name.to_string() } else { format!("{}\n{}", name, mapping) };
                            // Raised 1.5x higher from bottom than white keys (25.0 * 1.5 = 37.5)
                            let label_pos = Pos2::new(black_rect.center().x, black_rect.bottom() - 37.5);
                            
                            // Draw shadow
                            painter.text(
                                label_pos + Vec2::new(0.0, 1.0),
                                egui::Align2::CENTER_CENTER,
                                &label_text,
                                egui::FontId::proportional(10.0),
                                Color32::from_rgba_unmultiplied(0, 0, 0, 200)
                            );
                            
                            // Draw main text
                            painter.text(
                                label_pos,
                                egui::Align2::CENTER_CENTER,
                                &label_text,
                                egui::FontId::proportional(10.0),
                                Color32::from_rgb(204, 204, 204)
                            );
                        }

                        // 7. VOICES COUNTER & BPM SYNC CONVERSION INFO
                        let voices_box_rect = Rect::from_min_max(Pos2::new(51.0, 670.0), Pos2::new(350.0, 685.0));
                        let mut voices_ui = child_ui_new(ui, voices_box_rect, egui::Layout::left_to_right(egui::Align::Center));
                        let active_v = active_voice_count.load(Ordering::Relaxed);
                        let sync_active = params.bpm_sync.value();
                        voices_ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.label(egui::RichText::new("Voices:").size(11.0).monospace().color(Color32::from_rgb(160, 150, 140)));
                            ui.label(egui::RichText::new(format!("{}", active_v)).size(11.0).monospace().color(Color32::from_rgb(255, 208, 67)));
                            
                            if sync_active {
                                let bpm_val = f32::from_bits(detected_bpm.load(Ordering::Relaxed));
                                let host_bpm_val = f32::from_bits(host_bpm.load(Ordering::Relaxed));
                                let bpm_text = format!("   ({:.0}➔{:.0} BPM)", bpm_val, host_bpm_val);
                                ui.label(egui::RichText::new(bpm_text)
                                    .size(11.0)
                                    .monospace()
                                    .color(if gran_mode { Color32::from_rgb(180, 180, 180) } else { Color32::from_rgb(100, 100, 100) })
                                );
                            }
                        });

                        let is_gen = is_generating.load(Ordering::Relaxed);
                        if active_v > 0 || is_gen {
                            ctx.request_repaint();
                        } else {
                            ctx.request_repaint_after(std::time::Duration::from_millis(50));
                        }
                    });
            }
        },
    );
    crate::trace_log("create_editor() - end");
    res
}

fn draw_custom_slider(ui: &mut egui::Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>, enabled: bool) -> egui::Response {
    let desired_size = egui::Vec2::new(80.0, 20.0);
    let (rect, response) = ui.allocate_exact_size(desired_size, egui::Sense::click_and_drag());
    
    let mut response = response;
    let is_interacting = response.dragged() || (response.hovered() && ui.input(|i| i.pointer.primary_down()));
    if enabled && is_interacting {
        if let Some(mouse_pos) = response.interact_pointer_pos().or_else(|| ui.input(|i| i.pointer.hover_pos())) {
            let x_pct = ((mouse_pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            let raw_val = range.start() + x_pct * (range.end() - range.start());
            
            // Snap to 0.05 step
            let step = 0.05;
            let next_val = (raw_val / step).round() * step;
            let next_val = next_val.clamp(*range.start(), *range.end());
            
            if (next_val - *value).abs() > 1e-5 {
                *value = next_val;
                response.mark_changed();
            }
        }
    }
    
    let painter = ui.painter_at(rect);
    
    // Draw track
    let track_height = 2.0;
    let track_rect = egui::Rect::from_min_max(
        egui::Pos2::new(rect.left(), rect.center().y - track_height / 2.0),
        egui::Pos2::new(rect.right(), rect.center().y + track_height / 2.0)
    );
    let track_color = if enabled { Color32::from_rgb(25, 25, 25) } else { Color32::from_rgb(18, 18, 18) };
    painter.rect_filled(track_rect, 0.0, track_color);
    
    // Draw handle
    let pct = ((*value - range.start()) / (range.end() - range.start())).clamp(0.0, 1.0);
    let handle_x = rect.left() + pct * rect.width();
    
    let handle_width = 8.0;
    let handle_height = 12.0;
    let handle_rect = egui::Rect::from_center_size(
        egui::Pos2::new(handle_x, rect.center().y),
        egui::Vec2::new(handle_width, handle_height)
    );
    
    let handle_color = if enabled {
        if response.dragged() {
            Color32::from_rgb(255, 208, 67)
        } else if response.hovered() {
            Color32::from_rgb(255, 156, 58)
        } else {
            Color32::from_rgb(180, 180, 180)
        }
    } else {
        Color32::from_rgb(50, 50, 50)
    };
    
    painter.rect_filled(handle_rect, 0.0, handle_color);
    let border_color = if enabled { Color32::BLACK } else { Color32::from_rgb(30, 30, 30) };
    painter.rect_stroke(handle_rect, 0.0, egui::Stroke::new(1.0, border_color), egui::StrokeKind::Outside);
    
    response
}
