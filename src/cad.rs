//! Dessins CAO (DWG / DXF) sur l'ardoise.
//!
//! Lecture et écriture avec la bibliothèque `acadrust` (100 % Rust, licence MPL-2.0) :
//! aucun logiciel à installer, même sur tablette.
//!
//! - Le fichier d'origine est gardé tel quel dans les ressources de l'ardoise
//!   (comme une image) ; l'élément `Kind::Cad` n'en garde que la clé.
//! - À l'ouverture, le dessin est converti une fois en primitives simples
//!   (polylignes, cercles, textes) dans un repère local : x vers la droite,
//!   y vers le BAS (comme l'ardoise), origine au coin haut-gauche de l'emprise.
//!   Ce résultat est mis en cache (`drawing`) et partagé entre onglets.
//! - L'export repart du fichier d'origine et y ajoute les annotations de
//!   l'ardoise sur des calques « ARDOISE… » : rien du dessin d'origine n'est perdu.

use acadrust::entities::{EntityType, LwPolyline};
use acadrust::types::{Color as AcColor, Vector3};
use acadrust::CadDocument;
use egui::{pos2, vec2, Color32, Pos2, Rect, Vec2};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// Nombre maximal de primitives gardées (gros plans : on reste fluide).
const MAX_PRIMS: usize = 400_000;

pub struct CadLayer {
    pub name: String,
    /// `None` = couleur 7 (noir / blanc selon le fond) → encre de l'ardoise.
    pub color: Option<Color32>,
    /// Calque éteint ou gelé dans le fichier d'origine.
    pub off: bool,
}

pub enum Shape {
    Poly { pts: Vec<Pos2>, closed: bool },
    Circle { c: Pos2, r: f32 },
    /// Texte : `p` = point d'insertion, `align` = (0 gauche/1 centre/2 droite, 0 bas/1 milieu/2 haut).
    Text { p: Pos2, h: f32, rot: f32, text: String, align: (u8, u8) },
}

pub struct Prim {
    pub layer: u16,
    pub color: Option<Color32>,
    pub shape: Shape,
    pub bbox: Rect,
}

/// Dessin converti, en unités du dessin, repère local (voir l'en-tête du module).
pub struct CadDrawing {
    pub layers: Vec<CadLayer>,
    pub prims: Vec<Prim>,
    /// Points d'accrochage : extrémités, milieux, centres, quadrants.
    pub snaps: Vec<(Pos2, u16)>,
    /// Taille de l'emprise (unités du dessin).
    pub size: Vec2,
    /// Coordonnées du dessin du coin haut-gauche (x min, y max).
    pub origin: [f64; 2],
    /// Unité du dessin (« mm », « m »…), vide si non précisée.
    pub units: String,
    pub truncated: bool,
}

// ---------------------------------------------------------------- cache partagé

pub enum Entry {
    Loading,
    Ready(Arc<CadDrawing>),
    Failed(String),
}

fn cache() -> &'static Mutex<HashMap<u64, Entry>> {
    static C: OnceLock<Mutex<HashMap<u64, Entry>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Empreinte du contenu (FNV-1a) : clé du cache.
pub fn key_of(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Dessin converti s'il est prêt. Sinon lance la conversion en arrière-plan
/// (si `bytes` est fourni) et renvoie `None` ; `ctx` est redessiné à la fin.
pub fn drawing(key: u64, bytes: Option<&Arc<Vec<u8>>>, ctx: &egui::Context) -> Option<Arc<CadDrawing>> {
    let mut c = cache().lock().unwrap();
    match c.get(&key) {
        Some(Entry::Ready(d)) => return Some(d.clone()),
        Some(_) => return None,
        None => {}
    }
    let bytes = bytes?.clone();
    c.insert(key, Entry::Loading);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = parse(&bytes);
        cache().lock().unwrap().insert(key, match r {
            Ok(d) => Entry::Ready(Arc::new(d)),
            Err(e) => Entry::Failed(e),
        });
        ctx.request_repaint();
    });
    None
}

