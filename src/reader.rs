//! 閱讀畫面：排版、捲動／翻頁、目錄、書籤、設定。
//!
//! 「讀到哪裡」只用一個數字 pos 表示（在全文中的位元組位置）。
//! 換字級、改視窗大小、切換模式時版面會重排，但 pos 不變，所以不會跑掉。

use crate::book::Chapter;
use crate::fonts::reader_family;
use crate::store::{Book, Bookmark, Mode, Settings};
use eframe::egui::{
    self, Align, Color32, Event, FontId, Galley, Key, Layout, Modifiers, Pos2, Rect, RichText, Sense, Ui,
    text::{LayoutJob, TextFormat}, vec2,
};
use std::sync::Arc;

#[derive(PartialEq)]
pub enum Action {
    None,
    Close,
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Toc,
    Bookmarks,
}

/// 影響排版的所有條件。任何一項改變就要重排。
#[derive(Clone, PartialEq)]
struct Key_ {
    chapter: usize,
    width: f32,
    size: f32,
    line: f32,
    para: f32,
    font: String,
    ppp: f32,
}

struct Paragraph {
    start: usize,
    end: usize,
    top: f32,
    bottom: f32,
    heading: bool,
}

/// 畫面上的一行
struct Line {
    byte: usize,
    top: f32,
    bottom: f32,
}

struct Typeset {
    key: Key_,
    paragraphs: Vec<Paragraph>,
    lines: Vec<Line>,
    height: f32,
    /// 翻頁模式：每頁第一行的行號，以及算出這些頁時的頁高
    pages: Vec<usize>,
    page_height: f32,
}

pub struct Reader {
    pub id: String,
    title: String,
    text: String,
    pub chapters: Vec<Chapter>,
    pub pos: usize,
    /// 目前畫面最後一行的結尾，用來算進度百分比
    seen: usize,
    bookmarks: Vec<Bookmark>,
    typeset: Option<Typeset>,
    /// 下一幀要把捲軸移到 pos
    jump: bool,
    side: Option<Side>,
    settings_open: bool,
    toc_jump: bool,
    last_flip: f64,
    /// 手指開始滑動的位置（翻頁模式左右滑動翻頁用）
    swipe_from: Option<Pos2>,
    changed: bool,
}

impl Reader {
    pub fn new(book: &Book, text: String, chapters: Vec<Chapter>) -> Self {
        let mut pos = book.pos.min(text.len().saturating_sub(1));
        while !text.is_char_boundary(pos) {
            pos -= 1;
        }
        Self {
            id: book.id.clone(),
            title: book.title.clone(),
            seen: pos,
            text, chapters, pos,
            bookmarks: book.bookmarks.clone(),
            typeset: None,
            jump: true,
            side: None,
            settings_open: false,
            toc_jump: false,
            last_flip: 0.0,
            swipe_from: None,
            changed: true,
        }
    }

    /// 把進度寫回書架資料，有變動才回傳 true。
    pub fn write_back(&mut self, book: &mut Book) -> bool {
        if !std::mem::take(&mut self.changed) {
            return false;
        }
        book.pos = self.pos;
        book.percent = self.percent();
        book.chapter = self.chapters[self.chapter()].title.clone();
        book.bookmarks = self.bookmarks.clone();
        true
    }

    pub fn percent(&self) -> f32 {
        // 還在第一個畫面時顯示 0%，看到最後一行時是 100%
        if self.pos == 0 && self.seen < self.text.len() {
            return 0.0;
        }
        (self.seen as f64 / self.text.len() as f64 * 100.0) as f32
    }

    pub fn chapter(&self) -> usize {
        self.chapters.partition_point(|c| c.start <= self.pos).saturating_sub(1)
    }

    fn go(&mut self, pos: usize) {
        self.pos = pos;
        self.jump = true;
        self.changed = true;
    }

    /// 往前／後換章。at_end：往回翻頁時要停在上一章的最後一頁。
    fn go_chapter(&mut self, delta: isize, at_end: bool) {
        let target = self.chapter() as isize + delta;
        if let Some(c) = usize::try_from(target).ok().and_then(|i| self.chapters.get(i)) {
            let pos = if at_end {
                self.text[..c.end].char_indices().next_back().map_or(c.start, |x| x.0)
            } else {
                c.start
            };
            self.go(pos);
        }
    }

