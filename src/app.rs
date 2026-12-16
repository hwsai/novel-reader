//! 主畫面：書架、匯入、存檔時機。閱讀畫面在 reader.rs。
//!
//! egui 的運作方式：每一幀都重新呼叫一次 ui()，用目前的資料把整個畫面「畫一遍」，
//! 按鈕是否被按下就直接從回傳值得知，不需要另外註冊事件。

use crate::fonts;
use crate::reader::{Action, Reader};
use crate::store::{Book, Settings, Store, now};
use eframe::egui::{self, Align, Color32, Layout, RichText, Ui};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// 背景工作（匯入）完成後傳回主畫面的訊息。
enum Message {
    Started(usize),
    Imported(Box<Result<Book, String>>),
}

const ENCODINGS: &[(&str, Option<&encoding_rs::Encoding>)] = &[
    ("自動", None),
    ("UTF-8", Some(encoding_rs::UTF_8)),
    ("Big5（繁體）", Some(encoding_rs::BIG5)),
    ("GBK（簡體）", Some(encoding_rs::GB18030)),
];

/// 一次匯入工作，在背景執行緒裡跑。
struct Job {
    store: Store,
    tx: Sender<Message>,
    ctx: egui::Context,
    encoding: Option<&'static encoding_rs::Encoding>,
}

impl Job {
    fn run(self, paths: Vec<PathBuf>) {
        let _ = self.tx.send(Message::Started(paths.len()));
        self.ctx.request_repaint();
        for path in paths {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let import = std::panic::AssertUnwindSafe(|| self.store.import(&path, self.encoding));
            // 萬一某個怪檔讓解析程式出錯，也只影響那一本
            let result = std::panic::catch_unwind(import)
                .unwrap_or_else(|_| Err("檔案格式異常".into()))
                .map_err(|e| format!("{name}：{e}"));
            let _ = self.tx.send(Message::Imported(Box::new(result)));
            self.ctx.request_repaint();
        }
    }
}

pub struct App {
    pub store: Store,
    pub settings: Settings,
    pub books: Vec<Book>,
    pub reader: Option<Reader>,
    pub notices: Vec<String>,
    fonts: Vec<(String, Option<PathBuf>)>,
    applied: Option<Settings>,
    tx: Sender<Message>,
    rx: Receiver<Message>,
    importing: usize,
    encoding: usize,
    deleting: Option<String>,
    dirty: bool,
    last_save: Instant,
}

impl App {
    pub fn new(ctx: &egui::Context, store: Store, font_dir: PathBuf) -> Self {
        // Ctrl +/- 留給「調整字級」用
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let (books, e1) = store.load_books();
        let (settings, e2) = store.load_settings();
        let (tx, rx) = channel();
        Self {
            store, settings, books,
            reader: None,
            notices: e1.into_iter().chain(e2).collect(),
            fonts: fonts::available(&font_dir),
            applied: None,
            tx, rx,
            importing: 0,
            encoding: 0,
            deleting: None,
            dirty: false,
            last_save: Instant::now(),
        }
    }

    /// 設定有變時才重新套用字型與配色。
    fn apply_settings(&mut self, ctx: &egui::Context) {
        if self.applied.as_ref() == Some(&self.settings) {
            return;
        }
        if self.applied.as_ref().is_none_or(|a| a.font != self.settings.font) {
            if let Err(e) = fonts::apply(ctx, &self.settings.font, &self.fonts) {
                self.notices.push(e);
                self.settings.font = fonts::DEFAULT.into();
            }
        }
        let [r, g, b] = self.settings.bg;
        let bg = Color32::from_rgb(r, g, b);
        let dark = u32::from(r) * 3 + u32::from(g) * 6 + u32::from(b) < 1280;
        let theme = if dark { egui::Theme::Dark } else { egui::Theme::Light };
        ctx.set_theme(theme);
        ctx.style_mut_of(theme, |s| {
            s.visuals.panel_fill = bg;
            for f in s.text_styles.values_mut() {
                f.size = f.size.max(15.0);
            }
            s.spacing.button_padding = egui::vec2(8.0, 4.0);
        });
        self.dirty |= self.applied.is_some();
        self.applied = Some(self.settings.clone());
    }

    pub fn import(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        let job = self.job(ctx);
        // 開一條背景執行緒處理，大檔案匯入時畫面才不會卡住
        std::thread::spawn(move || job.run(paths));
    }