/// Dessin déjà converti (sans rien lancer).
pub fn cached(key: u64) -> Option<Arc<CadDrawing>> {
    match cache().lock().unwrap().get(&key) {
        Some(Entry::Ready(d)) => Some(d.clone()),
        _ => None,
    }
}

pub fn failure(key: u64) -> Option<String> {
    match cache().lock().unwrap().get(&key) {
        Some(Entry::Failed(e)) => Some(e.clone()),
        _ => None,
    }
}

/// Convertit tout de suite (import) et garde le résultat dans le cache.
pub fn load_now(bytes: &[u8]) -> Result<(u64, Arc<CadDrawing>), String> {
    let key = key_of(bytes);
    if let Some(d) = cached(key) {
        return Ok((key, d));
    }
    let d = Arc::new(parse(bytes)?);
    cache().lock().unwrap().insert(key, Entry::Ready(d.clone()));
    Ok((key, d))
}

// ---------------------------------------------------------------- lecture

pub fn is_cad_path(path: &std::path::Path) -> bool {
    matches!(crate::platform::ext_of(path).as_str(), "dwg" | "dxf")
}

fn is_dwg(bytes: &[u8]) -> bool {
    bytes.len() > 6 && &bytes[..2] == b"AC" && bytes[2..6].iter().all(|b| b.is_ascii_digit())
}

/// Lit un DWG ou un DXF (ASCII ou binaire).
pub fn read_document(bytes: &[u8]) -> Result<CadDocument, String> {
    let data = bytes.to_vec();
    let r = std::panic::catch_unwind(move || {
        if is_dwg(&data) {
            acadrust::DwgReader::from_stream(std::io::Cursor::new(data)).read().map_err(|e| e.to_string())
        } else {
            acadrust::DxfReader::from_reader(std::io::Cursor::new(data)).and_then(|r| r.read()).map_err(|e| e.to_string())
        }
    });
    match r {
        Ok(Ok(doc)) => Ok(doc),
        Ok(Err(e)) => Err(format!("Lecture du dessin impossible : {e}")),
        Err(_) => Err("Lecture du dessin impossible : fichier non pris en charge.".into()),
    }
}

pub fn parse(bytes: &[u8]) -> Result<CadDrawing, String> {
    let mut doc = read_document(bytes)?;
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| convert(&mut doc)));
    r.map_err(|_| "Conversion du dessin impossible.".to_string())?
}

fn units_name(code: i16) -> &'static str {
    match code {
        1 => "in",
        2 => "ft",
        3 => "mi",
        4 => "mm",
        5 => "cm",
        6 => "m",
        7 => "km",
        8 => "µin",
        9 => "mil",
        10 => "yd",
        14 => "dm",
        _ => "",
    }
}

fn ac_rgb(c: &AcColor) -> Option<Color32> {
    match c {
        AcColor::Index(7) => None,
        _ => c.rgb().map(|(r, g, b)| Color32::from_rgb(r, g, b)),
    }
}

/// Couleur et calque hérités d'une référence de bloc.
#[derive(Clone)]
struct Inherit {
    layer: String,
    color: Option<Color32>,
}

struct Builder {
    layers: Vec<CadLayer>,
    layer_idx: HashMap<String, u16>,
    layer_color: HashMap<String, Option<Color32>>,
    layer_off: HashMap<String, bool>,
    /// Primitives en coordonnées du dessin (y vers le haut) : converties à la fin.
    prims: Vec<Prim>,
    snaps: Vec<(Pos2, u16)>,
    /// Calque de l'entité en cours (pour les points d'accrochage).
    cur: u16,
    truncated: bool,
}

impl Builder {
    fn layer(&mut self, name: &str) -> u16 {
        if let Some(i) = self.layer_idx.get(name) {
            return *i;
        }
        let color = self.layer_color.get(name).copied().flatten();
        let off = self.layer_off.get(name).copied().unwrap_or(false);
        let i = self.layers.len() as u16;
        self.layers.push(CadLayer { name: name.to_string(), color, off });
        self.layer_idx.insert(name.to_string(), i);
        i
    }

