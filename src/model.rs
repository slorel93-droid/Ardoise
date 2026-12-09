//! Modèle de données de l'ardoise + (dé)sérialisation dans un fichier .ardoise (zip).

use egui::{pos2, Color32, Pos2, Rect, Vec2};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;

/// Couleur « encre » : s'adapte au thème (noir en clair, blanc en sombre).
pub const INK: Color32 = Color32::from_rgba_premultiplied(1, 2, 3, 255);

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum ShapeKind {
    Rect, RoundRect, Ellipse, Diamond, Triangle, RightTriangle, Hexagon, Octagon, Pentagon, Parallelogram,
    Trapezoid, Star, Cross, Cloud, Callout, Cylinder, Cube, Note, Container,
    Terminator, Document, MultiDocument, PredefinedProcess, ManualInput, ManualOperation, Delay, Display,
    InternalStorage, OffPage, Card,
    ArrowRight, ArrowLeft, ArrowUp, ArrowDown, ArrowDouble, Chevron,
    Actor, ClassBox, Package,
    Server, Tower, Rack, Desktop, Monitor, Laptop, Tablet, Smartphone, Printer, Firewall, Router, Switch,
    WifiAp, Internet, NetCloud, Database, Storage, User, Users, Lock, Key, Shield, Mail, FileDoc, Folder,
    Gear, Vm, Containers, LoadBalancer, Camera, DeskPhone, Building, Certificate, Warning, Terminal, Code,
    Chart, Clock, Antenna, Ups,
    // hydraulique (ajoutées en fin d'énumération : les fichiers existants restent lisibles)
    Pump, GateValve, CheckValve, BallValve, ThreeWayValve, ButterflyValve, ReliefValve, PressureReducer,
    Tank, ExpansionVessel, HeatExchanger, Filter, PressureGauge, FlowMeter, Boiler, Radiator, Pipe, PipeTee,
    PipeElbow, Compressor, Fan, Faucet, Motor,
    // ingénierie
    Spring, Bearing, Actuator, PinSupport, FixedSupport, Earth, Resistor, Capacitor, Battery, ElecSwitch,
    Lamp, Diode, Sensor, Transformer, Gearbox, IBeam,
}

/// Forme d'une note autocollante.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum NoteShape {
    /// Carré avec coin plié (forme historique)
    #[default]
    Square,
    Rounded,
    Circle,
    Bubble,
    Pinned,
}

impl NoteShape {
    pub const ALL: [NoteShape; 5] = [NoteShape::Square, NoteShape::Rounded, NoteShape::Circle, NoteShape::Bubble, NoteShape::Pinned];

