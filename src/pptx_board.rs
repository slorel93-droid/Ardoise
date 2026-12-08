//! Import PowerPoint sur l'ardoise : choix des diapositives, placement des éléments,
//! collage des formes copiées depuis Office.

use crate::app::*;
use crate::model::*;
use crate::platform;
use crate::pptx::{self, Deck, PSlide};
use egui::{vec2, Align2, Color32, Context, Pos2, Rect, RichText, Vec2};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

/// Dialogue « Importer depuis PowerPoint ».
pub struct PptImport {
    pub name: String,
    pub deck: Arc<Deck>,
    pub chosen: Vec<bool>,
    /// Cadre de la diapositive (fond de la diapositive) derrière ses éléments.
    pub frame: bool,
    /// Chaque diapositive forme un groupe (un clic = toute la diapositive, second clic = un élément).
    pub group: bool,
    pub at: Pos2,
}

impl App {
    pub fn open_pptx_file(&mut self, path: &Path, at: Pos2) {
        match std::fs::read(path) {
            Ok(b) => self.open_pptx_bytes(&b, platform::file_name(&path.to_string_lossy()), at),
            Err(e) => self.toast(format!("Impossible de lire le fichier : {e}")),
        }
    }

    pub fn open_pptx_bytes(&mut self, bytes: &[u8], name: String, at: Pos2) {
        match pptx::load_pptx(bytes) {
            Ok(deck) => {
                let n = deck.slides.len();
                let imp = PptImport { name, deck: Arc::new(deck), chosen: vec![true; n], frame: true, group: true, at };
                if n == 1 {
                    self.insert_slides(&imp);
                } else {
                    self.ppt_import = Some(imp);
                }
            }
            Err(e) => self.toast(e),
        }
    }

    /// Images de la présentation → ressources de l'ardoise (index → id de ressource).
    fn ppt_assets(&mut self, deck: &Deck, used: &[usize]) -> HashMap<usize, u64> {
        let mut map = HashMap::new();
        for &ix in used {
            if map.contains_key(&ix) {
                continue;
            }
            let Some(bytes) = deck.media.get(ix) else { continue };
            let Some(dims) = image::ImageReader::new(std::io::Cursor::new(bytes))
                .with_guessed_format()
                .ok()
                .and_then(|r| r.into_dimensions().ok())
                .map(|(w, h)| [w as usize, h as usize])
            else {
                continue;
            };
            let asset = self.new_id();
            let bytes = Arc::new(bytes.clone());
            self.assets.insert(asset, Asset { bytes: bytes.clone(), tex: None, size: dims, failed: false });
            self.spawn_decode(asset, bytes);
            map.insert(ix, asset);
        }
        map
    }

    /// Place une diapositive (repère en points) dans `to` ; renvoie les ids créés.
    fn place_slide(&mut self, deck: &Deck, s: &PSlide, to: Rect, frame: bool, group: bool, ink: bool) -> Vec<u64> {
        let from = Rect::from_min_size(Pos2::ZERO, s.size);
        let k = to.width() / s.size.x.max(1.0);
        let used: Vec<usize> = s.items.iter().filter_map(|i| if let Kind::Image { asset, .. } = i.kind { Some(asset as usize) } else { None }).collect();
        let assets = self.ppt_assets(deck, &used);
        let gid = if group { Some(self.new_id()) } else { None };
        let mut sub: HashMap<u32, u64> = HashMap::new();
        let mut ids = Vec::new();
        if frame {
            let id = self.push_item(
                to,
                Kind::Shape {
                    shape: ShapeKind::Rect,
                    stroke: Color32::from_gray(170),
                    fill: if s.bg.a() == 0 { Color32::WHITE } else { s.bg },
                    width: 1.0 / self.zoom,
                    dashed: false,
                    text: String::new(),
                    size: 14.0 * k,
                    text_color: INK,
                },
            );
            if let Some(it) = self.item_mut(id) {
                it.group = gid;
                it.name = Some(if s.title.is_empty() { format!("Diapositive {}", s.number) } else { format!("Diapositive {} — {}", s.number, s.title) });
            }
            ids.push(id);
        }
        // noir → encre quand il n'y a pas de fond de diapositive (lisible en thème sombre)
        let fix = |c: &mut Color32| {
            if ink && *c == Color32::BLACK {
                *c = INK;
            }
        };
        for p in &s.items {
            let mut kind = p.kind.clone();
            match &mut kind {
                Kind::Image { asset, .. } => match assets.get(&(*asset as usize)) {
                    Some(a) => *asset = *a,
                    None => continue,
                },
                Kind::Text { color, .. } => fix(color),
                Kind::Shape { stroke, text_color, .. } => {
                    fix(stroke);
                    fix(text_color);
                }
                Kind::Arrow { color, .. } | Kind::Pen { color, .. } => fix(color),
                _ => {}
            }
            let id = self.new_id();
            let orig = Item { id, rect: p.rect, kind, locked: false, group: None, hidden: false, name: p.name.clone(), rotation: p.rotation, text_angle: 0.0, text_upright: false };
            let mut it = Item::scaled(&orig, from, to);
            it.group = match (gid, p.group) {
                (Some(g), _) => Some(g),
                // sans groupe par diapositive, les groupes PowerPoint sont gardés
                (None, Some(g)) => Some(*sub.entry(g).or_insert_with(|| self.new_id())),
                (None, None) => None,
            };
            self.items.push(it);
            ids.push(id);
        }
        ids
    }

