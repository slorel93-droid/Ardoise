//! Calques façon Photoshop : liste des éléments (du premier plan à l'arrière-plan),
//! œil pour masquer, cadenas, glisser pour changer l'ordre, double-clic pour renommer.

use crate::app::*;
use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Key, Rect, RichText, Sense, Stroke, Ui};

/// Élément de calque transporté pendant un glisser.
#[derive(Clone, Copy)]
struct LayerPayload;

const ROW_H: f32 = 28.0;

impl App {
    /// Déplace `moving` juste au-dessus (`above`) ou au-dessous de `target` dans l'ordre d'empilement.
    pub fn move_layers(&mut self, moving: &[u64], target: u64, above: bool) {
        if moving.is_empty() || moving.contains(&target) {
            return;
        }
        self.checkpoint();
        let (mv, mut rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.items).into_iter().partition(|i| moving.contains(&i.id));
        let idx = rest.iter().position(|i| i.id == target).unwrap_or(rest.len().saturating_sub(1));
        let at = if above { idx + 1 } else { idx };
        let at = at.min(rest.len());
        let tail = rest.split_off(at);
        rest.extend(mv);
        rest.extend(tail);
        self.items = rest;
    }

    /// Monte (ou descend) la sélection d'un niveau.
    pub fn layer_step(&mut self, up: bool) {
        if self.selection.is_empty() {
            return;
        }
        let sel = self.selection.clone();
        let n = self.items.len();
        let mut changed = false;
        let mut items = self.items.clone();
        if up {
            for i in (0..n.saturating_sub(1)).rev() {
                if sel.contains(&items[i].id) && !sel.contains(&items[i + 1].id) {
                    items.swap(i, i + 1);
                    changed = true;
                }
            }
        } else {
            for i in 1..n {
                if sel.contains(&items[i].id) && !sel.contains(&items[i - 1].id) {
                    items.swap(i, i - 1);
                    changed = true;
                }
            }
        }
        if changed {
            self.checkpoint_tag(if up { "layer_up" } else { "layer_down" });
            self.items = items;
        }
    }

    fn set_hidden(&mut self, ids: &[u64], hidden: bool) {
        self.checkpoint();
        for it in self.items.iter_mut().filter(|i| ids.contains(&i.id)) {
            it.hidden = hidden;
        }
    }

    fn set_locked(&mut self, ids: &[u64], locked: bool) {
        self.checkpoint();
        for it in self.items.iter_mut().filter(|i| ids.contains(&i.id)) {
            it.locked = locked;
        }
    }

