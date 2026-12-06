//! Capture d'écran : réduit la fenêtre, photographie tous les écrans, puis laisse choisir
//! l'écran et une zone (à la souris). La zone est insérée sur l'ardoise comme image,
//! ou son texte est extrait (OCR) et inséré comme texte + copié dans le presse-papiers.

use crate::app::{App, Job, Tool};
use crate::model::Kind;
use crate::platform::ScreenGrab;
use crate::video::{RecCtl, RecOptions};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use egui::{pos2, vec2, Align2, Color32, ColorImage, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui, ViewportCommand};

/// Ce que devient la zone choisie.
#[derive(Default, Clone, Copy, PartialEq)]
pub enum ShotMode {
    #[default]
    Image,
    Text,
    Video,
}

/// Enregistrement vidéo en cours.
#[derive(Default)]
pub enum RecState {
    #[default]
    Idle,
    /// Compte à rebours avant de démarrer.
    Countdown { until: f64, target: RecTarget },
    Recording { ctl: Arc<RecCtl>, board: bool },
    /// Arrêt demandé : finalisation du fichier.
    Saving,
}

/// Ce qu'on filme.
#[derive(Clone, Copy)]
pub enum RecTarget {
    /// Une zone de l'écran (pixels de l'écran) choisie dans la capture.
    Zone([i32; 4]),
    /// La zone de dessin de l'ardoise (suit la fenêtre).
    Board,
}

/// Panneaux figés pendant l'enregistrement de l'ardoise, pour que la zone filmée
/// garde toujours la même taille.
#[derive(Clone, Copy)]
pub struct RecLayout {
    pub library: bool,
    pub layers: bool,
}

#[derive(Default)]
pub enum ShotState {
    #[default]
    Idle,
    /// La fenêtre est réduite, la prise de vue est en cours.
    Waiting,
    /// L'écran est figé : on choisit la zone.
    Select(Box<Selecting>),
}

pub struct Selecting {
    grab: ScreenGrab,
    tex: TextureHandle,
    drag: Option<(Pos2, Pos2)>,
    /// Écran affiché (index dans `grab.monitors`) ; None = tous les écrans.
    view: Option<usize>,
}

impl ShotState {
    pub fn is_idle(&self) -> bool {
        matches!(self, ShotState::Idle)
    }
    pub fn is_selecting(&self) -> bool {
        matches!(self, ShotState::Select(_))
    }
}

enum Outcome {
    None,
    Cancel,
    /// Zone en pixels de l'image capturée : x0, y0, x1, y1.
    Take([usize; 4]),
    /// Filmer l'ardoise elle-même.
    Board,
}

impl Selecting {
    /// Rectangle affiché, en pixels de la capture.
    fn view_px(&self) -> [usize; 4] {
        match self.view.and_then(|i| self.grab.monitors.get(i)) {
            Some(m) => *m,
            None => [0, 0, self.grab.w, self.grab.h],
        }
    }
}

impl App {
    /// Démarre la capture (bouton 📷 / F8).
    pub fn start_screenshot(&mut self) {
        if !self.shot.is_idle() {
            return;
        }
        if !matches!(self.rec, RecState::Idle) {
            self.toast("Un enregistrement vidéo est en cours : arrêtez-le d'abord (F9)");
            return;
        }
        self.stop_edit();
        self.shot = ShotState::Waiting;
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        crate::platform::grab_screen_async(move |res| {
            let _ = tx.send(Job::ScreenGrab(res));
            ctx.request_repaint();
        });
    }

