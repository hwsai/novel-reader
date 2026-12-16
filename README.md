# 小說閱讀器

免安裝的 Windows 小說閱讀器（TXT、EPUB），用 Rust + egui 寫成。

- 書、進度、書籤、設定都存在 exe 旁邊的 `data\`，整個資料夾搬走就能繼續用
- 想加字型：把 ttf / otf / ttc 放進 exe 旁邊的 `fonts\`
- 編譯：`D:\hwsDev\tools\release.cmd novel-reader`
- 測試：`cargo test`（介面截圖會輸出到 `target\shots`）

| 檔案 | 用途 |
|---|---|
| `src/book.rs` | 編碼判斷、切章節、讀 EPUB |
| `src/store.rs` | 存檔與讀檔 |
| `src/reader.rs` | 閱讀畫面 |
| `src/app.rs` | 書架與匯入 |
| `src/fonts.rs` | 字型 |

內建字型為 Noto CJK，採 SIL Open Font License，授權全文見 `assets/fonts/OFL-LICENSE.txt`。
