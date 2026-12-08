//! Lecture des présentations PowerPoint (.pptx) et des formes Office copiées
//! (presse-papiers « Art::GVML ClipFormat ») : chaque forme, texte, trait, image
//! et tableau devient un élément modifiable de l'ardoise.
//!
//! Les coordonnées produites sont en points (1 pt = 12 700 EMU), dans le repère
//! de la diapositive ; `pptx_board.rs` les place ensuite sur l'ardoise.

use crate::model::*;
use egui::{pos2, vec2, Color32, Pos2, Rect, Vec2};
use roxmltree::{Document, Node};
use std::collections::HashMap;
use std::io::Read;

const EMU_PT: f32 = 12_700.0;
/// Nombre maximal de diapositives lues.
const MAX_SLIDES: usize = 400;

/// Élément lu, en points dans le repère de la diapositive.
#[derive(Clone)]
pub struct PItem {
    pub rect: Rect,
    pub rotation: f32,
    /// Image : `asset` = index dans `Deck::media`.
    pub kind: Kind,
    pub name: Option<String>,
    /// Groupe PowerPoint de premier niveau (numéro dans la diapositive).
    pub group: Option<u32>,
}

pub struct PSlide {
    pub number: usize,
    pub title: String,
    pub size: Vec2,
    pub bg: Color32,
    pub items: Vec<PItem>,
}

#[derive(Default)]
pub struct Deck {
    pub slides: Vec<PSlide>,
    pub media: Vec<Vec<u8>>,
    /// Objets non repris (graphiques, SmartArt, vidéos, images EMF…).
    pub skipped: usize,
}

pub fn is_pptx_path(p: &std::path::Path) -> bool {
    matches!(crate::platform::ext_of(p).as_str(), "pptx" | "pptm" | "ppsx" | "potx")
}

// ------------------------------------------------------------------ paquet OPC (zip)

struct Pkg {
    files: HashMap<String, Vec<u8>>,
}

impl Pkg {
    fn open(bytes: &[u8]) -> Result<Pkg, String> {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| "Ce fichier n'est pas une présentation PowerPoint (.pptx).".to_string())?;
        let mut files = HashMap::new();
        for i in 0..zip.len() {
            let Ok(mut e) = zip.by_index(i) else { continue };
            if e.is_dir() || e.size() > 200 << 20 {
                continue;
            }
            let Ok(name) = e.name() else { continue };
            let name = name.trim_start_matches('/').to_string();
            let mut buf = Vec::with_capacity(e.size() as usize);
            if e.read_to_end(&mut buf).is_ok() {
                files.insert(name, buf);
            }
        }
        Ok(Pkg { files })
    }

    fn text(&self, path: &str) -> Option<&str> {
        let b = self.files.get(path)?;
        let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
        std::str::from_utf8(b).ok()
    }

    /// Relations d'une partie : id → (type, chemin absolu dans le paquet).
    fn rels(&self, part: &str) -> HashMap<String, (String, String)> {
        let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
        let rp = if dir.is_empty() { format!("_rels/{file}.rels") } else { format!("{dir}/_rels/{file}.rels") };
        let mut out = HashMap::new();
        let Some(t) = self.text(&rp) else { return out };
        let Ok(doc) = Document::parse(t) else { return out };
        for r in doc.descendants().filter(|n| n.has_tag_name_local("Relationship")) {
            let (Some(id), Some(target)) = (r.attribute("Id"), r.attribute("Target")) else { continue };
            if r.attribute("TargetMode") == Some("External") {
                continue;
            }
            let ty = r.attribute("Type").unwrap_or("").rsplit('/').next().unwrap_or("").to_string();
            out.insert(id.to_string(), (ty, resolve(dir, target)));
        }
        out
    }

    fn rel_of_type(&self, part: &str, ty: &str) -> Option<String> {
        self.rels(part).into_values().find(|(t, _)| t == ty).map(|(_, p)| p)
    }
}

fn resolve(dir: &str, target: &str) -> String {
    let mut parts: Vec<&str> = if target.starts_with('/') { vec![] } else { dir.split('/').filter(|s| !s.is_empty()).collect() };
    for s in target.trim_start_matches('/').split('/') {
        match s {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            s => parts.push(s),
        }
    }
    parts.join("/")
}

// ------------------------------------------------------------------ aides XML

trait NodeExt<'a, 'i> {
    fn has_tag_name_local(&self, n: &str) -> bool;
    fn ch(&self, n: &str) -> Option<Node<'a, 'i>>;
    fn chs(&self, n: &str) -> Vec<Node<'a, 'i>>;
    fn path(&self, p: &[&str]) -> Option<Node<'a, 'i>>;
    fn at(&self, n: &str) -> Option<&'a str>;
    fn num(&self, n: &str) -> Option<f32>;
    fn flag(&self, n: &str) -> Option<bool>;
}

impl<'a, 'i> NodeExt<'a, 'i> for Node<'a, 'i> {
    fn has_tag_name_local(&self, n: &str) -> bool {
        self.is_element() && self.tag_name().name() == n
    }
    fn ch(&self, n: &str) -> Option<Node<'a, 'i>> {
        self.children().find(|c| c.has_tag_name_local(n))
    }
    fn chs(&self, n: &str) -> Vec<Node<'a, 'i>> {
        self.children().filter(|c| c.has_tag_name_local(n)).collect()
    }
    fn path(&self, p: &[&str]) -> Option<Node<'a, 'i>> {
        let mut n = *self;
        for s in p {
            n = n.ch(s)?;
        }
        Some(n)
    }
    /// Attribut par nom local (ignore l'espace de noms, ex. r:embed).
    fn at(&self, n: &str) -> Option<&'a str> {
        self.attributes().find(|a| a.name() == n).map(|a| a.value())
    }
    fn num(&self, n: &str) -> Option<f32> {
        self.at(n).and_then(|v| v.parse::<f64>().ok()).map(|v| v as f32)
    }
    fn flag(&self, n: &str) -> Option<bool> {
        self.at(n).map(|v| v == "1" || v == "true")
    }
}

// ------------------------------------------------------------------ couleurs

fn rgb_hex(s: &str) -> Option<Color32> {
    let v = u32::from_str_radix(s.get(..6)?, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn to_hsl(c: Color32) -> (f32, f32, f32) {
    let (r, g, b) = (c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0);
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let l = (mx + mn) / 2.0;
    if mx == mn {
        return (0.0, 0.0, l);
    }
    let d = mx - mn;
    let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
    let h = if mx == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if mx == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, s, l)
}

fn from_hsl(h: f32, s: f32, l: f32, a: u8) -> Color32 {
    let f = |p: f32, q: f32, mut t: f32| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    let (r, g, b) = if s == 0.0 {
        (l, l, l)
    } else {
        let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
        let p = 2.0 * l - q;
        (f(p, q, h + 1.0 / 3.0), f(p, q, h), f(p, q, h - 1.0 / 3.0))
    };
    let u = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(u(r), u(g), u(b), a)
}

fn named_color(n: &str) -> Color32 {
    match n {
        "white" => Color32::WHITE,
        "red" => Color32::from_rgb(255, 0, 0),
        "green" => Color32::from_rgb(0, 128, 0),
        "blue" => Color32::from_rgb(0, 0, 255),
        "yellow" => Color32::from_rgb(255, 255, 0),
        "gray" | "grey" => Color32::from_gray(128),
        "orange" => Color32::from_rgb(255, 165, 0),
        _ => Color32::BLACK,
    }
}

// ------------------------------------------------------------------ transformations

/// Transformation affine (repère enfant → diapositive) d'un groupe.
#[derive(Clone, Copy)]
struct Xf {
    m: [f32; 6],
    scale: Vec2,
    rot: f32,
}

impl Xf {
    const ID: Xf = Xf { m: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0], scale: Vec2::new(1.0, 1.0), rot: 0.0 };

    fn apply(&self, p: Pos2) -> Pos2 {
        let m = &self.m;
        pos2(m[0] * p.x + m[1] * p.y + m[2], m[3] * p.x + m[4] * p.y + m[5])
    }

    fn then(&self, local: &Xf) -> Xf {
        let (a, b) = (&self.m, &local.m);
        Xf {
            m: [
                a[0] * b[0] + a[1] * b[3],
                a[0] * b[1] + a[1] * b[4],
                a[0] * b[2] + a[1] * b[5] + a[2],
                a[3] * b[0] + a[4] * b[3],
                a[3] * b[1] + a[4] * b[4],
                a[3] * b[2] + a[4] * b[5] + a[5],
            ],
            scale: self.scale * local.scale,
            rot: self.rot + local.rot,
        }
    }
}

