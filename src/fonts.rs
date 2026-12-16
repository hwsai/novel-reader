//! 字型：內建四套 Noto 字型（編進 exe），另外可用系統字型與 exe 旁 fonts 資料夾裡的字型。

use eframe::egui::{Context, FontData, FontDefinitions, FontFamily};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const DEFAULT: &str = "明體（內建）";
const SANS: &str = "黑體（內建）";

// include_bytes!：編譯時把檔案內容直接塞進 exe，執行時就不需要額外檔案
static NOTO_SANS_TC: &[u8] = include_bytes!("../assets/fonts/NotoSansTC-Regular.otf");
static NOTO_SERIF_TC: &[u8] = include_bytes!("../assets/fonts/NotoSerifTC-Regular.otf");
static NOTO_SANS_SC: &[u8] = include_bytes!("../assets/fonts/NotoSansSC-Regular.otf");
static NOTO_SERIF_SC: &[u8] = include_bytes!("../assets/fonts/NotoSerifSC-Regular.otf");

/// 可選的字型：(顯示名稱, 檔案路徑)。內建字型沒有路徑。
pub fn available(custom_dir: &Path) -> Vec<(String, Option<PathBuf>)> {
    let mut list = vec![(DEFAULT.to_owned(), None), (SANS.to_owned(), None)];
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
    add("sans", FontData::from_static(NOTO_SANS_TC));
    add("serif", FontData::from_static(NOTO_SERIF_TC));
    add("sc", FontData::from_static(NOTO_SANS_SC));
    add("serif-sc", FontData::from_static(NOTO_SERIF_SC));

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
