//! Pointeur laser pour les réunions : un point lumineux suit la souris ; en maintenant le
//! clic DROIT, il laisse une traînée qui s'efface d'elle-même. Rien n'est ajouté à l'ardoise.
//! Le clic gauche reste libre pour sélectionner et déplacer les éléments (voir canvas_ui).

use crate::app::App;
use egui::{Color32, CursorIcon, Painter, PointerButton, Pos2, Response, Shape, Stroke, Ui};

/// Durée de vie de la traînée (secondes).
const LIFE: f64 = 0.9;

pub const LASER_COLORS: [Color32; 5] = [
    Color32::from_rgb(255, 40, 40),
    Color32::from_rgb(40, 220, 80),
    Color32::from_rgb(40, 140, 255),
    Color32::from_rgb(255, 60, 220),
    Color32::from_rgb(255, 150, 0),
];

#[derive(Default)]
pub struct Laser {
    /// Points de la traînée : position (coordonnées de l'ardoise), instant, n° de trait.
    pts: Vec<(Pos2, f64, u32)>,
    stroke: u32,
    was_down: bool,
}

impl App {
    pub fn laser_input(&mut self, ui: &Ui, resp: &Response) {
        let (now, pos, down) = ui.input(|i| (i.time, i.pointer.hover_pos(), i.pointer.secondary_down()));
        self.laser.pts.retain(|p| now - p.1 < LIFE);
        let over = pos.filter(|p| self.canvas.contains(*p));
        if over.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::None);
        }
        let pressing = down && (resp.is_pointer_button_down_on() || resp.dragged_by(PointerButton::Secondary));
        if pressing {
            if !self.laser.was_down {
                self.laser.stroke = self.laser.stroke.wrapping_add(1);
            }
            if let Some(p) = over {
                let w = self.to_world(p);
                let far = self.laser.pts.last().is_none_or(|l| l.2 != self.laser.stroke || (self.to_screen(l.0) - p).length() > 1.5);
                if far {
                    self.laser.pts.push((w, now, self.laser.stroke));
                } else if let Some(l) = self.laser.pts.last_mut() {
                    l.1 = now; // immobile : la traînée reste allumée
                }
            }
        }
        self.laser.was_down = pressing;
        if over.is_some() || !self.laser.pts.is_empty() {
            ui.ctx().request_repaint();
        }
    }

    pub fn paint_laser(&self, ui: &Ui, painter: &Painter) {
        let now = ui.input(|i| i.time);
        let c = self.laser_color;
        let pts = &self.laser.pts;
        for w in pts.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            if a.2 != b.2 {
                continue;
            }
            let life = (1.0 - (now - b.1) / LIFE).clamp(0.0, 1.0) as f32;
            if life <= 0.0 {
                continue;
            }
            let (pa, pb) = (self.to_screen(a.0), self.to_screen(b.0));
            painter.line_segment([pa, pb], Stroke::new(4.0 + 10.0 * life, c.gamma_multiply(0.18 * life)));
            painter.line_segment([pa, pb], Stroke::new(1.5 + 3.5 * life, c.gamma_multiply(0.95 * life)));
            painter.line_segment([pa, pb], Stroke::new(0.6 + 1.2 * life, Color32::from_white_alpha((200.0 * life) as u8)));
        }
        if let Some(p) = ui.input(|i| i.pointer.hover_pos()).filter(|p| self.canvas.contains(*p)) {
            dot(painter, p, c, 1.0);
        }
    }
}

/// Point lumineux (halo + cœur clair).
pub fn dot(painter: &Painter, p: Pos2, c: Color32, s: f32) {
    painter.add(Shape::circle_filled(p, 14.0 * s, c.gamma_multiply(0.12)));
    painter.add(Shape::circle_filled(p, 9.0 * s, c.gamma_multiply(0.30)));
    painter.add(Shape::circle_filled(p, 5.5 * s, c));
    painter.add(Shape::circle_filled(p, 2.2 * s, Color32::from_white_alpha(220)));
}