    /// Reçoit l'image de l'écran (depuis le thread de capture).
    pub fn on_screen_grab(&mut self, res: Result<ScreenGrab, String>) {
        let grab = match res {
            Ok(g) => g,
            Err(e) => {
                self.shot = ShotState::Idle;
                self.toast(format!("Capture impossible : {e}"));
                return;
            }
        };
        // texture d'aperçu, réduite si le bureau dépasse la taille maximale du GPU
        let max = self.ctx.input(|i| i.max_texture_side).max(1024);
        let preview = if grab.w > max || grab.h > max {
            let s = (max as f32 / grab.w as f32).min(max as f32 / grab.h as f32);
            let (nw, nh) = (((grab.w as f32 * s) as u32).max(1), ((grab.h as f32 * s) as u32).max(1));
            image::RgbaImage::from_raw(grab.w as u32, grab.h as u32, grab.rgba.clone()).map(|im| {
                let r = image::imageops::resize(&im, nw, nh, image::imageops::FilterType::Triangle);
                ColorImage::from_rgba_unmultiplied([nw as usize, nh as usize], r.as_raw())
            })
        } else {
            Some(ColorImage::from_rgba_unmultiplied([grab.w, grab.h], &grab.rgba))
        };
        let Some(preview) = preview else {
            self.shot = ShotState::Idle;
            self.toast("Capture impossible : image invalide");
            return;
        };
        let tex = self.ctx.load_texture("ardoise_screenshot", preview, egui::TextureOptions::LINEAR);
        self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
        let view = if grab.monitors.len() > 1 { Some(grab.start.min(grab.monitors.len() - 1)) } else { None };
        self.shot = ShotState::Select(Box::new(Selecting { grab, tex, drag: None, view }));
    }

    /// Écran de sélection (occupe toute la fenêtre).
    pub fn shot_ui(&mut self, ui: &mut Ui) {
        let ShotState::Select(mut st) = std::mem::take(&mut self.shot) else {
            return;
        };
        let mut outcome = Outcome::None;
        let mut mode = self.shot_mode;
        let mut mic = self.rec_mic;
        let ocr = mode == ShotMode::Text;
        let n_mon = st.grab.monitors.len();
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(Color32::BLACK)).show(ui, |ui| {
            let avail = ui.max_rect();
            let [vx, vy, vw, vh] = st.view_px();
            let (gw, gh) = (st.grab.w as f32, st.grab.h as f32);
            let scale = (avail.width() / vw as f32).min(avail.height() / vh as f32).max(0.0001);
            let img = Rect::from_center_size(avail.center(), vec2(vw as f32, vh as f32) * scale);
            let uv = Rect::from_min_max(
                pos2(vx as f32 / gw, vy as f32 / gh),
                pos2((vx + vw) as f32 / gw, (vy + vh) as f32 / gh),
            );
            let resp = ui.allocate_rect(avail, Sense::click_and_drag());
            ui.set_cursor_icon(egui::CursorIcon::Crosshair);
            let p = ui.painter().clone();
            p.image(st.tex.id(), img, uv, Color32::WHITE);
            // contours des écrans en vue « tous les écrans »
            if st.view.is_none() && n_mon > 1 {
                for (i, m) in st.grab.monitors.iter().enumerate() {
                    let r = Rect::from_min_size(
                        img.min + vec2(m[0] as f32, m[1] as f32) * scale,
                        vec2(m[2] as f32, m[3] as f32) * scale,
                    );
                    p.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::from_white_alpha(90)), StrokeKind::Inside);
                    p.text(r.left_bottom() + vec2(8.0, -8.0), Align2::LEFT_BOTTOM, format!("{}", i + 1), FontId::proportional(28.0), Color32::from_white_alpha(140));
                }
            }

