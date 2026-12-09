//! Commandes de modification « façon CAO » : Déplacer, Copier, Rotation, Échelle
//! (avec point de base et accrochage) et Ajuster / couper (trim).
//!
//! Elles s'appliquent aux éléments sélectionnés : un dessin DWG entier, ou ses
//! lignes une fois décomposé, et tout ce qu'on a dessiné sur l'ardoise.

use crate::app::*;
use crate::cad::Shape as CShape;
use crate::model::*;
use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Response, Stroke, Ui, Vec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EditOp {
    Move,
    Copy,
    Rotate,
    Scale,
}

impl EditOp {
    pub fn label(self) -> &'static str {
        match self {
            EditOp::Move => "Déplacer",
            EditOp::Copy => "Copier",
            EditOp::Rotate => "Rotation",
            EditOp::Scale => "Échelle",
        }
    }
}

/// Commande en cours.
pub struct EditCmd {
    pub op: EditOp,
    pub base: Option<Pos2>,
    /// Échelle : point de référence (distance 1).
    pub refp: Option<Pos2>,
    /// Éléments au départ (pour l'aperçu et l'annulation).
    pub orig: Vec<Item>,
    /// Facteur / angle tapé dans le panneau.
    pub typed: f32,
}

fn ortho(from: Pos2, to: Pos2) -> Pos2 {
    let d = to - from;
    let a = (d.y.atan2(d.x) / std::f32::consts::FRAC_PI_4).round() * std::f32::consts::FRAC_PI_4;
    let l = d.length();
    from + vec2(a.cos(), a.sin()) * l
}

impl App {
    /// Lance une commande sur la sélection.
    pub fn start_edit_cmd(&mut self, op: EditOp) {
        self.stop_edit();
        self.expand_groups();
        let orig: Vec<Item> = self.items.iter().filter(|i| self.selection.contains(&i.id) && !i.locked).cloned().collect();
        if orig.is_empty() {
            self.toast(format!("{} : sélectionnez d'abord ce qu'il faut modifier.", op.label()));
            return;
        }
        self.checkpoint();
        self.tool = Tool::Select;
        let typed = if op == EditOp::Scale { 2.0 } else { 90.0 };
        self.edit_cmd = Some(EditCmd { op, base: None, refp: None, orig, typed });
    }

    pub fn cancel_edit_cmd(&mut self) {
        if let Some(c) = self.edit_cmd.take() {
            self.restore_orig(&c.orig);
            self.undo.pop();
            self.cad_hint = None;
        }
    }

    fn restore_orig(&mut self, orig: &[Item]) {
        for o in orig {
            if let Some(it) = self.item_mut(o.id) {
                *it = o.clone();
            }
        }
    }

    /// Applique la commande avec le point `w` (aperçu ou validation).
    fn apply_edit(&mut self, w: Pos2) {
        let Some(c) = &self.edit_cmd else { return };
        let Some(base) = c.base else { return };
        let (op, refp, orig) = (c.op, c.refp, c.orig.clone());
        self.restore_orig(&orig);
        match op {
            EditOp::Move | EditOp::Copy => {
                let d = w - base;
                for o in &orig {
                    if let Some(it) = self.item_mut(o.id) {
                        it.translate(d);
                    }
                }
            }
            EditOp::Rotate => {
                let a = (w - base).angle();
                for o in &orig {
                    if let Some(it) = self.item_mut(o.id) {
                        it.rotate_about(base, a);
                    }
                }
            }
            EditOp::Scale => {
                let Some(r) = refp else { return };
                let f = (w - base).length() / (r - base).length().max(1e-6);
                self.scale_items(&orig, base, f);
            }
        }
        self.mark_dirty();
    }

