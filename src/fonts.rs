//! 字型：內建 Noto 字型，另外可用系統字型與 exe 旁 fonts 資料夾裡的字型。
//!
//! 桌面版把四套字型編進 exe；網頁版為了讓程式小一點，改成開網頁時另外下載三套
//! （沒有簡體明體，簡體字一律用簡體黑體補），下載後瀏覽器會留著，之後離線也能用。

use eframe::egui::{Context, FontData, FontDefinitions, FontFamily};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// 內建字型的內容。&'static [u8] 是「程式結束前都不會消失的一串位元組」。
pub struct Builtin {
    pub sans_tc: &'static [u8],
    pub serif_tc: &'static [u8],
    pub sans_sc: &'static [u8],
    pub serif_sc: Option<&'static [u8]>,
}

/// OnceLock：只能設定一次的全域變數。網頁版下載完字型後設定。
static BUILTIN: OnceLock<Builtin> = OnceLock::new();

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn set_builtin(fonts: Builtin) {
    let _ = BUILTIN.set(fonts);
}

#[cfg(not(target_arch = "wasm32"))]
fn builtin() -> &'static Builtin {
    // include_bytes!：編譯時把檔案內容直接塞進 exe，執行時就不需要額外檔案
    BUILTIN.get_or_init(|| Builtin {
        sans_tc: include_bytes!("../assets/fonts/NotoSansTC-Regular.otf"),
        serif_tc: include_bytes!("../assets/fonts/NotoSerifTC-Regular.otf"),
        sans_sc: include_bytes!("../assets/fonts/NotoSansSC-Regular.otf"),
        serif_sc: Some(include_bytes!("../assets/fonts/NotoSerifSC-Regular.otf")),
    })
}

#[cfg(target_arch = "wasm32")]
fn builtin() -> &'static Builtin {
    BUILTIN.get().expect("字型還沒下載完")
}

pub const DEFAULT: &str = "明體（內建）";
const SANS: &str = "黑體（內建）";


/// 可選的字型：(顯示名稱, 檔案路徑)。內建字型沒有路徑。
pub fn available(custom_dir: &Path) -> Vec<(String, Option<PathBuf>)> {
    let mut list = vec![(DEFAULT.to_owned(), None), (SANS.to_owned(), None)];
    if cfg!(target_arch = "wasm32") {
        return list; // 網頁版讀不到手機上的字型檔
    }
    let system = PathBuf::from(std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into())).join("Fonts");
    for (name, file) in [("微軟正黑體", "msjh.ttc"), ("標楷體", "kaiu.ttf"), ("新細明體", "mingliu.ttc"), ("微軟雅黑", "msyh.ttc")] {
        let path = system.join(file);
        if path.exists() {
            list.push((name.to_owned(), Some(path)));
        }
    }
    let mut custom: Vec<_> = std::fs::read_dir(custom_dir).into_iter().flatten().flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| ["ttf", "otf", "ttc"].contains(&e.to_string_lossy().to_lowercase().as_str())))
        .collect();
    custom.sort();
    for p in custom {
        let name = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        list.push((name, Some(p)));
    }
    list
}

pub fn reader_family() -> FontFamily {
    FontFamily::Name("reader".into())
}

/// 套用字型。介面固定用黑體，內文用使用者選的；缺字時依序往後找。
pub fn apply(ctx: &Context, chosen: &str, list: &[(String, Option<PathBuf>)]) -> Result<(), String> {
    let mut defs = FontDefinitions::default();
    let mut add = |name: &str, data: FontData| {
        defs.font_data.insert(name.to_owned(), Arc::new(data));
    };
    let b = builtin();
    add("sans", FontData::from_static(b.sans_tc));
    add("serif", FontData::from_static(b.serif_tc));
    add("sc", FontData::from_static(b.sans_sc));
    add("serif-sc", FontData::from_static(b.serif_sc.unwrap_or(b.sans_sc)));

    let mut error = None;
    let first = match list.iter().find(|(n, _)| n == chosen) {
        Some((_, Some(path))) => match std::fs::read(path) {
            // 先驗證是不是字型檔，壞檔直接交給 egui 會讓程式當掉
            Ok(data) if is_font(&data) => {
                add("custom", FontData::from_owned(data));
                "custom"
            }
            _ => {
                error = Some(format!("字型「{chosen}」無法使用，改用內建字型"));
                "serif"
            }
        },
        Some((n, None)) if n == SANS => "sans",
        _ => "serif",
    };
    let fallback = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let chain = |head: &[&str]| head.iter().map(|s| s.to_string()).chain(fallback.clone()).collect::<Vec<_>>();
    // 繁體字型缺的簡體字，用同風格的簡體字型補，字形才不會混雜
    let backup = if first == "sans" { ["sc", "serif-sc"] } else { ["serif-sc", "sc"] };
    defs.families.insert(reader_family(), chain(&[first, backup[0], "sans", backup[1]]));
    defs.families.insert(FontFamily::Proportional, chain(&["sans", "sc"]));
    ctx.set_fonts(defs);
    error.map_or(Ok(()), Err)
}

fn is_font(data: &[u8]) -> bool {
    data.len() > 1000 && matches!(&data[..4], b"OTTO" | b"ttcf" | b"true" | [0, 1, 0, 0])
}