/// Position d'une forme (a:xfrm), en points.
#[derive(Clone, Copy)]
struct Box2 {
    rect: Rect,
    rot: f32,
    flip_h: bool,
    flip_v: bool,
}

fn read_xfrm(x: Node) -> Option<Box2> {
    let off = x.ch("off")?;
    let ext = x.ch("ext")?;
    let min = pos2(off.num("x")? / EMU_PT, off.num("y")? / EMU_PT);
    let size = vec2(ext.num("cx").unwrap_or(0.0) / EMU_PT, ext.num("cy").unwrap_or(0.0) / EMU_PT);
    Some(Box2 {
        rect: Rect::from_min_size(min, size),
        rot: (x.num("rot").unwrap_or(0.0) / 60_000.0).to_radians(),
        flip_h: x.flag("flipH").unwrap_or(false),
        flip_v: x.flag("flipV").unwrap_or(false),
    })
}

// ------------------------------------------------------------------ géométries

fn preset_kind(prst: &str) -> Option<ShapeKind> {
    use ShapeKind as S;
    Some(match prst {
        "rect" | "flowChartProcess" | "snip1Rect" | "snip2SameRect" | "snip2DiagRect" | "plaque" | "frame" | "bevel" | "halfFrame" => S::Rect,
        "roundRect" | "round1Rect" | "round2SameRect" | "round2DiagRect" | "snipRoundRect" | "flowChartAlternateProcess" => S::RoundRect,
        "ellipse" | "flowChartConnector" | "donut" | "noSmoking" | "chord" | "pie" | "blockArc" | "smileyFace" | "sun" | "moon" | "heart" => S::Ellipse,
        "diamond" | "flowChartDecision" => S::Diamond,
        "triangle" | "flowChartExtract" | "flowChartMerge" => S::Triangle,
        "rtTriangle" => S::RightTriangle,
        "hexagon" | "flowChartPreparation" => S::Hexagon,
        "octagon" | "decagon" | "dodecagon" | "heptagon" => S::Octagon,
        "pentagon" => S::Pentagon,
        "parallelogram" | "flowChartInputOutput" => S::Parallelogram,
        "trapezoid" => S::Trapezoid,
        "star4" | "star5" | "star6" | "star7" | "star8" | "star10" | "star12" | "star16" | "star24" | "star32" | "irregularSeal1" | "irregularSeal2" => S::Star,
        "plus" | "mathPlus" | "flowChartOr" | "flowChartSummingJunction" => S::Cross,
        "cloud" | "cloudCallout" => S::Cloud,
        "wedgeRectCallout" | "wedgeRoundRectCallout" | "wedgeEllipseCallout" | "borderCallout1" | "borderCallout2" | "borderCallout3" | "callout1" | "callout2"
        | "callout3" | "accentCallout1" | "accentCallout2" | "accentCallout3" | "accentBorderCallout1" | "accentBorderCallout2" | "accentBorderCallout3" => S::Callout,
        "can" | "flowChartMagneticDisk" | "flowChartMagneticDrum" => S::Cylinder,
        "cube" => S::Cube,
        "foldedCorner" => S::Note,
        "flowChartTerminator" => S::Terminator,
        "flowChartDocument" => S::Document,
        "flowChartMultidocument" => S::MultiDocument,
        "flowChartPredefinedProcess" => S::PredefinedProcess,
        "flowChartManualInput" => S::ManualInput,
        "flowChartManualOperation" => S::ManualOperation,
        "flowChartDelay" => S::Delay,
        "flowChartDisplay" => S::Display,
        "flowChartInternalStorage" => S::InternalStorage,
        "flowChartOffpageConnector" => S::OffPage,
        "flowChartPunchedCard" => S::Card,
        "rightArrow" | "notchedRightArrow" | "stripedRightArrow" | "rightArrowCallout" => S::ArrowRight,
        "leftArrow" | "leftArrowCallout" => S::ArrowLeft,
        "upArrow" | "upArrowCallout" => S::ArrowUp,
        "downArrow" | "downArrowCallout" => S::ArrowDown,
        "leftRightArrow" | "leftRightArrowCallout" => S::ArrowDouble,
        "chevron" | "homePlate" => S::Chevron,
        _ => return None,
    })
}

fn is_line_preset(prst: &str) -> Option<Route> {
    match prst {
        "line" | "straightConnector1" | "lineInv" => Some(Route::Straight),
        "bentConnector2" | "bentConnector3" | "bentConnector4" | "bentConnector5" => Some(Route::Elbow),
        "curvedConnector2" | "curvedConnector3" | "curvedConnector4" | "curvedConnector5" => Some(Route::Curve),
        _ => None,
    }
}

/// Contours d'une géométrie libre (a:custGeom), en coordonnées 0..1 de la forme.
fn cust_paths(g: Node) -> Vec<(Vec<Pos2>, bool)> {
    let mut out = Vec::new();
    let Some(lst) = g.ch("pathLst") else { return out };
    for path in lst.chs("path") {
        let w = path.num("w").filter(|v| *v > 0.0);
        let h = path.num("h").filter(|v| *v > 0.0);
        // sans w / h, les coordonnées sont celles de la forme (EMU) : normalisées plus bas
        let (w, h) = (w.unwrap_or(1.0), h.unwrap_or(1.0));
        let pt = |n: Node| -> Option<Pos2> { Some(pos2(n.num("x")? / w, n.num("y")? / h)) };
        let mut cur: Vec<Pos2> = Vec::new();
        let mut last = Pos2::ZERO;
        for cmd in path.children().filter(|c| c.is_element()) {
            let pts: Vec<Pos2> = cmd.chs("pt").into_iter().filter_map(pt).collect();
            match cmd.tag_name().name() {
                "moveTo" => {
                    if cur.len() > 1 {
                        out.push((std::mem::take(&mut cur), false));
                    }
                    cur.clear();
                    if let Some(p) = pts.first() {
                        cur.push(*p);
                        last = *p;
                    }
                }
                "lnTo" => {
                    if let Some(p) = pts.first() {
                        cur.push(*p);
                        last = *p;
                    }
                }
                "cubicBezTo" if pts.len() == 3 => {
                    let p0 = last;
                    for i in 1..=12 {
                        let t = i as f32 / 12.0;
                        let u = 1.0 - t;
                        let p = p0.to_vec2() * (u * u * u) + pts[0].to_vec2() * (3.0 * u * u * t) + pts[1].to_vec2() * (3.0 * u * t * t) + pts[2].to_vec2() * (t * t * t);
                        cur.push(p.to_pos2());
                    }
                    last = pts[2];
                }
                "quadBezTo" if pts.len() == 2 => {
                    let p0 = last;
                    for i in 1..=10 {
                        let t = i as f32 / 10.0;
                        let u = 1.0 - t;
                        let p = p0.to_vec2() * (u * u) + pts[0].to_vec2() * (2.0 * u * t) + pts[1].to_vec2() * (t * t);
                        cur.push(p.to_pos2());
                    }
                    last = pts[1];
                }
                "arcTo" => {
                    let wr = cmd.num("wR").unwrap_or(0.0) / w;
                    let hr = cmd.num("hR").unwrap_or(0.0) / h;
                    let st = (cmd.num("stAng").unwrap_or(0.0) / 60_000.0).to_radians();
                    let sw = (cmd.num("swAng").unwrap_or(0.0) / 60_000.0).to_radians();
                    let c = last - vec2(wr * st.cos(), hr * st.sin());
                    let n = ((sw.abs() / 0.2).ceil() as usize).clamp(2, 64);
                    for i in 1..=n {
                        let a = st + sw * i as f32 / n as f32;
                        cur.push(c + vec2(wr * a.cos(), hr * a.sin()));
                    }
                    last = *cur.last().unwrap_or(&last);
                }
                "close" => {
                    if let Some(f) = cur.first().copied() {
                        cur.push(f);
                    }
                    if cur.len() > 1 {
                        out.push((std::mem::take(&mut cur), true));
                    }
                }
                _ => {}
            }
        }
        if cur.len() > 1 {
            out.push((cur, false));
        }
    }
    out
}