    pub fn label(self) -> &'static str {
        match self {
            NoteShape::Square => "Carrée",
            NoteShape::Rounded => "Arrondie",
            NoteShape::Circle => "Ronde",
            NoteShape::Bubble => "Bulle",
            NoteShape::Pinned => "Punaise",
        }
    }

    /// Marge intérieure du texte (unités ardoise) : plus grande dans un rond,
    /// pour que le texte reste dans le cercle.
    pub fn pad(self, r: Rect) -> f32 {
        let m = r.width().min(r.height());
        match self {
            NoteShape::Circle => m * 0.16,
            NoteShape::Pinned => m * 0.09,
            _ => m * 0.065,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum Route {
    #[default]
    Straight,
    Elbow,
    Curve,
}

/// Accroche d'une extrémité de flèche à un élément.
/// `anchor` = point fixe relatif (0..1) dans le rectangle ; `None` = accroche flottante (bord le plus proche).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Link {
    pub id: u64,
    pub anchor: Option<[f32; 2]>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Head {
    None,
    Arrow,
    Dot,
}

/// Style d'un texte (s'applique à tout le texte de l'élément).
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct TextFx {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// 0 = gauche, 1 = centré, 2 = droite
    pub align: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Kind {
    Image {
        asset: u64,
        uv: Rect,
        opacity: f32,
        border: bool,
    },
    Text {
        text: String,
        size: f32,
        color: Color32,
        bg: Color32,
        bold: bool,
        #[serde(default)]
        italic: bool,
        #[serde(default)]
        underline: bool,
        #[serde(default)]
        strike: bool,
        /// 0 = gauche, 1 = centré, 2 = droite
        #[serde(default)]
        align: u8,
    },
    Note {
        text: String,
        size: f32,
        color: Color32,
        /// Forme du papier (carré, arrondi, rond, bulle, punaise). Absent des anciens fichiers.
        #[serde(default)]
        shape: NoteShape,
        #[serde(default)]
        bold: bool,
        #[serde(default)]
        italic: bool,
        #[serde(default)]
        underline: bool,
        #[serde(default)]
        strike: bool,
        #[serde(default)]
        align: u8,
    },
    Shape {
        shape: ShapeKind,
        stroke: Color32,
        fill: Color32,
        width: f32,
        dashed: bool,
        text: String,
        size: f32,
        text_color: Color32,
    },
    Arrow {
        a: Pos2,
        b: Pos2,
        color: Color32,
        width: f32,
        start: Head,
        end: Head,
        dashed: bool,
        #[serde(default)]
        route: Route,
        #[serde(default)]
        la: Option<Link>,
        #[serde(default)]
        lb: Option<Link>,
        /// Normales de sortie calculées pour les extrémités accrochées.
        #[serde(default)]
        na: Option<[f32; 2]>,
        #[serde(default)]
        nb: Option<[f32; 2]>,
        /// Cote (mesure) : la ligne affiche sa longueur réelle.
        #[serde(default)]
        dim: Option<Dim>,
    },
    Pen {
        points: Vec<Pos2>,
        color: Color32,
        width: f32,
    },
    Icon {
        glyph: String,
        color: Color32,
    },
    File {
        path: String,
        page: u32,
        pages: u32,
        #[serde(default = "yes")]
        auto_size: bool,
    },
    Link {
        url: String,
        title: String,
    },
    Table {
        cells: Vec<Vec<String>>,
        col_w: Vec<f32>,
        row_h: Vec<f32>,
        size: f32,
        header: bool,
        stripes: bool,
        accent: Color32,
    },
    /// Dessin DWG / DXF. Le fichier d'origine est dans les ressources (`asset`) ;
    /// `rect` = emprise du dessin sur l'ardoise (proportions conservées).
    Cad {
        asset: u64,
        /// Empreinte du fichier (clé du cache de conversion, voir cad.rs).
        key: u64,
        /// Nom du fichier d'origine.
        name: String,
        /// Taille de l'emprise en unités du dessin.
        size: [f32; 2],
        /// Unité du dessin (« mm », « m »…).
        unit: String,
        /// Calques masqués (noms).
        hidden_layers: Vec<String>,
        /// Tout dessiner à l'encre (noir / blanc) au lieu des couleurs d'origine.
        mono: bool,
        /// Épaisseur des traits à l'écran (px).
        line_px: f32,
        /// Primitives (indices triés de la conversion) devenues des éléments modifiables
        /// de l'ardoise par « Modifier une zone » : elles ne sont plus dessinées ici.
        #[serde(default)]
        edited: Vec<u32>,
        /// Calques fusionnés : (calque d'origine, calque de destination).
        #[serde(default)]
        merged: Vec<(String, String)>,
    },
}

/// Repère CAO de l'ardoise, gardé quand un dessin est décomposé en éléments :
/// point de l'ardoise `w` → dessin : x = origin.x + (w.x − at.x)·scale, y = origin.y − (w.y − at.y)·scale.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CadFrame {
    pub origin: [f64; 2],
    pub at: [f32; 2],
    pub scale: f64,
    pub unit: String,
}

/// Cote : longueur mesurée entre `a` et `b` d'une flèche / ligne.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Dim {
    /// Dessin CAO de référence : son échelle donne la longueur réelle.
    pub cad: Option<u64>,
    /// Unités réelles par unité d'ardoise (utilisé sans dessin de référence).
    pub scale: f32,
    pub unit: String,
    /// Décimales affichées.
    pub decimals: u8,
    /// Taille du texte (unités ardoise).
    pub size: f32,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    pub rect: Rect,
    pub kind: Kind,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub group: Option<u64>,
    /// Calque masqué (ni affiché, ni cliquable, ni exporté).
    #[serde(default)]
    pub hidden: bool,
    /// Nom donné dans le panneau des calques (sinon nom automatique).
    #[serde(default)]
    pub name: Option<String>,
    /// Rotation autour du centre de `rect`, en radians (sens horaire à l'écran).
    /// `rect` reste le rectangle « droit » de l'élément. Les éléments faits de points
    /// (flèches, traits) ne l'utilisent pas : leurs points sont tournés directement.
    #[serde(default)]
    pub rotation: f32,
    /// Rotation du texte d'une forme ou d'une note, en plus de celle de l'élément.
    #[serde(default)]
    pub text_angle: f32,
    /// Texte toujours horizontal, quelle que soit la rotation de l'élément.
    #[serde(default)]
    pub text_upright: bool,
}

/// Ramène un angle dans ]-π, π].
pub fn norm_angle(a: f32) -> f32 {
    let t = std::f32::consts::TAU;
    let mut a = a % t;
    if a > std::f32::consts::PI {
        a -= t;
    } else if a <= -std::f32::consts::PI {
        a += t;
    }
    a
}

/// Tourne `p` de `a` radians autour de `c`.
pub fn rotate_point(p: Pos2, c: Pos2, a: f32) -> Pos2 {
    if a == 0.0 {
        return p;
    }
    let (sn, cs) = a.sin_cos();
    let d = p - c;
    pos2(c.x + d.x * cs - d.y * sn, c.y + d.x * sn + d.y * cs)
}

impl Item {
    /// L'élément tourne-t-il comme un bloc (rotation stockée) ? Sinon ses points sont tournés.
    /// Rotation à appliquer au texte par rapport à l'élément.
    pub fn text_turn(&self) -> f32 {
        if self.text_upright {
            -self.rotation
        } else {
            self.text_angle
        }
    }

    /// Élément qui porte un texte (forme, note) : rotation du texte proposée.
    pub fn has_inner_text(&self) -> bool {
        matches!(self.kind, Kind::Shape { .. } | Kind::Note { .. })
    }

    pub fn rotates_as_box(&self) -> bool {
        !matches!(self.kind, Kind::Arrow { .. } | Kind::Pen { .. })
    }

    /// Point de l'ardoise → repère de l'élément non tourné.
    pub fn to_local(&self, w: Pos2) -> Pos2 {
        rotate_point(w, self.rect.center(), -self.rotation)
    }

    /// Repère de l'élément non tourné → point de l'ardoise.
    pub fn to_world(&self, p: Pos2) -> Pos2 {
        rotate_point(p, self.rect.center(), self.rotation)
    }

    /// Coins du rectangle tourné (haut-gauche, haut-droit, bas-droit, bas-gauche).
    pub fn corners(&self) -> [Pos2; 4] {
        let r = self.rect;
        [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].map(|p| self.to_world(p))
    }

    /// Rectangle englobant réel (rotation comprise).
    pub fn aabb(&self) -> Rect {
        if self.rotation == 0.0 {
            return self.rect;
        }
        let c = self.corners();
        let mut r = Rect::from_min_max(c[0], c[0]);
        for p in &c[1..] {
            r.extend_with(*p);
        }
        r
    }

    /// Tourne l'élément de `delta` radians autour de `pivot`.
    pub fn rotate_about(&mut self, pivot: Pos2, delta: f32) {
        if self.rotates_as_box() {
            let c = self.rect.center();
            let nc = rotate_point(c, pivot, delta);
            self.rect = self.rect.translate(nc - c);
            self.rotation = norm_angle(self.rotation + delta);
            return;
        }
        match &mut self.kind {
            Kind::Arrow { a, b, .. } => {
                *a = rotate_point(*a, pivot, delta);
                *b = rotate_point(*b, pivot, delta);
            }
            Kind::Pen { points, .. } => {
                for p in points.iter_mut() {
                    *p = rotate_point(*p, pivot, delta);
                }
            }
            _ => {}
        }
        self.refresh_bounds();
    }

    pub fn kind_name(&self) -> &'static str {
        match &self.kind {
            Kind::Image { .. } => "Image",
            Kind::Text { .. } => "Texte",
            Kind::Note { .. } => "Note",
            Kind::Shape { .. } => "Forme",
            Kind::Arrow { dim: Some(_), .. } => "Cote",
            Kind::Arrow { start, end, .. } => {
                if *start == Head::None && *end == Head::None {
                    "Ligne"
                } else {
                    "Flèche"
                }
            }
            Kind::Pen { .. } => "Dessin",
            Kind::Icon { .. } => "Pictogramme",
            Kind::File { .. } => "Fichier",
            Kind::Link { .. } => "Lien",
            Kind::Table { .. } => "Tableau",
            Kind::Cad { .. } => "Dessin DWG",
        }
    }

    /// Recalcule le rectangle englobant des éléments définis par des points.
    pub fn refresh_bounds(&mut self) {
        match &self.kind {
            Kind::Arrow { width, .. } => {
                let path = arrow_path(&self.kind);
                let mut r = Rect::from_min_max(path[0], path[0]);
                for p in &path {
                    r.extend_with(*p);
                }
                let pad = match &self.kind {
                    Kind::Arrow { dim: Some(d), .. } => d.size * 1.8,
                    _ => 0.0,
                };
                self.rect = r.expand(width.max(2.0) * 2.0 + pad);
            }
            Kind::Table { col_w, row_h, .. } => {
                let w: f32 = col_w.iter().sum();
                let h: f32 = row_h.iter().sum();
                self.rect = Rect::from_min_size(self.rect.min, Vec2::new(w.max(1.0), h.max(1.0)));
            }
            Kind::Pen { points, width, .. } => {
                if let Some(first) = points.first() {
                    let mut r = Rect::from_min_max(*first, *first);
                    for p in points {
                        r.extend_with(*p);
                    }
                    self.rect = r.expand(width / 2.0 + 1.0);
                }
            }
            _ => {}
        }
    }

    pub fn translate(&mut self, d: Vec2) {
        self.rect = self.rect.translate(d);
        match &mut self.kind {
            Kind::Arrow { a, b, .. } => {
                *a += d;
                *b += d;
            }
            Kind::Pen { points, .. } => {
                for p in points.iter_mut() {
                    *p += d;
                }
            }
            _ => {}
        }
    }

    /// Redimensionne l'élément vers `new_rect` (en partant de l'état `orig`).
    pub fn resize_from(&mut self, orig: &Item, new_rect: Rect) {
        self.rect = new_rect;
        if let (Kind::Table { col_w, .. }, Kind::Table { col_w: ocw, .. }) = (&mut self.kind, &orig.kind) {
            let s = new_rect.width() / orig.rect.width().max(0.001);
            for (c, o) in col_w.iter_mut().zip(ocw.iter()) {
                *c = o * s;
            }
        }
        if let (Kind::Pen { points, .. }, Kind::Pen { points: op, .. }) = (&mut self.kind, &orig.kind) {
            let or = orig.rect;
            let sx = new_rect.width() / or.width().max(0.001);
            let sy = new_rect.height() / or.height().max(0.001);
            for (p, o) in points.iter_mut().zip(op.iter()) {
                *p = pos2(new_rect.min.x + (o.x - or.min.x) * sx, new_rect.min.y + (o.y - or.min.y) * sy);
            }
        }
    }

    pub fn text_mut(&mut self) -> Option<&mut String> {
        match &mut self.kind {
            Kind::Text { text, .. } | Kind::Note { text, .. } | Kind::Shape { text, .. } => Some(text),
            Kind::Link { title, .. } => Some(title),
            _ => None,
        }
    }

    /// Peut recevoir une extrémité de connecteur.
    pub fn linkable(&self) -> bool {
        // un dessin DWG n'accroche pas les flèches : on dessine DEDANS (accrochage à ses points)
        !matches!(self.kind, Kind::Arrow { .. } | Kind::Pen { .. } | Kind::Cad { .. })
    }

    /// Mise à l'échelle affine de `from` vers `to` (redimensionnement d'une sélection multiple).
    pub fn scaled(orig: &Item, from: Rect, to: Rect) -> Item {
        let sx = to.width() / from.width().max(0.001);
        let sy = to.height() / from.height().max(0.001);
        let s = (sx * sy).sqrt();
        let m = |p: Pos2| pos2(to.min.x + (p.x - from.min.x) * sx, to.min.y + (p.y - from.min.y) * sy);
        let mut it = orig.clone();
        it.rect = Rect::from_min_max(m(orig.rect.min), m(orig.rect.max));
        match &mut it.kind {
            Kind::Arrow { a, b, width, dim, .. } => {
                *a = m(*a);
                *b = m(*b);
                *width *= s;
                if let Some(d) = dim {
                    d.size *= s;
                    // la longueur réelle ne change pas avec le zoom de la sélection
                    if d.cad.is_none() {
                        d.scale /= s.max(1e-6);
                    }
                }
            }
            Kind::Pen { points, width, .. } => {
                for p in points.iter_mut() {
                    *p = m(*p);
                }
                *width *= s;
            }
            Kind::Text { size, .. } | Kind::Note { size, .. } => *size *= s,
            Kind::Shape { size, width, .. } => {
                *size *= s;
                *width *= s;
            }
            Kind::Icon { .. } => {
                let c = it.rect.center();
                let d = it.rect.width().min(it.rect.height());
                it.rect = Rect::from_center_size(c, Vec2::splat(d));
            }
            Kind::Table { col_w, row_h, size, .. } => {
                for c in col_w.iter_mut() {
                    *c *= sx;
                }
                for r in row_h.iter_mut() {
                    *r *= s;
                }
                *size *= s;
            }
            _ => {}
        }
        it.refresh_bounds();
        it
    }

    /// Nom affiché dans le panneau des calques.
    pub fn display_name(&self) -> String {
        if let Some(n) = self.name.as_ref().filter(|n| !n.trim().is_empty()) {
            return n.clone();
        }
        let short = |t: &str| {
            let line = t.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
            let mut s: String = line.chars().take(28).collect();
            if line.chars().count() > 28 {
                s.push('…');
            }
            s
        };
        let detail = match &self.kind {
            Kind::Text { text, .. } | Kind::Note { text, .. } => short(text),
            Kind::Shape { text, shape, .. } => {
                let t = short(text);
                if t.is_empty() { shape.label().to_string() } else { t }
            }
            Kind::File { path, .. } => crate::platform::file_name(path),
            Kind::Link { title, url } => if title.is_empty() { url.clone() } else { short(title) },
            Kind::Icon { glyph, .. } => glyph.clone(),
            Kind::Table { cells, .. } => format!("{} × {}", cells.len(), cells.first().map(|r| r.len()).unwrap_or(0)),
            Kind::Cad { name, .. } => name.clone(),
            _ => String::new(),
        };
        if detail.is_empty() { self.kind_name().to_string() } else { detail }
    }

    /// Petit symbole du type d'élément (panneau des calques).
    pub fn kind_glyph(&self) -> String {
        match &self.kind {
            Kind::Image { .. } => "🖼".into(),
            Kind::Text { .. } => "T".into(),
            Kind::Note { .. } => "📝".into(),
            Kind::Shape { .. } => "◻".into(),
            Kind::Arrow { .. } => "➡".into(),
            Kind::Pen { .. } => "✏".into(),
            Kind::Icon { glyph, .. } => glyph.clone(),
            Kind::File { .. } => "📄".into(),
            Kind::Link { .. } => "🔗".into(),
            Kind::Table { .. } => "▦".into(),
            Kind::Cad { .. } => "📐".into(),
        }
    }

    pub fn is_editable_text(&self) -> bool {
        matches!(self.kind, Kind::Text { .. } | Kind::Note { .. } | Kind::Shape { .. })
    }
}