    fn push(&mut self, layer: u16, color: Option<Color32>, shape: Shape) {
        if self.prims.len() >= MAX_PRIMS {
            self.truncated = true;
            return;
        }
        let bbox = match &shape {
            Shape::Poly { pts, .. } => {
                let mut r = Rect::from_min_max(pts[0], pts[0]);
                for p in pts {
                    r.extend_with(*p);
                }
                r
            }
            Shape::Circle { c, r } => Rect::from_center_size(*c, Vec2::splat(r * 2.0)),
            Shape::Text { p, h, text, rot, .. } => {
                let w = text.lines().map(|l| l.chars().count()).max().unwrap_or(1) as f32 * h * 0.6;
                let lines = text.lines().count().max(1) as f32;
                let (s, c) = rot.sin_cos();
                let pts = [*p, *p + vec2(w * c, w * s), *p + vec2(-h * lines * s, h * lines * c)];
                let mut r = Rect::from_min_max(pts[0], pts[0]);
                for q in &pts[1..] {
                    r.extend_with(*q);
                }
                r
            }
        };
        if !bbox.min.x.is_finite() || !bbox.max.y.is_finite() {
            return;
        }
        self.prims.push(Prim { layer, color, shape, bbox });
    }

    fn snap(&mut self, p: Pos2) {
        if self.snaps.len() < MAX_PRIMS * 2 && p.x.is_finite() && p.y.is_finite() {
            self.snaps.push((p, self.cur));
        }
    }
}

/// Repère de l'objet (OCS) → repère général, pour une normale ±Z.
fn ocs(normal: &Vector3) -> impl Fn(f64, f64) -> Pos2 {
    let flip = normal.z < 0.0;
    move |x, y| if flip { pos2(-x as f32, y as f32) } else { pos2(x as f32, y as f32) }
}

