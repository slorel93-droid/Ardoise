//! Interface : menus, barre d'outils, panneau de propriétés, mini-carte, fenêtres.

use crate::app::*;
use crate::model::*;
use crate::platform;
use egui::{
    pos2, vec2, Align, Align2, Button, Color32, Context, CornerRadius, Event, FontId, Key, Layout, Modifiers, RichText,
    Sense, Stroke, StrokeKind, Ui, Vec2,
};

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        crate::layout::apply_system_insets(ctx, raw);
        // On gère nous-mêmes Ctrl+C / Ctrl+X / Ctrl+V pour pouvoir coller images et fichiers.
        let editing_text = ctx.egui_wants_keyboard_input();
        let mut out = Vec::with_capacity(raw.events.len());
        for e in raw.events.drain(..) {
            if let Event::Key { key, pressed: true, modifiers, .. } = &e {
                let is_clip = modifiers.command && !modifiers.alt && matches!(key, Key::V | Key::C | Key::X);
                let shift_ins = modifiers.shift && *key == Key::Insert;
                let ctrl_ins = modifiers.command && *key == Key::Insert;
                if is_clip || shift_ins || ctrl_ins {
                    let k = if shift_ins { Key::V } else if ctrl_ins { Key::C } else { *key };
                    if editing_text {
                        match k {
                            Key::V => {
                                if let Ok(mut cb) = crate::clipboard::Clipboard::new() {
                                    if let Ok(t) = cb.get_text() {
                                        out.push(Event::Paste(t.replace("\r\n", "\n")));
                                    }
                                }
                            }
                            Key::C => out.push(Event::Copy),
                            _ => out.push(Event::Cut),
                        }
                    } else {
                        match k {
                            Key::V => {
                                self.req_paste = true;
                                self.req_paste_text = modifiers.shift && !shift_ins;
                            }
                            Key::C => self.req_copy = true,
                            _ => self.req_cut = true,
                        }
                    }
                    continue;
                }
            }
            out.push(e);
        }
        raw.events = out;
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        // Android : rien sous la barre de navigation / barre des tâches
        crate::layout::reserve_system_insets(ui);
        let ctx = ui.ctx().clone();
        self.process_jobs();
        if self.crop_mode && self.selection != [self.crop_for] {
            self.crop_mode = false;
        }
        self.tick_render();

        // fermeture : sauvegarde de session + proposition d'enregistrer
        if ctx.input(|i| i.viewport().close_requested()) {
            self.confirm_close_all();
            self.save_session_sync();
        }

        // barre d'enregistrement vidéo (au-dessus de tout)
        self.rec_bar(&ui.ctx().clone());

        // capture d'écran : sélection de la zone
        if self.shot.is_selecting() {
            self.shot_ui(ui);
            self.housekeeping();
            return;
        }

        // écran d'accueil (au démarrage, ou bouton 🏠)
        if self.show_start && self.render.is_none() {
            self.start_screen(ui);
            self.run_actions();
            self.housekeeping();
            return;
        }

        self.update_form_factor(&ctx);
        // pendant l'enregistrement de l'ardoise, les panneaux restent figés (et ancrés)
        let docked = self.form.docked_panels() || self.rec_layout.is_some();
        let (lib, layers, props) = self.panels_visible();
        if !self.export_hide_ui {
            self.top_bar(ui);
            self.tab_bar(ui);
            if self.show_toolbar {
                self.tool_bar(ui);
            }
            if layers {
                self.layers_panel(ui);
            }
            if docked {
                if lib {
                    self.library_panel(ui);
                }
                // Toujours affiché sur ordinateur : l'ardoise ne change plus de largeur
                // à chaque sélection. F4 le masque.
                if self.show_props {
                    self.props_panel(ui);
                }
            }
        }
        if self.render.is_none() {
            self.touch_gestures(&ctx);
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            self.canvas_ui(ui);
        });
        if !self.export_hide_ui {
            if !docked {
                // tablette / téléphone : panneaux flottants au-dessus de l'ardoise
                if lib {
                    self.library_overlay(&ctx);
                }
                if props {
                    self.props_overlay(&ctx);
                }
            }
            self.panels_restore_buttons(&ctx);
            self.zoom_widget(&ctx);
            if self.show_minimap {
                self.minimap(&ctx);
            }
            self.windows(&ctx);
            self.toasts_ui(&ctx);
        }

        if self.render.is_none() {
            self.keyboard(&ctx);
            self.dropped_files(&ctx);
        }
        if std::mem::take(&mut self.req_paste) {
            let t = std::mem::take(&mut self.req_paste_text);
            self.actions.push(if t { Action::PasteText } else { Action::Paste });
        }
        if std::mem::take(&mut self.req_copy) {
            self.actions.push(Action::Copy);
        }
        if std::mem::take(&mut self.req_cut) {
            self.actions.push(Action::Cut);
        }
        self.run_actions();
        self.housekeeping();
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_session_sync();
        // vidéo en cours : on la termine proprement (sinon le MP4 serait illisible)
        if let crate::shot::RecState::Recording { ctl, .. } = &self.rec {
            let _ = ctl.stop.compare_exchange(0, 1, std::sync::atomic::Ordering::Relaxed, std::sync::atomic::Ordering::Relaxed);
            for _ in 0..100 {
                if !ctl.running.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
}

fn swatch(ui: &mut Ui, color: Color32, selected: bool, display: Color32) -> bool {
    let side = if crate::layout::is_touch(ui.ctx()) { 34.0 } else { 20.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(side, side), Sense::click());
    let p = ui.painter();
    if color.a() == 0 {
        p.rect_filled(rect.shrink(2.0), 4.0, Color32::WHITE);
        p.line_segment([rect.left_bottom() + vec2(4.0, -4.0), rect.right_top() + vec2(-4.0, 4.0)], Stroke::new(1.5, Color32::from_rgb(229, 57, 53)));
        p.rect_stroke(rect.shrink(2.0), 4.0, Stroke::new(1.0, Color32::from_gray(170)), StrokeKind::Inside);
    } else {
        // damier pour la transparence
        if color.a() < 255 {
            p.rect_filled(rect.shrink(2.0), 4.0, Color32::WHITE);
        }
        p.rect_filled(rect.shrink(2.0), 4.0, display);
        p.rect_stroke(rect.shrink(2.0), 4.0, Stroke::new(1.0, Color32::from_black_alpha(50)), StrokeKind::Inside);
    }
    if selected {
        p.rect_stroke(rect.expand(1.0), 5.0, Stroke::new(2.0, ACCENT), StrokeKind::Inside);
    } else if resp.hovered() {
        p.rect_stroke(rect, 5.0, Stroke::new(1.0, ACCENT.gamma_multiply(0.6)), StrokeKind::Inside);
    }
    resp.clicked()
}

impl App {
    fn color_row(&self, ui: &mut Ui, current: Color32, colors: &[Color32], allow_none: bool, id: &str) -> Option<Color32> {
        let mut out = None;
        ui.horizontal_wrapped(|ui| {
            let gap = if crate::layout::is_touch(ui.ctx()) { 6.0 } else { 3.0 };
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            if allow_none && swatch(ui, Color32::TRANSPARENT, current.a() == 0, Color32::TRANSPARENT) {
                out = Some(Color32::TRANSPARENT);
            }
            for c in colors {
                if swatch(ui, *c, *c == current, self.ink(*c)) {
                    out = Some(*c);
                }
            }
            let mut custom = if current == INK { self.ink(INK) } else { current };
            // `push_id` crée un sous-Ui qui, lui, ne passe jamais à la ligne : s'il ne
            // reste pas la place, on change de ligne nous-mêmes. Sinon la rangée
            // débordait du panneau Propriétés (8 couleurs de notes + ce bouton au doigt).
            if ui.available_size_before_wrap().x < ui.spacing().interact_size.x.max(44.0) {
                ui.end_row();
            }
            ui.push_id(id, |ui| {
                if egui::color_picker::color_edit_button_srgba(ui, &mut custom, egui::color_picker::Alpha::OnlyBlend).changed() {
                    out = Some(custom);
                }
            })
            .response
            .on_hover_text("Couleur personnalisée");
        });
        out
    }

    /// Applique une modification à tous les éléments sélectionnés.
    /// Styles de texte : modèles (Titre, Sous-titre…), gras / italique / souligné / barré, alignement.
    fn text_style_ui(&mut self, ui: &mut Ui, note: bool) {
        let ids = self.text_targets();
        let Some(first) = ids.first().and_then(|id| self.item(*id)) else { return };
        let fx = first.kind.text_fx().unwrap_or_default();
        let z = self.zoom;
        ui.add_space(4.0);
        ui.label("Style");
        let presets: [(&str, f32, bool); 4] = if note {
            [("Titre", 30.0, true), ("Sous-titre", 24.0, true), ("Normal", 18.0, false), ("Petit", 14.0, false)]
        } else {
            [("Titre", 40.0, true), ("Sous-titre", 28.0, true), ("Normal", 20.0, false), ("Petit", 14.0, false)]
        };
        ui.horizontal_wrapped(|ui| {
            for (name, px, bold) in presets {
                let mut t = RichText::new(name);
                if bold {
                    t = t.strong();
                }
                if ui.button(t).on_hover_text(format!("{px:.0} px{}", if bold { ", gras" } else { "" })).clicked() {
                    let ns = px / z;
                    self.checkpoint_tag("preset");
                    for it in self.items.iter_mut().filter(|i| ids.contains(&i.id)) {
                        if let Kind::Text { size, .. } | Kind::Note { size, .. } = &mut it.kind {
                            *size = ns;
                        }
                        it.kind.set_text_fx(|f| f.bold = bold);
                    }
                }
            }
        });
        ui.horizontal(|ui| {
            let toggles: [(RichText, bool, &str, u8); 4] = [
                (RichText::new(" G ").strong(), fx.bold, "Gras (Ctrl+B)", 0),
                (RichText::new(" I ").italics(), fx.italic, "Italique (Ctrl+I)", 1),
                (RichText::new(" S ").underline(), fx.underline, "Souligné (Ctrl+U)", 2),
                (RichText::new(" B ").strikethrough(), fx.strike, "Barré (Ctrl+Maj+X)", 3),
            ];
            for (label, on, tip, k) in toggles {
                if ui.add(Button::selectable(on, label.size(15.0))).on_hover_text(tip).clicked() {
                    self.actions.push(Action::ToggleTextFx(k));
                }
            }
        });
        ui.horizontal(|ui| {
            for (a, tip) in [(0u8, "Aligner à gauche"), (1, "Centrer"), (2, "Aligner à droite")] {
                let t = crate::layout::target(ui.ctx(), 26.0);
                let resp = ui.add_sized([t, crate::layout::target(ui.ctx(), 24.0)], Button::selectable(fx.align == a, "")).on_hover_text(tip);
                let r = resp.rect.shrink2(vec2(6.0, 6.0));
                let col = ui.visuals().widgets.inactive.fg_stroke.color;
                for (n, w) in [(0, 1.0), (1, 0.6), (2, 1.0), (3, 0.6)] {
                    let y = r.top() + n as f32 * r.height() / 3.0;
                    let len = r.width() * w;
                    let x0 = match a {
                        1 => r.center().x - len / 2.0,
                        2 => r.right() - len,
                        _ => r.left(),
                    };
                    ui.painter().line_segment([pos2(x0, y), pos2(x0 + len, y)], Stroke::new(1.4, col));
                }
                if resp.clicked() && fx.align != a {
                    self.set_text_fx_on(&ids, |f| f.align = a);
                }
            }
        });
    }

    /// Rotation : angle en degrés (éléments « boîte ») et quarts de tour.
    fn rotation_ui(&mut self, ui: &mut Ui, sel: &[u64], first: &Item) {
        let items: Vec<&Item> = self.items.iter().filter(|i| sel.contains(&i.id) && !i.locked).collect();
        if items.is_empty() {
            return;
        }
        let boxes = sel.len() == 1 && items.iter().all(|i| i.rotates_as_box());
        let pivot = items.iter().map(|i| i.aabb()).reduce(|a, b| a.union(b)).unwrap().center();
        let inner_text = items.iter().all(|i| i.has_inner_text());
        ui.label("Rotation");
        let t = crate::layout::target(ui.ctx(), 24.0);
        ui.horizontal(|ui| {
            if boxes {
                let mut deg = first.rotation.to_degrees();
                let resp = ui.add(egui::DragValue::new(&mut deg).speed(1.0).range(-180.0..=180.0).suffix("°").max_decimals(1));
                if resp.changed() {
                    let a = crate::model::norm_angle(deg.to_radians());
                    self.apply("rotation", |i| if !i.locked { i.rotation = a });
                }
            }
            let turn = |ui: &mut Ui, label: &str, tip: &str, delta: f32, this: &mut Self| {
                if ui.add_sized([t + 6.0, t], Button::new(label)).on_hover_text(tip).clicked() {
                    this.apply("rotate_q", |i| if !i.locked { i.rotate_about(pivot, delta) });
                }
            };
            turn(ui, "↺", "Quart de tour à gauche", -std::f32::consts::FRAC_PI_2, self);
            turn(ui, "↻", "Quart de tour à droite", std::f32::consts::FRAC_PI_2, self);
            if boxes && items_rotated(self, sel) && ui.add_sized([t + 6.0, t], Button::new("0°")).on_hover_text("Remettre droit").clicked() {
                self.apply("rotation", |i| if !i.locked { i.rotation = 0.0 });
            }
        });
        // Rotation du texte des formes et des notes, indépendante de l'élément
        if inner_text {
            ui.label("Rotation du texte");
            let upright = first.text_upright;
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!upright, |ui| {
                    let mut deg = first.text_angle.to_degrees();
                    if ui.add(egui::DragValue::new(&mut deg).speed(1.0).range(-180.0..=180.0).suffix("°").max_decimals(1)).changed() {
                        let a = crate::model::norm_angle(deg.to_radians());
                        self.apply("text_angle", |i| if !i.locked { i.text_angle = a });
                    }
                    for (label, tip, d) in [("↺", "Texte : quart de tour à gauche", -90f32), ("↻", "Texte : quart de tour à droite", 90.0)] {
                        if ui.add_sized([t + 6.0, t], Button::new(label)).on_hover_text(tip).clicked() {
                            let d = d.to_radians();
                            self.apply("text_angle_q", |i| if !i.locked { i.text_angle = crate::model::norm_angle(i.text_angle + d) });
                        }
                    }
                    if first.text_angle != 0.0 && ui.add_sized([t + 6.0, t], Button::new("0°")).on_hover_text("Texte dans le sens de l'élément").clicked() {
                        self.apply("text_angle", |i| if !i.locked { i.text_angle = 0.0 });
                    }
                });
            });
            let mut up = upright;
            if ui.checkbox(&mut up, "Texte toujours horizontal").on_hover_text("Le texte reste droit même si l'élément est tourné").changed() {
                self.apply("text_upright", |i| if !i.locked { i.text_upright = up });
            }
        }
        ui.add_space(2.0);
    }

    pub(crate) fn apply(&mut self, tag: &'static str, mut f: impl FnMut(&mut Item)) {
        self.checkpoint_tag(tag);
        let sel = self.selection.clone();
        for it in self.items.iter_mut().filter(|i| sel.contains(&i.id)) {
            f(it);
            it.refresh_bounds();
        }
    }

    // ------------------------------------------------------------ barre du haut

    fn top_bar(&mut self, ui: &mut Ui) {
        egui::Panel::top("top").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                let mut a = Vec::new();
                let item = |ui: &mut Ui, label: &str, sc: &str, act: Action, a: &mut Vec<Action>| {
                    if ui.add(Button::new(label).shortcut_text(sc)).clicked() {
                        a.push(act);
                        ui.close();
                    }
                };
                ui.menu_button("Fichier", |ui| {
                    ui.set_min_width(250.0);
                    item(ui, "🏠 Accueil", "", Action::ShowStart, &mut a);
                    ui.separator();
                    item(ui, "Nouvelle ardoise (onglet)", "Ctrl+N", Action::New, &mut a);
                    item(ui, "Ouvrir…", "Ctrl+O", Action::Open, &mut a);
                    item(ui, "Fermer l'onglet", "Ctrl+W", Action::CloseTab(self.active), &mut a);
                    ui.separator();
                    item(ui, "Enregistrer", "Ctrl+S", Action::Save, &mut a);
                    item(ui, "Enregistrer sous…", "Ctrl+Maj+S", Action::SaveAs, &mut a);
                    ui.separator();
                    item(ui, "🖶 Imprimer…", "Ctrl+P", Action::Print, &mut a);
                    item(ui, "Exporter en image PNG…", "Ctrl+E", Action::ExportPng, &mut a);
                    item(ui, "📐 Exporter en DWG / DXF…", "", Action::ExportCad, &mut a);
                    item(ui, "🔗 Fusionner des calques…", "", Action::MergeLayers, &mut a);
                    ui.separator();
                    if ui.button("Quitter").clicked() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
                ui.menu_button("Édition", |ui| {
                    ui.set_min_width(240.0);
                    item(ui, "Annuler", "Ctrl+Z", Action::Undo, &mut a);
                    item(ui, "Rétablir", "Ctrl+Y", Action::Redo, &mut a);
                    ui.separator();
                    item(ui, "Couper", "Ctrl+X", Action::Cut, &mut a);
                    item(ui, "Copier", "Ctrl+C", Action::Copy, &mut a);
                    item(ui, "Coller", "Ctrl+V", Action::Paste, &mut a);
                    item(ui, "Coller comme texte", "Ctrl+Maj+V", Action::PasteText, &mut a);
                    item(ui, "Dupliquer", "Ctrl+D", Action::Duplicate, &mut a);
                    item(ui, "Supprimer", "Suppr", Action::Delete, &mut a);
                    ui.separator();
                    item(ui, "Tout sélectionner", "Ctrl+A", Action::SelectAll, &mut a);
                    item(ui, "Premier plan", "PgPréc", Action::BringFront, &mut a);
                    item(ui, "Monter d'un niveau", "Ctrl+PgPréc", Action::Forward, &mut a);
                    item(ui, "Descendre d'un niveau", "Ctrl+PgSuiv", Action::Backward, &mut a);
                    item(ui, "Arrière-plan", "PgSuiv", Action::SendBack, &mut a);
                    item(ui, "Verrouiller / déverrouiller", "Ctrl+L", Action::ToggleLock, &mut a);
                    item(ui, "Masquer / afficher", "Ctrl+H", Action::ToggleHide, &mut a);
                    item(ui, "Afficher les éléments masqués", "Ctrl+Maj+H", Action::ShowAll, &mut a);
                    ui.separator();
                    item(ui, "Grouper", "Ctrl+G", Action::Group, &mut a);
                    item(ui, "Dissocier", "Ctrl+Maj+G", Action::Ungroup, &mut a);
                });
                ui.menu_button("Insérer", |ui| {
                    ui.set_min_width(240.0);
                    item(ui, "🖼 Image…", "", Action::InsertImage, &mut a);
                    item(ui, "📷 Capture d'écran", "F8", Action::ScreenCapture, &mut a);
                    item(ui, "⏺ Filmer l'ardoise (vidéo)", "F9", Action::RecordBoard, &mut a);
                    item(ui, "📄 Fichier / PDF…", "", Action::InsertFile, &mut a);
                    item(ui, "📐 Dessin DWG / DXF…", "", Action::InsertCad, &mut a);
                    item(ui, "📽 Présentation PowerPoint…", "", Action::InsertPptx, &mut a);
                    item(ui, "🔗 Lien web…", "Ctrl+K", Action::InsertLink, &mut a);
                    if ui.add(Button::new("★ Bibliothèque de formes").shortcut_text("I")).clicked() {
                        self.show_library = true;
                        ui.close();
                    }
                    item(ui, "▦ Tableau", "", Action::InsertTable, &mut a);
                    item(ui, "📊 Tableau depuis Excel / CSV…", "", Action::ImportTable, &mut a);
                    ui.separator();
                    if ui.add(Button::new("T  Texte").shortcut_text("T")).clicked() {
                        self.tool = Tool::Text;
                        ui.close();
                    }
                    if ui.add(Button::new("📝 Note autocollante").shortcut_text("N")).clicked() {
                        self.tool = Tool::Note;
                        ui.close();
                    }
                });
                ui.menu_button("Affichage", |ui| {
                    ui.set_min_width(260.0);
                    if ui.add(Button::new("Plein écran").shortcut_text("F11")).on_hover_text("Remplit l'écran où se trouve la fenêtre").clicked() {
                        self.toggle_fullscreen();
                        ui.close();
                    }
                    if ui.add(egui::Checkbox::new(&mut self.show_toolbar, "Barre d'outils  (F3)")).changed() {
                        self.save_settings();
                    }
                    if ui.add(egui::Checkbox::new(&mut self.show_props, "Panneau des propriétés  (F4)")).changed() {
                        self.save_settings();
                    }
                    ui.separator();
                    item(ui, "Tout afficher", "Ctrl+1", Action::ZoomFit, &mut a);
                    item(ui, "Zoom 100 %", "Ctrl+0", Action::Zoom100, &mut a);
                    item(ui, "Zoom avant", "Ctrl++", Action::ZoomIn, &mut a);
                    item(ui, "Zoom arrière", "Ctrl+-", Action::ZoomOut, &mut a);
                    ui.separator();
                    if ui.checkbox(&mut self.show_grid, "Grille de points").changed() {
                        self.save_settings();
                    }
                    if ui.checkbox(&mut self.show_minimap, "Mini-carte").changed() {
                        self.save_settings();
                    }
                    ui.checkbox(&mut self.show_library, "Bibliothèque de formes");
                    let mut l = self.show_layers;
                    if ui.add(egui::Checkbox::new(&mut l, "Panneau des calques  (F7)")).changed() {
                        a.push(Action::ToggleLayers);
                    }
                    ui.checkbox(&mut self.snap_guides, "Repères d'alignement magnétiques");
                    if ui.checkbox(&mut self.touch_mode, "Mode tactile (grandes commandes)").on_hover_text("Commandes de 44 px, poignées agrandies : pour un écran tactile ou une tablette").changed() {
                        self.touch_auto_done = true;
                        self.apply_theme();
                        self.save_settings();
                    }
                    if ui.checkbox(&mut self.dark, "Thème sombre").changed() {
                        self.apply_theme();
                        self.save_settings();
                    }
                });
                ui.menu_button("Aide", |ui| {
                    if ui.add(Button::new("Raccourcis et astuces").shortcut_text("F1")).clicked() {
                        self.show_help = true;
                        ui.close();
                    }
                    ui.label(RichText::new(concat!("Ardoise ", env!("CARGO_PKG_VERSION"))).weak());
                });
                self.actions.extend(a);

                // téléphone : seuls annuler / rétablir / enregistrer restent dans la barre
                // (thème, aide et impression sont dans les menus), sinon tout se chevauche
                let compact = self.form == crate::layout::FormFactor::Phone;
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !compact {
                    if ui.button(if self.dark { "☀" } else { "🌙" }).on_hover_text("Basculer clair / sombre").clicked() {
                        self.dark = !self.dark;
                        self.apply_theme();
                        self.save_settings();
                    }
                    if ui.button("❓").on_hover_text("Aide (F1)").clicked() {
                        self.show_help = !self.show_help;
                    }
                    ui.separator();
                    }
                    if ui.add_enabled(!self.redo.is_empty(), Button::new("↪")).on_hover_text("Rétablir (Ctrl+Y)").clicked() {
                        self.actions.push(Action::Redo);
                    }
                    if ui.add_enabled(!self.undo.is_empty(), Button::new("↩")).on_hover_text("Annuler (Ctrl+Z)").clicked() {
                        self.actions.push(Action::Undo);
                    }
                    if ui.button("💾").on_hover_text("Enregistrer (Ctrl+S)").clicked() {
                        self.actions.push(Action::Save);
                    }
                    if !compact && ui.button("🖶").on_hover_text("Imprimer (Ctrl+P)").clicked() {
                        self.actions.push(Action::Print);
                    }
                });
            });
        });
    }

    // ------------------------------------------------------------ outils

    fn tool_bar(&mut self, ui: &mut Ui) {
        let touch = crate::layout::is_touch(ui.ctx());
        // bw × bh : taille d'un bouton de la barre (44 px au doigt)
        let (bw, bh) = if touch { (44.0f32, 44.0f32) } else { (40.0f32, 34.0f32) };
        egui::Panel::left("tools").resizable(false).exact_size(bw + 14.0).show(ui, |ui| {
            // la barre défile quand la fenêtre est trop basse (sinon les derniers outils disparaissent)
            egui::ScrollArea::vertical().id_salt("tools_scroll").show(ui, |ui| {
            ui.add_space(6.0);
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                let tools: [(Tool, &str); 16] = [
                    (Tool::Select, "Sélection (V)\nCliquer, glisser, redimensionner"),
                    (Tool::Hand, "Main (H)\nAstuce : Espace + glisser ou clic molette"),
                    (Tool::Text, "Texte (T)\nAstuce : double-cliquez n'importe où"),
                    (Tool::Note, "Note autocollante (N)"),
                    (Tool::Shape(ShapeKind::Rect), "Rectangle (R)"),
                    (Tool::Shape(ShapeKind::Ellipse), "Ellipse (O)"),
                    (Tool::Shape(ShapeKind::Diamond), "Losange (D)"),
                    (Tool::Arrow, "Flèche (A)\nPartez d'un élément et relâchez sur un autre : la flèche reste accrochée"),
                    (Tool::Connector, "Connecteur coudé (C)\nRelie deux éléments à angle droit"),
                    (Tool::Line, "Ligne (L)\nS'accroche aux points des dessins DWG (Ctrl = sans accroche)"),
                    (Tool::Measure, "Cote (Q)\nGlissez d'un point à l'autre : la longueur réelle s'affiche.\nLes extrémités s'accrochent aux points des dessins DWG / DXF."),
                    (Tool::Trim, "Ajuster / couper (J)\nCliquez la partie d'une ligne à enlever : elle est coupée aux intersections avec les autres lignes (comme AJUSTER / TRIM dans AutoCAD)."),
                    (Tool::Pen, "Crayon (P)"),
                    (Tool::Marker, "Surligneur (M)"),
                    (Tool::Eraser, "Gomme (E)\nEfface une partie des traits du crayon et du surligneur.\nS Pen : maintenez le bouton du stylet pour gommer."),
                    (Tool::Laser, "Pointeur laser (K)\nPour les réunions : maintenez le clic, la traînée s'efface toute seule.\nRien n'est ajouté à l'ardoise."),
                ];
                for (t, tip) in tools {
                    let sel = self.tool == t;
                    let resp = ui.add_sized([bw, bh], Button::selectable(sel, "")).on_hover_text(tip);
                    let col = if sel { ui.visuals().selection.stroke.color } else { ui.visuals().widgets.inactive.fg_stroke.color };
                    paint_tool_icon(ui.painter(), resp.rect.shrink2(vec2((bw - 20.0) / 2.0, (bh - 20.0) / 2.0)), t, col);
                    if resp.clicked() {
                        self.stop_edit();
                        self.tool = t;
                    }
                }
                ui.separator();
                let col = ui.visuals().widgets.inactive.fg_stroke.color;
                // bibliothèque
                let resp = ui.add_sized([bw, bh], Button::selectable(self.show_library, "")).on_hover_text("Bibliothèque de formes (I)\nOrganigramme, réseau & informatique, UML, pictogrammes…");
                {
                    let r = egui::Rect::from_center_size(resp.rect.center(), vec2(20.0, 20.0));
                    let p = ui.painter();
                    let c = if self.show_library { ui.visuals().selection.stroke.color } else { col };
                    p.rect_stroke(egui::Rect::from_min_size(r.min, vec2(9.0, 9.0)), 1.0, Stroke::new(1.5, c), StrokeKind::Middle);
                    p.circle_stroke(pos2(r.max.x - 5.0, r.min.y + 5.0), 4.5, Stroke::new(1.5, c));
                    p.add(egui::Shape::closed_line(vec![pos2(r.center().x, r.max.y - 9.0), pos2(r.center().x + 6.0, r.max.y), pos2(r.center().x - 6.0, r.max.y)], Stroke::new(1.5, c)));
                }
                if resp.clicked() {
                    self.show_library = !self.show_library;
                    // tablette / téléphone : on replie les propriétés pour laisser voir l'ardoise
                    if self.show_library && !self.form.docked_panels() {
                        self.props_collapsed = true;
                    }
                    self.save_settings();
                }
                // Insérer : un seul bouton « + » avec des libellés en clair (image, capture,
                // vidéo, fichier, lien, tableau) au lieu de six icônes difficiles à distinguer.
                let resp = ui.add_sized([bw, bh], Button::new(RichText::new("+").size(24.0))).on_hover_text("Insérer : image, capture, vidéo, fichier, lien, tableau…");
                egui::Popup::menu(&resp).align(egui::RectAlign::RIGHT_START).show(|ui| {
                    ui.set_min_width(250.0);
                    let mut item = |ui: &mut Ui, label: &str, sc: &str, act: Action| {
                        if ui.add(Button::new(label).shortcut_text(sc)).clicked() {
                            self.actions.push(act);
                            ui.close();
                        }
                    };
                    item(ui, "🖼  Image…", "Ctrl+V", Action::InsertImage);
                    item(ui, "📷  Capture d'écran", "F8", Action::ScreenCapture);
                    item(ui, "⏺  Filmer l'ardoise (vidéo)", "F9", Action::RecordBoard);
                    item(ui, "📎  Fichier ou PDF…", "", Action::InsertFile);
                    if cfg!(target_os = "android") {
                        let files = platform::list_cad_files();
                        ui.menu_button("📐  Dessin DWG / DXF", |ui| {
                            if files.is_empty() {
                                ui.label(RichText::new("Copiez vos fichiers .dwg / .dxf dans Documents/Ardoise : ils apparaîtront ici.").weak().small());
                            }
                            for (k, f) in files.iter().enumerate() {
                                item(ui, &platform::file_name(&f.to_string_lossy()), "", Action::InsertCadIndex(k));
                            }
                        });
                    } else {
                        item(ui, "📐  Dessin DWG / DXF…", "", Action::InsertCad);
                    }
                    if cfg!(target_os = "android") {
                        let files = platform::list_pptx_files();
                        ui.menu_button("📽  Présentation PowerPoint", |ui| {
                            if files.is_empty() {
                                ui.label(RichText::new("Copiez vos fichiers .pptx dans Documents/Ardoise : ils apparaîtront ici.").weak().small());
                            }
                            for (k, f) in files.iter().enumerate() {
                                item(ui, &platform::file_name(&f.to_string_lossy()), "", Action::InsertPptxIndex(k));
                            }
                        });
                    } else {
                        item(ui, "📽  Présentation PowerPoint…", "", Action::InsertPptx);
                    }
                    item(ui, "🔗  Lien web…", "Ctrl+K", Action::InsertLink);
                    item(ui, "▦  Tableau", "", Action::InsertTable);
                    item(ui, "📊  Tableau depuis Excel / CSV…", "", Action::ImportTable);
                    ui.separator();
                    ui.label(RichText::new("Astuce : collez (Ctrl+V) ou glissez-déposez images, fichiers et cellules Excel directement sur l'ardoise.").weak().small());
                });
                // pendant l'enregistrement de l'ardoise : bouton ■ toujours visible pour arrêter
                if matches!(self.rec, crate::shot::RecState::Recording { board: true, .. }) {
                    let resp = ui.add_sized([bw, bh], Button::selectable(true, "")).on_hover_text("Arrêter l'enregistrement (F9)");
                    let c = resp.rect.center();
                    ui.painter().rect_filled(egui::Rect::from_center_size(c, vec2(11.0, 11.0)), 2.0, Color32::from_rgb(220, 38, 38));
                    if resp.clicked() {
                        self.actions.push(Action::RecordBoard);
                    }
                }
                ui.add_space(6.0);
            });
            });
        });
    }

    // ------------------------------------------------------------ bibliothèque

    fn library_panel(&mut self, ui: &mut Ui) {
        egui::Panel::left("library").resizable(false).exact_size(246.0).show(ui, |ui| {
            ui.set_max_width(234.0);
            self.library_contents(ui, None);
        });
    }

    /// Bibliothèque flottante (tablette / téléphone) : elle passe au-dessus de l'ardoise
    /// au lieu de la rétrécir, et se referme après l'insertion d'une forme.
    fn library_overlay(&mut self, ctx: &Context) {
        // pendant le glisser d'une forme, le panneau s'efface pour laisser voir l'ardoise
        if egui::DragAndDrop::has_payload_of_type::<LibItem>(ctx) {
            return;
        }
        let c = self.canvas;
        let w = if self.form == crate::layout::FormFactor::Phone { (c.width() - 16.0).max(200.0) } else { 280.0f32.min(c.width() - 16.0) };
        let h = (c.height() - 16.0).max(120.0);
        egui::Area::new(egui::Id::new("library_overlay"))
            .fixed_pos(c.left_top() + vec2(8.0, 8.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).corner_radius(CornerRadius::same(10)).inner_margin(10.0).show(ui, |ui| {
                    ui.set_width(w - 20.0);
                    self.library_contents(ui, Some(h - 130.0));
                });
            });
    }

    fn library_contents(&mut self, ui: &mut Ui, scroll_h: Option<f32>) {
        {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.heading("Formes");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let t = crate::layout::target(ui.ctx(), 22.0);
                    if ui.add(Button::new("✖").frame(false).min_size(vec2(t, t))).on_hover_text("Fermer (I)").clicked() {
                        self.show_library = false;
                        self.save_settings();
                    }
                });
            });
            ui.add(egui::TextEdit::singleline(&mut self.library_search).hint_text("🔍 Rechercher (serveur, pare-feu…)").desired_width(f32::INFINITY));
            ui.label(RichText::new("Cliquez ou glissez sur l'ardoise").weak().small());
            ui.add_space(2.0);
            let q = self.library_search.trim().to_lowercase();
            let mut sa = egui::ScrollArea::vertical();
            if let Some(h) = scroll_h {
                sa = sa.max_height(h).min_scrolled_height(h);
            }
            sa.show(ui, |ui| {
                for (cat, kinds) in crate::stencils::LIBRARY {
                    let list: Vec<ShapeKind> = kinds.iter().copied().filter(|k| q.is_empty() || k.label().to_lowercase().contains(&q) || cat.to_lowercase().contains(&q)).collect();
                    if list.is_empty() {
                        continue;
                    }
                    let h = egui::CollapsingHeader::new(RichText::new(*cat).strong()).id_salt(*cat).default_open(true);
                    let h = if q.is_empty() { h } else { h.open(Some(true)) };
                    h.show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
                            for k in list.iter() {
                                self.lib_tile(ui, LibItem::Shape(*k), k.label());
                            }
                        });
                    });
                }
                let glyphs: Vec<(&'static str, &'static str)> = ICONS.iter().copied().filter(|(_, t)| q.is_empty() || t.to_lowercase().contains(&q)).collect();
                if !glyphs.is_empty() {
                    let h = egui::CollapsingHeader::new(RichText::new("Pictogrammes").strong()).id_salt("picto").default_open(true);
                    let h = if q.is_empty() { h } else { h.open(Some(true)) };
                    h.show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
                            for (g, t) in glyphs.iter() {
                                self.lib_tile(ui, LibItem::Glyph(g), t);
                            }
                        });
                    });
                }
            });
        }
    }

    fn lib_tile(&mut self, ui: &mut Ui, item: LibItem, tip: &str) {
        let side = crate::layout::target(ui.ctx(), 40.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(side, side), Sense::click_and_drag());
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(rect, 6.0, ui.visuals().widgets.hovered.weak_bg_fill);
        }
        match item {
            LibItem::Shape(k) => {
                let ds = k.default_size();
                let s = ((side - 9.0) / ds.x).min((side - 9.0) / ds.y);
                let inner = egui::Rect::from_center_size(rect.center() - if k.label_pos() == crate::stencils::LabelPos::Below { vec2(0.0, 0.0) } else { Vec2::ZERO }, ds * s);
                // en thème sombre, contour clair : sinon les formes sans remplissage
                // (acteur UML, pictogrammes) disparaissent sur le fond du panneau
                let stroke = if self.dark { Color32::from_gray(200) } else { k.default_stroke() };
                crate::stencils::draw(p, k, inner, Stroke::new(1.1, stroke), k.default_fill(), false);
            }
            LibItem::Glyph(g) => {
                p.text(rect.center(), Align2::CENTER_CENTER, g, FontId::proportional(22.0), self.ink(INK));
            }
        }
        let resp = resp.on_hover_text(tip);
        resp.dnd_set_drag_payload(item);
        if resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        if resp.clicked() {
            match item {
                LibItem::Shape(k) => self.insert_stencil(k, None),
                LibItem::Glyph(g) => self.insert_icon(g, None),
            }
            // panneau flottant : on le referme pour voir la forme insérée
            if !self.form.docked_panels() {
                self.show_library = false;
            }
        }
    }

    // ------------------------------------------------------------ propriétés

    fn props_panel(&mut self, ui: &mut Ui) {
        // Au doigt, les commandes font 44 px : 252 px ne suffisaient plus et le contenu
        // débordait de l'écran (Galaxy Tab en paysage).
        let w = if crate::layout::is_touch(ui.ctx()) { 340.0 } else { 252.0 };
        egui::Panel::right("props").resizable(false).exact_size(w).show(ui, |ui| {
            // `both` : la zone ne prend jamais plus que la largeur du panneau. Avec
            // `vertical`, un contenu trop large agrandissait le panneau, qu'egui
            // décalait alors hors de l'écran (moitié gauche coupée sur tablette).
            egui::ScrollArea::both().auto_shrink([false, true]).show(ui, |ui| {
                ui.set_max_width(ui.available_width());
                ui.add_space(6.0);
                self.props_contents(ui);
                ui.add_space(10.0);
            });
        });
    }

    /// Contenu du panneau des propriétés : d'abord ce que l'on modifie le plus
    /// (couleurs, texte, disposition), puis les calques de la sélection, repliés.
    fn props_contents(&mut self, ui: &mut Ui) {
        if self.edit_cmd.is_some() {
            self.edit_cmd_panel(ui);
        } else if self.selection.is_empty() {
            self.tool_style_ui(ui);
        } else {
            self.selection_ui(ui);
            ui.add_space(6.0);
            ui.label(RichText::new("Modifier (CAO)").strong()).on_hover_text("Avec un point de base qui s'accroche aux points du dessin, comme dans AutoCAD");
            ui.horizontal_wrapped(|ui| {
                use crate::cad_edit::EditOp;
                for (op, t) in [(EditOp::Move, "↔ Déplacer"), (EditOp::Copy, "📋 Copier"), (EditOp::Rotate, "⟳ Rotation"), (EditOp::Scale, "🔍 Échelle")] {
                    if ui.button(t).clicked() {
                        self.actions.push(Action::EditCmd(op));
                    }
                }
                if ui.button("✂ Ajuster").on_hover_text("Outil Ajuster / couper (J)").clicked() {
                    self.selection.clear();
                    self.tool = Tool::Trim;
                }
            });
            ui.add_space(6.0);
            ui.separator();
            self.selection_layers_ui(ui);
        }
    }

    /// Propriétés flottantes (tablette : à droite ; téléphone : volet en bas).
    /// Repliables pour libérer l'ardoise ; l'ardoise garde toujours sa taille.
    fn props_overlay(&mut self, ctx: &Context) {
        let c = self.canvas;
        let phone = self.form == crate::layout::FormFactor::Phone;
        let (pos, pivot, w, max_h) = if phone {
            (c.left_bottom(), Align2::LEFT_BOTTOM, c.width(), (c.height() * 0.45).max(160.0))
        } else {
            (c.right_top() + vec2(-8.0, 8.0), Align2::RIGHT_TOP, 272.0f32.min(c.width() - 16.0), (c.height() - 16.0).max(160.0))
        };
        let radius = if phone { CornerRadius { nw: 14, ne: 14, sw: 0, se: 0 } } else { CornerRadius::same(10) };
        egui::Area::new(egui::Id::new("props_overlay"))
            .fixed_pos(pos)
            .pivot(pivot)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).corner_radius(radius).inner_margin(10.0).show(ui, |ui| {
                    ui.set_width(w - 20.0);
                    if phone {
                        // poignée du volet : signale qu'il se replie (comme les volets Android / iOS)
                        let (r, resp) = ui.allocate_exact_size(vec2(w - 20.0, 10.0), Sense::click());
                        let bar = egui::Rect::from_center_size(r.center(), vec2(36.0, 4.0));
                        ui.painter().rect_filled(bar, 2.0, ui.visuals().weak_text_color().gamma_multiply(0.6));
                        if resp.clicked() {
                            self.props_collapsed = !self.props_collapsed;
                        }
                    }
                    let title = if self.selection.is_empty() { "Outil" } else { "Propriétés" };
                    let toggle = ui
                        .horizontal(|ui| {
                            ui.label(RichText::new(title).strong());
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let (icon, tip) = if self.props_collapsed { ("⏶", "Afficher les propriétés") } else { ("⏷", "Replier les propriétés") };
                                let t = crate::layout::target(ui.ctx(), 26.0);
                                ui.add(Button::new(icon).min_size(vec2(t, t))).on_hover_text(tip).clicked()
                            })
                            .inner
                        })
                        .inner;
                    if toggle {
                        self.props_collapsed = !self.props_collapsed;
                    }
                    if !self.props_collapsed {
                        ui.separator();
                        egui::ScrollArea::vertical().max_height(max_h - 60.0).min_scrolled_height(max_h - 60.0).show(ui, |ui| {
                            self.props_contents(ui);
                            ui.add_space(6.0);
                        });
                    }
                });
            });
    }

    /// Deux doigts : déplacer la vue (le pincement pour zoomer est géré par l'ardoise).
    /// Le premier doigt a pu commencer un trait ou un déplacement : on l'annule.
    fn touch_gestures(&mut self, ctx: &Context) {
        let Some(mt) = ctx.multi_touch().filter(|m| m.num_touches >= 2) else {
            self.touch_rotate = None;
            return;
        };
        let over = ctx.input(|i| i.pointer.hover_pos()).map(|p| self.canvas.contains(p)).unwrap_or(true);
        if !over && self.touch_rotate.is_none() {
            return;
        }
        // Début du geste : deux doigts posés sur la sélection → on la tourne
        // (et on la déplace) au lieu de faire défiler l'ardoise.
        if self.touch_rotate.is_none() {
            let w = self.to_world(mt.center_pos);
            let on_sel = self.hit_test(w).map(|id| self.selection.contains(&id)).unwrap_or(false);
            let pivot = self
                .items
                .iter()
                .filter(|i| self.selection.contains(&i.id) && !i.locked)
                .map(|i| i.aabb())
                .reduce(|a, b| a.union(b))
                .map(|r| r.center());
            self.touch_rotate = Some(match (on_sel, pivot) {
                (true, Some(p)) => {
                    self.checkpoint();
                    Some(p)
                }
                _ => None,
            });
        }
        match std::mem::take(&mut self.drag) {
            Drag::Draw { id } | Drag::Create { id, .. } => {
                self.items.retain(|i| i.id != id);
                self.selection.retain(|s| *s != id);
                if self.editing == Some(id) {
                    self.editing = None;
                }
            }
            Drag::Move { orig, .. } | Drag::ResizeMulti { orig, .. } => {
                for o in orig {
                    if let Some(it) = self.item_mut(o.id) {
                        *it = o;
                    }
                }
            }
            Drag::Resize { orig, .. } => {
                if let Some(it) = self.item_mut(orig.id) {
                    *it = orig;
                }
            }
            _ => {}
        }
        self.guides.clear();
        if let Some(Some(pivot)) = self.touch_rotate {
            let mv = mt.translation_delta / self.zoom;
            let np = pivot + mv;
            let sel = self.selection.clone();
            for it in self.items.iter_mut().filter(|i| sel.contains(&i.id) && !i.locked) {
                it.translate(mv);
                it.rotate_about(np, mt.rotation_delta);
            }
            self.touch_rotate = Some(Some(np));
            self.mark_dirty();
        } else {
            self.offset -= mt.translation_delta / self.zoom;
        }
        ctx.request_repaint();
    }

    /// Barre d'outils ou propriétés masquées : un petit bouton sur le bord de l'ardoise
    /// les fait revenir (indispensable au doigt, sans clavier). En plein écran, un
    /// bouton permet aussi d'en sortir.
    fn panels_restore_buttons(&mut self, ctx: &Context) {
        let t = crate::layout::target(ctx, 28.0);
        let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        if !self.show_toolbar {
            egui::Area::new(egui::Id::new("restore_toolbar"))
                .fixed_pos(self.canvas.left_top() + vec2(8.0, 8.0))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    if ui.add(Button::new(RichText::new("☰").size(16.0)).min_size(vec2(t, t))).on_hover_text("Afficher la barre d'outils (F3)").clicked() {
                        self.show_toolbar = true;
                        self.save_settings();
                    }
                });
        }
        if fullscreen {
            egui::Area::new(egui::Id::new("exit_fullscreen"))
                .fixed_pos(self.canvas.center_top() + vec2(0.0, 8.0))
                .pivot(Align2::CENTER_TOP)
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    if ui.add(Button::new("Quitter le plein écran").min_size(vec2(0.0, t))).on_hover_text("F11").clicked() {
                        self.toggle_fullscreen();
                    }
                });
        }
        let props_hidden = !self.show_props;
        if props_hidden {
            let pos = if self.form == crate::layout::FormFactor::Phone { self.canvas.right_top() + vec2(-8.0, 8.0 + t + 16.0) } else { self.canvas.right_top() + vec2(-8.0, 8.0) };
            egui::Area::new(egui::Id::new("restore_props"))
                .fixed_pos(pos)
                .pivot(Align2::RIGHT_TOP)
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    if ui.add(Button::new("Propriétés").min_size(vec2(0.0, t))).on_hover_text("Afficher le panneau des propriétés (F4)").clicked() {
                        self.show_props = true;
                        self.save_settings();
                    }
                });
        }
    }

    /// Format de la fenêtre et passage automatique en mode tactile au premier toucher.
    fn update_form_factor(&mut self, ctx: &Context) {
        let form = crate::layout::FormFactor::of(ctx);
        if form != self.form {
            // en quittant l'ordinateur, la bibliothèque flottante démarre fermée
            if self.form.docked_panels() && !form.docked_panels() {
                self.show_library = false;
            }
            self.form = form;
        }
        if !self.touch_mode && !self.touch_auto_done && ctx.input(|i| i.any_touches()) {
            self.touch_auto_done = true;
            self.touch_mode = true;
            self.apply_theme();
            self.save_settings();
            self.toast("Mode tactile activé : commandes agrandies (Affichage → Mode tactile pour le désactiver)");
        }
    }

    fn tool_style_ui(&mut self, ui: &mut Ui) {
        if matches!(self.tool, Tool::Select | Tool::Hand) {
            ui.heading("Propriétés");
            ui.label(RichText::new("Choisissez un outil ou sélectionnez un élément.").weak());
            return;
        }
        if self.tool == Tool::Laser {
            ui.heading("Pointeur laser");
            ui.label(RichText::new("Maintenez le clic pour tracer : la traînée s'efface toute seule. Rien n'est ajouté à l'ardoise.").weak());
            ui.add_space(6.0);
            ui.label("Couleur");
            ui.horizontal_wrapped(|ui| {
                for c in crate::laser::LASER_COLORS {
                    let (r, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                    if self.laser_color == c {
                        ui.painter().circle_stroke(r.center(), 12.0, Stroke::new(2.0, ui.visuals().selection.stroke.color));
                    }
                    crate::laser::dot(ui.painter(), r.center(), c, 0.75);
                    if resp.clicked() {
                        self.laser_color = c;
                    }
                }
            });
            ui.add_space(6.0);
            ui.label(RichText::new("Astuce : Échap revient à la sélection. Pour filmer votre explication : bouton ⏺ « Filmer l'ardoise » ou F9.").weak().small());
            return;
        }
        let name = match self.tool {
            Tool::Text => "Texte",
            Tool::Note => "Note",
            Tool::Shape(k) => k.label(),
            Tool::Arrow => "Flèche",
            Tool::Connector => "Connecteur",
            Tool::Line => "Ligne",
            Tool::Pen => "Crayon",
            Tool::Marker => "Surligneur",
            Tool::Eraser => "Gomme",
            Tool::Measure => "Cote",
            Tool::Trim => "Ajuster / couper",
            _ => "",
        };
        ui.heading(name);
        ui.label(RichText::new("Style des prochains éléments").weak());
        ui.add_space(6.0);
        match self.tool {
            Tool::Note => {
                ui.label("Forme de la note");
                ui.horizontal_wrapped(|ui| {
                    for ns in NoteShape::ALL {
                        let t = crate::layout::target(ui.ctx(), 30.0);
                        let resp = ui.add_sized([t + 8.0, t], Button::selectable(self.style.note_shape == ns, "")).on_hover_text(ns.label());
                        paint_note_shape_icon(ui.painter(), resp.rect.shrink(6.0), ns, ui.visuals().text_color());
                        if resp.clicked() {
                            self.style.note_shape = ns;
                        }
                    }
                });
                ui.label("Couleur de la note");
                if let Some(c) = self.color_row(ui, self.style.note_color, &NOTE_COLORS, false, "tn") {
                    self.style.note_color = c;
                }
            }
            Tool::Trim => {
                ui.label(RichText::new("Cliquez la partie d'une ligne à enlever : elle est coupée aux intersections avec les autres lignes et cercles (aussi ceux d'un DWG). Sans intersection, la ligne entière est supprimée. Ctrl+Z pour revenir.").weak().small());
                ui.label(RichText::new("Pour couper les lignes d'un DWG lui-même, décomposez-le d'abord (Propriétés, « Modifier le dessin »).").weak().small());
            }
            Tool::Measure => {
                ui.label(RichText::new("Glissez d'un point à l'autre. Les extrémités s'accrochent aux extrémités, milieux et centres du dessin (carré vert). Maj = horizontal / vertical / 45°, Ctrl = sans accroche.").weak().small());
                ui.label(RichText::new("La longueur est donnée à l'échelle du dessin DWG / DXF placé dessous.").weak().small());
            }
            Tool::Eraser => {
                ui.label("Taille de la gomme");
                ui.add(egui::Slider::new(&mut self.style.eraser, 4.0..=80.0).suffix(" px"));
                ui.label(RichText::new("Efface seulement la partie touchée des traits du crayon et du surligneur.").small().weak());
            }
            Tool::Marker => {
                ui.label("Couleur");
                let colors: Vec<Color32> = [Color32::from_rgb(255, 214, 0), Color32::from_rgb(118, 255, 3), Color32::from_rgb(0, 229, 255), Color32::from_rgb(255, 64, 129), Color32::from_rgb(255, 145, 0)]
                    .iter()
                    .map(|c| Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 110))
                    .collect();
                if let Some(c) = self.color_row(ui, self.style.marker_color, &colors, false, "tm") {
                    self.style.marker_color = c;
                }
            }
            _ => {
                ui.label("Couleur");
                if let Some(c) = self.color_row(ui, self.style.color, &PALETTE, false, "tc") {
                    self.style.color = c;
                }
                if matches!(self.tool, Tool::Shape(_)) {
                    ui.label("Remplissage");
                    let fills = fill_palette();
                    if let Some(c) = self.color_row(ui, self.style.fill, &fills, true, "tf") {
                        self.style.fill = c;
                    }
                }
                if self.tool == Tool::Text {
                    ui.label("Taille du texte");
                    ui.add(egui::Slider::new(&mut self.style.font_size, 8.0..=96.0).suffix(" px"));
                } else {
                    ui.label("Épaisseur");
                    ui.add(egui::Slider::new(&mut self.style.width, 1.0..=16.0).suffix(" px"));
                    if !matches!(self.tool, Tool::Pen) {
                        ui.checkbox(&mut self.style.dashed, "Pointillés");
                    }
                }
                if self.tool == Tool::Arrow {
                    ui.label("Tracé");
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.style.route, Route::Straight, "Droit");
                        ui.selectable_value(&mut self.style.route, Route::Elbow, "Coudé");
                        ui.selectable_value(&mut self.style.route, Route::Curve, "Courbe");
                    });
                }
                if matches!(self.tool, Tool::Arrow | Tool::Connector | Tool::Line) {
                    ui.label(RichText::new("Partez d'un élément et relâchez sur un autre : la flèche reste accrochée quand vous les déplacez. Points verts = ancrages fixes. Ctrl = sans accroche.").weak().small());
                }
                if self.tool == Tool::Arrow || self.tool == Tool::Connector {
                    ui.label("Extrémités");
                    ui.horizontal(|ui| {
                        head_combo(ui, "s_start", &mut self.style.start);
                        ui.label("➡");
                        head_combo(ui, "s_end", &mut self.style.end);
                    });
                }
            }
        }
    }

    fn selection_ui(&mut self, ui: &mut Ui) {
        let sel = self.selection.clone();
        let first = match self.item(sel[0]) {
            Some(i) => i.clone(),
            None => return,
        };
        let same_kind = sel.iter().all(|id| self.item(*id).map(|i| std::mem::discriminant(&i.kind) == std::mem::discriminant(&first.kind)).unwrap_or(false));
        if sel.len() == 1 {
            ui.heading(first.kind_name());
        } else {
            ui.heading(format!("{} éléments", sel.len()));
        }
        ui.add_space(4.0);
        let z = self.zoom;
        self.rotation_ui(ui, &sel, &first);
        if sel.len() == 1 {
            self.size_ui(ui, &first);
        }

        if same_kind {
            match &first.kind {
                Kind::Text { size, color, bg, bold, .. } => {
                    ui.label("Couleur du texte");
                    if let Some(c) = self.color_row(ui, *color, &PALETTE, false, "c") {
                        self.style.color = c;
                        self.apply("color", |i| if let Kind::Text { color, .. } = &mut i.kind { *color = c });
                    }
                    ui.label("Surlignage / fond");
                    if let Some(c) = self.color_row(ui, *bg, &fill_palette(), true, "bg") {
                        self.apply("bg", |i| if let Kind::Text { bg, .. } = &mut i.kind { *bg = c });
                    }
                    ui.label("Taille");
                    let mut px = size * z;
                    // SliderClamping::Never : sinon, hors de la plage (fort zoom / dézoom), egui
                    // ramène la valeur dans la plage et la taille du texte changeait toute seule.
                    if ui.add(egui::Slider::new(&mut px, 6.0..=200.0).suffix(" px").logarithmic(true).clamping(egui::SliderClamping::Never)).changed() {
                        let ns = px / z;
                        self.style.font_size = px.min(96.0);
                        self.apply("size", |i| if let Kind::Text { size, .. } = &mut i.kind { *size = ns });
                    }
                    let _ = bold;
                    self.text_style_ui(ui, false);
                }
                Kind::Note { color, size, shape, .. } => {
                    ui.label("Forme");
                    let cur = *shape;
                    ui.horizontal_wrapped(|ui| {
                        for ns in NoteShape::ALL {
                            let t = crate::layout::target(ui.ctx(), 30.0);
                            let resp = ui.add_sized([t + 8.0, t], Button::selectable(cur == ns, "")).on_hover_text(ns.label());
                            paint_note_shape_icon(ui.painter(), resp.rect.shrink(6.0), ns, ui.visuals().text_color());
                            if resp.clicked() {
                                self.style.note_shape = ns;
                                self.apply("note_shape", |i| if let Kind::Note { shape, .. } = &mut i.kind { *shape = ns });
                            }
                        }
                    });
                    ui.label("Couleur");
                    if let Some(c) = self.color_row(ui, *color, &NOTE_COLORS, false, "n") {
                        self.style.note_color = c;
                        self.apply("color", |i| if let Kind::Note { color, .. } = &mut i.kind { *color = c });
                    }
                    ui.label("Taille du texte");
                    let mut px = size * z;
                    if ui.add(egui::Slider::new(&mut px, 6.0..=120.0).suffix(" px").logarithmic(true).clamping(egui::SliderClamping::Never)).changed() {
                        let ns = px / z;
                        self.apply("size", |i| if let Kind::Note { size, .. } = &mut i.kind { *size = ns });
                    }
                    self.text_style_ui(ui, true);
                }
                Kind::Shape { shape, stroke, fill, width, dashed, size, text_color, .. } => {
                    ui.label("Forme");
                    let mut k = *shape;
                    egui::ComboBox::from_id_salt("shape_kind").selected_text(k.label()).height(420.0).show_ui(ui, |ui| {
                        let mut seen = std::collections::HashSet::new();
                        for (cat, kinds) in crate::stencils::LIBRARY {
                            ui.label(RichText::new(*cat).weak().small());
                            for s in kinds.iter() {
                                if seen.insert(*s) {
                                    ui.selectable_value(&mut k, *s, s.label());
                                }
                            }
                        }
                    });
                    if k != *shape {
                        self.apply("shape", |i| if let Kind::Shape { shape, .. } = &mut i.kind { *shape = k });
                    }
                    ui.label("Contour");
                    let mut strokes = vec![Color32::TRANSPARENT];
                    strokes.clear();
                    if let Some(c) = self.color_row(ui, *stroke, &PALETTE, true, "st") {
                        self.style.color = c;
                        self.apply("stroke", |i| if let Kind::Shape { stroke, .. } = &mut i.kind { *stroke = c });
                    }
                    ui.label("Remplissage");
                    if let Some(c) = self.color_row(ui, *fill, &fill_palette(), true, "fi") {
                        self.style.fill = c;
                        self.apply("fill", |i| if let Kind::Shape { fill, .. } = &mut i.kind { *fill = c });
                    }
                    ui.label("Épaisseur du contour");
                    let mut w = width * z;
                    if ui.add(egui::Slider::new(&mut w, 0.5..=20.0).suffix(" px")).changed() {
                        let nw = w / z;
                        self.style.width = w;
                        self.apply("width", |i| if let Kind::Shape { width, .. } = &mut i.kind { *width = nw });
                    }
                    let mut d = *dashed;
                    if ui.checkbox(&mut d, "Pointillés").changed() {
                        self.apply("dash", |i| if let Kind::Shape { dashed, .. } = &mut i.kind { *dashed = d });
                    }
                    ui.separator();
                    ui.label("Texte dans la forme (double-clic pour écrire)");
                    if let Some(c) = self.color_row(ui, *text_color, &PALETTE, false, "tc") {
                        self.apply("tcolor", |i| if let Kind::Shape { text_color, .. } = &mut i.kind { *text_color = c });
                    }
                    let mut px = size * z;
                    if ui.add(egui::Slider::new(&mut px, 6.0..=120.0).suffix(" px").logarithmic(true).clamping(egui::SliderClamping::Never)).changed() {
                        let ns = px / z;
                        self.apply("size", |i| if let Kind::Shape { size, .. } = &mut i.kind { *size = ns });
                    }
                }
                Kind::Arrow { dim: Some(_), color, .. } => {
                    self.dim_props_ui(ui, &first);
                    ui.label("Couleur");
                    if let Some(c) = self.color_row(ui, *color, &PALETTE, false, "dc") {
                        self.apply("color", |i| if let Kind::Arrow { color, .. } = &mut i.kind { *color = c });
                    }
                }
                Kind::Cad { .. } => {
                    if sel.len() == 1 {
                        self.cad_props_ui(ui, &first);
                    }
                }
                Kind::Arrow { color, width, start, end, dashed, route, la, lb, .. } => {
                    ui.label("Tracé");
                    let mut rt = *route;
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut rt, Route::Straight, "Droit");
                        ui.selectable_value(&mut rt, Route::Elbow, "Coudé");
                        ui.selectable_value(&mut rt, Route::Curve, "Courbe");
                    });
                    if rt != *route {
                        self.style.route = rt;
                        self.apply("route", |i| if let Kind::Arrow { route, .. } = &mut i.kind { *route = rt });
                    }
                    if sel.len() == 1 && (la.is_some() || lb.is_some()) {
                        let n = la.is_some() as u8 + lb.is_some() as u8;
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("🔗 Accrochée ({n} extrémité{})", if n > 1 { "s" } else { "" })).color(Color32::from_rgb(67, 160, 71)));
                            if ui.small_button("Détacher").clicked() {
                                self.actions.push(Action::Detach(first.id));
                            }
                        });
                    }
                    ui.label("Couleur");
                    if let Some(c) = self.color_row(ui, *color, &PALETTE, false, "ac") {
                        self.style.color = c;
                        self.apply("color", |i| if let Kind::Arrow { color, .. } = &mut i.kind { *color = c });
                    }
                    ui.label("Épaisseur");
                    let mut w = width * z;
                    if ui.add(egui::Slider::new(&mut w, 0.5..=24.0).suffix(" px")).changed() {
                        let nw = w / z;
                        self.style.width = w;
                        self.apply("width", |i| if let Kind::Arrow { width, .. } = &mut i.kind { *width = nw });
                    }
                    ui.label("Extrémités");
                    let (mut s, mut e) = (*start, *end);
                    ui.horizontal(|ui| {
                        head_combo(ui, "h_start", &mut s);
                        ui.label("➡");
                        head_combo(ui, "h_end", &mut e);
                    });
                    if s != *start || e != *end {
                        self.style.start = s;
                        self.style.end = e;
                        self.apply("heads", |i| if let Kind::Arrow { start, end, .. } = &mut i.kind { *start = s; *end = e });
                    }
                    let mut d = *dashed;
                    if ui.checkbox(&mut d, "Pointillés").changed() {
                        self.apply("dash", |i| if let Kind::Arrow { dashed, .. } = &mut i.kind { *dashed = d });
                    }
                    if ui.button("↔ Inverser le sens").clicked() {
                        self.apply("flip", |i| if let Kind::Arrow { a, b, .. } = &mut i.kind { std::mem::swap(a, b) });
                    }
                }
                Kind::Pen { color, width, .. } => {
                    ui.label("Couleur");
                    if let Some(c) = self.color_row(ui, *color, &PALETTE, false, "pc") {
                        let keep_alpha = color.a();
                        let c2 = if keep_alpha < 255 { Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), keep_alpha) } else { c };
                        self.apply("color", |i| if let Kind::Pen { color, .. } = &mut i.kind { *color = c2 });
                    }
                    ui.label("Épaisseur");
                    let mut w = width * z;
                    if ui.add(egui::Slider::new(&mut w, 0.5..=40.0).suffix(" px")).changed() {
                        let nw = w / z;
                        self.apply("width", |i| if let Kind::Pen { width, .. } = &mut i.kind { *width = nw });
                    }
                }
                Kind::Icon { color, .. } => {
                    ui.label("Couleur");
                    if let Some(c) = self.color_row(ui, *color, &PALETTE, false, "ic") {
                        self.apply("color", |i| if let Kind::Icon { color, .. } = &mut i.kind { *color = c });
                    }
                    ui.label("Taille");
                    let mut s = first.rect.height() * z;
                    if ui.add(egui::Slider::new(&mut s, 10.0..=400.0).suffix(" px").logarithmic(true).clamping(egui::SliderClamping::Never)).changed() {
                        let ns = s / z;
                        self.apply("isize", |i| {
                            let c = i.rect.center();
                            i.rect = egui::Rect::from_center_size(c, vec2(ns, ns));
                        });
                    }
                    if sel.len() == 1 {
                        ui.label("Changer de pictogramme");
                        ui.horizontal_wrapped(|ui| {
                            for (g, tip) in ICONS.iter().take(30) {
                                let t = crate::layout::target(ui.ctx(), 26.0);
                                if ui.add_sized([t, t], Button::new(RichText::new(*g).size(15.0))).on_hover_text(*tip).clicked() {
                                    let gs = g.to_string();
                                    self.apply("glyph", |i| if let Kind::Icon { glyph, .. } = &mut i.kind { *glyph = gs.clone() });
                                }
                            }
                        });
                    }
                }
                Kind::Image { opacity, border, .. } => {
                    ui.label("Opacité");
                    let mut pct = (*opacity * 100.0).round();
                    if ui.add(egui::Slider::new(&mut pct, 10.0..=100.0).suffix(" %").fixed_decimals(0)).changed() {
                        let o = pct / 100.0;
                        self.apply("opacity", |i| if let Kind::Image { opacity, .. } = &mut i.kind { *opacity = o });
                    }
                    let mut b = *border;
                    if ui.checkbox(&mut b, "Bordure").changed() {
                        self.apply("border", |i| if let Kind::Image { border, .. } = &mut i.kind { *border = b });
                    }
                    if sel.len() == 1 {
                        let id = first.id;
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            let crop_txt = if self.crop_mode { "✔ Terminer le rognage" } else { "✂ Rogner" };
                            if ui.add(Button::selectable(self.crop_mode, crop_txt)).on_hover_text("Les poignées rognent l'image au lieu de la redimensionner").clicked() {
                                self.crop_mode = !self.crop_mode;
                                self.crop_for = id;
                            }
                            if ui.button("Annuler le rognage").clicked() {
                                self.actions.push(Action::ResetCrop(id));
                            }
                            if ui.button("↻ Pivoter").clicked() {
                                self.actions.push(Action::RotateImage(id));
                            }
                            if ui.button("1:1 Taille réelle").clicked() {
                                self.actions.push(Action::ImageRealSize(id));
                            }
                            if ui.button("📋 Copier").clicked() {
                                self.actions.push(Action::CopyImage(id));
                            }
                            if ui.button("🔤 Extraire le texte").on_hover_text("Reconnaissance de texte (OCR) : le texte est inséré à côté de l'image et copié").clicked() {
                                self.actions.push(Action::OcrImage(id));
                            }
                            if ui.button("💾 Enregistrer…").clicked() {
                                self.actions.push(Action::SaveImageAs(id));
                            }
                        });
                        ui.label(RichText::new("Astuce : Maj + poignée pour déformer librement").weak().small());
                    }
                }
                Kind::File { path, page, pages, .. } => {
                    if sel.len() == 1 {
                        let id = first.id;
                        ui.label(RichText::new(platform::file_name(path)).strong());
                        ui.label(RichText::new(path).weak().small());
                        if self.missing.contains(&id) {
                            ui.colored_label(Color32::from_rgb(229, 57, 53), "Fichier introuvable à cet emplacement");
                        }
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("📂 Ouvrir").clicked() {
                                self.actions.push(Action::OpenItem(id));
                            }
                            if ui.button("🔍 Dans l'explorateur").clicked() {
                                self.actions.push(Action::RevealItem(id));
                            }
                            if ui.button("🔄 Actualiser").on_hover_text("Recharger l'aperçu").clicked() {
                                self.actions.push(Action::RefreshPreview(id));
                            }
                            let ext = platform::ext_of(std::path::Path::new(path));
                            if matches!(ext.as_str(), "xlsx" | "xlsm" | "xls" | "xlsb" | "ods" | "csv" | "tsv") && ui.button("📊 Convertir en tableau").on_hover_text("Importe la première feuille comme tableau modifiable").clicked() {
                                self.actions.push(Action::TableFromFile(id));
                            }
                        });
                        if *pages > 1 {
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if ui.add_enabled(*page > 0, Button::new("◀")).clicked() {
                                    self.actions.push(Action::Page(id, -1));
                                }
                                ui.label(format!("Page {} / {}", page + 1, pages));
                                if ui.add_enabled(page + 1 < *pages, Button::new("▶")).clicked() {
                                    self.actions.push(Action::Page(id, 1));
                                }
                            });
                            let mut p = *page + 1;
                            if ui.add(egui::Slider::new(&mut p, 1..=*pages).text("page")).changed() {
                                let delta = p as i32 - (*page as i32 + 1);
                                self.actions.push(Action::Page(id, delta));
                            }
                        }
                        ui.label(RichText::new("Double-clic : ouvrir avec l'application par défaut").weak().small());
                    }
                }
                Kind::Table { cells, size, header, stripes, accent, .. } => {
                    use crate::table::TableOp;
                    let id = first.id;
                    ui.label(RichText::new(format!("{} lignes × {} colonnes", cells.len(), cells.first().map(|r| r.len()).unwrap_or(0))).weak());
                    ui.label("Taille du texte");
                    let mut px = size * z;
                    if ui.add(egui::Slider::new(&mut px, 6.0..=60.0).suffix(" px").clamping(egui::SliderClamping::Never)).changed() {
                        let ns = px / z;
                        self.apply("tsize", |i| {
                            if let Kind::Table { size, row_h, col_w, .. } = &mut i.kind {
                                let k = ns / *size;
                                *size = ns;
                                for c in col_w.iter_mut() {
                                    *c *= k;
                                }
                                for r in row_h.iter_mut() {
                                    *r *= k;
                                }
                            }
                        });
                    }
                    let (mut h, mut st) = (*header, *stripes);
                    if ui.checkbox(&mut h, "Ligne d'en-tête").changed() {
                        self.apply("theader", |i| if let Kind::Table { header, .. } = &mut i.kind { *header = h });
                    }
                    if ui.checkbox(&mut st, "Lignes alternées").changed() {
                        self.apply("tstripes", |i| if let Kind::Table { stripes, .. } = &mut i.kind { *stripes = st });
                    }
                    ui.label("Couleur de l'en-tête");
                    let accents = [crate::table::DEFAULT_ACCENT, Color32::from_rgb(33, 115, 70), Color32::from_rgb(210, 71, 38), Color32::from_rgb(126, 87, 194), Color32::from_rgb(0, 137, 123), Color32::from_rgb(84, 110, 122), Color32::from_rgb(229, 57, 53), Color32::from_rgb(40, 40, 40)];
                    if let Some(c) = self.color_row(ui, *accent, &accents, false, "tacc") {
                        self.apply("taccent", |i| if let Kind::Table { accent, .. } = &mut i.kind { *accent = c });
                    }
                    if sel.len() == 1 {
                        ui.add_space(4.0);
                        let cur = self.table_cursor.filter(|(t, _, _)| *t == id);
                        ui.label(RichText::new(match cur {
                            Some((_, r, c)) => format!("Cellule {}{}", col_letter(c), r + 1),
                            None => "Cliquez une cellule pour la sélectionner".into(),
                        }).strong());
                        for (title, ops) in [
                            ("Ligne", [("+ Dessus", TableOp::RowAbove), ("+ Dessous", TableOp::RowBelow), ("Supprimer", TableOp::DelRow)]),
                            ("Colonne", [("+ Gauche", TableOp::ColLeft), ("+ Droite", TableOp::ColRight), ("Supprimer", TableOp::DelCol)]),
                        ] {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                ui.label(RichText::new(title).small());
                                for (label, op) in ops {
                                    if ui.small_button(label).clicked() {
                                        self.actions.push(Action::Table(id, op));
                                    }
                                }
                            });
                        }
                        if ui.button("📋 Copier pour Excel").clicked() {
                            self.actions.push(Action::CopyTableTsv(id));
                        }
                        ui.label(
                            RichText::new("Double-clic ou saisie directe : modifier\nTab / Entrée : cellule suivante\nGlisser un bord de colonne : largeur\nCtrl+V : coller des cellules Excel ici")
                                .weak()
                                .small(),
                        );
                    }
                }
                Kind::Link { url, title } => {
                    if sel.len() == 1 {
                        let id = first.id;
                        ui.label("Titre");
                        let mut t = title.clone();
                        if ui.text_edit_singleline(&mut t).changed() {
                            self.apply("ltitle", |i| if let Kind::Link { title, .. } = &mut i.kind { *title = t.clone() });
                        }
                        ui.label("Adresse");
                        let mut u = url.clone();
                        if ui.text_edit_singleline(&mut u).changed() {
                            self.apply("lurl", |i| if let Kind::Link { url, .. } = &mut i.kind { *url = u.clone() });
                        }
                        if ui.button("🌐 Ouvrir le lien").clicked() {
                            self.actions.push(Action::OpenItem(id));
                        }
                    }
                }
            }
        } else {
            ui.label(RichText::new("Sélection de types différents").weak());
        }

        ui.add_space(8.0);
        ui.separator();
        ui.label(RichText::new("Disposition").strong());
        ui.horizontal_wrapped(|ui| {
            if ui.button("⬆ Premier plan").clicked() {
                self.actions.push(Action::BringFront);
            }
            if ui.button("⬇ Arrière-plan").clicked() {
                self.actions.push(Action::SendBack);
            }
            let locked = self.items.iter().filter(|i| sel.contains(&i.id)).all(|i| i.locked);
            if ui.button(if locked { "🔓 Déverrouiller" } else { "🔒 Verrouiller" }).clicked() {
                self.actions.push(Action::ToggleLock);
            }
            if ui.button("⊞ Dupliquer").clicked() {
                self.actions.push(Action::Duplicate);
            }
            if sel.len() > 1 && ui.button("▣ Grouper").on_hover_text("Ctrl+G").clicked() {
                self.actions.push(Action::Group);
            }
            if self.items.iter().any(|i| sel.contains(&i.id) && i.group.is_some()) && ui.button("▢ Dissocier").on_hover_text("Ctrl+Maj+G").clicked() {
                self.actions.push(Action::Ungroup);
            }
            if ui.button(RichText::new("🗑 Supprimer").color(Color32::from_rgb(229, 57, 53))).clicked() {
                self.actions.push(Action::Delete);
            }
        });
        if sel.len() > 1 {
            ui.add_space(4.0);
            ui.label(RichText::new("Aligner").strong());
            ui.horizontal_wrapped(|ui| {
                for (label, tip, mode) in [("⬅ Gauche", "Aligner à gauche", 0), ("↔ Centre", "Centrer horizontalement", 1), ("➡ Droite", "Aligner à droite", 2), ("⬆ Haut", "Aligner en haut", 3), ("↕ Milieu", "Centrer verticalement", 4), ("⬇ Bas", "Aligner en bas", 5)] {
                    if ui.button(label).on_hover_text(tip).clicked() {
                        self.align(mode);
                    }
                }
                if ui.button("↔ Répartir").on_hover_text("Espacer régulièrement à l'horizontale").clicked() {
                    self.distribute();
                }
            });
        }
    }

    fn align(&mut self, mode: u8) {
        let sel = self.selection.clone();
        let rects: Vec<egui::Rect> = self.items.iter().filter(|i| sel.contains(&i.id)).map(|i| i.rect).collect();
        if rects.len() < 2 {
            return;
        }
        let b = rects.iter().skip(1).fold(rects[0], |a, r| a.union(*r));
        self.apply("align", |i| {
            let r = i.rect;
            let d = match mode {
                0 => vec2(b.left() - r.left(), 0.0),
                1 => vec2(b.center().x - r.center().x, 0.0),
                2 => vec2(b.right() - r.right(), 0.0),
                3 => vec2(0.0, b.top() - r.top()),
                4 => vec2(0.0, b.center().y - r.center().y),
                _ => vec2(0.0, b.bottom() - r.bottom()),
            };
            if !i.locked {
                i.translate(d);
            }
        });
    }

    fn distribute(&mut self) {
        let sel = self.selection.clone();
        let mut v: Vec<(u64, egui::Rect)> = self.items.iter().filter(|i| sel.contains(&i.id) && !i.locked).map(|i| (i.id, i.rect)).collect();
        if v.len() < 3 {
            return;
        }
        v.sort_by(|a, b| a.1.left().partial_cmp(&b.1.left()).unwrap());
        let total_w: f32 = v.iter().map(|(_, r)| r.width()).sum();
        let span = v.last().unwrap().1.right() - v[0].1.left();
        let gap = (span - total_w) / (v.len() - 1) as f32;
        let mut x = v[0].1.left();
        let mut targets = Vec::new();
        for (id, r) in &v {
            targets.push((*id, x - r.left()));
            x += r.width() + gap;
        }
        self.checkpoint();
        for (id, dx) in targets {
            if let Some(it) = self.item_mut(id) {
                it.translate(vec2(dx, 0.0));
            }
        }
    }

    // ------------------------------------------------------------ superpositions

    fn zoom_widget(&mut self, ctx: &Context) {
        // téléphone : en haut à droite, pour ne pas passer sous le volet des propriétés
        let phone = self.form == crate::layout::FormFactor::Phone;
        let (pos, pivot) = if phone { (self.canvas.right_top() + vec2(-8.0, 8.0), Align2::RIGHT_TOP) } else { (self.canvas.left_bottom() + vec2(12.0, -12.0), Align2::LEFT_BOTTOM) };
        let t = crate::layout::target(ctx, 0.0);
        egui::Area::new(egui::Id::new("zoom_area")).fixed_pos(pos).pivot(pivot).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).corner_radius(CornerRadius::same(8)).inner_margin(4.0).show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.add(Button::new("−").min_size(vec2(t, t))).on_hover_text("Zoom arrière").clicked() {
                        self.actions.push(Action::ZoomOut);
                    }
                    if ui.add(Button::new(format!("{:.0} %", self.zoom * 100.0)).min_size(vec2(58.0, t))).on_hover_text("Revenir à 100 %").clicked() {
                        self.actions.push(Action::Zoom100);
                    }
                    if ui.add(Button::new("+").min_size(vec2(t, t))).on_hover_text("Zoom avant").clicked() {
                        self.actions.push(Action::ZoomIn);
                    }
                    if ui.add(Button::new("⛶").min_size(vec2(t, t))).on_hover_text("Tout afficher (Ctrl+1)").clicked() {
                        self.actions.push(Action::ZoomFit);
                    }
                });
            });
        });
    }

    fn minimap(&mut self, ctx: &Context) {
        // Pas de mini-carte quand l'ardoise est étroite (téléphone, fenêtre réduite) :
        // elle masquerait le zoom et le contenu.
        if self.items.is_empty() || self.form == crate::layout::FormFactor::Phone || self.canvas.width() < 640.0 || self.canvas.height() < 420.0 {
            return;
        }
        // tablette : les propriétés flottantes occupent déjà le bord droit
        if !self.form.docked_panels() && self.rec_layout.is_none() && self.panels_visible().2 && !self.props_collapsed {
            return;
        }
        // mini-carte proportionnée à l'ardoise (au plus 210 × 140)
        let k = (self.canvas.width() / 1000.0).clamp(0.7, 1.0);
        let size = vec2(210.0, 140.0) * k;
        let pos = self.canvas.right_bottom() + vec2(-12.0, -12.0);
        let view = self.view_world();
        let bounds = match self.minimap_frozen {
            Some(b) => b,
            None => {
                let b = self.content_bounds().unwrap_or(view).union(view);
                b.expand(b.width().max(b.height()) * 0.05)
            }
        };
        egui::Area::new(egui::Id::new("minimap")).fixed_pos(pos).pivot(Align2::RIGHT_BOTTOM).order(egui::Order::Foreground).show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
            let p = ui.painter();
            let bg = if self.dark { Color32::from_rgba_unmultiplied(40, 41, 46, 235) } else { Color32::from_rgba_unmultiplied(255, 255, 255, 235) };
            p.rect_filled(rect, 8.0, bg);
            p.rect_stroke(rect, 8.0, Stroke::new(1.0, Color32::from_gray(if self.dark { 80 } else { 200 })), StrokeKind::Inside);
            let inner = rect.shrink(8.0);
            let s = (inner.width() / bounds.width()).min(inner.height() / bounds.height());
            let off = inner.center() - bounds.center().to_vec2() * s;
            let map = |q: egui::Pos2| pos2(off.x + q.x * s, off.y + q.y * s);
            let clip = p.with_clip_rect(inner);
            for it in self.items.iter().filter(|i| !i.hidden) {
                let r = egui::Rect::from_min_max(map(it.rect.min), map(it.rect.max));
                let r = if r.width() < 2.0 || r.height() < 2.0 { egui::Rect::from_center_size(r.center(), r.size().max(vec2(2.0, 2.0))) } else { r };
                let c = match &it.kind {
                    Kind::Note { color, .. } => *color,
                    Kind::Image { .. } => Color32::from_rgb(140, 160, 190),
                    Kind::File { .. } => Color32::from_rgb(229, 115, 115),
                    Kind::Shape { fill, stroke, .. } => {
                        if fill.a() > 0 {
                            *fill
                        } else {
                            self.ink(*stroke).gamma_multiply(0.5)
                        }
                    }
                    _ => Color32::from_gray(150),
                };
                clip.rect_filled(r, 1.0, c);
            }
            let vr = egui::Rect::from_min_max(map(view.min), map(view.max));
            clip.rect_filled(vr, 2.0, ACCENT.gamma_multiply(0.10));
            clip.rect_stroke(vr, 2.0, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
            if resp.drag_started() {
                self.minimap_frozen = Some(bounds);
            }
            if resp.dragged() || resp.clicked() {
                if let Some(pp) = resp.interact_pointer_pos() {
                    let w = pos2((pp.x - off.x) / s, (pp.y - off.y) / s);
                    self.center_on(w);
                }
            }
            if resp.drag_stopped() {
                self.minimap_frozen = None;
            }
            resp.on_hover_text("Mini-carte : cliquez ou glissez pour naviguer");
        });
    }

    fn toasts_ui(&mut self, ctx: &Context) {
        if self.toasts.is_empty() {
            return;
        }
        let pos = self.canvas.center_bottom() + vec2(0.0, -24.0);
        egui::Area::new(egui::Id::new("toasts")).fixed_pos(pos).pivot(Align2::CENTER_BOTTOM).order(egui::Order::Tooltip).interactable(false).show(ctx, |ui| {
            // largeur fixée d'après le texte : sinon la zone, ancrée au centre, se réduit
            // à un mot par ligne
            let maxw = (self.canvas.width() - 60.0).clamp(160.0, 560.0);
            for (msg, _) in &self.toasts {
                let w = ui.painter().layout_no_wrap(msg.clone(), egui::FontId::proportional(14.0), Color32::WHITE).size().x;
                ui.set_min_width(w.min(maxw));
                ui.set_max_width(maxw);
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(35, 37, 42, 235))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(14, 8))
                    .show(ui, |ui| {
                        ui.label(RichText::new(msg).color(Color32::WHITE));
                    });
                ui.add_space(4.0);
            }
        });
    }

    fn windows(&mut self, ctx: &Context) {
        self.ppt_import_ui(ctx);
        self.layer_merge_ui(ctx);
        // impression / export
        if let Some(mut d) = self.output_dialog.take() {
            let mut keep = true;
            let mut go = false;
            let title = if d.print { "🖶 Imprimer" } else { "🖼 Exporter en image PNG" };
            let has_sel = !self.selection.is_empty();
            // à l'impression, la fenêtre se met sur le côté : l'aperçu de la feuille est sur l'ardoise
            let (anchor, off) = if d.print { (Align2::RIGHT_TOP, vec2(-16.0, 16.0)) } else { (Align2::CENTER_CENTER, Vec2::ZERO) };
            egui::Window::new(title).collapsible(false).resizable(false).anchor(anchor, off).show(ctx, |ui| {
                ui.set_min_width(330.0);
                ui.label(RichText::new("Contenu").strong());
                let scaled = d.print && d.page.scaled();
                let scope0 = d.scope;
                ui.radio_value(&mut d.scope, 0, "Toute l'ardoise");
                ui.add_enabled_ui(has_sel, |ui| {
                    ui.radio_value(&mut d.scope, 1, "Les éléments sélectionnés");
                });
                ui.radio_value(&mut d.scope, 2, "Ce qui est affiché à l'écran");
                if scaled {
                    ui.label(RichText::new("À l'échelle, c'est la feuille qui décide : glissez-la sur l'ardoise, ce choix ne fait que la centrer.").weak().small());
                }
                if d.scope != scope0 && d.print {
                    if let Some(r) = self.output_region(d.scope) {
                        d.page.center = r.center();
                        d.page.refit = true;
                    }
                }
                ui.add_space(4.0);
                ui.checkbox(&mut d.white, "Fond blanc");
                ui.checkbox(&mut d.high, "Haute définition");
                if d.print {
                    self.page_setup_ui(ui, &mut d);
                    ui.add_space(4.0);
                    ui.label(RichText::new("Le format choisi ici doit être aussi celui de l'imprimante.\nAstuce : l'imprimante « Microsoft Print to PDF » crée un PDF.").weak().small());
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button(if d.print { "Choisir l'imprimante…" } else { "Enregistrer…" }).clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                        go = true;
                    }
                    if ui.button("Annuler").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                        keep = false;
                    }
                });
            });
            if go || !keep {
                // l'aperçu a déplacé la vue : on la remet comme avant
                if let Some((o, z)) = d.page.saved_view.take() {
                    self.offset = o;
                    self.zoom = z;
                }
            }
            if go {
                self.launch_output(d);
            } else if keep {
                self.output_dialog = Some(d);
            }
        }

        // lien
        if let Some((mut url, mut title)) = self.link_dialog.take() {
            let mut keep = true;
            let mut ok = false;
            egui::Window::new("🔗 Insérer un lien").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
                ui.label("Adresse (URL)");
                let r = ui.add(egui::TextEdit::singleline(&mut url).hint_text("https://…").desired_width(320.0));
                if url.is_empty() && title.is_empty() {
                    r.request_focus();
                }
                ui.label("Titre (facultatif)");
                ui.add(egui::TextEdit::singleline(&mut title).desired_width(320.0));
                ui.horizontal(|ui| {
                    if ui.button("Insérer").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                        ok = true;
                    }
                    if ui.button("Annuler").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                        keep = false;
                    }
                });
            });
            if ok {
                self.insert_link(url, title, None);
            } else if keep {
                self.link_dialog = Some((url, title));
            }
        }

        // aide
        let mut open = self.show_help;
        egui::Window::new("Raccourcis et astuces").open(&mut open).collapsible(false).default_width(520.0f32.min(ctx.content_rect().width() - 24.0)).anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
            egui::ScrollArea::vertical().max_height(520.0).show(ui, |ui| {
                let sections: &[(&str, &[(&str, &str)])] = &[
                    ("Navigation", &[
                        ("Molette", "Zoomer vers le pointeur"),
                        ("Clic molette / clic droit glissé", "Se déplacer"),
                        ("Espace + glisser", "Se déplacer"),
                        ("Ctrl+1  /  Ctrl+0", "Tout afficher / zoom 100 %"),
                        ("Mini-carte", "Cliquez ou glissez pour naviguer"),
                        ("F11", "Plein écran (sur l'écran de la fenêtre)"),
                        ("F3  /  F4", "Afficher / masquer la barre d'outils / les propriétés"),
                        ("Deux doigts", "Pincer pour zoomer, glisser pour se déplacer ; appui long = menu"),
                    ]),
                    ("Ajouter", &[
                        ("Ctrl+V", "Coller image, texte, lien, fichiers copiés depuis l'explorateur"),
                        ("Glisser-déposer", "Images, PDF (avec aperçu des pages), tout fichier ou dossier"),
                        ("Double-clic dans le vide", "Écrire un texte"),
                        ("T, N, R, O, D, A, L, P, M", "Texte, note, rectangle, ellipse, losange, flèche, ligne, crayon, surligneur"),
                        ("I  /  Ctrl+K", "Pictogrammes / lien web"),
                        ("K", "Pointeur laser (réunions)"),
                        ("Ctrl+B / I / U", "Texte ou note : gras / italique / souligné (Ctrl+Maj+X : barré)"),
                        ("F9", "Filmer l'ardoise en vidéo (MP4 + micro) ; F9 à nouveau pour arrêter"),
                        ("F8 → Vidéo", "Filmer une autre zone de l'écran (Creo, PDF…)"),
                        ("F8", "Capture d'écran (tous les écrans) : zone insérée comme image, ou son texte extrait"),
                    ]),
                    ("Modifier", &[
                        ("Glisser", "Déplacer (Maj : selon un axe, Alt : dupliquer)"),
                        ("Poignées", "Redimensionner (Maj : garder / libérer les proportions)"),
                        ("Poignée ↻", "Tourner (Maj : crans de 15°) ; au doigt, deux doigts sur la sélection ; texte : Propriétés › Rotation du texte"),
                        ("Double-clic / Entrée", "Modifier le texte ; ouvrir un fichier ou un lien"),
                        ("Échap  /  Ctrl+Entrée", "Terminer la saisie"),
                        ("Flèches (Maj)", "Déplacer finement (×10)"),
                        ("Ctrl+D  /  Suppr", "Dupliquer / supprimer"),
                        ("PgPréc / PgSuiv", "Premier plan / arrière-plan"),
                        ("Ctrl+PgPréc / Ctrl+PgSuiv", "Monter / descendre d'un niveau"),
                        ("Ctrl+H  /  Ctrl+Maj+H", "Masquer la sélection / tout réafficher"),
                        ("F7", "Panneau des calques : œil, cadenas, glisser pour réordonner, double-clic pour renommer"),
                        ("Ctrl+L", "Verrouiller (l'élément ne bouge plus)"),
                        ("Ctrl+Z  /  Ctrl+Y", "Annuler / rétablir"),
                    ]),
                    ("Relier, grouper, tableaux", &[
                        ("A / C", "Flèche / connecteur coudé : de l'élément A vers l'élément B, ils restent accrochés"),
                        ("Points verts", "Ancrage fixe (haut, bas, gauche, droite) ; ailleurs = bord le plus proche"),
                        ("Ctrl pendant le glisser", "Sans accroche ni repère d'alignement"),
                        ("Ctrl+G / Ctrl+Maj+G", "Grouper / dissocier (clic dans un groupe = un seul élément)"),
                        ("Ctrl+V de cellules Excel", "Crée un tableau modifiable (ou remplit à partir de la cellule choisie)"),
                        ("Tableau", "Double-clic ou saisie directe, Tab/Entrée, flèches, Suppr vide la cellule"),
                    ]),
                    ("Fichiers", &[
                        ("Ctrl+S  /  Ctrl+O", "Enregistrer / ouvrir une ardoise (.ardoise)"),
                        ("Ctrl+P  /  Ctrl+E", "Imprimer / exporter en PNG haute définition"),
                        ("Ctrl+T / Ctrl+N", "Nouvel onglet"),
                        ("Ctrl+W", "Fermer l'onglet"),
                        ("Ctrl+Tab / Ctrl+Maj+Tab", "Onglet suivant / précédent"),
                        ("Automatique", "Les onglets ouverts sont conservés : « Reprendre la session » sur l'écran d'accueil"),
                    ]),
                ];
                for (title, rows) in sections {
                    ui.add_space(6.0);
                    ui.label(RichText::new(*title).strong().size(15.0));
                    egui::Grid::new(*title).num_columns(2).spacing(vec2(18.0, 4.0)).striped(true).show(ui, |ui| {
                        for (k, v) in rows.iter() {
                            ui.label(RichText::new(*k).monospace());
                            ui.label(*v);
                            ui.end_row();
                        }
                    });
                }
            });
        });
        self.show_help = open;
    }

    // ------------------------------------------------------------ clavier & dépôt

    fn keyboard(&mut self, ctx: &Context) {
        if ctx.input(|i| i.key_pressed(Key::F1)) {
            self.show_help = !self.show_help;
        }
        // affichage : plein écran, barre d'outils, propriétés
        let (f11, f3, f4) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::F11),
                i.consume_key(Modifiers::NONE, Key::F3),
                i.consume_key(Modifiers::NONE, Key::F4),
            )
        });
        if f11 {
            self.toggle_fullscreen();
        }
        if f3 {
            self.show_toolbar = !self.show_toolbar;
            self.save_settings();
        }
        if f4 {
            self.show_props = !self.show_props;
            self.save_settings();
        }
        // onglets et calques : actifs même pendant la saisie d'un texte
        let mut tab_acts = Vec::new();
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Tab) {
                tab_acts.push(Action::PrevTab);
            }
            if i.consume_key(Modifiers::COMMAND, Key::Tab) {
                tab_acts.push(Action::NextTab);
            }
            if i.consume_key(Modifiers::COMMAND, Key::T) {
                tab_acts.push(Action::NewTab);
            }
            // gras / italique / souligné (aussi pendant la saisie : tout le texte)
            for (k, n) in [(Key::B, 0u8), (Key::I, 1), (Key::U, 2)] {
                if i.consume_key(Modifiers::COMMAND, k) {
                    tab_acts.push(Action::ToggleTextFx(n));
                }
            }
            if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::X) {
                tab_acts.push(Action::ToggleTextFx(3));
            }
            if i.consume_key(Modifiers::COMMAND, Key::W) || i.consume_key(Modifiers::COMMAND, Key::F4) {
                tab_acts.push(Action::CloseTab(self.active));
            }
            if i.consume_key(Modifiers::NONE, Key::F7) {
                tab_acts.push(Action::ToggleLayers);
            }
            if i.consume_key(Modifiers::NONE, Key::F8) {
                tab_acts.push(Action::ScreenCapture);
            }
            if i.consume_key(Modifiers::NONE, Key::F9) {
                tab_acts.push(Action::RecordBoard);
            }
        });
        self.actions.extend(tab_acts);
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let mut acts = Vec::new();
        // tableau : cellule courante façon tableur
        if let Some((tid, r, c)) = self.table_cursor.filter(|(t, _, _)| self.selection == [*t]) {
            let dims = match self.item(tid).map(|i| &i.kind) {
                Some(Kind::Table { cells, .. }) => Some((cells.len(), cells.first().map(|x| x.len()).unwrap_or(0))),
                _ => None,
            };
            if let Some((nr, nc)) = dims {
                let (mut l, mut rgt, mut u, mut d, mut del, mut edit, mut esc) = (false, false, false, false, false, false, false);
                let mut typed: Option<String> = None;
                ctx.input_mut(|i| {
                    l = i.consume_key(Modifiers::NONE, Key::ArrowLeft) || i.consume_key(Modifiers::SHIFT, Key::Tab);
                    rgt = i.consume_key(Modifiers::NONE, Key::ArrowRight) || i.consume_key(Modifiers::NONE, Key::Tab);
                    u = i.consume_key(Modifiers::NONE, Key::ArrowUp);
                    d = i.consume_key(Modifiers::NONE, Key::ArrowDown);
                    del = i.consume_key(Modifiers::NONE, Key::Delete) || i.consume_key(Modifiers::NONE, Key::Backspace);
                    edit = i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::F2);
                    esc = i.consume_key(Modifiers::NONE, Key::Escape);
                    if !i.modifiers.command {
                        for e in &i.events {
                            if let Event::Text(t) = e {
                                typed = Some(t.clone());
                            }
                        }
                    }
                });
                let (mut r2, mut c2) = (r, c);
                if l && c2 > 0 {
                    c2 -= 1;
                }
                if rgt && c2 + 1 < nc {
                    c2 += 1;
                }
                if u && r2 > 0 {
                    r2 -= 1;
                }
                if d && r2 + 1 < nr {
                    r2 += 1;
                }
                self.table_cursor = Some((tid, r2, c2));
                if del {
                    self.actions.push(Action::Table(tid, crate::table::TableOp::Clear));
                }
                if esc {
                    self.table_cursor = None;
                }
                if let Some(t) = typed {
                    // saisie directe : remplace le contenu de la cellule
                    self.checkpoint_tag("cell");
                    if let Some(it) = self.item_mut(tid) {
                        if let Kind::Table { cells, .. } = &mut it.kind {
                            cells[r2][c2] = t;
                        }
                    }
                    self.start_cell_edit(tid, r2, c2);
                    return;
                }
                if edit {
                    self.start_cell_edit(tid, r2, c2);
                    return;
                }
            }
        }
        ctx.input_mut(|i| {
            let pairs: [(Modifiers, Key, Action); 26] = [
                (cmd_shift, Key::H, Action::ShowAll),
                (cmd, Key::H, Action::ToggleHide),
                (cmd, Key::PageUp, Action::Forward),
                (cmd, Key::PageDown, Action::Backward),
                (cmd_shift, Key::G, Action::Ungroup),
                (cmd, Key::G, Action::Group),
                (cmd, Key::P, Action::Print),
                (cmd_shift, Key::Z, Action::Redo),
                (cmd, Key::Z, Action::Undo),
                (cmd, Key::Y, Action::Redo),
                (cmd_shift, Key::S, Action::SaveAs),
                (cmd, Key::S, Action::Save),
                (cmd, Key::O, Action::Open),
                (cmd, Key::N, Action::New),
                (cmd, Key::E, Action::ExportPng),
                (cmd, Key::D, Action::Duplicate),
                (cmd, Key::A, Action::SelectAll),
                (cmd, Key::L, Action::ToggleLock),
                (cmd, Key::K, Action::InsertLink),
                (cmd, Key::Num0, Action::Zoom100),
                (cmd, Key::Num1, Action::ZoomFit),
                (Modifiers::SHIFT, Key::Num1, Action::ZoomFit),
                (cmd, Key::Plus, Action::ZoomIn),
                (cmd, Key::Equals, Action::ZoomIn),
                (cmd, Key::Minus, Action::ZoomOut),
                (Modifiers::NONE, Key::PageUp, Action::BringFront),
            ];
            for (m, k, a) in pairs {
                if i.consume_key(m, k) {
                    acts.push(a);
                }
            }
            if i.consume_key(Modifiers::NONE, Key::PageDown) {
                acts.push(Action::SendBack);
            }
            if i.consume_key(Modifiers::NONE, Key::Delete) || i.consume_key(Modifiers::NONE, Key::Backspace) {
                acts.push(Action::Delete);
            }
        });
        self.actions.extend(acts);

        let tool_keys: [(Key, Tool); 17] = [
            (Key::C, Tool::Connector),
            (Key::V, Tool::Select),
            (Key::H, Tool::Hand),
            (Key::T, Tool::Text),
            (Key::N, Tool::Note),
            (Key::R, Tool::Shape(ShapeKind::Rect)),
            (Key::O, Tool::Shape(ShapeKind::Ellipse)),
            (Key::D, Tool::Shape(ShapeKind::Diamond)),
            (Key::A, Tool::Arrow),
            (Key::L, Tool::Line),
            (Key::Q, Tool::Measure),
            (Key::J, Tool::Trim),
            (Key::P, Tool::Pen),
            (Key::M, Tool::Marker),
            (Key::E, Tool::Eraser),
            (Key::K, Tool::Laser),
            (Key::S, Tool::Select),
        ];
        ctx.input_mut(|i| {
            for (k, t) in tool_keys {
                if i.consume_key(Modifiers::NONE, k) {
                    self.tool = t;
                }
            }
            if i.consume_key(Modifiers::NONE, Key::I) {
                self.show_library = !self.show_library;
            }
        });

        let (esc, enter, f2) = ctx.input(|i| (i.key_pressed(Key::Escape), i.key_pressed(Key::Enter), i.key_pressed(Key::F2)));
        if esc {
            if self.crop_mode {
                self.crop_mode = false;
            } else if self.tool != Tool::Select {
                self.tool = Tool::Select;
            } else {
                self.selection.clear();
            }
        }
        if enter || f2 {
            if self.selection.len() == 1 {
                let id = self.selection[0];
                if matches!(self.item(id).map(|i| &i.kind), Some(Kind::Table { .. })) {
                    self.start_cell_edit(id, 0, 0);
                } else {
                    self.start_edit(id);
                }
            }
        }
        // déplacement fin aux flèches
        let (l, r, u, d, shift) = ctx.input(|i| {
            (
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.modifiers.shift,
            )
        });
        if (l || r || u || d) && !self.selection.is_empty() {
            let step = if shift { 10.0 } else { 1.0 } / self.zoom;
            let dv = vec2((r as i32 - l as i32) as f32, (d as i32 - u as i32) as f32) * step;
            self.apply("nudge", |i| {
                if !i.locked {
                    i.translate(dv)
                }
            });
        }
    }

    fn dropped_files(&mut self, ctx: &Context) {
        let (files, pos) = ctx.input(|i| (i.raw.dropped_files.clone(), i.pointer.hover_pos()));
        if files.is_empty() {
            return;
        }
        let paths: Vec<std::path::PathBuf> = files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect();
        let at = pos.filter(|p| self.canvas.contains(*p)).map(|p| self.to_world(p)).unwrap_or_else(|| self.view_world().center());
        self.stop_edit();
        self.add_paths(paths, at);
    }
}