#[derive(Serialize, Deserialize)]
pub struct BoardFile {
    pub version: u32,
    pub items: Vec<Item>,
    pub next_id: u64,
    pub offset: Pos2,
    pub zoom: f32,
    #[serde(default)]
    pub source_path: Option<String>,
    /// Modifications non enregistrées dans `source_path` (copies de session).
    #[serde(default)]
    pub dirty: bool,
    /// Repère CAO (dessin DWG décomposé), pour l'export DWG / DXF.
    #[serde(default)]
    pub cad_frame: Option<CadFrame>,
}

pub struct LoadedBoard {
    pub file: BoardFile,
    pub assets: HashMap<u64, Arc<Vec<u8>>>,
}

pub fn save_board(path: &Path, file: &BoardFile, assets: &HashMap<u64, Arc<Vec<u8>>>) -> Result<(), String> {
    // Écriture atomique : fichier temporaire puis renommage.
    let tmp = path.with_extension("ardoise.tmp");
    {
        let f = std::fs::File::create(&tmp).map_err(|e| format!("Impossible de créer le fichier : {e}"))?;
        let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(f));
        let deflate = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        zip.start_file("board.json", deflate).map_err(|e| e.to_string())?;
        let json = serde_json::to_vec(file).map_err(|e| e.to_string())?;
        zip.write_all(&json).map_err(|e| e.to_string())?;

        let mut used = std::collections::HashSet::new();
        for it in &file.items {
            if let Kind::Image { asset, .. } | Kind::Cad { asset, .. } = it.kind {
                used.insert(asset);
            }
        }
        for id in used {
            if let Some(bytes) = assets.get(&id) {
                zip.start_file(format!("assets/{id}.bin"), stored).map_err(|e| e.to_string())?;
                zip.write_all(bytes).map_err(|e| e.to_string())?;
            }
        }
        zip.finish().map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("Impossible d'enregistrer : {e}"))?;
    Ok(())
}

