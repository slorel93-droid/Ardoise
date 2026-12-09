//! Dessins DWG / DXF sur l'ardoise : insertion, affichage, accrochage, cotes,
//! décomposition en éléments modifiables et export DWG / DXF.

use crate::app::*;
use crate::cad::{self, CadDrawing, Shape as CShape};
use crate::model::*;
use crate::platform;
use acadrust::entities::{BoundaryEdge, BoundaryPath, Circle, Ellipse, EntityType, Hatch, Line, LwPolyline, MText, PolylineEdge};
use acadrust::types::{Color as AcColor, Vector2, Vector3};
use acadrust::{CadDocument, Layer};
use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Stroke, Ui};
use std::path::Path;
use std::sync::Arc;

/// Calque des annotations ajoutées sur l'ardoise.
pub const LAYER_NOTES: &str = "ARDOISE";
/// Calque des cotes.
pub const LAYER_DIMS: &str = "ARDOISE_COTES";

/// Nombre maximal d'éléments créés par « Décomposer ».
const MAX_EXPLODE: usize = 20_000;

/// Unités du dessin par unité d'ardoise.
pub fn cad_scale(it: &Item) -> f32 {
    match &it.kind {
        Kind::Cad { size, .. } => size[0] / it.rect.width().max(1e-6),
        _ => 1.0,
    }
}

/// Décimales usuelles pour une unité.
pub fn default_decimals(unit: &str) -> u8 {
    match unit {
        "mm" | "" => 0,
        "cm" | "in" => 1,
        _ => 2,
    }
}

fn units_code(u: &str) -> i16 {
    match u {
        "in" => 1,
        "ft" => 2,
        "mm" => 4,
        "cm" => 5,
        "m" => 6,
        "km" => 7,
        "dm" => 14,
        _ => 0,
    }
}

/// Calque où se trouve vraiment `name` après les fusions.
pub fn merged_layer<'a>(merged: &'a [(String, String)], name: &'a str) -> &'a str {
    merged.iter().find(|(s, _)| s == name).map(|(_, t)| t.as_str()).unwrap_or(name)
}

/// Nom (après fusion) de chaque calque du dessin.
fn layer_names(d: &CadDrawing, merged: &[(String, String)]) -> Vec<String> {
    d.layers.iter().map(|l| merged_layer(merged, &l.name).to_string()).collect()
}

fn layer_visibility(d: &CadDrawing, hidden: &[String], merged: &[(String, String)]) -> Vec<bool> {
    d.layers.iter().map(|l| {
        let n = merged_layer(merged, &l.name);
        !hidden.iter().any(|h| h == n)
    }).collect()
}

impl App {
    // ------------------------------------------------------------ insertion

    /// Ajoute un dessin DWG / DXF centré sur `at`.
    pub fn add_cad_bytes(&mut self, bytes: Vec<u8>, name: String, at: Pos2) -> Result<u64, String> {
        let (key, d) = cad::load_now(&bytes)?;
        let asset = self.new_id();
        self.assets.insert(asset, Asset { bytes: Arc::new(bytes), tex: None, size: [1, 1], failed: true });
        // occupe ~80 % de la vue
        let view = self.view_world();
        let k = (view.width() * 0.8 / d.size.x).min(view.height() * 0.8 / d.size.y);
        let rect = Rect::from_center_size(at, d.size * k);
        // calques éteints ou gelés dans le fichier : masqués au départ
        let hidden_layers = d.layers.iter().filter(|l| l.off).map(|l| l.name.clone()).collect();
        let id = self.push_item(
            rect,
            Kind::Cad { asset, key, name, size: [d.size.x, d.size.y], unit: d.units.clone(), hidden_layers, mono: false, line_px: 1.0, edited: vec![], merged: vec![] },
        );
        if d.truncated {
            self.toast("Dessin très chargé : seule une partie est affichée.");
        }
        Ok(id)
    }