    fn scale_items(&mut self, orig: &[Item], base: Pos2, f: f32) {
        if !(f.is_finite() && f > 1e-4) {
            return;
        }
        let from = Rect::from_min_max(base, base + vec2(1.0, 1.0));
        let to = Rect::from_min_max(base, base + vec2(f, f));
        for o in orig {
            let mut sc = Item::scaled(o, from, to);
            // comme en CAO, l'épaisseur des traits ne change pas avec l'échelle
            match (&mut sc.kind, &o.kind) {
                (Kind::Arrow { width, .. }, Kind::Arrow { width: w0, .. }) | (Kind::Pen { width, .. }, Kind::Pen { width: w0, .. }) | (Kind::Shape { width, .. }, Kind::Shape { width: w0, .. }) => *width = *w0,
                _ => {}
            }
            sc.refresh_bounds();
            if let Some(it) = self.item_mut(o.id) {
                *it = sc;
            }
        }
    }

    /// Valide la commande au point `w`.
    fn finish_edit(&mut self, w: Pos2) {
        self.apply_edit(w);
        let Some(c) = self.edit_cmd.take() else { return };
        if c.op == EditOp::Copy {
            // les originaux restent en place, la copie va au point visé
            let moved: Vec<Item> = c.orig.iter().filter_map(|o| self.item(o.id).cloned()).collect();
            self.restore_orig(&c.orig);
            let ids = self.clone_items(&moved, Vec2::ZERO);
            self.selection = ids;
        }
        self.cad_hint = None;
        self.mark_dirty();
    }

    /// Valeur tapée dans le panneau : facteur d'échelle ou angle en degrés.
    pub fn apply_typed(&mut self) {
        let Some(c) = &self.edit_cmd else { return };
        let Some(base) = c.base else { return };
        let (op, v, orig) = (c.op, c.typed, c.orig.clone());
        self.restore_orig(&orig);
        match op {
            EditOp::Scale => self.scale_items(&orig, base, v),
            EditOp::Rotate => {
                // degrés, sens trigonométrique comme dans AutoCAD (écran : y vers le bas)
                let a = -v.to_radians();
                for o in &orig {
                    if let Some(it) = self.item_mut(o.id) {
                        it.rotate_about(base, a);
                    }
                }
            }
            _ => {}
        }
        self.edit_cmd = None;
        self.cad_hint = None;
        self.mark_dirty();
    }

    /// Entrées du canevas pendant une commande.
    pub fn edit_cmd_input(&mut self, ui: &Ui, resp: &Response) {
        let (mods, hover, esc) = ui.input(|i| (i.modifiers, i.pointer.hover_pos(), i.key_pressed(egui::Key::Escape)));
        if esc || resp.clicked_by(egui::PointerButton::Secondary) {
            self.cancel_edit_cmd();
            return;
        }
        let Some(p) = hover.filter(|p| self.canvas.contains(*p)) else { return };
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        let raw = self.to_world(p);
        let ids: Vec<u64> = self.edit_cmd.as_ref().map(|c| c.orig.iter().map(|o| o.id).collect()).unwrap_or_default();
        // l'aperçu bouge les éléments : on les ignore pour l'accrochage
        self.cad_hint = if mods.command { None } else { self.cad_snap_ex(raw, &ids) };
        let mut w = self.cad_hint.unwrap_or(raw);
        let (base, refp, op) = match &self.edit_cmd {
            Some(c) => (c.base, c.refp, c.op),
            None => return,
        };
        if let (Some(b), true, None) = (base, mods.shift, self.cad_hint) {
            w = ortho(b, w);
        }
        if op == EditOp::Rotate && mods.shift {
            if let Some(b) = base {
                let d = w - b;
                let step = 15f32.to_radians();
                let a = (d.y.atan2(d.x) / step).round() * step;
                w = b + vec2(a.cos(), a.sin()) * d.length().max(1.0);
            }
        }
        let clicked = resp.clicked_by(egui::PointerButton::Primary) || resp.drag_stopped_by(egui::PointerButton::Primary);
        match (base, op, refp) {
            (None, ..) => {
                if clicked {
                    if let Some(c) = &mut self.edit_cmd {
                        c.base = Some(w);
                    }
                }
            }
            (Some(_), EditOp::Scale, None) => {
                if clicked {
                    if let Some(c) = &mut self.edit_cmd {
                        if c.base.is_some_and(|b| b.distance(w) * self.zoom > 3.0) {
                            c.refp = Some(w);
                        }
                    }
                }
            }
            _ => {
                self.apply_edit(w);
                if clicked {
                    self.finish_edit(w);
                }
            }
        }
        self.edit_pointer = Some(w);
    }