// ------------------------------------------------------------------ texte

struct TextInfo {
    text: String,
    size: f32,
    color: Option<Color32>,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    align: u8,
    /// 0 = haut, 1 = milieu, 2 = bas
    anchor: u8,
    insets: [f32; 4],
    wrap: bool,
}

// ------------------------------------------------------------------ lecture d'une partie (diapositive ou dessin copié)

struct Reader<'p, 'd> {
    pkg: &'p Pkg,
    /// Couleurs du thème après correspondance (tx1, bg1, accent1…).
    scheme: HashMap<String, Color32>,
    rels: HashMap<String, (String, String)>,
    layout: Option<&'d Document<'p>>,
    master: Option<&'d Document<'p>>,
    media: &'d mut Vec<Vec<u8>>,
    media_ix: &'d mut HashMap<String, usize>,
    skipped: usize,
    items: Vec<PItem>,
    depth: u32,
    groups: u32,
}

fn load_scheme(pkg: &Pkg, theme_path: Option<&str>, clr_map: Option<Node>) -> HashMap<String, Color32> {
    let mut base: HashMap<String, Color32> = HashMap::new();
    for (k, v) in [
        ("dk1", Color32::BLACK),
        ("lt1", Color32::WHITE),
        ("dk2", Color32::from_rgb(0x44, 0x54, 0x6A)),
        ("lt2", Color32::from_rgb(0xE7, 0xE6, 0xE6)),
        ("accent1", Color32::from_rgb(0x44, 0x72, 0xC4)),
        ("accent2", Color32::from_rgb(0xED, 0x7D, 0x31)),
        ("accent3", Color32::from_rgb(0xA5, 0xA5, 0xA5)),
        ("accent4", Color32::from_rgb(0xFF, 0xC0, 0x00)),
        ("accent5", Color32::from_rgb(0x5B, 0x9B, 0xD5)),
        ("accent6", Color32::from_rgb(0x70, 0xAD, 0x47)),
        ("hlink", Color32::from_rgb(0x05, 0x63, 0xC1)),
        ("folHlink", Color32::from_rgb(0x95, 0x4F, 0x72)),
    ] {
        base.insert(k.into(), v);
    }
    if let Some(doc) = theme_path.and_then(|p| pkg.text(p)).and_then(|t| Document::parse(t).ok()) {
        if let Some(cs) = doc.descendants().find(|n| n.has_tag_name_local("clrScheme")) {
            for c in cs.children().filter(|c| c.is_element()) {
                let v = c.ch("srgbClr").and_then(|n| n.at("val")).and_then(rgb_hex).or_else(|| c.ch("sysClr").and_then(|n| n.at("lastClr")).and_then(rgb_hex));
                if let Some(v) = v {
                    base.insert(c.tag_name().name().to_string(), v);
                }
            }
        }
    }
    let mut map: Vec<(String, String)> = vec![
        ("bg1".into(), "lt1".into()),
        ("tx1".into(), "dk1".into()),
        ("bg2".into(), "lt2".into()),
        ("tx2".into(), "dk2".into()),
    ];
    if let Some(cm) = clr_map {
        for (k, _) in map.clone().iter() {
            if let Some(v) = cm.at(k) {
                map.retain(|(a, _)| a != k);
                map.push((k.clone(), v.to_string()));
            }
        }
    }
    let mut out = base.clone();
    for (k, v) in map {
        if let Some(c) = base.get(&v) {
            out.insert(k, *c);
        }
    }
    out
}

/// Disposition et masque d'une diapositive (XML analysé).
struct Parts<'p> {
    layout: Option<Document<'p>>,
    master: Option<Document<'p>>,
    theme: Option<String>,
}

fn parts<'p>(pkg: &'p Pkg, part: &str) -> Parts<'p> {
    let rels = pkg.rels(part);
    let layout_path = rels.values().find(|(t, _)| t == "slideLayout").map(|(_, p)| p.clone());
    let master_path = layout_path.as_deref().and_then(|l| pkg.rel_of_type(l, "slideMaster"));
    let layout = layout_path.as_deref().and_then(|p| pkg.text(p)).and_then(|t| Document::parse(t).ok());
    let master = master_path.as_deref().and_then(|p| pkg.text(p)).and_then(|t| Document::parse(t).ok());
    let theme = master_path.as_deref().and_then(|m| pkg.rel_of_type(m, "theme"));
    Parts { layout, master, theme }
}

impl<'p, 'd> Reader<'p, 'd> {
    fn new(pkg: &'p Pkg, part: &str, parts: &'d Parts<'p>, media: &'d mut Vec<Vec<u8>>, media_ix: &'d mut HashMap<String, usize>) -> Reader<'p, 'd> {
        let rels = pkg.rels(part);
        let clr_map = parts.master.as_ref().and_then(|d| d.descendants().find(|n| n.has_tag_name_local("clrMap")));
        let scheme = load_scheme(pkg, parts.theme.as_deref(), clr_map);
        Reader { pkg, scheme, rels, layout: parts.layout.as_ref(), master: parts.master.as_ref(), media, media_ix, skipped: 0, items: Vec::new(), depth: 0, groups: 0 }
    }

    // ---------------------------------------------------------- couleurs

    fn color(&self, holder: Node, ph: Option<Color32>) -> Option<Color32> {
        let c = holder.children().find(|c| c.is_element() && c.tag_name().name().ends_with("Clr"))?;
        let base = match c.tag_name().name() {
            "srgbClr" => c.at("val").and_then(rgb_hex)?,
            "sysClr" => c.at("lastClr").and_then(rgb_hex).unwrap_or(if c.at("val") == Some("window") { Color32::WHITE } else { Color32::BLACK }),
            "schemeClr" => {
                let v = c.at("val")?;
                if v == "phClr" {
                    ph?
                } else {
                    *self.scheme.get(v).or_else(|| self.scheme.get(&v.replace("bg", "lt").replace("tx", "dk")))?
                }
            }
            "prstClr" => named_color(c.at("val").unwrap_or("")),
            "scrgbClr" => {
                let f = |k: &str| (c.num(k).unwrap_or(0.0) / 100_000.0).clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0;
                Color32::from_rgb(f("r") as u8, f("g") as u8, f("b") as u8)
            }
            "hslClr" => from_hsl(c.num("hue").unwrap_or(0.0) / 21_600_000.0, c.num("sat").unwrap_or(0.0) / 100_000.0, c.num("lum").unwrap_or(0.0) / 100_000.0, 255),
            _ => return None,
        };
        let (mut h, mut s, mut l) = to_hsl(base);
        let mut a = 255.0f32;
        let mut rgb: Option<Color32> = None;
        for m in c.children().filter(|m| m.is_element()) {
            let v = m.num("val").unwrap_or(100_000.0) / 100_000.0;
            match m.tag_name().name() {
                "lumMod" => l *= v,
                "lumOff" => l += v,
                "satMod" => s *= v,
                "satOff" => s += v,
                "hueOff" => h += v * 100_000.0 / 21_600_000.0,
                "alpha" => a = 255.0 * v,
                "alphaMod" => a *= v,
                "tint" => {
                    let cc = rgb.unwrap_or_else(|| from_hsl(h, s, l, 255));
                    let t = |x: u8| (x as f32 + (255.0 - x as f32) * (1.0 - v)) as u8;
                    let n = Color32::from_rgb(t(cc.r()), t(cc.g()), t(cc.b()));
                    (h, s, l) = to_hsl(n);
                    rgb = Some(n);
                }
                "shade" => {
                    let cc = rgb.unwrap_or_else(|| from_hsl(h, s, l, 255));
                    let t = |x: u8| (x as f32 * v) as u8;
                    let n = Color32::from_rgb(t(cc.r()), t(cc.g()), t(cc.b()));
                    (h, s, l) = to_hsl(n);
                    rgb = Some(n);
                }
                _ => {}
            }
        }
        Some(from_hsl(h.rem_euclid(1.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0), a.clamp(0.0, 255.0) as u8))
    }

