//! Le canevas infini : interactions et rendu.

use crate::app::*;
use crate::model::*;
use crate::platform;
use egui::epaint::{Mesh, Shadow};
use std::collections::{HashMap, HashSet};
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    pos2, vec2, Align, Align2, Color32, CursorIcon, FontFamily, FontId, Id, Key, Painter, PointerButton, Pos2, Rect, Response,
    Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, Vec2,
};

/// Couleur des cotes.
pub const DIM_COLOR: Color32 = Color32::from_rgb(220, 38, 38);

const HANDLE_DIRS: [(f32, f32); 8] = [(-1., -1.), (0., -1.), (1., -1.), (1., 0.), (1., 1.), (0., 1.), (-1., 1.), (-1., 0.)];

/// Taille de police quantifiée pour limiter le nombre de tailles rastérisées.
/// Mise en forme d'un texte avec son style (gras, italique, souligné, barré, alignement).
pub fn fx_job(text: &str, px: f32, color: Color32, fx: TextFx, wrap: f32) -> LayoutJob {
    let family = if fx.bold { FontFamily::Name("bold".into()) } else { FontFamily::Proportional };
    let line = Stroke::new((px / 15.0).max(1.0), color);
    let fmt = egui::TextFormat {
        font_id: FontId::new(px, family),
        color,
        italics: fx.italic,
        underline: if fx.underline { line } else { Stroke::NONE },
        strikethrough: if fx.strike { line } else { Stroke::NONE },
        ..Default::default()
    };
    let mut job = LayoutJob::single_section(text.to_string(), fmt);
    job.wrap.max_width = wrap;
    job.halign = match fx.align {
        1 => Align::Center,
        2 => Align::RIGHT,
        _ => Align::LEFT,
    };
    job
}

/// Mise en page indépendante du zoom : les retours à la ligne et la hauteur sont calculés
/// une fois pour toutes à l'échelle 100 % (unités de l'ardoise). Avant, ils étaient calculés
/// à l'écran avec une taille de police arrondie : en dézoomant, le texte passait sur plus de
/// lignes et la note grandissait (sans jamais rétrécir).
/// Renvoie le texte avec ses retours à la ligne explicites et sa hauteur (unités de l'ardoise).
pub fn stable_lines(painter: &Painter, text: &str, size: f32, fx: TextFx, width: f32) -> (String, f32) {
    let mut job = fx_job(text, size, Color32::BLACK, fx, width.max(1.0));
    job.halign = Align::LEFT;
    let g = painter.layout_job(job);
    let mut out = String::with_capacity(text.len() + 8);
    for (i, row) in g.rows.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let line: String = row.row.glyphs.iter().map(|gl| gl.chr).collect();
        // sans l'espace de fin de ligne (sinon le soulignement / centrage déborde)
        out.push_str(line.trim_end_matches([' ', '\t']));
    }
    (out, g.size().y)
}

/// Dessine des lignes déjà coupées, alignées dans `inner` (rectangle écran sans marges).
pub fn paint_lines(painter: &Painter, lines: &str, px: f32, color: Color32, fx: TextFx, inner: Rect) {
    let g = painter.layout_job(fx_job(lines, px, color, fx, f32::INFINITY));
    let x = match fx.align {
        1 => inner.center().x - g.rect.center().x,
        2 => inner.max.x - g.rect.max.x,
        _ => inner.min.x - g.rect.min.x,
    };
    painter.galley(pos2(x, inner.min.y), g, color);
}

/// Marge intérieure d'une note, en unités de l'ardoise.
/// Papier d'une note selon sa forme (ombre comprise).
fn paint_note_paper(painter: &Painter, sr: Rect, color: Color32, shape: NoteShape, shadow: &Shadow) {
    let fold = color.linear_multiply(0.82);
    match shape {
        NoteShape::Square => {
            painter.add(shadow.as_shape(sr, 3.0));
            painter.rect_filled(sr, 3.0, color);
            // petit coin plié
            let c = (sr.width() * 0.08).min(18.0);
            painter.add(Shape::convex_polygon(vec![sr.right_bottom() - vec2(c, 0.0), sr.right_bottom() - vec2(0.0, c), sr.right_bottom() - vec2(c, c)], fold, Stroke::NONE));
        }
        NoteShape::Rounded => {
            let r = (sr.width().min(sr.height()) * 0.12) as u8;
            painter.add(shadow.as_shape(sr, r));
            painter.rect_filled(sr, r, color);
        }
        NoteShape::Circle => {
            let rad = sr.width().min(sr.height()) / 2.0;
            let c = Rect::from_center_size(sr.center(), vec2(rad * 2.0, rad * 2.0));
            painter.add(shadow.as_shape(c, rad as u8));
            painter.circle_filled(sr.center(), rad, color);
        }
        NoteShape::Bubble => {
            // bulle de dialogue : la pointe dépasse sous la note, à gauche
            let r = (sr.width().min(sr.height()) * 0.1) as u8;
            painter.add(shadow.as_shape(sr, r));
            painter.rect_filled(sr, r, color);
            let w = sr.width();
            let tail = vec![pos2(sr.left() + w * 0.16, sr.bottom() - 1.0), pos2(sr.left() + w * 0.34, sr.bottom() - 1.0), pos2(sr.left() + w * 0.1, sr.bottom() + w * 0.16)];
            painter.add(Shape::convex_polygon(tail, color, Stroke::NONE));
        }
        NoteShape::Pinned => {
            painter.add(shadow.as_shape(sr, 1.0));
            painter.rect_filled(sr, 1.0, color);
            // punaise rouge en haut au centre
            let m = sr.width().min(sr.height());
            let p = pos2(sr.center().x, sr.top() + m * 0.06);
            painter.circle_filled(p + vec2(1.0, 2.0), m * 0.045, Color32::from_black_alpha(50));
            painter.circle_filled(p, m * 0.045, Color32::from_rgb(211, 47, 47));
            painter.circle_filled(p - vec2(m * 0.012, m * 0.012), m * 0.015, Color32::from_rgb(255, 160, 160));
        }
    }
}

pub fn qsize(px: f32) -> f32 {
    let q = if px < 24.0 {
        (px * 2.0).round() / 2.0
    } else if px < 80.0 {
        px.round()
    } else {
        (px / 4.0).round() * 4.0
    };
    q.clamp(1.0, 220.0)
}

fn seg_dist(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 < 1e-6 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn snap_angle(from: Pos2, to: Pos2) -> Pos2 {
    let d = to - from;
    let len = d.length();
    let step = std::f32::consts::PI / 12.0;
    let ang = (d.y.atan2(d.x) / step).round() * step;
    from + vec2(ang.cos(), ang.sin()) * len
}

fn simplify(points: &[Pos2], eps: f32) -> Vec<Pos2> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let (a, b) = (points[0], points[points.len() - 1]);
    let mut idx = 0;
    let mut dmax = 0.0;
    for (i, p) in points.iter().enumerate().take(points.len() - 1).skip(1) {
        let d = seg_dist(*p, a, b);
        if d > dmax {
            dmax = d;
            idx = i;
        }
    }
    if dmax > eps {
        let mut left = simplify(&points[..=idx], eps);
        let right = simplify(&points[idx..], eps);
        left.pop();
        left.extend(right);
        left
    } else {
        vec![a, b]
    }
}

pub fn ext_color(ext: &str, is_dir: bool) -> Color32 {
    if is_dir {
        return Color32::from_rgb(230, 162, 0);
    }
    match ext {
        "pdf" => Color32::from_rgb(229, 57, 53),
        "doc" | "docx" | "odt" | "rtf" => Color32::from_rgb(43, 87, 154),
        "xls" | "xlsx" | "xlsm" | "csv" | "ods" => Color32::from_rgb(33, 115, 70),
        "ppt" | "pptx" | "odp" => Color32::from_rgb(210, 71, 38),
        "zip" | "rar" | "7z" | "gz" | "tar" => Color32::from_rgb(160, 120, 20),
        "mp4" | "avi" | "mkv" | "mov" | "wmv" => Color32::from_rgb(126, 87, 194),
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => Color32::from_rgb(0, 137, 123),
        "exe" | "msi" | "bat" | "cmd" | "ps1" => Color32::from_rgb(84, 110, 122),
        "txt" | "md" | "log" => Color32::from_rgb(96, 125, 139),
        _ => Color32::from_rgb(117, 117, 117),
    }
}

/// Point situé à `dist` en arrière de la fin du tracé (pour orienter la pointe).
fn back_point(p: &[Pos2], dist: f32, from_end: bool) -> Pos2 {
    let v: Vec<Pos2> = if from_end { p.iter().rev().copied().collect() } else { p.to_vec() };
    let mut acc = 0.0;
    for w in v.windows(2) {
        let l = w[0].distance(w[1]);
        if acc + l >= dist {
            let t = (dist - acc) / l.max(1e-6);
            return w[0] + (w[1] - w[0]) * t;
        }
        acc += l;
    }
    *v.last().unwrap()
}

fn path_len(p: &[Pos2]) -> f32 {
    p.windows(2).map(|w| w[0].distance(w[1])).sum()
}

pub fn paint_arrow(painter: &Painter, a: Pos2, b: Pos2, color: Color32, w: f32, start: Head, end: Head, dashed: bool, head_scale: f32) {
    paint_path_arrow(painter, &[a, b], color, w, start, end, dashed, head_scale);
}

pub fn paint_path_arrow(painter: &Painter, pts: &[Pos2], color: Color32, w: f32, start: Head, end: Head, dashed: bool, head_scale: f32) {
    if pts.len() < 2 {
        return;
    }
    let len = path_len(pts);
    if len < 0.5 {
        painter.circle_filled(pts[0], w.max(1.0), color);
        return;
    }
    let hs = (w * 3.2 + 7.0 * head_scale).min(len * 0.45);
    let mut p = pts.to_vec();
    let n = p.len();
    let tip_b = p[n - 1];
    let tip_a = p[0];
    let dir_b = (tip_b - back_point(pts, hs, true)).normalized();
    let dir_a = (tip_a - back_point(pts, hs, false)).normalized();
    if end == Head::Arrow {
        p[n - 1] = tip_b - dir_b * hs * 0.75;
    }
    if start == Head::Arrow {
        p[0] = tip_a - dir_a * hs * 0.75;
    }
    let stroke = Stroke::new(w, color);
    if dashed {
        let dash = (w * 3.0).max(4.0);
        painter.extend(Shape::dashed_line(&p, stroke, dash, dash * 0.8));
    } else if p.len() == 2 {
        painter.line_segment([p[0], p[1]], stroke);
    } else {
        painter.add(Shape::line(p, stroke));
    }
    for (tip, dirv, head) in [(tip_b, dir_b, end), (tip_a, dir_a, start)] {
        match head {
            Head::Arrow => {
                let perp = vec2(-dirv.y, dirv.x);
                let base = tip - dirv * hs;
                painter.add(Shape::convex_polygon(vec![tip, base + perp * hs * 0.5, base - perp * hs * 0.5], color, Stroke::new(w.min(2.0) * 0.5, color)));
            }
            Head::Dot => {
                painter.circle_filled(tip, w * 1.4 + 2.5 * head_scale, color);
            }
            Head::None => {
                painter.circle_filled(tip, w / 2.0, color);
            }
        }
    }
}

/// Tourne, autour de `center`, toutes les formes ajoutées au calque depuis l'indice `from`.
/// egui ne sait pas tourner une forme quelconque : on la convertit en maillage
/// (Mesh), que l'on tourne point par point. Textes et images compris.
fn rotate_painted(ctx: &egui::Context, layer: egui::LayerId, (from, center, angle): (usize, Pos2, f32), clip: Rect) {
    let ppp = ctx.pixels_per_point();
    let opts = ctx.tessellation_options(|o| *o);
    let tex = ctx.fonts(|f| f.font_image_resolution());
    let mut tess = egui::epaint::Tessellator::new(ppp, opts, tex, Vec::new());
    let rot = egui::emath::Rot2::from_angle(angle);
    ctx.graphics_mut(|g| {
        let list = g.entry(layer);
        let end = list.next_idx().0;
        for i in from..end {
            list.mutate_shape(egui::layers::ShapeIdx(i), |cs| {
                let shape = std::mem::replace(&mut cs.shape, Shape::Noop);
                let mut mesh = Mesh::default();
                tess.tessellate_shape(shape, &mut mesh);
                mesh.rotate(rot, center);
                cs.shape = Shape::mesh(mesh);
                // une découpe faite pour l'élément droit couperait l'élément tourné :
                // on ne garde que celle de l'ardoise
                cs.clip_rect = clip;
            });
        }
    });
}

pub const ANCHORS: [[f32; 2]; 4] = [[0.5, 0.0], [1.0, 0.5], [0.5, 1.0], [0.0, 0.5]];

pub fn anchor_pos(r: Rect, a: [f32; 2]) -> Pos2 {
    pos2(r.min.x + a[0] * r.width(), r.min.y + a[1] * r.height())
}

/// Point d'ancrage d'un élément sur l'ardoise (rotation comprise).
pub fn item_anchor(it: &Item, a: [f32; 2]) -> Pos2 {
    it.to_world(anchor_pos(it.rect, a))
}

/// Couleur lisible pour un libellé posé sur un fond.
pub fn contrast_on(fill: Color32) -> Color32 {
    let l = 0.299 * fill.r() as f32 + 0.587 * fill.g() as f32 + 0.114 * fill.b() as f32;
    if l > 140.0 {
        Color32::from_gray(25)
    } else {
        Color32::from_gray(240)
    }
}

impl App {
    // ================================================================ hit-test

    pub fn hit_test(&self, w: Pos2) -> Option<u64> {
        let tol = 6.0 / self.zoom;
        for it in self.items.iter().rev() {
            // élément tourné : on teste le point ramené dans son repère droit
            if it.hidden || !it.rect.expand(tol).contains(it.to_local(w)) {
                continue;
            }
            match &it.kind {
                Kind::Arrow { width, .. } => {
                    let path = arrow_path(&it.kind);
                    if path.windows(2).any(|s| seg_dist(w, s[0], s[1]) <= width / 2.0 + tol) {
                        return Some(it.id);
                    }
                }
                Kind::Pen { points, width, .. } => {
                    let hit = if points.len() == 1 {
                        points[0].distance(w) <= width / 2.0 + tol
                    } else {
                        points.windows(2).any(|s| seg_dist(w, s[0], s[1]) <= width / 2.0 + tol)
                    };
                    if hit {
                        return Some(it.id);
                    }
                }
                _ => return Some(it.id),
            }
        }
        None
    }

