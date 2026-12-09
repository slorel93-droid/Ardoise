//! Rendu de l'ardoise en haute résolution, par tuiles (export PNG et impression).

use crate::app::*;
use crate::platform;
use egui::{vec2, ColorImage, Pos2, Rect};
use std::path::PathBuf;
use std::sync::Arc;

pub enum Purpose {
    Png(PathBuf),
    /// Imprimante, et taille exacte sur le papier en mm (impression à l'échelle).
    Print(platform::PrintTarget, Option<(f32, f32)>),
}

pub struct RenderJob {
    region: Rect,
    out: image::RgbaImage,
    zpx: f32,
    tiles: Vec<(u32, u32)>,
    tile: (u32, u32),
    cur: usize,
    wait: u32,
    waiting: bool,
    purpose: Option<Purpose>,
    saved: (Pos2, f32, bool),
}

impl App {
    /// Zone à rendre selon la portée choisie (0 = tout, 1 = sélection, 2 = vue).
    pub fn output_region(&self, scope: u8) -> Option<Rect> {
        match scope {
            1 => {
                let mut r: Option<Rect> = None;
                for it in self.items.iter().filter(|i| self.selection.contains(&i.id)) {
                    r = Some(r.map_or(it.aabb(), |r| r.union(it.aabb())));
                }
                r.map(|r| r.expand(r.size().max_elem() * 0.03 + 4.0 / self.zoom))
            }
            2 => Some(self.view_world()),
            _ => self.content_bounds().map(|r| r.expand(r.size().max_elem() * 0.03 + 4.0 / self.zoom)),
        }
    }

    pub fn start_render(&mut self, region: Rect, long_side: u32, white: bool, purpose: Purpose) {
        self.stop_edit();
        let aspect = region.width() / region.height().max(1.0);
        let (w, h) = if aspect >= 1.0 {
            (long_side, ((long_side as f32 / aspect).round() as u32).max(1))
        } else {
            (((long_side as f32 * aspect).round() as u32).max(1), long_side)
        };
        let bg = if white || !self.dark { image::Rgba([255, 255, 255, 255]) } else { image::Rgba([30, 31, 34, 255]) };
        self.render = Some(RenderJob {
            region,
            out: image::RgbaImage::from_pixel(w, h, bg),
            zpx: w as f32 / region.width(),
            tiles: Vec::new(),
            tile: (1, 1),
            cur: 0,
            wait: 2,
            waiting: false,
            purpose: Some(purpose),
            saved: (self.offset, self.zoom, self.dark),
        });
        self.export_hide_ui = true;
        self.render_white = white;
        if white {
            self.dark = false;
        }
        self.toast("Préparation…");
        self.ctx.request_repaint();
    }

    fn place_tile(&mut self) {
        let ppp = self.ctx.pixels_per_point();
        let Some(job) = &self.render else { return };
        let (tx, ty) = job.tiles[job.cur];
        let offset = job.region.min + vec2(tx as f32, ty as f32) / job.zpx;
        let zoom = job.zpx / ppp;
        // l'origine du canevas correspond à `offset`
        self.offset = offset;
        self.zoom = zoom;
    }

    pub fn tick_render(&mut self) {
        let ppp = self.ctx.pixels_per_point();
        let canvas = self.canvas;
        let Some(job) = &mut self.render else { return };
        self.ctx.request_repaint();
        if job.waiting {
            return;
        }
        if job.wait > 0 {
            job.wait -= 1;
            return;
        }
        if job.tiles.is_empty() {
            let tw = ((canvas.width() * ppp).floor() as u32).saturating_sub(4).max(64);
            let th = ((canvas.height() * ppp).floor() as u32).saturating_sub(4).max(64);
            job.tile = (tw, th);
            let (w, h) = job.out.dimensions();
            let mut y = 0;
            while y < h {
                let mut x = 0;
                while x < w {
                    job.tiles.push((x, y));
                    x += tw;
                }
                y += th;
            }
            job.cur = 0;
            job.wait = 2;
            self.place_tile();
            return;
        }
        job.waiting = true;
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        self.ctx.request_screenshot(move |img| {
            let _ = tx.send(Job::Screenshot(img));
            ctx.request_repaint();
        });
    }

    pub fn on_screenshot(&mut self, img: Arc<ColorImage>) {
        let ppp = self.ctx.pixels_per_point();
        let canvas = self.canvas;
        let Some(job) = &mut self.render else { return };
        let (tx, ty) = job.tiles[job.cur];
        let (tw, th) = job.tile;
        let (w, h) = job.out.dimensions();
        let cx0 = (canvas.min.x * ppp).round() as usize;
        let cy0 = (canvas.min.y * ppp).round() as usize;
        let [iw, ih] = img.size();
        let px = img.pixels();
        for y in 0..th {
            let (oy, sy) = (ty + y, cy0 + y as usize);
            if oy >= h || sy >= ih {
                break;
            }
            for x in 0..tw {
                let (ox, sx) = (tx + x, cx0 + x as usize);
                if ox >= w || sx >= iw {
                    break;
                }
                let c = px[sy * iw + sx];
                job.out.put_pixel(ox, oy, image::Rgba([c.r(), c.g(), c.b(), 255]));
            }
        }
        job.cur += 1;
        if job.cur < job.tiles.len() {
            job.waiting = false;
            job.wait = 2;
            self.place_tile();
            return;
        }
        // terminé
        let mut job = self.render.take().unwrap();
        let (off, z, dark) = job.saved;
        self.offset = off;
        self.zoom = z;
        self.dark = dark;
        self.export_hide_ui = false;
        self.render_white = false;
        let out = std::mem::replace(&mut job.out, image::RgbaImage::new(1, 1));
        let tx = self.tx.clone();
        match job.purpose.take() {
            Some(Purpose::Png(p)) => match out.save(&p) {
                Ok(()) => self.toast(format!("Image exportée ({} × {} px)", out.width(), out.height())),
                Err(e) => self.toast(format!("Export impossible : {e}")),
            },
            Some(Purpose::Print(target, size_mm)) => {
                let title = self.path.as_ref().map(|p| platform::file_name(&p.to_string_lossy())).unwrap_or_else(|| "Ardoise".into());
                std::thread::spawn(move || {
                    let r = platform::print_image(target, out, &title, size_mm);
                    let _ = tx.send(Job::Printed(r));
                });
                self.toast("Impression en cours…");
            }
            None => {}
        }
    }
}