    fn toggle_bookmark(&mut self) {
        let end = self.seen;
        if let Some(i) = self.bookmarks.iter().position(|b| b.pos >= self.pos && b.pos < end.max(self.pos + 1)) {
            self.bookmarks.remove(i);
        } else {
            let snippet = self.text[self.pos..].chars().take(28).map(|c| if c == '\n' { ' ' } else { c }).collect();
            let chapter = self.chapters[self.chapter()].title.clone();
            self.bookmarks.push(Bookmark { pos: self.pos, chapter, snippet });
            self.bookmarks.sort_by_key(|b| b.pos);
        }
        self.changed = true;
    }

    fn marked(&self) -> bool {
        self.bookmarks.iter().any(|b| b.pos >= self.pos && b.pos < self.seen.max(self.pos + 1))
    }

    // ------------------------------------------------------------ 畫面

    pub fn show(&mut self, ui: &mut Ui, s: &mut Settings, fonts: &[&str]) -> Action {
        let mut action = Action::None;
        self.shortcuts(ui, s);

        egui::Panel::top("bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("回書架").clicked() {
                    action = Action::Close;
                }
                for (side, name) in [(Side::Toc, "目錄"), (Side::Bookmarks, "書籤")] {
                    let on = self.side == Some(side);
                    if ui.selectable_label(on, name).clicked() {
                        self.side = (!on).then_some(side);
                        self.toc_jump = true;
                    }
                }
                let label = if self.marked() { "取消書籤" } else { "加入書籤" };
                if ui.button(label).on_hover_text("快速鍵 B").clicked() {
                    self.toggle_bookmark();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.toggle_value(&mut self.settings_open, "設定");
                    ui.add(egui::Label::new(RichText::new(&self.title).weak()).truncate());
                });
            });
        });

        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                let c = self.chapter();
                if ui.add_enabled(c > 0, egui::Button::new("上一章")).clicked() {
                    self.go_chapter(-1, false);
                }
                if ui.add_enabled(c + 1 < self.chapters.len(), egui::Button::new("下一章")).clicked() {
                    self.go_chapter(1, false);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(format!("{:.1}%", self.percent()));
                    if let (Mode::Page, Some(t)) = (s.mode, &self.typeset) {
                        ui.label(format!("第 {} / {} 頁", t.page_of(self.pos) + 1, t.pages.len().max(1)));
                    }
                    ui.add(egui::Label::new(RichText::new(&self.chapters[self.chapter()].title).weak()).truncate());
                });
            });
        });

        // 手機直拿時畫面太窄，目錄／書籤／設定改成蓋滿整個畫面，不跟內文擠在一起
        let narrow = ui.available_width() < 640.0;
        if narrow && self.settings_open {
            egui::CentralPanel::default().show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| settings_panel(ui, s, fonts));
            });
            return action;
        }
        if let Some(side) = self.side {
            if narrow {
                let before = self.pos;
                egui::CentralPanel::default().show(ui, |ui| match side {
                    Side::Toc => self.toc(ui),
                    Side::Bookmarks => self.bookmark_list(ui),
                });
                if self.pos != before {
                    self.side = None; // 選好章節就回到內文
                }
                return action;
            }
            egui::Panel::left("side").default_size(240.0).size_range(160.0..=420.0).show(ui, |ui| match side {
                Side::Toc => self.toc(ui),
                Side::Bookmarks => self.bookmark_list(ui),
            });
        }
        if self.settings_open {
            egui::Panel::right("settings").exact_size(270.0).show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| settings_panel(ui, s, fonts));
            });
        }

        egui::CentralPanel::default().show(ui, |ui| self.page_area(ui, s));
        action
    }

    fn shortcuts(&mut self, ui: &Ui, s: &mut Settings) {
        let ctx = ui.ctx();
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if pressed(Modifiers::COMMAND, Key::Plus) || pressed(Modifiers::COMMAND, Key::Equals) {
            s.size = (s.size + 1.0).min(60.0);
        }
        if pressed(Modifiers::COMMAND, Key::Minus) {
            s.size = (s.size - 1.0).max(12.0);
        }
        let full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        if pressed(Modifiers::NONE, Key::F11) || (full && pressed(Modifiers::NONE, Key::Escape)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!full));
        }
        // 正在操作滑桿或輸入框時，按鍵留給它們
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        if pressed(Modifiers::NONE, Key::B) {
            self.toggle_bookmark();
        }
        if pressed(Modifiers::NONE, Key::Escape) {
            self.side = None;
            self.settings_open = false;
        }
    }

    fn toc(&mut self, ui: &mut Ui) {
        let current = self.chapter();
        let height = ui.spacing().interact_size.y.max(24.0);
        let mut area = egui::ScrollArea::vertical().auto_shrink(false);
        if std::mem::take(&mut self.toc_jump) {
            // 打開目錄時直接捲到目前章節
            let row = height + ui.spacing().item_spacing.y;
            area = area.vertical_scroll_offset((current as f32 * row - ui.available_height() * 0.4).max(0.0));
        }
        let mut target = None;
        // show_rows 只畫看得到的那幾列，幾千章也不會慢
        area.show_rows(ui, height, self.chapters.len(), |ui, range| {
            for i in range {
                let label = egui::Button::selectable(i == current, &self.chapters[i].title)
                    .truncate().min_size(vec2(ui.available_width(), height));
                if ui.add(label).clicked() {
                    target = Some(self.chapters[i].start);
                }
            }
        });
        if let Some(p) = target {
            self.go(p);
        }
    }

    fn bookmark_list(&mut self, ui: &mut Ui) {
        if self.bookmarks.is_empty() {
            ui.add_space(8.0);
            ui.label("還沒有書籤。看到想記住的地方，按「加入書籤」或 B 鍵。");
            return;
        }
        let (mut target, mut remove) = (None, None);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for (i, b) in self.bookmarks.iter().enumerate() {
                ui.push_id(i, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("刪除").clicked() {
                            remove = Some(i);
                        }
                        if ui.add(egui::Button::new(&b.chapter).truncate()).clicked() {
                            target = Some(b.pos);
                        }
                    });
                    ui.label(RichText::new(&b.snippet).weak());
                    ui.separator();
                });
            }
        });
        if let Some(i) = remove {
            self.bookmarks.remove(i);
            self.changed = true;
        }
        if let Some(p) = target {
            self.go(p);
        }
    }

    fn page_area(&mut self, ui: &mut Ui, s: &Settings) {
        let area = ui.available_rect_before_wrap().shrink2(vec2(12.0, 6.0));
        // 欄寬取字級的整數倍，中文字才會每行剛好填滿
        let width = (area.width() - 16.0).min(s.width).max(s.size * 4.0);
        let width = (width / s.size).floor() * s.size + 1.0;
        let left = (area.center().x - width / 2.0).max(area.left());

        self.prepare(ui, s, width);
        match s.mode {
            Mode::Page => self.paged(ui, s, area, left),
            Mode::Scroll => self.scrolled(ui, s, area, left),
        }
    }

    /// 需要時重新排版目前章節。
    fn prepare(&mut self, ui: &Ui, s: &Settings, width: f32) {
        let key = Key_ {
            chapter: self.chapter(),
            width, size: s.size, line: s.line, para: s.para,
            font: s.font.clone(),
            ppp: ui.ctx().pixels_per_point(),
        };
        if self.typeset.as_ref().is_some_and(|t| t.key == key) {
            return;
        }
        let c = &self.chapters[key.chapter];
        let (mut y, mut at) = (0.0, c.start);
        let (mut paragraphs, mut lines) = (Vec::new(), Vec::new());
        for raw in self.text[c.start..c.end].split_inclusive('\n') {
            let para = raw.trim_end_matches('\n');
            let heading = c.heading && at == c.start;
            let galley = lay_out(ui, para, heading, s, width);
            let mut byte = at;
            let mut chars = para.chars();
            for row in &galley.rows {
                lines.push(Line { byte, top: y + row.pos.y, bottom: y + row.pos.y + row.size.y });
                byte += chars.by_ref().take(row.glyphs.len()).map(char::len_utf8).sum::<usize>();
            }
            let bottom = y + galley.size().y;
            paragraphs.push(Paragraph { start: at, end: at + para.len(), top: y, bottom, heading });
            y = bottom + s.size * if heading { 1.2 } else { s.para };
            at += raw.len();
        }
        self.typeset = Some(Typeset { key, paragraphs, lines, height: y, pages: Vec::new(), page_height: 0.0 });
        self.jump = true;
    }

    /// 畫出 [top, bottom) 之間的段落，origin 是章節頂端在螢幕上的位置。
    fn paint(&self, ui: &Ui, s: &Settings, clip: Rect, origin: Pos2, top: f32, bottom: f32) {
        let Some(t) = &self.typeset else { return };
        let painter = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
        let [r, g, b] = s.fg;
        let first = t.paragraphs.partition_point(|p| p.bottom <= top);
        for p in t.paragraphs[first..].iter().take_while(|p| p.top < bottom) {
            let galley = lay_out(ui, &self.text[p.start..p.end], p.heading, s, t.key.width);
            painter.galley(origin + vec2(0.0, p.top), galley, Color32::from_rgb(r, g, b));
        }
    }

    fn scrolled(&mut self, ui: &mut Ui, s: &Settings, area: Rect, left: f32) {
        let free = ui.ctx().memory(|m| m.focused().is_none());
        let key = |k| free && ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        let page = area.height() - s.size * s.line;
        let mut step = 0.0;
        if key(Key::ArrowDown) { step += s.size * s.line * 2.0 }
        if key(Key::ArrowUp) { step -= s.size * s.line * 2.0 }
        if key(Key::PageDown) || key(Key::Space) { step += page }
        if key(Key::PageUp) { step -= page }
        let (next, prev) = (key(Key::ArrowRight), key(Key::ArrowLeft));

        let chapter = self.chapter();
        let has_next = chapter + 1 < self.chapters.len();
        let Some(t) = &self.typeset else { return };
        // 尾端留白，讓最後一行也能捲到最上面，定位才會準
        let total = t.height + area.height() - s.size * s.line;
        let mut scroll = egui::ScrollArea::vertical().id_salt(("text", chapter)).auto_shrink(false);
        if self.jump {
            let line = &t.lines[t.line_of(self.pos)];
            scroll = scroll.vertical_scroll_offset(if line.byte == self.chapters[chapter].start { 0.0 } else { line.top });
        }
        let mut go_next = next;
        let out = scroll.show_viewport(ui, |ui, view| {
            ui.set_height(total);
            let origin = Pos2::new(left, ui.min_rect().top());
            self.paint(ui, s, ui.clip_rect(), origin, view.top(), view.bottom());
            if has_next {
                let rect = Rect::from_center_size(
                    Pos2::new(area.center().x, origin.y + t.height + 40.0), vec2(160.0, 36.0));
                go_next |= ui.put(rect, egui::Button::new("下一章")).clicked();
            }
            if step != 0.0 {
                ui.scroll_with_delta(vec2(0.0, -step));
            }
        });
        let offset = out.state.clamped_offset().y;
        let at_bottom = self.seen >= self.chapters[chapter].end;
        go_next |= at_bottom && step > 0.0 && step >= page && !self.jump;

        // 從捲軸位置反推讀到哪一行
        let top = t.lines.partition_point(|l| l.top + 1.0 < offset).min(t.lines.len() - 1);
        let last = t.lines.partition_point(|l| l.bottom <= offset + out.inner_rect.height());
        let seen = t.lines.get(last).map_or(self.chapters[chapter].end, |l| l.byte);
        let pos = t.lines[top].byte;
        if self.jump {
            // 這一幀只負責定位，不改 pos
            self.jump = false;
            ui.ctx().request_repaint();
            self.changed |= seen != self.seen;
        } else if pos != self.pos || seen != self.seen {
            self.pos = pos;
            self.changed = true;
        }
        self.seen = seen;
        if go_next && has_next {
            self.go_chapter(1, false);
        } else if prev {
            self.go_chapter(-1, false);
        }
    }

    fn paged(&mut self, ui: &mut Ui, s: &Settings, area: Rect, left: f32) {
        let chapter = self.chapter();
        let Some(t) = &mut self.typeset else { return };
        t.paginate(area.height());
        let page = t.page_of(self.pos);
        let first = t.pages[page];
        let end = t.pages.get(page + 1).copied().unwrap_or(t.lines.len());
        let (top, bottom) = (t.lines[first].top, t.lines[end - 1].bottom);
        let seen = t.lines.get(end).map_or(self.chapters[chapter].end, |l| l.byte);
        let next_pos = t.pages.get(page + 1).map(|l| t.lines[*l].byte);
        let prev_pos = page.checked_sub(1).map(|p| t.lines[t.pages[p]].byte);
        self.changed |= seen != self.seen;
        self.seen = seen;
        self.jump = true; // 之後若切到捲動模式，要先定位到目前位置

        let response = ui.allocate_rect(area, Sense::click_and_drag());
        // 只露出這一頁的那幾行，其餘裁掉
        let clip = Rect::from_min_max(area.min, Pos2::new(area.right(), area.top() + bottom - top));
        self.paint(ui, s, clip, Pos2::new(left, area.top() - top), top, bottom);

        let mut turn = 0;
        if ui.ctx().memory(|m| m.focused().is_none()) {
            ui.input_mut(|i| {
                for k in [Key::ArrowRight, Key::ArrowDown, Key::PageDown, Key::Space] {
                    if i.consume_key(Modifiers::NONE, k) { turn = 1 }
                }
                for k in [Key::ArrowLeft, Key::ArrowUp, Key::PageUp] {
                    if i.consume_key(Modifiers::NONE, k) { turn = -1 }
                }
            });
        }
        if response.hovered() {
            let (wheel, time) = ui.input(|i| {
                let y: f32 = i.events.iter().map(|e| match e {
                    Event::MouseWheel { delta, modifiers, .. } if modifiers.is_none() => delta.y,
                    _ => 0.0,
                }).sum();
                (y, i.time)
            });
            // 觸控板會連發很多小事件，限制翻頁頻率
            if wheel != 0.0 && time - self.last_flip > 0.15 {
                self.last_flip = time;
                turn = if wheel < 0.0 { 1 } else { -1 };
            }
        }
        if response.clicked() && let Some(p) = response.interact_pointer_pos() {
            turn = if p.x < area.left() + area.width() / 3.0 { -1 } else { 1 };
        }
        // 左右滑動：往左滑下一頁、往右滑上一頁（手機上的習慣）
        if response.drag_started() {
            self.swipe_from = response.interact_pointer_pos();
        }
        if response.drag_stopped() && let Some(from) = self.swipe_from.take() {
            let to = ui.input(|i| i.pointer.latest_pos()).unwrap_or(from);
            let (dx, dy) = (to.x - from.x, to.y - from.y);
            if dx.abs() > 40.0 && dx.abs() > dy.abs() {
                turn = if dx < 0.0 { 1 } else { -1 };
            }
        }
        match (turn, next_pos, prev_pos) {
            (1, Some(p), _) | (-1, _, Some(p)) => self.go(p),
            (1, None, _) => self.go_chapter(1, false),
            (-1, _, None) => self.go_chapter(-1, true),
            _ => return,
        }
        ui.ctx().request_repaint();
    }
}