            let clamp = |q: Pos2| pos2(q.x.clamp(img.min.x, img.max.x), q.y.clamp(img.min.y, img.max.y));
            if resp.drag_started() {
                if let Some(q) = ui.ctx().input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()) {
                    let q = clamp(q);
                    st.drag = Some((q, q));
                }
            }
            if resp.dragged() {
                if let (Some((a, _)), Some(q)) = (st.drag, resp.interact_pointer_pos()) {
                    st.drag = Some((a, clamp(q)));
                }
            }
            let dim = Color32::from_black_alpha(120);
            let accent = match mode {
                ShotMode::Image => Color32::from_rgb(66, 133, 244),
                ShotMode::Text => Color32::from_rgb(46, 160, 67),
                ShotMode::Video => Color32::from_rgb(230, 40, 40),
            };
            match st.drag {
                Some((a, b)) => {
                    let sel = Rect::from_two_pos(a, b);
                    // assombrit l'extérieur de la zone
                    p.rect_filled(Rect::from_min_max(img.min, pos2(img.max.x, sel.min.y)), 0.0, dim);
                    p.rect_filled(Rect::from_min_max(pos2(img.min.x, sel.max.y), img.max), 0.0, dim);
                    p.rect_filled(Rect::from_min_max(pos2(img.min.x, sel.min.y), pos2(sel.min.x, sel.max.y)), 0.0, dim);
                    p.rect_filled(Rect::from_min_max(pos2(sel.max.x, sel.min.y), pos2(img.max.x, sel.max.y)), 0.0, dim);
                    p.rect_stroke(sel, 0.0, Stroke::new(2.0, accent), StrokeKind::Outside);
                    let (w, h) = ((sel.width() / scale).round() as i32, (sel.height() / scale).round() as i32);
                    let label = match mode {
                        ShotMode::Text => format!("Texte · {w} × {h} px"),
                        ShotMode::Video => format!("Vidéo · {w} × {h} px"),
                        ShotMode::Image => format!("{w} × {h} px"),
                    };
                    let at = if sel.min.y > img.min.y + 24.0 { sel.left_top() + vec2(0.0, -6.0) } else { sel.left_bottom() + vec2(0.0, 22.0) };
                    let galley = p.layout_no_wrap(label, FontId::proportional(13.0), Color32::WHITE);
                    let bg = Rect::from_min_size(at - vec2(0.0, galley.size().y + 2.0), galley.size() + vec2(10.0, 4.0));
                    p.rect_filled(bg, 4.0, Color32::from_black_alpha(190));
                    p.galley(bg.min + vec2(5.0, 2.0), galley, Color32::WHITE);
                }
                None => {
                    p.rect_filled(img, 0.0, dim);
                }
            }
            if resp.drag_stopped() {
                if let Some((a, b)) = st.drag {
                    let sel = Rect::from_two_pos(a, b);
                    if sel.width() / scale >= 8.0 && sel.height() / scale >= 8.0 {
                        let px = |v: f32, o: usize, max: usize| ((o as f32 + v / scale).round().max(0.0) as usize).min(max);
                        let x0 = px(sel.min.x - img.min.x, vx, st.grab.w);
                        let y0 = px(sel.min.y - img.min.y, vy, st.grab.h);
                        let x1 = px(sel.max.x - img.min.x, vx, st.grab.w);
                        let y1 = px(sel.max.y - img.min.y, vy, st.grab.h);
                        outcome = Outcome::Take([x0, y0, x1, y1]);
                    }
                }
                st.drag = None;
            }

            // barre : mode, choix de l'écran, boutons
            egui::Area::new(egui::Id::new("shot_bar")).order(egui::Order::Foreground).anchor(Align2::CENTER_TOP, vec2(0.0, 14.0)).show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut mode, ShotMode::Image, "🖼 Image").on_hover_text("La zone est insérée comme image");
                        ui.selectable_value(&mut mode, ShotMode::Text, "🔤 Texte").on_hover_text(
                            "Extraire le texte de la zone (reconnaissance de texte de Windows) :\nil est inséré sur l'ardoise et copié dans le presse-papiers",
                        );
                        ui.selectable_value(&mut mode, ShotMode::Video, "⏺ Vidéo").on_hover_text(
                            "Filmer la zone en MP4 (avec votre voix) pour expliquer à un client.\nF9 pour arrêter ; la vidéo est enregistrée dans Vidéos\\Ardoise et posée sur l'ardoise.",
                        );
                        if mode == ShotMode::Video {
                            ui.checkbox(&mut mic, "🎤 Micro").on_hover_text("Enregistrer votre voix avec le micro par défaut de Windows");
                            if ui.button("Filmer l'ardoise").on_hover_text("Filmer directement la zone de dessin d'Ardoise (F9)").clicked() {
                                outcome = Outcome::Board;
                            }
                        }
                        ui.separator();
                        if n_mon > 1 {
                            for i in 0..n_mon {
                                let lbl = if i == st.grab.primary { format!("🖥 Écran {} (principal)", i + 1) } else { format!("🖥 Écran {}", i + 1) };
                                if ui.add(egui::Button::selectable(st.view == Some(i), lbl)).clicked() && st.view != Some(i) {
                                    st.view = Some(i);
                                    st.drag = None;
                                }
                            }
                            if ui.add(egui::Button::selectable(st.view.is_none(), "Tous")).on_hover_text("Afficher tous les écrans").clicked() && st.view.is_some() {
                                st.view = None;
                                st.drag = None;
                            }
                            ui.separator();
                        }
                        let whole = if n_mon > 1 && st.view.is_some() { "Écran entier" } else if n_mon > 1 { "Tout prendre" } else { "Écran entier" };
                        if ui.button(whole).clicked() {
                            let [x, y, w, h] = st.view_px();
                            outcome = Outcome::Take([x, y, x + w, y + h]);
                        }
                        if ui.button("✖ Annuler (Échap)").clicked() {
                            outcome = Outcome::Cancel;
                        }
                    });
                    let hint = match mode {
                        ShotMode::Image => "Tracez la zone à capturer : elle est insérée automatiquement.",
                        ShotMode::Text => "Tracez la zone contenant le texte : il est inséré et copié.",
                        ShotMode::Video => "Tracez la zone à filmer (ou « Écran entier ») : l'enregistrement démarre 3 s après. F9 pour arrêter.",
                    };
                    let hint = if n_mon > 1 { format!("{hint}  Tab : écran suivant") } else { hint.to_string() };
                    ui.label(egui::RichText::new(hint).weak().small());
                });
            });
            let (esc, tab) = ui.ctx().input(|i| (i.key_pressed(egui::Key::Escape), i.key_pressed(egui::Key::Tab)));
            if esc {
                outcome = Outcome::Cancel;
            }
            if tab && n_mon > 1 {
                // écran 1 → 2 → … → tous → 1
                st.view = match st.view {
                    Some(i) if i + 1 < n_mon => Some(i + 1),
                    Some(_) => None,
                    None => Some(0),
                };
                st.drag = None;
            }
        });
        self.shot_mode = mode;
        self.rec_mic = mic;

        match outcome {
            Outcome::None => {
                self.shot = ShotState::Select(st);
                self.ctx.request_repaint();
            }
            Outcome::Cancel => {
                self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                self.toast("Capture annulée");
            }
            Outcome::Board => {
                self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                self.start_board_recording();
            }
            Outcome::Take(r) => {
                self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                if mode == ShotMode::Video {
                    let (ox, oy) = st.grab.origin;
                    let rect = [ox + r[0] as i32, oy + r[1] as i32, (r[2] - r[0]) as i32, (r[3] - r[1]) as i32];
                    let now = self.ctx.input(|i| i.time);
                    self.rec = RecState::Countdown { until: now + 3.0, target: RecTarget::Zone(rect) };
                } else if ocr {
                    let (w, h, rgba) = crop(&st.grab, r);
                    let at = self.view_world().center();
                    self.spawn_ocr(w, h, rgba, at);
                } else {
                    self.insert_capture(&st.grab, r);
                }
            }
        }
    }

    /// Découpe la zone choisie et l'insère comme image au centre de la vue.
    fn insert_capture(&mut self, g: &ScreenGrab, r: [usize; 4]) {
        let (w, h, rgba) = crop(g, r);
        if w == 0 || h == 0 {
            return;
        }
        let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|px| [px[0], px[1], px[2]]).collect();
        let mut png = Vec::new();
        {
            use image::codecs::png::{CompressionType, FilterType, PngEncoder};
            use image::ImageEncoder;
            let enc = PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Adaptive);
            if enc.write_image(&rgb, w as u32, h as u32, image::ExtendedColorType::Rgb8).is_err() {
                self.toast("Capture impossible : encodage de l'image");
                return;
            }
        }
        let color = ColorImage::from_rgba_unmultiplied([w, h], &rgba);
        self.checkpoint();
        let at = self.view_world().center();
        if let Some(id) = self.add_image_bytes(png, Some(color), at) {
            self.selection = vec![id];
            self.tool = Tool::Select;
            self.toast(format!("Capture insérée ({w} × {h} px)"));
        }
    }

    // ------------------------------------------------------------ texte (OCR)

    /// Lance la reconnaissance de texte dans un thread ; le résultat arrive par `Job::Ocr`.
    pub fn spawn_ocr(&mut self, w: usize, h: usize, rgba: Vec<u8>, at: Pos2) {
        if w < 4 || h < 4 {
            return;
        }
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let doc = self.doc_uid;
        self.toast("Lecture du texte…");
        std::thread::spawn(move || {
            let res = crate::platform::ocr(w, h, &rgba);
            let _ = tx.send(Job::Ocr { doc, at, res });
            ctx.request_repaint();
        });
    }

    /// Bouton « Extraire le texte » d'une image de l'ardoise (tient compte du rognage).
    pub fn ocr_image(&mut self, id: u64) {
        let Some(it) = self.item(id).cloned() else { return };
        let Kind::Image { asset, uv, .. } = it.kind else { return };
        let Some(img) = self.asset_rgba_pub(asset) else {
            self.toast("Image pas encore chargée");
            return;
        };
        let (iw, ih) = (img.width() as f32, img.height() as f32);
        let x0 = (uv.min.x * iw).round().max(0.0) as u32;
        let y0 = (uv.min.y * ih).round().max(0.0) as u32;
        let x1 = ((uv.max.x * iw).round() as u32).min(img.width());
        let y1 = ((uv.max.y * ih).round() as u32).min(img.height());
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let sub = image::imageops::crop_imm(&img, x0, y0, x1 - x0, y1 - y0).to_image();
        let (w, h) = (sub.width() as usize, sub.height() as usize);
        let at = pos2(it.rect.max.x + 24.0 / self.zoom, it.rect.min.y + 10.0 / self.zoom);
        self.spawn_ocr(w, h, sub.into_raw(), at);
    }

    /// Résultat de l'OCR : copie dans le presse-papiers + texte sur l'ardoise.
    pub fn on_ocr(&mut self, doc: u64, at: Pos2, res: Result<String, String>) {
        let text = match res {
            Ok(t) => t.trim().to_string(),
            Err(e) => {
                self.toast(format!("Reconnaissance de texte impossible : {e}"));
                return;
            }
        };
        if text.is_empty() {
            self.toast("Aucun texte reconnu dans cette zone");
            return;
        }
        self.set_clipboard_text(&text);
        let lines = text.lines().count();
        if doc == self.doc_uid {
            let id = self.insert_text_block(&text, at);
            self.selection = vec![id];
            self.tool = Tool::Select;
        }
        self.toast(format!("Texte reconnu ({lines} ligne{}) : inséré et copié", if lines > 1 { "s" } else { "" }));
    }
}

