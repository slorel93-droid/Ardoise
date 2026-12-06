//! Tableaux : collage depuis Excel (TSV), import xlsx/ods/csv, rendu et édition des cellules.

use crate::app::*;
use crate::model::*;
use egui::text::LayoutJob;
use egui::{pos2, vec2, Align, Color32, FontFamily, FontId, Id, Key, Modifiers, Painter, Pos2, Rect, Stroke, StrokeKind, TextEdit, Ui};
use std::path::Path;

pub const MAX_ROWS: usize = 400;
pub const MAX_COLS: usize = 40;
pub const DEFAULT_ACCENT: Color32 = Color32::from_rgb(43, 87, 154);

/// Analyse un texte délimité (gère les guillemets façon Excel / CSV).
pub fn parse_delimited(s: &str, sep: char) -> Vec<Vec<String>> {
    let s = s.replace("\r\n", "\n").replace('\r', "\n");
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut chars = s.chars().peekable();
    let mut in_q = false;
    let mut at_start = true;
    while let Some(ch) = chars.next() {
        if in_q {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    cell.push('"');
                    chars.next();
                } else {
                    in_q = false;
                }
            } else {
                cell.push(ch);
            }
            continue;
        }
        if ch == '"' && at_start {
            in_q = true;
            at_start = false;
        } else if ch == sep {
            row.push(std::mem::take(&mut cell));
            at_start = true;
        } else if ch == '\n' {
            row.push(std::mem::take(&mut cell));
            rows.push(std::mem::take(&mut row));
            at_start = true;
        } else {
            cell.push(ch);
            at_start = false;
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    normalize(rows)
}

/// Uniformise : même nombre de colonnes, supprime lignes/colonnes vides de fin, limite la taille.
pub fn normalize(mut rows: Vec<Vec<String>>) -> Vec<Vec<String>> {
    while rows.last().map(|r| r.iter().all(|c| c.trim().is_empty())).unwrap_or(false) {
        rows.pop();
    }
    rows.truncate(MAX_ROWS);
    let mut ncols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    while ncols > 0 && rows.iter().all(|r| r.get(ncols - 1).map(|c| c.trim().is_empty()).unwrap_or(true)) {
        ncols -= 1;
    }
    let ncols = ncols.clamp(1, MAX_COLS);
    for r in rows.iter_mut() {
        r.resize(ncols, String::new());
        for c in r.iter_mut() {
            *c = c.trim_end().to_string();
        }
    }
    if rows.is_empty() {
        rows.push(vec![String::new(); ncols]);
    }
    rows
}

pub fn looks_like_table(text: &str) -> bool {
    text.contains('\t')
}

pub fn to_tsv(cells: &[Vec<String>]) -> String {
    cells
        .iter()
        .map(|r| {
            r.iter()
                .map(|c| if c.contains('\t') || c.contains('\n') || c.contains('"') { format!("\"{}\"", c.replace('"', "\"\"")) } else { c.clone() })
                .collect::<Vec<_>>()
                .join("\t")
        })
        .collect::<Vec<_>>()
        .join("\r\n")
}

pub fn is_number(s: &str) -> bool {
    let t: String = s.trim().chars().filter(|c| !c.is_whitespace() && *c != '\u{a0}' && *c != '\u{202f}').collect();
    let t = t.trim_end_matches(['€', '%', '$']).trim_start_matches(['+', '-']);
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == ',' || c == '.') && t.chars().any(|c| c.is_ascii_digit())
}

/// Convertit un numéro de série Excel en date jj/mm/aaaa (hh:mm).
fn excel_date(v: f64) -> String {
    let days = v.floor() as i64;
    let frac = v - v.floor();
    // jours depuis 1970-01-01
    let z = days - 25569 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    let secs = (frac * 86400.0).round() as i64;
    if secs > 0 {
        format!("{:02}/{:02}/{} {:02}:{:02}", d, m, y, secs / 3600, (secs % 3600) / 60)
    } else {
        format!("{:02}/{:02}/{}", d, m, y)
    }
}