fn arc_points(cx: f64, cy: f64, r: f64, a0: f64, a1: f64, map: &impl Fn(f64, f64) -> Pos2) -> Vec<Pos2> {
    let mut sweep = a1 - a0;
    while sweep <= 0.0 {
        sweep += std::f64::consts::TAU;
    }
    let n = ((sweep / std::f64::consts::TAU) * 96.0).ceil().clamp(4.0, 96.0) as usize;
    (0..=n)
        .map(|i| {
            let a = a0 + sweep * i as f64 / n as f64;
            map(cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

/// Segment de polyligne avec renflement (bulge) → points (sans le premier).
fn bulge_points(p1: (f64, f64), p2: (f64, f64), bulge: f64, map: &impl Fn(f64, f64) -> Pos2) -> Vec<Pos2> {
    if bulge.abs() < 1e-9 {
        return vec![map(p2.0, p2.1)];
    }
    let (dx, dy) = (p2.0 - p1.0, p2.1 - p1.1);
    let chord = (dx * dx + dy * dy).sqrt();
    if chord < 1e-12 {
        return vec![map(p2.0, p2.1)];
    }
    let theta = 4.0 * bulge.atan();
    let r = chord / (2.0 * (theta / 2.0).sin());
    let (mx, my) = ((p1.0 + p2.0) / 2.0, (p1.1 + p2.1) / 2.0);
    let h = r * (theta / 2.0).cos();
    // centre à gauche de la corde si bulge > 0
    let (nx, ny) = (-dy / chord, dx / chord);
    let (cx, cy) = (mx + nx * h, my + ny * h);
    let a0 = (p1.1 - cy).atan2(p1.0 - cx);
    let n = ((theta.abs() / std::f64::consts::TAU) * 96.0).ceil().clamp(2.0, 96.0) as usize;
    let rr = r.abs();
    (1..=n)
        .map(|i| {
            let a = a0 + theta * i as f64 / n as f64;
            map(cx + rr * a.cos(), cy + rr * a.sin())
        })
        .collect()
}

fn lwpoly(b: &mut Builder, e: &LwPolyline, layer: u16, color: Option<Color32>) {
    if e.vertices.is_empty() {
        return;
    }
    let map = ocs(&e.normal);
    let v = &e.vertices;
    let mut pts = vec![map(v[0].location.x, v[0].location.y)];
    b.snap(pts[0]);
    let segs = if e.is_closed { v.len() } else { v.len() - 1 };
    for i in 0..segs {
        let (a, c) = (&v[i], &v[(i + 1) % v.len()]);
        let more = bulge_points((a.location.x, a.location.y), (c.location.x, c.location.y), a.bulge, &map);
        if a.bulge.abs() < 1e-9 {
            let p0 = map(a.location.x, a.location.y);
            b.snap(pos2((p0.x + more[0].x) / 2.0, (p0.y + more[0].y) / 2.0));
        }
        pts.extend(more);
        b.snap(*pts.last().unwrap());
    }
    if pts.len() >= 2 {
        b.push(layer, color, Shape::Poly { pts, closed: false });
    }
}

fn walk(doc: &mut CadDocument, b: &mut Builder, e: &EntityType, parent: Option<&Inherit>, depth: u32) {
    if b.prims.len() >= MAX_PRIMS {
        b.truncated = true;
        return;
    }
    let common = e.common();
    if common.invisible {
        return;
    }
    let layer_name = match parent {
        Some(p) if common.layer == "0" || common.layer.is_empty() => p.layer.clone(),
        _ => common.layer.clone(),
    };
    let layer_color = b.layer_color.get(&layer_name).copied().flatten();
    let color = match &common.color {
        AcColor::ByLayer | AcColor::None => layer_color,
        AcColor::ByBlock => parent.map(|p| p.color).unwrap_or(layer_color),
        c => ac_rgb(c),
    };
    let li = b.layer(&layer_name);
    b.cur = li;
    match e {
        EntityType::Line(l) => {
            let (p, q) = (pos2(l.start.x as f32, l.start.y as f32), pos2(l.end.x as f32, l.end.y as f32));
            b.snap(p);
            b.snap(q);
            b.snap(pos2((p.x + q.x) / 2.0, (p.y + q.y) / 2.0));
            b.push(li, color, Shape::Poly { pts: vec![p, q], closed: false });
        }
        EntityType::Circle(c) => {
            let map = ocs(&c.normal);
            let ctr = map(c.center.x, c.center.y);
            let r = c.radius as f32;
            b.snap(ctr);
            for d in [vec2(r, 0.0), vec2(-r, 0.0), vec2(0.0, r), vec2(0.0, -r)] {
                b.snap(ctr + d);
            }
            b.push(li, color, Shape::Circle { c: ctr, r });
        }
        EntityType::Arc(a) => {
            let map = ocs(&a.normal);
            let pts = arc_points(a.center.x, a.center.y, a.radius, a.start_angle, a.end_angle, &map);
            b.snap(map(a.center.x, a.center.y));
            b.snap(pts[0]);
            b.snap(*pts.last().unwrap());
            b.snap(pts[pts.len() / 2]);
            b.push(li, color, Shape::Poly { pts, closed: false });
        }
        EntityType::Ellipse(el) => {
            let (mx, my) = (el.major_axis.x, el.major_axis.y);
            let ratio = el.minor_axis_ratio;
            let (cx, cy) = (el.center.x, el.center.y);
            let mut sweep = el.end_parameter - el.start_parameter;
            while sweep <= 0.0 {
                sweep += std::f64::consts::TAU;
            }
            let n = ((sweep / std::f64::consts::TAU) * 96.0).ceil().clamp(8.0, 96.0) as usize;
            let flip = el.normal.z < 0.0;
            let pts: Vec<Pos2> = (0..=n)
                .map(|i| {
                    let t = el.start_parameter + sweep * i as f64 / n as f64;
                    let (ux, uy) = (mx * t.cos(), my * t.cos());
                    let (vx, vy) = (-my * ratio * t.sin(), mx * ratio * t.sin());
                    let (vx, vy) = if flip { (-vx, -vy) } else { (vx, vy) };
                    pos2((cx + ux + vx) as f32, (cy + uy + vy) as f32)
                })
                .collect();
            b.snap(pos2(cx as f32, cy as f32));
            b.push(li, color, Shape::Poly { pts, closed: false });
        }
        EntityType::LwPolyline(p) => lwpoly(b, p, li, color),
        EntityType::Text(t) => {
            if t.value.trim().is_empty() {
                return;
            }
            use acadrust::entities::text::{TextHorizontalAlignment as H, TextVerticalAlignment as V};
            let aligned = !(t.horizontal_alignment == H::Left && t.vertical_alignment == V::Baseline);
            let ip = if aligned { t.alignment_point.unwrap_or(t.insertion_point) } else { t.insertion_point };
            let map = ocs(&t.normal);
            let ha = match t.horizontal_alignment {
                H::Left | H::Aligned | H::Fit => 0,
                H::Center | H::Middle => 1,
                H::Right => 2,
            };
            let va = match (t.horizontal_alignment, t.vertical_alignment) {
                (H::Middle, _) | (_, V::Middle) => 1,
                (_, V::Top) => 2,
                _ => 0,
            };
            let (ha, ip) = if matches!(t.horizontal_alignment, H::Aligned | H::Fit) { (0, t.insertion_point) } else { (ha, ip) };
            let p = map(ip.x, ip.y);
            b.snap(p);
            b.push(li, color, Shape::Text { p, h: t.height as f32, rot: t.rotation as f32, text: t.value.clone(), align: (ha, va) });
        }
        EntityType::MText(t) => {
            let text = acadrust::entities::mtext_format::parse_mtext(&t.value, true).to_plain_text();
            if text.trim().is_empty() {
                return;
            }
            use acadrust::entities::AttachmentPoint as A;
            let (ha, va) = match t.attachment_point {
                A::TopLeft => (0, 2),
                A::TopCenter => (1, 2),
                A::TopRight => (2, 2),
                A::MiddleLeft => (0, 1),
                A::MiddleCenter => (1, 1),
                A::MiddleRight => (2, 1),
                A::BottomLeft => (0, 0),
                A::BottomCenter => (1, 0),
                A::BottomRight => (2, 0),
            };
            let p = pos2(t.insertion_point.x as f32, t.insertion_point.y as f32);
            b.snap(p);
            b.push(li, color, Shape::Text { p, h: t.height as f32, rot: t.rotation as f32, text, align: (ha, va) });
        }
        EntityType::AttributeEntity(a) => {
            if !a.value.trim().is_empty() {
                let p = pos2(a.insertion_point.x as f32, a.insertion_point.y as f32);
                b.push(li, color, Shape::Text { p, h: a.height as f32, rot: a.rotation as f32, text: a.value.clone(), align: (0, 0) });
            }
        }
        EntityType::Solid(s) => {
            let map = ocs(&s.normal);
            let c = [&s.first_corner, &s.second_corner, &s.fourth_corner, &s.third_corner];
            let pts: Vec<Pos2> = c.iter().map(|v| map(v.x, v.y)).collect();
            b.push(li, color, Shape::Poly { pts, closed: true });
        }
        EntityType::Point(_)
        | EntityType::Ray(_)
        | EntityType::XLine(_)
        | EntityType::Viewport(_)
        | EntityType::Block(_)
        | EntityType::BlockEnd(_)
        | EntityType::Seqend(_)
        | EntityType::AttributeDefinition(_)
        | EntityType::RasterImage(_)
        | EntityType::Ole2Frame(_)
        | EntityType::Light(_)
        | EntityType::Underlay(_) => {}
        EntityType::Spline(_) => {
            for part in e.flatten() {
                walk(doc, b, &part, parent, depth + 1);
            }
        }
        _ => {
            if depth > 12 {
                return;
            }
            let inh = Inherit { layer: layer_name, color };
            let parts = doc.explode_entity(e);
            for part in parts {
                walk(doc, b, &part, Some(&inh), depth + 1);
            }
        }
    }
}

fn convert(doc: &mut CadDocument) -> Result<CadDrawing, String> {
    let mut b = Builder { layers: vec![], layer_idx: HashMap::new(), layer_color: HashMap::new(), layer_off: HashMap::new(), prims: vec![], snaps: vec![], cur: 0, truncated: false };
    for l in doc.layers.iter() {
        b.layer_off.insert(l.name.clone(), l.flags.frozen || l.flags.off);
        b.layer_color.insert(l.name.clone(), ac_rgb(&l.color));
    }
    let ents: Vec<EntityType> = doc.model_space_entities().cloned().collect();
    for e in &ents {
        walk(doc, &mut b, e, None, 0);
    }
    if b.prims.is_empty() {
        return Err("Le dessin ne contient aucun élément affichable (espace objet vide).".into());
    }
    // emprise robuste : on ignore les points isolés très éloignés (1 % de chaque côté)
    let mut xs: Vec<f32> = Vec::with_capacity(b.prims.len() * 2);
    let mut ys: Vec<f32> = Vec::with_capacity(b.prims.len() * 2);
    for p in &b.prims {
        xs.push(p.bbox.min.x);
        xs.push(p.bbox.max.x);
        ys.push(p.bbox.min.y);
        ys.push(p.bbox.max.y);
    }
    let ext = robust_extent(&mut xs, &mut ys);
    let (ox, oy) = (ext.min.x as f64, ext.max.y as f64);
    let flip = |p: Pos2| pos2(p.x - ext.min.x, ext.max.y - p.y);
    let mut prims = Vec::with_capacity(b.prims.len());
    for mut p in b.prims {
        match &mut p.shape {
            Shape::Poly { pts, .. } => pts.iter_mut().for_each(|q| *q = flip(*q)),
            Shape::Circle { c, .. } => *c = flip(*c),
            // y inversé : la rotation change de sens
            Shape::Text { p, rot, .. } => {
                *p = flip(*p);
                *rot = -*rot;
            }
        }
        p.bbox = Rect::from_two_pos(flip(p.bbox.min), flip(p.bbox.max));
        prims.push(p);
    }
    let snaps = b.snaps.into_iter().map(|(p, l)| (flip(p), l)).collect();
    let units = units_name(doc.header.insertion_units).to_string();
    Ok(CadDrawing { layers: b.layers, prims, snaps, size: ext.size().max(vec2(1e-3, 1e-3)), origin: [ox, oy], units, truncated: b.truncated })
}

fn robust_extent(xs: &mut [f32], ys: &mut [f32]) -> Rect {
    let pick = |v: &mut [f32]| {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let n = v.len();
        let (full_lo, full_hi) = (v[0], v[n - 1]);
        if n < 200 {
            return (full_lo, full_hi);
        }
        let k = n / 100;
        let (lo, hi) = (v[k], v[n - 1 - k]);
        // garde tout ce qui est proche du cœur du dessin ; n'écarte que les points
        // vraiment isolés (plus de deux fois la taille du dessin)
        let span = (hi - lo).max(1e-6);
        let x0 = v.iter().copied().find(|x| *x >= lo - span * 2.0).unwrap_or(full_lo);
        let x1 = v.iter().rev().copied().find(|x| *x <= hi + span * 2.0).unwrap_or(full_hi);
        (x0, x1)
    };
    let (x0, x1) = pick(xs);
    let (y0, y1) = pick(ys);
    Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))
}

#[cfg(test)]
mod tests {
    #[test]
    fn fixtures() {
        let Ok(dir) = std::env::var("CAD_FIXTURES") else { return };
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            let bytes = std::fs::read(&p).unwrap();
            let t = std::time::Instant::now();
            match super::parse(&bytes) {
                Ok(d) => println!("{:?}: {} prims, {} layers, {} snaps, size {:?}, units {:?} ({:?})", p.file_name().unwrap(), d.prims.len(), d.layers.len(), d.snaps.len(), d.size, d.units, t.elapsed()),
                Err(e) => println!("{:?}: ERR {e}", p.file_name().unwrap()),
            }
        }
    }
}

// ---------------------------------------------------------------- dessin à l'écran

/// Couleur lisible sur le fond de l'ardoise (le jaune pur disparaît sur du blanc).
pub fn readable(c: Color32, dark: bool) -> Color32 {
    let l = 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
    if !dark && l > 185.0 {
        let k = 185.0 / l;
        Color32::from_rgb((c.r() as f32 * k * 0.8) as u8, (c.g() as f32 * k * 0.8) as u8, (c.b() as f32 * k * 0.8) as u8)
    } else if dark && l < 60.0 {
        Color32::from_rgb(c.r().saturating_add(90), c.g().saturating_add(90), c.b().saturating_add(90))
    } else {
        c
    }
}

pub struct PaintOpts<'a> {
    /// Calque visible ?
    pub visible: &'a [bool],
    pub mono: bool,
    pub ink: Color32,
    pub dark: bool,
    pub line_px: f32,
    /// Pixels écran par unité du dessin.
    pub px_per_unit: f32,
    /// Partie visible, en repère local du dessin.
    pub view: Rect,
    /// Primitives devenues des éléments de l'ardoise (indices triés) : non dessinées.
    pub skip: &'a [u32],
}