    pub fn add_cad_file(&mut self, path: &Path, at: Pos2) -> Option<u64> {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.toast(format!("Impossible de lire le fichier : {e}"));
                return None;
            }
        };
        match self.add_cad_bytes(bytes, platform::file_name(&path.to_string_lossy()), at) {
            Ok(id) => Some(id),
            Err(e) => {
                self.toast(e);
                None
            }
        }
    }

    /// Dessin converti d'un élément `Kind::Cad` (lance la conversion si besoin).
    pub fn cad_drawing(&self, it: &Item) -> Option<Arc<CadDrawing>> {
        let Kind::Cad { asset, key, .. } = &it.kind else { return None };
        cad::drawing(*key, self.assets.get(asset).map(|a| &a.bytes), &self.ctx)
    }

    // ------------------------------------------------------------ accrochage

    /// Point d'accrochage le plus proche de `w` (monde) : points des dessins CAO
    /// visibles, extrémités des lignes et des cotes. `exclude` = élément en cours de tracé.
    pub fn cad_snap(&self, w: Pos2, exclude: u64) -> Option<Pos2> {
        self.cad_snap_ex(w, &[exclude])
    }

    /// Comme `cad_snap`, en ignorant plusieurs éléments (ceux qu'on déplace).
    pub fn cad_snap_ex(&self, w: Pos2, exclude: &[u64]) -> Option<Pos2> {
        let tol_px = if crate::layout::is_touch(&self.ctx) { 18.0 } else { 10.0 };
        let tol = tol_px / self.zoom;
        let mut best: Option<(f32, Pos2)> = None;
        let mut consider = |p: Pos2| {
            let d = p.distance(w);
            if d <= tol && best.map_or(true, |(b, _)| d < b) {
                best = Some((d, p));
            }
        };
        for it in &self.items {
            if it.hidden || exclude.contains(&it.id) || !it.aabb().expand(tol).contains(w) {
                continue;
            }
            match &it.kind {
                Kind::Cad { hidden_layers, merged, .. } => {
                    let Some(d) = self.cad_drawing(it) else { continue };
                    let s = it.rect.width() / d.size.x.max(1e-9);
                    let local = (it.to_local(w) - it.rect.min) / s;
                    let vis = layer_visibility(&d, hidden_layers, merged);
                    if let Some(p) = cad::nearest_snap(&d, &vis, local.to_pos2(), tol / s) {
                        consider(it.to_world(it.rect.min + p.to_vec2() * s));
                    }
                }
                Kind::Arrow { a, b, .. } => {
                    consider(*a);
                    consider(*b);
                    consider(a.lerp(*b, 0.5));
                }
                Kind::Pen { points, .. } if points.len() > 1 => {
                    consider(points[0]);
                    consider(*points.last().unwrap());
                    // polylignes (dessin décomposé) : sommets et milieux des segments droits
                    if points.len() <= 400 {
                        for s in points.windows(2) {
                            consider(s[1]);
                            consider(s[0].lerp(s[1], 0.5));
                        }
                    }
                }
                Kind::Shape { shape, .. } => {
                    let r = it.rect;
                    consider(it.to_world(r.center()));
                    for p in [r.center_top(), r.center_bottom(), r.left_center(), r.right_center()] {
                        consider(it.to_world(p));
                    }
                    if !matches!(shape, ShapeKind::Ellipse) {
                        for p in it.corners() {
                            consider(p);
                        }
                    }
                }
                _ => {}
            }
        }
        best.map(|b| b.1)
    }

    /// Dessin CAO sous le point `w` (pour l'échelle des cotes).
    pub fn cad_under(&self, w: Pos2) -> Option<u64> {
        let mut found = None;
        for it in &self.items {
            if !it.hidden && matches!(it.kind, Kind::Cad { .. }) {
                if it.rect.contains(it.to_local(w)) {
                    found = Some(it.id);
                } else if found.is_none() {
                    found = Some(it.id);
                }
            }
        }
        found
    }

    /// Nouvelle cote de `a` à `b`.
    pub fn new_dim(&self, w: Pos2) -> Dim {
        let cad = self.cad_under(w);
        let unit = cad
            .and_then(|id| self.item(id))
            .and_then(|i| if let Kind::Cad { unit, .. } = &i.kind { Some(unit.clone()) } else { None })
            .unwrap_or_default();
        let (scale, unit) = match (&self.cad_frame, cad) {
            (Some(f), None) => (f.scale as f32, f.unit.clone()),
            _ => (1.0, unit),
        };
        Dim { cad, scale, decimals: default_decimals(&unit), unit, size: 13.0 / self.zoom }
    }

    /// Texte d'une cote : longueur réelle.
    pub fn dim_label(&self, a: Pos2, b: Pos2, d: &Dim) -> String {
        let (k, unit) = match d.cad.and_then(|id| self.item(id)) {
            Some(it @ Item { kind: Kind::Cad { unit, .. }, .. }) => (cad_scale(it), if d.unit.is_empty() { unit.clone() } else { d.unit.clone() }),
            _ => (d.scale, d.unit.clone()),
        };
        let len = a.distance(b) * k;
        let s = format!("{:.*}", d.decimals as usize, len).replace('.', ",");
        if unit.is_empty() { s } else { format!("{s} {unit}") }
    }

    /// Échelle réelle autour de `w` : unités réelles par unité d'ardoise et nom de l'unité.
    /// Dessin DWG sous le point, sinon repère d'un dessin décomposé, sinon pixels.
    pub fn real_scale_at(&self, w: Pos2) -> (f32, String) {
        if let Some(it) = self.cad_under(w).and_then(|id| self.item(id)) {
            if let Kind::Cad { unit, .. } = &it.kind {
                return (cad_scale(it), unit.clone());
            }
        }
        if let Some(f) = &self.cad_frame {
            return (f.scale as f32, f.unit.clone());
        }
        (1.0, "px".into())
    }

    /// Formate une longueur réelle (virgule décimale, unité).
    pub fn fmt_len(v: f32, unit: &str) -> String {
        let dec = if unit == "px" { 0 } else { default_decimals(unit) as usize };
        let s = format!("{:.*}", dec, v).replace('.', ",");
        if unit.is_empty() { s } else { format!("{s} {unit}") }
    }

    /// Largeur / hauteur exactes d'un élément (en unités réelles du dessin DWG).
    pub fn size_ui(&mut self, ui: &mut Ui, first: &Item) {
        if !first.rotates_as_box() || matches!(first.kind, Kind::Cad { .. } | Kind::Table { .. } | Kind::Text { .. }) {
            return;
        }
        let (k, unit) = self.real_scale_at(first.rect.center());
        let (mut w, mut h) = (first.rect.width() * k, first.rect.height() * k);
        let (w0, h0) = (w, h);
        ui.label(egui::RichText::new("Dimensions").strong()).on_hover_text(if unit == "px" {
            "En pixels de l'ardoise (insérez un DWG pour travailler en mm)".to_string()
        } else {
            format!("En {unit}, à l'échelle du dessin DWG")
        });
        let speed = (w0.max(h0) / 200.0).max(0.01) as f64;
        let dec = if unit == "px" { 0 } else { default_decimals(&unit).max(1) as usize };
        ui.horizontal(|ui| {
            ui.label("L");
            ui.add(egui::DragValue::new(&mut w).speed(speed).range(0.001..=1.0e9).max_decimals(dec).suffix(format!(" {unit}")));
            ui.label("H");
            ui.add(egui::DragValue::new(&mut h).speed(speed).range(0.001..=1.0e9).max_decimals(dec).suffix(format!(" {unit}")));
        });
        if (w - w0).abs() > 1e-6 || (h - h0).abs() > 1e-6 {
            let (nw, nh) = (w / k, h / k);
            let id = first.id;
            self.checkpoint_tag("size");
            if let Some(it) = self.item_mut(id) {
                let orig = it.clone();
                // coin haut-gauche fixe (élément droit) ; centre fixe s'il est tourné
                let r = if it.rotation == 0.0 {
                    Rect::from_min_size(orig.rect.min, vec2(nw, nh))
                } else {
                    Rect::from_center_size(orig.rect.center(), vec2(nw, nh))
                };
                it.resize_from(&orig, r);
            }
            self.mark_dirty();
        }
    }

    /// Dimensions affichées près du pointeur pendant qu'on trace un rectangle ou une ligne.
    pub fn paint_live_size(&self, painter: &Painter) {
        let Drag::Create { id, .. } = &self.drag else { return };
        let Some(it) = self.item(*id) else { return };
        let (k, unit) = self.real_scale_at(it.rect.center());
        let (txt, at) = match &it.kind {
            Kind::Shape { .. } => (format!("{} × {}", Self::fmt_len(it.rect.width() * k, &unit), Self::fmt_len(it.rect.height() * k, &unit)), self.to_screen(it.rect.max)),
            Kind::Arrow { a, b, dim: None, .. } => (Self::fmt_len(a.distance(*b) * k, &unit), self.to_screen(*b)),
            _ => return,
        };
        let g = painter.layout_no_wrap(txt, egui::FontId::proportional(13.0), Color32::WHITE);
        let r = Rect::from_min_size(at + vec2(12.0, 10.0), g.size() + vec2(12.0, 6.0));
        painter.rect_filled(r, 5.0, Color32::from_rgba_unmultiplied(30, 41, 59, 225));
        painter.galley(r.min + vec2(6.0, 3.0), g, Color32::WHITE);
    }

    // ------------------------------------------------------------ rendu

    /// Dessine un élément `Kind::Cad` (sans sa rotation, appliquée ensuite par le canevas).
    pub fn paint_cad(&self, painter: &Painter, it: &Item) {
        let Kind::Cad { hidden_layers, mono, line_px, edited, merged, .. } = &it.kind else { return };
        let sr = self.rect_to_screen(it.rect);
        let Some(d) = self.cad_drawing(it) else {
            let txt = match &it.kind {
                Kind::Cad { key, .. } => cad::failure(*key).unwrap_or_else(|| "Chargement du dessin…".into()),
                _ => String::new(),
            };
            painter.rect_stroke(sr, 2.0, Stroke::new(1.0, Color32::from_gray(140)), egui::StrokeKind::Inside);
            painter.text(sr.center(), egui::Align2::CENTER_CENTER, txt, egui::FontId::proportional(13.0), Color32::from_gray(130));
            return;
        };
        let s = it.rect.width() / d.size.x.max(1e-9);
        let k = s * self.zoom;
        // partie visible de l'écran, ramenée dans le repère du dessin
        let vw = Rect::from_min_max(self.to_world(self.canvas.min), self.to_world(self.canvas.max));
        let corners = [vw.left_top(), vw.right_top(), vw.right_bottom(), vw.left_bottom()].map(|p| (it.to_local(p) - it.rect.min) / s);
        let mut view = Rect::from_min_max(corners[0].to_pos2(), corners[0].to_pos2());
        for c in &corners[1..] {
            view.extend_with(c.to_pos2());
        }
        let vis = layer_visibility(&d, hidden_layers, merged);
        let origin = sr.min;
        let opts = cad::PaintOpts { visible: &vis, mono: *mono, ink: self.ink(INK), dark: self.dark, line_px: *line_px, px_per_unit: k, view, skip: edited };
        cad::paint(painter, &d, |p| origin + p.to_vec2() * k, &opts);
    }

    /// Dessine une cote (trait, flèches, traits de rappel, longueur).
    pub fn paint_dim(&self, painter: &Painter, a: Pos2, b: Pos2, color: Color32, width: f32, d: &Dim) {
        let (sa, sb) = (self.to_screen(a), self.to_screen(b));
        let c = self.ink(color);
        let w = (width * self.zoom).max(0.8);
        crate::canvas::paint_arrow(painter, sa, sb, c, w, Head::Arrow, Head::Arrow, false, (self.zoom).clamp(0.3, 1.0) * 0.8);
        let v = sb - sa;
        let len = v.length();
        if len < 1.0 {
            return;
        }
        let n = vec2(-v.y, v.x) / len;
        let tick = 7.0;
        for p in [sa, sb] {
            painter.line_segment([p - n * tick, p + n * tick], Stroke::new(w, c));
        }
        // texte au-dessus du trait, toujours lisible (jamais à l'envers)
        let mut ang = v.y.atan2(v.x);
        if ang > std::f32::consts::FRAC_PI_2 + 1e-3 || ang < -std::f32::consts::FRAC_PI_2 {
            ang += std::f32::consts::PI;
        }
        let label = self.dim_label(a, b, d);
        let px = (d.size * self.zoom).clamp(4.0, 200.0);
        let galley = painter.layout_no_wrap(label, egui::FontId::proportional(px), c);
        let gs = galley.size();
        let (sn, cs) = ang.sin_cos();
        let up = vec2(sn, -cs); // normale « vers le haut » du texte
        let mid = sa.lerp(sb, 0.5) + up * (gs.y * 0.5 + 3.0);
        let pos = mid - vec2(gs.x / 2.0 * cs - gs.y / 2.0 * sn, gs.x / 2.0 * sn + gs.y / 2.0 * cs);
        let bg = if self.dark { Color32::from_rgba_unmultiplied(30, 31, 36, 200) } else { Color32::from_rgba_unmultiplied(255, 255, 255, 200) };
        if ang.abs() < 1e-3 {
            painter.rect_filled(Rect::from_min_size(pos, gs).expand(1.0), 2.0, bg);
        }
        painter.add(egui::epaint::TextShape::new(pos, galley, c).with_angle(ang));
    }

    /// Petit carré sur le point d'accrochage CAO visé.
    pub fn paint_cad_hint(&self, painter: &Painter) {
        if let Some(p) = self.cad_hint {
            let s = self.to_screen(p);
            let c = Color32::from_rgb(16, 185, 129);
            painter.rect_stroke(Rect::from_center_size(s, vec2(11.0, 11.0)), 0.0, Stroke::new(2.0, c), egui::StrokeKind::Middle);
        }
    }

    // ------------------------------------------------------------ décomposer

    /// Rend modifiables les entités du dessin `id` : elles deviennent des lignes, traits,
    /// cercles et textes de l'ardoise (un nom de calque par élément). Avec `zone` (monde),
    /// seulement celles qui touchent la zone ; le reste du dessin reste tel quel.
    pub fn explode_cad(&mut self, id: u64, zone: Option<Rect>) {
        let Some(it) = self.item(id).cloned() else { return };
        let Kind::Cad { hidden_layers, mono, line_px, unit, edited, merged, .. } = &it.kind else { return };
        let Some(d) = self.cad_drawing(&it) else {
            self.toast("Le dessin n'est pas encore chargé.");
            return;
        };
        let vis = layer_visibility(&d, hidden_layers, merged);
        let lnames = layer_names(&d, merged);
        let s = it.rect.width() / d.size.x.max(1e-9);
        let to_w = |p: Pos2| it.to_world(it.rect.min + p.to_vec2() * s);
        // zone ramenée dans le repère du dessin
        let local_zone = zone.map(|z| {
            let c = [z.left_top(), z.right_top(), z.right_bottom(), z.left_bottom()].map(|p| ((it.to_local(p) - it.rect.min) / s).to_pos2());
            let mut r = Rect::from_min_max(c[0], c[0]);
            for q in &c[1..] {
                r.extend_with(*q);
            }
            r
        });
        let picked: Vec<usize> = (0..d.prims.len())
            .filter(|i| {
                let p = &d.prims[*i];
                vis[p.layer as usize] && edited.binary_search(&(*i as u32)).is_err() && local_zone.is_none_or(|z| z.intersects(p.bbox))
            })
            .collect();
        if picked.is_empty() {
            self.toast("Aucun élément du dessin dans cette zone.");
            return;
        }
        if picked.len() > MAX_EXPLODE {
            if zone.is_none() {
                // gros plan : on passe à la modification par zone
                self.cad_zone = Some(id);
                self.toast(format!("Plan très chargé ({} éléments) : encadrez la partie à modifier.", picked.len()));
            } else {
                self.toast(format!("Zone trop chargée ({} éléments, max {MAX_EXPLODE}) : encadrez une partie plus petite.", picked.len()));
            }
            return;
        }
        self.checkpoint();
        let width = *line_px / self.zoom;
        let mut new_items: Vec<Item> = Vec::with_capacity(picked.len());
        for &pi in &picked {
            let p = &d.prims[pi];
            let color = if *mono { INK } else { p.color.map(|c| cad::readable(c, self.dark)).unwrap_or(INK) };
            let lname = lnames[p.layer as usize].clone();
            let (rect, kind, rot) = match &p.shape {
                CShape::Poly { pts, closed } if pts.len() == 2 && !closed => {
                    let (a, b) = (to_w(pts[0]), to_w(pts[1]));
                    (Rect::from_two_pos(a, b), Kind::Arrow { a, b, color, width, start: Head::None, end: Head::None, dashed: false, route: Route::Straight, la: None, lb: None, na: None, nb: None, dim: None }, 0.0)
                }
                CShape::Poly { pts, closed } => {
                    let mut v: Vec<Pos2> = pts.iter().map(|q| to_w(*q)).collect();
                    if *closed {
                        v.push(v[0]);
                    }
                    (Rect::from_two_pos(v[0], v[0]), Kind::Pen { points: v, color, width }, 0.0)
                }
                CShape::Circle { c, r } => (
                    Rect::from_center_size(to_w(*c), egui::Vec2::splat(r * s * 2.0)),
                    Kind::Shape { shape: ShapeKind::Ellipse, stroke: color, fill: Color32::TRANSPARENT, width, dashed: false, text: String::new(), size: 14.0 / self.zoom, text_color: INK },
                    0.0,
                ),
                CShape::Text { p: at, h, rot, text, align } => {
                    let size = h * s / 0.72;
                    let lines = text.lines().count().max(1) as f32;
                    let wdt = text.lines().map(|l| l.chars().count()).max().unwrap_or(1) as f32 * size * 0.62 + 12.0;
                    let hgt = size * 1.25 * lines + 8.0;
                    // rectangle droit placé comme le texte d'origine, puis tourné autour de son centre
                    let anchor = it.rect.min + at.to_vec2() * s;
                    let dx = match align.0 {
                        1 => wdt / 2.0,
                        2 => wdt,
                        _ => 4.0,
                    };
                    let dy = match align.1 {
                        0 => hgt - 4.0 - size * 0.25,
                        1 => hgt / 2.0,
                        _ => 4.0,
                    };
                    let a = rot + it.rotation;
                    let (sn, cs) = a.sin_cos();
                    let tl = rotate_point(anchor, it.rect.center(), it.rotation) - vec2(dx * cs - dy * sn, dx * sn + dy * cs);
                    let center = tl + vec2((wdt / 2.0) * cs - (hgt / 2.0) * sn, (wdt / 2.0) * sn + (hgt / 2.0) * cs);
                    (
                        Rect::from_center_size(center, vec2(wdt, hgt)),
                        Kind::Text { text: text.clone(), size, color, bg: Color32::TRANSPARENT, bold: false, italic: false, underline: false, strike: false, align: align.0 },
                        norm_angle(a),
                    )
                }
            };
            let nid = self.new_id();
            let mut n = Item { id: nid, rect, kind, locked: false, group: None, hidden: false, name: Some(lname), rotation: rot, text_angle: 0.0, text_upright: false };
            n.refresh_bounds();
            new_items.push(n);
        }
        // repère CAO : l'export DWG / DXF garde les coordonnées d'origine
        if it.rotation == 0.0 {
            self.cad_frame = Some(CadFrame { origin: d.origin, at: [it.rect.min.x, it.rect.min.y], scale: (1.0 / s) as f64, unit: unit.clone() });
        }
        let remaining = d.prims.iter().enumerate().filter(|(i, p)| vis[p.layer as usize] && edited.binary_search(&(*i as u32)).is_err()).count() - picked.len();
        let n = new_items.len();
        let pos = self.idx(id).unwrap();
        if remaining == 0 && zone.is_none() {
            // tout le dessin est décomposé : il disparaît
            let k = 1.0 / s;
            let u = unit.clone();
            for o in self.items.iter_mut() {
                if let Kind::Arrow { dim: Some(dm), .. } = &mut o.kind {
                    if dm.cad == Some(id) {
                        dm.cad = None;
                        dm.scale = k;
                        if dm.unit.is_empty() {
                            dm.unit = u.clone();
                        }
                    }
                }
            }
            self.items.splice(pos..pos + 1, new_items);
        } else {
            // le dessin reste dessous, sans les entités devenues modifiables
            if let Some(Kind::Cad { edited, .. }) = self.item_mut(id).map(|i| &mut i.kind) {
                edited.extend(picked.iter().map(|i| *i as u32));
                edited.sort_unstable();
                edited.dedup();
            }
            self.items.splice(pos + 1..pos + 1, new_items);
        }
        self.selection.clear();
        self.mark_dirty();
        self.toast(format!("{n} éléments modifiables : cliquez-les un par un (ou encadrez-les) pour les déplacer, tourner, couper…"));
    }

    /// Mode « modifier une zone » : glisser un cadre sur le dessin.
    pub fn cad_zone_input(&mut self, ui: &egui::Ui, resp: &egui::Response) {
        let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if esc || resp.clicked_by(egui::PointerButton::Secondary) {
            self.cad_zone = None;
            self.cad_zone_drag = None;
            return;
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        let p = ui.input(|i| i.pointer.interact_pos());
        if resp.drag_started_by(egui::PointerButton::Primary) {
            let o = ui.input(|i| i.pointer.press_origin()).or(p);
            if let Some(o) = o {
                let w = self.to_world(o);
                self.cad_zone_drag = Some((w, w));
            }
        }
        if resp.dragged_by(egui::PointerButton::Primary) {
            if let (Some((a, _)), Some(p)) = (self.cad_zone_drag, p) {
                self.cad_zone_drag = Some((a, self.to_world(p)));
            }
        }
        if resp.drag_stopped() {
            if let (Some((a, b)), Some(id)) = (self.cad_zone_drag.take(), self.cad_zone) {
                let z = Rect::from_two_pos(a, b);
                if z.width() * self.zoom > 4.0 && z.height() * self.zoom > 4.0 {
                    self.cad_zone = None;
                    self.explode_cad(id, Some(z));
                }
            }
        }
    }

    pub fn paint_cad_zone(&self, painter: &Painter) {
        if self.cad_zone.is_none() {
            return;
        }
        let msg = "Encadrez la partie du dessin à modifier  ·  Échap / clic droit : annuler";
        let top = pos2(self.canvas.center().x, self.canvas.top() + 22.0);
        let g = painter.layout_no_wrap(msg.to_string(), egui::FontId::proportional(14.0), Color32::WHITE);
        let r = Rect::from_center_size(top, g.size() + vec2(24.0, 12.0));
        painter.rect_filled(r, 8.0, Color32::from_rgba_unmultiplied(30, 41, 59, 230));
        painter.galley(r.center() - g.size() / 2.0, g, Color32::WHITE);
        if let Some((a, b)) = self.cad_zone_drag {
            let sr = Rect::from_two_pos(self.to_screen(a), self.to_screen(b));
            let acc = Color32::from_rgb(37, 99, 235);
            painter.rect_filled(sr, 0.0, acc.gamma_multiply(0.08));
            painter.rect_stroke(sr, 0.0, Stroke::new(1.5, acc), egui::StrokeKind::Inside);
        }
    }

    // ------------------------------------------------------------ export

    /// Exporte l'ardoise (ou la sélection) en DWG ou DXF selon l'extension de `path`.
    pub fn export_cad(&mut self, path: &Path, only_selection: bool) {
        match self.build_cad_export(only_selection) {
            Ok((doc, skipped)) => {
                let dwg = platform::ext_of(path) == "dwg";
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if dwg {
                        acadrust::DwgWriter::write_to_file(path, &doc).map_err(|e| e.to_string())
                    } else {
                        acadrust::DxfWriter::new(&doc).write_to_file(path).map_err(|e| e.to_string())
                    }
                }));
                match r {
                    Ok(Ok(())) => {
                        let mut msg = format!("Exporté : {}", platform::file_name(&path.to_string_lossy()));
                        if skipped > 0 {
                            msg.push_str(&format!(" ({skipped} image(s), fichier(s) ou tableau(x) non exportés)"));
                        }
                        self.toast(msg);
                    }
                    Ok(Err(e)) => self.toast(format!("Export impossible : {e}")),
                    Err(_) => self.toast("Export impossible : erreur de la bibliothèque DWG."),
                }
            }
            Err(e) => self.toast(e),
        }
    }

    fn build_cad_export(&mut self, only_selection: bool) -> Result<(CadDocument, usize), String> {
        let items: Vec<Item> = self
            .items
            .iter()
            .filter(|i| !i.hidden && (!only_selection || self.selection.contains(&i.id)))
            .cloned()
            .collect();
        // dessin de référence : son fichier d'origine sert de base (rien n'est perdu)
        let reference = items
            .iter()
            .filter(|i| matches!(i.kind, Kind::Cad { .. }))
            .max_by_key(|i| self.selection.contains(&i.id) as u8)
            .cloned();
        let (mut doc, frame) = match &reference {
            Some(r) => {
                let Kind::Cad { asset, edited, unit, merged, .. } = &r.kind else { unreachable!() };
                let bytes = self.assets.get(asset).map(|a| a.bytes.clone()).ok_or("Fichier du dessin introuvable.")?;
                // dessin dont une partie est devenue modifiable : on ne peut plus repartir du
                // fichier d'origine (ces entités y seraient en double) ; on réécrit tout
                let doc = if edited.is_empty() {
                    let mut doc = cad::read_document(&bytes)?;
                    apply_merges(&mut doc, merged);
                    doc
                } else {
                    let mut d = CadDocument::new();
                    d.header.insertion_units = units_code(unit);
                    d
                };
                let (_, d) = cad::load_now(&bytes)?;
                let s = r.rect.width() / d.size.x.max(1e-9);
                (doc, Frame { origin: d.origin, rect_min: r.rect.min, scale: 1.0 / s as f64, item: Some(r.clone()) })
            }
            None => {
                let mut doc = CadDocument::new();
                if let Some(f) = &self.cad_frame {
                    doc.header.insertion_units = units_code(&f.unit);
                }
                match &self.cad_frame {
                    Some(f) => (doc, Frame { origin: f.origin, rect_min: pos2(f.at[0], f.at[1]), scale: f.scale, item: None }),
                    None => (doc, Frame { origin: [0.0, 0.0], rect_min: Pos2::ZERO, scale: 1.0, item: None }),
                }
            }
        };
        let mut skipped = 0;
        let mut ex = Exporter { doc: &mut doc, frame: &frame };
        for it in &items {
            if reference.as_ref().is_some_and(|r| r.id == it.id && matches!(&r.kind, Kind::Cad { edited, .. } if edited.is_empty())) {
                continue;
            }
            let layer = it.name.clone().filter(|n| !n.trim().is_empty() && n.len() < 200).unwrap_or_else(|| LAYER_NOTES.to_string());
            match &it.kind {
                Kind::Arrow { dim: Some(dm), a, b, color, .. } => {
                    let label = self.dim_label(*a, *b, dm);
                    let h = dm.size * 0.75;
                    ex.line(LAYER_DIMS, *color, *a, *b);
                    let v = *b - *a;
                    let ang = v.y.atan2(v.x);
                    let (ang, flip) = if ang.abs() > std::f32::consts::FRAC_PI_2 { (ang + std::f32::consts::PI, true) } else { (ang, false) };
                    let _ = flip;
                    let up = vec2(ang.sin(), -ang.cos());
                    let mid = a.lerp(*b, 0.5) + up * (h * 0.6);
                    ex.text(LAYER_DIMS, *color, mid, h, ang, &label, true);
                }
                Kind::Arrow { color, .. } => {
                    let path = arrow_path(&it.kind);
                    ex.poly(&layer, *color, &path, false);
                }
                Kind::Pen { points, color, .. } => {
                    if points.len() >= 2 {
                        ex.poly(&layer, *color, points, false);
                    }
                }
                Kind::Shape { shape, stroke, fill, text, size, text_color, .. } => {
                    if fill.a() > 0 {
                        // remplissage : hachure pleine sous le contour
                        let outline: Vec<Pos2> = if matches!(shape, ShapeKind::Ellipse) {
                            let (c, rx, ry) = (it.rect.center(), it.rect.width() / 2.0, it.rect.height() / 2.0);
                            (0..72).map(|i| {
                                let t = i as f32 / 72.0 * std::f32::consts::TAU;
                                it.to_world(c + vec2(rx * t.cos(), ry * t.sin()))
                            }).collect()
                        } else {
                            it.corners().to_vec()
                        };
                        ex.fill(&layer, *fill, &outline);
                    }
                    if matches!(shape, ShapeKind::Ellipse) {
                        ex.ellipse(&layer, *stroke, it);
                    } else {
                        ex.poly(&layer, *stroke, &it.corners(), true);
                    }
                    if !text.trim().is_empty() {
                        ex.text(&layer, *text_color, it.rect.center(), size * 0.72, it.rotation, text, true);
                    }
                }
                Kind::Text { text, size, color, .. } | Kind::Note { text, size, color, .. } => {
                    if matches!(it.kind, Kind::Note { .. }) {
                        ex.poly(&layer, Color32::from_gray(150), &it.corners(), true);
                    }
                    let p = it.to_world(it.rect.min + vec2(4.0, 4.0));
                    let col = if matches!(it.kind, Kind::Note { .. }) { INK } else { *color };
                    ex.text(&layer, col, p, size * 0.72, it.rotation, text, false);
                }
                Kind::Icon { .. } => ex.poly(&layer, INK, &it.corners(), true),
                Kind::Cad { .. } => {
                    // autre dessin : ses primitives, dans le repère de la référence
                    if let Some(d) = self.cad_drawing(it) {
                        let Kind::Cad { hidden_layers, edited, merged, .. } = &it.kind else { continue };
                        let vis = layer_visibility(&d, hidden_layers, merged);
                        let lnames = layer_names(&d, merged);
                        let s = it.rect.width() / d.size.x.max(1e-9);
                        let to_w = |p: Pos2| it.to_world(it.rect.min + p.to_vec2() * s);
                        for (pi, p) in d.prims.iter().enumerate() {
                            if !vis[p.layer as usize] || edited.binary_search(&(pi as u32)).is_ok() {
                                continue;
                            }
                            let ln = lnames[p.layer as usize].clone();
                            let col = p.color.unwrap_or(INK);
                            match &p.shape {
                                CShape::Poly { pts, closed } => {
                                    let v: Vec<Pos2> = pts.iter().map(|q| to_w(*q)).collect();
                                    ex.poly(&ln, col, &v, *closed);
                                }
                                CShape::Circle { c, r } => ex.circle(&ln, col, to_w(*c), r * s),
                                CShape::Text { p: at, h, rot, text, .. } => ex.text(&ln, col, to_w(*at), h * s, *rot + it.rotation, text, false),
                            }
                        }
                    }
                }
                Kind::Image { .. } | Kind::File { .. } | Kind::Link { .. } | Kind::Table { .. } => skipped += 1,
            }
        }
        Ok((doc, skipped))
    }

    // ------------------------------------------------------------ fusion de calques

    /// Tous les calques de l'ardoise : ceux des dessins DWG (après fusion) et les noms de
    /// calque des éléments décomposés.
    pub fn all_layer_names(&self) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        let mut push = |n: &str| {
            if !n.trim().is_empty() && !out.iter().any(|x| x == n) {
                out.push(n.to_string());
            }
        };
        for it in &self.items {
            match &it.kind {
                Kind::Cad { merged, .. } => {
                    if let Some(d) = self.cad_drawing(it) {
                        for n in layer_names(&d, merged) {
                            push(&n);
                        }
                    }
                }
                _ => {
                    if let Some(n) = &it.name {
                        push(n);
                    }
                }
            }
        }
        out
    }

    /// Réunit les calques `sources` dans `target`, sur tous les dessins et éléments.
    pub fn merge_layers(&mut self, sources: &[String], target: &str) {
        let sources: Vec<String> = sources.iter().filter(|s| *s != target).cloned().collect();
        if sources.is_empty() {
            return;
        }
        self.checkpoint();
        let drawings: Vec<(u64, Option<Arc<CadDrawing>>)> = self.items.iter().filter(|i| matches!(i.kind, Kind::Cad { .. })).map(|i| (i.id, self.cad_drawing(i))).collect();
        let mut moved = 0;
        for (id, d) in drawings {
            let Some(it) = self.item_mut(id) else { continue };
            let Kind::Cad { merged, hidden_layers, .. } = &mut it.kind else { continue };
            for p in merged.iter_mut() {
                if sources.contains(&p.1) {
                    p.1 = target.to_string();
                }
            }
            if let Some(d) = d {
                for l in &d.layers {
                    if sources.contains(&l.name) && !merged.iter().any(|(s, _)| *s == l.name) {
                        merged.push((l.name.clone(), target.to_string()));
                    }
                }
            }
            merged.retain(|(s, t)| s != t);
            hidden_layers.retain(|h| !sources.contains(h));
        }
        for it in self.items.iter_mut() {
            if it.name.as_ref().is_some_and(|n| sources.contains(n)) {
                it.name = Some(target.to_string());
                moved += 1;
            }
        }
        let _ = moved;
        self.mark_dirty();
        self.toast(format!("{} calque{} fusionné{} dans « {target} ».", sources.len(), if sources.len() > 1 { "s" } else { "" }, if sources.len() > 1 { "s" } else { "" }));
    }

    /// Fenêtre « Fusionner des calques ».
    pub fn layer_merge_ui(&mut self, ctx: &egui::Context) {
        let Some((mut sel, mut target)) = self.layer_merge.take() else { return };
        let names = self.all_layer_names();
        let mut keep = true;
        let mut go = false;
        egui::Window::new("🔗 Fusionner des calques").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
            ui.set_min_width(320.0);
            ui.label("1. Cochez les calques à réunir :");
            egui::ScrollArea::vertical().id_salt("merge_layers_scroll").max_height(260.0).show(ui, |ui| {
                for n in &names {
                    let mut on = sel.contains(n);
                    if ui.checkbox(&mut on, n).changed() {
                        sel.retain(|x| x != n);
                        if on {
                            sel.push(n.clone());
                        }
                    }
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("2. Dans le calque :");
                egui::ComboBox::from_id_salt("merge_target").selected_text(if target.is_empty() { "—".to_string() } else { target.clone() }).show_ui(ui, |ui| {
                    for n in &names {
                        ui.selectable_value(&mut target, n.clone(), n);
                    }
                });
            });
            ui.small("Les éléments gardent leur couleur ; les calques vidés disparaissent aussi du DWG exporté.");
            let n = sel.iter().filter(|s| **s != target).count();
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(n > 0 && !target.is_empty(), egui::Button::new(format!("Fusionner ({n})"))).clicked() {
                    go = true;
                }
                if ui.button("Annuler").clicked() {
                    keep = false;
                }
            });
        });
        if go {
            self.merge_layers(&sel, &target);
        } else if keep {
            self.layer_merge = Some((sel, target));
        }
    }

    // ------------------------------------------------------------ panneau Propriétés

    pub fn cad_props_ui(&mut self, ui: &mut Ui, first: &Item) {
        let Kind::Cad { name, unit, hidden_layers, mono, line_px, size, .. } = &first.kind else { return };
        let id = first.id;
        ui.label(egui::RichText::new(name).strong());
        let d = self.cad_drawing(first);
        if let Some(d) = &d {
            ui.label(egui::RichText::new(format!("{} calques · {} éléments · {:.0} × {:.0} {}", d.layers.len(), d.prims.len(), size[0], size[1], unit)).weak().small());
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("Unité");
            let mut u = unit.clone();
            egui::ComboBox::from_id_salt("cad_unit").selected_text(if u.is_empty() { "—".to_string() } else { u.clone() }).show_ui(ui, |ui| {
                for opt in ["mm", "cm", "m", "in", "ft", ""] {
                    ui.selectable_value(&mut u, opt.to_string(), if opt.is_empty() { "—" } else { opt });
                }
            });
            if u != *unit {
                self.apply("cad_unit", |i| if let Kind::Cad { unit, .. } = &mut i.kind { *unit = u.clone() });
            }
        });
        let mut m = *mono;
        if ui.checkbox(&mut m, "Tout en noir (encre)").on_hover_text("Sinon : couleurs du fichier d'origine").changed() {
            self.apply("cad_mono", |i| if let Kind::Cad { mono, .. } = &mut i.kind { *mono = m });
        }
        ui.label("Épaisseur des traits");
        let mut lw = *line_px;
        if ui.add(egui::Slider::new(&mut lw, 0.5..=4.0).suffix(" px")).changed() {
            self.apply("cad_lw", |i| if let Kind::Cad { line_px, .. } = &mut i.kind { *line_px = lw });
        }
        if let Some(d) = &d {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Calques").strong());
                if ui.small_button("Tous").clicked() {
                    self.apply("cad_layers", |i| if let Kind::Cad { hidden_layers, .. } = &mut i.kind { hidden_layers.clear() });
                }
                if ui.small_button("Aucun").clicked() {
                    let all: Vec<String> = match &first.kind {
                        Kind::Cad { merged, .. } => layer_names(d, merged),
                        _ => vec![],
                    };
                    self.apply("cad_layers", |i| if let Kind::Cad { hidden_layers, .. } = &mut i.kind { *hidden_layers = all.clone() });
                }
            });
            let hid = hidden_layers.clone();
            let merged_now = match &first.kind {
                Kind::Cad { merged, .. } => merged.clone(),
                _ => vec![],
            };
            let mut shown: Vec<cad::CadLayer> = vec![];
            for l in &d.layers {
                let n = merged_layer(&merged_now, &l.name);
                if !shown.iter().any(|x| x.name == n) {
                    let color = d.layers.iter().find(|x| x.name == n).map(|x| x.color).unwrap_or(l.color);
                    shown.push(cad::CadLayer { name: n.to_string(), color, off: false });
                }
            }
            egui::ScrollArea::vertical().id_salt("cad_layers_scroll").max_height(220.0).show(ui, |ui| {
                for l in &shown {
                    let mut on = !hid.contains(&l.name);
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
                        ui.painter().rect_filled(r, 2.0, l.color.unwrap_or(self.ink(INK)));
                        if ui.checkbox(&mut on, &l.name).changed() {
                            let n = l.name.clone();
                            self.apply("cad_layers", |i| {
                                if let Kind::Cad { hidden_layers, .. } = &mut i.kind {
                                    hidden_layers.retain(|h| *h != n);
                                    if !on {
                                        hidden_layers.push(n.clone());
                                    }
                                }
                            });
                        }
                    });
                }
            });
        }
        if ui.button("🔗 Fusionner des calques…").on_hover_text("Réunit plusieurs calques en un seul (comme FUSIONCALQUE / LAYMRG d'AutoCAD). Les éléments gardent leur couleur ; l'export DWG / DXF suit.").clicked() {
            self.actions.push(Action::MergeLayers);
        }
        ui.add_space(6.0);
        if ui.button("📏 Coter sur le dessin").on_hover_text("Outil Cote (Q) : glissez d'un point à l'autre, les extrémités s'accrochent aux points du dessin").clicked() {
            self.tool = Tool::Measure;
        }
        if ui.button("✏ Modifier une zone…").on_hover_text("Encadrez une partie du dessin : ses lignes deviennent modifiables, le reste ne bouge pas. Idéal pour les gros plans.").clicked() {
            self.cad_zone = Some(id);
        }
        if ui.button("✏ Modifier le dessin (décomposer)").on_hover_text("Transforme les calques visibles en lignes, traits, cercles et textes de l'ardoise : on peut alors les sélectionner un par un, déplacer, tourner, mettre à l'échelle, couper (Ajuster) ou supprimer. Ctrl+Z pour revenir.").clicked() {
            self.actions.push(Action::ExplodeCad(id));
        }
        if ui.button("💾 Exporter en DWG / DXF…").clicked() {
            self.actions.push(Action::ExportCad);
        }
    }

    pub fn dim_props_ui(&mut self, ui: &mut Ui, first: &Item) {
        let Kind::Arrow { dim: Some(d), a, b, .. } = &first.kind else { return };
        ui.label(egui::RichText::new(format!("Longueur : {}", self.dim_label(*a, *b, d))).strong());
        let has_cad = d.cad.and_then(|id| self.item(id)).is_some();
        ui.horizontal(|ui| {
            ui.label("Unité");
            let mut u = d.unit.clone();
            if ui.add(egui::TextEdit::singleline(&mut u).desired_width(60.0)).changed() {
                self.apply("dim_unit", |i| if let Kind::Arrow { dim: Some(dm), .. } = &mut i.kind { dm.unit = u.clone() });
            }
        });
        ui.horizontal(|ui| {
            ui.label("Décimales");
            let mut dec = d.decimals as i32;
            if ui.add(egui::DragValue::new(&mut dec).range(0..=4)).changed() {
                self.apply("dim_dec", |i| if let Kind::Arrow { dim: Some(dm), .. } = &mut i.kind { dm.decimals = dec as u8 });
            }
        });
        ui.label("Taille du texte");
        let z = self.zoom;
        let mut px = d.size * z;
        if ui.add(egui::Slider::new(&mut px, 6.0..=60.0).suffix(" px")).changed() {
            let ns = px / z;
            self.apply("dim_size", |i| {
                if let Kind::Arrow { dim: Some(dm), .. } = &mut i.kind {
                    dm.size = ns;
                }
                i.refresh_bounds();
            });
        }
        if !has_cad {
            ui.label(egui::RichText::new("Échelle : unités réelles par unité de l'ardoise").small().weak());
            let mut sc = d.scale;
            if ui.add(egui::DragValue::new(&mut sc).speed(0.01).range(0.000001..=1.0e6)).changed() {
                self.apply("dim_scale", |i| if let Kind::Arrow { dim: Some(dm), .. } = &mut i.kind { dm.scale = sc });
            }
        } else {
            ui.label(egui::RichText::new("Mesurée à l'échelle du dessin DWG.").small().weak());
        }
    }
}

