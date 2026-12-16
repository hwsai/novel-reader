//! 存檔：書架、進度、書籤、設定。全部放在 exe 旁邊的 data 資料夾。

use crate::book::{self, Chapter};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bookmark {
    pub pos: usize,
    pub chapter: String,
    pub snippet: String,
}

/// 書架上的一本書（只有資訊，全文另外存）。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Book {
    pub id: String,
    pub title: String,
    pub encoding: String,
    pub pos: usize,
    pub percent: f32,
    pub chapter: String,
    pub last_read: u64,
    #[serde(default)]
    pub bookmarks: Vec<Bookmark>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Mode {
    Scroll,
    Page,
}

/// #[serde(default)]：舊版設定檔缺欄位時自動補預設值。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub font: String,
    pub size: f32,
    pub line: f32,
    pub para: f32,
    pub width: f32,
    pub bg: [u8; 3],
    pub fg: [u8; 3],
    pub mode: Mode,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font: crate::fonts::DEFAULT.into(),
            size: 22.0,
            line: 1.7,
            para: 0.6,
            width: 760.0,
            bg: [246, 239, 222],
            fg: [62, 50, 38],
            mode: Mode::Page,
        }
    }
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[derive(Clone)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(dir.join("books"))
            .map_err(|e| format!("無法在 {} 建立資料夾：{e}", dir.display()))?;
        Ok(Self { dir })
    }

    /// 讀 JSON。檔案壞掉時改名保留成 .bad，不直接蓋掉使用者的資料。
    fn load<T: DeserializeOwned + Default>(&self, name: &str) -> (T, Option<String>) {
        let path = self.dir.join(name);
        let Ok(raw) = fs::read(&path) else { return (T::default(), None) };
        match serde_json::from_slice(&raw) {
            Ok(v) => (v, None),
            Err(e) => {
                let _ = fs::rename(&path, path.with_extension("bad"));
                (T::default(), Some(format!("{name} 損壞，已另存為 .bad 並重新開始（{e}）")))
            }
        }
    }

    pub fn load_books(&self) -> (Vec<Book>, Option<String>) {
        self.load("library.json")
    }

    pub fn load_settings(&self) -> (Settings, Option<String>) {
        self.load("settings.json")
    }

    pub fn save<T: Serialize>(&self, name: &str, value: &T) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
        write_safely(&self.dir.join(name), &json)
    }

    pub fn open(&self, id: &str) -> Result<(String, Vec<Chapter>), String> {
        let books = self.dir.join("books");
        let text = fs::read_to_string(books.join(format!("{id}.txt"))).map_err(|e| format!("讀不到書的內容：{e}"))?;
        let toc = fs::read(books.join(format!("{id}.json"))).map_err(|e| format!("讀不到章節資料：{e}"))?;
        let chapters: Vec<Chapter> = serde_json::from_slice(&toc).map_err(|e| format!("章節資料損壞：{e}"))?;
        let valid = !chapters.is_empty()
            && chapters.iter().all(|c| c.start < c.end && text.get(c.start..c.end).is_some());
        if valid { Ok((text, chapters)) } else { Err("章節資料與內容不符，請重新匯入".into()) }
    }

    pub fn remove(&self, id: &str) {
        for ext in ["txt", "json"] {
            let _ = fs::remove_file(self.dir.join("books").join(format!("{id}.{ext}")));
        }
    }

    /// 匯入一個檔案：解析後把整理過的全文複製進 data\books，原檔不會被更動。
    pub fn import(&self, path: &Path, forced: Option<&'static encoding_rs::Encoding>) -> Result<Book, String> {
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = path.extension().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let bytes = fs::read(path).map_err(|e| format!("讀取失敗：{e}"))?;
        let parsed = match ext.as_str() {
            "epub" => book::parse_epub(&bytes)?,
            "txt" => book::parse_txt(&bytes, forced)?,
            _ => return Err("只支援 .txt 和 .epub".into()),
        };
        let id = format!("{:016x}", fnv1a(parsed.text.as_bytes()));
        let books = self.dir.join("books");
        write_safely(&books.join(format!("{id}.txt")), parsed.text.as_bytes())?;
        let toc = serde_json::to_vec(&parsed.chapters).map_err(|e| e.to_string())?;
        write_safely(&books.join(format!("{id}.json")), &toc)?;
        Ok(Book {
            id,
            title: parsed.title.unwrap_or(name),
            encoding: parsed.encoding,
            pos: 0,
            percent: 0.0,
            chapter: parsed.chapters[0].title.clone(),
            last_read: now(),
            bookmarks: Vec::new(),
        })
    }
}

/// 先寫暫存檔再改名：就算寫到一半斷電，舊檔也還在。
fn write_safely(path: &Path, data: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, data)
        .and_then(|_| fs::rename(&tmp, path))
        .map_err(|e| format!("無法寫入 {}：{e}", path.display()))
}

/// 內容指紋（類似 Python 的 hashlib），同一本書重複匯入時會得到相同的 id。
fn fnv1a(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf29ce484222325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100000001b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_open_and_recover() {
        let dir = std::env::temp_dir().join(format!("novel-store-{}", std::process::id()));
        let store = Store::new(dir.join("data")).unwrap();
        let src = dir.join("測試書.txt");
        fs::write(&src, encoding_rs::BIG5.encode(crate::book::tests::TRAD).0).unwrap();
        let book = store.import(&src, None).unwrap();
        assert_eq!((book.title.as_str(), book.encoding.as_str()), ("測試書", "Big5"));
        assert_eq!(store.open(&book.id).unwrap().1.len(), 3);
        store.save("library.json", &vec![book.clone()]).unwrap();
        assert_eq!(store.load_books().0[0].id, book.id);
        // 損壞的檔案會被保留
        fs::write(dir.join("data/library.json"), "{oops").unwrap();
        assert!(store.load_books().1.is_some());
        assert!(dir.join("data/library.bad").exists());
        store.remove(&book.id);
        assert!(store.open(&book.id).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