pub fn col_letter(mut c: usize) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (c % 26) as u8) as char);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    s
}

impl App {
    fn launch_output(&mut self, d: OutputDialog) {
        let Some(region) = self.output_region(d.scope) else {
            self.toast("Rien à imprimer ou exporter");
            return;
        };
        let long = if d.high { 4200 } else { 2400 };
        if d.print {
            let Some(frame) = self.print_frame(&d) else {
                self.toast("Rien à imprimer");
                return;
            };
            // à l'échelle : la feuille est rendue à 300 (ou 200) points par pouce
            let (pw, ph) = d.page.printable_mm();
            let dpi = if d.high { 300.0 } else { 200.0 };
            let px = ((pw.max(ph) / 25.4 * dpi) as u32).clamp(1200, 9000);
            let size_mm = if d.page.scaled() { Some((pw, ph)) } else { None };
            let _ = region;
            match platform::print_setup() {
                Some(t) => self.start_render(frame, px, d.white, crate::render::Purpose::Print(t, size_mm)),
                None => {
                    if !cfg!(windows) {
                        self.toast("Impression disponible sous Windows");
                    }
                }
            }
        } else {
            let name = self
                .path
                .as_ref()
                .and_then(|p| p.file_stem())
                .map(|s| format!("{}.png", s.to_string_lossy()))
                .unwrap_or_else(|| "ardoise.png".into());
            if let Some(p) = platform::save_dialog("Exporter en PNG", &name, ("Image PNG", &["png"])) {
                let p = if platform::ext_of(&p) != "png" { p.with_extension("png") } else { p };
                self.start_render(region, long, d.white, crate::render::Purpose::Png(p));
            }
        }
    }
}

