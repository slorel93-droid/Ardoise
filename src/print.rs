//! Aperçu avant impression et impression à l'échelle (1:50, 1:100…).
//!
//! Pendant que la fenêtre « Imprimer » est ouverte, la feuille apparaît sur
//! l'ardoise comme un cadre : ce qui est dedans sera imprimé. À l'échelle, le
//! cadre a la taille réelle de la feuille rapportée au dessin DWG (on le fait
//! glisser pour choisir la partie à imprimer) ; en « Ajuster à la page », il
//! entoure le contenu choisi.

use crate::app::*;
use crate::cad_board::cad_scale;
use crate::model::*;
use egui::{pos2, vec2, Color32, FontId, Painter, Pos2, Rect, Stroke, Ui};

/// Formats de papier (nom, largeur, hauteur en mm, en portrait).
pub const PAPERS: [(&str, f32, f32); 7] = [
    ("A4", 210.0, 297.0),
    ("A3", 297.0, 420.0),
    ("A2", 420.0, 594.0),
    ("A1", 594.0, 841.0),
    ("A0", 841.0, 1189.0),
    ("Letter", 215.9, 279.4),
    ("Tabloid", 279.4, 431.8),
];

/// Échelles proposées (1:N).
pub const SCALES: [f32; 16] = [1.0, 2.0, 5.0, 10.0, 20.0, 25.0, 50.0, 75.0, 100.0, 200.0, 250.0, 500.0, 1000.0, 2000.0, 2500.0, 5000.0];

/// Marge laissée sur chaque bord de la feuille (zone non imprimable des imprimantes).
pub const MARGIN_MM: f32 = 5.0;

/// Millimètres dans une unité de dessin (unité vide : on suppose le millimètre).
pub fn unit_mm(u: &str) -> f32 {
    match u {
        "cm" => 10.0,
        "dm" => 100.0,
        "m" => 1000.0,
        "km" => 1_000_000.0,
        "in" => 25.4,
        "ft" => 304.8,
        _ => 1.0,
    }
}

/// Réglages de mise en page de la fenêtre « Imprimer ».
#[derive(Clone, Debug)]
pub struct PageSetup {
    pub paper: usize,
    pub landscape: bool,
    /// Ajuster à la page (pas d'échelle).
    pub fit: bool,
    /// Échelle 1:`denom`.
    pub denom: f32,
    /// Centre de la feuille sur l'ardoise (impression à l'échelle).
    pub center: Pos2,
    /// Millimètres réels par unité d'ardoise (donné par le dessin DWG de référence).
    pub mm_per_unit: Option<f32>,
    /// Ce qui donne l'échelle (nom du DWG), pour l'afficher.
    pub reference: String,
    /// Vue de l'ardoise avant l'aperçu (rétablie à la fermeture).
    pub saved_view: Option<(Pos2, f32)>,
    /// Recadrer la vue sur la feuille à la prochaine image.
    pub refit: bool,
    /// Glissé du cadre en cours : point de départ (monde) et centre d'origine.
    pub drag: Option<(Pos2, Pos2)>,
}

impl Default for PageSetup {
    fn default() -> Self {
        PageSetup {
            paper: 0,
            landscape: true,
            fit: true,
            denom: 100.0,
            center: Pos2::ZERO,
            mm_per_unit: None,
            reference: String::new(),
            saved_view: None,
            refit: false,
            drag: None,
        }
    }
}

impl PageSetup {
    /// Taille de la feuille en mm, orientée.
    pub fn paper_mm(&self) -> (f32, f32) {
        let (_, w, h) = PAPERS[self.paper.min(PAPERS.len() - 1)];
        if self.landscape { (h, w) } else { (w, h) }
    }

    /// Zone imprimée en mm (feuille moins les marges).
    pub fn printable_mm(&self) -> (f32, f32) {
        let (w, h) = self.paper_mm();
        (w - 2.0 * MARGIN_MM, h - 2.0 * MARGIN_MM)
    }

    /// Impression à l'échelle effective (un dessin de référence existe).
    pub fn scaled(&self) -> bool {
        !self.fit && self.mm_per_unit.is_some()
    }
}

impl OutputDialog {
    pub fn new(print: bool, scope: u8, white: bool, high: bool) -> Self {
        OutputDialog { print, scope, white, high, page: PageSetup::default() }
    }
}