    /// Boutons d'ordre et de visibilité sous une liste de calques.
    fn layer_buttons(&mut self, ui: &mut Ui) {
        let has_sel = !self.selection.is_empty();
        let all_hidden = has_sel && self.items.iter().filter(|i| self.selection.contains(&i.id)).all(|i| i.hidden);
        let any_hidden = self.items.iter().any(|i| i.hidden);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            if ui.add_enabled(has_sel, egui::Button::new("⏶")).on_hover_text("Monter d'un niveau (Ctrl+PgPréc)").clicked() {
                self.actions.push(Action::Forward);
            }
            if ui.add_enabled(has_sel, egui::Button::new("⏷")).on_hover_text("Descendre d'un niveau (Ctrl+PgSuiv)").clicked() {
                self.actions.push(Action::Backward);
            }
            if ui.add_enabled(has_sel, egui::Button::new("⏫")).on_hover_text("Premier plan (PgPréc)").clicked() {
                self.actions.push(Action::BringFront);
            }
            if ui.add_enabled(has_sel, egui::Button::new("⏬")).on_hover_text("Arrière-plan (PgSuiv)").clicked() {
                self.actions.push(Action::SendBack);
            }
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            if ui.add_enabled(has_sel, egui::Button::new(if all_hidden { "Afficher" } else { "Masquer" })).on_hover_text("Masquer / afficher la sélection (Ctrl+H)").clicked() {
                self.actions.push(Action::ToggleHide);
            }
            if ui.add_enabled(any_hidden, egui::Button::new("Tout afficher")).on_hover_text("Réafficher tous les éléments masqués (Ctrl+Maj+H)").clicked() {
                self.actions.push(Action::ShowAll);
            }
        });
    }

    /// Liste de calques : `ids` dans l'ordre d'empilement (premier plan en haut).
    /// `group_drag` : glisser une ligne sélectionnée emmène toutes les lignes sélectionnées.
    fn layer_list(&mut self, ui: &mut Ui, ids: &[u64], scroll_id: &'static str, max_h: f32, group_drag: bool) {
        let n = ids.len();
        let mut rects: Vec<(u64, Rect)> = Vec::with_capacity(n.min(64));
        let mut released = false;
        let pointer = ui.ctx().pointer_interact_pos();
        let mods = ui.input(|i| i.modifiers);

        egui::ScrollArea::vertical().id_salt(scroll_id).max_height(max_h).auto_shrink([false, true]).show_rows(ui, ROW_H, n, |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for k in range {
                let id = ids[k];
                let Some(it) = self.item(id).cloned() else { continue };
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click_and_drag());
                rects.push((id, rect));
                let selected = self.selection.contains(&id);
                let p = ui.painter().clone();
                let text_col = ui.visuals().text_color();
                let weak = ui.visuals().weak_text_color();
                if selected {
                    p.rect_filled(rect.shrink2(vec2(0.0, 1.0)), 4.0, ACCENT.gamma_multiply(0.28));
                } else if resp.hovered() {
                    p.rect_filled(rect.shrink2(vec2(0.0, 1.0)), 4.0, ui.visuals().widgets.hovered.weak_bg_fill);
                }

                // œil
                let eye = Rect::from_center_size(rect.left_center() + vec2(14.0, 0.0), vec2(22.0, 22.0));
                let eye_resp = ui.interact(eye, ui.id().with(("eye", id)), Sense::click());
                paint_eye(&p, eye.center(), !it.hidden, if eye_resp.hovered() { ACCENT } else if it.hidden { weak } else { text_col });
                if eye_resp.clicked() {
                    self.set_hidden(&[id], !it.hidden);
                }
                eye_resp.on_hover_text(if it.hidden { "Afficher" } else { "Masquer" });

                // cadenas
                let lock = Rect::from_center_size(rect.right_center() - vec2(14.0, 0.0), vec2(22.0, 22.0));
                let lock_resp = ui.interact(lock, ui.id().with(("lock", id)), Sense::click());
                if it.locked || lock_resp.hovered() || resp.hovered() {
                    paint_lock(&p, lock.center(), it.locked, if lock_resp.hovered() { ACCENT } else if it.locked { text_col } else { weak });
                }
                if lock_resp.clicked() {
                    self.set_locked(&[id], !it.locked);
                }
                lock_resp.on_hover_text(if it.locked { "Déverrouiller" } else { "Verrouiller" });

                // symbole + nom (ou champ de renommage)
                let glyph_pos = rect.left_center() + vec2(38.0, 0.0);
                let gc = if it.hidden { weak } else { text_col };
                p.text(glyph_pos, Align2::CENTER_CENTER, it.kind_glyph(), FontId::proportional(13.0), gc);
                let name_rect = Rect::from_min_max(pos2(rect.left() + 52.0, rect.top() + 3.0), pos2(rect.right() - 30.0, rect.bottom() - 3.0));
                let renaming_this = matches!(&self.renaming, Some((rid, _)) if *rid == id);
                if renaming_this {
                    let mut done = false;
                    let mut cancel = false;
                    if let Some((_, buf)) = &mut self.renaming {
                        let te = ui.put(name_rect, egui::TextEdit::singleline(buf).id(egui::Id::new(("rename", id))));
                        if !te.has_focus() && !te.lost_focus() {
                            te.request_focus();
                        }
                        if ui.input(|i| i.key_pressed(Key::Escape)) {
                            cancel = true;
                        } else if te.lost_focus() {
                            done = true;
                        }
                    }
                    if cancel {
                        self.renaming = None;
                    } else if done {
                        if let Some((rid, buf)) = self.renaming.take() {
                            self.checkpoint();
                            let name = buf.trim().to_string();
                            if let Some(it) = self.item_mut(rid) {
                                it.name = if name.is_empty() { None } else { Some(name) };
                            }
                        }
                    }
                } else {
                    let mut name = it.display_name();
                    let max_chars = ((name_rect.width() / 7.0) as usize).max(4);
                    if name.chars().count() > max_chars {
                        name = name.chars().take(max_chars - 1).collect::<String>() + "…";
                    }
                    let col = if it.hidden { weak } else { text_col };
                    p.text(name_rect.left_center(), Align2::LEFT_CENTER, name, FontId::proportional(13.0), col);
                    if it.group.is_some() {
                        p.text(name_rect.right_center(), Align2::RIGHT_CENTER, "⛓", FontId::proportional(11.0), weak);
                    }
                }

                // clic : sélection (Ctrl / Maj = ajouter/retirer)
                if resp.clicked() && !eye_resp_hit(&eye, pointer) && !eye_resp_hit(&lock, pointer) {
                    self.stop_edit();
                    if mods.command || mods.shift {
                        if let Some(pos) = self.selection.iter().position(|s| *s == id) {
                            self.selection.remove(pos);
                        } else {
                            self.selection.push(id);
                        }
                    } else {
                        self.selection = vec![id];
                    }
                }
                if resp.double_clicked() {
                    self.renaming = Some((id, it.name.clone().unwrap_or_else(|| it.display_name())));
                }
                // glisser pour réordonner
                if resp.drag_started() {
                    let moving = if selected && group_drag { ids.iter().copied().filter(|x| self.selection.contains(x)).collect() } else { vec![id] };
                    self.layer_drag = Some((scroll_id, moving));
                    resp.dnd_set_drag_payload(LayerPayload);
                }
                if resp.drag_stopped() {
                    released = true;
                }
                resp.on_hover_text("Clic : sélectionner (Ctrl = plusieurs) · Glisser : changer l'ordre · Double-clic : renommer");
            }
        });

        // repère d'insertion + dépôt
        let mine = self.layer_drag.as_ref().filter(|(owner, _)| *owner == scroll_id).map(|(_, m)| m.clone());
        if let (Some(moving), Some(pp)) = (mine, pointer) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            let target = rects.iter().find(|(_, r)| pp.y >= r.top() && pp.y < r.bottom()).copied().or_else(|| {
                // au-delà de la liste : premier ou dernier
                match (rects.first(), rects.last()) {
                    (Some(f), _) if pp.y < f.1.top() => Some(*f),
                    (_, Some(l)) if pp.y >= l.1.bottom() => Some(*l),
                    _ => None,
                }
            });
            if let Some((tid, r)) = target {
                // haut de la ligne = au-dessus dans l'empilement
                let above = pp.y < r.center().y;
                let y = if above { r.top() } else { r.bottom() };
                if !moving.contains(&tid) {
                    ui.painter().line_segment([pos2(r.left() + 4.0, y), pos2(r.right() - 4.0, y)], Stroke::new(2.5, ACCENT));
                }
                if released {
                    self.move_layers(&moving, tid, above);
                }
            }
            if released {
                self.layer_drag = None;
            }
        }
        if !ui.input(|i| i.pointer.any_down()) {
            self.layer_drag = None;
        }
    }

    /// Section « Calques » du panneau de propriétés (éléments sélectionnés).
    pub fn selection_layers_ui(&mut self, ui: &mut Ui) {
        let ids: Vec<u64> = self.items.iter().rev().filter(|i| self.selection.contains(&i.id)).map(|i| i.id).collect();
        if ids.is_empty() {
            return;
        }
        egui::CollapsingHeader::new(RichText::new(format!("Calques de la sélection ({})", ids.len())).strong())
            .id_salt("sel_layers")
            .default_open(true)
            .show(ui, |ui| {
                self.layer_list(ui, &ids, "sel_layers_list", 260.0, false);
                ui.add_space(4.0);
                self.layer_buttons(ui);
                if ui.link("Tous les calques de l'ardoise… (F7)").clicked() {
                    self.show_layers = true;
                    self.save_settings();
                }
            });
        ui.separator();
    }

    /// Panneau « Calques » complet (F7).
    pub fn layers_panel(&mut self, ui: &mut Ui) {
        egui::Panel::right("layers").resizable(false).exact_size(262.0).show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading("Calques");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("✖").on_hover_text("Fermer (F7)").clicked() {
                        self.actions.push(Action::ToggleLayers);
                    }
                });
            });
            let hidden = self.items.iter().filter(|i| i.hidden).count();
            ui.label(
                RichText::new(format!(
                    "{} élément{}{} · premier plan en haut",
                    self.items.len(),
                    if self.items.len() > 1 { "s" } else { "" },
                    if hidden > 0 { format!(", {hidden} masqué(s)") } else { String::new() }
                ))
                .weak()
                .small(),
            );
            ui.add_space(4.0);
            let ids: Vec<u64> = self.items.iter().rev().map(|i| i.id).collect();
            if ids.is_empty() {
                ui.label(RichText::new("L'ardoise est vide.").weak());
            } else {
                let h = (ui.available_height() - 90.0).max(120.0);
                self.layer_list(ui, &ids, "all_layers_list", h, true);
            }
            ui.separator();
            self.layer_buttons(ui);
        });
    }
}

