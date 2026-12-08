#![cfg_attr(windows, windows_subsystem = "windows")]

mod accounts;
mod board;
mod calendar;
mod i18n;
mod motion;
mod preferences;
mod season;
mod storage;
mod ui;
mod worker;

use eframe::egui::ViewportBuilder;

use crate::{i18n::Text, preferences::Preferences};

fn main() -> eframe::Result {
    let preferences = Preferences::load();
    let root = std::env::current_exe()
        .map_err(|error| Text::FindExecutable.with(&[&error]))
        .and_then(|exe| {
            exe.parent()
                .map(ToOwned::to_owned)
                .ok_or_else(|| Text::NoAppFolder.into())
        });
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_app_id("kanban-board")
            .with_inner_size([1152.0, 648.0])
            .with_min_inner_size([940.0, 480.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        Text::AppTitle.get(preferences.language),
        options,
        Box::new(move |cc| {
            Ok(Box::new(ui::App::new(
                cc.egui_ctx.clone(),
                root,
                preferences,
            )))
        }),
    )
}

#[cfg(test)]
mod tests;
