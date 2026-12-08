//! Onglets (plusieurs ardoises ouvertes), session par onglet et écran d'accueil.

use crate::app::*;
use crate::model::*;
use crate::platform;
use egui::{vec2, Align, Button, Color32, CornerRadius, Key, Layout, RichText, Sense, Stroke, StrokeKind, Ui};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Échange les données de l'onglet actif (dans `App`) avec celles de `d`.
macro_rules! swap_fields {
    ($app:expr, $d:expr, $($f:ident),*) => {
        $( std::mem::swap(&mut $app.$f, &mut $d.$f); )*
    };
}

impl App {
    fn swap_doc(&mut self, d: &mut Doc) {
        std::mem::swap(&mut self.doc_uid, &mut d.uid);
        swap_fields!(
            self, d, items, next_id, assets, previews, pending_previews, missing, offset, zoom, need_center, selection, drag,
            editing, edit_focus, crop_mode, crop_for, hovered, undo, redo, last_tag, path, dirty, session_dirty, editing_cell,
            cell_select_all, table_cursor, insert_anchor, paste_count, guides, snap_hint, minimap_frozen, menu_world, paste_at, cad_frame
        );
    }

    /// Exécute `f` avec l'onglet `j` temporairement actif.
    pub fn with_tab<R>(&mut self, j: usize, f: impl FnOnce(&mut App) -> R) -> R {
        if j == self.active {
            return f(self);
        }
        let mut d = std::mem::take(&mut self.tabs[j]);
        self.swap_doc(&mut d);
        let r = f(self);
        self.swap_doc(&mut d);
        self.tabs[j] = d;
        r
    }

    pub fn switch_tab(&mut self, i: usize) {
        if i == self.active || i >= self.tabs.len() || self.render.is_some() {
            return;
        }
        self.stop_edit();
        self.drag = Drag::None;
        self.crop_mode = false;
        self.renaming = None;
        self.layer_drag = None;
        if self.session_dirty {
            self.save_doc_async();
        }
        let mut cur = std::mem::take(&mut self.tabs[self.active]);
        self.swap_doc(&mut cur); // cur = onglet quitté ; App = coquille vide
        self.tabs[self.active] = cur;
        let mut next = std::mem::take(&mut self.tabs[i]);
        self.swap_doc(&mut next); // App = onglet choisi ; next = coquille vide
        self.tabs[i] = next;
        self.active = i;
        self.index_dirty = true;
    }

    /// Ardoise vide, sans fichier et jamais modifiée.
    pub fn is_pristine(&self) -> bool {
        self.items.is_empty() && self.path.is_none() && self.undo.is_empty()
    }

    pub fn new_tab(&mut self) {
        let d = Doc::fresh_pub(new_doc_uid());
        self.tabs.push(d);
        let n = self.tabs.len() - 1;
        self.switch_tab(n);
        self.tool = Tool::Select;
    }

    /// Ouvre une ardoise dans un onglet (ou bascule dessus si elle est déjà ouverte).
    pub fn open_in_tab(&mut self, p: &Path) -> bool {
        if self.render.is_some() {
            return false;
        }
        let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
        for j in 0..self.tabs.len() {
            let same = if j == self.active { self.path.clone() } else { self.tabs[j].path.clone() };
            if same.map(|q| std::path::absolute(&q).unwrap_or(q) == abs).unwrap_or(false) {
                self.switch_tab(j);
                return true;
            }
        }
        let reuse = self.is_pristine();
        if !reuse {
            self.new_tab();
        }
        let ok = self.open_board(&abs);
        if !ok && !reuse {
            // échec : on referme l'onglet vide créé pour rien
            self.drop_active_tab();
        }
        self.index_dirty = true;
        ok
    }

    /// Ferme l'onglet `i` (demande d'enregistrer si besoin). Faux si annulé.
    pub fn close_tab(&mut self, i: usize) -> bool {
        if i >= self.tabs.len() || self.render.is_some() {
            return false;
        }
        self.switch_tab(i);
        self.stop_edit();
        let needs_ask = self.dirty || (self.path.is_none() && !self.items.is_empty());
        if needs_ask {
            let name = self.tab_title(self.active);
            match platform::ask_save("Fermer l'onglet", &format!("Enregistrer les modifications de « {name} » avant de fermer ?")) {
                Some(true) => {
                    if !self.save_active() {
                        return false;
                    }
                }
                Some(false) => {}
                None => return false,
            }
        }
        let _ = std::fs::remove_file(Self::tab_session_path(self.doc_uid));
        self.drop_active_tab();
        true
    }