fn eye_resp_hit(r: &Rect, p: Option<egui::Pos2>) -> bool {
    p.map(|p| r.contains(p)).unwrap_or(false)
}

/// Œil ouvert (visible) ou barré (masqué).
fn paint_eye(p: &egui::Painter, c: egui::Pos2, open: bool, col: Color32) {
    let w = 7.5;
    let h = 4.5;
    let pts_top: Vec<egui::Pos2> = (0..=12).map(|i| {
        let t = i as f32 / 12.0;
        let x = -w + 2.0 * w * t;
        pos2(c.x + x, c.y - h * (1.0 - (x / w).powi(2)))
    }).collect();
    let pts_bot: Vec<egui::Pos2> = (0..=12).map(|i| {
        let t = i as f32 / 12.0;
        let x = -w + 2.0 * w * t;
        pos2(c.x + x, c.y + h * (1.0 - (x / w).powi(2)))
    }).collect();
    let s = Stroke::new(1.4, col);
    p.add(egui::Shape::line(pts_top, s));
    p.add(egui::Shape::line(pts_bot, s));
    if open {
        p.circle_filled(c, 2.3, col);
    } else {
        p.line_segment([c + vec2(-w, h + 1.0), c + vec2(w, -h - 1.0)], Stroke::new(1.6, col));
    }
}

/// Cadenas fermé ou ouvert.
fn paint_lock(p: &egui::Painter, c: egui::Pos2, closed: bool, col: Color32) {
    let body = Rect::from_center_size(c + vec2(0.0, 2.5), vec2(10.0, 7.5));
    p.rect_filled(body, CornerRadius::same(1), col);
    let s = Stroke::new(1.5, col);
    let top = body.top();
    let (l, r) = (c.x - 3.0, c.x + 3.0);
    let arc: Vec<egui::Pos2> = (0..=10).map(|i| {
        let a = std::f32::consts::PI * (i as f32 / 10.0);
        pos2(c.x - 3.0 * a.cos(), top - 1.0 - 3.5 * a.sin())
    }).collect();
    p.add(egui::Shape::line(arc, s));
    p.line_segment([pos2(l, top - 1.0), pos2(l, top)], s);
    if closed {
        p.line_segment([pos2(r, top - 1.0), pos2(r, top)], s);
    }
}
