//! 存檔：書架、進度、書籤、設定。
//! 桌面版放在 exe 旁邊的 data 資料夾；網頁版（iPhone）放在瀏覽器的資料庫裡。

use crate::book::{self, Chapter};
use crate::kv::Kv;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use web_time::{SystemTime, UNIX_EPOCH};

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
    // web_time：桌面版等同標準函式庫；網頁版改問瀏覽器時間（標準的 SystemTime 在網頁裡不能用）
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// 存檔的地方。資料一律用「名稱 → 位元組」存（像 Python 的 dict），
/// 桌面版的 Kv 是 exe 旁的 data 資料夾，網頁版的 Kv 是瀏覽器內建的資料庫 IndexedDB。
#[derive(Clone)]
pub struct Store {
    kv: Kv,
}

impl Store {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(dir: std::path::PathBuf) -> Result<Self, String> {
        Ok(Self { kv: Kv::new(dir)? })
    }

    #[cfg(target_arch = "wasm32")]
    pub fn new(kv: Kv) -> Self {
        Self { kv }
    }

    /// 讀 JSON。資料壞掉時改名保留成 .bad，不直接蓋掉使用者的資料。
    fn load<T: DeserializeOwned + Default>(&self, name: &str) -> (T, Option<String>) {
        let Some(raw) = self.kv.get(name) else { return (T::default(), None) };
        match serde_json::from_slice(&raw) {
            Ok(v) => (v, None),
            Err(e) => {
                self.kv.rename(name, &name.replace(".json", ".bad"));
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
        self.kv.put(name, &json)
    }

    /// 背景存檔失敗的訊息（網頁版寫入資料庫是非同步的，錯誤晚一點才知道）。
    pub fn take_error(&self) -> Option<String> {
        self.kv.take_error()
    }

    fn keys(id: &str) -> Vec<String> {
        vec![format!("books/{id}.txt"), format!("books/{id}.json")]
    }

    /// 開書前先把內容備妥，好了就呼叫 done。
    /// 桌面版立刻呼叫；網頁版要先從資料庫讀出來（像 Python 的 await）。
    pub fn prepare(&self, id: &str, done: impl FnOnce() + Send + 'static) {
        self.kv.fetch(Self::keys(id), Box::new(done));
    }

    pub fn open(&self, id: &str) -> Result<(String, Vec<Chapter>), String> {
        let keys = Self::keys(id);
        let text = self.kv.get(&keys[0]).ok_or("讀不到書的內容")?;
        let toc = self.kv.get(&keys[1]).ok_or("讀不到章節資料")?;
        // 書已經交給閱讀畫面，網頁版就不必在記憶體裡多留一份
        self.kv.forget(&keys);
        let text = String::from_utf8(text).map_err(|_| "書的內容損壞，請重新匯入")?;
        let chapters: Vec<Chapter> = serde_json::from_slice(&toc).map_err(|e| format!("章節資料損壞：{e}"))?;
        let valid = !chapters.is_empty()
            && chapters.iter().all(|c| c.start < c.end && text.get(c.start..c.end).is_some());
        if valid { Ok((text, chapters)) } else { Err("章節資料與內容不符，請重新匯入".into()) }
    }

    pub fn remove(&self, id: &str) {
        for key in Self::keys(id) {
            self.kv.remove(&key);
        }
    }

    /// 匯入一個檔案（檔名＋內容）：解析後把整理過的全文存起來，原檔不會被更動。
    pub fn import(&self, file_name: &str, bytes: &[u8], forced: Option<&'static encoding_rs::Encoding>) -> Result<Book, String> {
        let path = std::path::Path::new(file_name);
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = path.extension().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let parsed = match ext.as_str() {
            "epub" => book::parse_epub(bytes)?,
            "txt" => book::parse_txt(bytes, forced)?,
            _ => return Err("只支援 .txt 和 .epub".into()),
        };
        let id = format!("{:016x}", fnv1a(parsed.text.as_bytes()));
        let keys = Self::keys(&id);
        self.kv.put(&keys[0], parsed.text.as_bytes())?;
        let toc = serde_json::to_vec(&parsed.chapters).map_err(|e| e.to_string())?;
        self.kv.put(&keys[1], &toc)?;
        self.kv.forget(&keys);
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

/// 內容指紋（類似 Python 的 hashlib），同一本書重複匯入時會得到相同的 id。
fn fnv1a(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf29ce484222325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100000001b3))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn import_open_and_recover() {
        let dir = std::env::temp_dir().join(format!("novel-store-{}", std::process::id()));
        let store = Store::new(dir.join("data")).unwrap();
        let bytes = encoding_rs::BIG5.encode(crate::book::tests::TRAD).0;
        let book = store.import("測試書.txt", &bytes, None).unwrap();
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
