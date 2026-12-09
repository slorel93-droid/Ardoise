//! État de l'application, actions, presse-papiers, fichiers, sauvegarde.

use crate::model::*;
use crate::platform::{self, Preview};
use egui::{pos2, vec2, Color32, ColorImage, Context, Pos2, Rect, TextureHandle, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

pub const ACCENT: Color32 = Color32::from_rgb(76, 125, 255);
pub const FOOTER: f32 = 46.0;
pub const MIN_ZOOM: f32 = 0.03;
pub const MAX_ZOOM: f32 = 12.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Hand,
    Text,
    Note,
    Shape(ShapeKind),
    Arrow,
    Line,
    Pen,
    Marker,
    Connector,
    /// Pointeur laser (réunions) : n'ajoute rien à l'ardoise.
    Laser,
    /// Gomme : efface une partie des traits du crayon et du surligneur.
    Eraser,
    /// Cote : mesure une longueur (accrochage aux points des dessins DWG).
    Measure,
    /// Ajuster : enlève le morceau de trait entre deux intersections (trim).
    Trim,
}

impl Tool {
    pub fn is_drawing(self) -> bool {
        !matches!(self, Tool::Select | Tool::Hand)
    }
}

#[derive(Clone, Copy)]
pub struct Style {
    pub color: Color32,
    pub fill: Color32,
    pub width: f32,
    pub font_size: f32,
    pub note_color: Color32,
    pub note_shape: NoteShape,
    pub dashed: bool,
    pub start: Head,
    pub end: Head,
    pub marker_color: Color32,
    pub route: Route,
    /// Rayon de la gomme, en pixels écran.
    pub eraser: f32,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            color: INK,
            fill: Color32::TRANSPARENT,
            width: 3.0,
            font_size: 20.0,
            note_color: NOTE_COLORS[0],
            note_shape: NoteShape::Square,
            dashed: false,
            start: Head::None,
            end: Head::Arrow,
            marker_color: Color32::from_rgba_unmultiplied(255, 214, 0, 110),
            route: Route::Straight,
            eraser: 14.0,
        }
    }
}

pub const PALETTE: [Color32; 12] = [
    INK,
    Color32::from_rgb(120, 124, 130),
    Color32::from_rgb(229, 57, 53),
    Color32::from_rgb(251, 140, 0),
    Color32::from_rgb(253, 216, 53),
    Color32::from_rgb(67, 160, 71),
    Color32::from_rgb(0, 150, 136),
    Color32::from_rgb(30, 136, 229),
    Color32::from_rgb(57, 73, 171),
    Color32::from_rgb(142, 36, 170),
    Color32::from_rgb(216, 27, 96),
    Color32::WHITE,
];

pub const NOTE_COLORS: [Color32; 8] = [
    Color32::from_rgb(255, 241, 118),
    Color32::from_rgb(255, 204, 128),
    Color32::from_rgb(248, 187, 208),
    Color32::from_rgb(225, 190, 231),
    Color32::from_rgb(179, 229, 252),
    Color32::from_rgb(200, 230, 201),
    Color32::from_rgb(236, 239, 241),
    Color32::from_rgb(255, 255, 255),
];

pub const ICONS: &[(&str, &str)] = &[
    ("✔", "Valider"), ("✖", "Refuser"), ("⚠", "Attention"), ("❗", "Important"), ("❓", "Question"),
    ("★", "Étoile"), ("❤", "Cœur"), ("💡", "Idée"), ("🔥", "Urgent"), ("⚡", "Rapide"),
    ("🎯", "Objectif"), ("🚀", "Lancement"), ("🏁", "Fin"), ("📌", "Épingle"), ("📎", "Pièce jointe"),
    ("🔒", "Verrou"), ("🔓", "Déverrouillé"), ("🔑", "Clé"), ("🛡", "Sécurité"), ("⚙", "Paramètres"),
    ("🖥", "Écran"), ("💻", "Portable"), ("📱", "Mobile"), ("🖶", "Imprimante"), ("🖧", "Réseau"),
    ("☁", "Cloud"), ("🌐", "Internet"), ("💾", "Sauvegarde"), ("🗄", "Serveur"), ("📡", "Antenne"),
    ("👤", "Personne"), ("👥", "Équipe"), ("🏠", "Maison"), ("🏢", "Entreprise"), ("☎", "Téléphone"),
    ("✉", "Courriel"), ("💬", "Message"), ("🔔", "Alerte"), ("📅", "Date"), ("🕑", "Heure"),
    ("⏳", "En attente"), ("📁", "Dossier"), ("📄", "Document"), ("📊", "Graphique"), ("📈", "Hausse"),
    ("📉", "Baisse"), ("🔍", "Recherche"), ("✏", "Modifier"), ("🗑", "Supprimer"), ("🔗", "Lien"),
    ("➡", "Droite"), ("⬅", "Gauche"), ("⬆", "Haut"), ("⬇", "Bas"), ("🔄", "Cycle"),
    ("➕", "Ajouter"), ("➖", "Retirer"), ("👍", "D'accord"), ("👎", "Pas d'accord"), ("🚩", "Drapeau"),
    ("🔧", "Outil"), ("📦", "Livraison"), ("🚧", "Travaux"), ("⛔", "Interdit"), ("📷", "Photo"),
    ("🎨", "Design"), ("💰", "Budget"), ("☺", "Content"), ("☹", "Mécontent"), ("📏", "Mesure"),
];

pub struct Asset {
    pub bytes: Arc<Vec<u8>>,
    pub tex: Option<TextureHandle>,
    pub size: [usize; 2],
    pub failed: bool,
}

pub enum PreviewTex {
    Image { tex: TextureHandle, size: Vec2 },
    Text(String),
    None,
}

pub enum Job {
    Decoded { doc: u64, asset: u64, image: Option<ColorImage> },
    Preview { doc: u64, item: u64, page: u32, result: Preview, exists: bool },
    Screenshot(Arc<ColorImage>),
    /// Capture de l'écran (bouton 📷).
    ScreenGrab(Result<crate::platform::ScreenGrab, String>),
    /// Texte reconnu (OCR) : onglet d'origine, position d'insertion, résultat.
    Ocr { doc: u64, at: Pos2, res: Result<String, String> },
    /// Fin de l'enregistrement vidéo (None = annulé).
    RecDone(Result<Option<PathBuf>, String>),
    Saved(Result<(), String>),
    Printed(Result<Option<String>, String>),
    /// Fichiers confiés par une deuxième instance (double-clic sur un .ardoise).
    Inbox(Vec<PathBuf>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    New,
    Open,
    Save,
    SaveAs,
    ExportPng,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    PasteText,
    Duplicate,
    Delete,
    SelectAll,
    BringFront,
    SendBack,
    ToggleLock,
    InsertImage,
    ScreenCapture,
    RecordBoard,
    /// Style du texte : 0 gras, 1 italique, 2 souligné, 3 barré.
    ToggleTextFx(u8),
    InsertFile,
    InsertLink,
    ZoomFit,
    Zoom100,
    ZoomIn,
    ZoomOut,
    OpenItem(u64),
    RevealItem(u64),
    CopyImage(u64),
    SaveImageAs(u64),
    RotateImage(u64),
    OcrImage(u64),
    ImageRealSize(u64),
    ResetCrop(u64),
    Page(u64, i32),
    RefreshPreview(u64),
    EditItem(u64),
    FocusItem(u64),
    Group,
    Ungroup,
    Print,
    InsertTable,
    ImportTable,
    TableFromFile(u64),
    Table(u64, crate::table::TableOp),
    CopyTableTsv(u64),
    Detach(u64),
    // onglets
    NewTab,
    CloseTab(usize),
    NextTab,
    PrevTab,
    ShowStart,
    // calques
    Forward,
    Backward,
    ToggleHide,
    ShowAll,
    ToggleLayers,
    // dessins CAO
    InsertCad,
    /// Android : n-ième dessin de `platform::list_cad_files`.
    InsertCadIndex(usize),
    /// Présentation PowerPoint (.pptx).
    InsertPptx,
    /// Android : n-ième présentation de `platform::list_pptx_files`.
    InsertPptxIndex(usize),
    ExportCad,
    MergeLayers,
    ExplodeCad(u64),
    CadZone(u64),
    EditCmd(crate::cad_edit::EditOp),
}

/// Élément de bibliothèque glissé vers le canevas.
#[derive(Clone, Copy, Debug)]
pub enum LibItem {
    Shape(ShapeKind),
    Glyph(&'static str),
}

pub struct OutputDialog {
    pub print: bool,
    pub scope: u8,
    pub white: bool,
    pub high: bool,
    /// Mise en page et échelle (impression).
    pub page: crate::print::PageSetup,
}

#[derive(Default)]
pub enum Drag {
    #[default]
    None,
    Pan,
    Move { start: Pos2, orig: Vec<Item>, bbox: Rect },
    Resize { id: u64, handle: usize, orig: Item, start: Pos2 },
    ResizeMulti { handle: usize, orig: Vec<Item>, bbox: Rect, start: Pos2 },
    ColResize { id: u64, col: usize, start: f32, orig: Vec<f32> },
    ArrowEnd { id: u64, end_b: bool },
    Band { start: Pos2, cur: Pos2, base: Vec<u64> },
    Create { id: u64, start: Pos2 },
    Draw { id: u64 },
    /// Gomme en cours : dernier point (monde) et « quelque chose a été effacé ».
    Erase { last: Pos2, changed: bool },
    /// Rotation de la sélection autour de `pivot` (monde). `base` = angle de départ
    /// de l'élément seul, pour les crans de 15° avec Maj.
    Rotate { pivot: Pos2, start_angle: f32, base: f32, orig: Vec<Item> },
}

/// Ardoise d'un onglet inactif. Les données de l'onglet actif vivent dans `App`
/// (mêmes noms de champs) : changer d'onglet échange les deux (`swap_doc`).
#[derive(Default)]
pub struct Doc {
    pub uid: u64,
    pub items: Vec<Item>,
    pub next_id: u64,
    pub assets: HashMap<u64, Asset>,
    pub previews: HashMap<u64, PreviewTex>,
    pub pending_previews: HashSet<(u64, u32)>,
    pub missing: HashSet<u64>,
    pub offset: Pos2,
    pub zoom: f32,
    pub need_center: bool,
    pub selection: Vec<u64>,
    pub drag: Drag,
    pub editing: Option<u64>,
    pub edit_focus: bool,
    pub crop_mode: bool,
    pub crop_for: u64,
    pub hovered: Option<u64>,
    pub undo: Vec<Vec<Item>>,
    pub redo: Vec<Vec<Item>>,
    pub(crate) last_tag: Option<(&'static str, Instant)>,
    pub path: Option<PathBuf>,
    pub dirty: bool,
    pub(crate) session_dirty: bool,
    pub editing_cell: Option<(u64, usize, usize)>,
    pub cell_select_all: bool,
    pub table_cursor: Option<(u64, usize, usize)>,
    pub insert_anchor: Option<Pos2>,
    pub(crate) paste_count: u32,
    pub guides: Vec<[Pos2; 2]>,
    pub snap_hint: Option<(u64, Option<[f32; 2]>)>,
    pub minimap_frozen: Option<Rect>,
    pub cad_frame: Option<CadFrame>,
    pub menu_world: Option<Pos2>,
    pub paste_at: Option<Pos2>,
}

/// Onglet de la session précédente, proposé sur l'écran d'accueil.
pub struct PrevTab {
    pub file: PathBuf,
    pub title: String,
    pub unsaved: bool,
}

enum ClipSig {
    Text(String),
    Image { w: usize, h: usize, hash: u64 },
}

pub struct App {
    pub items: Vec<Item>,
    pub next_id: u64,
    pub assets: HashMap<u64, Asset>,
    pub previews: HashMap<u64, PreviewTex>,
    pub pending_previews: HashSet<(u64, u32)>,
    pub missing: HashSet<u64>,