    fn pick_files(&mut self, ctx: &egui::Context) {
        let job = self.job(ctx);
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .set_title("選擇小說檔案")
                .add_filter("小說（TXT、EPUB）", &["txt", "epub"])
                .pick_files();
            job.run(picked.unwrap_or_default());
        });
    }

    fn job(&mut self, ctx: &egui::Context) -> Job {
        // 指定編碼只用一次，匯入後自動回到「自動」，避免影響下一本
        let encoding = ENCODINGS[std::mem::take(&mut self.encoding)].1;
        Job { store: self.store.clone(), tx: self.tx.clone(), ctx: ctx.clone(), encoding }
    }

    fn receive(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Message::Started(n) => self.importing += n,
                Message::Imported(result) => {
                    self.importing = self.importing.saturating_sub(1);
                    match *result {
                        Err(e) => self.notices.push(e),
                        Ok(book) => match self.books.iter().find(|b| b.id == book.id) {
                            Some(old) => self.notices.push(format!("《{}》已經在書架上，進度保留", old.title)),
                            None => {
                                self.books.push(book);
                                self.dirty = true;
                            }
                        },
                    }
                }
            }
        }
    }

    pub fn save(&mut self) {
        let result = self.store.save("library.json", &self.books)
            .and_then(|_| self.store.save("settings.json", &self.settings));
        match result {
            Ok(()) => self.dirty = false,
            Err(e) if !self.notices.contains(&e) => self.notices.push(e),
            Err(_) => {}
        }
        self.last_save = Instant::now();
    }

    pub fn open(&mut self, id: &str) {
        let Some(book) = self.books.iter_mut().find(|b| b.id == id) else { return };
        match self.store.open(id) {
            Ok((text, chapters)) => {
                book.last_read = now();
                self.reader = Some(Reader::new(book, text, chapters));
                self.dirty = true;
            }
            Err(e) => self.notices.push(format!("《{}》{e}", book.title)),
        }
    }

    pub fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.receive();
        self.apply_settings(&ctx);

        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_owned()).collect());
        if !dropped.is_empty() {
            self.import(&ctx, dropped);
            ctx.request_repaint();
        }

        if !self.notices.is_empty() {
            egui::Panel::top("notices").show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("知道了").clicked() {
                        self.notices.clear();
                    }
                    ui.vertical(|ui| {
                        for n in self.notices.iter().rev().take(5) {
                            ui.label(n);
                        }
                    });
                });
            });
        }

        match &mut self.reader {
            None => self.shelf(ui),
            Some(reader) => {
                let names: Vec<&str> = self.fonts.iter().map(|f| f.0.as_str()).collect();
                let action = reader.show(ui, &mut self.settings, &names);
                let id = &reader.id;
                if let Some(book) = self.books.iter_mut().find(|b| &b.id == id) {
                    self.dirty |= reader.write_back(book);
                }
                if action == Action::Close {
                    self.reader = None;
                    self.save();
                    ctx.request_repaint();
                }
            }
        }

        // 有變動時最多每 2 秒存一次；就算程式被強制關閉也只會少一點點進度
        if self.dirty {
            let wait = Duration::from_secs(2).saturating_sub(self.last_save.elapsed());
            if wait.is_zero() {
                self.save();
            } else {
                ctx.request_repaint_after(wait);
            }
        }
    }

    fn shelf(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("書架").size(26.0).strong());
                ui.add_space(12.0);
                if ui.button("匯入小說").clicked() {
                    self.pick_files(&ctx);
                }
                let label = ui.label("TXT 編碼").id;
                egui::ComboBox::from_id_salt("encoding")
                    .selected_text(ENCODINGS[self.encoding].0)
                    .show_ui(ui, |ui| {
                        for (i, (name, _)) in ENCODINGS.iter().enumerate() {
                            ui.selectable_value(&mut self.encoding, i, *name);
                        }
                    })
                    .response
                    .labelled_by(label)
                    .on_hover_text("平常用「自動」就好；匯入後如果是亂碼，再改成指定編碼重新匯入");
                if self.importing > 0 {
                    ui.spinner();
                    ui.label(format!("匯入中，剩 {} 本", self.importing));
                }
            });
            ui.separator();

            if self.books.is_empty() {
                ui.add_space(ui.available_height() * 0.35);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("書架還是空的").size(20.0));
                    ui.label("按「匯入小說」，或直接把 TXT、EPUB 檔拖進視窗");
                });
                return;
            }

            // 最近看的排前面
            let mut order: Vec<usize> = (0..self.books.len()).collect();
            order.sort_by_key(|i| std::cmp::Reverse(self.books[*i].last_read));
            let mut open = None;
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                for i in order {
                    let b = &self.books[i];
                    ui.push_id(&b.id, |ui| {
                        ui.group(|ui| {
                            ui.horizontal(|ui| {
                                if ui.button("閱讀").clicked() {
                                    open = Some(b.id.clone());
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.button("移除").clicked() {
                                        self.deleting = Some(b.id.clone());
                                    }
                                    ui.label(format!("{:.1}%", b.percent));
                                    ui.vertical(|ui| {
                                        ui.add(egui::Label::new(RichText::new(&b.title).size(18.0).strong()).truncate());
                                        let info = format!("{}　·　{}", b.chapter, b.encoding);
                                        ui.add(egui::Label::new(RichText::new(info).weak()).truncate());
                                    });
                                });
                            });
                        });
                    });
                }
            });
            if let Some(id) = open {
                self.open(&id);
                ctx.request_repaint();
            }
        });

        if let Some(id) = self.deleting.clone() {
            let title = self.books.iter().find(|b| b.id == id).map(|b| b.title.clone()).unwrap_or_default();
            let modal = egui::Modal::new(egui::Id::unique("delete")).show(&ctx, |ui| {
                ui.set_width(320.0);
                ui.label(RichText::new(format!("從書架移除《{title}》？")).size(18.0));
                ui.label("閱讀進度和書籤會一起刪除，你原本的小說檔案不受影響。");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("確定移除").clicked() {
                        self.books.retain(|b| b.id != id);
                        self.save();
                        self.store.remove(&id);
                        self.deleting = None;
                    }
                    if ui.button("取消").clicked() {
                        self.deleting = None;
                    }
                });
            });
            if modal.should_close() {
                self.deleting = None;
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }

    fn on_exit(&mut self) {
        self.save();
    }
}