    /// Retire l'onglet actif sans rien demander.
    fn drop_active_tab(&mut self) {
        if self.tabs.len() == 1 {
            let mut fresh = Doc::fresh_pub(new_doc_uid());
            self.swap_doc(&mut fresh);
            self.open_start(true);
            self.start_can_return = false;
        } else {
            self.tabs.remove(self.active);
            let na = self.active.min(self.tabs.len() - 1);
            let mut next = std::mem::take(&mut self.tabs[na]);
            self.swap_doc(&mut next); // `next` reçoit l'onglet fermé, abandonné ici
            self.tabs[na] = Doc::default();
            self.active = na;
        }
        self.index_dirty = true;
    }

    pub fn tab_title(&self, j: usize) -> String {
        let path = if j == self.active { self.path.as_ref() } else { self.tabs[j].path.as_ref() };
        match path {
            Some(p) => p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| platform::file_name(&p.to_string_lossy())),
            None => {
                // numérotation des ardoises sans titre
                let k = (0..=j).filter(|&x| if x == self.active { self.path.is_none() } else { self.tabs[x].path.is_none() }).count();
                if k <= 1 { "Sans titre".into() } else { format!("Sans titre {k}") }
            }
        }
    }

    fn tab_dirty(&self, j: usize) -> bool {
        if j == self.active {
            self.dirty || (self.path.is_none() && !self.items.is_empty())
        } else {
            let t = &self.tabs[j];
            t.dirty || (t.path.is_none() && !t.items.is_empty())
        }
    }

    // ------------------------------------------------------------ session (un fichier par onglet)

    fn session_dir() -> PathBuf {
        let d = platform::data_dir().join("onglets");
        let _ = std::fs::create_dir_all(&d);
        d
    }

    pub fn tab_session_path(uid: u64) -> PathBuf {
        Self::session_dir().join(format!("{uid}.ardoise"))
    }

    fn recovery_dir() -> PathBuf {
        platform::data_dir().join("recuperation")
    }

    pub(crate) fn write_session_index(&mut self) {
        self.index_dirty = false;
        let uids: Vec<u64> = (0..self.tabs.len()).map(|j| if j == self.active { self.doc_uid } else { self.tabs[j].uid }).collect();
        let v = serde_json::json!({ "tabs": uids, "active": self.active });
        let _ = std::fs::write(Self::session_dir().join("index.json"), v.to_string());
    }

    /// Onglets laissés ouverts à la dernière fermeture.
    pub(crate) fn read_prev_session(&self) -> Option<Vec<PrevTab>> {
        let mut files: Vec<PathBuf> = Vec::new();
        if let Ok(s) = std::fs::read_to_string(Self::session_dir().join("index.json")) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                if let Some(a) = v["tabs"].as_array() {
                    for u in a.iter().filter_map(|x| x.as_u64()) {
                        let f = Self::tab_session_path(u);
                        if f.exists() {
                            files.push(f);
                        }
                    }
                }
            }
        }
        let legacy = Self::legacy_session_path();
        if files.is_empty() && legacy.exists() {
            files.push(legacy);
        }
        let mut out = Vec::new();
        for f in files {
            let Some(b) = peek_board(&f) else { continue };
            let src = b.source_path.clone();
            if src.is_none() && b.items.is_empty() {
                continue;
            }
            let title = match &src {
                Some(p) => Path::new(p).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
                None => format!("Sans titre ({} élément{})", b.items.len(), if b.items.len() > 1 { "s" } else { "" }),
            };
            let unsaved = b.dirty || (src.is_none() && !b.items.is_empty());
            out.push(PrevTab { file: f, title, unsaved });
        }
        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    }

    /// Rouvre les onglets de la session précédente.
    pub(crate) fn resume_prev_session(&mut self) {
        let Some(prev) = self.prev_session.take() else { return };
        let active_idx: usize = std::fs::read_to_string(Self::session_dir().join("index.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|v| v["active"].as_u64())
            .unwrap_or(0) as usize;
        let first_tab = if self.is_pristine() { self.active } else { self.tabs.len() };
        for (k, t) in prev.iter().enumerate() {
            if !(k == 0 && self.is_pristine()) {
                self.new_tab();
            }
            let Ok(lb) = load_board(&t.file) else { continue };
            let saved_view = (lb.file.offset, lb.file.zoom);
            let src = lb.file.source_path.clone().map(PathBuf::from);
            let clean_on_disk = !lb.file.dirty && src.as_ref().map(|p| p.exists()).unwrap_or(false);
            if clean_on_disk {
                // fichier à jour sur le disque : on relit la version enregistrée
                let p = src.unwrap();
                if let Ok(lb2) = load_board(&p) {
                    self.install_board(lb2);
                    self.path = Some(p);
                    self.offset = saved_view.0;
                    self.zoom = saved_view.1.clamp(MIN_ZOOM, MAX_ZOOM);
                    continue;
                }
            }
            self.install_board(lb);
            self.session_dirty = true;
        }
        let target = (first_tab + active_idx).min(self.tabs.len() - 1);
        self.switch_tab(target);
        self.show_start = false;
        self.index_dirty = true;
    }

    /// Session précédente non reprise : les ardoises non enregistrées partent en récupération.
    pub(crate) fn discard_prev_session(&mut self) {
        let Some(prev) = self.prev_session.take() else { return };
        let dir = Self::recovery_dir();
        for t in prev {
            if t.unsaved {
                let _ = std::fs::create_dir_all(&dir);
                let stem: String = t.title.chars().filter(|c| !"\\/:*?\"<>|()".contains(*c)).collect();
                let mut n = 1;
                let mut dest = dir.join(format!("{} - récupéré.ardoise", stem.trim()));
                while dest.exists() {
                    n += 1;
                    dest = dir.join(format!("{} - récupéré {n}.ardoise", stem.trim()));
                }
                if std::fs::rename(&t.file, &dest).is_err() {
                    if std::fs::copy(&t.file, &dest).is_ok() {
                        let _ = std::fs::remove_file(&t.file);
                    }
                }
            } else {
                let _ = std::fs::remove_file(&t.file);
            }
        }
        let _ = std::fs::remove_file(Self::session_dir().join("index.json"));
        self.index_dirty = true;
    }

    /// Fermeture de l'application : copie de travail de tous les onglets.
    pub fn save_session_sync(&mut self) {
        self.stop_edit();
        self.save_settings();
        if self.prev_session.is_some() {
            // Écran d'accueil jamais quitté : on ne touche pas à la session précédente.
            return;
        }
        let mut keep: Vec<PathBuf> = Vec::new();
        for j in 0..self.tabs.len() {
            self.with_tab(j, |app| {
                let p = App::tab_session_path(app.doc_uid);
                if app.is_pristine() {
                    let _ = std::fs::remove_file(&p);
                } else if save_board(&p, &app.board_file(), &app.asset_bytes()).is_ok() {
                    app.session_dirty = false;
                    keep.push(p);
                }
            });
        }
        self.write_session_index();
        // ménage : copies d'onglets fermés et ancienne session unique
        if let Ok(rd) = std::fs::read_dir(Self::session_dir()) {
            for e in rd.flatten() {
                let p = e.path();
                if platform::ext_of(&p) == "ardoise" && !keep.contains(&p) {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
        let _ = std::fs::remove_file(Self::legacy_session_path());
    }

    /// À la fermeture de la fenêtre : propose d'enregistrer les ardoises modifiées.
    pub fn confirm_close_all(&mut self) {
        self.stop_edit();
        for j in 0..self.tabs.len() {
            self.with_tab(j, |app| {
                if app.dirty && app.path.is_some() {
                    let name = app.path.as_ref().map(|p| platform::file_name(&p.to_string_lossy())).unwrap_or_default();
                    if platform::confirm("Ardoise", &format!("Enregistrer les modifications dans « {name} » ?")) {
                        app.save_active();
                    }
                }
            });
        }
    }

    // ------------------------------------------------------------ écran d'accueil

    pub fn open_start(&mut self, can_return: bool) {
        self.stop_edit();
        self.show_start = true;
        self.start_can_return = can_return;
        self.start_search.clear();
        self.refresh_recovered();
    }

    /// Quitte l'écran d'accueil ; une session précédente non reprise part en récupération.
    pub fn close_start(&mut self) {
        if self.prev_session.is_some() {
            self.discard_prev_session();
        }
        self.show_start = false;
    }

    fn refresh_recovered(&mut self) {
        self.recovered.clear();
        if let Ok(rd) = std::fs::read_dir(Self::recovery_dir()) {
            for e in rd.flatten() {
                let p = e.path();
                if platform::ext_of(&p) == "ardoise" {
                    self.recovered.push(p);
                }
            }
        }
        self.recovered.sort_by_key(|p| std::cmp::Reverse(std::fs::metadata(p).and_then(|m| m.modified()).ok()));
    }

    fn open_recovered(&mut self, p: &Path) {
        if !self.is_pristine() {
            self.new_tab();
        }
        match load_board(p) {
            Ok(mut lb) => {
                lb.file.dirty = true;
                self.install_board(lb);
                self.session_dirty = true;
                self.save_doc_async();
                let _ = std::fs::remove_file(p);
                self.toast("Ardoise récupérée — pensez à l'enregistrer (Ctrl+S)");
            }
            Err(e) => self.toast(e),
        }
        self.index_dirty = true;
    }

    pub fn start_screen(&mut self, ui: &mut Ui) {
        let mut go_new = false;
        let mut go_open = false;
        let mut go_resume = false;
        let mut go_back = false;
        let mut open_path: Option<PathBuf> = None;
        let mut open_rec: Option<PathBuf> = None;
        let mut forget: Option<String> = None;
        let mut delete_rec: Option<PathBuf> = None;

        let bg = if self.dark { Color32::from_rgb(30, 31, 34) } else { Color32::from_rgb(245, 246, 248) };
        let card_bg = if self.dark { Color32::from_rgb(44, 45, 50) } else { Color32::WHITE };
        let border = if self.dark { Color32::from_gray(70) } else { Color32::from_gray(214) };
        let weak = if self.dark { Color32::from_gray(160) } else { Color32::from_gray(110) };

        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(bg)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                // marge de 16 px minimum : sur téléphone le contenu ne colle plus aux bords
                let w = (ui.available_width() - 32.0).min(980.0).max(200.0);
                let side = ((ui.available_width() - w) / 2.0).max(0.0);
                let narrow = w < 560.0;
                let touch = crate::layout::is_touch(ui.ctx());
                // cartes : trois par ligne sur grand écran, pleine largeur sur téléphone
                let card_w = if narrow { w } else { 220.0 };
                let sc = |k: &'static str| if touch { "" } else { k };
                ui.horizontal(|ui| {
                    ui.add_space(side);
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.add_space(26.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Bonjour").size(30.0).strong());
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if self.start_can_return && ui.button("✖  Retour à l'ardoise").on_hover_text("Échap").clicked() {
                                    go_back = true;
                                }
                                if ui.button(if self.dark { "☀" } else { "🌙" }).on_hover_text("Clair / sombre").clicked() {
                                    self.dark = !self.dark;
                                    self.apply_theme();
                                    self.save_settings();
                                }
                            });
                        });
                        ui.add_space(14.0);

                        // ---- grandes cartes (elles passent à la ligne quand la place manque)
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(14.0, 12.0);
                            if start_card(ui, card_w, card_bg, border, "+", "Nouvelle ardoise", sc("Ctrl+N")).clicked() {
                                go_new = true;
                            }
                            if start_card(ui, card_w, card_bg, border, "📂", "Ouvrir…", sc("Ctrl+O")).clicked() {
                                go_open = true;
                            }
                            if let Some(prev) = &self.prev_session {
                                let label = if prev.len() == 1 { "Reprendre la session".to_string() } else { format!("Reprendre la session ({} onglets)", prev.len()) };
                                if start_card(ui, card_w, ACCENT.gamma_multiply(0.18), ACCENT, "⟲", &label, sc("Entrée")).clicked() {
                                    go_resume = true;
                                }
                            }
                        });

                        if let Some(prev) = &self.prev_session {
                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Session précédente :").color(weak));
                                for t in prev {
                                    let txt = if t.unsaved { format!("• {}", t.title) } else { t.title.clone() };
                                    ui.label(RichText::new(txt).strong());
                                }
                            });
                            if prev.iter().any(|t| t.unsaved) {
                                ui.label(
                                    RichText::new("• = non enregistrée. Si vous ne reprenez pas la session, elle reste disponible dans « Ardoises récupérées ».")
                                        .small()
                                        .color(weak),
                                );
                            }
                        }

                        // ---- récents
                        ui.add_space(22.0);
                        if narrow {
                            // téléphone : la recherche passe sous le titre, en pleine largeur
                            ui.label(RichText::new("Récents").size(18.0).strong());
                            ui.add(egui::TextEdit::singleline(&mut self.start_search).hint_text("🔍 Rechercher").desired_width(w).min_size(vec2(0.0, crate::layout::target(ui.ctx(), 0.0))));
                        } else {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Récents").size(18.0).strong());
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.add(egui::TextEdit::singleline(&mut self.start_search).hint_text("🔍 Rechercher").desired_width(260.0));
                                });
                            });
                        }
                        ui.add_space(4.0);
                        let q = self.start_search.to_lowercase();
                        let list: Vec<String> = self.recent.iter().filter(|r| q.is_empty() || r.to_lowercase().contains(&q)).cloned().collect();
                        if list.is_empty() {
                            ui.label(RichText::new(if self.recent.is_empty() { "Aucune ardoise récente : enregistrez-en une avec Ctrl+S." } else { "Aucun résultat." }).color(weak));
                        } else {
                        egui::Grid::new("recent_grid").num_columns(3).striped(true).min_col_width(10.0).spacing(vec2(12.0, 6.0)).show(ui, |ui| {
                            ui.label(RichText::new("Nom").color(weak));
                            ui.label(RichText::new("Modifié").color(weak));
                            ui.label("");
                            ui.end_row();
                            for r in &list {
                                let p = Path::new(r);
                                let exists = p.exists();
                                let name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| r.clone());
                                let folder = p.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
                                let resp = ui
                                    .add_enabled_ui(exists, |ui| {
                                        ui.vertical(|ui| {
                                            ui.set_width((w - 260.0).max(140.0));
                                            let l = ui.add(egui::Label::new(RichText::new(format!("📄  {name}")).strong().size(15.0)).sense(Sense::click()).truncate());
                                            ui.label(RichText::new(if exists { folder.clone() } else { format!("{folder}  —  introuvable") }).small().color(weak));
                                            l
                                        })
                                        .inner
                                    })
                                    .inner;
                                if resp.clicked() {
                                    open_path = Some(p.to_path_buf());
                                }
                                if resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                let when = std::fs::metadata(p).and_then(|m| m.modified()).ok().map(relative_time).unwrap_or_default();
                                ui.label(RichText::new(when).color(weak));
                                if ui.small_button("✖").on_hover_text("Retirer de la liste").clicked() {
                                    forget = Some(r.clone());
                                }
                                ui.end_row();
                            }
                        });
                        }

                        // ---- récupérées
                        if !self.recovered.is_empty() {
                            ui.add_space(22.0);
                            ui.label(RichText::new("Ardoises récupérées").size(18.0).strong());
                            ui.label(RichText::new("Ardoises non enregistrées d'une session non reprise. Ouvrez-les puis enregistrez-les (Ctrl+S).").small().color(weak));
                            ui.add_space(4.0);
                            for p in self.recovered.clone() {
                                ui.horizontal(|ui| {
                                    let name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                                    if ui.link(RichText::new(format!("📄  {name}")).size(15.0)).clicked() {
                                        open_rec = Some(p.clone());
                                    }
                                    let when = std::fs::metadata(&p).and_then(|m| m.modified()).ok().map(relative_time).unwrap_or_default();
                                    ui.label(RichText::new(when).color(weak));
                                    if ui.small_button("🗑").on_hover_text("Supprimer définitivement").clicked() {
                                        delete_rec = Some(p.clone());
                                    }
                                });
                            }
                        }
                        ui.add_space(30.0);
                        ui.label(RichText::new("Astuce : glissez un fichier .ardoise dans la fenêtre pour l'ouvrir dans un nouvel onglet.").small().color(weak));
                    });
                });
            });
        });

        // clavier
        let (enter, esc, cn, co) = ui.ctx().input_mut(|i| {
            (
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Escape),
                i.consume_key(egui::Modifiers::COMMAND, Key::N),
                i.consume_key(egui::Modifiers::COMMAND, Key::O),
            )
        });
        let typing = ui.ctx().egui_wants_keyboard_input();
        if cn {
            go_new = true;
        }
        if co {
            go_open = true;
        }
        if enter && !typing {
            if self.prev_session.is_some() {
                go_resume = true;
            } else if !self.start_can_return {
                go_new = true;
            }
        }
        if esc && self.start_can_return {
            go_back = true;
        }
        // fichiers déposés sur l'écran d'accueil
        let dropped: Vec<PathBuf> = ui.ctx().input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        let mut dropped_boards = Vec::new();
        for p in dropped {
            if platform::ext_of(&p) == "ardoise" {
                dropped_boards.push(p);
            } else {
                self.pending_open_paths.push(p);
            }
        }

        if let Some(r) = forget {
            self.recent.retain(|x| *x != r);
            self.save_settings();
        }
        if let Some(p) = delete_rec {
            if platform::confirm("Ardoise", "Supprimer définitivement cette ardoise récupérée ?") {
                let _ = std::fs::remove_file(&p);
            }
            self.refresh_recovered();
        }
        if go_resume {
            self.resume_prev_session();
            self.show_start = false;
        } else if go_new {
            self.close_start();
            if !self.is_pristine() {
                self.new_tab();
            }
        } else if go_open {
            if let Some(p) = platform::pick_board() {
                self.close_start();
                self.open_in_tab(&p);
            }
        } else if let Some(p) = open_path {
            self.close_start();
            self.open_in_tab(&p);
        } else if let Some(p) = open_rec {
            self.close_start();
            self.open_recovered(&p);
        } else if !dropped_boards.is_empty() {
            self.close_start();
            for b in dropped_boards {
                self.open_in_tab(&b);
            }
        } else if go_back {
            self.show_start = false;
        } else if !self.pending_open_paths.is_empty() {
            // fichiers ordinaires déposés : nouvelle ardoise
            self.close_start();
        }
    }

    // ------------------------------------------------------------ barre d'onglets

    pub fn tab_bar(&mut self, ui: &mut Ui) {
        let mut switch_to = None;
        let mut close = None;
        let mut new = false;
        let active_fill = if self.dark { Color32::from_rgb(30, 31, 34) } else { Color32::WHITE };
        let idle_fill = if self.dark { Color32::from_rgb(40, 41, 46) } else { Color32::from_rgb(232, 234, 238) };
        egui::Panel::top("tabs").frame(egui::Frame::NONE.fill(idle_fill).inner_margin(egui::Margin { left: 6, right: 6, top: 4, bottom: 0 })).show(ui, |ui| {
            egui::ScrollArea::horizontal().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let t = crate::layout::target(ui.ctx(), 0.0);
                    if ui.add(Button::new("🏠").frame(false).min_size(vec2(t, t))).on_hover_text("Accueil : nouvelle, ouvrir, récents").clicked() {
                        self.actions.push(Action::ShowStart);
                    }
                    for j in 0..self.tabs.len() {
                        let title = self.tab_title(j);
                        let dirty = self.tab_dirty(j);
                        let is_active = j == self.active;
                        let label: String = if title.chars().count() > 26 { title.chars().take(25).collect::<String>() + "…" } else { title.clone() };
                        let font = egui::FontId::proportional(13.5);
                        let galley = ui.painter().layout_no_wrap(label, font, ui.visuals().text_color());
                        let touch = crate::layout::is_touch(ui.ctx());
                        let size = vec2((galley.size().x + if touch { 64.0 } else { 52.0 }).max(110.0), if touch { 44.0 } else { 30.0 });
                        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
                        let fill = if is_active { active_fill } else if resp.hovered() { idle_fill.gamma_multiply(0.92) } else { idle_fill };
                        let p = ui.painter();
                        p.rect_filled(rect, CornerRadius { nw: 7, ne: 7, sw: 0, se: 0 }, fill);
                        if is_active {
                            p.line_segment([rect.left_top() + vec2(6.0, 1.0), rect.right_top() + vec2(-6.0, 1.0)], Stroke::new(2.5, ACCENT));
                        }
                        let text_pos = rect.left_center() + vec2(12.0, -galley.size().y / 2.0);
                        p.galley(text_pos, galley, ui.visuals().text_color());
                        // pastille « modifié » ou croix de fermeture
                        let xs = if touch { 36.0 } else { 18.0 };
                        let xr = egui::Rect::from_center_size(rect.right_center() - vec2(if touch { 22.0 } else { 16.0 }, 0.0), vec2(xs, xs));
                        let xresp = ui.interact(xr, ui.id().with(("tab_close", j)), Sense::click());
                        // au doigt il n'y a pas de survol : la croix est toujours visible
                        let show_x = touch || xresp.hovered() || resp.hovered() || is_active;
                        if xresp.hovered() {
                            p.rect_filled(xr, 4.0, Color32::from_black_alpha(30));
                        }
                        if dirty && !xresp.hovered() {
                            p.circle_filled(xr.center(), 4.0, ACCENT);
                        } else if show_x {
                            let c = ui.visuals().weak_text_color();
                            let d = 4.0;
                            p.line_segment([xr.center() - vec2(d, d), xr.center() + vec2(d, d)], Stroke::new(1.4, c));
                            p.line_segment([xr.center() + vec2(-d, d), xr.center() + vec2(d, -d)], Stroke::new(1.4, c));
                        }
                        if xresp.clicked() || resp.middle_clicked() {
                            close = Some(j);
                        } else if resp.clicked() {
                            switch_to = Some(j);
                        }
                        let path = if is_active { self.path.clone() } else { self.tabs[j].path.clone() };
                        resp.on_hover_text(path.map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| format!("{title} (non enregistrée)")));
                        xresp.on_hover_text("Fermer (Ctrl+W)");
                    }
                    if ui.add(Button::new(RichText::new(" + ").size(16.0)).frame(false).min_size(vec2(t, t))).on_hover_text("Nouvel onglet (Ctrl+T)").clicked() {
                        new = true;
                    }
                });
            });
        });
        if let Some(j) = switch_to {
            self.switch_tab(j);
        }
        if let Some(j) = close {
            self.actions.push(Action::CloseTab(j));
        }
        if new {
            self.actions.push(Action::NewTab);
        }
    }
}

