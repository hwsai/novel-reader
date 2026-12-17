//! 桌面版的存檔處：exe 旁邊的 data 資料夾，一個名稱就是一個檔案。

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Kv {
    dir: PathBuf,
}

impl Kv {
    pub fn new(dir: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(dir.join("books"))
            .map_err(|e| format!("無法在 {} 建立資料夾：{e}", dir.display()))?;
        Ok(Self { dir })
    }

    pub fn get(&self, key: &str) -> Option<Vec<u8>> {
        fs::read(self.dir.join(key)).ok()
    }

    pub fn put(&self, key: &str, data: &[u8]) -> Result<(), String> {
        write_safely(&self.dir.join(key), data)
    }

    pub fn remove(&self, key: &str) {
        let _ = fs::remove_file(self.dir.join(key));
    }

    pub fn rename(&self, from: &str, to: &str) {
        let _ = fs::rename(self.dir.join(from), self.dir.join(to));
    }

    /// 檔案隨時讀得到，不用等
    pub fn fetch(&self, _keys: Vec<String>, done: Box<dyn FnOnce() + Send>) {
        done();
    }

    pub fn forget(&self, _keys: &[String]) {}

    /// 桌面版寫入失敗會當場回報，不會有晚到的錯誤
    pub fn take_error(&self) -> Option<String> {
        None
    }
}

/// 先寫暫存檔再改名：就算寫到一半斷電，舊檔也還在。
fn write_safely(path: &Path, data: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, data)
        .and_then(|_| fs::rename(&tmp, path))
        .map_err(|e| format!("無法寫入 {}：{e}", path.display()))
}