impl App {
    /// La fenêtre « Imprimer » est ouverte : l'ardoise montre la feuille.
    pub fn print_preview_active(&self) -> bool {
        self.output_dialog.as_ref().is_some_and(|d| d.print)
    }

    /// Cadre la vue sur la feuille, à gauche de la fenêtre Imprimer (posée à droite).
    fn zoom_to_sheet(&mut self, sheet: Rect) {
        let mut area = self.canvas.shrink(40.0);
        // la fenêtre Imprimer occupe ~360 points à droite de l'écran
        let right = self.ctx.content_rect().max.x - 380.0;
        if right - area.min.x > 300.0 {
            area.max.x = area.max.x.min(right);
        }
        area.min.y += 40.0; // bandeau du haut
        let z = (area.width() / sheet.width().max(1e-6)).min(area.height() / sheet.height().max(1e-6));
        self.zoom = z.clamp(crate::app::MIN_ZOOM, crate::app::MAX_ZOOM);
        self.offset = sheet.center() - (area.center() - self.canvas.min) / self.zoom;
    }

    /// Dessin DWG qui donne l'échelle de la zone : le sélectionné, sinon celui qui
    /// couvre le plus la zone, sinon le cadre d'un dessin décomposé.
    pub fn print_reference(&self, region: Rect) -> Option<(f32, String)> {
        let cad = |it: &&Item| matches!(it.kind, Kind::Cad { .. }) && !it.hidden;
        let pick = self
            .items
            .iter()
            .filter(cad)
            .find(|it| self.selection.contains(&it.id))
            .or_else(|| {
                self.items
                    .iter()
                    .filter(cad)
                    .map(|it| (it, it.aabb().intersect(region)))
                    .filter(|(_, r)| r.is_positive())
                    .max_by(|a, b| a.1.area().total_cmp(&b.1.area()))
                    .map(|(it, _)| it)
            });
        if let Some(it) = pick {
            let Kind::Cad { unit, name, .. } = &it.kind else { unreachable!() };
            return Some((cad_scale(it) * unit_mm(unit), name.clone()));
        }
        self.cad_frame.as_ref().map(|f| (f.scale as f32 * unit_mm(&f.unit), "dessin décomposé".to_string()))
    }

    /// Prépare l'aperçu : échelle, orientation et feuille choisies pour que le contenu tienne.
    pub fn init_print(&mut self, d: &mut OutputDialog) {
        let p = &mut d.page;
        p.saved_view = Some((self.offset, self.zoom));
        p.refit = true;
        let Some(region) = self.output_region(d.scope) else { return };
        p.center = region.center();
        p.landscape = region.width() >= region.height();
        match self.print_reference(region) {
            Some((k, name)) => {
                p.mm_per_unit = Some(k);
                p.reference = name;
                p.fit = false;
                // plus petite échelle normalisée où tout tient sur la feuille
                let (pw, ph) = p.printable_mm();
                let need = (region.width() * k / pw).max(region.height() * k / ph);
                p.denom = SCALES.iter().copied().find(|s| *s >= need).unwrap_or_else(|| need.ceil());
            }
            None => {
                p.mm_per_unit = None;
                p.reference.clear();
                p.fit = true;
            }
        }
    }

    /// Partie de l'ardoise imprimée (= zone imprimable de la feuille).
    pub fn print_frame(&self, d: &OutputDialog) -> Option<Rect> {
        let p = &d.page;
        let (pw, ph) = p.printable_mm();
        if let (false, Some(k)) = (p.fit, p.mm_per_unit) {
            let s = p.denom / k;
            return Some(Rect::from_center_size(p.center, vec2(pw * s, ph * s)));
        }
        let r = self.output_region(d.scope)?;
        let a = pw / ph;
        let (w, h) = if r.width() / r.height().max(1e-6) > a { (r.width(), r.width() / a) } else { (r.height() * a, r.height()) };
        Some(Rect::from_center_size(r.center(), vec2(w, h)))
    }

    /// Échelle obtenue (1:N) quand on ajuste à la page.
    fn fit_denom(&self, d: &OutputDialog) -> Option<f32> {
        let k = d.page.mm_per_unit?;
        let f = self.print_frame(d)?;
        Some(f.width() * k / d.page.printable_mm().0)
    }

