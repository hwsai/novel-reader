# 小說閱讀器

TXT、EPUB 小說閱讀器，用 Rust + egui 寫成。同一份程式碼編成兩個版本：

- **Windows 版**：免安裝的 exe
- **iPhone 版（網頁）**：<https://hwsai.github.io/novel-reader/>，用 Safari 打開後「加入主畫面」就像一般 App，開過一次之後沒網路也能用

## 資料存在哪裡

- Windows：書、進度、書籤、設定都存在 exe 旁邊的 `data\`，整個資料夾搬走就能繼續用。想加字型：把 ttf / otf / ttc 放進 exe 旁邊的 `fonts\`
- iPhone：存在 Safari 的網站資料裡（IndexedDB），書匯入一次就一直在。注意：刪掉主畫面上的圖示或在 Safari 設定清除網站資料，書和進度會一起消失。兩邊的資料不會同步

## 編譯

- 兩個版本一起：`D:\hwsDev\tools\release.cmd novel-reader`
  （exe 放到 `apps\novel-reader\`，網頁版放到 `apps\novel-reader\web\`）
- 上線：`git push`，GitHub Actions 會自動編譯網頁版並更新上面的網址
- 只測網頁版：`trunk serve`，再用瀏覽器開 <http://127.0.0.1:8080>
- 測試：`cargo test`（介面截圖會輸出到 `target\shots`）

| 檔案 | 用途 |
|---|---|
| `src/book.rs` | 編碼判斷、切章節、讀 EPUB |
| `src/store.rs` | 存檔與讀檔（兩個版本共用） |
| `src/kv_desktop.rs` | Windows 版的存檔處：data 資料夾 |
| `src/kv_web.rs` | 網頁版的存檔處：瀏覽器資料庫 |
| `src/web.rs` | 網頁版的進入點：下載字型、啟動 |
| `src/reader.rs` | 閱讀畫面 |
| `src/app.rs` | 書架與匯入 |
| `src/fonts.rs` | 字型 |
| `web/` | 網頁外殼、離線快取（sw.js）、主畫面圖示 |
| `Trunk.toml` | 網頁版的建置設定 |

內建字型為 Noto CJK，採 SIL Open Font License，授權全文見 `assets/fonts/OFL-LICENSE.txt`。