/// Lit seulement la description (board.json) d'une ardoise, sans les images.
pub fn peek_board(path: &Path) -> Option<BoardFile> {
    let f = std::fs::File::open(path).ok()?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(f)).ok()?;
    let mut json = Vec::new();
    zip.by_name("board.json").ok()?.read_to_end(&mut json).ok()?;
    serde_json::from_slice(&json).ok()
}

pub fn load_board(path: &Path) -> Result<LoadedBoard, String> {
    let f = std::fs::File::open(path).map_err(|e| format!("Impossible d'ouvrir le fichier : {e}"))?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|_| "Ce fichier n'est pas une ardoise valide.".to_string())?;
    let mut json = Vec::new();
    zip.by_name("board.json")
        .map_err(|_| "Ce fichier n'est pas une ardoise valide.".to_string())?
        .read_to_end(&mut json)
        .map_err(|e| e.to_string())?;
    let file: BoardFile = serde_json::from_slice(&json).map_err(|e| format!("Fichier endommagé : {e}"))?;
    let mut assets = HashMap::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().map(|n| n.to_string()).unwrap_or_default();
        if let Some(rest) = name.strip_prefix("assets/") {
            if let Some(id) = rest.strip_suffix(".bin").and_then(|s| s.parse::<u64>().ok()) {
                let mut buf = Vec::new();
                entry.read_to_end(&mut buf).map_err(|e| e.to_string())?;
                assets.insert(id, Arc::new(buf));
            }
        }
    }
    Ok(LoadedBoard { file, assets })
}