// ---------------------------------------------------------------- écriture des entités

struct Frame {
    origin: [f64; 2],
    rect_min: Pos2,
    /// Unités du dessin par unité d'ardoise.
    scale: f64,
    /// Dessin de référence (sa rotation est annulée à l'export).
    item: Option<Item>,
}

impl Frame {
    fn map(&self, w: Pos2) -> (f64, f64) {
        let p = match &self.item {
            Some(it) => it.to_local(w),
            None => w,
        };
        (self.origin[0] + (p.x - self.rect_min.x) as f64 * self.scale, self.origin[1] - (p.y - self.rect_min.y) as f64 * self.scale)
    }

    fn angle(&self, a: f32) -> f64 {
        let r = self.item.as_ref().map(|i| i.rotation).unwrap_or(0.0);
        -(a - r) as f64
    }
}

struct Exporter<'a> {
    doc: &'a mut CadDocument,
    frame: &'a Frame,
}

fn ac_color(c: Color32) -> AcColor {
    if c == INK {
        AcColor::Index(7)
    } else {
        AcColor::Rgb { r: c.r(), g: c.g(), b: c.b() }
    }
}

/// Fusions de calques appliquées au document d'origine : les entités passent sur le calque
/// de destination (en gardant leur couleur apparente) et les calques vidés sont supprimés.
fn apply_merges(doc: &mut CadDocument, merged: &[(String, String)]) {
    if merged.is_empty() {
        return;
    }
    let mut colors: Vec<(String, AcColor)> = vec![];
    for (s, t) in merged {
        let sc = doc.layers.get(s).map(|l| l.color.clone());
        if let Some(c) = &sc {
            colors.push((s.clone(), c.clone()));
        }
        if doc.layers.get(t).is_none() {
            let mut nl = Layer::new(t);
            if let Some(c) = sc {
                nl.color = c;
            }
            let _ = doc.layers.add(nl);
        }
    }
    for e in doc.entities_mut() {
        let c = e.common_mut();
        let Some((s, t)) = merged.iter().find(|(s, _)| s.eq_ignore_ascii_case(&c.layer)) else { continue };
        if matches!(c.color, AcColor::ByLayer) {
            if let Some((_, lc)) = colors.iter().find(|(n, _)| n == s) {
                c.color = lc.clone();
            }
        }
        c.layer = t.clone();
    }
    for (s, _) in merged {
        if !s.eq_ignore_ascii_case("0") && !s.eq_ignore_ascii_case("Defpoints") {
            doc.layers.remove(s);
        }
    }
}