    fn handles_for(&self, it: &Item) -> Vec<(usize, Pos2)> {
        let r = it.rect;
        let list: &[usize] = match it.kind {
            Kind::Arrow { .. } => &[],
            Kind::Text { .. } | Kind::Table { .. } => &[0, 2, 3, 4, 6, 7],
            Kind::Icon { .. } | Kind::Cad { .. } => &[0, 2, 4, 6],
            _ => &[0, 1, 2, 3, 4, 5, 6, 7],
        };
        list.iter()
            .map(|&h| {
                let (dx, dy) = HANDLE_DIRS[h];
                let local = pos2(r.center().x + dx * r.width() / 2.0, r.center().y + dy * r.height() / 2.0);
                (h, self.to_screen(it.to_world(local)))
            })
            .collect()
    }

    /// Poignée de rotation : (position écran, pivot monde, angle de départ).
    /// Au-dessus du milieu du bord haut de la sélection, dans le sens de l'élément.
    pub fn rotate_handle(&self) -> Option<(Pos2, Pos2, f32)> {
        if self.editing.is_some() || self.crop_mode || !matches!(self.tool, Tool::Select) {
            return None;
        }
        let gap = if crate::layout::is_touch(&self.ctx) { 36.0 } else { 24.0 };
        if let Some(it) = self.single_selected() {
            if it.locked || matches!(it.kind, Kind::Arrow { .. }) {
                return None;
            }
            let r = if it.rotates_as_box() { it.rect } else { it.aabb() };
            let top = it.to_world(pos2(r.center().x, r.top()));
            let up = it.to_world(pos2(r.center().x, r.top() - 1.0)) - top;
            let p = self.to_screen(top) + up.normalized() * (gap + 2.0);
            return Some((p, r.center(), if it.rotates_as_box() { it.rotation } else { 0.0 }));
        }
        let b = self.multi_bbox()?;
        let sr = self.rect_to_screen(b).expand(4.0);
        Some((pos2(sr.center().x, sr.top() - gap), b.center(), 0.0))
    }

    /// Contour écran d'un élément tourné, élargi de `pad` pixels.
    fn outline(&self, it: &Item, pad: f32) -> Vec<Pos2> {
        let r = it.rect.expand(pad / self.zoom);
        [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].iter().map(|p| self.to_screen(it.to_world(*p))).collect()
    }

    /// Rectangle englobant de la sélection multiple (si redimensionnable).
    pub fn multi_bbox(&self) -> Option<Rect> {
        if self.selection.len() < 2 {
            return None;
        }
        let mut r: Option<Rect> = None;
        for it in self.items.iter().filter(|i| self.selection.contains(&i.id)) {
            if it.locked {
                return None;
            }
            r = Some(r.map_or(it.aabb(), |r| r.union(it.aabb())));
        }
        r
    }

    fn multi_handles(&self) -> Vec<(usize, Pos2)> {
        let Some(b) = self.multi_bbox() else { return vec![] };
        let sr = self.rect_to_screen(b).expand(4.0);
        (0..8)
            .map(|h| {
                let (dx, dy) = HANDLE_DIRS[h];
                (h, pos2(sr.center().x + dx * sr.width() / 2.0, sr.center().y + dy * sr.height() / 2.0))
            })
            .collect()
    }

    /// Ajoute à la sélection tous les membres des groupes déjà sélectionnés.
    pub fn expand_groups(&mut self) {
        let groups: HashSet<u64> = self.items.iter().filter(|i| self.selection.contains(&i.id)).filter_map(|i| i.group).collect();
        if groups.is_empty() {
            return;
        }
        for it in &self.items {
            if it.group.map(|g| groups.contains(&g)).unwrap_or(false) && !self.selection.contains(&it.id) {
                self.selection.push(it.id);
            }
        }
    }

    /// Élément sous le pointeur pouvant recevoir un connecteur (et ancre proche éventuelle).
    pub fn snap_target(&self, w: Pos2, exclude: u64) -> Option<(u64, Option<[f32; 2]>)> {
        let tol = 10.0 / self.zoom;
        for it in self.items.iter().rev() {
            if it.id == exclude || it.hidden || !it.linkable() || !it.rect.expand(tol).contains(it.to_local(w)) {
                continue;
            }
            for a in ANCHORS {
                if item_anchor(it, a).distance(w) * self.zoom < 14.0 {
                    return Some((it.id, Some(a)));
                }
            }
            return Some((it.id, None));
        }
        None
    }

    /// Recalcule les extrémités des connecteurs reliés à des éléments.
    pub fn update_connectors(&mut self) {
        let rects: HashMap<u64, (Rect, bool, f32)> = self
            .items
            .iter()
            .filter(|i| i.linkable())
            .map(|i| (i.id, (i.rect, matches!(i.kind, Kind::Shape { shape, .. } if shape.is_round()), i.rotation)))
            .collect();
        let mut updates = Vec::new();
        for (idx, it) in self.items.iter().enumerate() {
            let Kind::Arrow { a, b, la, lb, route, width, na: ona, nb: onb, .. } = &it.kind else { continue };
            if la.is_none() && lb.is_none() {
                if ona.is_some() || onb.is_some() {
                    updates.push((idx, *a, *b, None, None, None, None));
                }
                continue;
            }
            let la2 = la.filter(|l| rects.contains_key(&l.id));
            let lb2 = lb.filter(|l| rects.contains_key(&l.id));
            let refp = |l: &Option<Link>, free: Pos2| -> Pos2 {
                match l {
                    Some(l) => {
                        let (r, _, rot) = rects[&l.id];
                        l.anchor.map(|an| rotate_point(anchor_pos(r, an), r.center(), rot)).unwrap_or(r.center())
                    }
                    None => free,
                }
            };
            let ra = refp(&la2, *a);
            let rb = refp(&lb2, *b);
            let gap = width * 0.6 + 1.0 / self.zoom;
            // renvoie le point d'accroche et la normale de sortie réellement utilisée
            let resolve = |l: &Option<Link>, free: Pos2, toward: Pos2| -> (Pos2, Option<[f32; 2]>) {
                let Some(l) = l else { return (free, None) };
                let (r, round, rot) = rects[&l.id];
                // calcul dans le repère droit de l'élément, puis retour sur l'ardoise
                let c = r.center();
                let toward = rotate_point(toward, c, -rot);
                let back = |p: Pos2| rotate_point(p, c, rot);
                let back_n = |n: Vec2| {
                    let q = rotate_point(pos2(n.x, n.y), Pos2::ZERO, rot);
                    [q.x, q.y]
                };
                if let Some(an) = l.anchor {
                    let p = anchor_pos(r, an);
                    let n = end_normal(Some(an), p, toward);
                    let nn = back_n(n);
                    return (back(p + n * gap), Some(nn));
                }
                if *route != Route::Straight {
                    let n = end_normal(None, r.center(), toward);
                    let p = pos2(r.center().x + n.x * r.width() / 2.0, r.center().y + n.y * r.height() / 2.0);
                    let nn = back_n(n);
                    return (back(p + n * gap), Some(nn));
                }
                if rot == 0.0 {
                    return (boundary_point(r, round, toward, gap), None);
                }
                (back(boundary_point(r, round, toward, gap)), None)
            };
            let (pa, nna) = resolve(&la2, *a, rb);
            let (pb, nnb) = resolve(&lb2, *b, ra);
            if pa != *a || pb != *b || la2 != *la || lb2 != *lb || nna != *ona || nnb != *onb {
                updates.push((idx, pa, pb, la2, lb2, nna, nnb));
            }
        }
        for (idx, pa, pb, la2, lb2, nna, nnb) in updates {
            let it = &mut self.items[idx];
            if let Kind::Arrow { a, b, la, lb, na, nb, .. } = &mut it.kind {
                *a = pa;
                *b = pb;
                *la = la2;
                *lb = lb2;
                *na = nna;
                *nb = nnb;
            }
            it.refresh_bounds();
        }
    }

    /// Repères d'alignement : ajuste le déplacement pour s'aligner sur les autres éléments.
    fn snap_move(&mut self, d: Vec2, bbox: Rect, moving: &HashSet<u64>) -> Vec2 {
        self.guides.clear();
        if !self.snap_guides {
            return d;
        }
        let thr = 6.0 / self.zoom;
        let mb = bbox.translate(d);
        let view = self.view_world().expand(200.0 / self.zoom);
        let mut bx: Option<(f32, f32, Rect)> = None;
        let mut by: Option<(f32, f32, Rect)> = None;
        for it in &self.items {
            if it.hidden || moving.contains(&it.id) || matches!(it.kind, Kind::Arrow { .. } | Kind::Pen { .. }) || !it.rect.intersects(view) {
                continue;
            }
            let r = it.rect;
            for ox in [r.left(), r.center().x, r.right()] {
                for mx in [mb.left(), mb.center().x, mb.right()] {
                    let diff = ox - mx;
                    if diff.abs() < thr && bx.map(|b| diff.abs() < b.0.abs()).unwrap_or(true) {
                        bx = Some((diff, ox, r));
                    }
                }
            }
            for oy in [r.top(), r.center().y, r.bottom()] {
                for my in [mb.top(), mb.center().y, mb.bottom()] {
                    let diff = oy - my;
                    if diff.abs() < thr && by.map(|b| diff.abs() < b.0.abs()).unwrap_or(true) {
                        by = Some((diff, oy, r));
                    }
                }
            }
        }
        let d2 = d + vec2(bx.map(|b| b.0).unwrap_or(0.0), by.map(|b| b.0).unwrap_or(0.0));
        let fb = bbox.translate(d2);
        if let Some((_, x, r)) = bx {
            self.guides.push([pos2(x, fb.top().min(r.top())), pos2(x, fb.bottom().max(r.bottom()))]);
        }
        if let Some((_, y, r)) = by {
            self.guides.push([pos2(fb.left().min(r.left()), y), pos2(fb.right().max(r.right()), y)]);
        }
        d2
    }

    fn single_selected(&self) -> Option<&Item> {
        if self.selection.len() == 1 {
            self.item(self.selection[0])
        } else {
            None
        }
    }

    /// Rectangles (écran) des boutons ◀ ▶ d'un aperçu PDF.
    pub fn pdf_nav_rects(&self, it: &Item) -> Option<(Rect, Rect)> {
        if let Kind::File { pages, .. } = it.kind {
            if pages > 1 {
                let sr = self.rect_to_screen(it.rect);
                if sr.width() < 110.0 {
                    return None;
                }
                let (pr, _) = card_layout(sr);
                let s = vec2(26.0, 38.0);
                let prev = Rect::from_center_size(pos2(pr.left() + 17.0, pr.center().y), s);
                let next = Rect::from_center_size(pos2(pr.right() - 17.0, pr.center().y), s);
                return Some((prev, next));
            }
        }
        None
    }

    // ================================================================ entrée

    pub fn canvas_ui(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        self.canvas = rect;
        if self.need_center {
            self.need_center = false;
            self.center_on(Pos2::ZERO);
        }
        // Id FIXE : l'id automatique dépend du nombre de panneaux affichés avant
        // (le panneau Propriétés apparaît dès qu'il y a une sélection). S'il change
        // en plein glissé, egui perd le glissé et la sélection au lasso se bloque.
        ui.advance_cursor_after_rect(rect);
        let resp = ui.interact(rect, Id::new("ardoise_canvas"), Sense::click_and_drag());
        let painter = ui.painter_at(rect);

        if self.render.is_none() {
            self.handle_view_input(ui, &resp);
            if self.output_dialog.as_ref().is_some_and(|d| d.print) {
                self.print_preview_input(ui, &resp);
            } else if self.cad_zone.is_some() {
                self.cad_zone_input(ui, &resp);
            } else if self.edit_cmd.is_some() {
                self.edit_cmd_input(ui, &resp);
            } else if self.tool == Tool::Laser {
                self.laser_input(ui, &resp);
            } else {
                self.handle_tool_input(ui, &resp);
            }
            // dépôt depuis la bibliothèque
            if let Some(item) = resp.dnd_release_payload::<LibItem>() {
                if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                    let w = self.to_world(p);
                    match *item {
                        LibItem::Shape(k) => self.insert_stencil(k, Some(w)),
                        LibItem::Glyph(g) => self.insert_icon(g, Some(w)),
                    }
                }
            }
        }
        self.update_connectors();