    pub offset: Pos2,
    pub zoom: f32,
    pub need_center: bool,
    pub canvas: Rect,

    pub tool: Tool,
    pub style: Style,
    pub selection: Vec<u64>,
    pub drag: Drag,
    /// Mode tactile : l'élément glissé est au-dessus du cercle « corbeille ».
    pub trash_hot: bool,
    pub editing: Option<u64>,
    pub edit_focus: bool,
    pub crop_mode: bool,
    pub crop_for: u64,
    pub hovered: Option<u64>,

    pub undo: Vec<Vec<Item>>,
    pub redo: Vec<Vec<Item>>,
    pub(crate) last_tag: Option<(&'static str, Instant)>,

    pub path: Option<PathBuf>,
    pub dirty: bool,
    pub(crate) session_dirty: bool,
    pub(crate) last_autosave: Instant,
    title: String,

    pub actions: Vec<Action>,
    pub tx: mpsc::Sender<Job>,
    rx: mpsc::Receiver<Job>,
    clipboard: Option<crate::clipboard::Clipboard>,
    pub(crate) internal_clip: Vec<Item>,
    clip_sig: Option<ClipSig>,
    pub(crate) paste_count: u32,

    pub req_paste: bool,
    pub req_paste_text: bool,
    pub req_copy: bool,
    pub pending_open_paths: Vec<PathBuf>,
    pub menu_world: Option<Pos2>,
    pub paste_at: Option<Pos2>,
    pub req_cut: bool,

    pub show_grid: bool,
    pub show_minimap: bool,
    pub dark: bool,
    pub show_help: bool,
    pub link_dialog: Option<(String, String)>,
    pub toasts: Vec<(String, Instant)>,
    pub export_hide_ui: bool,
    pub minimap_frozen: Option<Rect>,
    pub cad_frame: Option<CadFrame>,
    /// Point d'accrochage CAO sous le pointeur (monde), affiché par un petit carré.
    pub cad_hint: Option<Pos2>,
    /// Commande Déplacer / Copier / Rotation / Échelle en cours (cad_edit.rs).
    pub edit_cmd: Option<crate::cad_edit::EditCmd>,
    /// Dernier point visé pendant une commande (monde).
    pub edit_pointer: Option<Pos2>,
    /// « Modifier une zone » d'un dessin DWG : id du dessin, cadre en cours (monde).
    pub cad_zone: Option<u64>,
    pub cad_zone_drag: Option<(Pos2, Pos2)>,
    pub ctx: Context,
    pub editing_cell: Option<(u64, usize, usize)>,
    pub cell_select_all: bool,
    pub insert_anchor: Option<Pos2>,
    pub table_cursor: Option<(u64, usize, usize)>,
    pub show_library: bool,
    /// Barre d'outils de gauche affichée (F3).
    pub show_toolbar: bool,
    /// Panneau des propriétés affiché (F4).
    pub show_props: bool,
    /// Mode tactile : commandes de 44 px, poignées agrandies (voir layout.rs).
    pub touch_mode: bool,
    /// Le mode tactile a déjà été proposé automatiquement (premier contact tactile).
    pub touch_auto_done: bool,
    /// Geste à deux doigts en cours : `Some(Some(pivot))` = rotation de la sélection,
    /// `Some(None)` = défilement de l'ardoise.
    pub touch_rotate: Option<Option<Pos2>>,
    /// Format courant de la fenêtre (ordinateur / tablette / téléphone).
    pub form: crate::layout::FormFactor,
    /// Panneau des propriétés replié (tablette / téléphone).
    pub props_collapsed: bool,
    pub library_search: String,
    pub guides: Vec<[Pos2; 2]>,
    pub snap_guides: bool,
    pub snap_hint: Option<(u64, Option<[f32; 2]>)>,
    pub render: Option<crate::render::RenderJob>,
    pub render_white: bool,
    pub output_dialog: Option<OutputDialog>,
    /// Choix des diapositives à importer d'une présentation PowerPoint.
    pub ppt_import: Option<crate::pptx_board::PptImport>,
    /// Fenêtre « Fusionner des calques » : calques cochés, calque de destination.
    pub layer_merge: Option<(Vec<String>, String)>,

    // ---- onglets & accueil
    pub doc_uid: u64,
    pub tabs: Vec<Doc>,
    pub active: usize,
    pub show_start: bool,
    pub start_can_return: bool,
    pub start_search: String,
    pub prev_session: Option<Vec<PrevTab>>,
    pub recovered: Vec<PathBuf>,
    pub recent: Vec<String>,
    pub(crate) index_dirty: bool,
    internal_clip_doc: u64,
    internal_clip_assets: HashMap<u64, Arc<Vec<u8>>>,

    // ---- calques
    pub show_layers: bool,
    pub shot: crate::shot::ShotState,
    pub laser: crate::laser::Laser,
    pub laser_color: Color32,
    /// Mode de la capture : image, texte (OCR) ou vidéo.
    pub shot_mode: crate::shot::ShotMode,
    pub rec: crate::shot::RecState,
    pub rec_mic: bool,
    pub rec_layout: Option<crate::shot::RecLayout>,
    pub layer_drag: Option<(&'static str, Vec<u64>)>,
    pub renaming: Option<(u64, String)>,
    pub inbox_wait: Vec<PathBuf>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            items: Vec::new(),
            next_id: 1,
            assets: HashMap::new(),
            previews: HashMap::new(),
            pending_previews: HashSet::new(),
            missing: HashSet::new(),
            offset: Pos2::ZERO,
            zoom: 1.0,
            need_center: true,
            canvas: Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0)),
            tool: Tool::Select,
            style: Style::default(),
            selection: Vec::new(),
            drag: Drag::None,
            trash_hot: false,
            editing: None,
            edit_focus: false,
            crop_mode: false,
            crop_for: 0,
            hovered: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_tag: None,
            path: None,
            dirty: false,
            session_dirty: false,
            last_autosave: Instant::now(),
            title: String::new(),
            actions: Vec::new(),
            tx,
            rx,
            clipboard: crate::clipboard::Clipboard::new().ok(),
            internal_clip: Vec::new(),
            clip_sig: None,
            paste_count: 0,
            req_paste: false,
            req_paste_text: false,
            req_copy: false,
            pending_open_paths: Vec::new(),
            menu_world: None,
            paste_at: None,
            req_cut: false,
            show_grid: true,
            show_minimap: true,
            dark: false,
            show_help: false,
            link_dialog: None,
            toasts: Vec::new(),
            export_hide_ui: false,
            minimap_frozen: None,
            cad_frame: None,
            cad_hint: None,
            edit_cmd: None,
            edit_pointer: None,
            cad_zone: None,
            cad_zone_drag: None,
            ctx: cc.egui_ctx.clone(),
            editing_cell: None,
            cell_select_all: false,
            insert_anchor: None,
            table_cursor: None,
            show_library: true,
            show_toolbar: true,
            show_props: true,
            touch_mode: crate::layout::touch_default(),
            touch_auto_done: false,
            touch_rotate: None,
            form: crate::layout::FormFactor::Desktop,
            props_collapsed: false,
            library_search: String::new(),
            guides: Vec::new(),
            snap_guides: true,
            snap_hint: None,
            render: None,
            render_white: false,
            output_dialog: None,
            ppt_import: None,
            layer_merge: None,
            doc_uid: 0,
            tabs: vec![Doc::default()],
            active: 0,
            show_start: false,
            start_can_return: false,
            start_search: String::new(),
            prev_session: None,
            recovered: Vec::new(),
            recent: Vec::new(),
            index_dirty: true,
            internal_clip_doc: 0,
            internal_clip_assets: HashMap::new(),
            show_layers: false,
            shot: Default::default(),
            laser: Default::default(),
            laser_color: crate::laser::LASER_COLORS[0],
            shot_mode: Default::default(),
            rec: Default::default(),
            rec_mic: true,
            rec_layout: None,
            layer_drag: None,
            renaming: None,
            inbox_wait: Vec::new(),
        };
        #[cfg(not(target_os = "android"))]
        app.spawn_inbox_watcher();
        app.doc_uid = new_doc_uid();
        app.load_settings();
        app.apply_theme();

        // Session précédente (un fichier par onglet) : proposée sur l'écran d'accueil.
        app.prev_session = app.read_prev_session();

        let args: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).filter(|p| p.exists()).collect();
        let boards: Vec<PathBuf> = args.iter().filter(|p| platform::ext_of(p) == "ardoise").cloned().collect();
        let others: Vec<PathBuf> = args.iter().filter(|p| platform::ext_of(p) != "ardoise").cloned().collect();
        if !boards.is_empty() {
            // Double-clic sur un .ardoise : ouverture directe, sans écran d'accueil.
            app.discard_prev_session();
            for b in boards {
                app.open_in_tab(&b);
            }
            app.pending_open_paths = others;
        } else if !others.is_empty() {
            // « Ouvrir avec » / « Envoyer vers » : ajoutés à la session reprise.
            app.resume_prev_session();
            app.pending_open_paths = others;
        } else {
            app.open_start(false);
        }
        app
    }