/// Importe la première feuille d'un classeur (xlsx, xlsm, xls, ods) ou un CSV.
pub fn import_file(path: &Path) -> Result<Vec<Vec<String>>, String> {
    let ext = crate::platform::ext_of(path);
    if matches!(ext.as_str(), "csv" | "tsv" | "txt") {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let text = match String::from_utf8(bytes.clone()) {
            Ok(s) => s.trim_start_matches('\u{feff}').to_string(),
            // Excel enregistre souvent les CSV en Windows-1252 : conversion Latin-1 approximative
            Err(_) => bytes.iter().map(|b| *b as char).collect(),
        };
        let first = text.lines().next().unwrap_or("");
        let sep = [('\t', first.matches('\t').count()), (';', first.matches(';').count()), (',', first.matches(',').count())]
            .iter()
            .max_by_key(|x| x.1)
            .map(|x| if x.1 == 0 { ';' } else { x.0 })
            .unwrap_or(';');
        return Ok(parse_delimited(&text, sep));
    }
    use calamine::{open_workbook_auto, Data, Reader};
    let mut wb = open_workbook_auto(path).map_err(|e| format!("Classeur illisible : {e}"))?;
    let names = wb.sheet_names().to_owned();
    let first = names.first().ok_or("Classeur vide")?.clone();
    let range = wb.worksheet_range(&first).map_err(|e| format!("Feuille illisible : {e}"))?;
    let rows: Vec<Vec<String>> = range
        .rows()
        .take(MAX_ROWS)
        .map(|row| {
            row.iter()
                .take(MAX_COLS)
                .map(|c| match c {
                    Data::Empty => String::new(),
                    Data::Float(f) => {
                        if f.fract() == 0.0 && f.abs() < 1e15 {
                            format!("{}", *f as i64)
                        } else {
                            format!("{}", (f * 1e6).round() / 1e6).replace('.', ",")
                        }
                    }
                    Data::DateTime(d) => excel_date(d.as_f64()),
                    Data::Bool(b) => if *b { "VRAI".into() } else { "FAUX".into() },
                    other => other.to_string(),
                })
                .collect()
        })
        .collect();
    Ok(normalize(rows))
}

/// Crée le contenu d'un nouveau tableau (largeurs estimées selon le texte).
pub fn new_table(cells: Vec<Vec<String>>, size: f32) -> Kind {
    let ncols = cells.first().map(|r| r.len()).unwrap_or(1);
    let col_w: Vec<f32> = (0..ncols)
        .map(|c| {
            let maxc = cells.iter().take(60).map(|r| r[c].lines().map(|l| l.chars().count()).max().unwrap_or(0)).max().unwrap_or(4);
            (maxc as f32 * size * 0.64 + size * 1.6).clamp(size * 4.0, size * 18.0)
        })
        .collect();
    let row_h = vec![size * 1.7; cells.len()];
    Kind::Table { cells, col_w, row_h, size, header: true, stripes: true, accent: DEFAULT_ACCENT }
}

// ------------------------------------------------------------------ géométrie

pub fn cell_at(it: &Item, w: Pos2) -> Option<(usize, usize)> {
    let Kind::Table { col_w, row_h, .. } = &it.kind else { return None };
    if !it.rect.contains(w) {
        return None;
    }
    let mut x = it.rect.min.x;
    let mut col = None;
    for (c, cw) in col_w.iter().enumerate() {
        if w.x < x + cw {
            col = Some(c);
            break;
        }
        x += cw;
    }
    let mut y = it.rect.min.y;
    let mut row = None;
    for (r, rh) in row_h.iter().enumerate() {
        if w.y < y + rh {
            row = Some(r);
            break;
        }
        y += rh;
    }
    Some((row?, col?))
}

pub fn cell_rect(it: &Item, r: usize, c: usize) -> Option<Rect> {
    let Kind::Table { col_w, row_h, .. } = &it.kind else { return None };
    if r >= row_h.len() || c >= col_w.len() {
        return None;
    }
    let x: f32 = it.rect.min.x + col_w[..c].iter().sum::<f32>();
    let y: f32 = it.rect.min.y + row_h[..r].iter().sum::<f32>();
    Some(Rect::from_min_size(pos2(x, y), vec2(col_w[c], row_h[r])))
}

/// Index de la colonne dont le bord droit est sous le pointeur (pour la redimensionner).
pub fn col_boundary(it: &Item, w: Pos2, tol: f32) -> Option<usize> {
    let Kind::Table { col_w, .. } = &it.kind else { return None };
    if w.y < it.rect.min.y || w.y > it.rect.max.y {
        return None;
    }
    let mut x = it.rect.min.x;
    for (c, cw) in col_w.iter().enumerate() {
        x += cw;
        if (w.x - x).abs() <= tol {
            return Some(c);
        }
    }
    None
}

