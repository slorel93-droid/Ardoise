#![allow(deprecated)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

//! Point d'entrée ordinateur (Windows .exe). Tout le code de l'application est dans
//! la bibliothèque `ardoise` (lib.rs), partagée avec la future version Android.

fn main() -> eframe::Result<()> {
    // Ardoise déjà ouverte : le fichier s'ouvre dans un onglet de la fenêtre existante.
    let Some(_instance_lock) = ardoise::single_instance() else {
        return Ok(());
    };
    ardoise::run(ardoise::native_options())
}
