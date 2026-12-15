#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod audio;
mod invite;
mod mobile;
mod room;
mod signal;
#[cfg(test)]
mod tests;
mod transport;
mod ui;
#[cfg(windows)]
mod windows;
use eframe::egui;
fn main() -> eframe::Result {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        .enable_all()
        .build()
        .unwrap();
    let _enter = runtime.enter();
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1030., 710.])
            .with_min_inner_size([850., 610.])
            .with_icon(ui::icon()),
        ..Default::default()
    };
    eframe::run_native(
        "Nakamas",
        opts,
        Box::new(|cc| Ok(Box::new(ui::App::new(&cc.egui_ctx)))),
    )
}