    /// Remplissage d'un spPr : None = non précisé, Some(None) = aucun, Some(Some(c)) = couleur.
    fn fill_of(&self, sppr: Node, ph: Option<Color32>) -> Option<Option<Color32>> {
        for c in sppr.children().filter(|c| c.is_element()) {
            match c.tag_name().name() {
                "noFill" => return Some(None),
                "solidFill" => return Some(self.color(c, ph)),
                "gradFill" => {
                    let gs = c.path(&["gsLst"]).and_then(|l| l.chs("gs").into_iter().next());
                    return Some(gs.and_then(|g| self.color(g, ph)));
                }
                "pattFill" => return Some(c.ch("fgClr").and_then(|g| self.color(g, ph))),
                "blipFill" => return Some(None),
                "grpFill" => return None,
                _ => {}
            }
        }
        None
    }

    fn style_color(&self, sp: Node, which: &str) -> Option<(u32, Option<Color32>)> {
        let r = sp.path(&["style", which])?;
        let idx = r.at("idx").and_then(|v| v.parse::<u32>().ok()).unwrap_or(if which == "fontRef" { 1 } else { 0 });
        Some((idx, self.color(r, None)))
    }

    // ---------------------------------------------------------- espaces réservés (titre, contenu…)

    fn ph_of(sp: Node) -> Option<(String, Option<String>)> {
        let ph = sp.children().find(|c| c.is_element() && c.tag_name().name().starts_with("nv"))?.path(&["nvPr", "ph"])?;
        Some((ph.at("type").unwrap_or("body").to_string(), ph.at("idx").map(str::to_string)))
    }

    fn find_ph(doc: &'d Document<'p>, ty: &str, idx: Option<&str>, master: bool) -> Option<Node<'d, 'p>> {
        let norm = |t: &str| -> String {
            match t {
                "ctrTitle" if master => "title".into(),
                "subTitle" | "obj" if master => "body".into(),
                t => t.into(),
            }
        };
        let want = norm(ty);
        let sps: Vec<Node> = doc.descendants().filter(|n| n.has_tag_name_local("sp")).collect();
        if !master {
            if let Some(i) = idx {
                if let Some(n) = sps.iter().find(|s| Self::ph_of(**s).map(|(_, j)| j.as_deref() == Some(i)).unwrap_or(false)) {
                    return Some(*n);
                }
            }
        }
        sps.into_iter().find(|s| Self::ph_of(*s).map(|(t, _)| norm(&t) == want).unwrap_or(false))
    }

    /// Chaîne d'héritage d'une forme : elle-même, puis l'espace réservé de la disposition, puis du masque.
    fn chain(&self, sp: Node<'d, 'p>) -> Vec<Node<'d, 'p>> {
        let mut v = vec![sp];
        let Some((ty, idx)) = Self::ph_of(sp) else { return v };
        if let Some(l) = self.layout {
            if let Some(n) = Self::find_ph(l, &ty, idx.as_deref(), false) {
                v.push(n);
                if let Some((lty, _)) = Self::ph_of(n) {
                    if let Some(m) = self.master {
                        if let Some(n) = Self::find_ph(m, &lty, None, true) {
                            v.push(n);
                        }
                    }
                    return v;
                }
            }
        }
        if let Some(m) = self.master {
            if let Some(n) = Self::find_ph(m, &ty, None, true) {
                v.push(n);
            }
        }
        v
    }

    fn master_txstyle(&self, ph_type: Option<&str>) -> Option<Node<'d, 'p>> {
        let m = self.master?;
        let name = match ph_type {
            Some("title" | "ctrTitle") => "titleStyle",
            Some("body" | "subTitle" | "obj") => "bodyStyle",
            _ => "otherStyle",
        };
        m.descendants().find(|n| n.has_tag_name_local(name))
    }

    /// Cherche une propriété de paragraphe de niveau `lvl` le long de la chaîne d'héritage.
    fn lvl_lookup<T>(&self, chain: &[Node], ph_type: Option<&str>, lvl: usize, f: impl Fn(Node) -> Option<T>) -> Option<T> {
        let tag = format!("lvl{}pPr", lvl + 1);
        for n in chain {
            if let Some(p) = n.path(&["txBody", "lstStyle"]).and_then(|l| l.ch(&tag)) {
                if let Some(v) = f(p) {
                    return Some(v);
                }
            }
        }
        if ph_type.is_some() {
            if let Some(p) = self.master_txstyle(ph_type).and_then(|s| s.ch(&tag)) {
                return f(p);
            }
        }
        None
    }

    fn read_text(&self, sp: Node, chain: &[Node], font_color: Option<Color32>) -> Option<TextInfo> {
        // DrawingML « pur » (formes copiées) : le texte est dans a:txSp
        let body = sp.ch("txBody").or_else(|| sp.path(&["txSp", "txBody"]))?;
        let ph_type = Self::ph_of(sp).map(|(t, _)| t);
        let ph = ph_type.as_deref();
        let bullets_default = matches!(ph, Some("body" | "obj"));
        let mut text = String::new();
        let mut first_r: Option<Node> = None;
        let mut first_lvl = 0usize;
        let mut first_ppr: Option<Node> = None;
        let mut num = 0u32;
        for (k, p) in body.chs("p").into_iter().enumerate() {
            let ppr = p.ch("pPr");
            let lvl = ppr.and_then(|n| n.num("lvl")).unwrap_or(0.0) as usize;
            let mut line = String::new();
            for r in p.children().filter(|c| c.is_element()) {
                match r.tag_name().name() {
                    "r" | "fld" => {
                        if let Some(t) = r.ch("t").and_then(|t| t.text()) {
                            line.push_str(t);
                            if first_r.is_none() && !t.trim().is_empty() {
                                first_r = Some(r);
                                first_lvl = lvl;
                                first_ppr = ppr;
                            }
                        }
                    }
                    "br" => line.push('\n'),
                    _ => {}
                }
            }
            // puces
            let bu = |n: Node| -> Option<String> {
                if n.ch("buNone").is_some() {
                    return Some(String::new());
                }
                if let Some(c) = n.ch("buChar") {
                    let ch = c.at("char").unwrap_or("•");
                    // polices de symboles (Wingdings…) : puce standard
                    let ch = if ch.chars().all(|c| c.is_alphanumeric() || (c as u32) >= 0xF000) { "•" } else { ch };
                    return Some(format!("{ch} "));
                }
                if n.ch("buAutoNum").is_some() {
                    return Some("#".into());
                }
                None
            };
            let mut prefix = ppr.and_then(bu).or_else(|| self.lvl_lookup(chain, ph, lvl, bu)).unwrap_or_default();
            if prefix.is_empty() && bullets_default && ppr.and_then(|n| n.ch("buNone")).is_none() && self.master.is_none() {
                prefix = "• ".into();
            }
            if prefix == "#" {
                num += 1;
                prefix = format!("{num}. ");
            } else if !prefix.is_empty() {
                num = 0;
            }
            if k > 0 {
                text.push('\n');
            }
            if !line.trim().is_empty() {
                text.push_str(&"    ".repeat(lvl));
                text.push_str(&prefix);
            }
            text.push_str(&line);
        }
        let text = text.trim_end().to_string();
        if text.trim().is_empty() {
            return None;
        }
        let rpr = first_r.and_then(|r| r.ch("rPr"));
        let lvl = first_lvl;
        fn def<'x, 'y>(n: Node<'x, 'y>) -> Option<Node<'x, 'y>> {
            n.ch("defRPr")
        }
        let sz = rpr
            .and_then(|r| r.num("sz"))
            .or_else(|| first_ppr.and_then(def).and_then(|d| d.num("sz")))
            .or_else(|| self.lvl_lookup(chain, ph, lvl, |p| def(p).and_then(|d| d.num("sz"))))
            .map(|v| v / 100.0)
            .unwrap_or(18.0);
        let scale = body.path(&["bodyPr", "normAutofit"]).and_then(|n| n.num("fontScale")).map(|v| v / 100_000.0).unwrap_or(1.0);
        let color = rpr
            .and_then(|r| r.ch("solidFill"))
            .and_then(|f| self.color(f, None))
            .or_else(|| self.lvl_lookup(chain, ph, lvl, |p| def(p).and_then(|d| d.ch("solidFill")).and_then(|f| self.color(f, None))))
            .or(font_color);
        let b = |k: &str| {
            rpr.and_then(|r| r.flag(k))
                .or_else(|| self.lvl_lookup(chain, ph, lvl, |p| def(p).and_then(|d| d.flag(k))))
                .unwrap_or(false)
        };
        let underline = rpr.and_then(|r| r.at("u")).map(|u| u != "none").unwrap_or(false);
        let strike = rpr.and_then(|r| r.at("strike")).map(|u| u != "noStrike").unwrap_or(false);
        let algn = first_ppr.and_then(|p| p.at("algn")).map(str::to_string).or_else(|| self.lvl_lookup(chain, ph, lvl, |p| p.at("algn").map(str::to_string)));
        let align = match algn.as_deref() {
            Some("ctr") => 1,
            Some("r") => 2,
            _ => 0,
        };
        let bpr = |k: &str| chain.iter().find_map(|n| n.path(&["txBody", "bodyPr"]).and_then(|b| b.at(k)).map(str::to_string));
        let anchor = match bpr("anchor").as_deref() {
            Some("ctr") => 1,
            Some("b") => 2,
            _ => 0,
        };
        let ins = |k: &str, d: f32| bpr(k).and_then(|v| v.parse::<f32>().ok()).map(|v| v / EMU_PT).unwrap_or(d);
        Some(TextInfo {
            text,
            size: (sz * scale).max(4.0),
            color,
            bold: b("b"),
            italic: b("i"),
            underline,
            strike,
            align,
            anchor,
            insets: [ins("lIns", 7.2), ins("tIns", 3.6), ins("rIns", 7.2), ins("bIns", 3.6)],
            wrap: bpr("wrap").as_deref() != Some("none"),
        })
    }

