#![cfg_attr(windows, windows_subsystem = "windows")]

mod accounts;
mod board;
mod calendar;
mod storage;
mod ui;
mod worker;

use eframe::egui::ViewportBuilder;

fn main() -> eframe::Result {
    let root = std::env::current_exe()
        .map_err(|error| format!("Не удалось найти папку приложения — {error}"))
        .and_then(|exe| {
            exe.parent()
                .map(ToOwned::to_owned)
                .ok_or_else(|| "Папка приложения отсутствует.".into())
        });
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([1320.0, 790.0])
            .with_min_inner_size([760.0, 520.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Канбан · Доска команды",
        options,
        Box::new(move |cc| {
            ui::configure(&cc.egui_ctx);
            Ok(Box::new(ui::App::new(cc.egui_ctx.clone(), root)))
        }),
    )
}

#[cfg(test)]
mod tests;