// ---------------------------------------------------------------- tracés de connecteurs

fn dominant(v: Vec2) -> Vec2 {
    if v.x.abs() >= v.y.abs() {
        Vec2::new(v.x.signum(), 0.0)
    } else {
        Vec2::new(0.0, v.y.signum())
    }
}

/// Normale sortante d'une extrémité : côté de l'ancre, sinon axe dominant vers l'autre extrémité.
pub fn end_normal(anchor: Option<[f32; 2]>, from: Pos2, to: Pos2) -> Vec2 {
    if let Some([x, y]) = anchor {
        let d = [(x, Vec2::new(-1.0, 0.0)), (1.0 - x, Vec2::new(1.0, 0.0)), (y, Vec2::new(0.0, -1.0)), (1.0 - y, Vec2::new(0.0, 1.0))];
        let best = d.iter().min_by(|a, b| a.0.partial_cmp(&b.0).unwrap()).unwrap();
        if best.0 < 0.2 {
            return best.1;
        }
    }
    let v = to - from;
    if v.length_sq() < 1e-6 {
        return Vec2::new(1.0, 0.0);
    }
    dominant(v)
}

/// Points du tracé d'une flèche (droite, coudée ou courbe).
pub fn arrow_path(kind: &Kind) -> Vec<Pos2> {
    let Kind::Arrow { a, b, route, la, lb, na: cna, nb: cnb, .. } = kind else { return vec![] };
    let (a, b) = (*a, *b);
    let norm_a = |a: Pos2, b: Pos2| cna.map(|v| Vec2::new(v[0], v[1])).unwrap_or_else(|| end_normal(la.and_then(|l| l.anchor), a, b));
    let norm_b = |a: Pos2, b: Pos2| cnb.map(|v| Vec2::new(v[0], v[1])).unwrap_or_else(|| end_normal(lb.and_then(|l| l.anchor), b, a));
    match route {
        Route::Straight => vec![a, b],
        Route::Elbow => {
            let na = norm_a(a, b);
            let nb = norm_b(a, b);
            let ha = na.y == 0.0;
            let hb = nb.y == 0.0;
            let mut v = vec![a];
            let gap = 18.0f32.min((b - a).length() / 3.0);
            match (ha, hb) {
                (true, true) => {
                    let mut mx = (a.x + b.x) / 2.0;
                    if (mx - a.x) * na.x < gap {
                        mx = a.x + na.x * gap;
                    }
                    v.push(pos2(mx, a.y));
                    v.push(pos2(mx, b.y));
                }
                (false, false) => {
                    let mut my = (a.y + b.y) / 2.0;
                    if (my - a.y) * na.y < gap {
                        my = a.y + na.y * gap;
                    }
                    v.push(pos2(a.x, my));
                    v.push(pos2(b.x, my));
                }
                (true, false) => v.push(pos2(b.x, a.y)),
                (false, true) => v.push(pos2(a.x, b.y)),
            }
            v.push(b);
            v.dedup_by(|p, q| p.distance(*q) < 0.01);
            v
        }
        Route::Curve => {
            let na = norm_a(a, b);
            let nb = norm_b(a, b);
            let k = ((b - a).length() * 0.4).max(20.0);
            let (c1, c2) = (a + na * k, b + nb * k);
            (0..=28)
                .map(|i| {
                    let t = i as f32 / 28.0;
                    let u = 1.0 - t;
                    let p = a.to_vec2() * (u * u * u) + c1.to_vec2() * (3.0 * u * u * t) + c2.to_vec2() * (3.0 * u * t * t) + b.to_vec2() * (t * t * t);
                    p.to_pos2()
                })
                .collect()
        }
    }
}

impl Kind {
    /// Style du texte (gras, italique, souligné, barré, alignement) des textes et notes.
    pub fn text_fx(&self) -> Option<TextFx> {
        match self {
            Kind::Text { bold, italic, underline, strike, align, .. } | Kind::Note { bold, italic, underline, strike, align, .. } => {
                Some(TextFx { bold: *bold, italic: *italic, underline: *underline, strike: *strike, align: *align })
            }
            _ => None,
        }
    }

    pub fn set_text_fx(&mut self, f: impl FnOnce(&mut TextFx)) {
        if let Some(mut fx) = self.text_fx() {
            f(&mut fx);
            if let Kind::Text { bold, italic, underline, strike, align, .. } | Kind::Note { bold, italic, underline, strike, align, .. } = self {
                (*bold, *italic, *underline, *strike, *align) = (fx.bold, fx.italic, fx.underline, fx.strike, fx.align);
            }
        }
    }
}