impl App {
    pub fn insert_table(&mut self, cells: Vec<Vec<String>>, at: Pos2) -> u64 {
        self.checkpoint();
        let size = 15.0 / self.zoom;
        let kind = new_table(cells, size);
        let id = self.push_item(Rect::from_min_size(at, vec2(10.0, 10.0)), kind);
        if let Some(it) = self.item_mut(id) {
            it.refresh_bounds();
            let r = it.rect;
            it.rect = r.translate(-r.size() / 2.0);
            it.refresh_bounds();
        }
        self.selection = vec![id];
        self.tool = Tool::Select;
        id
    }

    pub fn table_op(&mut self, id: u64, op: TableOp) {
        let cur = self.table_cursor.filter(|(t, _, _)| *t == id).map(|(_, r, c)| (r, c));
        let Some(it) = self.item(id) else { return };
        let Kind::Table { cells, .. } = &it.kind else { return };
        let (nr, nc) = (cells.len(), cells.first().map(|r| r.len()).unwrap_or(0));
        let (r, c) = cur.unwrap_or((nr.saturating_sub(1), nc.saturating_sub(1)));
        self.checkpoint();
        let mut new_cursor = Some((r, c));
        if let Some(it) = self.item_mut(id) {
            if let Kind::Table { cells, col_w, row_h, size, .. } = &mut it.kind {
                let avg_w = col_w.iter().sum::<f32>() / col_w.len().max(1) as f32;
                match op {
                    TableOp::RowAbove | TableOp::RowBelow => {
                        let at = if op == TableOp::RowAbove { r } else { r + 1 }.min(cells.len());
                        cells.insert(at, vec![String::new(); nc.max(1)]);
                        row_h.insert(at, *size * 1.7);
                        new_cursor = Some((at, c));
                    }
                    TableOp::ColLeft | TableOp::ColRight => {
                        let at = if op == TableOp::ColLeft { c } else { c + 1 }.min(nc);
                        for row in cells.iter_mut() {
                            row.insert(at, String::new());
                        }
                        col_w.insert(at, avg_w.max(*size * 4.0));
                        new_cursor = Some((r, at));
                    }
                    TableOp::DelRow => {
                        if cells.len() > 1 {
                            cells.remove(r);
                            row_h.remove(r);
                            new_cursor = Some((r.min(cells.len() - 1), c));
                        }
                    }
                    TableOp::DelCol => {
                        if nc > 1 {
                            for row in cells.iter_mut() {
                                row.remove(c);
                            }
                            col_w.remove(c);
                            new_cursor = Some((r, c.min(nc - 2)));
                        }
                    }
                    TableOp::Clear => {
                        if let Some(cell) = cells.get_mut(r).and_then(|row| row.get_mut(c)) {
                            cell.clear();
                        }
                    }
                }
            }
            it.refresh_bounds();
        }
        self.table_cursor = new_cursor.map(|(r, c)| (id, r, c));
    }

    /// Colle un bloc de cellules dans le tableau, à partir de la cellule courante.
    pub fn paste_into_table(&mut self, id: u64, block: Vec<Vec<String>>) {
        let (r0, c0) = self.table_cursor.filter(|(t, _, _)| *t == id).map(|(_, r, c)| (r, c)).unwrap_or((0, 0));
        self.checkpoint();
        if let Some(it) = self.item_mut(id) {
            if let Kind::Table { cells, col_w, row_h, size, .. } = &mut it.kind {
                let need_rows = (r0 + block.len()).min(MAX_ROWS);
                let need_cols = (c0 + block.first().map(|r| r.len()).unwrap_or(0)).min(MAX_COLS);
                let avg_w = col_w.iter().sum::<f32>() / col_w.len().max(1) as f32;
                while col_w.len() < need_cols {
                    col_w.push(avg_w);
                    for row in cells.iter_mut() {
                        row.push(String::new());
                    }
                }
                let nc = col_w.len();
                while cells.len() < need_rows {
                    cells.push(vec![String::new(); nc]);
                    row_h.push(*size * 1.7);
                }
                for (dr, brow) in block.iter().enumerate() {
                    for (dc, v) in brow.iter().enumerate() {
                        if let Some(cell) = cells.get_mut(r0 + dr).and_then(|row| row.get_mut(c0 + dc)) {
                            *cell = v.clone();
                        }
                    }
                }
            }
            it.refresh_bounds();
        }
        self.toast("Cellules collées");
    }

    // -------------------------------------------------------------- rendu