fn head_combo(ui: &mut Ui, id: &str, h: &mut Head) {
    let label = |h: Head| match h {
        Head::None => "—  aucune",
        Head::Arrow => "➡  flèche",
        Head::Dot => "•  point",
    };
    egui::ComboBox::from_id_salt(id).width(86.0).selected_text(label(*h)).show_ui(ui, |ui| {
        for v in [Head::None, Head::Arrow, Head::Dot] {
            ui.selectable_value(h, v, label(v));
        }
    });
}

pub fn fill_palette() -> Vec<Color32> {
    PALETTE
        .iter()
        .skip(1)
        .map(|c| if *c == Color32::WHITE { *c } else { Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 70) })
        .chain(std::iter::once(Color32::from_gray(40)))
        .collect()
}

/// Icônes vectorielles de la barre d'outils.
fn paint_tool_icon(p: &egui::Painter, r: egui::Rect, tool: Tool, col: Color32) {
    use egui::Shape;
    let st = Stroke::new(1.8, col);
    let c = r.center();
    match tool {
        Tool::Select => {
            let o = r.left_top() + vec2(4.0, 0.0);
            let pts = vec![o, o + vec2(0.0, 18.0), o + vec2(4.5, 13.5), o + vec2(8.0, 20.0), o + vec2(10.5, 19.0), o + vec2(7.2, 12.6), o + vec2(13.0, 12.6)];
            p.add(Shape::closed_line(pts, Stroke::new(1.6, col)));
        }
        Tool::Hand => {
            p.text(c, Align2::CENTER_CENTER, "✋", FontId::proportional(19.0), col);
        }
        Tool::Text => {
            p.text(c, Align2::CENTER_CENTER, "T", FontId::proportional(22.0), col);
        }
        Tool::Note => {
            let q = egui::Rect::from_center_size(c, vec2(18.0, 18.0));
            let f = 6.0;
            p.add(Shape::closed_line(vec![q.left_top(), q.right_top(), q.right_bottom() - vec2(0.0, f), q.right_bottom() - vec2(f, 0.0), q.left_bottom()], st));
            p.line_segment([q.right_bottom() - vec2(0.0, f), q.right_bottom() - vec2(f, f)], st);
            p.line_segment([q.right_bottom() - vec2(f, 0.0), q.right_bottom() - vec2(f, f)], st);
            p.line_segment([q.left_top() + vec2(4.0, 6.0), q.right_top() + vec2(-4.0, 6.0)], Stroke::new(1.2, col));
            p.line_segment([q.left_top() + vec2(4.0, 10.0), q.right_top() + vec2(-7.0, 10.0)], Stroke::new(1.2, col));
        }
        Tool::Connector => {
            let a = r.left_bottom() + vec2(2.0, -3.0);
            let b = r.right_top() + vec2(-2.0, 3.0);
            crate::canvas::paint_path_arrow(p, &[a, pos2(c.x, a.y), pos2(c.x, b.y), b], col, 1.8, Head::None, Head::Arrow, false, 0.6);
        }
        Tool::Shape(k) => {
            let q = match k {
                ShapeKind::Rect | ShapeKind::RoundRect => egui::Rect::from_center_size(c, vec2(20.0, 15.0)),
                _ => egui::Rect::from_center_size(c, vec2(18.0, 18.0)),
            };
            match k {
                ShapeKind::Rect => {
                    p.rect_stroke(q, 0.0, st, StrokeKind::Middle);
                }
                ShapeKind::RoundRect => {
                    p.rect_stroke(q, 5.0, st, StrokeKind::Middle);
                }
                ShapeKind::Ellipse => {
                    p.circle_stroke(c, 9.0, st);
                }
                ShapeKind::Diamond => {
                    p.add(Shape::closed_line(vec![q.center_top(), q.right_center(), q.center_bottom(), q.left_center()], st));
                }
                other => {
                    crate::stencils::draw(p, other, q, st, Color32::TRANSPARENT, false);
                }
            }
        }
        Tool::Arrow => {
            let a = r.left_bottom() + vec2(3.0, -3.0);
            let b = r.right_top() + vec2(-3.0, 3.0);
            crate::canvas::paint_arrow(p, a, b, col, 1.8, Head::None, Head::Arrow, false, 0.6);
        }
        Tool::Line => {
            p.line_segment([r.left_bottom() + vec2(3.0, -3.0), r.right_top() + vec2(-3.0, 3.0)], st);
        }
        Tool::Trim => {
            // ciseaux sur une ligne
            p.line_segment([r.left_bottom() + vec2(1.0, -4.0), r.right_bottom() + vec2(-1.0, -4.0)], Stroke::new(1.2, col.gamma_multiply(0.6)));
            p.text(c - vec2(0.0, 2.0), Align2::CENTER_CENTER, "✂", FontId::proportional(17.0), col);
        }
        Tool::Measure => {
            // cote : trait à deux flèches + traits de rappel
            let (a, b) = (pos2(r.left() + 2.0, c.y + 3.0), pos2(r.right() - 2.0, c.y + 3.0));
            crate::canvas::paint_arrow(p, a, b, col, 1.5, Head::Arrow, Head::Arrow, false, 0.45);
            p.line_segment([a - vec2(0.0, 6.0), a + vec2(0.0, 5.0)], Stroke::new(1.3, col));
            p.line_segment([b - vec2(0.0, 6.0), b + vec2(0.0, 5.0)], Stroke::new(1.3, col));
            p.text(pos2(c.x, c.y - 4.0), Align2::CENTER_CENTER, "12", FontId::proportional(9.5), col);
        }
        Tool::Pen => {
            p.text(c, Align2::CENTER_CENTER, "✏", FontId::proportional(18.0), col);
        }
        Tool::Laser => {
            let red = Color32::from_rgb(255, 40, 40);
            let a = r.left_bottom() + vec2(3.0, -3.0);
            let d = c + vec2(3.0, -3.0);
            p.line_segment([a, d], Stroke::new(2.5, red.gamma_multiply(0.35)));
            crate::laser::dot(p, d, red, 0.55);
        }
        Tool::Eraser => {
            // gomme inclinée : corps + bout rose
            let d = vec2(0.7071, -0.7071);
            let n = vec2(0.7071, 0.7071);
            let quad = |from: f32, to: f32| {
                let (a, b) = (c + d * from, c + d * to);
                vec![a - n * 4.5, b - n * 4.5, b + n * 4.5, a + n * 4.5]
            };
            p.add(egui::Shape::convex_polygon(quad(-9.0, -2.0), Color32::from_rgb(240, 128, 150), Stroke::new(1.2, col)));
            p.add(egui::Shape::convex_polygon(quad(-2.0, 9.0), Color32::TRANSPARENT, Stroke::new(1.2, col)));
            p.line_segment([r.left_bottom() + vec2(2.0, -1.0), r.left_bottom() + vec2(9.0, -1.0)], Stroke::new(1.2, col));
        }
        Tool::Marker => {
            let a = r.left_bottom() + vec2(4.0, -4.0);
            let b = r.right_top() + vec2(-4.0, 4.0);
            p.line_segment([a, b], Stroke::new(7.0, Color32::from_rgba_unmultiplied(255, 214, 0, 170)));
            p.line_segment([a + vec2(2.0, 2.0), b + vec2(2.0, 2.0)], Stroke::new(1.2, col));
        }
    }
}

