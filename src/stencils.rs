//! Bibliothèque de formes vectorielles (style draw.io / Visio).
//! Chaque forme est décrite dans un carré unité [0,1]² puis projetée dans son rectangle.

use crate::model::ShapeKind;
use egui::epaint::Mesh;
use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    None,
    Fill,
    Shade,
    Light,
    Ink,
    White,
}

pub struct Part {
    pub pts: Vec<Pos2>,
    pub closed: bool,
    pub fill: Tone,
    pub line: Tone,
    pub w: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LabelPos {
    Center,
    Below,
    Top,
}

/// Géométrie en coordonnées unité, avec la taille réelle pour garder des arrondis circulaires.
struct G {
    s: Vec2,
    parts: Vec<Part>,
}

fn arc(cx: f32, cy: f32, rx: f32, ry: f32, a0: f32, a1: f32, n: usize) -> Vec<Pos2> {
    (0..=n)
        .map(|i| {
            let a = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
            pos2(cx + a.cos() * rx, cy + a.sin() * ry)
        })
        .collect()
}

fn pts(v: &[(f32, f32)]) -> Vec<Pos2> {
    v.iter().map(|(x, y)| pos2(*x, *y)).collect()
}

impl G {
    fn new(s: Vec2) -> Self {
        Self { s: s.max(vec2(1.0, 1.0)), parts: Vec::new() }
    }
    fn part(&mut self, pts: Vec<Pos2>, closed: bool, fill: Tone, line: Tone, w: f32) {
        self.parts.push(Part { pts, closed, fill, line, w });
    }
    fn poly(&mut self, fill: Tone, v: &[(f32, f32)]) {
        self.part(pts(v), true, fill, Tone::Ink, 1.0);
    }
    fn polyv(&mut self, fill: Tone, v: Vec<Pos2>) {
        self.part(v, true, fill, Tone::Ink, 1.0);
    }
    fn line(&mut self, v: &[(f32, f32)]) {
        self.part(pts(v), false, Tone::None, Tone::Ink, 1.0);
    }
    fn line_w(&mut self, v: &[(f32, f32)], w: f32) {
        self.part(pts(v), false, Tone::None, Tone::Ink, w);
    }
    fn rect(&mut self, fill: Tone, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.poly(fill, &[(x0, y0), (x1, y0), (x1, y1), (x0, y1)]);
    }
    fn rect_nl(&mut self, fill: Tone, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.part(pts(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)]), true, fill, Tone::None, 1.0);
    }
    /// Rectangle arrondi ; `f` = rayon en fraction de la plus petite dimension réelle.
    fn rrect_pts(&self, x0: f32, y0: f32, x1: f32, y1: f32, f: f32) -> Vec<Pos2> {
        let w = (x1 - x0) * self.s.x;
        let h = (y1 - y0) * self.s.y;
        let r = (w.min(h) * f).min(w.min(h) / 2.0);
        let (rx, ry) = (r / self.s.x, r / self.s.y);
        let mut v = Vec::new();
        v.extend(arc(x1 - rx, y0 + ry, rx, ry, -90.0, 0.0, 6));
        v.extend(arc(x1 - rx, y1 - ry, rx, ry, 0.0, 90.0, 6));
        v.extend(arc(x0 + rx, y1 - ry, rx, ry, 90.0, 180.0, 6));
        v.extend(arc(x0 + rx, y0 + ry, rx, ry, 180.0, 270.0, 6));
        v
    }
    fn rrect(&mut self, fill: Tone, x0: f32, y0: f32, x1: f32, y1: f32, f: f32) {
        let v = self.rrect_pts(x0, y0, x1, y1, f);
        self.polyv(fill, v);
    }
    fn ellipse(&mut self, fill: Tone, cx: f32, cy: f32, rx: f32, ry: f32) {
        let mut v = arc(cx, cy, rx, ry, 0.0, 360.0, 48);
        v.pop();
        self.polyv(fill, v);
    }
    /// Cercle (rayon relatif à la plus petite dimension).
    fn circle(&mut self, fill: Tone, cx: f32, cy: f32, r: f32) {
        let m = self.s.x.min(self.s.y);
        self.ellipse(fill, cx, cy, r * m / self.s.x, r * m / self.s.y);
    }
    fn dot(&mut self, tone: Tone, cx: f32, cy: f32, r: f32) {
        let m = self.s.x.min(self.s.y);
        let mut v = arc(cx, cy, r * m / self.s.x, r * m / self.s.y, 0.0, 360.0, 16);
        v.pop();
        self.part(v, true, tone, Tone::None, 1.0);
    }
    fn arc_line(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, a0: f32, a1: f32, w: f32) {
        self.part(arc(cx, cy, rx, ry, a0, a1, 18), false, Tone::None, Tone::Ink, w);
    }
    /// Petite flèche pleine (de a vers b).
    fn arrow(&mut self, a: (f32, f32), b: (f32, f32), tone: Tone) {
        let (a, b) = (pos2(a.0, a.1), pos2(b.0, b.1));
        // en pixels réels pour que la pointe garde sa forme
        let sa = pos2(a.x * self.s.x, a.y * self.s.y);
        let sb = pos2(b.x * self.s.x, b.y * self.s.y);
        let d = sb - sa;
        let len = d.length().max(0.001);
        let dir = d / len;
        let perp = vec2(-dir.y, dir.x);
        let hs = (self.s.x.min(self.s.y) * 0.13).min(len * 0.5);
        let base = sb - dir * hs;
        let (sx, sy) = (self.s.x, self.s.y);
        let un = move |p: Pos2| pos2(p.x / sx, p.y / sy);
        self.part(vec![a, un(base)], false, Tone::None, if tone == Tone::White { Tone::White } else { Tone::Ink }, 1.6);
        let tri = vec![b, un(base + perp * hs * 0.6), un(base - perp * hs * 0.6)];
        self.part(tri, true, tone, Tone::None, 1.0);
    }
}

/// Corps de vanne : deux triangles tête-bêche (symbole normalisé).
fn valve_body(g: &mut G, left: Tone, right: Tone) {
    g.poly(left, &[(0.04, 0.24), (0.5, 0.5), (0.04, 0.76)]);
    g.poly(right, &[(0.96, 0.24), (0.5, 0.5), (0.96, 0.76)]);
}

/// Hachures de sol (appuis, encastrements).
fn hatch(g: &mut G, x0: f32, x1: f32, y0: f32, y1: f32) {
    let n = 6;
    for k in 0..n {
        let x = x0 + (x1 - x0) * (k as f32 + 0.5) / n as f32;
        g.line(&[(x, y0), (x - (y1 - y0) * 0.6, y1)]);
    }
}