    // ---------------------------------------------------------- images

    fn media_index(&mut self, rid: &str) -> Option<usize> {
        let (_, path) = self.rels.get(rid)?.clone();
        if let Some(i) = self.media_ix.get(&path) {
            return Some(*i);
        }
        let bytes = self.pkg.files.get(&path)?;
        // formats que l'ardoise sait afficher (pas EMF / WMF / SVG)
        let ok = image::guess_format(bytes).is_ok();
        if !ok {
            return None;
        }
        self.media.push(bytes.clone());
        let i = self.media.len() - 1;
        self.media_ix.insert(path, i);
        Some(i)
    }

    fn push_picture(&mut self, blip_fill: Node, r: Rect, rot: f32, name: Option<String>) -> bool {
        let Some(rid) = blip_fill.ch("blip").and_then(|b| b.at("embed")) else { return false };
        let Some(ix) = self.media_index(rid) else { return false };
        let mut uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        if let Some(src) = blip_fill.ch("srcRect") {
            let f = |k: &str| src.num(k).unwrap_or(0.0) / 100_000.0;
            uv = Rect::from_min_max(pos2(f("l"), f("t")), pos2(1.0 - f("r"), 1.0 - f("b")));
            if uv.width() <= 0.01 || uv.height() <= 0.01 {
                uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            }
        }
        self.items.push(PItem { rect: r, rotation: rot, kind: Kind::Image { asset: ix as u64, uv, opacity: 1.0, border: false }, name, group: None });
        true
    }

    // ---------------------------------------------------------- arbre des formes

    fn walk(&mut self, tree: Node<'d, 'p>, xf: Xf) {
        for n in tree.children().filter(|c| c.is_element()) {
            match n.tag_name().name() {
                "sp" => self.shape(n, xf),
                "cxnSp" => self.shape(n, xf),
                "pic" => self.pic(n, xf),
                "grpSp" => self.group(n, xf),
                "graphicFrame" => self.frame(n, xf),
                "AlternateContent" => {
                    // privilégie le contenu de repli (souvent une image) s'il est lisible
                    if let Some(f) = n.ch("Fallback") {
                        self.walk(f, xf);
                    } else if let Some(c) = n.ch("Choice") {
                        self.walk(c, xf);
                    }
                }
                "contentPart" => self.skipped += 1,
                _ => {}
            }
        }
    }

    fn group(&mut self, g: Node<'d, 'p>, xf: Xf) {
        let Some(x) = g.ch("grpSpPr").and_then(|p| p.ch("xfrm")) else {
            self.walk(g, xf);
            return;
        };
        let Some(b) = read_xfrm(x) else {
            self.walk(g, xf);
            return;
        };
        let ch_off = x.ch("chOff").map(|o| pos2(o.num("x").unwrap_or(0.0) / EMU_PT, o.num("y").unwrap_or(0.0) / EMU_PT)).unwrap_or(b.rect.min);
        let ch_ext = x.ch("chExt").map(|o| vec2(o.num("cx").unwrap_or(0.0) / EMU_PT, o.num("cy").unwrap_or(0.0) / EMU_PT)).unwrap_or(b.rect.size());
        let sx = if ch_ext.x > 0.0 { b.rect.width() / ch_ext.x } else { 1.0 };
        let sy = if ch_ext.y > 0.0 { b.rect.height() / ch_ext.y } else { 1.0 };
        // enfant → repère du groupe (mise à l'échelle), puis retournements et rotation autour du centre
        let scale = Xf { m: [sx, 0.0, b.rect.min.x - ch_off.x * sx, 0.0, sy, b.rect.min.y - ch_off.y * sy], scale: vec2(sx, sy), rot: 0.0 };
        let c = b.rect.center();
        let (fx, fy) = (if b.flip_h { -1.0 } else { 1.0 }, if b.flip_v { -1.0 } else { 1.0 });
        let (sn, cs) = b.rot.sin_cos();
        let turn = Xf {
            m: [cs * fx, -sn * fy, c.x - cs * fx * c.x + sn * fy * c.y, sn * fx, cs * fy, c.y - sn * fx * c.x - cs * fy * c.y],
            scale: vec2(1.0, 1.0),
            rot: b.rot,
        };
        let local = turn.then(&scale);
        let start = self.items.len();
        self.depth += 1;
        self.walk(g, xf.then(&local));
        self.depth -= 1;
        if self.depth == 0 && self.items.len() > start + 1 {
            self.groups += 1;
            for it in &mut self.items[start..] {
                it.group = Some(self.groups);
            }
        }
    }

    /// Position d'une forme dans la diapositive (centre transformé, taille mise à l'échelle).
    fn place(xf: &Xf, b: &Box2) -> (Rect, f32) {
        let c = xf.apply(b.rect.center());
        let size = vec2(b.rect.width() * xf.scale.x.abs(), b.rect.height() * xf.scale.y.abs());
        (Rect::from_center_size(c, size), norm_angle(b.rot + xf.rot))
    }

    fn xfrm_of(&self, sp: Node, chain: &[Node]) -> Option<Box2> {
        for n in chain {
            let pr = n.children().find(|c| c.is_element() && (c.tag_name().name() == "spPr" || c.tag_name().name() == "grpSpPr"));
            if let Some(x) = pr.and_then(|p| p.ch("xfrm")).and_then(read_xfrm) {
                return Some(x);
            }
            if let Some(x) = n.ch("xfrm").and_then(read_xfrm) {
                return Some(x);
            }
        }
        let _ = sp;
        None
    }

    fn name_of(n: Node) -> Option<String> {
        let nv = n.children().find(|c| c.is_element() && c.tag_name().name().starts_with("nv"))?;
        nv.ch("cNvPr").and_then(|c| c.at("name")).filter(|s| !s.is_empty()).map(str::to_string)
    }