    pub fn paint_table(&self, painter: &Painter, it: &Item, sr: Rect, updates: &mut Vec<(u64, usize, f32)>) {
        let Kind::Table { cells, col_w, row_h, size, header, stripes, accent } = &it.kind else { return };
        let z = self.zoom;
        let px = size * z;
        let pad = size * 0.42 * z;
        let bg = if self.dark { Color32::from_rgb(40, 41, 46) } else { Color32::WHITE };
        let stripe = if self.dark { Color32::from_rgb(48, 50, 56) } else { Color32::from_rgb(242, 245, 250) };
        let grid = if self.dark { Color32::from_gray(80) } else { Color32::from_gray(200) };
        let ink = self.ink(INK);
        let clip = painter.clip_rect();
        painter.rect_filled(sr, 0.0, bg);
        let xs: Vec<f32> = std::iter::once(sr.min.x)
            .chain(col_w.iter().scan(sr.min.x, |x, w| {
                *x += w * z;
                Some(*x)
            }))
            .collect();
        let mut y = sr.min.y;
        let mut row_lines = vec![y];
        for (r, row) in cells.iter().enumerate() {
            let h = row_h.get(r).copied().unwrap_or(*size * 1.7) * z;
            let visible = y + h >= clip.min.y && y <= clip.max.y;
            if visible {
                let rr = Rect::from_min_max(pos2(sr.min.x, y), pos2(sr.max.x, y + h));
                let is_header = *header && r == 0;
                if is_header {
                    painter.rect_filled(rr, 0.0, *accent);
                } else if *stripes && (r + if *header { 1 } else { 0 }) % 2 == 0 {
                    painter.rect_filled(rr, 0.0, stripe);
                }
                let mut need: f32 = *size * 1.7;
                if px >= 3.0 {
                    let font = if is_header { FontId::new(super::canvas::qsize(px), FontFamily::Name("bold".into())) } else { FontId::proportional(super::canvas::qsize(px)) };
                    let col = if is_header { Color32::WHITE } else { ink };
                    for (c, txt) in row.iter().enumerate() {
                        if txt.is_empty() || self.editing_cell == Some((it.id, r, c)) {
                            continue;
                        }
                        let cw = col_w[c] * z;
                        let mut job = LayoutJob::simple(txt.clone(), font.clone(), col, (cw - 2.0 * pad).max(1.0));
                        let numeric = !is_header && is_number(txt);
                        if numeric {
                            job.halign = Align::Max;
                        }
                        let g = painter.layout_job(job);
                        need = need.max((g.size().y + 2.0 * pad) / z);
                        let cell = Rect::from_min_max(pos2(xs[c], y), pos2(xs[c + 1], y + h));
                        let pos = if numeric { pos2(cell.max.x - pad, cell.min.y + pad) } else { cell.min + vec2(pad, pad) };
                        painter.with_clip_rect(cell.intersect(clip)).galley(pos, g, col);
                    }
                    if (need - row_h.get(r).copied().unwrap_or(0.0)).abs() > 0.5 / z {
                        updates.push((it.id, r, need));
                    }
                }
            }
            y += h;
            row_lines.push(y);
            if y > clip.max.y + 2000.0 {
                // inutile de continuer à calculer loin hors de l'écran
                break;
            }
        }
        let st = Stroke::new(1.0, grid);
        for ly in &row_lines[1..row_lines.len() - 1] {
            painter.line_segment([pos2(sr.min.x, *ly), pos2(sr.max.x, *ly)], st);
        }
        for x in &xs[1..xs.len() - 1] {
            painter.line_segment([pos2(*x, sr.min.y), pos2(*x, sr.max.y)], st);
        }
        painter.rect_stroke(sr, 0.0, Stroke::new(1.2, grid), StrokeKind::Inside);
        // cellule courante
        if !self.export_hide_ui {
            let cur = self.editing_cell.or(self.table_cursor.filter(|_| self.selection == [it.id]));
            if let Some((tid, r, c)) = cur {
                if tid == it.id {
                    if let Some(cr) = cell_rect(it, r, c) {
                        painter.rect_stroke(self.rect_to_screen(cr), 0.0, Stroke::new(2.0, ACCENT), StrokeKind::Inside);
                    }
                }
            }
        }
    }

    // -------------------------------------------------------------- édition

    pub fn start_cell_edit(&mut self, id: u64, r: usize, c: usize) {
        if self.item(id).map(|i| i.locked).unwrap_or(true) {
            return;
        }
        self.editing = None;
        self.editing_cell = Some((id, r, c));
        self.table_cursor = Some((id, r, c));
        self.edit_focus = true;
        self.cell_select_all = false;
        self.selection = vec![id];
    }