/// Découpe une zone de la capture (RGBA).
fn crop(g: &ScreenGrab, r: [usize; 4]) -> (usize, usize, Vec<u8>) {
    let [x0, y0, x1, y1] = r;
    let (x1, y1) = (x1.min(g.w), y1.min(g.h));
    let (w, h) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in y0..y0 + h {
        rgba.extend_from_slice(&g.rgba[(y * g.w + x0) * 4..(y * g.w + x1) * 4]);
    }
    (w, h, rgba)
}

// ====================================================================== vidéo

impl App {
    /// Bouton « Filmer l'ardoise » / F9 : filme la zone de dessin, sans réduire Ardoise.
    /// Pendant l'enregistrement, ses panneaux restent figés : la zone filmée ne bouge pas.
    pub fn start_board_recording(&mut self) {
        match &self.rec {
            RecState::Idle => {}
            RecState::Recording { ctl, .. } => {
                // le même bouton arrête
                let _ = ctl.stop.compare_exchange(0, 1, Ordering::Relaxed, Ordering::Relaxed);
                return;
            }
            _ => return,
        }
        if !self.shot.is_idle() {
            return;
        }
        self.stop_edit();
        self.rec_layout = Some(RecLayout { library: self.show_library, layers: self.show_layers });
        let now = self.ctx.input(|i| i.time);
        self.rec = RecState::Countdown { until: now + 3.0, target: RecTarget::Board };
    }

