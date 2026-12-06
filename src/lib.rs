//! Ardoise : la même base pour Windows (exe) et Android (apk).
#![allow(deprecated)]

mod app;
mod canvas;
mod layers;
mod model;
mod platform;
mod clipboard;
mod render;
mod shot;
mod laser;
mod video;
mod stencils;
mod table;
mod tabs;
mod ui;

use std::sync::Arc;

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut bold: Vec<String> = Vec::new();
    #[cfg(target_os = "android")]
    {
        // Polices du système Android (Roboto), si présentes.
        if let Ok(b) = std::fs::read("/system/fonts/Roboto-Regular.ttf") {
            fonts.font_data.insert("roboto".into(), Arc::new(egui::FontData::from_owned(b)));
            fonts.families.get_mut(&egui::FontFamily::Proportional).unwrap().insert(0, "roboto".into());
        }
    }
    #[cfg(windows)]
    {
        let dir = std::path::PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into())).join("Fonts");
        let load = |f: &str| std::fs::read(dir.join(f)).ok();
        if let Some(b) = load("segoeui.ttf") {
            fonts.font_data.insert("segoe".into(), Arc::new(egui::FontData::from_owned(b)));
            fonts.families.get_mut(&egui::FontFamily::Proportional).unwrap().insert(0, "segoe".into());
        }
        if let Some(b) = load("segoeuib.ttf") {
            fonts.font_data.insert("segoe_bold".into(), Arc::new(egui::FontData::from_owned(b)));
            bold.push("segoe_bold".into());
        }
        for (name, file) in [("segoe_sym", "seguisym.ttf"), ("segoe_emoji", "seguiemj.ttf")] {
            if let Some(b) = load(file) {
                fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(b)));
                fonts.families.get_mut(&egui::FontFamily::Proportional).unwrap().push(name.into());
                fonts.families.get_mut(&egui::FontFamily::Monospace).unwrap().push(name.into());
            }
        }
    }
    let prop = fonts.families[&egui::FontFamily::Proportional].clone();
    bold.extend(prop);
    fonts.families.insert(egui::FontFamily::Name("bold".into()), bold);
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|s| {
        use egui::{FontFamily, FontId, TextStyle};
        s.text_styles.insert(TextStyle::Body, FontId::new(14.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Button, FontId::new(14.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Heading, FontId::new(19.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Small, FontId::new(11.5, FontFamily::Proportional));
        s.spacing.button_padding = egui::vec2(7.0, 4.0);
        s.spacing.item_spacing = egui::vec2(7.0, 6.0);
        s.spacing.interact_size.y = 24.0;
    });
}

#[cfg(not(target_os = "android"))]
fn icon() -> egui::IconData {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).expect("icône").to_rgba8();
    egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
}

fn run(options: eframe::NativeOptions) -> eframe::Result<()> {
    eframe::run_native(
        "Ardoise",
        options,
        Box::new(|cc| {
            setup_fonts(&cc.egui_ctx);
            Ok(Box::new(app::App::new(cc)))
        }),
    )
}

/// Point d'entrée Windows / Linux (appelé par `main.rs`).
#[cfg(not(target_os = "android"))]
pub fn run_desktop() -> eframe::Result<()> {
    // Ardoise déjà ouverte : le fichier s'ouvre dans un onglet de la fenêtre existante.
    let Some(_instance_lock) = app::single_instance() else {
        return Ok(());
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Ardoise")
            .with_inner_size([1400.0, 880.0])
            .with_min_inner_size([700.0, 450.0])
            .with_icon(Arc::new(icon()))
            .with_drag_and_drop(true),
        clipboard_shortcuts: false,
        ..Default::default()
    };
    run(options)
}

/// Point d'entrée Android (NativeActivity) : appelé par android-activity au lancement de l'apk.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    platform::android_init(&app);
    let options = eframe::NativeOptions {
        android_app: Some(app),
        clipboard_shortcuts: false,
        ..Default::default()
    };
    if let Err(e) = run(options) {
        eprintln!("Ardoise : {e}");
    }
}