/// Petite icône de la forme d'une note (sélecteur du panneau Propriétés).
fn paint_note_shape_icon(p: &egui::Painter, r: egui::Rect, shape: NoteShape, col: Color32) {
    let st = Stroke::new(1.3, col);
    let sq = egui::Rect::from_center_size(r.center(), egui::Vec2::splat(r.height().min(r.width())));
    match shape {
        NoteShape::Square => {
            p.rect_stroke(sq, 1.0, st, StrokeKind::Inside);
            let c = sq.width() * 0.3;
            p.line_segment([sq.right_bottom() - vec2(c, 0.0), sq.right_bottom() - vec2(0.0, c)], st);
        }
        NoteShape::Rounded => {
            p.rect_stroke(sq, sq.width() * 0.25, st, StrokeKind::Inside);
        }
        NoteShape::Circle => {
            p.circle_stroke(sq.center(), sq.width() / 2.0 - 0.7, st);
        }
        NoteShape::Bubble => {
            let b = egui::Rect::from_min_max(sq.min, pos2(sq.max.x, sq.max.y - sq.height() * 0.25));
            p.rect_stroke(b, 2.0, st, StrokeKind::Inside);
            p.line_segment([pos2(b.left() + b.width() * 0.2, b.bottom()), pos2(b.left() + b.width() * 0.1, sq.bottom())], st);
            p.line_segment([pos2(b.left() + b.width() * 0.1, sq.bottom()), pos2(b.left() + b.width() * 0.42, b.bottom())], st);
        }
        NoteShape::Pinned => {
            p.rect_stroke(sq, 0.0, st, StrokeKind::Inside);
            p.circle_filled(pos2(sq.center().x, sq.top() + 1.5), 2.6, Color32::from_rgb(211, 47, 47));
        }
    }
}

fn items_rotated(app: &App, sel: &[u64]) -> bool {
    app.items.iter().any(|i| sel.contains(&i.id) && i.rotation != 0.0)
}