    /// Glisser sur l'ardoise pendant l'aperçu : déplace la feuille.
    pub fn print_preview_input(&mut self, ui: &Ui, resp: &egui::Response) {
        let Some(d) = self.output_dialog.as_ref() else { return };
        if !d.page.scaled() {
            return;
        }
        let frame = self.print_frame(d);
        let p = ui.input(|i| i.pointer.interact_pos());
        let mut page = d.page.clone();
        if let Some(pos) = ui.input(|i| i.pointer.hover_pos()) {
            if frame.is_some_and(|f| f.contains(self.to_world(pos))) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Move);
            }
        }
        if resp.drag_started_by(egui::PointerButton::Primary) {
            if let Some(o) = ui.input(|i| i.pointer.press_origin()).or(p) {
                page.drag = Some((self.to_world(o), page.center));
            }
        }
        if resp.dragged_by(egui::PointerButton::Primary) {
            if let (Some((a, c0)), Some(p)) = (page.drag, p) {
                page.center = c0 + (self.to_world(p) - a);
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
        }
        if resp.drag_stopped() {
            page.drag = None;
        }
        if let Some(d) = self.output_dialog.as_mut() {
            d.page = page;
        }
    }

    /// Dessine la feuille sur l'ardoise et assombrit ce qui ne sera pas imprimé.
    pub fn paint_print_preview(&mut self, painter: &Painter) {
        let Some(d) = self.output_dialog.as_ref().filter(|d| d.print) else { return };
        let Some(frame) = self.print_frame(d) else { return };
        let (pw, ph) = d.page.printable_mm();
        let (fw, fh) = d.page.paper_mm();
        // la feuille entière (marges comprises), autour de la zone imprimée
        let mm = frame.width() / pw;
        let sheet = frame.expand2(vec2((fw - pw) / 2.0 * mm, (fh - ph) / 2.0 * mm));
        let refit = d.page.refit;
        let label = {
            let name = PAPERS[d.page.paper].0;
            let orient = if d.page.landscape { "paysage" } else { "portrait" };
            let scale = if d.page.scaled() {
                format!("échelle 1:{}", fmt_denom(d.page.denom))
            } else {
                match self.fit_denom(d) {
                    Some(n) => format!("ajusté à la page (≈ 1:{})", fmt_denom(n)),
                    None => "ajusté à la page".to_string(),
                }
            };
            let hint = if d.page.scaled() { "  ·  glissez pour placer la feuille" } else { "" };
            format!("{name} {orient}  ·  {scale}{hint}")
        };
        if refit {
            self.zoom_to_sheet(sheet);
            if let Some(d) = self.output_dialog.as_mut() {
                d.page.refit = false;
            }
            self.ctx.request_repaint();
        }
        let s = self.rect_to_screen(sheet);
        let f = self.rect_to_screen(frame);
        let c = self.canvas;
        let dim = Color32::from_black_alpha(if self.dark { 150 } else { 95 });
        for r in [
            Rect::from_min_max(c.min, pos2(c.max.x, f.min.y)),
            Rect::from_min_max(pos2(c.min.x, f.max.y), c.max),
            Rect::from_min_max(pos2(c.min.x, f.min.y), pos2(f.min.x, f.max.y)),
            Rect::from_min_max(pos2(f.max.x, f.min.y), pos2(c.max.x, f.max.y)),
        ] {
            let r = r.intersect(c);
            if r.is_positive() {
                painter.rect_filled(r, 0.0, dim);
            }
        }
        let acc = Color32::from_rgb(37, 99, 235);
        painter.rect_stroke(s, 0.0, Stroke::new(1.5, Color32::WHITE), egui::StrokeKind::Outside);
        painter.rect_stroke(s, 0.0, Stroke::new(1.0, Color32::from_gray(90)), egui::StrokeKind::Inside);
        let dash = |a: Pos2, b: Pos2| painter.extend(egui::Shape::dashed_line(&[a, b], Stroke::new(1.5, acc), 8.0, 5.0));
        dash(f.left_top(), f.right_top());
        dash(f.right_top(), f.right_bottom());
        dash(f.right_bottom(), f.left_bottom());
        dash(f.left_bottom(), f.left_top());
        let g = painter.layout_no_wrap(label, FontId::proportional(14.0), Color32::WHITE);
        let top = pos2(c.center().x, c.top() + 22.0);
        let r = Rect::from_center_size(top, g.size() + vec2(24.0, 12.0));
        painter.rect_filled(r, 8.0, Color32::from_rgba_unmultiplied(30, 41, 59, 230));
        painter.galley(r.center() - g.size() / 2.0, g, Color32::WHITE);
    }

    /// Partie « Mise en page » de la fenêtre Imprimer (demande un recadrage de l'aperçu si un réglage change).
    pub fn page_setup_ui(&self, ui: &mut Ui, d: &mut OutputDialog) {
        let before = (d.page.paper, d.page.landscape, d.page.fit, d.page.denom, d.scope);
        ui.add_space(4.0);
        ui.label(egui::RichText::new("Mise en page").strong());
        egui::Grid::new("print_page").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            ui.label("Format");
            egui::ComboBox::from_id_salt("print_paper").selected_text(PAPERS[d.page.paper].0).show_ui(ui, |ui| {
                for (i, (n, w, h)) in PAPERS.iter().enumerate() {
                    ui.selectable_value(&mut d.page.paper, i, format!("{n}  ({w:.0} × {h:.0} mm)"));
                }
            });
            ui.end_row();
            ui.label("Orientation");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut d.page.landscape, false, "Portrait");
                ui.selectable_value(&mut d.page.landscape, true, "Paysage");
            });
            ui.end_row();
            ui.label("Échelle");
            ui.add_enabled_ui(d.page.mm_per_unit.is_some(), |ui| {
                ui.horizontal(|ui| {
                    let txt = if d.page.scaled() { format!("1:{}", fmt_denom(d.page.denom)) } else { "Ajuster à la page".to_string() };
                    egui::ComboBox::from_id_salt("print_scale").height(520.0).selected_text(txt).show_ui(ui, |ui| {
                        if ui.selectable_label(d.page.fit, "Ajuster à la page").clicked() {
                            d.page.fit = true;
                        }
                        for s in SCALES {
                            if ui.selectable_label(!d.page.fit && d.page.denom == s, format!("1:{}", fmt_denom(s))).clicked() {
                                if d.page.fit {
                                    // on part de ce qui était affiché dans la feuille
                                    if let Some(f) = self.print_frame(d) {
                                        d.page.center = f.center();
                                    }
                                }
                                d.page.fit = false;
                                d.page.denom = s;
                            }
                        }
                    });
                    if d.page.scaled() {
                        ui.label("1:");
                        ui.add(egui::DragValue::new(&mut d.page.denom).range(0.01..=100_000.0).speed(1.0).max_decimals(2));
                    }
                });
            });
            ui.end_row();
        });
        match (&d.page.mm_per_unit, d.page.fit) {
            (None, _) => {
                ui.label(egui::RichText::new("L'échelle s'active quand la zone imprimée contient un dessin DWG / DXF : ses cotes donnent les mesures réelles.").weak().small());
            }
            (Some(_), _) => {
                let (pw, ph) = d.page.printable_mm();
                let n = if d.page.scaled() { d.page.denom } else { self.fit_denom(d).unwrap_or(d.page.denom) };
                let real = |mm: f32| {
                    let m = mm * n / 1000.0;
                    if m >= 1.0 { format!("{m:.2} m") } else { format!("{:.0} mm", mm * n) }
                };
                ui.label(
                    egui::RichText::new(format!(
                        "Mesures réelles d'après « {} ».\nLa feuille couvre {} × {} du dessin.",
                        d.page.reference,
                        real(pw),
                        real(ph)
                    ))
                    .weak()
                    .small(),
                );
            }
        }
        let after = (d.page.paper, d.page.landscape, d.page.fit, d.page.denom, d.scope);
        if before != after {
            if before.4 != after.4 {
                if let Some(r) = self.output_region(d.scope) {
                    d.page.center = r.center();
                }
            }
            d.page.refit = true;
        }
    }
}

/// 1:100, 1:2.5…
pub fn fmt_denom(n: f32) -> String {
    if (n - n.round()).abs() < 0.005 { format!("{:.0}", n.round()) } else { format!("{n:.2}").trim_end_matches('0').trim_end_matches('.').to_string() }
}
