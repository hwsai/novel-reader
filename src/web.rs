//! 網頁版（iPhone）的進入點：下載字型、打開瀏覽器資料庫，然後在網頁的畫布上啟動程式。
//!
//! async fn 就像 Python 的 async def；spawn_local 相當於 asyncio.create_task。

use crate::{app::App, fonts, kv::Kv, store::Store};
use std::path::PathBuf;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

pub fn start() {
    // 萬一程式出錯當掉，在畫面上說明，而不是只剩一片空白
    std::panic::set_hook(Box::new(|info| {
        if let Some(doc) = web_sys::window().and_then(|w| w.document())
            && let (Ok(el), Some(body)) = (doc.create_element("div"), doc.body())
        {
            el.set_class_name("crash");
            el.set_text_content(Some(&format!("程式出錯了，請關掉重開。你的書和進度都還在。\n\n{info}")));
            let _ = body.append_child(&el);
        }
    }));
    wasm_bindgen_futures::spawn_local(async {
        if let Err(e) = run().await {
            status(&format!("無法啟動：{e}"));
        }
    });
}

/// 改網頁上那行「載入中」的文字
fn status(text: &str) {
    if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("status")) {
        el.set_text_content(Some(text));
    }
}

fn js_err(e: JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}

async fn download(name: &str) -> Result<&'static [u8], String> {
    let window = web_sys::window().ok_or("沒有 window")?;
    let resp: web_sys::Response = JsFuture::from(window.fetch_with_str(&format!("fonts/{name}")))
        .await.map_err(js_err)?.dyn_into().map_err(js_err)?;
    if !resp.ok() {
        return Err(format!("下載 {name} 失敗（{}）", resp.status()));
    }
    let buf = JsFuture::from(resp.array_buffer().map_err(js_err)?).await.map_err(js_err)?;
    // leak：這份資料要用到程式結束，交出所有權換一個永久有效的參照
    Ok(js_sys::Uint8Array::new(&buf).to_vec().leak())
}

async fn run() -> Result<(), String> {
    status("載入字型中（第一次約 22 MB，之後離線也能用）…");
    let (sans_tc, serif_tc, sans_sc) = (
        download("NotoSansTC-Regular.otf").await?,
        download("NotoSerifTC-Regular.otf").await?,
        download("NotoSansSC-Regular.otf").await?,
    );
    fonts::set_builtin(fonts::Builtin { sans_tc, serif_tc, sans_sc, serif_sc: None });

    status("開啟書架…");
    let store = Store::new(Kv::open().await?);

    let canvas = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("app"))
        .ok_or("找不到畫布")?
        .dyn_into::<web_sys::HtmlCanvasElement>()
        .map_err(|_| "畫布型別不對")?;
    eframe::WebRunner::new()
        .start(canvas, eframe::WebOptions::default(), Box::new(move |cc| {
            Ok(Box::new(App::new(&cc.egui_ctx, store, PathBuf::new())))
        }))
        .await
        .map_err(js_err)?;
    status("");
    if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("loading")) {
        el.remove();
    }
    Ok(())
}