/// Dessine `d` ; `map` = point local du dessin → écran.
pub fn paint(painter: &egui::Painter, d: &CadDrawing, map: impl Fn(Pos2) -> Pos2, o: &PaintOpts) {
    use egui::{epaint::TextShape, Align2, FontId, Shape as S, Stroke};
    let k = o.px_per_unit;
    // en dessous d'un demi-pixel, un élément n'est qu'un point : on l'ignore
    let tiny = 0.6 / k.max(1e-9);
    let mut shapes: Vec<S> = Vec::new();
    for (i, p) in d.prims.iter().enumerate() {
        if !o.visible.get(p.layer as usize).copied().unwrap_or(true) || !p.bbox.intersects(o.view) {
            continue;
        }
        if !o.skip.is_empty() && o.skip.binary_search(&(i as u32)).is_ok() {
            continue;
        }
        if p.bbox.width() < tiny && p.bbox.height() < tiny {
            continue;
        }
        let c = if o.mono { o.ink } else { p.color.map(|c| readable(c, o.dark)).unwrap_or(o.ink) };
        let st = Stroke::new(o.line_px, c);
        match &p.shape {
            Shape::Poly { pts, closed } => {
                let v: Vec<Pos2> = pts.iter().map(|q| map(*q)).collect();
                shapes.push(if *closed { S::closed_line(v, st) } else { S::line(v, st) });
            }
            Shape::Circle { c: ctr, r } => {
                shapes.push(S::circle_stroke(map(*ctr), r * k, st));
            }
            Shape::Text { p: at, h, rot, text, align } => {
                let px = h * k;
                if px < 3.0 {
                    continue;
                }
                let px = px.min(600.0);
                // cap-height ≈ 0.7 em : on agrandit pour que la hauteur CAO = hauteur des majuscules
                let font = FontId::proportional(px / 0.72);
                let galley = painter.layout_no_wrap(text.clone(), font, c);
                let size = galley.size();
                let (dx, dy) = (
                    match align.0 {
                        1 => size.x / 2.0,
                        2 => size.x,
                        _ => 0.0,
                    },
                    match align.1 {
                        // ligne de base ≈ 80 % de la hauteur de la première ligne
                        0 => galley.rows.first().map(|r| r.rect().height()).unwrap_or(size.y) * 0.8 + (size.y - galley.rows.first().map(|r| r.rect().height()).unwrap_or(size.y)),
                        1 => size.y / 2.0,
                        _ => px * 0.2,
                    },
                );
                let anchor = map(*at);
                let (s, cs) = rot.sin_cos();
                // coin haut-gauche = ancre - (dx, dy) tourné
                let pos = anchor - vec2(dx * cs - dy * s, dx * s + dy * cs);
                let _ = Align2::LEFT_TOP;
                shapes.push(S::Text(TextShape::new(pos, galley, c).with_angle(*rot)));
            }
        }
    }
    painter.extend(shapes);
}