impl Doc {
    pub fn fresh_pub(uid: u64) -> Self {
        let mut d = Doc::default();
        d.uid = uid;
        d.next_id = 1;
        d.zoom = 1.0;
        d.need_center = true;
        d
    }
}

fn start_card(ui: &mut Ui, width: f32, fill: Color32, border: Color32, icon: &str, title: &str, hint: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 130.0), Sense::click());
    let p = ui.painter();
    let hover = resp.hovered();
    p.rect_filled(rect, 10.0, fill);
    p.rect_stroke(rect, 10.0, Stroke::new(if hover { 2.0 } else { 1.0 }, if hover { ACCENT } else { border }), StrokeKind::Inside);
    let tc = ui.visuals().text_color();
    p.text(rect.center_top() + vec2(0.0, 44.0), egui::Align2::CENTER_CENTER, icon, egui::FontId::proportional(34.0), tc);
    p.text(rect.center_top() + vec2(0.0, 88.0), egui::Align2::CENTER_CENTER, title, egui::FontId::proportional(15.0), tc);
    p.text(rect.center_top() + vec2(0.0, 110.0), egui::Align2::CENTER_CENTER, hint, egui::FontId::proportional(11.5), ui.visuals().weak_text_color());
    if hover {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// « il y a 5 min », « hier », « il y a 3 jours »… (sans dépendre du fuseau horaire)
fn relative_time(t: SystemTime) -> String {
    let s = SystemTime::now().duration_since(t).map(|d| d.as_secs()).unwrap_or(0);
    match s {
        0..=59 => "à l'instant".into(),
        60..=3599 => format!("il y a {} min", s / 60),
        3600..=86_399 => format!("il y a {} h", s / 3600),
        86_400..=172_799 => "hier".into(),
        172_800..=2_591_999 => format!("il y a {} jours", s / 86_400),
        2_592_000..=31_535_999 => format!("il y a {} mois", s / 2_592_000),
        _ => format!("il y a {} an(s)", s / 31_536_000),
    }
}