    // ------------------------------------------------------------ utilitaires

    pub fn new_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn idx(&self, id: u64) -> Option<usize> {
        self.items.iter().position(|i| i.id == id)
    }

    pub fn item(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn item_mut(&mut self, id: u64) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    pub fn to_screen(&self, p: Pos2) -> Pos2 {
        self.canvas.min + (p - self.offset) * self.zoom
    }

    pub fn to_world(&self, p: Pos2) -> Pos2 {
        self.offset + (p - self.canvas.min) / self.zoom
    }

    pub fn rect_to_screen(&self, r: Rect) -> Rect {
        Rect::from_min_max(self.to_screen(r.min), self.to_screen(r.max))
    }

    pub fn view_world(&self) -> Rect {
        Rect::from_min_max(self.to_world(self.canvas.min), self.to_world(self.canvas.max))
    }

    pub fn ink(&self, c: Color32) -> Color32 {
        if c == INK {
            if self.dark {
                Color32::from_gray(232)
            } else {
                Color32::from_gray(28)
            }
        } else {
            c
        }
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toasts.push((msg.into(), Instant::now()));
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    pub fn zoom_at(&mut self, screen_pos: Pos2, factor: f32) {
        let world = self.to_world(screen_pos);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.offset = world - (screen_pos - self.canvas.min) / self.zoom;
    }

    pub fn center_on(&mut self, world: Pos2) {
        self.offset = world - self.canvas.size() / 2.0 / self.zoom;
    }

    pub fn zoom_to_rect(&mut self, r: Rect, max_zoom: f32) {
        if r.width() <= 0.0 && r.height() <= 0.0 {
            return;
        }
        let margin = 60.0;
        let avail = (self.canvas.size() - vec2(margin * 2.0, margin * 2.0)).max(vec2(50.0, 50.0));
        let z = (avail.x / r.width().max(1.0)).min(avail.y / r.height().max(1.0));
        self.zoom = z.clamp(MIN_ZOOM, max_zoom);
        self.center_on(r.center());
    }

    pub fn content_bounds(&self) -> Option<Rect> {
        let mut it = self.items.iter().filter(|i| !i.hidden);
        let first = it.next()?;
        let mut r = first.aabb();
        for i in it {
            r = r.union(i.aabb());
        }
        Some(r)
    }

    pub fn paste_pos(&self) -> Pos2 {
        match self.ctx.pointer_hover_pos() {
            Some(p) if self.canvas.contains(p) => self.to_world(p),
            _ => self.view_world().center(),
        }
    }

    // ------------------------------------------------------------ historique

    pub fn checkpoint(&mut self) {
        self.undo.push(self.items.clone());
        // ardoises très chargées (plans DWG modifiés) : moins d'étapes gardées en mémoire
        let cap = if self.items.len() > 5000 { 30 } else { 200 };
        while self.undo.len() > cap {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.last_tag = None;
        self.mark_dirty();
    }

    /// Regroupe les modifications successives d'un même type en une seule étape d'annulation.
    pub fn checkpoint_tag(&mut self, tag: &'static str) {
        if let Some((t, when)) = self.last_tag {
            if t == tag && when.elapsed() < Duration::from_millis(1500) {
                self.last_tag = Some((tag, Instant::now()));
                self.mark_dirty();
                return;
            }
        }
        self.checkpoint();
        self.last_tag = Some((tag, Instant::now()));
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
        self.session_dirty = true;
    }

    fn undo(&mut self) {
        self.stop_edit();
        self.table_cursor = None;
        if let Some(prev) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.items, prev));
            self.after_history();
        }
    }