    fn shape(&mut self, sp: Node<'d, 'p>, xf: Xf) {
        let chain = self.chain(sp);
        let Some(b) = self.xfrm_of(sp, &chain) else {
            self.skipped += 1;
            return;
        };
        let name = Self::name_of(sp);
        let sppr = sp.ch("spPr");
        let geom_prst = chain.iter().find_map(|n| n.path(&["spPr", "prstGeom"])).and_then(|g| g.at("prst")).map(str::to_string);
        let cust = sppr.and_then(|p| p.ch("custGeom"));
        let is_txbox = sp.path(&["nvSpPr", "cNvSpPr"]).and_then(|n| n.flag("txBox")).unwrap_or(false);
        let is_ph = Self::ph_of(sp).is_some();

        // remplissage et contour : propriétés de la forme, puis espaces réservés, puis style du thème
        let style_fill = self.style_color(sp, "fillRef");
        let style_ln = self.style_color(sp, "lnRef");
        let style_font = self.style_color(sp, "fontRef").and_then(|(_, c)| c);
        let fill = chain
            .iter()
            .find_map(|n| n.ch("spPr").and_then(|p| self.fill_of(p, style_fill.and_then(|s| s.1))))
            .unwrap_or_else(|| style_fill.filter(|(i, _)| *i > 0).and_then(|(_, c)| c));
        let ln = chain.iter().find_map(|n| n.path(&["spPr", "ln"]));
        let ln_color = match ln.and_then(|l| self.fill_of(l, style_ln.and_then(|s| s.1))) {
            Some(c) => c,
            None => style_ln.filter(|(i, _)| *i > 0).and_then(|(_, c)| c),
        };
        let ln_w = ln.and_then(|l| l.num("w")).map(|w| w / EMU_PT).unwrap_or(if style_ln.map(|s| s.0 > 0).unwrap_or(false) { 1.0 } else { 0.75 });
        let dashed = ln.and_then(|l| l.ch("prstDash")).and_then(|d| d.at("val")).map(|v| v != "solid").unwrap_or(false);

        let (rect, rot) = Self::place(&xf, &b);

        // trait / connecteur
        let route = geom_prst.as_deref().and_then(is_line_preset).or(if sp.tag_name().name() == "cxnSp" && cust.is_none() { Some(Route::Straight) } else { None });
        if let Some(route) = route {
            let r = b.rect;
            let (mut a, mut e) = (r.left_top(), r.right_bottom());
            if b.flip_h {
                (a.x, e.x) = (e.x, a.x);
            }
            if b.flip_v {
                (a.y, e.y) = (e.y, a.y);
            }
            let c = r.center();
            let (a, e) = (xf.apply(rotate_point(a, c, b.rot)), xf.apply(rotate_point(e, c, b.rot)));
            let head = |k: &str| ln.and_then(|l| l.ch(k)).and_then(|h| h.at("type")).map(|t| if t == "oval" { Head::Dot } else if t == "none" { Head::None } else { Head::Arrow }).unwrap_or(Head::None);
            let color = ln_color.unwrap_or(Color32::BLACK);
            let kind = Kind::Arrow {
                a,
                b: e,
                color,
                width: ln_w.max(0.5),
                start: head("headEnd"),
                end: head("tailEnd"),
                dashed,
                route,
                la: None,
                lb: None,
                na: None,
                nb: None,
                dim: None,
            };
            self.items.push(PItem { rect: Rect::from_two_pos(a, e), rotation: 0.0, kind, name, group: None });
            return;
        }

        // image en remplissage de forme
        if let Some(bf) = sppr.and_then(|p| p.ch("blipFill")) {
            if self.push_picture(bf, rect, rot, name.clone()) {
                return;
            }
        }

        let text = self.read_text(sp, &chain, style_font.or_else(|| self.scheme.get("tx1").copied()));
        let fill_c = fill.filter(|c| c.a() > 0);
        let ln_c = ln_color.filter(|c| c.a() > 0);

        // géométrie libre → traits
        if let Some(g) = cust {
            let paths = cust_paths(g);
            let has_wh = g.path(&["pathLst", "path"]).map(|p| p.num("w").is_some()).unwrap_or(false);
            let (sw, sh) = if has_wh { (b.rect.width(), b.rect.height()) } else { (1.0 / EMU_PT, 1.0 / EMU_PT) };
            let color = ln_c.or(fill_c);
            if let Some(color) = color {
                let c = b.rect.center();
                for (pts, _) in paths {
                    let v: Vec<Pos2> = pts
                        .iter()
                        .map(|p| {
                            let mut q = pos2(p.x * sw, p.y * sh);
                            if b.flip_h {
                                q.x = b.rect.width() - q.x;
                            }
                            if b.flip_v {
                                q.y = b.rect.height() - q.y;
                            }
                            xf.apply(rotate_point(b.rect.min + q.to_vec2(), c, b.rot))
                        })
                        .collect();
                    if v.len() < 2 {
                        continue;
                    }
                    let width = if ln_c.is_some() { ln_w.max(0.5) } else { 1.5 };
                    self.items.push(PItem { rect: Rect::from_two_pos(v[0], v[0]), rotation: 0.0, kind: Kind::Pen { points: v, color, width }, name: name.clone(), group: None });
                }
            }
            if let Some(t) = text {
                self.push_text(t, rect, rot, None, name);
            }
            return;
        }

        let shape = geom_prst.as_deref().and_then(preset_kind);
        let mut shape = match (shape, geom_prst.as_deref()) {
            (Some(s), _) => Some(s),
            (None, Some(_)) => Some(ShapeKind::Rect),
            (None, None) => None,
        };
        if b.flip_h {
            shape = shape.map(|s| match s {
                ShapeKind::ArrowRight => ShapeKind::ArrowLeft,
                ShapeKind::ArrowLeft => ShapeKind::ArrowRight,
                s => s,
            });
        }
        if b.flip_v {
            shape = shape.map(|s| match s {
                ShapeKind::ArrowUp => ShapeKind::ArrowDown,
                ShapeKind::ArrowDown => ShapeKind::ArrowUp,
                s => s,
            });
        }
        let visible_shape = fill_c.is_some() || ln_c.is_some();
        if is_txbox || is_ph || !visible_shape || shape.is_none() {
            // zone de texte (avec fond éventuel)
            if let Some(t) = text {
                let bg = if is_txbox || shape == Some(ShapeKind::Rect) { fill_c } else { None };
                if visible_shape && bg.is_none() && shape.is_some() && !is_ph {
                    self.push_shape(shape.unwrap(), rect, rot, fill_c, ln_c, ln_w, dashed, None, name.clone());
                } else if visible_shape && is_ph && shape.is_some() && bg.is_none() {
                    self.push_shape(shape.unwrap(), rect, rot, fill_c, ln_c, ln_w, dashed, None, name.clone());
                }
                self.push_text(t, rect, rot, bg, name);
            } else if visible_shape {
                self.push_shape(shape.unwrap_or(ShapeKind::Rect), rect, rot, fill_c, ln_c, ln_w, dashed, None, name);
            }
            return;
        }
        self.push_shape(shape.unwrap(), rect, rot, fill_c, ln_c, ln_w, dashed, text, name);
    }

    #[allow(clippy::too_many_arguments)]
    fn push_shape(&mut self, shape: ShapeKind, rect: Rect, rot: f32, fill: Option<Color32>, ln: Option<Color32>, ln_w: f32, dashed: bool, text: Option<TextInfo>, name: Option<String>) {
        let (txt, size, tc) = match text {
            Some(t) => (t.text, t.size, t.color.unwrap_or(Color32::BLACK)),
            None => (String::new(), 18.0, Color32::BLACK),
        };
        let kind = Kind::Shape {
            shape,
            stroke: ln.unwrap_or(Color32::TRANSPARENT),
            fill: fill.unwrap_or(Color32::TRANSPARENT),
            width: if ln.is_some() { ln_w.max(0.25) } else { 0.0 },
            dashed,
            text: txt,
            size,
            text_color: tc,
        };
        self.items.push(PItem { rect, rotation: rot, kind, name, group: None });
    }