    /// Bandeau d'aide et trait élastique de la commande en cours.
    pub fn paint_edit_cmd(&self, painter: &Painter) {
        let Some(c) = &self.edit_cmd else { return };
        let msg = match (c.op, c.base, c.refp) {
            (op, None, _) => format!("{} : cliquez le point de base", op.label()),
            (EditOp::Move, Some(_), _) | (EditOp::Copy, Some(_), _) => format!("{} : cliquez le point d'arrivée", c.op.label()),
            (EditOp::Rotate, Some(_), _) => "Rotation : cliquez l'angle (Maj = crans de 15°) ou tapez-le à droite".into(),
            (EditOp::Scale, Some(_), None) => "Échelle : cliquez un point de référence, ou tapez le facteur à droite".into(),
            (EditOp::Scale, Some(_), Some(_)) => "Échelle : cliquez la nouvelle position du point de référence".into(),
        };
        let msg = format!("{msg}  ·  Échap / clic droit : annuler");
        let top = pos2(self.canvas.center().x, self.canvas.top() + 22.0);
        let g = painter.layout_no_wrap(msg, FontId::proportional(14.0), Color32::WHITE);
        let r = Rect::from_center_size(top, g.size() + vec2(24.0, 12.0));
        painter.rect_filled(r, 8.0, Color32::from_rgba_unmultiplied(30, 41, 59, 230));
        painter.galley(r.center() - g.size() / 2.0, g, Color32::WHITE);
        let acc = Color32::from_rgb(37, 99, 235);
        if let Some(b) = c.base {
            let sb = self.to_screen(b);
            painter.circle_stroke(sb, 5.0, Stroke::new(2.0, acc));
            if let Some(r) = c.refp {
                painter.line_segment([sb, self.to_screen(r)], Stroke::new(1.0, acc.gamma_multiply(0.6)));
            }
            if let Some(p) = self.edit_pointer {
                painter.line_segment([sb, self.to_screen(p)], Stroke::new(1.2, acc));
            }
        }
    }

    pub fn edit_cmd_panel(&mut self, ui: &mut Ui) {
        let Some(c) = &self.edit_cmd else { return };
        let (op, base, mut v) = (c.op, c.base, c.typed);
        ui.heading(op.label());
        ui.label(egui::RichText::new(format!("{} élément(s)", c.orig.len())).weak());
        ui.add_space(4.0);
        if base.is_none() {
            ui.label("Cliquez le point de base sur l'ardoise (il s'accroche aux points du dessin).");
        } else if matches!(op, EditOp::Rotate | EditOp::Scale) {
            ui.horizontal(|ui| {
                ui.label(if op == EditOp::Rotate { "Angle" } else { "Facteur" });
                let dv = if op == EditOp::Rotate { egui::DragValue::new(&mut v).suffix(" °").speed(1.0) } else { egui::DragValue::new(&mut v).speed(0.01).range(0.001..=1000.0) };
                ui.add(dv);
                if ui.button("Appliquer").clicked() {
                    if let Some(c) = &mut self.edit_cmd {
                        c.typed = v;
                    }
                    self.apply_typed();
                    return;
                }
            });
            if let Some(c) = &mut self.edit_cmd {
                c.typed = v;
            }
        }
        ui.add_space(6.0);
        if ui.button("Annuler la commande").clicked() {
            self.cancel_edit_cmd();
        }
    }