impl Exporter<'_> {
    fn ensure_layer(&mut self, name: &str) {
        if self.doc.layers.get(name).is_none() {
            let _ = self.doc.layers.add(Layer::new(name));
        }
    }

    fn add(&mut self, layer: &str, color: Color32, mut e: EntityType) {
        self.ensure_layer(layer);
        let c = e.common_mut();
        c.layer = layer.to_string();
        c.color = ac_color(color);
        let _ = self.doc.add_entity(e);
    }

    fn v3(&self, w: Pos2) -> Vector3 {
        let (x, y) = self.frame.map(w);
        Vector3::new(x, y, 0.0)
    }

    fn line(&mut self, layer: &str, color: Color32, a: Pos2, b: Pos2) {
        let (pa, pb) = (self.v3(a), self.v3(b));
        let l = Line::from_coords(pa.x, pa.y, 0.0, pb.x, pb.y, 0.0);
        self.add(layer, color, EntityType::Line(l));
    }

    fn poly(&mut self, layer: &str, color: Color32, pts: &[Pos2], closed: bool) {
        if pts.len() < 2 {
            return;
        }
        if pts.len() == 2 && !closed {
            return self.line(layer, color, pts[0], pts[1]);
        }
        let v: Vec<Vector2> = pts
            .iter()
            .map(|p| {
                let (x, y) = self.frame.map(*p);
                Vector2::new(x, y)
            })
            .collect();
        let mut pl = LwPolyline::from_points(v);
        pl.is_closed = closed;
        self.add(layer, color, EntityType::LwPolyline(pl));
    }

    /// Surface pleine (hachure SOLID) délimitée par le contour fermé `pts`.
    fn fill(&mut self, layer: &str, color: Color32, pts: &[Pos2]) {
        if pts.len() < 3 {
            return;
        }
        let v: Vec<Vector2> = pts
            .iter()
            .map(|p| {
                let (x, y) = self.frame.map(*p);
                Vector2::new(x, y)
            })
            .collect();
        let mut path = BoundaryPath::external();
        path.add_edge(BoundaryEdge::Polyline(PolylineEdge::new(v, true)));
        let mut h = Hatch::solid();
        h.add_path(path);
        // couleur exacte même si c'est l'encre (pas de couleur 7 noir/blanc pour un fond)
        self.add(layer, Color32::from_rgb(color.r(), color.g(), color.b()), EntityType::Hatch(Box::new(h)));
    }

    fn circle(&mut self, layer: &str, color: Color32, c: Pos2, r: f32) {
        let mut ci = Circle::new();
        ci.center = self.v3(c);
        ci.radius = r as f64 * self.frame.scale;
        self.add(layer, color, EntityType::Circle(ci));
    }

    fn ellipse(&mut self, layer: &str, color: Color32, it: &Item) {
        let r = it.rect;
        let (w, h) = (r.width() as f64 * self.frame.scale / 2.0, r.height() as f64 * self.frame.scale / 2.0);
        if (w - h).abs() < 1e-9 && self.frame.angle(it.rotation).abs() < 1e-9 {
            return self.circle(layer, color, it.to_world(r.center()), r.width() / 2.0);
        }
        let mut e = Ellipse::new();
        e.center = self.v3(it.to_world(r.center()));
        // grand axe : direction de l'axe le plus long de la forme, dans le repère du dessin
        let (major_w, ang, ratio) = if w >= h { (w, it.rotation, h / w.max(1e-12)) } else { (h, it.rotation + std::f32::consts::FRAC_PI_2, w / h.max(1e-12)) };
        let a = self.frame.angle(ang);
        e.major_axis = Vector3::new(major_w * a.cos(), major_w * a.sin(), 0.0);
        e.minor_axis_ratio = ratio;
        self.add(layer, color, EntityType::Ellipse(e));
    }

    /// Texte : `p` = coin haut-gauche (ou centre si `centered`), `h` = hauteur (unités ardoise).
    fn text(&mut self, layer: &str, color: Color32, p: Pos2, h: f32, rot: f32, text: &str, centered: bool) {
        if text.trim().is_empty() {
            return;
        }
        let mut m = MText::new();
        m.value = text.replace('\n', "\\P");
        m.insertion_point = self.v3(p);
        m.height = (h as f64 * self.frame.scale).max(1e-6);
        m.rotation = self.frame.angle(rot);
        m.rectangle_width = 0.0;
        m.attachment_point = if centered { acadrust::entities::AttachmentPoint::MiddleCenter } else { acadrust::entities::AttachmentPoint::TopLeft };
        self.add(layer, color, EntityType::MText(Box::new(m)));
    }
}