        self.paint_background(&painter);
        self.paint_items(&painter);
        if !self.export_hide_ui && !self.print_preview_active() {
            self.paint_selection(&painter);
            // aperçu de l'élément en cours de glisser depuis la bibliothèque
            if let (Some(item), Some(p)) = (egui::DragAndDrop::payload::<LibItem>(ui.ctx()), ui.input(|i| i.pointer.hover_pos())) {
                if self.canvas.contains(p) {
                    if let LibItem::Shape(k) = *item {
                        let r = Rect::from_center_size(p, k.default_size());
                        crate::stencils::draw(&painter, k, r, Stroke::new(1.5, k.default_stroke().gamma_multiply(0.6)), k.default_fill().gamma_multiply(0.6), false);
                    }
                }
            }
        }
        self.text_editor(ui);
        self.cell_editor(ui);
        if self.edit_cmd.is_none() && self.cad_zone.is_none() && !self.output_dialog.as_ref().is_some_and(|d| d.print) {
            self.context_menu(ui, &resp);
        }
        self.paint_overlays(ui, &painter);
        if self.tool == Tool::Laser && !self.export_hide_ui {
            self.paint_laser(ui, &painter);
        }
    }

    fn handle_view_input(&mut self, ui: &Ui, resp: &Response) {
        let over_canvas = ui.rect_contains_pointer(self.canvas);
        if over_canvas {
            let (scroll, zd, mods, pos) =
                ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers, i.pointer.hover_pos()));
            if let Some(p) = pos {
                // deux doigts sur la sélection : on la tourne, l'ardoise ne zoome pas
                let mut f = if matches!(self.touch_rotate, Some(Some(_))) { 1.0 } else { zd };
                if mods.shift && scroll.x != 0.0 && scroll.y == 0.0 {
                    self.offset.x -= scroll.x / self.zoom;
                } else if scroll.y != 0.0 {
                    f *= (scroll.y * 0.0022).exp();
                }
                if (f - 1.0).abs() > 1e-4 {
                    self.zoom_at(p, f);
                }
            }
        }
        // Déplacement : clic molette ou clic droit glissé.
        if resp.dragged_by(PointerButton::Middle) || resp.dragged_by(PointerButton::Secondary) {
            self.offset -= resp.drag_delta() / self.zoom;
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
    }

    fn handle_tool_input(&mut self, ui: &Ui, resp: &Response) {
        let ctx = ui.ctx().clone();
        let (mods, press_origin, pointer) = ui.input(|i| (i.modifiers, i.pointer.press_origin(), i.pointer.interact_pos()));
        let space = ui.input(|i| i.key_down(Key::Space)) && !ctx.egui_wants_keyboard_input();
        let panning = self.tool == Tool::Hand || space;

        // ---- survol + curseur
        if matches!(self.drag, Drag::None) {
            self.hovered = None;
            self.cad_hint = None;
            if let Some(p) = ui.input(|i| i.pointer.hover_pos()) {
                if ui.rect_contains_pointer(self.canvas) {
                    let w = self.to_world(p);
                    let mut cursor = None;
                    if panning {
                        cursor = Some(CursorIcon::Grab);
                    } else if self.tool == Tool::Select {
                        if let Some(it) = self.single_selected() {
                            if !it.locked {
                                if let Kind::Arrow { a, b, .. } = it.kind {
                                    if self.to_screen(a).distance(p) < 9.0 || self.to_screen(b).distance(p) < 9.0 {
                                        cursor = Some(CursorIcon::Crosshair);
                                    }
                                }
                                for (h, hp) in self.handles_for(it) {
                                    if hp.distance(p) < crate::layout::handle_hit(&self.ctx) {
                                        cursor = Some(match h {
                                            0 | 4 => CursorIcon::ResizeNwSe,
                                            2 | 6 => CursorIcon::ResizeNeSw,
                                            1 | 5 => CursorIcon::ResizeVertical,
                                            _ => CursorIcon::ResizeHorizontal,
                                        });
                                    }
                                }
                                if cursor.is_none() && crate::table::col_boundary(it, w, 5.0 / self.zoom).is_some() {
                                    cursor = Some(CursorIcon::ResizeColumn);
                                }
                            }
                        }
                        for (h, hp) in self.multi_handles() {
                            if hp.distance(p) < crate::layout::handle_hit(&self.ctx) {
                                cursor = Some(match h {
                                    0 | 4 => CursorIcon::ResizeNwSe,
                                    2 | 6 => CursorIcon::ResizeNeSw,
                                    1 | 5 => CursorIcon::ResizeVertical,
                                    _ => CursorIcon::ResizeHorizontal,
                                });
                            }
                        }
                        if let Some((hp, _, _)) = self.rotate_handle() {
                            if hp.distance(p) < crate::layout::handle_hit(&self.ctx) + 2.0 {
                                cursor = Some(CursorIcon::Grab);
                            }
                        }
                        self.hovered = self.hit_test(w);
                        if cursor.is_none() {
                            if let Some(id) = self.hovered {
                                let it = self.item(id).unwrap();
                                let on_nav = self
                                    .pdf_nav_rects(it)
                                    .map(|(a, b)| a.contains(p) || b.contains(p))
                                    .unwrap_or(false);
                                cursor = Some(if on_nav {
                                    CursorIcon::PointingHand
                                } else if it.locked {
                                    CursorIcon::Default
                                } else {
                                    CursorIcon::Move
                                });
                            }
                        }
                    } else if self.tool == Tool::Text {
                        cursor = Some(CursorIcon::Text);
                    } else if self.tool == Tool::Trim {
                        cursor = Some(CursorIcon::Crosshair);
                    } else if matches!(self.tool, Tool::Measure | Tool::Line | Tool::Arrow) {
                        self.cad_hint = if ui.input(|i| i.modifiers.command) { None } else { self.cad_snap(w, 0) };
                        cursor = Some(CursorIcon::Crosshair);
                    } else {
                        cursor = Some(CursorIcon::Crosshair);
                    }
                    if let Some(c) = cursor {
                        ctx.set_cursor_icon(c);
                    }
                }
            }
        }

        // ---- début de glissé
        if resp.drag_started_by(PointerButton::Primary) {
            if self.editing.is_some() {
                self.stop_edit();
            }
            let origin = press_origin.or(pointer).unwrap_or(self.canvas.center());
            let w = self.to_world(origin);
            // S Pen : bouton maintenu (ou bout gomme) → gomme, quel que soit l'outil
            let tool = if platform::stylus_erasing() { Tool::Eraser } else { self.tool };
            if panning {
                self.drag = Drag::Pan;
            } else {
                match tool {
                    Tool::Select => self.begin_select_drag(origin, w, mods),
                    Tool::Hand => self.drag = Drag::Pan,
                    Tool::Laser | Tool::Trim => {}
                    Tool::Text => {
                        let id = self.add_text_at(w, false);
                        if let Some(it) = self.item_mut(id) {
                            it.rect = Rect::from_min_size(w, vec2(40.0, it.rect.height()));
                        }
                        self.drag = Drag::Create { id, start: w };
                    }
                    Tool::Note => {
                        self.add_note_at(w);
                        self.tool = Tool::Select;
                    }
                    Tool::Shape(k) => {
                        self.checkpoint();
                        let id = self.push_item(
                            Rect::from_two_pos(w, w),
                            Kind::Shape {
                                shape: k,
                                stroke: self.style.color,
                                fill: self.style.fill,
                                width: self.style.width / self.zoom,
                                dashed: self.style.dashed,
                                text: String::new(),
                                size: self.style.font_size / self.zoom,
                                text_color: INK,
                            },
                        );
                        self.selection = vec![id];
                        self.drag = Drag::Create { id, start: w };
                    }
                    Tool::Measure => {
                        self.checkpoint();
                        let a0 = if mods.command { w } else { self.cad_snap(w, 0).unwrap_or(w) };
                        let dim = self.new_dim(a0);
                        let id = self.push_item(
                            Rect::from_two_pos(a0, w),
                            Kind::Arrow { a: a0, b: w, color: DIM_COLOR, width: 1.3 / self.zoom, start: Head::Arrow, end: Head::Arrow, dashed: false, route: Route::Straight, la: None, lb: None, na: None, nb: None, dim: Some(dim) },
                        );
                        self.selection = vec![id];
                        self.drag = Drag::Create { id, start: w };
                    }
                    Tool::Arrow | Tool::Line | Tool::Connector => {
                        self.checkpoint();
                        let (start, end) = if self.tool == Tool::Line { (Head::None, Head::None) } else { (self.style.start, self.style.end) };
                        let (start, end) = if self.tool != Tool::Line && start == Head::None && end == Head::None { (Head::None, Head::Arrow) } else { (start, end) };
                        let route = match self.tool {
                            Tool::Connector => Route::Elbow,
                            Tool::Line => Route::Straight,
                            _ => self.style.route,
                        };
                        // un point du dessin (extrémité, milieu, centre) passe avant l'accroche à un élément
                        let cad_pt = if mods.command { None } else { self.cad_snap(w, 0) };
                        let target = if cad_pt.is_some() { None } else { self.snap_target(w, 0) };
                        let la = target.map(|(id, anchor)| Link { id, anchor });
                        let a0 = match target {
                            Some((tid, Some(an))) => item_anchor(self.item(tid).unwrap(), an),
                            _ => cad_pt.unwrap_or(w),
                        };
                        let id = self.push_item(
                            Rect::from_two_pos(a0, w),
                            Kind::Arrow { a: a0, b: w, color: self.style.color, width: self.style.width / self.zoom, start, end, dashed: self.style.dashed, route, la, lb: None, na: None, nb: None, dim: None },
                        );
                        self.selection = vec![id];
                        self.drag = Drag::Create { id, start: w };
                    }
                    Tool::Eraser => {
                        self.checkpoint();
                        let changed = self.erase_segment(w, w);
                        self.drag = Drag::Erase { last: w, changed };
                    }
                    Tool::Pen | Tool::Marker => {
                        self.checkpoint();
                        let (color, width) = if self.tool == Tool::Marker {
                            (self.style.marker_color, 18.0 / self.zoom)
                        } else {
                            (self.style.color, self.style.width / self.zoom)
                        };
                        let id = self.push_item(Rect::from_two_pos(w, w), Kind::Pen { points: vec![w], color, width });
                        self.selection.clear();
                        self.drag = Drag::Draw { id };
                    }
                }
            }
        }

        // ---- glissé en cours
        if resp.dragged_by(PointerButton::Primary) {
            if let Some(p) = pointer {
                let w = self.to_world(p);
                self.update_drag(resp.drag_delta(), w, mods);
                self.trash_hot = self.trash_target().is_some_and(|(c, r)| p.distance(c) <= r + 12.0);
            }
        }

        // ---- fin de glissé
        if resp.drag_stopped() {
            self.end_drag();
        }

        // ---- clic simple
        if resp.clicked_by(PointerButton::Primary) {
            if let Some(p) = pointer {
                let was_editing = self.editing.is_some();
                if was_editing {
                    self.stop_edit();
                }
                let w = self.to_world(p);
                let tool = if platform::stylus_erasing() { Tool::Eraser } else { self.tool };
                if !panning {
                    match tool {
                        Tool::Select => self.select_click(p, w, mods),
                        Tool::Laser => {}
                        Tool::Eraser => {
                            self.checkpoint();
                            if !self.erase_segment(w, w) {
                                self.undo.pop();
                            }
                        }
                        Tool::Text => {
                            self.add_text_at(w, true);
                            self.tool = Tool::Select;
                        }
                        Tool::Note => {
                            self.add_note_at(w);
                            self.tool = Tool::Select;
                        }
                        Tool::Shape(k) => {
                            self.checkpoint();
                            let size = vec2(180.0, 110.0) / self.zoom;
                            let size = if matches!(k, ShapeKind::Ellipse | ShapeKind::Diamond | ShapeKind::Triangle) { vec2(size.y * 1.2, size.y * 1.2) } else { size };
                            let id = self.push_item(
                                Rect::from_center_size(w, size),
                                Kind::Shape {
                                    shape: k,
                                    stroke: self.style.color,
                                    fill: self.style.fill,
                                    width: self.style.width / self.zoom,
                                    dashed: self.style.dashed,
                                    text: String::new(),
                                    size: self.style.font_size / self.zoom,
                                    text_color: INK,
                                },
                            );
                            self.selection = vec![id];
                            self.tool = Tool::Select;
                        }
                        Tool::Pen | Tool::Marker => {
                            self.checkpoint();
                            let (color, width) = if self.tool == Tool::Marker { (self.style.marker_color, 18.0 / self.zoom) } else { (self.style.color, self.style.width / self.zoom) };
                            self.push_item(Rect::from_two_pos(w, w), Kind::Pen { points: vec![w], color, width });
                        }
                        Tool::Arrow | Tool::Line | Tool::Connector => self.toast("Cliquez-glissez d'un élément à un autre pour les relier"),
                        Tool::Trim => self.trim_at(w),
                        Tool::Measure => self.toast("Glissez d'un point à l'autre pour coter (les extrémités s'accrochent au dessin)"),
                        Tool::Hand => {}
                    }
                }
            }
        }

        // ---- double-clic
        if resp.double_clicked_by(PointerButton::Primary) && self.tool == Tool::Select && !panning {
            if let Some(p) = pointer {
                let w = self.to_world(p);
                match self.hit_test(w) {
                    Some(id) => {
                        let it = self.item(id).unwrap();
                        let on_nav = self.pdf_nav_rects(it).map(|(a, b)| a.contains(p) || b.contains(p)).unwrap_or(false);
                        if on_nav {
                            // un double-clic sur ◀ ▶ = deux pages
                        } else {
                            match it.kind {
                                Kind::Text { .. } | Kind::Note { .. } | Kind::Shape { .. } => self.start_edit(id),
                                Kind::Table { .. } => {
                                    if let Some((r, c)) = crate::table::cell_at(it, w) {
                                        self.start_cell_edit(id, r, c);
                                    }
                                }
                                Kind::File { .. } | Kind::Link { .. } => self.actions.push(Action::OpenItem(id)),
                                Kind::Image { .. } => self.actions.push(Action::FocusItem(id)),
                                _ => {}
                            }
                        }
                    }
                    None => {
                        self.add_text_at(w, true);
                    }
                }
            }
        }

        // ---- clic droit : sélectionne ce qui est sous le pointeur
        if resp.secondary_clicked() {
            if let Some(p) = pointer {
                self.stop_edit();
                let w = self.to_world(p);
                self.menu_world = Some(w);
                match self.hit_test(w) {
                    Some(id) => {
                        if !self.selection.contains(&id) {
                            self.selection = vec![id];
                        }
                    }
                    None => self.selection.clear(),
                }
            }
        }
    }

    fn begin_select_drag(&mut self, origin: Pos2, w: Pos2, mods: egui::Modifiers) {
        // Poignée de rotation
        if let Some((hp, pivot, base)) = self.rotate_handle() {
            if hp.distance(origin) < crate::layout::handle_hit(&self.ctx) + 2.0 {
                self.checkpoint();
                let orig: Vec<Item> = self.items.iter().filter(|i| self.selection.contains(&i.id) && !i.locked).cloned().collect();
                let v = w - pivot;
                self.drag = Drag::Rotate { pivot, start_angle: v.y.atan2(v.x), base, orig };
                return;
            }
        }
        // Poignées de la sélection multiple
        for (h, hp) in self.multi_handles() {
            if hp.distance(origin) < crate::layout::handle_hit(&self.ctx) {
                let bbox = self.multi_bbox().unwrap();
                self.checkpoint();
                let orig: Vec<Item> = self.items.iter().filter(|i| self.selection.contains(&i.id)).cloned().collect();
                self.drag = Drag::ResizeMulti { handle: h, orig, bbox, start: w };
                return;
            }
        }
        // Poignées de la sélection unique
        if let Some(it) = self.single_selected().cloned() {
            if !it.locked {
                if let Kind::Arrow { a, b, .. } = it.kind {
                    if self.to_screen(b).distance(origin) < 9.0 {
                        self.checkpoint();
                        self.drag = Drag::ArrowEnd { id: it.id, end_b: true };
                        return;
                    }
                    if self.to_screen(a).distance(origin) < 9.0 {
                        self.checkpoint();
                        self.drag = Drag::ArrowEnd { id: it.id, end_b: false };
                        return;
                    }
                }
                for (h, hp) in self.handles_for(&it) {
                    if hp.distance(origin) < crate::layout::handle_hit(&self.ctx) {
                        self.checkpoint();
                        self.drag = Drag::Resize { id: it.id, handle: h, orig: it.clone(), start: w };
                        return;
                    }
                }
                if let (Some(col), Kind::Table { col_w, .. }) = (crate::table::col_boundary(&it, w, 5.0 / self.zoom), &it.kind) {
                    self.checkpoint();
                    self.drag = Drag::ColResize { id: it.id, col, start: w.x, orig: col_w.clone() };
                    return;
                }
            }
        }
        match self.hit_test(w) {
            Some(id) => {
                if !self.selection.contains(&id) {
                    if mods.shift || mods.command {
                        self.selection.push(id);
                    } else {
                        self.selection = vec![id];
                        self.table_cursor = None;
                    }
                    self.expand_groups();
                }
                if self.item(id).map(|i| i.locked).unwrap_or(false) {
                    self.selection.retain(|s| *s != id);
                    self.drag = Drag::Band { start: w, cur: w, base: if mods.shift { self.selection.clone() } else { Vec::new() } };
                    return;
                }
                self.checkpoint();
                if mods.alt {
                    // Alt + glisser : duplique
                    let src: Vec<Item> = self.items.iter().filter(|i| self.selection.contains(&i.id)).cloned().collect();
                    self.selection = self.clone_items(&src, Vec2::ZERO);
                }
                // Une flèche déplacée seule se détache des éléments qui ne bougent pas
                let moving: HashSet<u64> = self.items.iter().filter(|i| self.selection.contains(&i.id) && !i.locked).map(|i| i.id).collect();
                for it in self.items.iter_mut().filter(|i| moving.contains(&i.id)) {
                    if let Kind::Arrow { la, lb, .. } = &mut it.kind {
                        if la.map(|l| !moving.contains(&l.id)).unwrap_or(false) {
                            *la = None;
                        }
                        if lb.map(|l| !moving.contains(&l.id)).unwrap_or(false) {
                            *lb = None;
                        }
                    }
                }
                let orig: Vec<Item> = self.items.iter().filter(|i| moving.contains(&i.id)).cloned().collect();
                let mut bbox = orig.first().map(|i| i.rect).unwrap_or(Rect::NOTHING);
                for o in &orig {
                    bbox = bbox.union(o.rect);
                }
                self.drag = Drag::Move { start: w, orig, bbox };
            }
            None => {
                let base = if mods.shift || mods.command { self.selection.clone() } else { Vec::new() };
                self.selection = base.clone();
                self.table_cursor = None;
                self.drag = Drag::Band { start: w, cur: w, base };
            }
        }
    }

    fn update_drag(&mut self, delta: Vec2, w: Pos2, mods: egui::Modifiers) {
        let mut drag = std::mem::replace(&mut self.drag, Drag::None);
        let zoom = self.zoom;
        match &mut drag {
            Drag::None => {}
            Drag::Pan => {
                self.offset -= delta / zoom;
                self.ctx.set_cursor_icon(CursorIcon::Grabbing);
            }
            Drag::Move { start, orig, bbox } => {
                let mut d = w - *start;
                if mods.shift {
                    if d.x.abs() > d.y.abs() {
                        d.y = 0.0
                    } else {
                        d.x = 0.0
                    }
                }
                if !mods.command {
                    let moving: HashSet<u64> = orig.iter().map(|o| o.id).collect();
                    d = self.snap_move(d, *bbox, &moving);
                } else {
                    self.guides.clear();
                }
                for o in orig.iter() {
                    if let Some(it) = self.item_mut(o.id) {
                        *it = o.clone();
                        it.translate(d);
                    }
                }
                self.mark_dirty();
                self.ctx.set_cursor_icon(CursorIcon::Grabbing);
            }
            Drag::Resize { id, handle, orig, start } => {
                // élément tourné : le déplacement est ramené dans son repère droit
                let rot = if orig.rotates_as_box() { orig.rotation } else { 0.0 };
                let d = rotate_point((w - *start).to_pos2(), Pos2::ZERO, -rot).to_vec2();
                // garde le bord opposé immobile sur l'ardoise malgré la rotation
                let fix = |nr: Rect| -> Rect {
                    if rot == 0.0 {
                        return nr;
                    }
                    let dc = nr.center() - orig.rect.center();
                    nr.translate(rotate_point(dc.to_pos2(), Pos2::ZERO, rot).to_vec2() - dc)
                };
                let min = 8.0 / zoom;
                let crop = self.crop_mode && matches!(orig.kind, Kind::Image { .. });
                if crop {
                    let (nr, nuv) = crop_resize(orig, *handle, d, min);
                    let nr = fix(nr);
                    if let Some(it) = self.item_mut(*id) {
                        it.rect = nr;
                        if let Kind::Image { uv, .. } = &mut it.kind {
                            *uv = nuv;
                        }
                    }
                } else {
                    let (hx, hy) = HANDLE_DIRS[*handle];
                    let keep = match orig.kind {
                        Kind::Image { .. } => !mods.shift,
                        Kind::Icon { .. } | Kind::Cad { .. } => true,
                        Kind::Text { .. } | Kind::Table { .. } => hx != 0.0 && hy != 0.0,
                        _ => mods.shift,
                    };
                    let nr = fix(resize_rect(orig.rect, *handle, d, keep, min));
                    let orig_c = orig.clone();
                    if matches!(orig.kind, Kind::Table { .. }) && hy != 0.0 {
                        let scaled = Item::scaled(&orig_c, orig_c.rect, nr);
                        if let Some(it) = self.item_mut(*id) {
                            *it = scaled;
                        }
                    } else if let Some(it) = self.item_mut(*id) {
                        it.resize_from(&orig_c, nr);
                        if let (Kind::Text { size, .. }, Kind::Text { size: os, .. }) = (&mut it.kind, &orig_c.kind) {
                            if hy != 0.0 {
                                *size = (os * nr.width() / orig_c.rect.width().max(0.001)).max(1.0 / zoom);
                            }
                        }
                        if let Kind::Pen { .. } = it.kind {
                            // garde le rectangle tel quel (épaisseur incluse)
                        }
                    }
                }
                self.mark_dirty();
            }
            Drag::Rotate { pivot, start_angle, base, orig } => {
                let v = w - *pivot;
                let mut delta = v.y.atan2(v.x) - *start_angle;
                if mods.shift {
                    // crans de 15° sur l'angle final
                    let step = 15f32.to_radians();
                    delta = ((*base + delta) / step).round() * step - *base;
                }
                let (pv, list) = (*pivot, orig.clone());
                for o in list {
                    let mut n = o.clone();
                    n.rotate_about(pv, delta);
                    if let Some(it) = self.item_mut(o.id) {
                        *it = n;
                    }
                }
                self.ctx.set_cursor_icon(CursorIcon::Grabbing);
                self.mark_dirty();
            }
            Drag::ResizeMulti { handle, orig, bbox, start } => {
                let d = w - *start;
                let nb = resize_rect(*bbox, *handle, d, !mods.shift, 8.0 / zoom);
                for o in orig.iter() {
                    let sc = Item::scaled(o, *bbox, nb);
                    if let Some(it) = self.item_mut(o.id) {
                        *it = sc;
                    }
                }
                self.mark_dirty();
            }
            Drag::ColResize { id, col, start, orig } => {
                let dx = w.x - *start;
                let (c, o) = (*col, orig.clone());
                if let Some(it) = self.item_mut(*id) {
                    if let Kind::Table { col_w, size, .. } = &mut it.kind {
                        col_w[c] = (o[c] + dx).max(*size * 2.0);
                    }
                    it.refresh_bounds();
                }
                self.mark_dirty();
            }
            Drag::ArrowEnd { id, end_b } => {
                let (eb, aid) = (*end_b, *id);
                let is_dim = matches!(self.item(aid).map(|i| &i.kind), Some(Kind::Arrow { dim: Some(_), .. }));
                self.cad_hint = if mods.command { None } else { self.cad_snap(w, aid) };
                let target = if mods.command || is_dim || self.cad_hint.is_some() { None } else { self.snap_target(w, aid) };
                let w = self.cad_hint.unwrap_or(w);
                self.snap_hint = target;
                let tpos = target.and_then(|(tid, an)| an.map(|an| item_anchor(self.item(tid).unwrap(), an)));
                if let Some(it) = self.item_mut(aid) {
                    if let Kind::Arrow { a, b, la, lb, .. } = &mut it.kind {
                        let link = target.map(|(tid, anchor)| Link { id: tid, anchor });
                        if eb {
                            *lb = link;
                            *b = tpos.unwrap_or(if mods.shift { snap_angle(*a, w) } else { w });
                        } else {
                            *la = link;
                            *a = tpos.unwrap_or(if mods.shift { snap_angle(*b, w) } else { w });
                        }
                    }
                    it.refresh_bounds();
                }
                self.mark_dirty();
            }
            Drag::Band { start, cur, base } => {
                *cur = w;
                let band = Rect::from_two_pos(*start, *cur);
                let mut sel = base.clone();
                for it in &self.items {
                    if !it.locked && !it.hidden && band.intersects(it.aabb()) && !sel.contains(&it.id) {
                        // Pour les traits, il faut qu'ils soient vraiment dans la zone
                        let inside = match &it.kind {
                            Kind::Arrow { a, b, .. } => band.contains(*a) || band.contains(*b) || band.contains(a.lerp(*b, 0.5)),
                            Kind::Pen { points, .. } => points.iter().any(|p| band.contains(*p)),
                            _ => true,
                        };
                        if inside {
                            sel.push(it.id);
                        }
                    }
                }
                self.selection = sel;
            }
            Drag::Create { id, start } => {
                let s = *start;
                // connecteurs : accroche de l'extrémité à l'élément visé
                if matches!(self.item(*id).map(|i| &i.kind), Some(Kind::Arrow { .. })) {
                    let aid = *id;
                    let is_dim = matches!(self.item(aid).map(|i| &i.kind), Some(Kind::Arrow { dim: Some(_), .. }));
                    self.cad_hint = if mods.command { None } else { self.cad_snap(w, aid) };
                    let target = if mods.command || is_dim || self.cad_hint.is_some() { None } else { self.snap_target(w, aid) };
                    let w = self.cad_hint.unwrap_or(w);
                    let target = target.filter(|(tid, _)| match self.item(aid).map(|i| &i.kind) {
                        Some(Kind::Arrow { la, .. }) => la.map(|l| l.id != *tid).unwrap_or(true),
                        _ => true,
                    });
                    self.snap_hint = target;
                    let tpos = target.and_then(|(tid, an)| an.map(|an| item_anchor(self.item(tid).unwrap(), an)));
                    if let Some(it) = self.item_mut(aid) {
                        if let Kind::Arrow { a, b, lb, .. } = &mut it.kind {
                            *lb = target.map(|(tid, anchor)| Link { id: tid, anchor });
                            *b = tpos.unwrap_or(if mods.shift { snap_angle(*a, w) } else { w });
                        }
                        it.refresh_bounds();
                    }
                }
                if let Some(it) = self.item_mut(*id) {
                    match &mut it.kind {
                        Kind::Shape { .. } => {
                            let mut e = w;
                            if mods.shift {
                                let d = w - s;
                                let m = d.x.abs().max(d.y.abs());
                                e = s + vec2(m * d.x.signum(), m * d.y.signum());
                            }
                            it.rect = Rect::from_two_pos(s, e);
                        }
                        Kind::Arrow { .. } => {}
                        Kind::Text { .. } => {
                            let x0 = s.x.min(w.x);
                            let wd = (w.x - s.x).abs().max(40.0 / zoom);
                            it.rect = Rect::from_min_size(pos2(x0, it.rect.min.y), vec2(wd, it.rect.height()));
                        }
                        _ => {}
                    }
                }
            }
            Drag::Erase { last, changed } => {
                let a = *last;
                *changed |= self.erase_segment(a, w);
                *last = w;
            }
            Drag::Draw { id } => {
                let min_d = 1.5 / zoom;
                if let Some(it) = self.item_mut(*id) {
                    if let Kind::Pen { points, .. } = &mut it.kind {
                        let mut p = w;
                        if mods.shift && !points.is_empty() {
                            p = snap_angle(points[0], w);
                            points.truncate(1);
                        }
                        if points.last().map(|l| l.distance(p) > min_d).unwrap_or(true) {
                            points.push(p);
                        }
                    }
                    it.refresh_bounds();
                }
            }
        }
        self.drag = drag;
    }

    fn end_drag(&mut self) {
        let drag = std::mem::replace(&mut self.drag, Drag::None);
        self.guides.clear();
        self.snap_hint = None;
        self.cad_hint = None;
        match drag {
            Drag::Erase { changed, .. } => {
                if !changed {
                    self.undo.pop();
                }
            }
            Drag::Move { orig, .. } => {
                if std::mem::take(&mut self.trash_hot) && self.trash_enabled() {
                    // relâché sur la corbeille : suppression (le point d'annulation
                    // posé au début du glissé permet de tout récupérer avec Annuler)
                    let ids: HashSet<u64> = orig.iter().map(|o| o.id).collect();
                    let before = self.items.len();
                    self.items.retain(|i| !ids.contains(&i.id) || i.locked);
                    let n = before - self.items.len();
                    self.selection.retain(|id| self.items.iter().any(|i| i.id == *id));
                    self.mark_dirty();
                    if n == 0 {
                        self.toast("Élément verrouillé");
                    } else {
                        self.toast(if n == 1 { "Élément supprimé (Annuler pour le récupérer)".to_string() } else { format!("{n} éléments supprimés (Annuler pour les récupérer)") });
                    }
                    return;
                }
                let moved = orig.iter().any(|o| self.item(o.id).map(|i| i.rect != o.rect).unwrap_or(false));
                if !moved {
                    self.undo.pop();
                }
            }
            Drag::Create { id, start } => {
                let Some(it) = self.item(id).cloned() else { return };
                match it.kind {
                    Kind::Arrow { a, b, .. } => {
                        if a.distance(b) * self.zoom < 6.0 {
                            if let Some(i) = self.idx(id) {
                                self.items.remove(i);
                            }
                            self.undo.pop();
                            self.selection.clear();
                        } else if self.tool != Tool::Measure {
                            // la cote reste active : on enchaîne les mesures
                            self.tool = Tool::Select;
                        }
                    }
                    Kind::Shape { shape, .. } => {
                        if it.rect.width() * self.zoom < 6.0 || it.rect.height() * self.zoom < 6.0 {
                            let size = if shape == ShapeKind::Rect || shape == ShapeKind::RoundRect { vec2(180.0, 110.0) } else { vec2(130.0, 130.0) } / self.zoom;
                            if let Some(i) = self.item_mut(id) {
                                i.rect = Rect::from_center_size(start, size);
                            }
                        }
                        self.tool = Tool::Select;
                    }
                    Kind::Text { .. } => {
                        self.tool = Tool::Select;
                        self.start_edit(id);
                    }
                    _ => {}
                }
            }
            Drag::Draw { id } => {
                let eps = 0.7 / self.zoom;
                if let Some(it) = self.item_mut(id) {
                    if let Kind::Pen { points, .. } = &mut it.kind {
                        *points = simplify(points, eps);
                    }
                    it.refresh_bounds();
                }
            }
            Drag::Resize { id, .. } => {
                if let Some(it) = self.item_mut(id) {
                    if let Kind::File { auto_size, .. } = &mut it.kind {
                        *auto_size = false;
                    }
                }
            }
            _ => {}
        }
    }

    fn select_click(&mut self, p: Pos2, w: Pos2, mods: egui::Modifiers) {
        match self.hit_test(w) {
            Some(id) => {
                // boutons de pages PDF
                if let Some(it) = self.item(id) {
                    if let Some((prev, next)) = self.pdf_nav_rects(it) {
                        if prev.contains(p) {
                            self.actions.push(Action::Page(id, -1));
                            self.selection = vec![id];
                            return;
                        }
                        if next.contains(p) {
                            self.actions.push(Action::Page(id, 1));
                            self.selection = vec![id];
                            return;
                        }
                    }
                }
                if mods.shift || mods.command {
                    if let Some(pos) = self.selection.iter().position(|s| *s == id) {
                        self.selection.remove(pos);
                    } else {
                        self.selection.push(id);
                        self.expand_groups();
                    }
                } else {
                    let it = self.item(id).unwrap().clone();
                    let was_only = self.selection == [id];
                    if let Kind::Table { .. } = it.kind {
                        if was_only {
                            // second clic sur un tableau : choix de la cellule courante
                            self.table_cursor = crate::table::cell_at(&it, w).map(|(r, c)| (id, r, c));
                            return;
                        }
                        self.table_cursor = None;
                    }
                    if let Some(g) = it.group {
                        let members: HashSet<u64> = self.items.iter().filter(|i| i.group == Some(g)).map(|i| i.id).collect();
                        let sel: HashSet<u64> = self.selection.iter().copied().collect();
                        if sel == members && members.len() > 1 {
                            // clic dans un groupe déjà sélectionné : sélection de l'élément seul
                            self.selection = vec![id];
                            return;
                        }
                    }
                    self.selection = vec![id];
                    self.expand_groups();
                }
            }
            None => {
                if !(mods.shift || mods.command) {
                    self.selection.clear();
                    self.crop_mode = false;
                    self.table_cursor = None;
                }
            }
        }
    }

    // ================================================================ menu contextuel

    fn context_menu(&mut self, _ui: &Ui, resp: &Response) {
        // Au doigt, un appui long ouvre le menu (équivalent du clic droit) et
        // sélectionne d'abord ce qui est sous le doigt.
        let long = resp.long_touched();
        if long {
            if let Some(p) = resp.interact_pointer_pos() {
                self.stop_edit();
                let w = self.to_world(p);
                self.menu_world = Some(w);
                match self.hit_test(w) {
                    Some(id) => {
                        if !self.selection.contains(&id) {
                            self.selection = vec![id];
                        }
                    }
                    None => self.selection.clear(),
                }
            }
        }
        let open = if resp.secondary_clicked() || long {
            Some(egui::SetOpenCommand::Bool(true))
        } else if resp.clicked() {
            Some(egui::SetOpenCommand::Bool(false))
        } else {
            None
        };
        egui::Popup::context_menu(resp).open_memory(open).show(|ui| {
            ui.set_min_width(210.0);
            let sel = self.selection.clone();
            let act = |ui: &mut Ui, label: &str, shortcut: &str, a: Action, actions: &mut Vec<Action>| {
                if ui.add(egui::Button::new(label).shortcut_text(shortcut)).clicked() {
                    actions.push(a);
                    ui.close();
                }
            };
            let mut actions = Vec::new();
            if !sel.is_empty() {
                let single = if sel.len() == 1 { self.item(sel[0]).cloned() } else { None };
                if let Some(it) = &single {
                    match &it.kind {
                        Kind::File { path, .. } => {
                            act(ui, "📂 Ouvrir le fichier", "Double-clic", Action::OpenItem(it.id), &mut actions);
                            let ext = platform::ext_of(std::path::Path::new(path));
                            if matches!(ext.as_str(), "xlsx" | "xlsm" | "xls" | "xlsb" | "ods" | "csv" | "tsv") {
                                act(ui, "📊 Convertir en tableau modifiable", "", Action::TableFromFile(it.id), &mut actions);
                            }
                            act(ui, "🔍 Afficher dans l'explorateur", "", Action::RevealItem(it.id), &mut actions);
                            act(ui, "🔄 Actualiser l'aperçu", "", Action::RefreshPreview(it.id), &mut actions);
                            ui.separator();
                        }
                        Kind::Cad { .. } => {
                            act(ui, "✏ Modifier une zone…", "", Action::CadZone(it.id), &mut actions);
                            act(ui, "✏ Modifier le dessin (décomposer)", "", Action::ExplodeCad(it.id), &mut actions);
                            act(ui, "📐 Exporter en DWG / DXF…", "", Action::ExportCad, &mut actions);
                            ui.separator();
                        }
                        Kind::Link { .. } => {
                            act(ui, "🌐 Ouvrir le lien", "Double-clic", Action::OpenItem(it.id), &mut actions);
                            ui.separator();
                        }
                        Kind::Table { .. } => {
                            use crate::table::TableOp;
                            ui.label(egui::RichText::new("Cellule sélectionnée (clic sur une cellule)").weak().small());
                            act(ui, "Insérer une ligne au-dessus", "", Action::Table(it.id, TableOp::RowAbove), &mut actions);
                            act(ui, "Insérer une ligne en dessous", "", Action::Table(it.id, TableOp::RowBelow), &mut actions);
                            act(ui, "Insérer une colonne à gauche", "", Action::Table(it.id, TableOp::ColLeft), &mut actions);
                            act(ui, "Insérer une colonne à droite", "", Action::Table(it.id, TableOp::ColRight), &mut actions);
                            act(ui, "Supprimer la ligne", "", Action::Table(it.id, TableOp::DelRow), &mut actions);
                            act(ui, "Supprimer la colonne", "", Action::Table(it.id, TableOp::DelCol), &mut actions);
                            act(ui, "📋 Copier pour Excel", "", Action::CopyTableTsv(it.id), &mut actions);
                            ui.separator();
                        }
                        Kind::Arrow { la, lb, .. } if la.is_some() || lb.is_some() => {
                            act(ui, "✂ Détacher des éléments", "", Action::Detach(it.id), &mut actions);
                            ui.separator();
                        }
                        Kind::Image { .. } => {
                            act(ui, "📋 Copier l'image", "", Action::CopyImage(it.id), &mut actions);
                            act(ui, "💾 Enregistrer l'image sous…", "", Action::SaveImageAs(it.id), &mut actions);
                            act(ui, "↻ Pivoter de 90°", "", Action::RotateImage(it.id), &mut actions);
                            act(ui, "🔤 Extraire le texte", "", Action::OcrImage(it.id), &mut actions);
                            act(ui, "1:1 Taille réelle", "", Action::ImageRealSize(it.id), &mut actions);
                            ui.separator();
                        }
                        Kind::Text { .. } | Kind::Note { .. } | Kind::Shape { .. } => {
                            act(ui, "✏ Modifier le texte", "Entrée", Action::EditItem(it.id), &mut actions);
                            ui.separator();
                        }
                        _ => {}
                    }
                }
                if sel.len() > 1 {
                    act(ui, "⊞ Grouper", "Ctrl+G", Action::Group, &mut actions);
                }
                if self.items.iter().any(|i| sel.contains(&i.id) && i.group.is_some()) {
                    act(ui, "Dissocier le groupe", "Ctrl+Maj+G", Action::Ungroup, &mut actions);
                }
                act(ui, "Couper", "Ctrl+X", Action::Cut, &mut actions);
                act(ui, "Copier", "Ctrl+C", Action::Copy, &mut actions);
                act(ui, "Dupliquer", "Ctrl+D", Action::Duplicate, &mut actions);
                act(ui, "Supprimer", "Suppr", Action::Delete, &mut actions);
                ui.separator();
                ui.menu_button("📐 Modifier (CAO)", |ui| {
                    ui.set_min_width(230.0);
                    use crate::cad_edit::EditOp;
                    act(ui, "↔ Déplacer (point de base)", "", Action::EditCmd(EditOp::Move), &mut actions);
                    act(ui, "📋 Copier (point de base)", "", Action::EditCmd(EditOp::Copy), &mut actions);
                    act(ui, "⟳ Rotation (point de base)", "", Action::EditCmd(EditOp::Rotate), &mut actions);
                    act(ui, "🔍 Échelle (point de base)", "", Action::EditCmd(EditOp::Scale), &mut actions);
                });
                ui.menu_button("Calques", |ui| {
                    ui.set_min_width(230.0);
                    act(ui, "⏫ Premier plan", "PgPréc", Action::BringFront, &mut actions);
                    act(ui, "⏶ Monter d'un niveau", "Ctrl+PgPréc", Action::Forward, &mut actions);
                    act(ui, "⏷ Descendre d'un niveau", "Ctrl+PgSuiv", Action::Backward, &mut actions);
                    act(ui, "⏬ Arrière-plan", "PgSuiv", Action::SendBack, &mut actions);
                    ui.separator();
                    act(ui, "Panneau des calques", "F7", Action::ToggleLayers, &mut actions);
                });
                act(ui, "🚫 Masquer", "Ctrl+H", Action::ToggleHide, &mut actions);
                let locked = self.items.iter().filter(|i| sel.contains(&i.id)).all(|i| i.locked);
                act(ui, if locked { "🔓 Déverrouiller" } else { "🔒 Verrouiller" }, "Ctrl+L", Action::ToggleLock, &mut actions);
                act(ui, "Centrer la vue dessus", "", Action::ZoomFit, &mut actions);
                act(ui, "🖶 Imprimer / exporter la sélection…", "", Action::Print, &mut actions);
            } else {
                act(ui, "Coller ici", "Ctrl+V", Action::Paste, &mut actions);
                act(ui, "Coller comme texte", "Ctrl+Maj+V", Action::PasteText, &mut actions);
                ui.separator();
                if ui.button("T  Ajouter un texte ici").clicked() {
                    let w = self.menu_world.unwrap_or(self.view_world().center());
                    self.add_text_at(w, true);
                    ui.close();
                }
                if ui.button("📝 Ajouter une note ici").clicked() {
                    let w = self.menu_world.unwrap_or(self.view_world().center());
                    self.add_note_at(w);
                    ui.close();
                }
                act(ui, "🖼 Insérer une image…", "", Action::InsertImage, &mut actions);
                act(ui, "📄 Insérer un fichier / PDF…", "", Action::InsertFile, &mut actions);
                act(ui, "🔗 Insérer un lien…", "", Action::InsertLink, &mut actions);
                act(ui, "▦ Insérer un tableau", "", Action::InsertTable, &mut actions);
                act(ui, "📊 Importer un tableau Excel / CSV…", "", Action::ImportTable, &mut actions);
                if ui.button("★ Bibliothèque de formes").clicked() {
                    self.show_library = true;
                    ui.close();
                }
                ui.separator();
                act(ui, "Tout sélectionner", "Ctrl+A", Action::SelectAll, &mut actions);
                act(ui, "Tout afficher", "Ctrl+1", Action::ZoomFit, &mut actions);
            }
            if actions.contains(&Action::Paste) || actions.contains(&Action::PasteText) {
                self.paste_at = self.menu_world;
            }
            self.actions.extend(actions);
        });
    }

    // ================================================================ édition de texte

    fn text_editor(&mut self, ui: &mut Ui) {
        let Some(id) = self.editing else { return };
        let Some(item) = self.item(id).cloned() else {
            self.editing = None;
            return;
        };
        let z = self.zoom;
        let sr = self.rect_to_screen(item.rect);
        let fx = item.kind.text_fx().unwrap_or_default();
        let (mut text, fs_world, color, center) = match &item.kind {
            Kind::Text { text, size, color, .. } => (text.clone(), *size, self.ink(*color), false),
            Kind::Note { text, size, .. } => (text.clone(), *size, Color32::from_gray(30), false),
            Kind::Shape { text, size, text_color, fill, shape, .. } => (text.clone(), *size, self.shape_label_color(*shape, *text_color, *fill), true),
            _ => {
                self.editing = None;
                return;
            }
        };
        let label_pos = match &item.kind {
            Kind::Shape { shape, .. } => shape.label_pos(),
            _ => crate::stencils::LabelPos::Center,
        };
        let fs = qsize(fs_world * z).max(6.0);
        let family = if fx.bold { FontFamily::Name("bold".into()) } else { FontFamily::Proportional };
        let font = FontId::new(fs, family);
        let pad = match item.kind {
            Kind::Text { .. } => 4.0 * z,
            Kind::Note { shape, .. } => shape.pad(item.rect) * z,
            _ => 8.0 * z,
        };
        let styled = matches!(item.kind, Kind::Text { .. } | Kind::Note { .. });
        let inner_w = match label_pos {
            crate::stencils::LabelPos::Below => (sr.width() * 2.2).max(80.0),
            _ => (sr.width() - 2.0 * pad).max(20.0),
        };
        let inner = if label_pos == crate::stencils::LabelPos::Below {
            Rect::from_min_size(pos2(sr.center().x - inner_w / 2.0, sr.max.y + 3.0 * z), vec2(inner_w, fs * 1.3))
        } else if label_pos == crate::stencils::LabelPos::Top {
            Rect::from_min_size(sr.min + vec2(pad, 6.0 * z), vec2(inner_w, fs * 1.3))
        } else if center {
            let g = ui.painter().layout(if text.is_empty() { " ".into() } else { text.clone() }, font.clone(), color, inner_w);
            let h = g.size().y.max(fs);
            Rect::from_center_size(sr.center(), vec2(inner_w, h))
        } else {
            Rect::from_min_size(sr.min + vec2(pad, pad), vec2(inner_w, (sr.height() - 2.0 * pad).max(fs)))
        };
        let mut te = TextEdit::multiline(&mut text)
            .id(Id::new(("ardoise_edit", id)))
            .font(font)
            .text_color(color)
            .frame(egui::Frame::NONE)
            .background_color(Color32::TRANSPARENT)
            .margin(egui::Margin::ZERO)
            .desired_rows(1)
            .desired_width(inner_w)
            .lock_focus(true);
        if center {
            te = te.horizontal_align(Align::Center);
        }
        // gras / italique / souligné / barré / alignement visibles pendant la saisie
        let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| ui.fonts_mut(|f| f.layout_job(fx_job(buf.as_str(), fs, color, fx, wrap)));
        if styled {
            te = te.layouter(&mut layouter);
        }
        let resp = ui.put(inner, te);
        if self.edit_focus {
            resp.request_focus();
            self.edit_focus = false;
        }
        if resp.changed() {
            self.checkpoint_tag("typing");
            if let Some(it) = self.item_mut(id) {
                if let Some(t) = it.text_mut() {
                    *t = text;
                }
            }
        }
        // ajuste la hauteur (calculée à 100 %, comme à l'affichage)
        if styled {
            if let Some(it) = self.item(id).cloned() {
                let t = match &it.kind {
                    Kind::Text { text, .. } | Kind::Note { text, .. } => Some(text.as_str()),
                    _ => None,
                };
                if let (Some(t), Some(fx)) = (t, it.kind.text_fx()) {
                    let size = fs_world;
                    let pad_w = if let Kind::Note { shape, .. } = it.kind { shape.pad(it.rect) } else { 4.0 };
                    let (_, h_ref) = stable_lines(ui.painter(), t, size, fx, it.rect.width() - 2.0 * pad_w);
                    let h = h_ref.max(fs_world * 1.2) + 2.0 * pad_w;
                    if let Some(it) = self.item_mut(id) {
                        match it.kind {
                            Kind::Text { .. } => it.rect.set_height(h),
                            Kind::Note { .. } => {
                                let min_h = it.rect.width();
                                it.rect.set_height(h.max(min_h));
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        let done = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape) || i.consume_key(egui::Modifiers::COMMAND, Key::Enter));
        if done || (resp.lost_focus() && !resp.has_focus()) {
            self.stop_edit();
        }
    }

    // ================================================================ rendu

    pub fn shape_label_color(&self, shape: ShapeKind, text_color: Color32, fill: Color32) -> Color32 {
        if text_color == INK && fill.a() >= 150 && shape.label_pos() != crate::stencils::LabelPos::Below {
            contrast_on(fill)
        } else {
            self.ink(text_color)
        }
    }

    fn paint_background(&self, painter: &Painter) {
        let bg = if self.render_white {
            Color32::WHITE
        } else if self.dark {
            Color32::from_rgb(30, 31, 34)
        } else {
            Color32::from_rgb(248, 248, 245)
        };
        painter.rect_filled(self.canvas, 0.0, bg);
        if !self.show_grid || self.export_hide_ui || self.print_preview_active() {
            return;
        }
        let mut step = 24.0;
        while step * self.zoom < 14.0 {
            step *= 4.0;
        }
        while step * self.zoom > 96.0 {
            step /= 4.0;
        }
        let view = self.view_world();
        let x0 = (view.min.x / step).floor() * step;
        let y0 = (view.min.y / step).floor() * step;
        let nx = ((view.max.x - x0) / step).ceil() as usize + 1;
        let ny = ((view.max.y - y0) / step).ceil() as usize + 1;
        if nx * ny > 60_000 {
            return;
        }
        let dot = if self.dark { Color32::from_gray(62) } else { Color32::from_gray(205) };
        let r = 1.1;
        let mut mesh = Mesh::default();
        for ix in 0..nx {
            for iy in 0..ny {
                let p = self.to_screen(pos2(x0 + ix as f32 * step, y0 + iy as f32 * step));
                mesh.add_colored_rect(Rect::from_center_size(p, vec2(r * 2.0, r * 2.0)), dot);
            }
        }
        painter.add(Shape::mesh(mesh));
    }

    fn paint_items(&mut self, painter: &Painter) {
        let view = self.canvas.expand(40.0);
        let z = self.zoom;
        let mut height_updates: Vec<(u64, f32)> = Vec::new();
        let mut row_updates: Vec<(u64, usize, f32)> = Vec::new();
        let card_bg = if self.dark { Color32::from_rgb(44, 45, 50) } else { Color32::WHITE };
        let card_border = if self.dark { Color32::from_gray(70) } else { Color32::from_gray(214) };
        let sub_text = if self.dark { Color32::from_gray(160) } else { Color32::from_gray(110) };
        let shadow = Shadow { offset: [0, 2], blur: 10, spread: 0, color: Color32::from_black_alpha(if self.dark { 90 } else { 38 }) };

        // Éléments tournés : on les dessine droits, puis on tourne les formes produites
        // (voir rotate_painted). `pending` = (premier indice, centre, angle) à traiter.
        let layer = painter.layer_id();
        let mut pending: Option<(usize, Pos2, f32)> = None;
        for it in &self.items {
            if let Some(p) = pending.take() {
                rotate_painted(&self.ctx, layer, p, self.canvas);
            }
            let sr = self.rect_to_screen(it.rect);
            if it.hidden || !self.rect_to_screen(it.aabb()).intersects(view) {
                continue;
            }
            let editing = self.editing == Some(it.id);
            if it.rotation != 0.0 && !editing {
                let from = self.ctx.graphics_mut(|g| g.entry(layer).next_idx().0);
                pending = Some((from, sr.center(), it.rotation));
            }
            match &it.kind {
                Kind::Image { asset, uv, opacity, border } => {
                    let tint = Color32::WHITE.gamma_multiply(*opacity);
                    match self.assets.get(asset).and_then(|a| a.tex.as_ref()) {
                        Some(t) => {
                            painter.image(t.id(), sr, *uv, tint);
                        }
                        None => {
                            painter.rect_filled(sr, 2.0, Color32::from_gray(if self.dark { 60 } else { 225 }));
                            let failed = self.assets.get(asset).map(|a| a.failed).unwrap_or(true);
                            if sr.width() > 60.0 {
                                painter.text(sr.center(), Align2::CENTER_CENTER, if failed { "Image illisible" } else { "Chargement…" }, FontId::proportional(13.0), sub_text);
                            }
                        }
                    }
                    if *border {
                        painter.rect_stroke(sr, 0.0, Stroke::new((1.5 * z).clamp(1.0, 4.0), Color32::from_gray(120)), StrokeKind::Inside);
                    }
                }
                Kind::Text { text, size, color, bg, .. } => {
                    let fx = it.kind.text_fx().unwrap_or_default();
                    let pad = 4.0 * z;
                    if bg.a() > 0 {
                        painter.rect_filled(sr, 4.0 * z.min(2.0), *bg);
                    }
                    if editing {
                        continue;
                    }
                    // hauteur calculée à 100 % : elle ne dépend plus du zoom
                    let (lines, h_ref) = stable_lines(painter, text, *size, fx, it.rect.width() - 8.0);
                    let h = h_ref + 8.0;
                    if (h - it.rect.height()).abs() > 0.01 {
                        height_updates.push((it.id, h));
                    }
                    let px = size * z;
                    if px < 3.0 {
                        painter.rect_filled(Rect::from_min_size(sr.min + vec2(pad, sr.height() * 0.3), vec2(sr.width() * 0.7, sr.height() * 0.3)), 0.0, self.ink(*color).gamma_multiply(0.3));
                        continue;
                    }
                    paint_lines(painter, &lines, qsize(px), self.ink(*color), fx, sr.shrink(pad));
                }
                Kind::Note { text, size, color, shape, .. } => {
                    let fx = it.kind.text_fx().unwrap_or_default();
                    paint_note_paper(painter, sr, *color, *shape, &shadow);
                    if editing {
                        continue;
                    }
                    if !text.is_empty() {
                        // texte tourné : au quart de tour, il se met à la ligne sur la hauteur
                        let turn = it.text_turn();
                        let swap = turn.sin().abs() > std::f32::consts::FRAC_1_SQRT_2;
                        let tfrom = self.ctx.graphics_mut(|g| g.entry(layer).next_idx().0);
                        // retours à la ligne et hauteur calculés à 100 % : indépendants du zoom
                        let pad_w = shape.pad(it.rect);
                        let wid = if swap { it.rect.height() } else { it.rect.width() };
                        let (lines, h_ref) = stable_lines(painter, text, *size, fx, wid - 2.0 * pad_w);
                        let h = h_ref + 2.0 * pad_w;
                        if !swap && h > it.rect.width() && (h - it.rect.height()).abs() > 0.01 && h > it.rect.height() {
                            height_updates.push((it.id, h));
                        }
                        let px = size * z;
                        if px >= 3.0 {
                            let col = Color32::from_gray(30);
                            let tr = if swap { Rect::from_center_size(sr.center(), vec2(sr.height(), sr.width())) } else { sr };
                            let clip = if turn == 0.0 { sr.intersect(self.canvas) } else { self.canvas };
                            paint_lines(&painter.with_clip_rect(clip), &lines, qsize(px), col, fx, tr.shrink(pad_w * z));
                        }
                        if turn != 0.0 {
                            rotate_painted(&self.ctx, layer, (tfrom, sr.center(), turn), self.canvas);
                        }
                    }
                }
                Kind::Shape { shape, stroke, fill, width, dashed, text, size, text_color } => {
                    let sw = (width * z).max(0.6);
                    crate::stencils::draw(painter, *shape, sr, Stroke::new(sw, self.ink(*stroke)), *fill, *dashed);
                    if !editing && !text.is_empty() && size * z >= 3.0 {
                        let turn = it.text_turn();
                        let swap = turn.sin().abs() > std::f32::consts::FRAC_1_SQRT_2;
                        let tfrom = self.ctx.graphics_mut(|g| g.entry(layer).next_idx().0);
                        // pivot du texte : centre de la forme, ou de l'étiquette dessus/dessous
                        let mut pivot = sr.center();
                        let pad = 8.0 * z;
                        let col = self.shape_label_color(*shape, *text_color, *fill);
                        let font = FontId::proportional(qsize(size * z));
                        match shape.label_pos() {
                            crate::stencils::LabelPos::Below => {
                                let ww = (sr.width() * 2.2).max(80.0);
                                let mut job = LayoutJob::simple(text.clone(), font, col, ww);
                                job.halign = Align::Center;
                                let g = painter.layout_job(job);
                                let at = pos2(sr.center().x, sr.max.y + 3.0 * z);
                                pivot = at + vec2(0.0, g.size().y / 2.0);
                                painter.galley(at, g, col);
                            }
                            crate::stencils::LabelPos::Top => {
                                let mut job = LayoutJob::single_section(text.clone(), egui::TextFormat::simple(FontId::new(qsize(size * z), FontFamily::Name("bold".into())), col));
                                job.wrap = TextWrapping { max_width: (sr.width() - 2.0 * pad).max(1.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
                                job.halign = Align::Center;
                                let g = painter.layout_job(job);
                                let at = pos2(sr.center().x, sr.min.y + 6.0 * z);
                                pivot = at + vec2(0.0, g.size().y / 2.0);
                                painter.galley(at, g, col);
                            }
                            crate::stencils::LabelPos::Center => {
                                let wid = if swap { sr.height() } else { sr.width() };
                                let mut job = LayoutJob::simple(text.clone(), font, col, (wid - 2.0 * pad).max(1.0));
                                job.halign = Align::Center;
                                let g = painter.layout_job(job);
                                let pos = pos2(sr.center().x, sr.center().y - g.size().y / 2.0);
                                let clip = if turn == 0.0 { sr.expand(2.0).intersect(self.canvas) } else { self.canvas };
                                painter.with_clip_rect(clip).galley(pos, g, col);
                            }
                        }
                        if turn != 0.0 {
                            rotate_painted(&self.ctx, layer, (tfrom, pivot, turn), self.canvas);
                        }
                    }
                }
                Kind::Table { .. } => {
                    self.paint_table(painter, it, sr, &mut row_updates);
                }
                Kind::Arrow { a, b, color, width, dim: Some(dm), .. } => {
                    self.paint_dim(painter, *a, *b, *color, *width, dm);
                }
                Kind::Cad { .. } => {
                    self.paint_cad(painter, it);
                    if self.selection.contains(&it.id) || self.hovered == Some(it.id) {
                        painter.rect_stroke(sr, 0.0, Stroke::new(1.0, Color32::from_rgba_unmultiplied(120, 140, 170, 90)), StrokeKind::Inside);
                    }
                }
                Kind::Arrow { color, width, start, end, dashed, .. } => {
                    let pts: Vec<Pos2> = arrow_path(&it.kind).iter().map(|p| self.to_screen(*p)).collect();
                    paint_path_arrow(painter, &pts, self.ink(*color), (width * z).max(0.6), *start, *end, *dashed, z.min(1.5).max(0.3));
                }
                Kind::Pen { points, color, width } => {
                    let w = (width * z).max(0.6);
                    let c = self.ink(*color);
                    if points.len() == 1 {
                        painter.circle_filled(self.to_screen(points[0]), w / 2.0, c);
                    } else {
                        let pts: Vec<Pos2> = points.iter().map(|p| self.to_screen(*p)).collect();
                        if w > 2.5 && c.a() == 255 {
                            painter.circle_filled(pts[0], w / 2.0, c);
                            painter.circle_filled(*pts.last().unwrap(), w / 2.0, c);
                        }
                        painter.add(Shape::line(pts, Stroke::new(w, c)));
                    }
                }
                Kind::Icon { glyph, color } => {
                    let px = sr.height() * 0.82;
                    if px >= 3.0 {
                        painter.text(sr.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(qsize(px)), self.ink(*color));
                    }
                }
                Kind::File { path, page, pages, .. } => {
                    let u = sr.width() / 240.0;
                    painter.add(shadow.as_shape(sr, 8.0 * u));
                    painter.rect_filled(sr, 8.0 * u, card_bg);
                    painter.rect_stroke(sr, 8.0 * u, Stroke::new(1.0, card_border), StrokeKind::Inside);
                    let (pr, footer) = card_layout(sr);
                    let ext = platform::ext_of(std::path::Path::new(path));
                    let is_dir = std::path::Path::new(path).is_dir();
                    let ecol = ext_color(&ext, is_dir);
                    let missing = self.missing.contains(&it.id);
                    match self.previews.get(&it.id) {
                        Some(PreviewTex::Image { tex, size }) => {
                            let is_pdf = ext == "pdf";
                            if is_pdf {
                                painter.rect_filled(pr, 2.0 * u, Color32::WHITE);
                            }
                            let s = (pr.width() / size.x).min(pr.height() / size.y);
                            let s = if is_pdf { s } else { s.min(1.6 * u.max(0.3)) };
                            let ir = Rect::from_center_size(pr.center(), *size * s);
                            painter.image(tex.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                            if is_pdf {
                                painter.rect_stroke(ir, 0.0, Stroke::new(1.0, Color32::from_gray(225)), StrokeKind::Outside);
                            }
                        }
                        Some(PreviewTex::Text(t)) => {
                            painter.rect_filled(pr, 4.0 * u, if self.dark { Color32::from_rgb(34, 35, 39) } else { Color32::from_rgb(250, 250, 246) });
                            let px = 9.5 * u;
                            if px >= 3.0 {
                                let g = painter.layout(t.clone(), FontId::monospace(qsize(px)), sub_text, pr.width() - 8.0 * u);
                                painter.with_clip_rect(pr.shrink(2.0).intersect(self.canvas)).galley(pr.min + vec2(5.0, 5.0) * u, g, sub_text);
                            }
                        }
                        _ => {
                            let glyph = if is_dir { "📁" } else { "📄" };
                            let px = pr.height().min(pr.width()) * 0.5;
                            if px > 4.0 {
                                painter.text(pr.center() - vec2(0.0, px * 0.1), Align2::CENTER_CENTER, glyph, FontId::proportional(qsize(px)), ecol.gamma_multiply(0.85));
                                if !ext.is_empty() && px > 20.0 {
                                    painter.text(pr.center() + vec2(0.0, px * 0.62), Align2::CENTER_CENTER, ext.to_uppercase(), FontId::proportional(qsize(px * 0.22)), ecol);
                                }
                            }
                        }
                    }
                    if missing && sr.width() > 80.0 {
                        let r = Rect::from_center_size(pr.center(), vec2(pr.width() * 0.9, 24.0 * u.max(0.6)));
                        painter.rect_filled(r, 4.0, Color32::from_rgba_unmultiplied(229, 57, 53, 230));
                        painter.text(r.center(), Align2::CENTER_CENTER, "Fichier introuvable", FontId::proportional(qsize(12.0 * u.max(0.6))), Color32::WHITE);
                    }
                    // pied de carte
                    let fpx = 13.0 * u;
                    if fpx >= 3.5 {
                        let badge_txt = if is_dir { "DOSSIER".to_string() } else if ext.is_empty() { "FICHIER".into() } else { ext.to_uppercase() };
                        let bg = painter.layout_no_wrap(badge_txt, FontId::proportional(qsize(10.0 * u)), Color32::WHITE);
                        let badge = Rect::from_min_size(pos2(footer.left() + 8.0 * u, footer.center().y - 10.0 * u), vec2(bg.size().x + 10.0 * u, 20.0 * u));
                        painter.rect_filled(badge, 4.0 * u, ecol);
                        painter.galley(badge.center() - bg.size() / 2.0, bg, Color32::WHITE);
                        let name = platform::file_name(path);
                        let max_w = footer.right() - badge.right() - 14.0 * u;
                        let mut job = LayoutJob::single_section(name, egui::TextFormat::simple(FontId::proportional(qsize(fpx)), self.ink(INK)));
                        job.wrap = TextWrapping { max_width: max_w.max(1.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
                        let ng = painter.layout_job(job);
                        painter.galley(pos2(badge.right() + 7.0 * u, footer.center().y - ng.size().y / 2.0), ng, self.ink(INK));
                    }
                    // pagination PDF
                    if *pages > 1 && sr.width() > 110.0 {
                        let label = format!("{} / {}", page + 1, pages);
                        let g = painter.layout_no_wrap(label, FontId::proportional(12.0), Color32::WHITE);
                        let r = Rect::from_min_size(pr.right_bottom() - g.size() - vec2(14.0, 10.0), g.size() + vec2(10.0, 4.0));
                        painter.rect_filled(r, 4.0, Color32::from_black_alpha(150));
                        painter.galley(r.min + vec2(5.0, 2.0), g, Color32::WHITE);
                        let show_nav = !self.export_hide_ui && (self.hovered == Some(it.id) || self.selection.contains(&it.id));
                        if show_nav {
                            if let Some((prev, next)) = self.pdf_nav_rects(it) {
                                for (r, g, enabled) in [(prev, "◀", *page > 0), (next, "▶", page + 1 < *pages)] {
                                    let alpha = if enabled { 160 } else { 60 };
                                    painter.rect_filled(r, 5.0, Color32::from_black_alpha(alpha));
                                    painter.text(r.center(), Align2::CENTER_CENTER, g, FontId::proportional(15.0), Color32::WHITE.gamma_multiply(if enabled { 1.0 } else { 0.4 }));
                                }
                            }
                        }
                    }
                }
                Kind::Link { url, title } => {
                    let u = sr.height() / 76.0;
                    painter.add(shadow.as_shape(sr, 10.0 * u));
                    painter.rect_filled(sr, 10.0 * u, card_bg);
                    painter.rect_stroke(sr, 10.0 * u, Stroke::new(1.0, card_border), StrokeKind::Inside);
                    let c = pos2(sr.left() + 38.0 * u, sr.center().y);
                    painter.circle_filled(c, 22.0 * u, ACCENT.gamma_multiply(0.15));
                    if 20.0 * u > 3.0 {
                        painter.text(c, Align2::CENTER_CENTER, "🔗", FontId::proportional(qsize(20.0 * u)), ACCENT);
                    }
                    let x = sr.left() + 70.0 * u;
                    let max_w = (sr.right() - x - 12.0 * u).max(1.0);
                    if 15.0 * u >= 3.5 {
                        for (txt, px, col, dy) in [(title.as_str(), 15.0 * u, self.ink(INK), -10.0 * u), (url.as_str(), 11.5 * u, ACCENT, 12.0 * u)] {
                            let mut job = LayoutJob::single_section(txt.to_string(), egui::TextFormat::simple(FontId::proportional(qsize(px)), col));
                            job.wrap = TextWrapping { max_width: max_w, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
                            let g = painter.layout_job(job);
                            painter.galley(pos2(x, sr.center().y + dy - g.size().y / 2.0), g, col);
                        }
                    }
                }
            }
        }
        if let Some(p) = pending.take() {
            rotate_painted(&self.ctx, layer, p, self.canvas);
        }
        for (id, h) in height_updates {
            if let Some(it) = self.item_mut(id) {
                it.rect.set_height(h);
            }
        }
        for (id, r, h) in row_updates {
            if let Some(it) = self.item_mut(id) {
                if let Kind::Table { row_h, .. } = &mut it.kind {
                    if let Some(x) = row_h.get_mut(r) {
                        *x = h;
                    }
                }
                it.refresh_bounds();
            }
        }
    }

    fn paint_selection(&self, painter: &Painter) {
        // survol
        if let Some(h) = self.hovered {
            if !self.selection.contains(&h) && matches!(self.drag, Drag::None) {
                if let Some(it) = self.item(h) {
                    if !matches!(it.kind, Kind::Arrow { .. } | Kind::Pen { .. }) {
                        if it.rotation != 0.0 {
                            painter.add(Shape::closed_line(self.outline(it, 3.0), Stroke::new(1.0, ACCENT.gamma_multiply(0.5))));
                        } else {
                            painter.rect_stroke(self.rect_to_screen(it.rect).expand(2.0), 3.0, Stroke::new(1.0, ACCENT.gamma_multiply(0.5)), StrokeKind::Outside);
                        }
                    }
                }
            }
        }
        let single = self.selection.len() == 1;
        for id in &self.selection {
            let Some(it) = self.item(*id) else { continue };
            let sr = self.rect_to_screen(it.rect);
            match it.kind {
                Kind::Arrow { a, b, la, lb, .. } => {
                    let pts: Vec<Pos2> = arrow_path(&it.kind).iter().map(|p| self.to_screen(*p)).collect();
                    painter.add(Shape::line(pts, Stroke::new(1.0, ACCENT.gamma_multiply(0.6))));
                    if !it.locked {
                        for (p, linked) in [(self.to_screen(a), la.is_some()), (self.to_screen(b), lb.is_some())] {
                            if linked {
                                painter.circle(p, 5.5, Color32::from_rgb(67, 160, 71), Stroke::new(1.8, Color32::WHITE));
                            } else {
                                painter.circle(p, 5.5, Color32::WHITE, Stroke::new(1.8, ACCENT));
                            }
                        }
                    }
                }
                _ => {
                    if it.rotation != 0.0 {
                        painter.add(Shape::closed_line(self.outline(it, 3.0), Stroke::new(1.6, ACCENT)));
                    } else {
                        painter.rect_stroke(sr.expand(2.0), 3.0, Stroke::new(1.6, ACCENT), StrokeKind::Outside);
                    }
                    if single && !it.locked && self.editing.is_none() {
                        let crop = self.crop_mode && matches!(it.kind, Kind::Image { .. });
                        for (_, hp) in self.handles_for(it) {
                            let hs = crate::layout::handle_size(&self.ctx);
                            let r = Rect::from_center_size(hp, vec2(hs, hs));
                            if crop {
                                painter.rect_filled(r.expand(1.0), 1.0, Color32::from_rgb(255, 152, 0));
                                painter.rect_stroke(r.expand(1.0), 1.0, Stroke::new(1.5, Color32::from_gray(40)), StrokeKind::Inside);
                            } else {
                                painter.rect_filled(r, 2.0, Color32::WHITE);
                                painter.rect_stroke(r, 2.0, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
                            }
                        }
                    }
                }
            }
            if it.locked {
                let p = if it.rotation != 0.0 { self.outline(it, -2.0)[1] } else { pos2(sr.right() - 4.0, sr.top() - 4.0) };
                painter.circle_filled(p, 10.0, ACCENT);
                painter.text(p, Align2::CENTER_CENTER, "🔒", FontId::proportional(11.0), Color32::WHITE);
            }
        }
        // groupes sélectionnés
        let groups: HashSet<u64> = self.items.iter().filter(|i| self.selection.contains(&i.id)).filter_map(|i| i.group).collect();
        for g in groups {
            let mut r: Option<Rect> = None;
            for it in self.items.iter().filter(|i| i.group == Some(g)) {
                r = Some(r.map_or(it.rect, |r| r.union(it.rect)));
            }
            if let Some(r) = r {
                let sr = self.rect_to_screen(r).expand(7.0);
                painter.extend(Shape::dashed_line(&[sr.left_top(), sr.right_top(), sr.right_bottom(), sr.left_bottom(), sr.left_top()], Stroke::new(1.2, ACCENT), 6.0, 4.0));
            }
        }
        // poignées de la sélection multiple
        if self.editing.is_none() {
            if let Some(b) = self.multi_bbox() {
                let sr = self.rect_to_screen(b).expand(4.0);
                painter.rect_stroke(sr, 0.0, Stroke::new(1.0, ACCENT.gamma_multiply(0.7)), StrokeKind::Middle);
                for (_, hp) in self.multi_handles() {
                    let hs = crate::layout::handle_size(&self.ctx);
                    let r = Rect::from_center_size(hp, vec2(hs, hs));
                    painter.rect_filled(r, 2.0, Color32::WHITE);
                    painter.rect_stroke(r, 2.0, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
                }
            }
        }
        // poignée de rotation
        if matches!(self.drag, Drag::None | Drag::Rotate { .. }) {
            if let Some((hp, _, _)) = self.rotate_handle() {
                let anchor = if let Some(it) = self.single_selected() {
                    let r = if it.rotates_as_box() { it.rect } else { it.aabb() };
                    self.to_screen(it.to_world(pos2(r.center().x, r.top())))
                } else {
                    let b = self.multi_bbox().map(|b| self.rect_to_screen(b).expand(4.0));
                    b.map(|b| pos2(b.center().x, b.top())).unwrap_or(hp)
                };
                let rad = if crate::layout::is_touch(&self.ctx) { 11.0 } else { 7.0 };
                painter.line_segment([anchor, hp], Stroke::new(1.2, ACCENT));
                painter.circle(hp, rad, Color32::WHITE, Stroke::new(1.6, ACCENT));
                painter.text(hp, Align2::CENTER_CENTER, "↻", FontId::proportional(rad * 1.5), ACCENT);
            }
        }
        if let Drag::Rotate { orig, .. } = &self.drag {
            // angle courant affiché près du pointeur
            if let (Some(p), Some(o)) = (self.ctx.pointer_latest_pos(), orig.first()) {
                if orig.len() == 1 && o.rotates_as_box() {
                    let deg = self.item(o.id).map(|i| i.rotation.to_degrees()).unwrap_or(0.0);
                    let txt = format!("{:.0}°", deg);
                    let at = p + vec2(18.0, -18.0);
                    let g = painter.layout_no_wrap(txt, FontId::proportional(12.0), Color32::WHITE);
                    let r = Rect::from_center_size(at, g.size() + vec2(10.0, 4.0));
                    painter.rect_filled(r, 4.0, ACCENT);
                    painter.galley(r.min + vec2(5.0, 2.0), g, Color32::WHITE);
                }
            }
        }
        // repères d'alignement
        let guide = Color32::from_rgb(233, 30, 99);
        for g in &self.guides {
            painter.line_segment([self.to_screen(g[0]), self.to_screen(g[1])], Stroke::new(1.0, guide));
        }
        // points d'accroche des connecteurs
        let connecting = matches!(self.drag, Drag::ArrowEnd { .. })
            || matches!(&self.drag, Drag::Create { id, .. } if matches!(self.item(*id).map(|i| &i.kind), Some(Kind::Arrow { .. })));
        let hint = if connecting {
            self.snap_hint
        } else if matches!(self.tool, Tool::Arrow | Tool::Connector | Tool::Line) {
            self.ctx.pointer_hover_pos().filter(|p| self.canvas.contains(*p)).and_then(|p| self.snap_target(self.to_world(p), 0))
        } else {
            None
        };
        if let Some((tid, anchor)) = hint {
            if let Some(t) = self.item(tid) {
                let sr = self.rect_to_screen(t.rect);
                let green = Color32::from_rgb(67, 160, 71);
                if anchor.is_none() {
                    painter.rect_stroke(sr.expand(3.0), 4.0, Stroke::new(2.0, green), StrokeKind::Outside);
                }
                for a in ANCHORS {
                    let p = self.to_screen(item_anchor(t, a));
                    let active = anchor == Some(a);
                    painter.circle(p, if active { 6.5 } else { 4.5 }, if active { green } else { Color32::WHITE }, Stroke::new(1.5, green));
                }
            }
        }
        if let Drag::Band { start, cur, .. } = &self.drag {
            let r = Rect::from_two_pos(self.to_screen(*start), self.to_screen(*cur));
            painter.rect_filled(r, 0.0, ACCENT.gamma_multiply(0.08));
            painter.rect_stroke(r, 0.0, Stroke::new(1.0, ACCENT), StrokeKind::Inside);
        }
    }

    /// Gomme : retire des traits (crayon, surligneur) tout ce qui est à moins du rayon
    /// de la gomme du segment a→b (monde). Un trait coupé en deux devient deux traits.
    /// Renvoie vrai si quelque chose a été effacé.
    pub(crate) fn erase_segment(&mut self, a: Pos2, b: Pos2) -> bool {
        let r = self.style.eraser / self.zoom;
        let reach = Rect::from_two_pos(a, b);
        let mut changed = false;
        let mut i = 0;
        while i < self.items.len() {
            let it = &self.items[i];
            let Kind::Pen { points, color, width } = &it.kind else {
                i += 1;
                continue;
            };
            let rr = r + width / 2.0;
            if it.locked || it.hidden || points.is_empty() || !it.rect.expand(rr).intersects(reach.expand(rr)) {
                i += 1;
                continue;
            }
            let hit = |p: Pos2| seg_dist(p, a, b) <= rr;
            // points intermédiaires sur les longs segments (lignes droites avec Maj)
            let step = (rr * 0.5).max(0.5 / self.zoom);
            let mut dense = Vec::with_capacity(points.len());
            for s in points.windows(2) {
                let n = ((s[0].distance(s[1]) / step).ceil() as usize).max(1);
                for k in 0..n {
                    dense.push(s[0].lerp(s[1], k as f32 / n as f32));
                }
            }
            dense.push(*points.last().unwrap());
            if !dense.iter().any(|p| hit(*p)) {
                i += 1;
                continue;
            }
            let (color, width) = (*color, *width);
            let mut runs: Vec<Vec<Pos2>> = Vec::new();
            let mut cur: Vec<Pos2> = Vec::new();
            for p in dense {
                if hit(p) {
                    if cur.len() >= 2 {
                        runs.push(std::mem::take(&mut cur));
                    } else {
                        cur.clear();
                    }
                } else {
                    cur.push(p);
                }
            }
            if cur.len() >= 2 {
                runs.push(cur);
            }
            let base = self.items.remove(i);
            changed = true;
            for (k, run) in runs.into_iter().enumerate() {
                let mut ni = base.clone();
                if k > 0 {
                    ni.id = self.new_id();
                    ni.name = None;
                }
                ni.kind = Kind::Pen { points: run, color, width };
                ni.refresh_bounds();
                self.items.insert(i, ni);
                i += 1;
            }
        }
        if changed {
            self.selection.retain(|id| self.items.iter().any(|i| i.id == *id));
            self.mark_dirty();
        }
        changed
    }

    /// Cercle de la gomme sous le pointeur.
    fn paint_eraser_cursor(&self, ctx: &egui::Context) {
        if self.tool != Tool::Eraser || self.export_hide_ui {
            return;
        }
        let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else { return };
        if !self.canvas.contains(p) {
            return;
        }
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::new("ardoise_eraser")));
        let col = if self.dark { Color32::from_gray(220) } else { Color32::from_gray(60) };
        painter.circle(p, self.style.eraser, Color32::from_white_alpha(60), egui::Stroke::new(1.2, col));
    }

    /// Corbeille par glisser-déposer : seulement au doigt (mode tactile).
    fn trash_enabled(&self) -> bool {
        crate::layout::is_touch(&self.ctx)
    }

    /// Cercle « corbeille » (centre, rayon en points écran), visible pendant
    /// le déplacement d'éléments en mode tactile, en bas au centre de l'ardoise.
    pub(crate) fn trash_target(&self) -> Option<(Pos2, f32)> {
        if !self.trash_enabled() || !matches!(self.drag, Drag::Move { .. }) || self.export_hide_ui {
            return None;
        }
        let r = 30.0;
        Some((pos2(self.canvas.center().x, self.canvas.bottom() - r - 24.0), r))
    }

    fn paint_trash(&self, ctx: &egui::Context) {
        let Some((c, r)) = self.trash_target() else { return };
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::new("ardoise_trash")));
        let (r, fill, fg) = if self.trash_hot {
            (r * 1.25, Color32::from_rgb(220, 53, 69), Color32::WHITE)
        } else if self.dark {
            (r, Color32::from_rgba_unmultiplied(60, 60, 66, 235), Color32::from_gray(230))
        } else {
            (r, Color32::from_rgba_unmultiplied(255, 255, 255, 240), Color32::from_rgb(200, 40, 55))
        };
        painter.circle_filled(c + vec2(0.0, 2.0), r + 1.0, Color32::from_black_alpha(40));
        painter.circle(c, r, fill, egui::Stroke::new(1.5, if self.trash_hot { fill } else { Color32::from_rgb(200, 40, 55) }));
        painter.text(c, Align2::CENTER_CENTER, "🗑", FontId::proportional(r * 0.95), fg);
    }

    fn paint_overlays(&mut self, ui: &Ui, painter: &Painter) {
        let ctx = ui.ctx();
        if !self.export_hide_ui {
            self.paint_cad_hint(painter);
            self.paint_edit_cmd(painter);
            self.paint_cad_zone(painter);
            self.paint_live_size(painter);
            self.paint_print_preview(painter);
        }
        self.paint_trash(ctx);
        self.paint_eraser_cursor(ctx);
        if self.items.is_empty() && !self.export_hide_ui {
            let c = self.canvas.center();
            // gris lisible (≥ 4,5:1 sur le fond de l'ardoise)
            let col = if self.dark { Color32::from_gray(165) } else { Color32::from_gray(100) };
            painter.text(c - vec2(0.0, 56.0), Align2::CENTER_CENTER, "Votre ardoise est vide", FontId::proportional(26.0), col);
            let lines: [&str; 4] = if crate::layout::is_touch(ctx) {
                [
                    "Touchez « + » à gauche pour insérer une image, un fichier ou un tableau",
                    "Touchez deux fois n'importe où pour écrire",
                    "Pincez à deux doigts pour zoomer, glissez à deux doigts pour vous déplacer",
                    "Appui long sur un élément : menu (copier, dupliquer, supprimer…)",
                ]
            } else {
                [
                    "Ctrl+V pour coller une image, un texte, un lien ou des fichiers",
                    "Glissez-déposez des images, PDF ou n'importe quel fichier",
                    "Double-cliquez n'importe où pour écrire • Molette pour zoomer",
                    "Clic molette, clic droit glissé ou Espace + glisser pour se déplacer",
                ]
            };
            // lignes renvoyées à la ligne : sur un écran étroit elles ne débordent plus
            let wrap = (self.canvas.width() - 32.0).max(120.0);
            let mut y = c.y - 20.0;
            for l in lines.iter() {
                let mut job = egui::text::LayoutJob::simple(l.to_string(), FontId::proportional(15.0), col, wrap);
                job.halign = egui::Align::Center;
                let g = ctx.fonts_mut(|f| f.layout_job(job));
                let h = g.size().y;
                painter.galley(pos2(c.x, y), g, col);
                y += h + 6.0;
            }
        }
        let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering_files {
            let r = self.canvas.shrink(10.0);
            painter.rect_filled(r, 12.0, ACCENT.gamma_multiply(0.08));
            painter.extend(Shape::dashed_line(&[r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()], Stroke::new(2.0, ACCENT), 10.0, 6.0));
            painter.text(r.center(), Align2::CENTER_CENTER, "Déposez pour ajouter à l'ardoise", FontId::proportional(24.0), ACCENT);
        }
    }
}


/// Découpe une carte fichier en zone d'aperçu et pied.
pub fn card_layout(sr: Rect) -> (Rect, Rect) {
    let u = sr.width() / 240.0;
    let pad = 6.0 * u;
    let footer_h = (FOOTER * u).min(sr.height() * 0.5);
    let footer = Rect::from_min_max(pos2(sr.left(), sr.bottom() - footer_h), sr.max);
    let pr = Rect::from_min_max(sr.min + vec2(pad, pad), pos2(sr.right() - pad, footer.top()));
    (pr, footer)
}

fn resize_rect(r: Rect, handle: usize, d: Vec2, keep_ratio: bool, min: f32) -> Rect {
    let (hx, hy) = HANDLE_DIRS[handle];
    let (mut mn, mut mx) = (r.min, r.max);
    if hx < 0.0 {
        mn.x = (r.min.x + d.x).min(r.max.x - min);
    }
    if hx > 0.0 {
        mx.x = (r.max.x + d.x).max(r.min.x + min);
    }
    if hy < 0.0 {
        mn.y = (r.min.y + d.y).min(r.max.y - min);
    }
    if hy > 0.0 {
        mx.y = (r.max.y + d.y).max(r.min.y + min);
    }
    let nr = Rect::from_min_max(mn, mx);
    if !keep_ratio || r.width() <= 0.0 || r.height() <= 0.0 {
        return nr;
    }
    let sx = nr.width() / r.width();
    let sy = nr.height() / r.height();
    let s = if hx == 0.0 {
        sy
    } else if hy == 0.0 {
        sx
    } else {
        sx.max(sy)
    };
    let size = r.size() * s;
    let ax = if hx < 0.0 {
        r.max.x - size.x
    } else if hx > 0.0 {
        r.min.x
    } else {
        r.center().x - size.x / 2.0
    };
    let ay = if hy < 0.0 {
        r.max.y - size.y
    } else if hy > 0.0 {
        r.min.y
    } else {
        r.center().y - size.y / 2.0
    };
    Rect::from_min_size(pos2(ax, ay), size)
}

fn crop_resize(orig: &Item, handle: usize, d: Vec2, min: f32) -> (Rect, Rect) {
    let Kind::Image { uv, .. } = orig.kind else { return (orig.rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))) };
    let r = orig.rect;
    let (hx, hy) = HANDLE_DIRS[handle];
    let kx = uv.width() / r.width().max(1e-6);
    let ky = uv.height() / r.height().max(1e-6);
    let (mut nr, mut nuv) = (r, uv);
    if hx < 0.0 {
        let u = (uv.min.x + d.x * kx).clamp(0.0, uv.max.x - min * kx);
        nuv.min.x = u;
        nr.min.x = r.min.x + (u - uv.min.x) / kx;
    }
    if hx > 0.0 {
        let u = (uv.max.x + d.x * kx).clamp(uv.min.x + min * kx, 1.0);
        nuv.max.x = u;
        nr.max.x = r.max.x + (u - uv.max.x) / kx;
    }
    if hy < 0.0 {
        let v = (uv.min.y + d.y * ky).clamp(0.0, uv.max.y - min * ky);
        nuv.min.y = v;
        nr.min.y = r.min.y + (v - uv.min.y) / ky;
    }
    if hy > 0.0 {
        let v = (uv.max.y + d.y * ky).clamp(uv.min.y + min * ky, 1.0);
        nuv.max.y = v;
        nr.max.y = r.max.y + (v - uv.max.y) / ky;
    }
    (nr, nuv)
}


/// Point du bord (rectangle ou ellipse) dans la direction de `toward`.
fn boundary_point(r: Rect, round: bool, toward: Pos2, gap: f32) -> Pos2 {
    let c = r.center();
    let d = toward - c;
    if d.length() < 1e-4 {
        return c;
    }
    let (hw, hh) = (r.width() / 2.0, r.height() / 2.0);
    let t = if round {
        1.0 / ((d.x / hw.max(1e-4)).powi(2) + (d.y / hh.max(1e-4)).powi(2)).sqrt()
    } else {
        (hw / d.x.abs().max(1e-6)).min(hh / d.y.abs().max(1e-6))
    };
    c + d * t.min(1.0) + d.normalized() * gap
}