    // ------------------------------------------------------------ ajuster / couper

    /// Clic de l'outil « Ajuster » : enlève le morceau de trait sous `w`, entre les
    /// intersections les plus proches avec les autres traits.
    pub fn trim_at(&mut self, w: Pos2) {
        let tol = 8.0 / self.zoom;
        let target = self.items.iter().rev().find(|it| {
            !it.hidden && !it.locked && it.aabb().expand(tol).contains(w) && item_polyline(it).is_some_and(|(pts, closed)| poly_dist(&pts, closed, w) <= tol + item_width(it) / 2.0)
        });
        let Some(target) = target.cloned() else {
            if let Some(id) = self.hit_test(w) {
                if matches!(self.item(id).map(|i| &i.kind), Some(Kind::Cad { .. })) {
                    self.toast("Pour couper les lignes d'un DWG, décomposez-le d'abord (Propriétés, « Modifier le dessin »).");
                    return;
                }
            }
            self.toast("Cliquez sur la partie d'une ligne à enlever.");
            return;
        };
        let (pts, closed) = item_polyline(&target).unwrap();
        let mut path = pts.clone();
        if closed {
            path.push(pts[0]);
        }
        // abscisses curvilignes des sommets
        let mut acc = vec![0.0f32];
        for s in path.windows(2) {
            acc.push(acc.last().unwrap() + s[0].distance(s[1]));
        }
        let total = *acc.last().unwrap();
        if total <= 0.0 {
            return;
        }
        // intersections avec tous les autres traits visibles
        let bb = target.aabb().expand(tol);
        let mut cuts: Vec<f32> = Vec::new();
        let mut add_cutter = |c: &[Pos2]| {
            for e in c.windows(2) {
                for (i, s) in path.windows(2).enumerate() {
                    if let Some(t) = seg_inter(s[0], s[1], e[0], e[1]) {
                        cuts.push(acc[i] + t * (acc[i + 1] - acc[i]));
                    }
                }
            }
        };
        for it in &self.items {
            if it.id == target.id || it.hidden || !it.aabb().intersects(bb) {
                continue;
            }
            if let Some((p, cl)) = item_polyline(it) {
                let mut v = p;
                if cl {
                    v.push(v[0]);
                }
                add_cutter(&v);
            } else if let Kind::Cad { hidden_layers, edited, merged, .. } = &it.kind {
                // lignes d'un DWG non décomposé : elles coupent aussi
                if let Some(d) = self.cad_drawing(it) {
                    let s = it.rect.width() / d.size.x.max(1e-9);
                    let to_w = |p: Pos2| it.to_world(it.rect.min + p.to_vec2() * s);
                    for (pi, pr) in d.prims.iter().enumerate() {
                        if edited.binary_search(&(pi as u32)).is_ok() || hidden_layers.iter().any(|h| h == crate::cad_board::merged_layer(merged, &d.layers[pr.layer as usize].name)) {
                            continue;
                        }
                        let wb = Rect::from_two_pos(to_w(pr.bbox.min), to_w(pr.bbox.max));
                        if it.rotation == 0.0 && !wb.intersects(bb) {
                            continue;
                        }
                        match &pr.shape {
                            CShape::Poly { pts, closed } => {
                                let mut v: Vec<Pos2> = pts.iter().map(|q| to_w(*q)).collect();
                                if *closed {
                                    v.push(v[0]);
                                }
                                add_cutter(&v);
                            }
                            CShape::Circle { c, r } => {
                                let v: Vec<Pos2> = (0..=72).map(|k| {
                                    let a = k as f32 / 72.0 * std::f32::consts::TAU;
                                    to_w(*c + vec2(a.cos(), a.sin()) * *r)
                                }).collect();
                                add_cutter(&v);
                            }
                            CShape::Text { .. } => {}
                        }
                    }
                }
            }
        }
        cuts.sort_by(|a, b| a.partial_cmp(b).unwrap());
        cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        // position du clic sur le trait
        let mut tc = 0.0;
        let mut best = f32::MAX;
        for (i, s) in path.windows(2).enumerate() {
            let (q, t) = project(w, s[0], s[1]);
            let d = q.distance(w);
            if d < best {
                best = d;
                tc = acc[i] + t * (acc[i + 1] - acc[i]);
            }
        }
        let eps = total * 1e-5;
        let pieces: Vec<(f32, f32)> = if closed {
            let inner: Vec<f32> = cuts.iter().copied().filter(|c| *c > eps && *c < total - eps).collect();
            // un point de coupe à l'origine du contour fermé compte aussi
            let mut cs = inner.clone();
            if cuts.iter().any(|c| *c <= eps || *c >= total - eps) {
                cs.insert(0, 0.0);
            }
            if cs.len() == 1 {
                self.toast("Contour fermé coupé une seule fois : il faut au moins deux intersections pour en enlever un morceau.");
                return;
            }
            if cs.is_empty() {
                vec![]
            } else {
                let lo = cs.iter().copied().filter(|c| *c < tc).last();
                let hi = cs.iter().copied().find(|c| *c > tc);
                let (lo, hi) = match (lo, hi) {
                    (Some(l), Some(h)) => (l, h),
                    // le clic est entre la dernière coupe et la première (en passant par l'origine)
                    _ => (*cs.last().unwrap(), cs[0] + total),
                };
                // on garde le reste du contour : de hi à lo + total
                vec![(hi, lo + total)]
            }
        } else {
            let lo = cuts.iter().copied().filter(|c| *c < tc - eps).last();
            let hi = cuts.iter().copied().find(|c| *c > tc + eps);
            let mut v = vec![];
            if let Some(l) = lo {
                if l > eps {
                    v.push((0.0, l));
                }
            }
            if let Some(h) = hi {
                if h < total - eps {
                    v.push((h, total));
                }
            }
            v
        };
        self.checkpoint();
        let idx = self.idx(target.id).unwrap();
        self.items.remove(idx);
        let mut ins = idx;
        let mut new_ids = vec![];
        for (a, b) in pieces {
            let pts = sub_path(&path, &acc, total, closed, a, b);
            if pts.len() < 2 || pts.first().unwrap().distance(*pts.last().unwrap()) < 1e-4 && pts.len() == 2 {
                continue;
            }
            let (color, width, dashed, heads) = match &target.kind {
                Kind::Arrow { color, width, dashed, start, end, .. } => (*color, *width, *dashed, (if a <= eps { *start } else { Head::None }, if b >= total - eps { *end } else { Head::None })),
                Kind::Pen { color, width, .. } => (*color, *width, false, (Head::None, Head::None)),
                Kind::Shape { stroke, width, dashed, .. } => (*stroke, *width, *dashed, (Head::None, Head::None)),
                _ => (INK, 1.0, false, (Head::None, Head::None)),
            };
            let kind = if pts.len() == 2 {
                Kind::Arrow { a: pts[0], b: pts[1], color, width, start: heads.0, end: heads.1, dashed, route: Route::Straight, la: None, lb: None, na: None, nb: None, dim: None }
            } else {
                Kind::Pen { points: pts, color, width }
            };
            let id = self.new_id();
            let mut it = Item { id, rect: target.rect, kind, locked: false, group: target.group, hidden: false, name: target.name.clone(), rotation: 0.0, text_angle: 0.0, text_upright: false };
            it.refresh_bounds();
            self.items.insert(ins, it);
            ins += 1;
            new_ids.push(id);
        }
        self.selection.retain(|s| *s != target.id);
        self.mark_dirty();
    }
}