    pub fn cell_editor(&mut self, ui: &mut Ui) {
        let Some((id, r, c)) = self.editing_cell else { return };
        let Some(item) = self.item(id).cloned() else {
            self.editing_cell = None;
            return;
        };
        let Kind::Table { cells, size, header, .. } = &item.kind else {
            self.editing_cell = None;
            return;
        };
        let (nr, nc) = (cells.len(), cells.first().map(|r| r.len()).unwrap_or(0));
        if r >= nr || c >= nc {
            self.editing_cell = None;
            return;
        }
        let z = self.zoom;
        let Some(cr) = cell_rect(&item, r, c) else { return };
        let sr = self.rect_to_screen(cr);
        let pad = size * 0.42 * z;
        let is_header = *header && r == 0;
        let fs = super::canvas::qsize(size * z).max(6.0);
        let font = if is_header { FontId::new(fs, FontFamily::Name("bold".into())) } else { FontId::proportional(fs) };
        let color = if is_header { Color32::WHITE } else { self.ink(INK) };

        // navigation façon tableur (avant que la zone de saisie ne consomme les touches)
        let (tab, shift_tab, enter, shift_enter_up) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::Tab),
                i.consume_key(Modifiers::SHIFT, Key::Tab),
                i.consume_key(Modifiers::NONE, Key::Enter),
                false,
            )
        });
        let _ = shift_enter_up;
        let mut text = cells[r][c].clone();
        let tid = Id::new(("ardoise_cell", id));
        if self.edit_focus {
            // caractères tapés avant que la zone de saisie n'ait le focus
            let has_focus = ui.memory(|m| m.has_focus(tid));
            if !has_focus {
                let pending: String = ui.input_mut(|i| {
                    let mut s = String::new();
                    i.events.retain(|e| {
                        if let egui::Event::Text(t) = e {
                            s.push_str(t);
                            false
                        } else {
                            true
                        }
                    });
                    s
                });
                if !pending.is_empty() {
                    text.push_str(&pending);
                    self.cell_select_all = false;
                    self.checkpoint_tag("cell");
                    if let Some(it) = self.item_mut(id) {
                        if let Kind::Table { cells, .. } = &mut it.kind {
                            cells[r][c] = text.clone();
                        }
                    }
                }
            }
            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), tid).unwrap_or_default();
            let n = text.chars().count();
            let range = if self.cell_select_all {
                egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(n))
            } else {
                egui::text::CCursorRange::one(egui::text::CCursor::new(n))
            };
            state.cursor.set_char_range(Some(range));
            state.store(ui.ctx(), tid);
        }
        let te = TextEdit::multiline(&mut text)
            .id(tid)
            .font(font)
            .text_color(color)
            .frame(egui::Frame::NONE)
            .background_color(Color32::TRANSPARENT)
            .margin(egui::Margin::ZERO)
            .desired_rows(1)
            .desired_width((sr.width() - 2.0 * pad).max(10.0))
            .lock_focus(true);
        let inner = Rect::from_min_size(sr.min + vec2(pad, pad), vec2((sr.width() - 2.0 * pad).max(10.0), (sr.height() - 2.0 * pad).max(fs)));
        let resp = ui.put(inner, te);
        if self.edit_focus {
            resp.request_focus();
            self.edit_focus = false;
        }
        if resp.changed() {
            self.checkpoint_tag("cell");
            if let Some(it) = self.item_mut(id) {
                if let Kind::Table { cells, .. } = &mut it.kind {
                    cells[r][c] = text;
                }
            }
        }
        let mut next: Option<(usize, usize)> = None;
        if tab {
            next = Some(if c + 1 < nc { (r, c + 1) } else { (r + 1, 0) });
        } else if shift_tab {
            next = Some(if c > 0 { (r, c - 1) } else if r > 0 { (r - 1, nc - 1) } else { (0, 0) });
        } else if enter {
            next = Some((r + 1, c));
        }
        if let Some((nr2, nc2)) = next {
            if nr2 >= nr {
                // ajoute une ligne en fin de tableau, comme un tableur
                self.table_cursor = Some((id, nr - 1, c));
                self.table_op(id, TableOp::RowBelow);
            }
            self.editing_cell = Some((id, nr2, nc2));
            self.table_cursor = Some((id, nr2, nc2));
            self.edit_focus = true;
            self.cell_select_all = true;
            return;
        }
        let esc = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        if esc || (resp.lost_focus() && !resp.has_focus()) {
            self.editing_cell = None;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TableOp {
    RowAbove,
    RowBelow,
    ColLeft,
    ColRight,
    DelRow,
    DelCol,
    Clear,
}