fn document_pts(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Pos2> {
    let mut v = vec![pos2(x0, y0), pos2(x1, y0)];
    let h = y1 - y0;
    let base = y1 - h * 0.12;
    for i in 0..=24 {
        let t = i as f32 / 24.0;
        let x = x1 - (x1 - x0) * t;
        let y = base + (t * std::f32::consts::TAU).sin() * h * 0.08;
        v.push(pos2(x, y));
    }
    v
}

fn cylinder(g: &mut G, x0: f32, y0: f32, x1: f32, y1: f32, bands: &[f32]) {
    let cx = (x0 + x1) / 2.0;
    let rx = (x1 - x0) / 2.0;
    let ry = ((y1 - y0) * 0.13).min(rx * g.s.x / g.s.y * 0.5);
    let mut body = arc(cx, y0 + ry, rx, ry, 180.0, 360.0, 20);
    body.extend(arc(cx, y1 - ry, rx, ry, 0.0, 180.0, 20));
    g.polyv(Tone::Fill, body);
    for b in bands {
        let y = y0 + ry + (y1 - y0 - 2.0 * ry) * b;
        g.part(arc(cx, y, rx, ry, 0.0, 180.0, 20), false, Tone::None, Tone::Ink, 1.0);
    }
    g.ellipse(Tone::Light, cx, y0 + ry, rx, ry);
}

fn cube(g: &mut G) {
    g.poly(Tone::Light, &[(0.5, 0.06), (0.92, 0.27), (0.5, 0.48), (0.08, 0.27)]);
    g.poly(Tone::Fill, &[(0.08, 0.27), (0.5, 0.48), (0.5, 0.94), (0.08, 0.73)]);
    g.poly(Tone::Shade, &[(0.5, 0.48), (0.92, 0.27), (0.92, 0.73), (0.5, 0.94)]);
}

fn cloud_pts() -> Vec<Pos2> {
    let mut v = vec![pos2(0.2, 0.82)];
    v.extend(arc(0.8, 0.62, 0.2, 0.2, 90.0, -80.0, 14));
    v.extend(arc(0.6, 0.38, 0.22, 0.22, -10.0, -170.0, 16));
    v.extend(arc(0.33, 0.45, 0.16, 0.16, -60.0, -190.0, 12));
    v.extend(arc(0.2, 0.64, 0.18, 0.18, -110.0, -270.0, 12));
    v
}

fn user(g: &mut G, cx: f32, s: f32, tone: Tone) {
    g.circle(tone, cx, 0.3 * s + (1.0 - s) * 0.4, 0.19 * s);
    let top = 0.55 * s + (1.0 - s) * 0.5;
    let body = arc(cx, 0.98, 0.37 * s, 0.98 - top, 180.0, 360.0, 20);
    g.polyv(tone, body);
}

fn star_pts(n: usize, inner: f32) -> Vec<Pos2> {
    (0..n * 2)
        .map(|i| {
            let a = (i as f32 * 180.0 / n as f32 - 90.0).to_radians();
            let r = if i % 2 == 0 { 0.5 } else { 0.5 * inner };
            pos2(0.5 + a.cos() * r, 0.52 + a.sin() * r)
        })
        .collect()
}

fn regular(n: usize, rot: f32) -> Vec<Pos2> {
    (0..n)
        .map(|i| {
            let a = (rot + i as f32 * 360.0 / n as f32).to_radians();
            pos2(0.5 + a.cos() * 0.5, 0.5 + a.sin() * 0.5)
        })
        .collect()
}

pub fn parts(kind: ShapeKind, size: Vec2) -> Vec<Part> {
    use ShapeKind::*;
    let mut g = G::new(size);
    match kind {
        // ------------------------------------------------ formes de base
        Rect => g.rect(Tone::Fill, 0.0, 0.0, 1.0, 1.0),
        RoundRect => g.rrect(Tone::Fill, 0.0, 0.0, 1.0, 1.0, 0.2),
        Ellipse => g.ellipse(Tone::Fill, 0.5, 0.5, 0.5, 0.5),
        Diamond => g.poly(Tone::Fill, &[(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)]),
        Triangle => g.poly(Tone::Fill, &[(0.5, 0.0), (1.0, 1.0), (0.0, 1.0)]),
        RightTriangle => g.poly(Tone::Fill, &[(0.0, 0.0), (1.0, 1.0), (0.0, 1.0)]),
        Hexagon => g.poly(Tone::Fill, &[(0.22, 0.0), (0.78, 0.0), (1.0, 0.5), (0.78, 1.0), (0.22, 1.0), (0.0, 0.5)]),
        Octagon => g.poly(Tone::Fill, &[(0.3, 0.0), (0.7, 0.0), (1.0, 0.3), (1.0, 0.7), (0.7, 1.0), (0.3, 1.0), (0.0, 0.7), (0.0, 0.3)]),
        Pentagon => g.polyv(Tone::Fill, regular(5, -90.0)),
        Parallelogram => g.poly(Tone::Fill, &[(0.2, 0.0), (1.0, 0.0), (0.8, 1.0), (0.0, 1.0)]),
        Trapezoid => g.poly(Tone::Fill, &[(0.2, 0.0), (0.8, 0.0), (1.0, 1.0), (0.0, 1.0)]),
        Star => g.polyv(Tone::Fill, star_pts(5, 0.45)),
        Cross => g.poly(Tone::Fill, &[(0.33, 0.0), (0.67, 0.0), (0.67, 0.33), (1.0, 0.33), (1.0, 0.67), (0.67, 0.67), (0.67, 1.0), (0.33, 1.0), (0.33, 0.67), (0.0, 0.67), (0.0, 0.33), (0.33, 0.33)]),
        Cloud | NetCloud => g.polyv(Tone::Fill, cloud_pts()),
        Callout => {
            let mut w = g.rrect_pts(0.0, 0.0, 1.0, 0.76, 0.12);
            // pointe insérée sur le bord bas (le contour va de droite à gauche en bas)
            let k = w.iter().position(|p| p.x <= 0.5 && p.y >= 0.75).unwrap_or(w.len() / 2);
            w.splice(k..k, [pos2(0.42, 0.76), pos2(0.22, 1.0), pos2(0.3, 0.76)]);
            g.polyv(Tone::Fill, w);
        }
        Cylinder => cylinder(&mut g, 0.0, 0.0, 1.0, 1.0, &[]),
        Cube | Vm => cube(&mut g),
        Note => {
            g.poly(Tone::Fill, &[(0.0, 0.0), (0.82, 0.0), (1.0, 0.18), (1.0, 1.0), (0.0, 1.0)]);
            g.poly(Tone::Shade, &[(0.82, 0.0), (0.82, 0.18), (1.0, 0.18)]);
        }
        Container => {
            g.rect(Tone::Fill, 0.0, 0.0, 1.0, 1.0);
            let h = (30.0 / g.s.y).min(0.4);
            g.rect(Tone::Shade, 0.0, 0.0, 1.0, h);
        }
        // ------------------------------------------------ organigramme
        Terminator => g.rrect(Tone::Fill, 0.0, 0.0, 1.0, 1.0, 0.5),
        Document => g.polyv(Tone::Fill, document_pts(0.0, 0.0, 1.0, 1.0)),
        MultiDocument => {
            g.polyv(Tone::Shade, document_pts(0.12, 0.0, 1.0, 0.86));
            g.polyv(Tone::Light, document_pts(0.06, 0.07, 0.94, 0.93));
            g.polyv(Tone::Fill, document_pts(0.0, 0.14, 0.88, 1.0));
        }
        PredefinedProcess => {
            g.rect(Tone::Fill, 0.0, 0.0, 1.0, 1.0);
            let d = (12.0 / g.s.x).min(0.15);
            g.line(&[(d, 0.0), (d, 1.0)]);
            g.line(&[(1.0 - d, 0.0), (1.0 - d, 1.0)]);
        }
        ManualInput => g.poly(Tone::Fill, &[(0.0, 0.28), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]),
        ManualOperation => g.poly(Tone::Fill, &[(0.0, 0.0), (1.0, 0.0), (0.82, 1.0), (0.18, 1.0)]),
        Delay => {
            let mut v = vec![pos2(0.0, 0.0), pos2(0.55, 0.0)];
            v.extend(arc(0.55, 0.5, 0.45, 0.5, -90.0, 90.0, 20));
            v.push(pos2(0.0, 1.0));
            g.polyv(Tone::Fill, v);
        }
        Display => {
            let mut v = vec![pos2(0.0, 0.5), pos2(0.2, 0.0), pos2(0.78, 0.0)];
            v.extend(arc(0.78, 0.5, 0.22, 0.5, -90.0, 90.0, 16));
            v.push(pos2(0.2, 1.0));
            g.polyv(Tone::Fill, v);
        }
        InternalStorage => {
            g.rect(Tone::Fill, 0.0, 0.0, 1.0, 1.0);
            let dx = (14.0 / g.s.x).min(0.2);
            let dy = (14.0 / g.s.y).min(0.2);
            g.line(&[(dx, 0.0), (dx, 1.0)]);
            g.line(&[(0.0, dy), (1.0, dy)]);
        }
        OffPage => g.poly(Tone::Fill, &[(0.0, 0.0), (1.0, 0.0), (1.0, 0.68), (0.5, 1.0), (0.0, 0.68)]),
        Card => g.poly(Tone::Fill, &[(0.2, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (0.0, 0.25)]),
        // ------------------------------------------------ flèches pleines
        ArrowRight => g.poly(Tone::Fill, &[(0.0, 0.3), (0.6, 0.3), (0.6, 0.0), (1.0, 0.5), (0.6, 1.0), (0.6, 0.7), (0.0, 0.7)]),
        ArrowLeft => g.poly(Tone::Fill, &[(1.0, 0.3), (0.4, 0.3), (0.4, 0.0), (0.0, 0.5), (0.4, 1.0), (0.4, 0.7), (1.0, 0.7)]),
        ArrowUp => g.poly(Tone::Fill, &[(0.3, 1.0), (0.3, 0.4), (0.0, 0.4), (0.5, 0.0), (1.0, 0.4), (0.7, 0.4), (0.7, 1.0)]),
        ArrowDown => g.poly(Tone::Fill, &[(0.3, 0.0), (0.3, 0.6), (0.0, 0.6), (0.5, 1.0), (1.0, 0.6), (0.7, 0.6), (0.7, 0.0)]),
        ArrowDouble => g.poly(Tone::Fill, &[(0.0, 0.5), (0.25, 0.0), (0.25, 0.3), (0.75, 0.3), (0.75, 0.0), (1.0, 0.5), (0.75, 1.0), (0.75, 0.7), (0.25, 0.7), (0.25, 1.0)]),
        Chevron => g.poly(Tone::Fill, &[(0.0, 0.0), (0.7, 0.0), (1.0, 0.5), (0.7, 1.0), (0.0, 1.0), (0.3, 0.5)]),
        // ------------------------------------------------ UML
        Actor => {
            g.circle(Tone::Fill, 0.5, 0.14, 0.12);
            g.line_w(&[(0.5, 0.26), (0.5, 0.62)], 1.4);
            g.line_w(&[(0.18, 0.4), (0.82, 0.4)], 1.4);
            g.line_w(&[(0.22, 0.97), (0.5, 0.62), (0.78, 0.97)], 1.4);
        }
        ClassBox => {
            g.rect(Tone::Fill, 0.0, 0.0, 1.0, 1.0);
            let h = (30.0 / g.s.y).min(0.35);
            g.rect(Tone::Shade, 0.0, 0.0, 1.0, h);
            let y2 = h + (1.0 - h) * 0.45;
            g.line(&[(0.0, y2), (1.0, y2)]);
        }
        Package => {
            g.rect(Tone::Shade, 0.0, 0.0, 0.42, 0.16);
            g.rect(Tone::Fill, 0.0, 0.16, 1.0, 1.0);
        }
        // ------------------------------------------------ réseau & informatique
        Server => {
            g.rrect(Tone::Fill, 0.12, 0.04, 0.88, 0.96, 0.08);
            for y in [0.11, 0.39, 0.67] {
                g.rect(Tone::Light, 0.19, y, 0.81, y + 0.22);
                g.dot(Tone::Ink, 0.28, y + 0.11, 0.035);
                g.line(&[(0.42, y + 0.11), (0.72, y + 0.11)]);
            }
        }
        Tower => {
            g.rrect(Tone::Fill, 0.24, 0.03, 0.76, 0.97, 0.1);
            g.rect(Tone::Light, 0.32, 0.1, 0.68, 0.32);
            g.line(&[(0.36, 0.17), (0.64, 0.17)]);
            g.line(&[(0.36, 0.25), (0.64, 0.25)]);
            g.circle(Tone::Light, 0.5, 0.8, 0.06);
            g.dot(Tone::Ink, 0.5, 0.8, 0.025);
        }
        Rack => {
            g.rect(Tone::Shade, 0.14, 0.02, 0.86, 0.98);
            for i in 0..6 {
                let y = 0.07 + i as f32 * 0.148;
                g.rect(Tone::Fill, 0.2, y, 0.8, y + 0.12);
                g.dot(Tone::Ink, 0.27, y + 0.06, 0.025);
            }
        }
        Desktop => {
            g.rrect(Tone::Fill, 0.02, 0.1, 0.7, 0.66, 0.06);
            g.rect(Tone::Light, 0.07, 0.15, 0.65, 0.6);
            g.poly(Tone::Shade, &[(0.31, 0.66), (0.41, 0.66), (0.44, 0.82), (0.28, 0.82)]);
            g.rect(Tone::Fill, 0.18, 0.82, 0.54, 0.88);
            g.rrect(Tone::Fill, 0.76, 0.18, 0.98, 0.9, 0.12);
            g.line(&[(0.8, 0.3), (0.94, 0.3)]);
            g.dot(Tone::Ink, 0.87, 0.78, 0.025);
        }
        Monitor => {
            g.rrect(Tone::Fill, 0.03, 0.08, 0.97, 0.7, 0.05);
            g.rect(Tone::Light, 0.09, 0.14, 0.91, 0.63);
            g.poly(Tone::Shade, &[(0.43, 0.7), (0.57, 0.7), (0.61, 0.86), (0.39, 0.86)]);
            g.rect(Tone::Fill, 0.25, 0.86, 0.75, 0.93);
        }
        Laptop => {
            g.rrect(Tone::Fill, 0.14, 0.1, 0.86, 0.68, 0.06);
            g.rect(Tone::Light, 0.19, 0.15, 0.81, 0.63);
            g.poly(Tone::Fill, &[(0.06, 0.71), (0.94, 0.71), (1.0, 0.86), (0.0, 0.86)]);
            g.line(&[(0.42, 0.79), (0.58, 0.79)]);
        }
        Tablet => {
            g.rrect(Tone::Fill, 0.17, 0.03, 0.83, 0.97, 0.12);
            g.rect(Tone::Light, 0.22, 0.09, 0.78, 0.85);
            g.dot(Tone::Ink, 0.5, 0.91, 0.03);
        }
        Smartphone => {
            g.rrect(Tone::Fill, 0.27, 0.02, 0.73, 0.98, 0.18);
            g.rect(Tone::Light, 0.31, 0.1, 0.69, 0.86);
            g.line(&[(0.45, 0.06), (0.55, 0.06)]);
            g.dot(Tone::Ink, 0.5, 0.92, 0.03);
        }
        Printer => {
            g.rect(Tone::White, 0.27, 0.04, 0.73, 0.34);
            g.rrect(Tone::Fill, 0.04, 0.3, 0.96, 0.74, 0.1);
            g.rect(Tone::Shade, 0.18, 0.62, 0.82, 0.74);
            g.rect(Tone::White, 0.27, 0.68, 0.73, 0.96);
            g.line(&[(0.34, 0.78), (0.66, 0.78)]);
            g.line(&[(0.34, 0.86), (0.6, 0.86)]);
            g.dot(Tone::Ink, 0.85, 0.42, 0.03);
        }
        Firewall => {
            g.rect(Tone::Fill, 0.04, 0.16, 0.96, 0.84);
            for y in [0.385, 0.615] {
                g.line(&[(0.04, y), (0.96, y)]);
            }
            for x in [0.35, 0.66] {
                g.line(&[(x, 0.16), (x, 0.385)]);
                g.line(&[(x, 0.615), (x, 0.84)]);
            }
            for x in [0.2, 0.5, 0.8] {
                g.line(&[(x, 0.385), (x, 0.615)]);
            }
        }
        Router => {
            g.circle(Tone::Fill, 0.5, 0.5, 0.46);
            g.arrow((0.24, 0.38), (0.76, 0.38), Tone::Ink);
            g.arrow((0.76, 0.62), (0.24, 0.62), Tone::Ink);
        }
        Switch => {
            g.rrect(Tone::Fill, 0.02, 0.24, 0.98, 0.76, 0.12);
            g.arrow((0.1, 0.4), (0.44, 0.4), Tone::Ink);
            g.arrow((0.9, 0.4), (0.56, 0.4), Tone::Ink);
            g.arrow((0.44, 0.6), (0.1, 0.6), Tone::Ink);
            g.arrow((0.56, 0.6), (0.9, 0.6), Tone::Ink);
        }
        WifiAp => {
            g.rrect(Tone::Fill, 0.12, 0.64, 0.88, 0.88, 0.25);
            g.dot(Tone::Ink, 0.25, 0.76, 0.025);
            g.dot(Tone::Ink, 0.35, 0.76, 0.025);
            for r in [0.12, 0.24, 0.36] {
                g.arc_line(0.5, 0.56, r * g.s.y.min(g.s.x) / g.s.x, r * g.s.y.min(g.s.x) / g.s.y, 220.0, 320.0, 1.6);
            }
        }
        Internet => {
            g.circle(Tone::Fill, 0.5, 0.5, 0.46);
            let m = g.s.x.min(g.s.y);
            let (rx, ry) = (0.46 * m / g.s.x, 0.46 * m / g.s.y);
            g.part(arc(0.5, 0.5, rx * 0.45, ry, 0.0, 360.0, 36), true, Tone::None, Tone::Ink, 1.0);
            g.line(&[(0.5, 0.5 - ry), (0.5, 0.5 + ry)]);
            g.line(&[(0.5 - rx, 0.5), (0.5 + rx, 0.5)]);
            g.line(&[(0.5 - rx * 0.85, 0.5 - ry * 0.5), (0.5 + rx * 0.85, 0.5 - ry * 0.5)]);
            g.line(&[(0.5 - rx * 0.85, 0.5 + ry * 0.5), (0.5 + rx * 0.85, 0.5 + ry * 0.5)]);
        }
        Database => cylinder(&mut g, 0.12, 0.04, 0.88, 0.96, &[0.33, 0.66]),
        Storage => {
            g.rrect(Tone::Fill, 0.08, 0.1, 0.92, 0.9, 0.08);
            for i in 0..4 {
                let x = 0.16 + i as f32 * 0.18;
                g.rect(Tone::Light, x, 0.2, x + 0.13, 0.72);
                g.dot(Tone::Ink, x + 0.065, 0.8, 0.025);
            }
        }
        User => user(&mut g, 0.5, 1.0, Tone::Fill),
        Users => {
            user(&mut g, 0.64, 0.8, Tone::Shade);
            user(&mut g, 0.4, 0.92, Tone::Fill);
        }
        Lock => {
            g.arc_line(0.5, 0.42, 0.22, 0.28, 180.0, 360.0, 2.2);
            g.line_w(&[(0.28, 0.42), (0.28, 0.5)], 2.2);
            g.line_w(&[(0.72, 0.42), (0.72, 0.5)], 2.2);
            g.rrect(Tone::Fill, 0.16, 0.48, 0.84, 0.96, 0.12);
            g.dot(Tone::Ink, 0.5, 0.66, 0.06);
            g.rect_nl(Tone::Ink, 0.475, 0.66, 0.525, 0.82);
        }
        Key => {
            g.circle(Tone::Fill, 0.27, 0.5, 0.21);
            g.dot(Tone::White, 0.22, 0.5, 0.07);
            g.rect(Tone::Fill, 0.47, 0.45, 0.96, 0.55);
            g.rect(Tone::Fill, 0.74, 0.55, 0.81, 0.69);
            g.rect(Tone::Fill, 0.86, 0.55, 0.93, 0.65);
        }
        Shield => {
            g.poly(Tone::Fill, &[(0.5, 0.03), (0.9, 0.16), (0.88, 0.5), (0.78, 0.72), (0.5, 0.97), (0.22, 0.72), (0.12, 0.5), (0.1, 0.16)]);
            g.line_w(&[(0.32, 0.5), (0.45, 0.64), (0.7, 0.36)], 2.4);
        }
        Mail => {
            g.rect(Tone::Fill, 0.04, 0.18, 0.96, 0.82);
            g.line(&[(0.04, 0.18), (0.5, 0.55), (0.96, 0.18)]);
        }
        FileDoc => {
            g.poly(Tone::Fill, &[(0.18, 0.03), (0.64, 0.03), (0.82, 0.21), (0.82, 0.97), (0.18, 0.97)]);
            g.poly(Tone::Shade, &[(0.64, 0.03), (0.64, 0.21), (0.82, 0.21)]);
            for y in [0.4, 0.52, 0.64, 0.76] {
                g.line(&[(0.28, y), (0.72, y)]);
            }
        }
        Folder => {
            g.poly(Tone::Shade, &[(0.04, 0.14), (0.38, 0.14), (0.46, 0.25), (0.04, 0.25)]);
            g.rect(Tone::Fill, 0.04, 0.25, 0.96, 0.88);
        }
        Gear => {
            let n = 40;
            let v: Vec<Pos2> = (0..n)
                .map(|i| {
                    let a = (i as f32 * 360.0 / n as f32).to_radians();
                    let r = if (i / 2) % 2 == 0 { 0.47 } else { 0.36 };
                    let m = g.s.x.min(g.s.y);
                    pos2(0.5 + a.cos() * r * m / g.s.x, 0.5 + a.sin() * r * m / g.s.y)
                })
                .collect();
            g.polyv(Tone::Fill, v);
            g.circle(Tone::White, 0.5, 0.5, 0.14);
        }
        Containers => {
            for (x0, y0) in [(0.06, 0.52), (0.37, 0.52), (0.68, 0.52), (0.215, 0.26), (0.525, 0.26)] {
                g.rect(Tone::Fill, x0, y0, x0 + 0.27, y0 + 0.23);
                g.line(&[(x0 + 0.09, y0 + 0.04), (x0 + 0.09, y0 + 0.19)]);
                g.line(&[(x0 + 0.18, y0 + 0.04), (x0 + 0.18, y0 + 0.19)]);
            }
        }
        LoadBalancer => {
            g.circle(Tone::Fill, 0.5, 0.5, 0.46);
            g.dot(Tone::Ink, 0.24, 0.5, 0.05);
            for y in [0.28, 0.5, 0.72] {
                g.arrow((0.26, 0.5), (0.76, y), Tone::Ink);
            }
        }
        Camera => {
            g.poly(Tone::Fill, &[(0.08, 0.3), (0.68, 0.18), (0.74, 0.44), (0.14, 0.56)]);
            g.poly(Tone::Shade, &[(0.68, 0.18), (0.86, 0.2), (0.9, 0.42), (0.74, 0.44)]);
            g.line_w(&[(0.42, 0.5), (0.48, 0.82)], 2.0);
            g.rect(Tone::Fill, 0.33, 0.82, 0.63, 0.9);
        }
        DeskPhone => {
            g.poly(Tone::Fill, &[(0.12, 0.44), (0.88, 0.44), (0.95, 0.94), (0.05, 0.94)]);
            g.rrect(Tone::Shade, 0.04, 0.16, 0.96, 0.36, 0.5);
            for (i, x) in [0.38, 0.5, 0.62].iter().enumerate() {
                for y in [0.58, 0.69, 0.8] {
                    let _ = i;
                    g.dot(Tone::Ink, *x, y, 0.028);
                }
            }
        }
        Building => {
            g.rect(Tone::Fill, 0.2, 0.06, 0.8, 0.96);
            for y in [0.13, 0.3, 0.47, 0.64] {
                g.rect(Tone::Light, 0.29, y, 0.45, y + 0.1);
                g.rect(Tone::Light, 0.55, y, 0.71, y + 0.1);
            }
            g.rect(Tone::Shade, 0.42, 0.8, 0.58, 0.96);
        }
        Certificate => {
            g.rect(Tone::Fill, 0.04, 0.1, 0.96, 0.76);
            for (y, x1) in [(0.24, 0.62), (0.36, 0.55), (0.48, 0.6)] {
                g.line(&[(0.14, y), (x1, y)]);
            }
            g.poly(Tone::Shade, &[(0.68, 0.7), (0.66, 0.96), (0.73, 0.9), (0.8, 0.96), (0.8, 0.7)]);
            g.circle(Tone::Shade, 0.74, 0.62, 0.14);
        }
        Warning => {
            g.poly(Tone::Fill, &[(0.5, 0.05), (0.97, 0.92), (0.03, 0.92)]);
            g.rect_nl(Tone::Ink, 0.465, 0.34, 0.535, 0.66);
            g.dot(Tone::Ink, 0.5, 0.78, 0.045);
        }
        Terminal => {
            g.rrect(Tone::Fill, 0.03, 0.1, 0.97, 0.9, 0.08);
            g.part(pts(&[(0.17, 0.36), (0.33, 0.5), (0.17, 0.64)]), false, Tone::None, Tone::White, 2.0);
            g.part(pts(&[(0.4, 0.66), (0.62, 0.66)]), false, Tone::None, Tone::White, 2.0);
        }
        Code => {
            g.rrect(Tone::Fill, 0.02, 0.1, 0.98, 0.9, 0.1);
            g.line_w(&[(0.34, 0.3), (0.16, 0.5), (0.34, 0.7)], 2.0);
            g.line_w(&[(0.66, 0.3), (0.84, 0.5), (0.66, 0.7)], 2.0);
            g.line_w(&[(0.56, 0.24), (0.44, 0.76)], 2.0);
        }
        Chart => {
            g.rect(Tone::Fill, 0.04, 0.04, 0.96, 0.96);
            g.rect(Tone::Shade, 0.18, 0.56, 0.32, 0.86);
            g.rect(Tone::Shade, 0.43, 0.36, 0.57, 0.86);
            g.rect(Tone::Shade, 0.68, 0.2, 0.82, 0.86);
            g.line(&[(0.1, 0.12), (0.1, 0.88), (0.9, 0.88)]);
        }
        Clock => {
            g.circle(Tone::Fill, 0.5, 0.5, 0.46);
            g.line_w(&[(0.5, 0.5), (0.5, 0.22)], 1.8);
            g.line_w(&[(0.5, 0.5), (0.7, 0.6)], 1.8);
            g.dot(Tone::Ink, 0.5, 0.5, 0.035);
        }
        Antenna => {
            g.poly(Tone::Fill, &[(0.36, 0.96), (0.64, 0.96), (0.52, 0.42), (0.48, 0.42)]);
            g.dot(Tone::Ink, 0.5, 0.34, 0.06);
            let m = g.s.x.min(g.s.y);
            for r in [0.16, 0.3] {
                let (rx, ry) = (r * m / g.s.x, r * m / g.s.y);
                g.arc_line(0.5, 0.34, rx, ry, -40.0, 40.0, 1.6);
                g.arc_line(0.5, 0.34, rx, ry, 140.0, 220.0, 1.6);
            }
        }
        Ups => {
            g.rrect(Tone::Fill, 0.2, 0.04, 0.8, 0.96, 0.1);
            g.part(pts(&[(0.56, 0.18), (0.36, 0.54), (0.5, 0.54), (0.43, 0.84), (0.66, 0.44), (0.52, 0.44), (0.6, 0.18)]), true, Tone::Ink, Tone::None, 1.0);
        }
        // ------------------------------------------------ hydraulique (symboles type schéma P&ID)
        Pump => {
            g.line_w(&[(0.5, 0.08), (0.98, 0.08)], 1.4);
            g.circle(Tone::Fill, 0.5, 0.5, 0.42);
            g.poly(Tone::None, &[(0.34, 0.22), (0.82, 0.5), (0.34, 0.78)]);
        }
        GateValve => {
            g.line(&[(0.5, 0.5), (0.5, 0.14)]);
            g.line_w(&[(0.32, 0.14), (0.68, 0.14)], 1.6);
            valve_body(&mut g, Tone::Fill, Tone::Fill);
        }
        CheckValve => {
            valve_body(&mut g, Tone::Fill, Tone::Ink);
            g.line(&[(0.5, 0.2), (0.5, 0.8)]);
        }
        BallValve => {
            g.line(&[(0.5, 0.5), (0.5, 0.14)]);
            g.line_w(&[(0.5, 0.14), (0.78, 0.14)], 1.6);
            valve_body(&mut g, Tone::Fill, Tone::Fill);
            g.circle(Tone::Ink, 0.5, 0.5, 0.1);
        }
        ThreeWayValve => {
            g.poly(Tone::Fill, &[(0.04, 0.24), (0.5, 0.5), (0.04, 0.76)]);
            g.poly(Tone::Fill, &[(0.96, 0.24), (0.5, 0.5), (0.96, 0.76)]);
            g.poly(Tone::Fill, &[(0.26, 0.96), (0.5, 0.5), (0.74, 0.96)]);
            g.line(&[(0.5, 0.5), (0.5, 0.12)]);
            g.line_w(&[(0.34, 0.12), (0.66, 0.12)], 1.6);
        }
        ButterflyValve => {
            g.line_w(&[(0.14, 0.2), (0.14, 0.8)], 1.6);
            g.line_w(&[(0.86, 0.2), (0.86, 0.8)], 1.6);
            g.line(&[(0.0, 0.5), (0.14, 0.5)]);
            g.line(&[(0.86, 0.5), (1.0, 0.5)]);
            g.ellipse(Tone::Fill, 0.5, 0.5, 0.1, 0.3);
            g.line(&[(0.34, 0.78), (0.66, 0.22)]);
        }
        ReliefValve => {
            g.poly(Tone::Fill, &[(0.28, 0.98), (0.72, 0.98), (0.5, 0.58)]);
            g.poly(Tone::Fill, &[(0.98, 0.36), (0.98, 0.8), (0.5, 0.58)]);
            g.line(&[(0.5, 0.58), (0.5, 0.48), (0.38, 0.42), (0.62, 0.34), (0.38, 0.26), (0.62, 0.18), (0.5, 0.12), (0.5, 0.04)]);
        }
        PressureReducer => {
            valve_body(&mut g, Tone::Fill, Tone::Fill);
            g.arrow((0.2, 0.88), (0.82, 0.1), Tone::Ink);
        }
        Tank => {
            g.rrect(Tone::Fill, 0.16, 0.04, 0.84, 0.96, 0.3);
            g.line(&[(0.2, 0.42), (0.8, 0.42)]);
            for x in [0.32, 0.5, 0.68] {
                g.line_w(&[(x - 0.05, 0.5), (x + 0.05, 0.5)], 0.8);
            }
        }
        ExpansionVessel => {
            g.line(&[(0.5, 0.86), (0.5, 1.0)]);
            g.ellipse(Tone::Fill, 0.5, 0.46, 0.3, 0.4);
            g.line(&[(0.2, 0.46), (0.8, 0.46)]);
        }
        HeatExchanger => {
            g.circle(Tone::Fill, 0.5, 0.5, 0.42);
            g.line_w(&[(0.0, 0.5), (0.24, 0.5), (0.34, 0.3), (0.46, 0.7), (0.56, 0.3), (0.66, 0.7), (0.76, 0.5), (1.0, 0.5)], 1.3);
        }
        Filter => {
            g.poly(Tone::Fill, &[(0.5, 0.06), (0.94, 0.5), (0.5, 0.94), (0.06, 0.5)]);
            for k in 0..5 {
                let y = 0.16 + k as f32 * 0.16;
                g.line_w(&[(0.5, y), (0.5, y + 0.08)], 1.2);
            }
        }
        PressureGauge => {
            g.line(&[(0.5, 0.8), (0.5, 1.0)]);
            g.circle(Tone::Fill, 0.5, 0.44, 0.36);
            g.line_w(&[(0.5, 0.44), (0.7, 0.24)], 1.6);
            g.dot(Tone::Ink, 0.5, 0.44, 0.05);
        }
        FlowMeter => {
            g.line(&[(0.0, 0.5), (0.08, 0.5)]);
            g.line(&[(0.92, 0.5), (1.0, 0.5)]);
            g.circle(Tone::Fill, 0.5, 0.5, 0.42);
            g.arrow((0.24, 0.5), (0.78, 0.5), Tone::Ink);
        }
        Boiler => {
            g.rect(Tone::Fill, 0.14, 0.04, 0.86, 0.96);
            g.line(&[(0.3, 0.04), (0.3, 0.0)]);
            g.line(&[(0.7, 0.04), (0.7, 0.0)]);
            g.part(pts(&[(0.5, 0.42), (0.62, 0.62), (0.6, 0.78), (0.5, 0.84), (0.4, 0.78), (0.38, 0.62)]), true, Tone::Shade, Tone::Ink, 1.0);
        }
        Radiator => {
            g.rect(Tone::Fill, 0.04, 0.18, 0.96, 0.82);
            for k in 1..7 {
                let x = 0.04 + k as f32 * 0.92 / 7.0;
                g.line(&[(x, 0.26), (x, 0.74)]);
            }
        }
        Pipe => {
            g.rect(Tone::Fill, 0.0, 0.36, 1.0, 0.64);
        }
        PipeTee => {
            g.poly(Tone::Fill, &[(0.0, 0.36), (1.0, 0.36), (1.0, 0.64), (0.64, 0.64), (0.64, 1.0), (0.36, 1.0), (0.36, 0.64), (0.0, 0.64)]);
        }
        PipeElbow => {
            g.poly(Tone::Fill, &[(0.0, 0.36), (0.64, 0.36), (0.64, 1.0), (0.36, 1.0), (0.36, 0.64), (0.0, 0.64)]);
        }
        Compressor => {
            g.circle(Tone::Fill, 0.5, 0.5, 0.42);
            g.line(&[(0.22, 0.2), (0.8, 0.36)]);
            g.line(&[(0.22, 0.8), (0.8, 0.64)]);
        }
        Fan => {
            g.circle(Tone::Fill, 0.5, 0.5, 0.42);
            for a in [0.0f32, 120.0, 240.0] {
                let r = a.to_radians();
                let p = |d: f32, da: f32| (0.5 + (r + da).cos() * d, 0.5 + (r + da).sin() * d);
                g.poly(Tone::Shade, &[p(0.06, 0.0), p(0.34, -0.35), p(0.34, 0.25)]);
            }
            g.dot(Tone::Ink, 0.5, 0.5, 0.05);
        }
        Faucet => {
            g.rect(Tone::Fill, 0.04, 0.34, 0.6, 0.56);
            g.poly(Tone::Fill, &[(0.6, 0.34), (0.86, 0.34), (0.86, 0.8), (0.72, 0.8), (0.72, 0.56), (0.6, 0.56)]);
            g.line_w(&[(0.32, 0.34), (0.32, 0.14)], 1.6);
            g.line_w(&[(0.18, 0.14), (0.46, 0.14)], 1.8);
            g.dot(Tone::Ink, 0.79, 0.92, 0.04);
        }
        Motor => {
            g.circle(Tone::Fill, 0.5, 0.5, 0.42);
            g.line_w(&[(0.32, 0.68), (0.32, 0.32), (0.5, 0.54), (0.68, 0.32), (0.68, 0.68)], 1.6);
        }
        // ------------------------------------------------ ingénierie (mécanique, électricité)
        Spring => {
            let mut v = vec![(0.0, 0.5), (0.12, 0.5)];
            for k in 0..8 {
                v.push((0.17 + k as f32 * 0.09, if k % 2 == 0 { 0.2 } else { 0.8 }));
            }
            v.push((0.88, 0.5));
            v.push((1.0, 0.5));
            g.line_w(&v, 1.4);
        }
        Bearing => {
            g.circle(Tone::Fill, 0.5, 0.5, 0.46);
            g.circle(Tone::White, 0.5, 0.5, 0.22);
            for k in 0..10 {
                let a = (k as f32 * 36.0).to_radians();
                g.dot(Tone::Ink, 0.5 + a.cos() * 0.34, 0.5 + a.sin() * 0.34, 0.045);
            }
        }
        Actuator => {
            g.rect(Tone::Fill, 0.02, 0.28, 0.64, 0.72);
            g.line_w(&[(0.36, 0.3), (0.36, 0.7)], 2.0);
            g.rect(Tone::Shade, 0.36, 0.45, 0.98, 0.55);
            g.line(&[(0.1, 0.72), (0.1, 0.86)]);
            g.line(&[(0.56, 0.72), (0.56, 0.86)]);
        }
        PinSupport => {
            g.poly(Tone::Fill, &[(0.5, 0.2), (0.8, 0.66), (0.2, 0.66)]);
            g.circle(Tone::White, 0.5, 0.2, 0.06);
            g.line_w(&[(0.08, 0.66), (0.92, 0.66)], 1.4);
            hatch(&mut g, 0.08, 0.92, 0.66, 0.86);
        }
        FixedSupport => {
            g.line_w(&[(0.42, 0.06), (0.42, 0.94)], 1.6);
            for k in 0..7 {
                let y = 0.1 + k as f32 * 0.13;
                g.line(&[(0.42, y), (0.22, y + 0.12)]);
            }
            g.line_w(&[(0.42, 0.5), (0.96, 0.5)], 2.0);
        }
        Earth => {
            g.line_w(&[(0.5, 0.04), (0.5, 0.5)], 1.4);
            g.line_w(&[(0.14, 0.5), (0.86, 0.5)], 1.6);
            g.line_w(&[(0.28, 0.66), (0.72, 0.66)], 1.6);
            g.line_w(&[(0.42, 0.82), (0.58, 0.82)], 1.6);
        }
        Resistor => {
            g.line(&[(0.0, 0.5), (0.2, 0.5)]);
            g.rect(Tone::Fill, 0.2, 0.34, 0.8, 0.66);
            g.line(&[(0.8, 0.5), (1.0, 0.5)]);
        }
        Capacitor => {
            g.line(&[(0.0, 0.5), (0.42, 0.5)]);
            g.line_w(&[(0.42, 0.16), (0.42, 0.84)], 2.0);
            g.line_w(&[(0.58, 0.16), (0.58, 0.84)], 2.0);
            g.line(&[(0.58, 0.5), (1.0, 0.5)]);
        }
        Battery => {
            g.line(&[(0.0, 0.5), (0.36, 0.5)]);
            g.line_w(&[(0.36, 0.14), (0.36, 0.86)], 1.6);
            g.line_w(&[(0.5, 0.3), (0.5, 0.7)], 3.0);
            g.line_w(&[(0.64, 0.14), (0.64, 0.86)], 1.6);
            g.line_w(&[(0.78, 0.3), (0.78, 0.7)], 3.0);
            g.line(&[(0.78, 0.5), (1.0, 0.5)]);
        }
        ElecSwitch => {
            g.line(&[(0.0, 0.6), (0.26, 0.6)]);
            g.dot(Tone::Ink, 0.26, 0.6, 0.04);
            g.line_w(&[(0.26, 0.6), (0.7, 0.28)], 1.6);
            g.dot(Tone::Ink, 0.74, 0.6, 0.04);
            g.line(&[(0.74, 0.6), (1.0, 0.6)]);
        }
        Lamp => {
            g.line(&[(0.0, 0.5), (0.14, 0.5)]);
            g.line(&[(0.86, 0.5), (1.0, 0.5)]);
            g.circle(Tone::Fill, 0.5, 0.5, 0.36);
            g.line(&[(0.25, 0.25), (0.75, 0.75)]);
            g.line(&[(0.75, 0.25), (0.25, 0.75)]);
        }
        Diode => {
            g.line(&[(0.0, 0.5), (0.3, 0.5)]);
            g.poly(Tone::Ink, &[(0.3, 0.2), (0.68, 0.5), (0.3, 0.8)]);
            g.line_w(&[(0.68, 0.2), (0.68, 0.8)], 1.8);
            g.line(&[(0.68, 0.5), (1.0, 0.5)]);
        }
        Sensor => {
            g.line(&[(0.5, 0.78), (0.5, 1.0)]);
            g.circle(Tone::Fill, 0.5, 0.44, 0.34);
            g.line(&[(0.2, 0.44), (0.8, 0.44)]);
            g.arc_line(0.5, 0.44, 0.16, 0.16, 200.0, 340.0, 1.2);
        }
        Transformer => {
            g.line(&[(0.0, 0.5), (0.08, 0.5)]);
            g.line(&[(0.92, 0.5), (1.0, 0.5)]);
            g.circle(Tone::None, 0.36, 0.5, 0.28);
            g.circle(Tone::None, 0.64, 0.5, 0.28);
        }
        Gearbox => {
            g.rect(Tone::Fill, 0.12, 0.12, 0.88, 0.88);
            g.circle(Tone::Light, 0.38, 0.4, 0.17);
            g.circle(Tone::Light, 0.64, 0.64, 0.12);
            g.line_w(&[(0.0, 0.4), (0.12, 0.4)], 2.0);
            g.line_w(&[(0.88, 0.64), (1.0, 0.64)], 2.0);
        }
        IBeam => {
            g.poly(Tone::Fill, &[(0.12, 0.04), (0.88, 0.04), (0.88, 0.16), (0.56, 0.16), (0.56, 0.84), (0.88, 0.84), (0.88, 0.96), (0.12, 0.96), (0.12, 0.84), (0.44, 0.84), (0.44, 0.16), (0.12, 0.16)]);
        }
    }
    g.parts
}

impl ShapeKind {
    pub fn label(self) -> &'static str {
        use ShapeKind::*;
        match self {
            Rect => "Rectangle",
            RoundRect => "Rectangle arrondi",
            Ellipse => "Ellipse",
            Diamond => "Losange",
            Triangle => "Triangle",
            RightTriangle => "Triangle rectangle",
            Hexagon => "Hexagone",
            Octagon => "Octogone",
            Pentagon => "Pentagone",
            Parallelogram => "Parallélogramme",
            Trapezoid => "Trapèze",
            Star => "Étoile",
            Cross => "Croix",
            Cloud => "Nuage",
            Callout => "Bulle",
            Cylinder => "Cylindre",
            Cube => "Cube",
            Note => "Note pliée",
            Container => "Conteneur / zone",
            Terminator => "Début / fin",
            Document => "Document",
            MultiDocument => "Documents",
            PredefinedProcess => "Sous-processus",
            ManualInput => "Saisie manuelle",
            ManualOperation => "Opération manuelle",
            Delay => "Délai",
            Display => "Affichage",
            InternalStorage => "Stockage interne",
            OffPage => "Renvoi de page",
            Card => "Carte",
            ArrowRight => "Flèche droite",
            ArrowLeft => "Flèche gauche",
            ArrowUp => "Flèche haut",
            ArrowDown => "Flèche bas",
            ArrowDouble => "Double flèche",
            Chevron => "Chevron",
            Actor => "Acteur",
            ClassBox => "Classe",
            Package => "Paquetage",
            Server => "Serveur",
            Tower => "Serveur tour",
            Rack => "Baie",
            Desktop => "Poste de travail",
            Monitor => "Écran",
            Laptop => "Portable",
            Tablet => "Tablette",
            Smartphone => "Smartphone",
            Printer => "Imprimante",
            Firewall => "Pare-feu",
            Router => "Routeur",
            Switch => "Commutateur",
            WifiAp => "Borne Wi-Fi",
            Internet => "Internet",
            NetCloud => "Cloud",
            Database => "Base de données",
            Storage => "Stockage / NAS",
            User => "Utilisateur",
            Users => "Groupe",
            Lock => "Cadenas",
            Key => "Clé",
            Shield => "Sécurité",
            Mail => "Messagerie",
            FileDoc => "Fichier",
            Folder => "Dossier",
            Gear => "Service",
            Vm => "Machine virtuelle",
            Containers => "Conteneurs",
            LoadBalancer => "Répartiteur de charge",
            Camera => "Caméra",
            DeskPhone => "Téléphone IP",
            Building => "Site",
            Certificate => "Certificat",
            Warning => "Alerte",
            Terminal => "Terminal",
            Code => "Application",
            Chart => "Supervision",
            Clock => "Horloge / NTP",
            Antenna => "Antenne",
            Ups => "Onduleur",
            Pump => "Pompe",
            GateValve => "Vanne",
            CheckValve => "Clapet anti-retour",
            BallValve => "Vanne à boisseau",
            ThreeWayValve => "Vanne 3 voies",
            ButterflyValve => "Vanne papillon",
            ReliefValve => "Soupape de sécurité",
            PressureReducer => "Réducteur de pression",
            Tank => "Réservoir / cuve",
            ExpansionVessel => "Vase d'expansion",
            HeatExchanger => "Échangeur de chaleur",
            Filter => "Filtre",
            PressureGauge => "Manomètre",
            FlowMeter => "Débitmètre / compteur",
            Boiler => "Chaudière",
            Radiator => "Radiateur",
            Pipe => "Tuyau",
            PipeTee => "Té",
            PipeElbow => "Coude",
            Compressor => "Compresseur",
            Fan => "Ventilateur",
            Faucet => "Robinet",
            Motor => "Moteur",
            Spring => "Ressort",
            Bearing => "Roulement",
            Actuator => "Vérin",
            PinSupport => "Appui articulé",
            FixedSupport => "Encastrement",
            Earth => "Terre",
            Resistor => "Résistance",
            Capacitor => "Condensateur",
            Battery => "Batterie",
            ElecSwitch => "Interrupteur",
            Lamp => "Lampe",
            Diode => "Diode",
            Sensor => "Capteur",
            Transformer => "Transformateur",
            Gearbox => "Réducteur / boîte",
            IBeam => "Poutre IPN",
        }
    }

    pub fn is_it(self) -> bool {
        LIBRARY[4].1.contains(&self)
    }

    /// Symbole technique (hydraulique, ingénierie) : libellé dessous, taille d'icône.
    pub fn is_tech(self) -> bool {
        LIBRARY[5].1.contains(&self) || LIBRARY[6].1.contains(&self)
    }

    pub fn label_pos(self) -> LabelPos {
        use ShapeKind::*;
        match self {
            Container | ClassBox => LabelPos::Top,
            Actor => LabelPos::Below,
            k if k.is_it() || k.is_tech() => LabelPos::Below,
            _ => LabelPos::Center,
        }
    }

    pub fn is_round(self) -> bool {
        matches!(self, ShapeKind::Ellipse | ShapeKind::Router | ShapeKind::Internet | ShapeKind::LoadBalancer | ShapeKind::Clock)
    }

    /// Taille par défaut à l'insertion (pixels écran).
    pub fn default_size(self) -> Vec2 {
        use ShapeKind::*;
        match self {
            k if k.is_it() => match k {
                Switch | Firewall | Mail => vec2(96.0, 72.0),
                _ => vec2(72.0, 72.0),
            },
            Pipe => vec2(140.0, 36.0),
            GateValve | CheckValve | BallValve | ButterflyValve | PressureReducer | Resistor | Capacitor | Battery | ElecSwitch | Diode | Spring | Actuator => vec2(96.0, 60.0),
            k if k.is_tech() => vec2(72.0, 72.0),
            Actor => vec2(44.0, 80.0),
            Container => vec2(360.0, 240.0),
            ClassBox => vec2(170.0, 130.0),
            Ellipse | Diamond | Hexagon | Octagon | Pentagon | Star | Cross | Triangle | RightTriangle | Cube | Cylinder => vec2(110.0, 110.0),
            ArrowUp | ArrowDown => vec2(70.0, 110.0),
            ArrowRight | ArrowLeft | ArrowDouble | Chevron => vec2(130.0, 70.0),
            _ => vec2(160.0, 90.0),
        }
    }

    pub fn default_fill(self) -> Color32 {
        use ShapeKind::*;
        match self {
            Firewall => Color32::from_rgb(255, 204, 170),
            Warning => Color32::from_rgb(255, 224, 102),
            Terminal => Color32::from_rgb(45, 52, 64),
            Shield => Color32::from_rgb(200, 230, 201),
            Lock | Key => Color32::from_rgb(255, 236, 179),
            Mail | FileDoc | Certificate | Chart | Clock | Printer => Color32::WHITE,
            Folder => Color32::from_rgb(255, 213, 128),
            Building | Gear => Color32::from_rgb(207, 216, 220),
            User | Users => Color32::from_rgb(187, 222, 251),
            Cloud | NetCloud => Color32::from_rgb(227, 242, 253),
            k if k.is_it() => Color32::from_rgb(214, 230, 251),
            Boiler => Color32::from_rgb(255, 224, 178),
            Pipe | PipeTee | PipeElbow | Tank => Color32::from_rgb(207, 226, 243),
            IBeam | PinSupport | Bearing | Gearbox => Color32::from_rgb(207, 216, 220),
            k if k.is_tech() => Color32::WHITE,
            Terminator => Color32::from_rgb(220, 242, 222),
            Diamond => Color32::from_rgb(255, 244, 204),
            ArrowRight | ArrowLeft | ArrowUp | ArrowDown | ArrowDouble | Chevron => Color32::from_rgb(144, 202, 249),
            Container => Color32::from_rgba_unmultiplied(236, 239, 241, 120),
            Note => Color32::from_rgb(255, 245, 157),
            Actor => Color32::WHITE,
            _ => Color32::from_rgb(232, 240, 254),
        }
    }

    pub fn default_stroke(self) -> Color32 {
        if self.is_it() || self.is_tech() {
            Color32::from_rgb(38, 50, 72)
        } else {
            Color32::from_rgb(55, 65, 81)
        }
    }
}

pub const LIBRARY: &[(&str, &[ShapeKind])] = {
    use ShapeKind::*;
    &[
        ("Formes de base", &[Rect, RoundRect, Ellipse, Diamond, Triangle, RightTriangle, Hexagon, Pentagon, Octagon, Parallelogram, Trapezoid, Star, Cross, Cloud, Callout, Cylinder, Cube, Note, Container]),
        ("Organigramme", &[Terminator, Rect, Diamond, Parallelogram, Document, MultiDocument, PredefinedProcess, ManualInput, ManualOperation, Delay, Hexagon, Cylinder, Display, InternalStorage, OffPage, Card, Ellipse]),
        ("Flèches pleines", &[ArrowRight, ArrowLeft, ArrowUp, ArrowDown, ArrowDouble, Chevron]),
        ("UML", &[Actor, ClassBox, Package, Note, Container]),
        ("Réseau & informatique", &[Server, Tower, Rack, Desktop, Monitor, Laptop, Tablet, Smartphone, Printer, Firewall, Router, Switch, WifiAp, Internet, NetCloud, Database, Storage, User, Users, Lock, Key, Shield, Mail, FileDoc, Folder, Gear, Vm, Containers, LoadBalancer, Camera, DeskPhone, Building, Certificate, Warning, Terminal, Code, Chart, Clock, Antenna, Ups]),
        ("Hydraulique", &[Pump, GateValve, CheckValve, BallValve, ThreeWayValve, ButterflyValve, ReliefValve, PressureReducer, Tank, ExpansionVessel, HeatExchanger, Filter, PressureGauge, FlowMeter, Boiler, Radiator, Pipe, PipeTee, PipeElbow, Compressor, Fan, Faucet, Motor]),
        ("Ingénierie", &[Spring, Bearing, Actuator, PinSupport, FixedSupport, IBeam, Gearbox, Motor, Earth, Resistor, Capacitor, Battery, ElecSwitch, Lamp, Diode, Sensor, Transformer]),
    ]
};

fn shade(c: Color32, f: f32) -> Color32 {
    Color32::from_rgba_unmultiplied((c.r() as f32 * f) as u8, (c.g() as f32 * f) as u8, (c.b() as f32 * f) as u8, c.a())
}

fn lighten(c: Color32) -> Color32 {
    let l = |v: u8| (v as f32 + (255.0 - v as f32) * 0.55) as u8;
    Color32::from_rgba_unmultiplied(l(c.r()), l(c.g()), l(c.b()), c.a())
}

/// Dessine une forme de la bibliothèque dans `r` (coordonnées écran).
pub fn draw(painter: &Painter, kind: ShapeKind, r: Rect, stroke: Stroke, fill: Color32, dashed: bool) {
    let parts = parts(kind, r.size());
    for part in &parts {
        let mut pts: Vec<Pos2> = part.pts.iter().map(|p| pos2(r.min.x + p.x * r.width(), r.min.y + p.y * r.height())).collect();
        // points confondus = pointes parasites dans les jointures du contour
        pts.dedup_by(|a, b| a.distance(*b) < 0.05);
        if part.closed && pts.len() > 2 && pts[0].distance(*pts.last().unwrap()) < 0.05 {
            pts.pop();
        }
        if pts.len() < 2 {
            continue;
        }
        let fc = match part.fill {
            Tone::None => Color32::TRANSPARENT,
            Tone::Fill => fill,
            Tone::Shade => {
                if fill.a() == 0 {
                    Color32::TRANSPARENT
                } else {
                    shade(fill, 0.82)
                }
            }
            Tone::Light => {
                if fill.a() == 0 {
                    Color32::TRANSPARENT
                } else {
                    lighten(fill)
                }
            }
            Tone::Ink => stroke.color,
            Tone::White => Color32::WHITE,
        };
        if fc.a() > 0 && part.closed {
            fill_poly(painter, &pts, fc);
        }
        let lc = match part.line {
            Tone::None => continue,
            Tone::White => Color32::WHITE,
            _ => stroke.color,
        };
        if stroke.width <= 0.0 || lc.a() == 0 {
            continue;
        }
        let st = Stroke::new(stroke.width * part.w, lc);
        if dashed {
            let mut v = pts.clone();
            if part.closed {
                v.push(pts[0]);
            }
            let dash = (st.width * 3.0).max(5.0);
            painter.extend(Shape::dashed_line(&v, st, dash, dash * 0.7));
        } else if part.closed {
            painter.add(Shape::closed_line(pts, st));
        } else {
            painter.add(Shape::line(pts, st));
        }
    }
}

fn point_in_tri(p: Pos2, a: Pos2, b: Pos2, c: Pos2) -> bool {
    let d1 = (p - b).x * (a - b).y - (a - b).x * (p - b).y;
    let d2 = (p - c).x * (b - c).y - (b - c).x * (p - c).y;
    let d3 = (p - a).x * (c - a).y - (c - a).x * (p - a).y;
    let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(neg && pos)
}

/// Remplit un polygone quelconque (concave accepté) par découpage en oreilles.
pub fn fill_poly(painter: &Painter, pts: &[Pos2], color: Color32) {
    let n = pts.len();
    if n < 3 {
        return;
    }
    let mut area = 0.0;
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        area += a.x * b.y - b.x * a.y;
    }
    if area.abs() < 1e-3 {
        return;
    }
    let mut idx: Vec<usize> = (0..n).collect();
    if area < 0.0 {
        idx.reverse();
    }
    let mut mesh = Mesh::default();
    for p in pts {
        mesh.colored_vertex(*p, color);
    }
    let mut guard = 0;
    while idx.len() > 3 && guard < 4 * n {
        guard += 1;
        let m = idx.len();
        let mut found = false;
        for i in 0..m {
            let (ia, ib, ic) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            let (a, b, c) = (pts[ia], pts[ib], pts[ic]);
            let cross = (b - a).x * (c - b).y - (b - a).y * (c - b).x;
            if cross <= 1e-6 {
                continue;
            }
            if idx.iter().any(|&j| j != ia && j != ib && j != ic && point_in_tri(pts[j], a, b, c)) {
                continue;
            }
            mesh.add_triangle(ia as u32, ib as u32, ic as u32);
            idx.remove(i);
            found = true;
            break;
        }
        if !found {
            break;
        }
    }
    // reste (ou cas dégénéré) : éventail
    for k in 1..idx.len().saturating_sub(1) {
        mesh.add_triangle(idx[0] as u32, idx[k] as u32, idx[k + 1] as u32);
    }
    painter.add(Shape::mesh(mesh));
}