/// Trait d'un élément (en coordonnées de l'ardoise) et s'il est fermé.
pub fn item_polyline(it: &Item) -> Option<(Vec<Pos2>, bool)> {
    match &it.kind {
        Kind::Arrow { dim: None, .. } => Some((arrow_path(&it.kind), false)),
        Kind::Pen { points, .. } if points.len() >= 2 => {
            let closed = points.len() > 2 && points[0].distance(*points.last().unwrap()) < 1e-3;
            let mut p = points.clone();
            if closed {
                p.pop();
            }
            Some((p, closed))
        }
        Kind::Shape { shape: ShapeKind::Ellipse, .. } => {
            let r = it.rect;
            let pts = (0..96)
                .map(|k| {
                    let a = k as f32 / 96.0 * std::f32::consts::TAU;
                    it.to_world(r.center() + vec2(a.cos() * r.width() / 2.0, a.sin() * r.height() / 2.0))
                })
                .collect();
            Some((pts, true))
        }
        Kind::Shape { shape: ShapeKind::Rect, .. } => Some((it.corners().to_vec(), true)),
        _ => None,
    }
}

fn item_width(it: &Item) -> f32 {
    match &it.kind {
        Kind::Arrow { width, .. } | Kind::Pen { width, .. } | Kind::Shape { width, .. } => *width,
        _ => 0.0,
    }
}