/// Point d'accrochage le plus proche de `p` (repère local), à moins de `tol`.
pub fn nearest_snap(d: &CadDrawing, visible: &[bool], p: Pos2, tol: f32) -> Option<Pos2> {
    let mut best: Option<(f32, Pos2)> = None;
    for (s, l) in &d.snaps {
        if !visible.get(*l as usize).copied().unwrap_or(true) {
            continue;
        }
        let dd = (s.x - p.x).abs().max((s.y - p.y).abs());
        if dd <= tol && best.map_or(true, |(b, _)| s.distance_sq(p) < b) {
            best = Some((s.distance_sq(p), *s));
        }
    }
    best.map(|b| b.1)
}

#[cfg(test)]
mod roundtrip {
    /// Lecture → ajout d'une ligne → écriture DWG et DXF → relecture.
    #[test]
    fn write_back() {
        let Ok(dir) = std::env::var("CAD_FIXTURES") else { return };
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            let bytes = std::fs::read(&p).unwrap();
            let Ok(mut doc) = super::read_document(&bytes) else { continue };
            let n0 = doc.model_space_entities().count();
            let _ = doc.add_entity(acadrust::entities::EntityType::Line(acadrust::entities::Line::from_coords(0.0, 0.0, 0.0, 10.0, 10.0, 0.0)));
            for ext in ["dwg", "dxf"] {
                let out = std::env::temp_dir().join(format!("rt.{ext}"));
                let w = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if ext == "dwg" { acadrust::DwgWriter::write_to_file(&out, &doc).map_err(|e| e.to_string()) } else { acadrust::DxfWriter::new(&doc).write_to_file(&out).map_err(|e| e.to_string()) }
                }));
                let res = match w {
                    Ok(Ok(())) => match super::parse(&std::fs::read(&out).unwrap()) {
                        Ok(d) => format!("ok {} prims", d.prims.len()),
                        Err(e) => format!("reread ERR {e}"),
                    },
                    Ok(Err(e)) => format!("write ERR {e}"),
                    Err(_) => "PANIC".into(),
                };
                println!("{:?} ({n0} ents) -> {ext}: {res}", p.file_name().unwrap());
            }
        }
    }
}

#[cfg(test)]
mod big {
    /// Génère un gros plan de test (grille de 60 000 lignes) : BIG_DWG=/chemin.dwg
    #[test]
    fn make_big() {
        let Ok(out) = std::env::var("BIG_DWG") else { return };
        let mut doc = acadrust::CadDocument::new();
        doc.header.insertion_units = 4;
        for i in 0..300 {
            for j in 0..100 {
                let (x, y) = (i as f64 * 100.0, j as f64 * 100.0);
                let _ = doc.add_entity(acadrust::entities::EntityType::Line(acadrust::entities::Line::from_coords(x, y, 0.0, x + 80.0, y, 0.0)));
                let _ = doc.add_entity(acadrust::entities::EntityType::Line(acadrust::entities::Line::from_coords(x, y, 0.0, x, y + 80.0, 0.0)));
            }
        }
        acadrust::DwgWriter::write_to_file(&out, &doc).unwrap();
        let d = super::parse(&std::fs::read(&out).unwrap()).unwrap();
        println!("big: {} prims", d.prims.len());
    }
}