    fn push_text(&mut self, t: TextInfo, rect: Rect, rot: f32, bg: Option<Color32>, name: Option<String>) {
        // zone intérieure (marges PowerPoint moins la marge propre des textes de l'ardoise)
        let [l, tp, r, bt] = t.insets;
        let pad = 4.0;
        let mut inner = Rect::from_min_max(rect.min + vec2(l - pad, tp - pad), rect.max - vec2(r - pad, bt - pad));
        if inner.width() < t.size * 2.0 {
            inner = rect;
        }
        // hauteur estimée du texte, pour respecter l'ancrage vertical
        let chars_per_line = ((inner.width() - 2.0 * pad) / (t.size * 0.5)).max(1.0);
        let mut width = inner.width();
        let lines: f32 = t
            .text
            .lines()
            .map(|ln| {
                let n = ln.chars().count() as f32;
                if t.wrap { (n / chars_per_line).ceil().max(1.0) } else { 1.0 }
            })
            .sum::<f32>()
            .max(1.0);
        if !t.wrap {
            let longest = t.text.lines().map(|l| l.chars().count()).max().unwrap_or(1) as f32;
            width = width.max(longest * t.size * 0.55 + 2.0 * pad);
        }
        let h = lines * t.size * 1.25 + 2.0 * pad;
        let top = match t.anchor {
            1 => inner.center().y - h / 2.0,
            2 => inner.max.y - h,
            _ => inner.min.y,
        };
        let x0 = match (t.wrap, t.align) {
            (false, 1) => inner.center().x - width / 2.0,
            (false, 2) => inner.max.x - width,
            _ => inner.min.x,
        };
        let r = Rect::from_min_size(pos2(x0, top), vec2(width, h.max(inner.height().min(h))));
        // le rectangle intérieur tourne avec la forme : son centre suit la rotation
        let c = rotate_point(r.center(), rect.center(), rot);
        let r = Rect::from_center_size(c, r.size());
        let kind = Kind::Text {
            text: t.text,
            size: t.size,
            color: t.color.unwrap_or(Color32::BLACK),
            bg: bg.unwrap_or(Color32::TRANSPARENT),
            bold: t.bold,
            italic: t.italic,
            underline: t.underline,
            strike: t.strike,
            align: t.align,
        };
        self.items.push(PItem { rect: r, rotation: rot, kind, name, group: None });
    }

    fn pic(&mut self, p: Node<'d, 'p>, xf: Xf) {
        let chain = vec![p];
        let Some(b) = self.xfrm_of(p, &chain).or_else(|| {
            // image dans un espace réservé : position de la disposition
            let c = self.chain(p);
            self.xfrm_of(p, &c)
        }) else {
            self.skipped += 1;
            return;
        };
        let (rect, rot) = Self::place(&xf, &b);
        let name = Self::name_of(p);
        let ok = p.ch("blipFill").map(|bf| self.push_picture(bf, rect, rot, name)).unwrap_or(false);
        if !ok {
            self.skipped += 1;
        }
    }

    fn frame(&mut self, f: Node<'d, 'p>, xf: Xf) {
        let Some(gd) = f.path(&["graphic", "graphicData"]) else { return };
        let Some(b) = f.ch("xfrm").and_then(read_xfrm) else {
            self.skipped += 1;
            return;
        };
        let (rect, _) = Self::place(&xf, &b);
        let name = Self::name_of(f);
        if let Some(tbl) = gd.ch("tbl") {
            self.table(tbl, rect, name);
            return;
        }
        // objet OLE : image d'aperçu
        if let Some(ole) = gd.descendants().find(|n| n.has_tag_name_local("oleObj")) {
            if let Some(pic) = ole.descendants().find(|n| n.has_tag_name_local("pic")) {
                if let Some(bf) = pic.ch("blipFill") {
                    if self.push_picture(bf, rect, 0.0, name) {
                        return;
                    }
                }
            }
        }
        self.skipped += 1;
    }

    fn table(&mut self, tbl: Node, rect: Rect, name: Option<String>) {
        let col_w: Vec<f32> = tbl.ch("tblGrid").map(|g| g.chs("gridCol").iter().map(|c| c.num("w").unwrap_or(0.0) / EMU_PT).collect()).unwrap_or_default();
        let mut cells = Vec::new();
        let mut row_h = Vec::new();
        let mut size: Option<f32> = None;
        for tr in tbl.chs("tr") {
            row_h.push((tr.num("h").unwrap_or(0.0) / EMU_PT).max(12.0));
            let mut row = Vec::new();
            for tc in tr.chs("tc") {
                let mut s = String::new();
                if tc.flag("hMerge") != Some(true) && tc.flag("vMerge") != Some(true) {
                    for (k, p) in tc.path(&["txBody"]).map(|b| b.chs("p")).unwrap_or_default().into_iter().enumerate() {
                        if k > 0 {
                            s.push('\n');
                        }
                        for r in p.descendants().filter(|n| n.has_tag_name_local("t")) {
                            s.push_str(r.text().unwrap_or(""));
                        }
                        if size.is_none() {
                            size = p.descendants().find(|n| n.has_tag_name_local("rPr")).and_then(|r| r.num("sz")).map(|v| v / 100.0);
                        }
                    }
                }
                row.push(s.trim_end().to_string());
            }
            cells.push(row);
        }
        let ncols = cells.iter().map(|r| r.len()).max().unwrap_or(0).max(col_w.len());
        if cells.is_empty() || ncols == 0 {
            return;
        }
        for r in cells.iter_mut() {
            r.resize(ncols, String::new());
        }
        let mut col_w = col_w;
        col_w.resize(ncols, rect.width() / ncols as f32);
        let tpr = tbl.ch("tblPr");
        let accent = self.scheme.get("accent1").copied().unwrap_or(Color32::from_rgb(0x44, 0x72, 0xC4));
        let kind = Kind::Table {
            cells,
            col_w,
            row_h,
            size: size.unwrap_or(18.0),
            header: tpr.and_then(|p| p.flag("firstRow")).unwrap_or(false),
            stripes: tpr.and_then(|p| p.flag("bandRow")).unwrap_or(false),
            accent,
        };
        self.items.push(PItem { rect, rotation: 0.0, kind, name, group: None });
    }

    /// Fond de la diapositive (couleur unie ; image de fond ajoutée comme élément).
    fn background(&mut self, slide: &Document, size: Vec2) -> Color32 {
        let docs: Vec<&Document> = [Some(slide), self.layout, self.master].into_iter().flatten().collect();
        for d in docs {
            let Some(bg) = d.descendants().find(|n| n.has_tag_name_local("bg")) else { continue };
            if let Some(pr) = bg.ch("bgPr") {
                if let Some(bf) = pr.ch("blipFill") {
                    // image de fond (seulement si elle vient de la diapositive : sinon ses relations diffèrent)
                    if std::ptr::eq(d, slide) {
                        let before = self.items.len();
                        if self.push_picture(bf, Rect::from_min_size(Pos2::ZERO, size), 0.0, Some("Fond".into())) {
                            let it = self.items.remove(before);
                            self.items.insert(0, it);
                        }
                    }
                    return Color32::WHITE;
                }
                if let Some(Some(c)) = self.fill_of(pr, None) {
                    return c;
                }
            }
            if let Some(r) = bg.ch("bgRef") {
                if let Some(c) = self.color(r, None) {
                    return c;
                }
            }
        }
        self.scheme.get("bg1").copied().unwrap_or(Color32::WHITE)
    }
}

// ------------------------------------------------------------------ présentation

/// Lit toutes les diapositives d'une présentation .pptx.
pub fn load_pptx(bytes: &[u8]) -> Result<Deck, String> {
    let pkg = Pkg::open(bytes)?;
    let pres_path = pkg
        .rel_of_type("", "officeDocument")
        .or_else(|| pkg.files.contains_key("ppt/presentation.xml").then(|| "ppt/presentation.xml".to_string()))
        .ok_or("Présentation PowerPoint introuvable dans ce fichier.")?;
    let pres_txt = pkg.text(&pres_path).ok_or("Présentation PowerPoint illisible.")?;
    let pres = Document::parse(pres_txt).map_err(|e| format!("Présentation PowerPoint illisible : {e}"))?;
    let size = pres
        .descendants()
        .find(|n| n.has_tag_name_local("sldSz"))
        .map(|n| vec2(n.num("cx").unwrap_or(9_144_000.0) / EMU_PT, n.num("cy").unwrap_or(6_858_000.0) / EMU_PT))
        .unwrap_or(vec2(960.0, 540.0));
    let rels = pkg.rels(&pres_path);
    let mut slide_paths = Vec::new();
    for s in pres.descendants().filter(|n| n.has_tag_name_local("sldId")) {
        // r:id (l'attribut « id » sans espace de noms est le numéro interne)
        if let Some((_, p)) = s.attributes().find(|a| a.name() == "id" && a.namespace().is_some()).and_then(|a| rels.get(a.value())) {
            slide_paths.push(p.clone());
        }
    }
    if slide_paths.is_empty() {
        return Err("Cette présentation ne contient aucune diapositive.".into());
    }
    let mut deck = Deck::default();
    let mut media_ix = HashMap::new();
    for (k, path) in slide_paths.iter().take(MAX_SLIDES).enumerate() {
        let Some(txt) = pkg.text(path) else { continue };
        let Ok(doc) = Document::parse(txt) else { continue };
        let pp = parts(&pkg, path);
        let mut rd = Reader::new(&pkg, path, &pp, &mut deck.media, &mut media_ix);
        let bg = rd.background(&doc, size);
        if let Some(tree) = doc.descendants().find(|n| n.has_tag_name_local("spTree")) {
            rd.walk(tree, Xf::ID);
        }
        // titre : premier espace réservé de titre
        let title = doc
            .descendants()
            .filter(|n| n.has_tag_name_local("sp"))
            .find(|sp| matches!(Reader::ph_of(*sp).map(|(t, _)| t).as_deref(), Some("title" | "ctrTitle")))
            .map(|sp| sp.descendants().filter(|n| n.has_tag_name_local("t")).filter_map(|t| t.text()).collect::<Vec<_>>().join(""))
            .unwrap_or_default();
        let skipped = rd.skipped;
        let items = std::mem::take(&mut rd.items);
        drop(rd);
        deck.skipped += skipped;
        deck.slides.push(PSlide { number: k + 1, title: title.trim().to_string(), size, bg, items });
    }
    Ok(deck)
}