fn project(p: Pos2, a: Pos2, b: Pos2) -> (Pos2, f32) {
    let ab = b - a;
    let l2 = ab.length_sq();
    if l2 <= 0.0 {
        return (a, 0.0);
    }
    let t = ((p - a).dot(ab) / l2).clamp(0.0, 1.0);
    (a + ab * t, t)
}

fn poly_dist(pts: &[Pos2], closed: bool, w: Pos2) -> f32 {
    let mut v = pts.to_vec();
    if closed {
        v.push(pts[0]);
    }
    v.windows(2).map(|s| project(w, s[0], s[1]).0.distance(w)).fold(f32::MAX, f32::min)
}

/// Paramètre t (0..1 sur ab) de l'intersection des segments ab et cd.
fn seg_inter(a: Pos2, b: Pos2, c: Pos2, d: Pos2) -> Option<f32> {
    let r = b - a;
    let s = d - c;
    let den = r.x * s.y - r.y * s.x;
    if den.abs() < 1e-12 {
        return None;
    }
    let ac = c - a;
    let t = (ac.x * s.y - ac.y * s.x) / den;
    let u = (ac.x * r.y - ac.y * r.x) / den;
    let e = 1e-6;
    if (-e..=1.0 + e).contains(&t) && (-e..=1.0 + e).contains(&u) {
        Some(t.clamp(0.0, 1.0))
    } else {
        None
    }
}

fn point_at(path: &[Pos2], acc: &[f32], s: f32) -> Pos2 {
    for i in 0..path.len() - 1 {
        if s <= acc[i + 1] || i == path.len() - 2 {
            let l = (acc[i + 1] - acc[i]).max(1e-12);
            return path[i].lerp(path[i + 1], ((s - acc[i]) / l).clamp(0.0, 1.0));
        }
    }
    *path.last().unwrap()
}

/// Morceau du trait entre les abscisses `a` et `b` (b peut dépasser `total` sur un contour fermé).
fn sub_path(path: &[Pos2], acc: &[f32], total: f32, closed: bool, a: f32, b: f32) -> Vec<Pos2> {
    let mut out = vec![point_at(path, acc, a.rem_euclid(total.max(1e-12)).min(total))];
    let laps = if closed { 2 } else { 1 };
    for lap in 0..laps {
        let off = lap as f32 * total;
        for (i, s) in acc.iter().enumerate() {
            let g = s + off;
            if g > a && g < b {
                out.push(path[i]);
            }
        }
    }
    let end = if closed && b > total { b - total } else { b };
    out.push(point_at(path, acc, end));
    out.dedup_by(|p, q| p.distance(*q) < 1e-5);
    let _ = Align2::LEFT_TOP;
    out
}