impl Typeset {
    fn line_of(&self, pos: usize) -> usize {
        self.lines.partition_point(|l| l.byte <= pos).saturating_sub(1)
    }

    fn page_of(&self, pos: usize) -> usize {
        let line = self.line_of(pos);
        self.pages.partition_point(|p| *p <= line).saturating_sub(1)
    }

    /// 把所有行依頁高分組。
    fn paginate(&mut self, height: f32) {
        if self.page_height == height && !self.pages.is_empty() {
            return;
        }
        self.page_height = height;
        self.pages = vec![0];
        let mut top = self.lines[0].top;
        for (i, l) in self.lines.iter().enumerate().skip(1) {
            if l.bottom - top > height {
                self.pages.push(i);
                top = l.top;
            }
        }
    }
}

/// 排一個段落。egui 會快取結果，重複呼叫很便宜。
fn lay_out(ui: &Ui, text: &str, heading: bool, s: &Settings, width: f32) -> Arc<Galley> {
    let size = if heading { (s.size * 1.35).round() } else { s.size };
    let format = TextFormat {
        font_id: FontId::new(size, reader_family()),
        line_height: Some((size * s.line).round()),
        color: Color32::PLACEHOLDER, // 真正的顏色在畫的時候才決定，換配色不必重排
        ..Default::default()
    };
    // 內文段首空兩格
    let indent = if heading { 0.0 } else { size * 2.0 };
    let mut text = text.to_owned();
    loop {
        let mut job = LayoutJob::default();
        job.wrap.max_width = width;
        job.append(&text, indent, format.clone());
        let galley = ui.painter().layout_job(job);
        // 前引號、前括號不該留在行尾：在它前面補一個換行再排一次。
        // 補的換行不算進每行字數，所以不影響位置換算。
        let mut chars = 0;
        let mut fix = None;
        for row in &galley.rows {
            chars += row.glyphs.len();
            let opener = row.glyphs.last().is_some_and(|g| "「『（《〈【〔“‘(".contains(g.chr));
            if opener && row.glyphs.len() > 1 && !row.ends_with_newline && chars < text.chars().count() {
                fix = text.char_indices().nth(chars - 1).map(|x| x.0);
                break;
            }
            chars += usize::from(row.ends_with_newline);
        }
        match fix {
            Some(at) => text.insert(at, '\n'),
            None => return galley,
        }
    }
}

