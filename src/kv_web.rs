//! 網頁版（iPhone）的存檔處：瀏覽器內建的資料庫 IndexedDB。
//!
//! IndexedDB 只能「非同步」存取（像 Python 的 async/await），但畫面程式是一般函式，
//! 所以這裡在記憶體裡放一份快取（HashMap，相當於 dict）：
//! - 書架和設定在程式啟動時先整份讀進來；
//! - 寫入時先改快取，再在背景寫進資料庫；
//! - 書的全文很大，要開書時才讀（fetch），交給閱讀畫面後就丟掉（forget）。

use idb::builder::{DatabaseBuilder, ObjectStoreBuilder};
use idb::{Database, TransactionMode};
use js_sys::Uint8Array;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use wasm_bindgen::JsValue;

const STORE: &str = "kv";

struct Inner {
    db: Database,
    cache: RefCell<HashMap<String, Vec<u8>>>,
    error: RefCell<Option<String>>,
}

/// Rc 相當於 Python 裡多個變數指向同一個物件；clone 只是多一個參照。
#[derive(Clone)]
pub struct Kv(Rc<Inner>);

impl Kv {
    /// 打開資料庫，並先把書架和設定讀進來。
    pub async fn open() -> Result<Self, String> {
        let db = DatabaseBuilder::new("novel-reader")
            .version(1)
            .add_object_store(ObjectStoreBuilder::new(STORE))
            .build()
            .await
            .map_err(|e| format!("無法開啟瀏覽器資料庫：{e}"))?;
        let kv = Self(Rc::new(Inner { db, cache: RefCell::default(), error: RefCell::default() }));
        for key in ["library.json", "settings.json"] {
            kv.load(key).await?;
        }
        // 請瀏覽器把資料當成「重要」，空間不足時不要自動清掉
        if let Some(w) = web_sys::window() {
            if let Ok(p) = w.navigator().storage().persist() {
                let _ = wasm_bindgen_futures::JsFuture::from(p).await;
            }
        }
        Ok(kv)
    }

    async fn load(&self, key: &str) -> Result<(), String> {
        let tx = self.0.db.transaction(&[STORE], TransactionMode::ReadOnly).map_err(|e| e.to_string())?;
        let store = tx.object_store(STORE).map_err(|e| e.to_string())?;
        let value = store.get(JsValue::from_str(key)).map_err(|e| e.to_string())?.await.map_err(|e| e.to_string())?;
        if let Some(v) = value {
            self.0.cache.borrow_mut().insert(key.to_owned(), Uint8Array::new(&v).to_vec());
        }
        Ok(())
    }

    pub fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.0.cache.borrow().get(key).cloned()
    }

    pub fn put(&self, key: &str, data: &[u8]) -> Result<(), String> {
        self.0.cache.borrow_mut().insert(key.to_owned(), data.to_vec());
        let value: JsValue = Uint8Array::from(data).into();
        self.write(key, move |store, key| store.put(&value, Some(&key)).map(|_| ()))
    }

    pub fn remove(&self, key: &str) {
        self.0.cache.borrow_mut().remove(key);
        let _ = self.write(key, |store, key| store.delete(key).map(|_| ()));
    }

    pub fn rename(&self, from: &str, to: &str) {
        if let Some(data) = self.get(from) {
            let _ = self.put(to, &data);
            self.remove(from);
        }
    }

    /// 開一個寫入交易，背景等它完成；失敗的話記下來，之後顯示給使用者。
    /// 交易是當場開的，所以多次寫入會照呼叫順序生效。
    fn write(
        &self,
        key: &str,
        op: impl FnOnce(&idb::ObjectStore, JsValue) -> Result<(), idb::Error>,
    ) -> Result<(), String> {
        let tx = self.0.db.transaction(&[STORE], TransactionMode::ReadWrite).map_err(|e| e.to_string())?;
        let store = tx.object_store(STORE).map_err(|e| e.to_string())?;
        op(&store, JsValue::from_str(key)).map_err(|e| e.to_string())?;
        let inner = self.0.clone();
        let key = key.to_owned();
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(e) = tx.await {
                *inner.error.borrow_mut() = Some(format!("存檔失敗（{key}）：{e}；可能是手機空間不足"));
            }
        });
        Ok(())
    }

    /// 從資料庫讀出這些資料放進快取，讀完呼叫 done。
    pub fn fetch(&self, keys: Vec<String>, done: Box<dyn FnOnce() + Send>) {
        let kv = self.clone();
        wasm_bindgen_futures::spawn_local(async move {
            for key in keys {
                if kv.get(&key).is_none() {
                    if let Err(e) = kv.load(&key).await {
                        *kv.0.error.borrow_mut() = Some(e);
                    }
                }
            }
            done();
        });
    }

    pub fn forget(&self, keys: &[String]) {
        let mut cache = self.0.cache.borrow_mut();
        for k in keys {
            cache.remove(k);
        }
    }

    pub fn take_error(&self) -> Option<String> {
        self.0.error.borrow_mut().take()
    }
}