    /// Zone de dessin en pixels de l'écran.
    fn board_rect_px(&self) -> Option<[i32; 4]> {
        let inner = self.ctx.input(|i| i.viewport().inner_rect)?;
        let ppp = self.ctx.pixels_per_point();
        let r = self.canvas.translate(inner.min.to_vec2());
        Some([
            (r.min.x * ppp).round() as i32,
            (r.min.y * ppp).round() as i32,
            (r.width() * ppp).round() as i32,
            (r.height() * ppp).round() as i32,
        ])
    }

    /// Les panneaux à afficher (figés pendant l'enregistrement de l'ardoise).
    pub fn panels_visible(&self) -> (bool, bool, bool) {
        match self.rec_layout {
            Some(l) => (l.library, l.layers, true),
            None => (self.show_library, self.show_layers, self.show_props && (!self.selection.is_empty() || self.tool.is_drawing())),
        }
    }
    /// Barre d'enregistrement (compte à rebours, chrono, pause, arrêt), au-dessus de tout.
    pub fn rec_bar(&mut self, ctx: &egui::Context) {
        if matches!(self.rec, RecState::Idle) {
            return;
        }
        let now = ctx.input(|i| i.time);
        // F9 dans Ardoise (si le raccourci global n'a pas pu être enregistré) / Échap pendant le décompte
        let (f9, esc) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::F9), i.key_pressed(egui::Key::Escape)));
        let mut start_now = false;
        let mut cancel = false;
        let mut stop = f9;
        let red = Color32::from_rgb(220, 38, 38);

        egui::Area::new(egui::Id::new("rec_bar")).order(egui::Order::Foreground).anchor(Align2::CENTER_TOP, vec2(0.0, 3.0)).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).inner_margin(egui::Margin::symmetric(10, 5)).show(ui, |ui| {
                let mut mic = self.rec_mic;
                ui.horizontal(|ui| match &self.rec {
                    RecState::Countdown { until, target } => {
                        let left = (until - now).ceil().max(1.0) as i32;
                        ui.label(egui::RichText::new("⏺").color(red));
                        match target {
                            RecTarget::Zone(rect) => ui.label(format!("L'enregistrement démarre dans {left} s  ·  zone {} × {}", rect[2], rect[3])),
                            RecTarget::Board => ui.label(format!("Enregistrement de l'ardoise dans {left} s")),
                        };
                        ui.checkbox(&mut mic, "🎤 Micro");
                        if ui.button("Démarrer").clicked() {
                            start_now = true;
                        }
                        if ui.button("Annuler").clicked() {
                            cancel = true;
                        }
                    }
                    RecState::Recording { ctl, .. } => {
                        let ms = ctl.millis.load(Ordering::Relaxed);
                        let paused = ctl.paused.load(Ordering::Relaxed);
                        let blink = paused || (now * 2.0) as i64 % 2 == 0;
                        let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        if blink {
                            ui.painter().circle_filled(r.center(), 6.0, if paused { Color32::GRAY } else { red });
                        }
                        let t = format!("{:02}:{:02}", ms / 60_000, (ms / 1000) % 60);
                        ui.label(egui::RichText::new(if paused { format!("PAUSE {t}") } else { format!("REC {t}") }).strong().monospace());
                        match ctl.mic.load(Ordering::Relaxed) {
                            1 => {
                                // niveau du micro
                                let lvl = (ctl.level.load(Ordering::Relaxed) as f32 / 1000.0).clamp(0.0, 1.0);
                                ui.label("🎤").on_hover_text("Niveau du micro : il doit bouger quand vous parlez");
                                let (r, _) = ui.allocate_exact_size(vec2(46.0, 8.0), Sense::hover());
                                ui.painter().rect_filled(r, 3.0, ui.visuals().extreme_bg_color);
                                let mut f = r;
                                f.set_width(r.width() * lvl.sqrt());
                                ui.painter().rect_filled(f, 3.0, Color32::from_rgb(46, 160, 67));
                            }
                            2 => {
                                ui.label(egui::RichText::new("🎤 ✖").color(Color32::GRAY)).on_hover_text("Micro indisponible : la vidéo est enregistrée sans le son");
                            }
                            _ => {}
                        }
                        if ui.button(if paused { "▶ Reprendre" } else { "⏸ Pause" }).clicked() {
                            ctl.paused.store(!paused, Ordering::Relaxed);
                        }
                        let tip = if ctl.hotkey.load(Ordering::Relaxed) { "Arrêter et enregistrer (F9, fonctionne aussi depuis une autre application)" } else { "Arrêter et enregistrer" };
                        if ui.add(egui::Button::new(egui::RichText::new("⏹ Arrêter (F9)").color(Color32::WHITE)).fill(red)).on_hover_text(tip).clicked() {
                            stop = true;
                        }
                        if ui.button("✖").on_hover_text("Annuler : la vidéo n'est pas gardée").clicked() {
                            cancel = true;
                        }
                    }
                    RecState::Saving => {
                        ui.spinner();
                        ui.label("Enregistrement de la vidéo…");
                    }
                    RecState::Idle => {}
                });
                self.rec_mic = mic;
            });
        });

        match &self.rec {
            RecState::Countdown { until, target } => {
                let target = *target;
                if cancel || esc {
                    self.rec = RecState::Idle;
                    self.rec_layout = None;
                    self.toast("Enregistrement annulé");
                } else if start_now || now >= *until {
                    self.begin_recording(target);
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
            }
            RecState::Recording { ctl, board } => {
                if *board {
                    if let Some([x, y, _, _]) = self.board_rect_px() {
                        ctl.origin[0].store(x, Ordering::Relaxed);
                        ctl.origin[1].store(y, Ordering::Relaxed);
                    }
                }
                if cancel {
                    ctl.stop.store(2, Ordering::Relaxed);
                } else if stop {
                    let _ = ctl.stop.compare_exchange(0, 1, Ordering::Relaxed, Ordering::Relaxed);
                }
                if ctl.stopping() != 0 {
                    self.rec = RecState::Saving;
                }
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            _ => ctx.request_repaint_after(std::time::Duration::from_millis(200)),
        }
    }

    fn begin_recording(&mut self, target: RecTarget) {
        let (rect, board) = match target {
            RecTarget::Zone(r) => (r, false),
            RecTarget::Board => match self.board_rect_px() {
                Some(r) => (r, true),
                None => {
                    self.rec = RecState::Idle;
                    self.rec_layout = None;
                    self.toast("Enregistrement impossible : position de la fenêtre inconnue");
                    return;
                }
            },
        };
        let ctl = Arc::new(RecCtl::default());
        if board {
            ctl.follow.store(true, Ordering::Relaxed);
            ctl.origin[0].store(rect[0], Ordering::Relaxed);
            ctl.origin[1].store(rect[1], Ordering::Relaxed);
        }
        let opts = RecOptions { rect, mic: self.rec_mic, path: crate::video::new_video_path() };
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        crate::video::start(opts, ctl.clone(), move |res| {
            let _ = tx.send(Job::RecDone(res));
            ctx.request_repaint();
        });
        self.rec = RecState::Recording { ctl, board };
    }

    /// Vidéo terminée : elle est posée sur l'ardoise (double-clic pour la lire).
    pub fn on_rec_done(&mut self, res: Result<Option<PathBuf>, String>) {
        self.rec = RecState::Idle;
        self.rec_layout = None;
        match res {
            Ok(Some(path)) => {
                let at = self.view_world().center();
                self.checkpoint();
                self.add_paths(vec![path.clone()], at);
                let dir = path.parent().map(|d| d.display().to_string()).unwrap_or_default();
                self.toast(format!("Vidéo enregistrée dans {dir} : double-cliquez dessus pour la lire"));
            }
            Ok(None) => self.toast("Enregistrement annulé"),
            Err(e) => self.toast(format!("Enregistrement vidéo impossible : {e}")),
        }
    }
}