fn settings_panel(ui: &mut Ui, s: &mut Settings, fonts: &[&str]) {
    ui.add_space(6.0);
    ui.label(RichText::new("閱讀方式").strong());
    ui.horizontal(|ui| {
        ui.selectable_value(&mut s.mode, Mode::Page, "翻頁");
        ui.selectable_value(&mut s.mode, Mode::Scroll, "捲動");
    });
    ui.add_space(10.0);
    let label = ui.label(RichText::new("字型").strong()).id;
    egui::ComboBox::from_id_salt("font").width(220.0).selected_text(&s.font).show_ui(ui, |ui| {
        for f in fonts {
            ui.selectable_value(&mut s.font, f.to_string(), *f);
        }
    }).response.labelled_by(label);
    if !cfg!(target_arch = "wasm32") {
        ui.label(RichText::new("想用別的字型，把字型檔放進程式旁的 fonts 資料夾再重開").weak().size(12.0));
    }
    ui.add_space(10.0);
    for (name, value, range, step) in [
        ("字級", &mut s.size, 12.0..=60.0, 1.0),
        ("行距", &mut s.line, 1.2..=3.0, 0.1),
        ("段落間距", &mut s.para, 0.0..=3.0, 0.1),
        ("版面寬度", &mut s.width, 300.0..=1600.0, 20.0),
    ] {
        let label = ui.label(RichText::new(name).strong()).id;
        ui.add(egui::Slider::new(value, range).step_by(step)).labelled_by(label);
    }
    ui.add_space(10.0);
    ui.label(RichText::new("背景").strong());
    ui.horizontal_wrapped(|ui| {
        for (name, bg, fg) in [
            ("米黃", [246, 239, 222], [62, 50, 38]),
            ("純白", [255, 255, 255], [34, 34, 34]),
            ("淺綠", [216, 232, 212], [38, 54, 40]),
            ("淺灰", [226, 227, 229], [44, 46, 50]),
            ("夜間", [27, 28, 31], [178, 178, 174]),
        ] {
            let rgb = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
            let on = s.bg == bg && s.fg == fg;
            let button = egui::Button::new(RichText::new(name).color(rgb(fg))).fill(rgb(bg))
                .stroke(egui::Stroke::new(if on { 2.0 } else { 1.0 }, if on { Color32::from_rgb(60, 130, 220) } else { Color32::GRAY }));
            if ui.add(button).clicked() {
                (s.bg, s.fg) = (bg, fg);
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label("自訂背景");
        ui.color_edit_button_srgb(&mut s.bg);
        ui.label("文字");
        ui.color_edit_button_srgb(&mut s.fg);
    });
    ui.add_space(10.0);
    if ui.button("恢復預設").clicked() {
        *s = Settings::default();
    }
    ui.add_space(10.0);
    if cfg!(target_arch = "wasm32") {
        ui.label(RichText::new("翻頁：點畫面左邊三分之一往前，其他地方往後；也可以左右滑動").weak().size(12.0));
    } else {
        ui.label(RichText::new("快速鍵：方向鍵／空白鍵翻頁，B 書籤，Ctrl +／- 字級，F11 全螢幕").weak().size(12.0));
    }
}