    fn redo(&mut self) {
        self.stop_edit();
        self.table_cursor = None;
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.items, next));
            self.after_history();
        }
    }

    fn after_history(&mut self) {
        self.last_tag = None;
        self.mark_dirty();
        let ids: HashSet<u64> = self.items.iter().map(|i| i.id).collect();
        self.selection.retain(|id| ids.contains(id));
        let files: Vec<(u64, String, u32)> = self
            .items
            .iter()
            .filter_map(|i| match &i.kind {
                Kind::File { path, page, .. } => Some((i.id, path.clone(), *page)),
                _ => None,
            })
            .collect();
        for (id, path, page) in files {
            if !self.previews.contains_key(&id) {
                self.request_preview(id, &path, page);
            }
        }
    }

    // ------------------------------------------------------------ édition de texte

    pub fn start_edit(&mut self, id: u64) {
        if let Some(it) = self.item(id) {
            if it.is_editable_text() && !it.locked {
                self.editing = Some(id);
                self.edit_focus = true;
                self.selection = vec![id];
            }
        }
    }

    pub fn stop_edit(&mut self) {
        self.editing_cell = None;
        if let Some(id) = self.editing.take() {
            if let Some(i) = self.idx(id) {
                if let Kind::Text { text, .. } = &self.items[i].kind {
                    if text.trim().is_empty() {
                        self.items.remove(i);
                        self.selection.retain(|s| *s != id);
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ ajout d'éléments

    pub fn push_item(&mut self, rect: Rect, kind: Kind) -> u64 {
        let id = self.new_id();
        let mut it = Item { id, rect, kind, locked: false, group: None, hidden: false, name: None, rotation: 0.0, text_angle: 0.0, text_upright: false };
        it.refresh_bounds();
        self.items.push(it);
        id
    }

    pub fn add_text_at(&mut self, world: Pos2, edit: bool) -> u64 {
        self.checkpoint();
        let fs = self.style.font_size / self.zoom;
        let w = 320.0 / self.zoom;
        let rect = Rect::from_min_size(world - vec2(4.0, fs * 0.7) / 1.0, vec2(w, fs * 1.6));
        let color = self.style.color;
        let id = self.push_item(rect, Kind::Text { text: String::new(), size: fs, color, bg: Color32::TRANSPARENT, bold: false, italic: false, underline: false, strike: false, align: 0 });
        self.selection = vec![id];
        if edit {
            self.start_edit(id);
        }
        id
    }

    pub fn add_note_at(&mut self, world: Pos2) -> u64 {
        self.checkpoint();
        let s = 220.0 / self.zoom;
        let rect = Rect::from_center_size(world, vec2(s, s));
        let id = self.push_item(
            rect,
            Kind::Note { text: String::new(), size: 18.0 / self.zoom, color: self.style.note_color, shape: self.style.note_shape, bold: false, italic: false, underline: false, strike: false, align: 0 },
        );
        self.start_edit(id);
        id
    }

    pub fn insert_icon(&mut self, glyph: &str, at: Option<Pos2>) {
        self.checkpoint();
        let s = 64.0 / self.zoom;
        let c = at.unwrap_or_else(|| self.view_world().center() + vec2((self.paste_count % 6) as f32 * 14.0, (self.paste_count % 6) as f32 * 14.0) / self.zoom);
        self.paste_count += 1;
        let color = if self.style.color == Color32::WHITE { INK } else { self.style.color };
        let id = self.push_item(Rect::from_center_size(c, vec2(s, s)), Kind::Icon { glyph: glyph.to_string(), color });
        self.selection = vec![id];
        self.tool = Tool::Select;
    }

    pub fn insert_stencil(&mut self, k: ShapeKind, at: Option<Pos2>) {
        self.checkpoint();
        let size = k.default_size() / self.zoom;
        // insertions successives disposées en grille pour ne pas se superposer
        let n = self.paste_count % 24;
        let step = k.default_size().max(vec2(110.0, 90.0)) + vec2(40.0, 50.0);
        let view = self.view_world();
        let anchor = match self.insert_anchor {
            Some(a) if n != 0 && view.contains(a) => a,
            _ => {
                let a = view.center();
                self.insert_anchor = Some(a);
                a
            }
        };
        let c = at.unwrap_or_else(|| anchor + vec2((n % 6) as f32 * step.x - 2.5 * step.x, (n / 6) as f32 * step.y - step.y) / self.zoom);
        self.paste_count += 1;
        let text = match k.label_pos() {
            crate::stencils::LabelPos::Below | crate::stencils::LabelPos::Top => k.label().to_string(),
            _ => String::new(),
        };
        let fs = if k.is_it() { 13.0 } else { 15.0 } / self.zoom;
        let id = self.push_item(
            Rect::from_center_size(c, size),
            Kind::Shape { shape: k, stroke: k.default_stroke(), fill: k.default_fill(), width: 1.5 / self.zoom, dashed: false, text, size: fs, text_color: INK },
        );
        self.selection = vec![id];
        self.tool = Tool::Select;
    }

    pub fn insert_link(&mut self, url: String, title: String, at: Option<Pos2>) {
        let url = normalize_url(&url);
        if url.is_empty() {
            return;
        }
        self.checkpoint();
        let title = if title.trim().is_empty() { domain_of(&url) } else { title };
        let c = at.unwrap_or_else(|| self.view_world().center());
        let rect = Rect::from_center_size(c, vec2(340.0, 76.0) / self.zoom);
        let id = self.push_item(rect, Kind::Link { url, title });
        self.selection = vec![id];
    }

    /// Copier / couper dans un champ de texte (note, texte, tableau, recherche…) :
    /// egui demande la copie via `OutputCommand::CopyText`, mais le presse-papiers intégré
    /// d'eframe est désactivé (on gère le presse-papiers nous-mêmes avec arboard).
    /// Sans ceci, Ctrl+C / Ctrl+X dans un texte en cours d'édition ne copiait rien.
    pub fn flush_text_copy(&mut self) {
        let texts: Vec<String> = self.ctx.output_mut(|o| {
            let mut out = Vec::new();
            o.commands.retain(|c| match c {
                egui::OutputCommand::CopyText(t) => {
                    out.push(t.clone());
                    false
                }
                _ => true,
            });
            out
        });
        if let Some(t) = texts.into_iter().rev().find(|t| !t.is_empty()) {
            self.set_clipboard_text(&t);
        }
    }

    /// Ajoute une image à partir d'octets encodés (png, jpg…).
    pub fn add_image_bytes(&mut self, bytes: Vec<u8>, decoded: Option<ColorImage>, center: Pos2) -> Option<u64> {
        let dims = match &decoded {
            Some(img) => Some(img.size()),
            None => image::ImageReader::new(std::io::Cursor::new(&bytes))
                .with_guessed_format()
                .ok()
                .and_then(|r| r.into_dimensions().ok())
                .map(|(w, h)| [w as usize, h as usize]),
        }?;
        let asset = self.new_id();
        let bytes = Arc::new(bytes);
        let mut a = Asset { bytes: bytes.clone(), tex: None, size: dims, failed: false };
        match decoded {
            Some(img) => a.tex = Some(self.make_texture(asset, img)),
            None => self.spawn_decode(asset, bytes),
        }
        self.assets.insert(asset, a);

        let view = self.view_world();
        let (w, h) = (dims[0].max(1) as f32, dims[1].max(1) as f32);
        // Taille naturelle à l'écran, limitée à 60 % de la vue.
        let mut size = vec2(w, h) / self.zoom / self.ctx.pixels_per_point().max(1.0);
        let lim = (view.width() * 0.6 / size.x).min(view.height() * 0.6 / size.y);
        if lim < 1.0 {
            size *= lim;
        }
        let rect = Rect::from_center_size(center, size);
        let id = self.push_item(
            rect,
            Kind::Image { asset, uv: Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), opacity: 1.0, border: false },
        );
        Some(id)
    }

    pub fn make_texture(&self, asset: u64, img: ColorImage) -> TextureHandle {
        let opts = egui::TextureOptions {
            magnification: egui::TextureFilter::Linear,
            minification: egui::TextureFilter::Linear,
            mipmap_mode: Some(egui::TextureFilter::Linear),
            ..egui::TextureOptions::LINEAR
        };
        self.ctx.load_texture(format!("asset{asset}"), img, opts)
    }

    pub(crate) fn spawn_decode(&self, asset: u64, bytes: Arc<Vec<u8>>) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let doc = self.doc_uid;
        std::thread::spawn(move || {
            let image = decode_image(&bytes, 4096);
            let _ = tx.send(Job::Decoded { doc, asset, image });
            ctx.request_repaint();
        });
    }

    pub fn request_preview(&mut self, item: u64, path: &str, page: u32) {
        if !self.pending_previews.insert((item, page)) {
            return;
        }
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let path = PathBuf::from(path);
        let doc = self.doc_uid;
        std::thread::spawn(move || {
            let exists = path.exists();
            let result = if exists { platform::make_preview(&path, page) } else { Preview::None };
            let _ = tx.send(Job::Preview { doc, item, page, result, exists });
            ctx.request_repaint();
        });
    }

    /// Ajoute des fichiers / images déposés ou collés.
    pub fn add_paths(&mut self, paths: Vec<PathBuf>, at: Pos2) {
        if paths.is_empty() {
            return;
        }
        // Ardoises déposées : chacune s'ouvre dans un onglet.
        let (boards, paths): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| platform::ext_of(p) == "ardoise");
        for b in &boards {
            self.open_in_tab(b);
        }
        // présentations PowerPoint : choix des diapositives
        let (decks, paths): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| crate::pptx::is_pptx_path(p));
        if let Some(d) = decks.first() {
            self.open_pptx_file(d, at);
        }
        if paths.is_empty() {
            return;
        }
        let paths: Vec<PathBuf> = paths.into_iter().map(|p| std::path::absolute(&p).unwrap_or(p)).collect();
        self.checkpoint();
        let mut x = at.x;
        let mut new_sel = Vec::new();
        for p in paths {
            if crate::cad::is_cad_path(&p) {
                self.checkpoint();
                if let Some(id) = self.add_cad_file(&p, pos2(x, at.y)) {
                    let r = self.item(id).unwrap().rect;
                    let shifted = r.translate(vec2(r.width() / 2.0, 0.0) * (x != at.x) as i32 as f32);
                    self.item_mut(id).unwrap().rect = shifted;
                    x += r.width() + 24.0 / self.zoom;
                    new_sel.push(id);
                } else {
                    self.undo.pop();
                }
                continue;
            }
            if platform::is_image_path(&p) {
                if let Ok(bytes) = std::fs::read(&p) {
                    if let Some(id) = self.add_image_bytes(bytes, None, pos2(x, at.y)) {
                        let r = self.item(id).unwrap().rect;
                        let shifted = r.translate(vec2(r.width() / 2.0, 0.0));
                        self.item_mut(id).unwrap().rect = shifted;
                        x += r.width() + 24.0 / self.zoom;
                        new_sel.push(id);
                        continue;
                    }
                }
            }
            let ext = platform::ext_of(&p);
            let size = if ext == "pdf" {
                vec2(240.0, 240.0 * 1.414 + FOOTER)
            } else if p.is_dir() {
                vec2(200.0, 150.0 + FOOTER)
            } else {
                vec2(230.0, 190.0 + FOOTER)
            } / self.zoom;
            let rect = Rect::from_min_size(pos2(x, at.y - size.y / 2.0), size);
            let path = p.to_string_lossy().to_string();
            let id = self.push_item(rect, Kind::File { path: path.clone(), page: 0, pages: 0, auto_size: true });
            self.request_preview(id, &path, 0);
            x += size.x + 24.0 / self.zoom;
            new_sel.push(id);
        }
        self.selection = new_sel;
        self.tool = Tool::Select;
    }

    // ------------------------------------------------------------ presse-papiers

    /// Copie des éléments avec de nouveaux identifiants (groupes et liaisons de flèches conservés).
    pub fn clone_items(&mut self, src: &[Item], d: Vec2) -> Vec<u64> {
        let mut map = HashMap::new();
        let mut gmap = HashMap::new();
        for it in src {
            let nid = self.new_id();
            map.insert(it.id, nid);
            if let Some(g) = it.group {
                if !gmap.contains_key(&g) {
                    let ng = self.new_id();
                    gmap.insert(g, ng);
                }
            }
        }
        let mut out = Vec::new();
        for it in src {
            let mut c = it.clone();
            c.id = map[&it.id];
            c.locked = false;
            c.group = it.group.map(|g| gmap[&g]);
            if let Kind::Arrow { la, lb, .. } = &mut c.kind {
                *la = la.and_then(|l| map.get(&l.id).map(|nid| Link { id: *nid, anchor: l.anchor }));
                *lb = lb.and_then(|l| map.get(&l.id).map(|nid| Link { id: *nid, anchor: l.anchor }));
            }
            c.translate(d);
            let file = match &c.kind {
                Kind::File { path, page, .. } => Some((path.clone(), *page)),
                _ => None,
            };
            out.push(c.id);
            let nid = c.id;
            self.items.push(c);
            if let Some((p, pg)) = file {
                self.request_preview(nid, &p, pg);
            }
        }
        out
    }

    pub fn import_table_from(&mut self, p: &Path, at: Option<Pos2>) {
        match crate::table::import_file(p) {
            Ok(cells) => {
                let n = cells.len();
                let c = at.unwrap_or_else(|| self.view_world().center());
                let id = self.insert_table(cells, c);
                if let (Some(at), Some(it)) = (at, self.item_mut(id)) {
                    let r = it.rect;
                    it.translate(at - r.min);
                }
                self.toast(format!("Tableau importé ({n} lignes)"));
            }
            Err(e) => self.toast(e),
        }
    }

    pub fn copy_selection(&mut self, cut: bool) {
        let items: Vec<Item> = self.items.iter().filter(|i| self.selection.contains(&i.id)).cloned().collect();
        if items.is_empty() {
            return;
        }
        self.internal_clip = items.clone();
        self.internal_clip_doc = self.doc_uid;
        self.internal_clip_assets = items
            .iter()
            .filter_map(|i| match i.kind {
                Kind::Image { asset, .. } | Kind::Cad { asset, .. } => self.assets.get(&asset).map(|a| (asset, a.bytes.clone())),
                _ => None,
            })
            .collect();
        self.paste_count = 0;
        // Copie aussi vers le presse-papiers système (image ou texte).
        let mut sig = None;
        if items.len() == 1 {
            if let Kind::Image { asset, .. } = items[0].kind {
                if let Some(img) = self.asset_rgba(asset) {
                    let (w, h) = (img.width() as usize, img.height() as usize);
                    let raw = img.into_raw();
                    let hash = sample_hash(&raw);
                    if let Some(cb) = &mut self.clipboard {
                        if cb.set_image(crate::clipboard::ImageData { width: w, height: h, bytes: raw.into() }).is_ok() {
                            sig = Some(ClipSig::Image { w, h, hash });
                        }
                    }
                }
            }
        }
        if sig.is_none() {
            let mut texts: Vec<String> = items
                .iter()
                .filter_map(|i| match &i.kind {
                    Kind::Text { text, .. } | Kind::Note { text, .. } => Some(text.clone()),
                    Kind::Shape { text, .. } if !text.is_empty() => Some(text.clone()),
                    Kind::Link { url, .. } => Some(url.clone()),
                    Kind::File { path, .. } => Some(path.clone()),
                    Kind::Table { cells, .. } => Some(crate::table::to_tsv(cells)),
                    _ => None,
                })
                .collect();
            if texts.is_empty() {
                texts.push(format!("[Ardoise : {} élément(s)]", items.len()));
            }
            let s = texts.join("\n");
            if let Some(cb) = &mut self.clipboard {
                let _ = cb.set_text(s.clone());
            }
            sig = Some(ClipSig::Text(s));
        }
        self.clip_sig = sig;
        if cut {
            self.checkpoint();
            let sel = self.selection.clone();
            self.items.retain(|i| !sel.contains(&i.id) || i.locked);
            self.selection.clear();
            self.toast("Coupé");
        } else {
            self.toast(format!("{} élément(s) copié(s)", self.internal_clip.len()));
        }
    }

    pub fn asset_rgba_pub(&self, asset: u64) -> Option<image::RgbaImage> {
        self.asset_rgba(asset)
    }

    /// Textes / notes concernés par un changement de style : celui en cours d'édition, sinon la sélection.
    pub fn text_targets(&self) -> Vec<u64> {
        let mut ids: Vec<u64> = self.editing.into_iter().collect();
        for id in &self.selection {
            if !ids.contains(id) {
                ids.push(*id);
            }
        }
        ids.retain(|id| self.item(*id).is_some_and(|i| i.kind.text_fx().is_some()));
        ids
    }

    /// Change le style (gras, italique…) des textes / notes donnés (annulable).
    pub fn set_text_fx_on(&mut self, ids: &[u64], f: impl Fn(&mut crate::model::TextFx)) {
        if ids.is_empty() {
            return;
        }
        self.checkpoint_tag("textfx");
        for it in self.items.iter_mut().filter(|i| ids.contains(&i.id)) {
            it.kind.set_text_fx(&f);
        }
    }

    /// Écrit du texte dans le presse-papiers système.
    pub fn set_clipboard_text(&mut self, t: &str) {
        if self.clipboard.is_none() {
            self.clipboard = crate::clipboard::Clipboard::new().ok();
        }
        if let Some(cb) = &mut self.clipboard {
            let _ = cb.set_text(t.to_string());
        }
    }

    /// Crée un bloc de texte (largeur adaptée au contenu) ; `at` = coin haut-gauche.
    pub fn insert_text_block(&mut self, text: &str, at: Pos2) -> u64 {
        let id = self.add_text_at(at, false);
        let zoom = self.zoom;
        if let Some(it) = self.item_mut(id) {
            if let Kind::Text { text: t, .. } = &mut it.kind {
                *t = text.to_string();
            }
            let w = (text.lines().map(|l| l.chars().count()).max().unwrap_or(10) as f32 * 0.55 * 20.0).clamp(120.0, 600.0);
            it.rect.set_width(w / zoom);
        }
        id
    }

    fn asset_rgba(&self, asset: u64) -> Option<image::RgbaImage> {
        let a = self.assets.get(&asset)?;
        image::load_from_memory(&a.bytes).ok().map(|i| i.to_rgba8())
    }

    fn clipboard_is_internal(&mut self) -> bool {
        let Some(sig) = &self.clip_sig else { return false };
        let Some(cb) = &mut self.clipboard else { return true };
        match sig {
            ClipSig::Text(s) => cb.get_text().map(|t| t.replace("\r\n", "\n") == s.replace("\r\n", "\n")).unwrap_or(false),
            ClipSig::Image { w, h, hash } => match cb.get_image() {
                Ok(img) => img.width == *w && img.height == *h && sample_hash(&img.bytes) == *hash,
                Err(_) => false,
            },
        }
    }

    pub fn paste(&mut self, text_only: bool) {
        let at = self.paste_at.take().unwrap_or_else(|| self.paste_pos());
        if !text_only && !self.internal_clip.is_empty() && self.clipboard_is_internal() {
            self.paste_internal(at);
            return;
        }
        if self.clipboard.is_none() {
            self.clipboard = crate::clipboard::Clipboard::new().ok();
        }
        if self.clipboard.is_none() {
            self.toast("Presse-papiers indisponible");
            return;
        }
        // Formes copiées depuis PowerPoint (Windows) : éléments modifiables plutôt qu'une image
        if !text_only {
            if let Some(bytes) = platform::clipboard_office_shapes() {
                if self.paste_office_shapes(&bytes, at) {
                    return;
                }
            }
        }
        let Some(cb) = self.clipboard.as_mut() else { return };
        // Cellules Excel (texte tabulé) : priorité au tableau modifiable plutôt qu'à l'image
        if let Ok(t) = cb.get_text() {
            let cursor = self.table_cursor.filter(|(tid, _, _)| self.selection == [*tid]).map(|(tid, _, _)| tid);
            if crate::table::looks_like_table(&t) {
                let cells = crate::table::parse_delimited(&t, '\t');
                match cursor {
                    Some(tid) => self.paste_into_table(tid, cells),
                    None => {
                        let n = cells.len();
                        self.insert_table(cells, at);
                        self.toast(format!("Tableau collé ({n} lignes) — double-cliquez une cellule pour la modifier"));
                    }
                }
                return;
            }
            if let Some(tid) = cursor {
                self.paste_into_table(tid, vec![vec![t.trim_end().to_string()]]);
                return;
            }
        }
        let Some(cb) = self.clipboard.as_mut() else { return };
        if !text_only {
            if let Ok(img) = cb.get_image() {
                let (w, h) = (img.width, img.height);
                let raw = img.bytes.into_owned();
                let color = ColorImage::from_rgba_unmultiplied([w, h], &raw);
                let mut png = Vec::new();
                if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, raw) {
                    let _ = buf.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png);
                }
                if !png.is_empty() {
                    self.checkpoint();
                    if let Some(id) = self.add_image_bytes(png, Some(color), at) {
                        self.selection = vec![id];
                        self.tool = Tool::Select;
                        self.toast("Image collée");
                    }
                    return;
                }
            }
            if let Ok(files) = cb.get().file_list() {
                if !files.is_empty() {
                    self.add_paths(files, at);
                    return;
                }
            }
        }
        if let Ok(text) = cb.get_text() {
            let t = text.replace("\r\n", "\n");
            let trimmed = t.trim();
            if trimmed.is_empty() {
                return;
            }
            let single_line = !trimmed.contains('\n');
            if single_line && looks_like_url(trimmed) {
                self.insert_link(trimmed.to_string(), String::new(), Some(at));
                self.toast("Lien ajouté");
                return;
            }
            let unq = trimmed.trim_matches('"');
            if single_line && !text_only && unq.len() > 2 && Path::new(unq).exists() {
                self.add_paths(vec![PathBuf::from(unq)], at);
                return;
            }
            self.insert_text_block(trimmed, at);
            self.toast("Texte collé");
            return;
        }
        if !self.internal_clip.is_empty() {
            self.paste_internal(at);
        }
    }

    fn paste_internal(&mut self, at: Pos2) {
        self.checkpoint();
        let mut bounds = self.internal_clip[0].rect;
        for i in &self.internal_clip {
            bounds = bounds.union(i.rect);
        }
        let mut d = at - bounds.center();
        self.paste_count += 1;
        if self.view_world().contains(bounds.center()) && self.paste_count == 1 && !self.canvas.contains(self.ctx.pointer_hover_pos().unwrap_or_default()) {
            d = vec2(20.0, 20.0) / self.zoom;
        }
        let mut clip = self.internal_clip.clone();
        if self.internal_clip_doc != self.doc_uid {
            // Collage depuis un autre onglet : les images doivent suivre.
            let mut remap: HashMap<u64, u64> = HashMap::new();
            for it in clip.iter_mut() {
                let is_cad = matches!(it.kind, Kind::Cad { .. });
                if let Kind::Image { asset, .. } | Kind::Cad { asset, .. } = &mut it.kind {
                    let old = *asset;
                    let new = match remap.get(&old) {
                        Some(n) => *n,
                        None => {
                            let Some(bytes) = self.internal_clip_assets.get(&old).cloned() else { continue };
                            let n = self.new_id();
                            if is_cad {
                                self.assets.insert(n, Asset { bytes, tex: None, size: [1, 1], failed: true });
                                remap.insert(old, n);
                                *asset = n;
                                continue;
                            }
                            let size = image::ImageReader::new(std::io::Cursor::new(bytes.as_slice()))
                                .with_guessed_format()
                                .ok()
                                .and_then(|r| r.into_dimensions().ok())
                                .map(|(w, h)| [w as usize, h as usize])
                                .unwrap_or([1, 1]);
                            self.spawn_decode(n, bytes.clone());
                            self.assets.insert(n, Asset { bytes, tex: None, size, failed: false });
                            remap.insert(old, n);
                            n
                        }
                    };
                    *asset = new;
                }
            }
        }
        self.selection = self.clone_items(&clip, d);
    }

    // ------------------------------------------------------------ fichiers .ardoise

    /// Ancienne session unique (versions précédentes, un seul onglet).
    pub fn legacy_session_path() -> PathBuf {
        platform::data_dir().join("session.ardoise")
    }

    pub(crate) fn board_file(&self) -> BoardFile {
        BoardFile {
            version: 1,
            items: self.items.clone(),
            next_id: self.next_id,
            offset: self.offset,
            zoom: self.zoom,
            source_path: self.path.as_ref().map(|p| p.to_string_lossy().to_string()),
            dirty: self.dirty,
            cad_frame: self.cad_frame.clone(),
        }
    }

    pub(crate) fn asset_bytes(&self) -> HashMap<u64, Arc<Vec<u8>>> {
        self.assets.iter().map(|(k, v)| (*k, v.bytes.clone())).collect()
    }

    pub fn install_board(&mut self, lb: LoadedBoard) {
        self.items = lb.file.items;
        self.next_id = lb.file.next_id.max(self.items.iter().map(|i| i.id).max().unwrap_or(0) + 1);
        for (k, _) in &lb.assets {
            self.next_id = self.next_id.max(k + 1);
        }
        self.offset = lb.file.offset;
        self.zoom = lb.file.zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        self.need_center = false;
        self.path = lb.file.source_path.map(PathBuf::from);
        self.cad_frame = lb.file.cad_frame;
        self.assets.clear();
        self.previews.clear();
        self.pending_previews.clear();
        self.missing.clear();
        let cad_assets: HashSet<u64> = self.items.iter().filter_map(|i| if let Kind::Cad { asset, .. } = i.kind { Some(asset) } else { None }).collect();
        for (id, bytes) in lb.assets {
            if cad_assets.contains(&id) {
                // dessin DWG / DXF : converti à l'affichage (cad.rs), pas une image
                self.assets.insert(id, Asset { bytes, tex: None, size: [1, 1], failed: true });
                continue;
            }
            let size = image::ImageReader::new(std::io::Cursor::new(bytes.as_slice()))
                .with_guessed_format()
                .ok()
                .and_then(|r| r.into_dimensions().ok())
                .map(|(w, h)| [w as usize, h as usize])
                .unwrap_or([1, 1]);
            self.spawn_decode(id, bytes.clone());
            self.assets.insert(id, Asset { bytes, tex: None, size, failed: false });
        }
        let files: Vec<(u64, String, u32)> = self
            .items
            .iter()
            .filter_map(|i| match &i.kind {
                Kind::File { path, page, .. } => Some((i.id, path.clone(), *page)),
                _ => None,
            })
            .collect();
        for (id, p, page) in files {
            self.request_preview(id, &p, page);
        }
        self.selection.clear();
        self.undo.clear();
        self.redo.clear();
        self.editing = None;
        self.drag = Drag::None;
        self.dirty = lb.file.dirty;
    }

    pub fn open_board(&mut self, p: &Path) -> bool {
        match load_board(p) {
            Ok(mut lb) => {
                lb.file.dirty = false;
                self.install_board(lb);
                self.path = Some(p.to_path_buf());
                self.session_dirty = true;
                self.add_recent(p);
                self.toast(format!("Ouvert : {}", platform::file_name(&p.to_string_lossy())));
                true
            }
            Err(e) => {
                self.toast(e);
                false
            }
        }
    }

    pub(crate) fn save_to(&mut self, p: PathBuf) -> bool {
        let p = if platform::ext_of(&p) != "ardoise" { p.with_extension("ardoise") } else { p };
        self.path = Some(p.clone());
        let mut file = self.board_file();
        file.dirty = false;
        match save_board(&p, &file, &self.asset_bytes()) {
            Ok(()) => {
                self.dirty = false;
                self.session_dirty = true;
                self.toast(format!("Enregistré : {}", platform::file_name(&p.to_string_lossy())));
                self.add_recent(&p);
                true
            }
            Err(e) => {
                self.toast(e);
                false
            }
        }
    }

    /// Enregistre l'onglet actif (Enregistrer, ou Enregistrer sous s'il n'a pas de fichier).
    /// Renvoie faux si l'utilisateur annule.
    pub(crate) fn save_active(&mut self) -> bool {
        self.stop_edit();
        match self.path.clone() {
            Some(p) => self.save_to(p),
            None => {
                let name = "Mon ardoise.ardoise".to_string();
                match platform::save_dialog("Enregistrer l'ardoise", &name, ("Ardoise", &["ardoise"])) {
                    Some(p) => self.save_to(p),
                    None => false,
                }
            }
        }
    }

    /// Copie de travail de l'onglet actif, en arrière-plan.
    pub(crate) fn save_doc_async(&mut self) {
        self.last_autosave = Instant::now();
        self.session_dirty = false;
        if self.is_pristine() {
            return;
        }
        let file = self.board_file();
        let assets = self.asset_bytes();
        let tx = self.tx.clone();
        let path = Self::tab_session_path(self.doc_uid);
        std::thread::spawn(move || {
            let r = save_board(&path, &file, &assets);
            let _ = tx.send(Job::Saved(r));
        });
    }

    fn autosave(&mut self) {
        if self.prev_session.is_none() && self.index_dirty {
            self.write_session_index();
        }
        // Android peut fermer l'appli à tout moment une fois en arrière-plan :
        // dès qu'elle perd le focus, on enregistre la copie de travail tout de suite.
        #[cfg(target_os = "android")]
        if self.session_dirty && self.ctx.input(|i| i.viewport().focused == Some(false)) {
            self.save_doc_async();
            return;
        }
        if self.session_dirty && self.last_autosave.elapsed() > Duration::from_secs(15) && matches!(self.drag, Drag::None) {
            self.save_doc_async();
        }
    }

    /// Surveille le dossier où une deuxième instance dépose ses fichiers.
    #[cfg_attr(target_os = "android", allow(dead_code))]
    fn spawn_inbox_watcher(&self) {
        let dir = inbox_dir();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let _ = std::fs::remove_file(e.path()); // restes d'une session précédente
            }
        }
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(350));
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if platform::ext_of(&p) != "txt" {
                    continue;
                }
                let text = std::fs::read_to_string(&p).unwrap_or_default();
                let _ = std::fs::remove_file(&p);
                let paths: Vec<PathBuf> = text.lines().map(str::trim).filter(|l| !l.is_empty()).map(PathBuf::from).collect();
                let _ = tx.send(Job::Inbox(paths));
                ctx.request_repaint();
            }
        });
    }

    // ------------------------------------------------------------ réglages

    fn settings_path() -> PathBuf {
        platform::data_dir().join("reglages.json")
    }

    fn load_settings(&mut self) {
        if let Ok(s) = std::fs::read_to_string(Self::settings_path()) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                self.dark = v["dark"].as_bool().unwrap_or(false);
                self.show_grid = v["grid"].as_bool().unwrap_or(true);
                self.show_minimap = v["minimap"].as_bool().unwrap_or(true);
                self.show_layers = v["layers"].as_bool().unwrap_or(false);
                self.show_library = v["library"].as_bool().unwrap_or(true);
                self.show_toolbar = v["toolbar"].as_bool().unwrap_or(true);
                self.show_props = v["props"].as_bool().unwrap_or(true);
                self.touch_mode = v["touch"].as_bool().unwrap_or(crate::layout::touch_default());
                self.touch_auto_done = v["touch_auto"].as_bool().unwrap_or(false);
                self.recent = v["recent"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
            }
        }
        // Android : pas de sélecteur de fichiers, on liste aussi les ardoises du dossier « Ardoise ».
        #[cfg(target_os = "android")]
        for p in platform::list_boards() {
            let s = p.to_string_lossy().to_string();
            if !self.recent.contains(&s) {
                self.recent.push(s);
            }
        }
    }

    pub fn save_settings(&self) {
        let v = serde_json::json!({ "dark": self.dark, "grid": self.show_grid, "minimap": self.show_minimap, "layers": self.show_layers, "library": self.show_library, "toolbar": self.show_toolbar, "props": self.show_props, "touch": self.touch_mode, "touch_auto": self.touch_auto_done, "recent": self.recent });
        let _ = std::fs::write(Self::settings_path(), v.to_string());
    }

    pub(crate) fn add_recent(&mut self, p: &Path) {
        let s = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().to_string();
        self.recent.retain(|r| !r.eq_ignore_ascii_case(&s));
        self.recent.insert(0, s);
        self.recent.truncate(20);
        self.save_settings();
    }

    /// Plein écran sur l'écran où se trouve la fenêtre (les autres écrans restent libres).
    pub fn toggle_fullscreen(&self) {
        let on = self.ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!on));
    }

    pub fn apply_theme(&self) {
        let mut v = if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.selection.bg_fill = ACCENT.gamma_multiply(0.55);
        v.hyperlink_color = ACCENT;
        // Texte secondaire lisible : au moins 4,5:1 sur le fond des panneaux (WCAG AA).
        v.weak_text_color = Some(if self.dark { Color32::from_gray(160) } else { Color32::from_gray(100) });
        self.ctx.set_visuals(v);
        crate::layout::apply_density(&self.ctx, self.touch_mode);
    }

    // ------------------------------------------------------------ boucle

    pub fn process_jobs(&mut self) {
        while let Ok(job) = self.rx.try_recv() {
            // Résultat destiné à un autre onglet : on l'active le temps de l'appliquer.
            let target = match &job {
                Job::Decoded { doc, .. } | Job::Preview { doc, .. } => Some(*doc),
                _ => None,
            };
            match target {
                Some(d) if d != self.doc_uid => {
                    if let Some(j) = self.tabs.iter().position(|t| t.uid == d) {
                        self.with_tab(j, |app| app.apply_job(job));
                    }
                }
                _ => self.apply_job(job),
            }
        }
    }

    fn apply_job(&mut self, job: Job) {
        {
            match job {
                Job::Decoded { asset, image, .. } => {
                    let tex = image.map(|img| self.make_texture(asset, img));
                    if let Some(a) = self.assets.get_mut(&asset) {
                        a.failed = tex.is_none();
                        if let Some(t) = &tex {
                            let s = t.size();
                            if a.size == [1, 1] {
                                a.size = s;
                            }
                        }
                        a.tex = tex;
                    }
                }
                Job::Preview { item, page, result, exists, .. } => {
                    self.pending_previews.remove(&(item, page));
                    if exists {
                        self.missing.remove(&item);
                    } else {
                        self.missing.insert(item);
                    }
                    let tex = match result {
                        Preview::Image { w, h, rgba, pages, premultiplied } => {
                            let img = if premultiplied {
                                ColorImage::from_rgba_premultiplied([w, h], &rgba)
                            } else {
                                ColorImage::from_rgba_unmultiplied([w, h], &rgba)
                            };
                            let tex = self.ctx.load_texture(
                                format!("preview{item}"),
                                img,
                                egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR },
                            );
                            if let Some(it) = self.item_mut(item) {
                                let w_world = it.rect.width();
                                if let Kind::File { pages: p, auto_size, path, .. } = &mut it.kind {
                                    if pages > 0 {
                                        *p = pages;
                                    }
                                    let is_pdf = path.to_lowercase().ends_with(".pdf");
                                    if *auto_size && is_pdf {
                                        *auto_size = false;
                                        let ratio = (h as f32 / w as f32).clamp(0.3, 2.0);
                                        let inner = w_world - 2.0 * 6.0 * (w_world / 240.0);
                                        it.rect.set_height(inner * ratio + FOOTER * (w_world / 240.0) + 12.0 * (w_world / 240.0));
                                    }
                                }
                            }
                            PreviewTex::Image { tex, size: vec2(w as f32, h as f32) }
                        }
                        Preview::Text(s) => PreviewTex::Text(s),
                        Preview::None => PreviewTex::None,
                    };
                    // N'écrase pas un aperçu existant si la page demandée n'est plus d'actualité.
                    let current_page = self.item(item).and_then(|i| match &i.kind {
                        Kind::File { page, .. } => Some(*page),
                        _ => None,
                    });
                    if current_page == Some(page) || !self.previews.contains_key(&item) {
                        self.previews.insert(item, tex);
                    }
                }
                Job::Screenshot(img) => self.on_screenshot(img),
                Job::ScreenGrab(res) => self.on_screen_grab(res),
                Job::Ocr { doc, at, res } => self.on_ocr(doc, at, res),
                Job::RecDone(res) => self.on_rec_done(res),
                Job::Printed(r) => match r {
                    Ok(None) => self.toast("Document envoyé à l'imprimante"),
                    Ok(Some(w)) => self.toast(format!("Document envoyé à l'imprimante. {w}")),
                    Err(e) => self.toast(format!("Impression impossible : {e}")),
                },
                Job::Saved(r) => {
                    if let Err(e) = r {
                        self.toast(format!("Sauvegarde automatique impossible : {e}"));
                    }
                }
                Job::Inbox(paths) => {
                    self.inbox_wait.extend(paths);
                    if self.inbox_wait.is_empty() {
                        self.inbox_wait.push(PathBuf::new()); // simple réveil de la fenêtre
                    }
                }
            }
        }
    }

    pub fn update_title(&mut self) {
        let name = self.tab_title(self.active);
        let t = if self.show_start && !self.start_can_return {
            "Ardoise".to_string()
        } else {
            format!("{}{} — Ardoise", if self.dirty && self.path.is_some() { "● " } else { "" }, name)
        };
        if t != self.title {
            self.title = t.clone();
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Title(t));
        }
    }

    pub fn housekeeping(&mut self) {
        self.flush_text_copy();
        self.autosave();
        self.update_title();
        self.toasts.retain(|(_, t)| t.elapsed() < Duration::from_millis(2600));
        if !self.toasts.is_empty() {
            self.ctx.request_repaint_after(Duration::from_millis(200));
        }
        self.ctx.request_repaint_after(Duration::from_secs(5));
        if !self.inbox_wait.is_empty() && self.render.is_none() {
            let paths: Vec<PathBuf> = std::mem::take(&mut self.inbox_wait).into_iter().filter(|p| !p.as_os_str().is_empty()).collect();
            let (boards, others): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| platform::ext_of(p) == "ardoise");
            if (!boards.is_empty() || !others.is_empty()) && self.show_start {
                self.close_start();
            }
            for b in &boards {
                self.open_in_tab(b);
            }
            self.pending_open_paths.extend(others);
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            self.ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        }
        if !self.pending_open_paths.is_empty() && !self.show_start {
            let paths = std::mem::take(&mut self.pending_open_paths);
            let c = self.view_world().center();
            self.add_paths(paths, c);
        }
    }

    // ------------------------------------------------------------ actions

    pub fn run_actions(&mut self) {
        let actions = std::mem::take(&mut self.actions);
        for a in actions {
            self.run_action(a);
        }
    }

    pub fn run_action(&mut self, a: Action) {
        match a {
            Action::New | Action::NewTab => {
                self.new_tab();
                self.close_start();
            }
            Action::Open => {
                if let Some(p) = platform::pick_board() {
                    self.open_in_tab(&p);
                    self.close_start();
                }
            }
            Action::Save => {
                self.save_active();
            }
            Action::SaveAs => {
                self.stop_edit();
                let name = self.path.as_ref().map(|p| platform::file_name(&p.to_string_lossy())).unwrap_or_else(|| "Mon ardoise.ardoise".into());
                if let Some(p) = platform::save_dialog("Enregistrer l'ardoise", &name, ("Ardoise", &["ardoise"])) {
                    self.save_to(p);
                }
            }
            Action::CloseTab(i) => {
                self.close_tab(i);
            }
            Action::NextTab => {
                let n = self.tabs.len();
                self.switch_tab((self.active + 1) % n);
            }
            Action::PrevTab => {
                let n = self.tabs.len();
                self.switch_tab((self.active + n - 1) % n);
            }
            Action::ShowStart => self.open_start(true),
            Action::Forward => self.layer_step(true),
            Action::Backward => self.layer_step(false),
            Action::ToggleHide => {
                if self.selection.is_empty() {
                    return;
                }
                self.checkpoint();
                let sel = self.selection.clone();
                let hide = !self.items.iter().filter(|i| sel.contains(&i.id)).all(|i| i.hidden);
                for it in self.items.iter_mut().filter(|i| sel.contains(&i.id)) {
                    it.hidden = hide;
                }
                self.toast(if hide { "Masqué (F7 : panneau Calques pour le réafficher)" } else { "Affiché" });
            }
            Action::ShowAll => {
                let n = self.items.iter().filter(|i| i.hidden).count();
                if n == 0 {
                    self.toast("Aucun élément masqué");
                    return;
                }
                self.checkpoint();
                for it in self.items.iter_mut() {
                    it.hidden = false;
                }
                self.toast(format!("{n} élément(s) réaffiché(s)"));
            }
            Action::ToggleLayers => {
                self.show_layers = !self.show_layers;
                self.save_settings();
            }
            Action::ExportPng => {
                self.stop_edit();
                self.output_dialog = Some(OutputDialog::new(false, if self.selection.len() > 1 { 1 } else { 0 }, !self.dark, true));
            }
            Action::Print => {
                self.stop_edit();
                let mut d = OutputDialog::new(true, if self.selection.len() > 1 { 1 } else { 0 }, true, true);
                self.init_print(&mut d);
                self.output_dialog = Some(d);
            }
            Action::Group => {
                if self.selection.len() < 2 {
                    return;
                }
                self.checkpoint();
                let gid = self.new_id();
                let sel = self.selection.clone();
                for it in self.items.iter_mut().filter(|i| sel.contains(&i.id)) {
                    it.group = Some(gid);
                }
                self.toast(format!("{} éléments groupés", sel.len()));
            }
            Action::Ungroup => {
                let sel = self.selection.clone();
                if !self.items.iter().any(|i| sel.contains(&i.id) && i.group.is_some()) {
                    return;
                }
                self.checkpoint();
                for it in self.items.iter_mut().filter(|i| sel.contains(&i.id)) {
                    it.group = None;
                }
                self.toast("Groupe dissocié");
            }
            Action::InsertTable => {
                let c = self.view_world().center();
                let mut cells = vec![vec![String::new(); 3]; 4];
                cells[0] = vec!["Colonne 1".into(), "Colonne 2".into(), "Colonne 3".into()];
                let id = self.insert_table(cells, c);
                if let Some(it) = self.item_mut(id) {
                    if let Kind::Table { col_w, size, .. } = &mut it.kind {
                        for w in col_w.iter_mut() {
                            *w = *size * 9.0;
                        }
                    }
                    it.refresh_bounds();
                }
                self.start_cell_edit(id, 1, 0);
            }
            Action::ImportTable => {
                if let Some(p) = platform::pick_spreadsheet() {
                    self.import_table_from(&p, None);
                }
            }
            Action::TableFromFile(id) => {
                if let Some(Kind::File { path, .. }) = self.item(id).map(|i| i.kind.clone()) {
                    let r = self.item(id).map(|i| i.rect).unwrap();
                    self.import_table_from(Path::new(&path), Some(pos2(r.right() + 30.0 / self.zoom, r.top())));
                }
            }
            Action::Table(id, op) => self.table_op(id, op),
            Action::CopyTableTsv(id) => {
                if let Some(Kind::Table { cells, .. }) = self.item(id).map(|i| i.kind.clone()) {
                    let tsv = crate::table::to_tsv(&cells);
                    if let Some(cb) = &mut self.clipboard {
                        let _ = cb.set_text(tsv.clone());
                    }
                    self.clip_sig = Some(ClipSig::Text(tsv));
                    self.internal_clip = self.item(id).cloned().into_iter().collect();
                    self.toast("Tableau copié : collez-le dans Excel");
                }
            }
            Action::Detach(id) => {
                self.checkpoint();
                if let Some(it) = self.item_mut(id) {
                    if let Kind::Arrow { la, lb, .. } = &mut it.kind {
                        *la = None;
                        *lb = None;
                    }
                }
            }
            Action::Undo => self.undo(),
            Action::Redo => self.redo(),
            Action::Cut => self.copy_selection(true),
            Action::Copy => self.copy_selection(false),
            Action::Paste => self.paste(false),
            Action::PasteText => self.paste(true),
            Action::Duplicate => {
                if self.selection.is_empty() {
                    return;
                }
                self.checkpoint();
                let d = vec2(24.0, 24.0) / self.zoom;
                let src: Vec<Item> = self.items.iter().filter(|i| self.selection.contains(&i.id)).cloned().collect();
                self.selection = self.clone_items(&src, d);
            }
            Action::Delete => {
                let sel: Vec<u64> = self.selection.clone();
                if sel.is_empty() {
                    return;
                }
                self.stop_edit();
                self.checkpoint();
                let before = self.items.len();
                self.items.retain(|i| !sel.contains(&i.id) || i.locked);
                if self.items.len() == before {
                    self.undo.pop();
                    self.toast("Élément verrouillé");
                }
                self.selection.retain(|id| self.items.iter().any(|i| i.id == *id));
            }
            Action::SelectAll => {
                self.stop_edit();
                self.selection = self.items.iter().filter(|i| !i.hidden).map(|i| i.id).collect();
            }
            Action::BringFront | Action::SendBack => {
                if self.selection.is_empty() {
                    return;
                }
                self.checkpoint();
                let sel = self.selection.clone();
                let (mut picked, rest): (Vec<Item>, Vec<Item>) = std::mem::take(&mut self.items).into_iter().partition(|i| sel.contains(&i.id));
                if a == Action::BringFront {
                    self.items = rest;
                    self.items.append(&mut picked);
                } else {
                    self.items = picked;
                    self.items.extend(rest);
                }
            }
            Action::ToggleLock => {
                if self.selection.is_empty() {
                    return;
                }
                self.checkpoint();
                let sel = self.selection.clone();
                let lock = !self.items.iter().filter(|i| sel.contains(&i.id)).all(|i| i.locked);
                for it in self.items.iter_mut().filter(|i| sel.contains(&i.id)) {
                    it.locked = lock;
                }
                self.toast(if lock { "Verrouillé" } else { "Déverrouillé" });
            }
            Action::ScreenCapture => self.start_screenshot(),
            Action::RecordBoard => self.start_board_recording(),
            Action::ToggleTextFx(k) => {
                let ids = self.text_targets();
                let cur = ids.first().and_then(|id| self.item(*id)).and_then(|i| i.kind.text_fx()).unwrap_or_default();
                let on = !match k {
                    0 => cur.bold,
                    1 => cur.italic,
                    2 => cur.underline,
                    _ => cur.strike,
                };
                self.set_text_fx_on(&ids, |fx| match k {
                    0 => fx.bold = on,
                    1 => fx.italic = on,
                    2 => fx.underline = on,
                    _ => fx.strike = on,
                });
            }
            Action::OcrImage(id) => self.ocr_image(id),
            Action::InsertImage => {
                let files = platform::pick_files("Insérer des images", true);
                let c = self.view_world().center();
                self.add_paths(files, c);
            }
            Action::InsertCad => {
                let files = platform::pick_cad();
                let c = self.view_world().center();
                self.add_paths(files, c);
            }
            Action::InsertPptx => {
                if let Some(f) = platform::pick_pptx() {
                    let c = self.view_world().center();
                    self.open_pptx_file(&f, c);
                }
            }
            Action::InsertPptxIndex(k) => {
                if let Some(f) = platform::list_pptx_files().into_iter().nth(k) {
                    let c = self.view_world().center();
                    self.open_pptx_file(&f, c);
                }
            }
            Action::InsertCadIndex(k) => {
                if let Some(f) = platform::list_cad_files().into_iter().nth(k) {
                    let c = self.view_world().center();
                    self.add_paths(vec![f], c);
                }
            }
            Action::MergeLayers => {
                if self.all_layer_names().len() < 2 {
                    self.toast("Il faut au moins deux calques (insérez un dessin DWG).");
                } else {
                    self.layer_merge = Some((vec![], String::new()));
                }
            }
            Action::ExportCad => {
                self.stop_edit();
                let only_sel = self.selection.len() > 1;
                let base = self
                    .items
                    .iter()
                    .find_map(|i| if let Kind::Cad { name, .. } = &i.kind { Some(name.clone()) } else { None })
                    .map(|n| n.rsplit_once('.').map(|(a, _)| a.to_string()).unwrap_or(n))
                    .unwrap_or_else(|| "ardoise".into());
                if let Some(path) = platform::save_dialog("Exporter en DWG / DXF", &format!("{base}-ardoise.dwg"), ("Dessin DWG / DXF", &["dwg", "dxf"])) {
                    self.export_cad(&path, only_sel);
                }
            }
            Action::ExplodeCad(id) => self.explode_cad(id, None),
            Action::CadZone(id) => {
                self.cad_zone = Some(id);
                self.cad_zone_drag = None;
            }
            Action::EditCmd(op) => self.start_edit_cmd(op),
            Action::InsertFile => {
                let files = platform::pick_files("Insérer des fichiers", false);
                let c = self.view_world().center();
                self.add_paths(files, c);
            }
            Action::InsertLink => self.link_dialog = Some((String::new(), String::new())),
            Action::ZoomFit => {
                let target = if !self.selection.is_empty() {
                    let mut r: Option<Rect> = None;
                    for it in self.items.iter().filter(|i| self.selection.contains(&i.id)) {
                        r = Some(r.map_or(it.rect, |r| r.union(it.rect)));
                    }
                    r
                } else {
                    self.content_bounds()
                };
                match target {
                    Some(b) => self.zoom_to_rect(b, 2.0),
                    None => {
                        self.zoom = 1.0;
                        self.center_on(Pos2::ZERO);
                    }
                }
            }
            Action::Zoom100 => {
                let c = self.canvas.center();
                self.zoom_at(c, 1.0 / self.zoom);
            }
            Action::ZoomIn => {
                let c = self.canvas.center();
                self.zoom_at(c, 1.25);
            }
            Action::ZoomOut => {
                let c = self.canvas.center();
                self.zoom_at(c, 0.8);
            }
            Action::OpenItem(id) => match self.item(id).map(|i| i.kind.clone()) {
                Some(Kind::File { path, .. }) => {
                    if Path::new(&path).exists() {
                        platform::open_path(&path)
                    } else {
                        self.toast("Fichier introuvable")
                    }
                }
                Some(Kind::Link { url, .. }) => platform::open_path(&url),
                _ => {}
            },
            Action::RevealItem(id) => {
                if let Some(Kind::File { path, .. }) = self.item(id).map(|i| &i.kind) {
                    platform::reveal_in_explorer(path);
                }
            }
            Action::CopyImage(id) => {
                let sel = std::mem::replace(&mut self.selection, vec![id]);
                self.copy_selection(false);
                self.selection = sel;
            }
            Action::SaveImageAs(id) => {
                if let Some(Kind::Image { asset, .. }) = self.item(id).map(|i| i.kind.clone()) {
                    if let Some(a) = self.assets.get(&asset) {
                        let ext = image::guess_format(&a.bytes).ok().and_then(|f| f.extensions_str().first().copied()).unwrap_or("png");
                        let bytes = a.bytes.clone();
                        if let Some(p) = platform::save_dialog("Enregistrer l'image", &format!("image.{ext}"), ("Image", &[ext])) {
                            match std::fs::write(&p, bytes.as_slice()) {
                                Ok(()) => self.toast("Image enregistrée"),
                                Err(e) => self.toast(format!("Erreur : {e}")),
                            }
                        }
                    }
                }
            }
            Action::RotateImage(id) => {
                let Some(Kind::Image { asset, uv, .. }) = self.item(id).map(|i| i.kind.clone()) else { return };
                let Some(rgba) = self.asset_rgba(asset) else { return };
                let rotated = image::imageops::rotate90(&rgba);
                let mut png = Vec::new();
                if rotated.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).is_err() {
                    return;
                }
                self.checkpoint();
                let new_asset = self.new_id();
                let (w, h) = (rotated.width() as usize, rotated.height() as usize);
                let ci = ColorImage::from_rgba_unmultiplied([w, h], rotated.as_raw());
                let tex = self.make_texture(new_asset, ci);
                self.assets.insert(new_asset, Asset { bytes: Arc::new(png), tex: Some(tex), size: [w, h], failed: false });
                if let Some(it) = self.item_mut(id) {
                    let c = it.rect.center();
                    it.rect = Rect::from_center_size(c, vec2(it.rect.height(), it.rect.width()));
                    // rotation de 90° horaire du rognage
                    let new_uv = Rect::from_min_max(pos2(1.0 - uv.max.y, uv.min.x), pos2(1.0 - uv.min.y, uv.max.x));
                    if let Kind::Image { asset, uv, .. } = &mut it.kind {
                        *asset = new_asset;
                        *uv = new_uv;
                    }
                }
            }
            Action::ImageRealSize(id) => {
                let Some(Kind::Image { asset, uv, .. }) = self.item(id).map(|i| i.kind.clone()) else { return };
                let Some(a) = self.assets.get(&asset) else { return };
                let s = vec2(a.size[0] as f32 * uv.width(), a.size[1] as f32 * uv.height()) / self.ctx.pixels_per_point();
                self.checkpoint();
                let z = self.zoom;
                if let Some(it) = self.item_mut(id) {
                    let c = it.rect.center();
                    it.rect = Rect::from_center_size(c, s / z);
                }
            }
            Action::ResetCrop(id) => {
                let Some(it) = self.item(id).cloned() else { return };
                if let Kind::Image { uv, .. } = it.kind {
                    self.checkpoint();
                    let full_w = it.rect.width() / uv.width();
                    let full_h = it.rect.height() / uv.height();
                    let min = pos2(it.rect.min.x - uv.min.x * full_w, it.rect.min.y - uv.min.y * full_h);
                    if let Some(it) = self.item_mut(id) {
                        it.rect = Rect::from_min_size(min, vec2(full_w, full_h));
                        if let Kind::Image { uv, .. } = &mut it.kind {
                            *uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                        }
                    }
                }
            }
            Action::Page(id, delta) => {
                let Some(Kind::File { path, page, pages, .. }) = self.item(id).map(|i| i.kind.clone()) else { return };
                if pages <= 1 {
                    return;
                }
                let np = (page as i64 + delta as i64).clamp(0, pages as i64 - 1) as u32;
                if np != page {
                    self.checkpoint_tag("page");
                    if let Some(it) = self.item_mut(id) {
                        if let Kind::File { page, .. } = &mut it.kind {
                            *page = np;
                        }
                    }
                    self.request_preview(id, &path, np);
                }
            }
            Action::RefreshPreview(id) => {
                if let Some(Kind::File { path, page, .. }) = self.item(id).map(|i| i.kind.clone()) {
                    self.pending_previews.remove(&(id, page));
                    self.request_preview(id, &path, page);
                }
            }
            Action::EditItem(id) => self.start_edit(id),
            Action::FocusItem(id) => {
                if let Some(r) = self.item(id).map(|i| i.rect) {
                    self.zoom_to_rect(r, 4.0);
                }
            }
        }
    }
}

