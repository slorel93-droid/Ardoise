//! Mise en page adaptative, partagée par la version Windows (.exe) et la version
//! tablette Android (.apk).
//!
//! Deux réglages indépendants :
//! - le **format** (`FormFactor`) dépend uniquement de la largeur de la fenêtre :
//!   ordinateur (panneaux ancrés), tablette (panneaux flottants au-dessus de l'ardoise),
//!   téléphone (propriétés en volet bas) ;
//! - la **densité** (`touch`) : commandes de 44 px minimum pour le doigt. Activée
//!   d'office sur Android, automatiquement au premier contact tactile sous Windows,
//!   et réglable dans Affichage → « Mode tactile ».

use egui::{Context, Id, Style, Vec2};

/// Largeur (points) en dessous de laquelle les panneaux ne sont plus ancrés.
pub const TABLET_MAX: f32 = 1100.0;
/// Largeur en dessous de laquelle on passe à la mise en page téléphone.
pub const PHONE_MAX: f32 = 640.0;
/// Taille minimale d'une cible tactile (recommandation Apple / Google / WCAG).
pub const TOUCH_TARGET: f32 = 44.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FormFactor {
    #[default]
    Desktop,
    Tablet,
    Phone,
}

impl FormFactor {
    pub fn from_width(w: f32) -> Self {
        if w < PHONE_MAX {
            FormFactor::Phone
        } else if w < TABLET_MAX {
            FormFactor::Tablet
        } else {
            FormFactor::Desktop
        }
    }

    pub fn of(ctx: &Context) -> Self {
        Self::from_width(ctx.content_rect().width())
    }

    /// Panneaux latéraux ancrés (ils réduisent l'ardoise) ou flottants (au-dessus).
    pub fn docked_panels(self) -> bool {
        self == FormFactor::Desktop
    }
}

/// Mode tactile par défaut selon la plateforme.
pub fn touch_default() -> bool {
    cfg!(target_os = "android")
}

fn touch_id() -> Id {
    Id::new("ardoise_touch_mode")
}

/// Le mode tactile est-il actif ? (lu partout où une taille dépend du doigt)
pub fn is_touch(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(touch_id())).unwrap_or(false)
}

/// Taille d'une cible : `desktop` à la souris, au moins 44 px au doigt.
pub fn target(ctx: &Context, desktop: f32) -> f32 {
    if is_touch(ctx) {
        desktop.max(TOUCH_TARGET)
    } else {
        desktop
    }
}

/// Rayon de prise des poignées de redimensionnement, en pixels écran.
pub fn handle_hit(ctx: &Context) -> f32 {
    if is_touch(ctx) {
        22.0
    } else {
        8.0
    }
}

/// Côté (pixels écran) du carré dessiné pour une poignée.
pub fn handle_size(ctx: &Context) -> f32 {
    if is_touch(ctx) {
        14.0
    } else {
        9.0
    }
}

/// Espacements de l'interface selon la densité.
fn spacing(style: &mut Style, touch: bool) {
    if touch {
        style.spacing.button_padding = Vec2::new(12.0, 10.0);
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.interact_size.y = TOUCH_TARGET;
        style.spacing.icon_width = 22.0;
        style.spacing.icon_width_inner = 12.0;
        style.spacing.slider_width = 140.0;
        style.spacing.scroll.bar_width = 12.0;
        style.spacing.menu_margin = egui::Margin::same(8);
    } else {
        style.spacing.button_padding = Vec2::new(7.0, 4.0);
        style.spacing.item_spacing = Vec2::new(7.0, 6.0);
        style.spacing.interact_size.y = 24.0;
    }
}

/// Applique la densité (souris / doigt) à tous les styles du contexte.
pub fn apply_density(ctx: &Context, touch: bool) {
    ctx.data_mut(|d| d.insert_temp(touch_id(), touch));
    ctx.all_styles_mut(|s| spacing(s, touch));
}

/// Réserve la place des barres du système (Android) : egui en déduit `content_rect`,
/// et tous les panneaux (barre d'outils, Formes, Propriétés) restent au-dessus.
pub fn apply_system_insets(ctx: &Context, raw: &mut egui::RawInput) {
    let Some([l, t, r, b]) = crate::platform::system_insets_px() else { return };
    let ppp = ctx.pixels_per_point().max(0.1);
    raw.safe_area_insets = Some(egui::SafeAreaInsets(egui::epaint::MarginF32 { left: l / ppp, right: r / ppp, top: t / ppp, bottom: b / ppp }));
}

/// Bandes vides le long des barres du système, à poser avant tous les autres panneaux
/// (les panneaux d'egui occupent toute la fenêtre, pas seulement `content_rect`).
pub fn reserve_system_insets(ui: &mut egui::Ui) {
    let outer = ui.ctx().viewport_rect();
    let inner = ui.ctx().content_rect();
    let sides = [
        (egui::Panel::bottom("sys_inset_bottom"), outer.bottom() - inner.bottom()),
        (egui::Panel::top("sys_inset_top"), inner.top() - outer.top()),
        (egui::Panel::left("sys_inset_left"), inner.left() - outer.left()),
        (egui::Panel::right("sys_inset_right"), outer.right() - inner.right()),
    ];
    for (panel, size) in sides {
        if size >= 1.0 {
            panel.exact_size(size).resizable(false).show_separator_line(false).frame(egui::Frame::NONE).show(ui, |_| {});
        }
    }
}