    /// Insère les diapositives choisies, en grille, et cadre la vue dessus.
    pub fn insert_slides(&mut self, imp: &PptImport) {
        let deck = imp.deck.clone();
        let slides: Vec<&PSlide> = deck.slides.iter().zip(&imp.chosen).filter(|(_, c)| **c).map(|(s, _)| s).collect();
        if slides.is_empty() {
            return;
        }
        self.stop_edit();
        self.checkpoint();
        let n = slides.len();
        let size = slides[0].size;
        let view = self.view_world();
        // une diapositive = 80 % de la vue ; les suivantes en grille
        let k = (view.width() * 0.8 / size.x).min(view.height() * 0.8 / size.y);
        let cell = size * k;
        let gap = cell.x * 0.08;
        let cols = (n as f32).sqrt().ceil().max(1.0) as usize;
        let rows = n.div_ceil(cols);
        let total = vec2(cols as f32 * cell.x + (cols - 1) as f32 * gap, rows as f32 * cell.y + (rows - 1) as f32 * gap);
        let origin = imp.at - total / 2.0;
        let mut sel = Vec::new();
        let mut count = 0;
        for (i, s) in slides.iter().enumerate() {
            let (c, r) = (i % cols, i / cols);
            let to = Rect::from_min_size(origin + vec2(c as f32 * (cell.x + gap), r as f32 * (cell.y + gap)), s.size * k);
            let ids = self.place_slide(&deck, s, to, imp.frame, imp.group, !imp.frame);
            count += ids.len();
            sel.extend(ids);
        }
        self.selection = sel;
        self.tool = Tool::Select;
        self.mark_dirty();
        if n > 1 {
            self.zoom_to_rect(Rect::from_min_size(origin, total), self.zoom.max(1.0));
        }
        let mut msg = if n == 1 { format!("Diapositive importée : {count} éléments modifiables.") } else { format!("{n} diapositives importées ({count} éléments modifiables).") };
        if deck.skipped > 0 {
            msg.push_str(&format!(" {} objet(s) non repris (graphiques, SmartArt, vidéos…).", deck.skipped));
        }
        self.toast(msg);
    }

    /// Formes copiées depuis PowerPoint / Word / Excel (presse-papiers Office) : collées
    /// comme éléments modifiables. Renvoie `false` si rien n'a pu être lu.
    pub fn paste_office_shapes(&mut self, bytes: &[u8], at: Pos2) -> bool {
        let deck = match pptx::load_gvml(bytes) {
            Ok(d) => d,
            Err(e) => {
                self.toast(format!("{e} Collé en image."));
                return false;
            }
        };
        let Some(s) = deck.slides.first() else { return false };
        if s.items.is_empty() {
            return false;
        }
        self.stop_edit();
        self.checkpoint();
        // taille naturelle à l'écran (1 pt ≈ 1 point d'écran)
        let k = 1.0 / self.zoom;
        let to = Rect::from_center_size(at, s.size * k);
        let ids = self.place_slide(&deck, s, to, false, false, true);
        let n = ids.len();
        self.selection = ids;
        self.tool = Tool::Select;
        self.mark_dirty();
        self.toast(format!("Formes Office collées : {n} éléments modifiables."));
        true
    }

    /// Fenêtre de choix des diapositives.
    pub fn ppt_import_ui(&mut self, ctx: &Context) {
        let Some(mut d) = self.ppt_import.take() else { return };
        let mut keep = true;
        let mut go = false;
        let touch = crate::layout::is_touch(ctx);
        egui::Window::new("📽 Importer depuis PowerPoint").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
            ui.set_min_width(360.0);
            ui.label(RichText::new(&d.name).strong());
            ui.label(RichText::new("Formes, textes, traits, images et tableaux deviennent des éléments modifiables.").weak().small());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("Tout").clicked() {
                    d.chosen.iter_mut().for_each(|c| *c = true);
                }
                if ui.button("Aucune").clicked() {
                    d.chosen.iter_mut().for_each(|c| *c = false);
                }
                let k = d.chosen.iter().filter(|c| **c).count();
                ui.label(RichText::new(format!("{k} / {} diapositive(s)", d.chosen.len())).weak());
            });
            let row_h: f32 = if touch { 34.0 } else { 22.0 };
            egui::ScrollArea::vertical().max_height((row_h * 9.0).min(ctx.content_rect().height() * 0.45)).auto_shrink([false, true]).show(ui, |ui| {
                for (s, c) in d.deck.slides.iter().zip(d.chosen.iter_mut()) {
                    let mut title = if s.title.is_empty() { "(sans titre)".to_string() } else { s.title.chars().take(34).collect() };
                    if s.title.chars().count() > 34 {
                        title.push('…');
                    }
                    let n = s.items.len();
                    let n = if n == 1 { "1 élément".to_string() } else { format!("{n} éléments") };
                    ui.allocate_ui_with_layout(vec2(ui.available_width(), row_h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.checkbox(c, format!("{}.  {}   ({n})", s.number, title));
                    });
                }
            });
            ui.add_space(4.0);
            ui.checkbox(&mut d.frame, "Fond de la diapositive (cadre)");
            ui.checkbox(&mut d.group, "Grouper chaque diapositive");
            ui.label(RichText::new("Groupe : un clic sélectionne la diapositive, un second clic l'élément.").weak().small());
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let any = d.chosen.iter().any(|c| *c);
                if ui.add_enabled(any, egui::Button::new("Importer")).clicked() || (any && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                    go = true;
                }
                if ui.button("Annuler").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    keep = false;
                }
            });
        });
        if go {
            self.insert_slides(&d);
        } else if keep {
            self.ppt_import = Some(d);
        }
    }
}
