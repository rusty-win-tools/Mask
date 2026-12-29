#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod canvas;
mod capture;
mod detect;
mod ocr;
mod redact;
mod source;

fn main() {
    pulse_ui::run("Mask", app::Mask::new);
}
