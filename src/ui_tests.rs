//! 不開視窗、直接在記憶體裡操作介面的測試。截圖輸出到 target/shots。

use crate::app::App;
use crate::store::{Mode, Store};
use eframe::egui::{Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// 生成測試用小說。
pub fn novel(chapters: usize, paragraphs: usize) -> String {
    const PARTS: &[&str] = &[
        "清晨的山谷籠罩著一層薄霧，少年背著竹簍，沿著溪邊的石徑慢慢往上走。",
        "「你真的要一個人去嗎？」老人放下手中的茶杯，望向遠方的山脊。",
        "風從林間吹過，帶來松針與泥土的氣味，也帶來遠處若有似無的鐘聲。",
        "他沒有回答，只是把信收進懷裡，心想：等到雪融的時候，一切都會有答案。",
        "城門口擠滿了趕集的人，賣糖葫蘆的、說書的、修傘的，喧鬧聲此起彼落……",
        "夜色漸深，燈火一盞接一盞熄滅，只剩下客棧二樓的窗還透著微光。",
    ];
    let mut out = String::from("測試小說\n這是程式生成的測試文字。\n");
    for c in 1..=chapters {
        out += &format!("\n第{c}章 測試章節之{c}\n\n");
        for p in 0..paragraphs {
            out += "　　";
            for k in 0..(p % 4 + 1) {
                out += PARTS[(c * 7 + p * 3 + k) % PARTS.len()];
            }
            out += "\n\n";
        }
    }
    out
}

struct Setup {
    dir: PathBuf,
    h: Harness<'static, App>,
}

impl Setup {
    fn new(name: &str, text: &[u8]) -> Self {
        let dir = std::env::temp_dir().join(format!("novel-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::new(dir.join("data")).unwrap();
        let file = dir.join("山谷來信.txt");
        std::fs::write(&file, text).unwrap();
        let fonts = dir.join("fonts");
        let mut h = Harness::builder().with_size(vec2(1000.0, 760.0)).with_max_steps(60).wgpu()
            .build_eframe(move |cc| App::new(&cc.egui_ctx, store, fonts));
        h.run_ok();
        let ctx = h.ctx.clone();
        h.state_mut().import(&ctx, vec![crate::app::Source::Path(file)]);
        let start = Instant::now();
        while h.state().books.is_empty() && start.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(20));
            h.step();
        }
        assert_eq!(h.state().books.len(), 1, "{:?}", h.state().notices);
        h.run_ok();
        Self { dir, h }
    }

    fn click(&mut self, label: &str) {
        self.h.get_by_label(label).click();
        self.h.run_ok();
    }

    fn key(&mut self, key: Key) {
        self.h.key_press(key);
        self.h.run_ok();
    }

    fn pos(&self) -> usize {
        self.h.state().reader.as_ref().unwrap().pos
    }

    fn chapter(&self) -> usize {
        self.h.state().reader.as_ref().unwrap().chapter()
    }

    fn shot(&mut self, name: &str) {
        let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/shots");
        std::fs::create_dir_all(&out).unwrap();
        self.h.render().unwrap().save(out.join(format!("{name}.png"))).unwrap();
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn full_reading_flow() {
    let bytes = encoding_rs::BIG5.encode(&novel(30, 40)).0.into_owned();
    let mut t = Setup::new("flow", &bytes);
    assert_eq!(t.h.state().books[0].encoding, "Big5");
    t.shot("1-shelf");
    t.click("閱讀");
    t.click("目錄");
    t.click("第3章 測試章節之3");
    assert_eq!(t.chapter(), 3); // 0 是「開頭」
    t.shot("2-page-toc");
    t.click("目錄");

    // 翻頁：往前兩頁再往回，位置要一致
    let p0 = t.pos();
    t.key(Key::ArrowRight);
    let p1 = t.pos();
    t.key(Key::Space);
    assert!(p0 < p1 && p1 < t.pos());
    t.key(Key::ArrowLeft);
    assert_eq!(t.pos(), p1);
    t.key(Key::ArrowLeft);
    // 從章首往回翻，會到上一章最後一頁；再往前翻就回到章首
    t.key(Key::ArrowLeft);
    assert_eq!(t.chapter(), 2);
    t.key(Key::ArrowRight);
    assert_eq!(t.pos(), p0);

    // 一路翻到章末，不會漏字也不會卡住
    let mut turns = 0;
    while t.chapter() == 3 {
        t.key(Key::ArrowRight);
        turns += 1;
        assert!(turns < 100);
    }
    assert_eq!(t.chapter(), 4);

    // 書籤
    t.key(Key::ArrowRight);
    let marked = t.pos();
    t.key(Key::B);
    t.click("下一章");
    assert_ne!(t.pos(), marked);
    t.click("書籤");
    t.shot("3-bookmarks");
    t.h.get_all_by_label("第4章 測試章節之4").next().unwrap().click();
    t.h.run_ok();
    assert_eq!(t.pos(), marked);
    t.click("書籤");

    // 換字級、換模式後，仍在同一個地方
    t.click("設定");
    t.h.state_mut().settings.size = 30.0;
    t.h.run_ok();
    assert_eq!(t.pos(), marked);
    t.click("夜間");
    t.shot("4-settings-night");
    t.click("捲動");
    t.h.run_ok();
    assert!(t.pos().abs_diff(marked) < 300, "{} {}", t.pos(), marked);
    t.click("設定");

    // 捲動
    let before = t.pos();
    for _ in 0..5 {
        t.h.hover_at(eframe::egui::pos2(500.0, 400.0));
        t.h.event(Event::MouseWheel { unit: MouseWheelUnit::Point, delta: vec2(0.0, -300.0), modifiers: Modifiers::NONE, phase: TouchPhase::Move, source: MouseWheelSource::Wheel });
        t.h.run_ok();
    }
    assert!(t.pos() > before);
    t.shot("5-scroll-night");
    let chapter = t.chapter();
    for _ in 0..60 {
        t.key(Key::Space);
        if t.chapter() != chapter { break }
    }
    assert_eq!(t.chapter(), chapter + 1, "空白鍵讀到底會接下一章");

    // 關掉重開，進度、書籤、設定都還在
    let pos = t.pos();
    t.click("回書架");
    let again = Store::new(t.dir.join("data")).unwrap();
    let book = &again.load_books().0[0];
    assert_eq!((book.pos, book.bookmarks.len()), (pos, 1));
    assert!(book.percent > 5.0 && book.percent < 60.0);
    let s = again.load_settings().0;
    assert_eq!((s.size, s.mode), (30.0, Mode::Scroll));

    // 移除
    t.click("移除");
    t.shot("6-remove");
    t.click("確定移除");
    assert!(t.h.state().books.is_empty());
    t.shot("7-empty");
}

#[test]
fn reaches_hundred_percent() {
    let mut t = Setup::new("end", novel(2, 12).as_bytes());
    t.click("閱讀");
    for _ in 0..60 {
        t.key(Key::ArrowRight);
    }
    assert_eq!(t.h.state().reader.as_ref().unwrap().percent(), 100.0);
}

#[test]
fn simplified_text_has_glyphs() {
    let text = "第一章 风起\n　　清晨的山谷笼罩着薄雾，少年背着竹篓走过石桥，听见远处传来钟声。“你要去哪里？”老人问。\n".to_owned();
    let mut t = Setup::new("simp", &encoding_rs::GBK.encode(&text).0);
    t.click("閱讀");
    t.shot("8-simplified");
    t.click("目錄");
    t.shot("9-toc");
}

/// 大檔案：約 30 MB、一萬章。
#[test]
fn large_file_is_fast() {
    let text = novel(10_000, 25);
    let mb = text.len() as f64 / 1e6;
    let start = Instant::now();
    let mut t = Setup::new("large", &encoding_rs::BIG5.encode(&text).0);
    let import = start.elapsed();
    let start = Instant::now();
    t.click("閱讀");
    let open = start.elapsed();
    t.click("目錄");
    let start = Instant::now();
    for _ in 0..50 {
        t.key(Key::ArrowRight);
    }
    let flip = start.elapsed() / 50;
    println!("{mb:.1} MB：匯入 {import:?}，開書 {open:?}，翻頁 {flip:?}");
    assert!(flip < Duration::from_millis(250));
}

/// 手動檢查任一本 TXT：NOVEL_FILE=路徑 cargo test any_file -- --ignored --nocapture
#[test]
#[ignore]
fn any_file() {
    let bytes = std::fs::read(std::env::var("NOVEL_FILE").unwrap()).unwrap();
    let start = Instant::now();
    let mut t = Setup::new("any", &bytes);
    println!("匯入 {:?}，編碼 {}", start.elapsed(), t.h.state().books[0].encoding);
    t.click("閱讀");
    let r = t.h.state().reader.as_ref().unwrap();
    let (count, last) = (r.chapters.len(), r.chapters.last().unwrap().title.clone());
    println!("{count} 章，最後一章：{last}");
    let (mut turns, mut pos) = (0, t.pos());
    loop {
        t.key(Key::ArrowRight);
        if t.pos() == pos { break }
        assert!(t.pos() > pos);
        pos = t.pos();
        turns += 1;
        if turns == 1500 { t.shot("10-any") }
    }
    println!("從頭翻到尾共 {turns} 次，結束於 {:.1}%", t.h.state().reader.as_ref().unwrap().percent());
}