#[cfg(test)]
mod merge_fill {
    use super::*;

    /// Fusion de calques + rectangle plein → DWG / DXF → relecture.
    #[test]
    fn merge_and_fill_roundtrip() {
        let Ok(p) = std::env::var("CAD_MERGE_DWG") else { return };
        let bytes = std::fs::read(&p).unwrap();
        let mut doc = cad::read_document(&bytes).unwrap();
        let (_, d) = cad::load_now(&bytes).unwrap();
        let names: Vec<String> = d.layers.iter().map(|l| l.name.clone()).collect();
        println!("calques avant : {names:?}");
        let merged = vec![(names[0].clone(), names[1].clone())];
        apply_merges(&mut doc, &merged);
        let frame = Frame { origin: d.origin, rect_min: Pos2::ZERO, scale: 1.0, item: None };
        let it = Item { id: 1, rect: Rect::from_min_size(pos2(100.0, 100.0), vec2(500.0, 300.0)), kind: Kind::Pen { points: vec![], color: INK, width: 1.0 }, locked: false, group: None, hidden: false, name: None, rotation: 0.3, text_angle: 0.0, text_upright: false };
        let mut ex = Exporter { doc: &mut doc, frame: &frame };
        ex.fill("ARDOISE", Color32::from_rgb(255, 200, 0), &it.corners());
        for ext in ["dwg", "dxf"] {
            let out = std::env::temp_dir().join(format!("merge.{ext}"));
            if ext == "dwg" { acadrust::DwgWriter::write_to_file(&out, &doc).unwrap() } else { acadrust::DxfWriter::new(&doc).write_to_file(&out).unwrap() }
            let back = cad::read_document(&std::fs::read(&out).unwrap()).unwrap();
            let layers: Vec<String> = back.layers.iter().map(|l| l.name.clone()).collect();
            let hatches: Vec<String> = back.entities().filter_map(|e| if let EntityType::Hatch(h) = e { Some(format!("{} solid={} paths={} color={:?}", h.common.layer, h.is_solid, h.paths.len(), h.common.color)) } else { None }).collect();
            let on_src = back.entities().filter(|e| e.common().layer == names[0]).count();
            println!("{ext}: calques {layers:?}\n  hachures {hatches:?}\n  entités restées sur {} : {on_src}", names[0]);
            assert!(!layers.contains(&names[0]) || names[0] == "0");
            assert_eq!(hatches.iter().filter(|h| h.starts_with("ARDOISE solid=true")).count(), 1);
        }
    }
}