/// Formes copiées depuis Office (format de presse-papiers « Art::GVML ClipFormat »,
/// un zip qui contient un dessin DrawingML). Renvoie une « diapositive » à l'emprise des formes.
pub fn load_gvml(bytes: &[u8]) -> Result<Deck, String> {
    let pkg = Pkg::open(bytes)?;
    let part = pkg
        .files
        .keys()
        .filter(|k| k.contains("drawings/") && k.ends_with(".xml") && !k.contains("_rels"))
        .min()
        .cloned()
        .ok_or("Formes Office introuvables dans le presse-papiers.")?;
    let txt = pkg.text(&part).ok_or("Formes Office illisibles.")?;
    let doc = Document::parse(txt).map_err(|e| e.to_string())?;
    let mut deck = Deck::default();
    let mut media_ix = HashMap::new();
    let theme = pkg.files.keys().find(|k| k.contains("theme/") && k.ends_with(".xml") && !k.contains("_rels")).cloned();
    let pp = Parts { layout: None, master: None, theme };
    let mut rd = Reader::new(&pkg, &part, &pp, &mut deck.media, &mut media_ix);
    let root = doc.descendants().find(|n| n.has_tag_name_local("lockedCanvas")).ok_or("Formes Office illisibles.")?;
    rd.walk(root, Xf::ID);
    let skipped = rd.skipped;
    let mut items = std::mem::take(&mut rd.items);
    drop(rd);
    if items.is_empty() {
        return Err("Aucune forme reconnue dans le presse-papiers.".into());
    }
    let mut bb = items[0].rect;
    for it in &items {
        bb = bb.union(it.rect);
    }
    for it in items.iter_mut() {
        offset_item(it, -bb.min.to_vec2());
    }
    deck.skipped = skipped;
    deck.slides.push(PSlide { number: 1, title: String::new(), size: bb.size(), bg: Color32::TRANSPARENT, items });
    Ok(deck)
}

pub fn offset_item(it: &mut PItem, d: Vec2) {
    it.rect = it.rect.translate(d);
    match &mut it.kind {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_paths() {
        assert_eq!(resolve("ppt/slides", "../slideLayouts/slideLayout1.xml"), "ppt/slideLayouts/slideLayout1.xml");
        assert_eq!(resolve("", "ppt/presentation.xml"), "ppt/presentation.xml");
        assert_eq!(resolve("ppt/slides", "/ppt/media/image1.png"), "ppt/media/image1.png");
    }

    #[test]
    fn colors() {
        let c = rgb_hex("4472C4").unwrap();
        let (h, s, l) = to_hsl(c);
        let d = from_hsl(h, s, l, 255);
        assert!((c.r() as i32 - d.r() as i32).abs() <= 1 && (c.b() as i32 - d.b() as i32).abs() <= 1);
    }

    #[test]
    fn gvml_clipboard() {
        use std::io::Write;
        let xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/lockedCanvas"><lc:lockedCanvas xmlns:lc="http://schemas.openxmlformats.org/drawingml/2006/lockedCanvas">
<a:nvGrpSpPr><a:cNvPr id="0" name=""/><a:cNvGrpSpPr/></a:nvGrpSpPr><a:grpSpPr bwMode="auto"><a:xfrm><a:off x="1000000" y="1000000"/><a:ext cx="3000000" cy="1000000"/><a:chOff x="1000000" y="1000000"/><a:chExt cx="3000000" cy="1000000"/></a:xfrm></a:grpSpPr>
<a:sp><a:nvSpPr><a:cNvPr id="2" name="Ellipse 1"/><a:cNvSpPr/></a:nvSpPr><a:spPr><a:xfrm><a:off x="1000000" y="1000000"/><a:ext cx="1000000" cy="1000000"/></a:xfrm><a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom></a:spPr>
<a:style><a:lnRef idx="2"><a:schemeClr val="accent1"><a:shade val="50000"/></a:schemeClr></a:lnRef><a:fillRef idx="1"><a:schemeClr val="accent1"/></a:fillRef><a:effectRef idx="0"><a:schemeClr val="accent1"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="lt1"/></a:fontRef></a:style>
<a:txSp><a:txBody><a:bodyPr/><a:p><a:r><a:rPr lang="fr-FR"/><a:t>A</a:t></a:r></a:p></a:txBody></a:txSp></a:sp>
<a:cxnSp><a:nvCxnSpPr><a:cNvPr id="3" name="Connecteur"/><a:cNvCxnSpPr/></a:nvCxnSpPr><a:spPr><a:xfrm><a:off x="2000000" y="1500000"/><a:ext cx="2000000" cy="0"/></a:xfrm><a:prstGeom prst="straightConnector1"><a:avLst/></a:prstGeom><a:ln w="25400"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill><a:tailEnd type="triangle"/></a:ln></a:spPr></a:cxnSp>
</lc:lockedCanvas></a:graphicData></a:graphic>"#;
        let mut buf = Vec::new();
        {
            let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            z.start_file("clipboard/drawings/drawing1.xml", zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(xml.as_bytes()).unwrap();
            z.finish().unwrap();
        }
        // GlobalSize arrondit : octets en trop après le zip
        buf.extend_from_slice(&[0u8; 13]);
        let d = load_gvml(&buf).unwrap();
        let s = &d.slides[0];
        assert_eq!(s.items.len(), 2);
        assert!(matches!(&s.items[0].kind, Kind::Shape { shape: ShapeKind::Ellipse, text, .. } if text == "A"));
        assert!(matches!(s.items[1].kind, Kind::Arrow { end: Head::Arrow, .. }));
        // emprise ramenée à l'origine : 3 000 000 EMU de large ≈ 236 pt
        assert!((s.size.x - 3_000_000.0 / EMU_PT).abs() < 0.5, "{:?}", s.size);
    }

    /// Présentation de test : ARDOISE_TEST_PPTX=chemin cargo test pptx -- --nocapture
    #[test]
    fn sample_file() {
        let Ok(p) = std::env::var("ARDOISE_TEST_PPTX") else { return };
        let bytes = std::fs::read(p).unwrap();
        let d = load_pptx(&bytes).unwrap();
        for s in &d.slides {
            println!("--- {} « {} » bg {:?}", s.number, s.title, s.bg);
            for it in &s.items {
                let k = match &it.kind {
                    Kind::Shape { shape, text, fill, .. } => format!("Shape {shape:?} fill {fill:?} « {text} »"),
                    Kind::Text { text, size, color, .. } => format!("Text {size} {color:?} « {} »", text.replace('\n', " | ")),
                    Kind::Arrow { start, end, route, .. } => format!("Arrow {start:?}->{end:?} {route:?}"),
                    Kind::Pen { points, .. } => format!("Pen {} pts", points.len()),
                    Kind::Image { asset, .. } => format!("Image #{asset}"),
                    Kind::Table { cells, .. } => format!("Table {}x{}", cells.len(), cells[0].len()),
                    _ => "?".into(),
                };
                println!("  {:?} rot {:.2} {k}", it.rect, it.rotation);
            }
        }
        println!("skipped {}", d.skipped);
    }
}
