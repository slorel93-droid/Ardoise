#![allow(deprecated)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

//! Point d'entrée ordinateur (Windows .exe). Tout le code de l'application est dans
//! la bibliothèque `ardoise_app` (lib.rs), partagée avec la version Android.

fn main() -> eframe::Result<()> {
    // Ardoise déjà ouverte : le fichier s'ouvre dans un onglet de la fenêtre existante.
    let Some(_instance_lock) = ardoise_app::single_instance() else {
        return Ok(());
    };
    ardoise_app::run(ardoise_app::native_options())
}
