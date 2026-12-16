//! 小說閱讀器：程式進入點（相當於 Python 的 if __name__ == "__main__"）。

// 正式版不要跳出黑色的命令列視窗
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod book;
mod fonts;
mod reader;
mod store;
#[cfg(test)]
mod ui_tests;

use eframe::egui;

fn main() {
    if let Err(e) = run() {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("小說閱讀器無法啟動")
            .set_description(e)
            .show();
    }
}

fn run() -> Result<(), String> {
    // 免安裝：所有資料都跟著 exe 走
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("找不到程式所在資料夾")?.to_owned();
    let store = store::Store::new(dir.join("data"))?;

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("小說閱讀器")
            .with_inner_size([1000.0, 760.0])
            .with_min_inner_size([480.0, 360.0]),
        ..Default::default()
    };
    eframe::run_native("novel-reader", options, Box::new(move |cc| {
        Ok(Box::new(app::App::new(&cc.egui_ctx, store, dir.join("fonts"))))
    }))
    .map_err(|e| e.to_string())
}