// ------------------------------------------------------------ fonctions libres

pub fn inbox_dir() -> PathBuf {
    let d = platform::data_dir().join("inbox");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Une seule fenêtre Ardoise : si elle est déjà ouverte, on lui confie les fichiers
/// passés en argument et on renvoie `None` (cette instance doit s'arrêter).
/// Sinon renvoie le verrou, à garder jusqu'à la fin du programme.
#[cfg(not(target_os = "android"))]
pub fn single_instance() -> Option<Option<std::fs::File>> {
    let lock_path = platform::data_dir().join("instance.lock");
    let Ok(f) = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(&lock_path) else {
        return Some(None);
    };
    match f.try_lock() {
        Ok(()) => Some(Some(f)),
        Err(std::fs::TryLockError::WouldBlock) => {
            let lines: Vec<String> = std::env::args()
                .skip(1)
                .map(|a| std::path::absolute(&a).map(|p| p.to_string_lossy().to_string()).unwrap_or(a))
                .collect();
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
            let dir = inbox_dir();
            let tmp = dir.join(format!("{stamp}-{}.tmp", std::process::id()));
            if std::fs::write(&tmp, lines.join("\n")).is_ok() && std::fs::rename(&tmp, tmp.with_extension("txt")).is_ok() {
                None
            } else {
                Some(None) // dépôt impossible : on ouvre quand même une fenêtre
            }
        }
        Err(_) => Some(None),
    }
}

/// Identifiant unique d'onglet (sert aussi de nom au fichier de session).
pub fn new_doc_uid() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_micros() as u64).unwrap_or(1);
    (t << 6) ^ N.fetch_add(1, Ordering::Relaxed) | 1
}

pub fn decode_image(bytes: &[u8], max: u32) -> Option<ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width() > max || img.height() > max { img.resize(max, max, image::imageops::FilterType::Triangle) } else { img };
    let rgba = img.to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

fn sample_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 1469598103934665603;
    let step = (bytes.len() / 4096).max(1);
    let mut i = 0;
    while i < bytes.len() {
        h ^= bytes[i] as u64;
        h = h.wrapping_mul(1099511628211);
        i += step;
    }
    h ^ bytes.len() as u64
}

pub fn looks_like_url(s: &str) -> bool {
    let l = s.to_lowercase();
    !s.contains(' ')
        && (l.starts_with("http://") || l.starts_with("https://") || l.starts_with("www.") || l.starts_with("ftp://") || l.starts_with("mailto:"))
}

pub fn normalize_url(s: &str) -> String {
    let s = s.trim();
    if s.is_empty() {
        return String::new();
    }
    if s.to_lowercase().starts_with("www.") {
        format!("https://{s}")
    } else {
        s.to_string()
    }
}

pub fn domain_of(url: &str) -> String {
    let s = url.split("://").nth(1).unwrap_or(url);
    let s = s.split('/').next().unwrap_or(s);
    s.trim_start_matches("www.").to_string()
}
