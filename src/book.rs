//! 把 TXT / EPUB 檔案變成「乾淨的文字 + 章節清單」。
//! 這個檔案完全不碰畫面，可以想成一個只有純函式的 Python 模組。

use encoding_rs::{BIG5, Encoding, GB18030, GBK, UTF_8, UTF_16BE, UTF_16LE};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;

/// 單一章節最大長度（位元組）。超過就切成幾段，避免一次排版太多字而卡頓。
const MAX_CHAPTER: usize = 60_000;
/// EPUB 內單一檔案解壓後的上限，避免壞檔吃光記憶體。
const MAX_ENTRY: u64 = 64 * 1024 * 1024;

/// 一個章節。start / end 是在全文中的位元組位置（類似 Python 的 text[start:end]）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub title: String,
    pub start: usize,
    pub end: usize,
    /// 這一章的第一行是不是標題（是的話用大字顯示）
    pub heading: bool,
}

/// 匯入後的書。text 每一行就是一個段落，沒有空行也沒有縮排。
#[derive(Clone, Debug)]
pub struct Parsed {
    pub title: Option<String>,
    pub text: String,
    pub chapters: Vec<Chapter>,
    pub encoding: String,
}

// ---------------------------------------------------------------- 編碼

/// 判斷編碼並轉成 Rust 的 String（一律是 UTF-8）。回傳 (文字, 編碼名稱)。
pub fn decode(bytes: &[u8], forced: Option<&'static Encoding>) -> (String, &'static str) {
    if let Some((enc, bom)) = Encoding::for_bom(bytes) {
        return (enc.decode_without_bom_handling(&bytes[bom..]).0.into_owned(), enc.name());
    }
    // 指定的編碼如果明顯解不開（一堆亂碼），就不採用，改回自動判斷
    let fits = |e: &'static Encoding| {
        let text = e.decode_without_bom_handling(bytes).0;
        bad_chars(&text) * 100 <= text.chars().count()
    };
    let is_utf8 = !bytes.is_ascii() && std::str::from_utf8(bytes).is_ok();
    let enc = match forced {
        Some(e) if !is_utf8 && fits(e) => e,
        _ => detect(bytes),
    };
    (enc.decode_without_bom_handling(bytes).0.into_owned(), enc.name())
}

fn detect(bytes: &[u8]) -> &'static Encoding {
    if std::str::from_utf8(bytes).is_ok() && !bytes.contains(&0) {
        return UTF_8;
    }
    // 沒有 BOM 的 UTF-16：換行和英數字會帶有大量的 0
    let sample = &bytes[..bytes.len().min(64 * 1024)];
    let zeros = |odd: usize| sample.iter().skip(odd).step_by(2).filter(|b| **b == 0).count();
    let (even, odd) = (zeros(0), zeros(1));
    if even.max(odd) * 100 > sample.len() {
        return if odd > even { UTF_16LE } else { UTF_16BE };
    }
    // 大致是 UTF-8、只壞了幾個位元組（例如下載不完整）
    let lossy = String::from_utf8_lossy(bytes);
    let total = lossy.chars().count().max(1);
    let wide = lossy.chars().filter(|c| *c as u32 >= 0x2E80 && *c != '\u{FFFD}').count();
    if bad_chars(&lossy) * 200 < total && wide * 10 > total {
        return UTF_8;
    }
    // 剩下的就是 Big5 或 GBK：讓 chardetng 依照用字習慣評分
    let mut det = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    det.feed(bytes, true);
    let guess = det.guess(None, chardetng::Utf8Detection::Deny);
    if guess == BIG5 {
        return BIG5;
    }
    if guess == GBK || guess == GB18030 {
        return GB18030;
    }
    // 猜成日文、韓文等其他編碼時，兩種都試解一次，選亂碼少、常用字多的
    let score = |e: &'static Encoding| {
        let text = e.decode_without_bom_handling(bytes).0;
        let common = text.chars().filter(|c| "的一是不了在人有我他她你這这說说個个上來来".contains(*c)).count();
        common as i64 - 20 * bad_chars(&text) as i64
    };
    if score(BIG5) > score(GB18030) { BIG5 } else { GB18030 }
}

fn bad_chars(s: &str) -> usize {
    s.chars().filter(|c| *c == '\u{FFFD}').count()
}

// ---------------------------------------------------------------- 章節標題判斷

fn is_number(c: char) -> bool {
    c.is_ascii_digit()
        || ('０'..='９').contains(&c)
        || "零〇一二三四五六七八九十百千萬万兩两壹貳參肆伍陸柒捌玖拾廿卅".contains(c)
}

fn is_separator(c: char) -> bool {
    c.is_whitespace() || "：:、.．·-—–_(（《【「『[〈".contains(c)
}

/// 這一行像不像章節標題？例如「第十二章 風起」「楔子」「Chapter 3」。
pub fn is_heading(line: &str) -> bool {
    let line = line.trim();
    let count = line.chars().count();
    if count == 0 || count > 45 {
        return false;
    }
    // 結尾是句子標點的，多半是內文（例如「第一章他看完了。」）
    if line.ends_with(['。', '，', '；', ',', ';', '」', '”', '：']) {
        return false;
    }
    let line = line.trim_start_matches(['【', '[', '《', '〈', '（', '(']);
    let line = ["正文", "VIP章節", "VIP章节"]
        .iter()
        .find_map(|p| line.strip_prefix(p))
        .unwrap_or(line)
        .trim_start();

    const SPECIAL: &[&str] = &[
        "序章", "序幕", "序言", "自序", "序", "楔子", "引子", "前言", "尾聲", "尾声", "後記", "后记",
        "終章", "终章", "番外篇", "番外", "外傳", "外传", "完本感言",
    ];
    for s in SPECIAL {
        if let Some(rest) = line.strip_prefix(s) {
            let next = rest.chars().next();
            if next.is_none_or(|c| is_separator(c) || is_number(c) || "】]》〉）)".contains(c)) {
                return true;
            }
        }
    }

    let lower = line.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("chapter") {
        let rest = rest.trim_start();
        return rest.starts_with(|c: char| c.is_ascii_digit() || "ivxlc".contains(c));
    }

    let Some(rest) = line.strip_prefix('第') else { return false };
    let rest = rest.trim_start();
    let digits: usize = rest.chars().take_while(|c| is_number(*c)).map(char::len_utf8).sum();
    if digits == 0 {
        return false;
    }
    let mut tail = rest[digits..].trim_start().chars();
    let Some(unit) = tail.next() else { return false };
    if !"章節节回卷集部話话篇幕折".contains(unit) {
        return false;
    }
    let after = tail.as_str();
    match after.chars().next() {
        None => true,
        Some(c) if is_separator(c) || "】]》〉）)".contains(c) => true,
        // 標題緊貼著寫（「第一章風起」）：只接受常見單位，且不能像句子
        Some(c) => {
            let phrase = (unit == '回' && "合來来家去".contains(c)) || "的是就".contains(c);
            "章回卷話话".contains(unit)
                && !phrase
                && count <= 25
                && !after.contains(['，', '。', '；', '、', ','])
        }
    }
}

// ---------------------------------------------------------------- 組合全文

/// 一邊收段落、一邊記錄章節的小幫手（類似 Python 的 class）。
#[derive(Default)]
struct Builder {
    text: String,
    chapters: Vec<Chapter>,
}

impl Builder {
    fn open(&mut self, title: &str, heading: bool) {
        let at = self.text.len();
        if let Some(last) = self.chapters.last_mut() {
            last.end = at;
        }
        self.chapters.push(Chapter { title: title.trim().to_owned(), start: at, end: at, heading });
    }

    fn paragraph(&mut self, line: &str) {
        self.text.push_str(line);
        self.text.push('\n');
    }

    fn finish(mut self, title: Option<String>, encoding: &str) -> Parsed {
        if let Some(last) = self.chapters.last_mut() {
            last.end = self.text.len();
        }
        // 檔案開頭若附了目錄，會出現一堆「只有標題沒有內文」的假章節：
        // 後面還有同名章節時，就把前面空的那個併掉。
        let mut last_seen: HashMap<&str, usize> = HashMap::new();
        for (i, c) in self.chapters.iter().enumerate() {
            last_seen.insert(&c.title, i);
        }
        let empty = |c: &Chapter| c.heading && self.text[c.start..c.end].trim_end().lines().count() <= 1;
        let keep: Vec<bool> = self.chapters.iter().enumerate()
            .map(|(i, c)| !(empty(c) && last_seen[c.title.as_str()] > i))
            .collect();
        let mut merged: Vec<Chapter> = Vec::new();
        for (c, keep) in self.chapters.iter().zip(keep) {
            match merged.last_mut() {
                _ if keep => merged.push(c.clone()),
                Some(prev) => prev.end = c.end,
                None => merged.push(Chapter { title: "開頭".into(), heading: false, ..c.clone() }),
            }
        }
        let chapters = merged.into_iter()
            .filter(|c| c.end > c.start)
            .flat_map(|c| split_long(&self.text, c))
            .collect();
        Parsed { title, text: self.text, chapters, encoding: encoding.to_owned() }
    }
}

/// 太長的章節在段落邊界切開，標題加上 (1)、(2)…
fn split_long(text: &str, c: Chapter) -> Vec<Chapter> {
    if c.end - c.start <= MAX_CHAPTER {
        return vec![c];
    }
    let mut cuts = vec![c.start];
    let mut at = c.start;
    for line in text[c.start..c.end].split_inclusive('\n') {
        if at > cuts[cuts.len() - 1] && at + line.len() - cuts[cuts.len() - 1] > MAX_CHAPTER {
            cuts.push(at);
        }
        at += line.len();
    }
    cuts.push(c.end);
    if cuts.len() == 2 {
        return vec![c];
    }
    cuts.windows(2).enumerate()
        .map(|(i, w)| Chapter {
            title: format!("{} ({})", c.title, i + 1),
            start: w[0],
            end: w[1],
            heading: c.heading && i == 0,
        })
        .collect()
}

/// 把一行拆成顯示用的段落。極長的單行（整本書沒換行）在標點後面切開。
fn clean_lines(raw: &str) -> impl Iterator<Item = &str> {
    raw.split(['\n', '\r', '\u{2028}', '\u{2029}', '\u{0C}'])
        .flat_map(|l| break_huge(l.trim_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}' || c == '\0')))
        .filter(|l| !l.is_empty())
}

fn break_huge(mut line: &str) -> Vec<&str> {
    const LIMIT: usize = 12_000;
    let mut out = Vec::new();
    while line.len() > LIMIT {
        let mut cut = None;
        let mut hard = 0;
        for (i, c) in line.char_indices() {
            hard = i;
            if i > LIMIT {
                break;
            }
            if i > LIMIT / 4 && "。！？」”".contains(c) {
                cut = Some(i + c.len_utf8());
            }
        }
        let (a, b) = line.split_at(cut.unwrap_or(hard.max(1)));
        out.push(a);
        line = b;
    }
    out.push(line);
    out
}

// ---------------------------------------------------------------- TXT

pub fn parse_txt(bytes: &[u8], forced: Option<&'static Encoding>) -> Result<Parsed, String> {
    let (raw, enc) = decode(bytes, forced);
    let mut b = Builder::default();
    for line in clean_lines(&raw) {
        if is_heading(line) {
            b.open(line, true);
        } else if b.chapters.is_empty() {
            b.open("開頭", false);
        }
        b.paragraph(line);
    }
    // 整本都沒有章節標題時，「開頭」這個名字不合適
    if b.chapters.len() == 1 && !b.chapters[0].heading {
        b.chapters[0].title = "全文".into();
    }
    if b.text.is_empty() {
        return Err("檔案裡沒有文字".into());
    }
    let name = if enc == "gb18030" { "GBK" } else { enc };
    Ok(b.finish(None, name))
}

// ---------------------------------------------------------------- EPUB

/// EPUB 其實是一個 zip，裡面放 XHTML 網頁；spine 記錄閱讀順序。
pub fn parse_epub(bytes: &[u8]) -> Result<Parsed, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|_| "不是有效的 EPUB 檔".to_owned())?;

    if let Ok(enc) = read_entry(&mut zip, "META-INF/encryption.xml") {
        // 字型混淆不影響閱讀；其他加密代表有版權保護
        let drm = tokens(&enc).iter().any(|t| matches!(t, Token::Open(n, a) if n == "encryptionmethod"
            && !attr(a, "algorithm").is_some_and(|v| v.contains("embedding") || v.contains("enc#RC"))));
        if drm {
            return Err("這本 EPUB 有 DRM 版權保護，無法開啟".into());
        }
    }

    let container = read_entry(&mut zip, "META-INF/container.xml")?;
    let opf_path = tokens(&container).iter()
        .find_map(|t| match t {
            Token::Open(n, a) if n == "rootfile" => attr(a, "full-path").map(str::to_owned),
            _ => None,
        })
        .ok_or("EPUB 缺少內容清單")?;
    let opf = read_entry(&mut zip, &opf_path)?;
    let base = opf_path.rsplit_once('/').map_or("", |x| x.0).to_owned();

    let mut manifest: HashMap<String, String> = HashMap::new();
    let (mut spine, mut toc_files) = (Vec::new(), Vec::new());
    let mut title = None;
    let opf_tokens = tokens(&opf);
    for (i, t) in opf_tokens.iter().enumerate() {
        let Token::Open(name, a) = t else { continue };
        match name.as_str() {
            "title" if title.is_none() => {
                if let Some(Token::Text(s)) = opf_tokens.get(i + 1) {
                    title = Some(unescape(s).trim().to_owned()).filter(|s| !s.is_empty());
                }
            }
            "item" => {
                if let (Some(id), Some(href)) = (attr(a, "id"), attr(a, "href")) {
                    let path = resolve(&base, href);
                    let nav = attr(a, "properties").is_some_and(|p| p.split(' ').any(|x| x == "nav"));
                    if nav || attr(a, "media-type") == Some("application/x-dtbncx+xml") {
                        toc_files.push(path.clone());
                    }
                    manifest.insert(id.to_owned(), path);
                }
            }
            "itemref" => spine.extend(attr(a, "idref").map(str::to_owned)),
            _ => {}
        }
    }

    let mut names: HashMap<String, String> = HashMap::new();
    for f in &toc_files {
        if let Ok(src) = read_entry(&mut zip, f) {
            read_toc(&src, f.rsplit_once('/').map_or("", |x| x.0), &mut names);
        }
    }

    let mut b = Builder::default();
    for path in spine.iter().filter_map(|id| manifest.get(id)) {
        if toc_files.contains(path) {
            continue; // 目錄頁本身不是內文
        }
        let Ok(src) = read_entry(&mut zip, path) else { continue };
        let (body, first_heading) = html_text(&src);
        let lines: Vec<&str> = clean_lines(&body).collect();
        if lines.is_empty() {
            continue; // 封面圖之類
        }
        if lines.iter().filter(|l| is_heading(l)).count() >= 2 {
            // 一個檔案塞了很多章
            for line in lines {
                if is_heading(line) {
                    b.open(line, true);
                } else if b.chapters.is_empty() {
                    b.open("開頭", false);
                }
                b.paragraph(line);
            }
            continue;
        }
        let name = names.get(path).cloned().or(first_heading)
            .or_else(|| is_heading(lines[0]).then(|| lines[0].to_owned()));
        match name {
            Some(name) => {
                b.open(&name, true);
                let squash = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
                if squash(lines[0]) != squash(&name) {
                    b.paragraph(name.trim());
                }
            }
            None if b.chapters.is_empty() => b.open("開頭", false),
            None => {} // 沒有標題：視為上一章的延續
        }
        for line in lines {
            b.paragraph(line);
        }
    }
    if b.text.is_empty() {
        return Err("這本 EPUB 裡沒有文字（可能是純圖片書）".into());
    }
    Ok(b.finish(title, "EPUB"))
}

fn read_entry<R: Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>, name: &str) -> Result<String, String> {
    let file = zip.by_name(name).map_err(|_| format!("EPUB 內找不到 {name}"))?;
    let mut buf = Vec::new();
    file.take(MAX_ENTRY).read_to_end(&mut buf).map_err(|e| format!("EPUB 讀取失敗：{e}"))?;
    Ok(decode(&buf, None).0)
}

/// 把相對連結換成 zip 內的完整路徑，並去掉 #錨點 與 %20 之類的編碼。
fn resolve(base: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or("");
    let mut bytes = Vec::new();
    let raw = href.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        let hex = raw.get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (raw[i], hex) {
            (b'%', Some(v)) => { bytes.push(v); i += 3; }
            (c, _) => { bytes.push(c); i += 1; }
        }
    }
    let href = String::from_utf8_lossy(&bytes).into_owned();
    let mut parts: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
    for p in href.split('/') {
        match p {
            "" | "." => {}
            ".." => { parts.pop(); }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

/// 讀目錄檔（EPUB2 的 ncx 或 EPUB3 的 nav），得到「檔案 → 章名」。
fn read_toc(src: &str, base: &str, names: &mut HashMap<String, String>) {
    let (mut label, mut link, mut in_label) = (String::new(), None::<String>, false);
    for t in tokens(src) {
        match t {
            Token::Open(n, a) => match n.as_str() {
                "navlabel" => { label.clear(); in_label = true; }
                "content" => if let Some(h) = attr(&a, "src") {
                    if !label.trim().is_empty() {
                        names.entry(resolve(base, h)).or_insert_with(|| label.trim().to_owned());
                    }
                },
                "a" => { label.clear(); link = attr(&a, "href").map(str::to_owned); }
                _ => {}
            },
            Token::Text(s) if in_label || link.is_some() => label.push_str(&unescape(s)),
            Token::Close(n) if n == "navlabel" => in_label = false,
            Token::Close(n) if n == "a" => if let Some(h) = link.take() {
                if !label.trim().is_empty() {
                    names.entry(resolve(base, &h)).or_insert_with(|| label.trim().to_owned());
                }
            },
            _ => {}
        }
    }
}

/// 取出網頁裡的純文字，回傳 (文字, 第一個 h1~h3 標題)。
fn html_text(src: &str) -> (String, Option<String>) {
    let (mut out, mut heading, mut first) = (String::new(), None::<String>, None::<String>);
    let mut skip: Option<String> = None;
    const BLOCK: &[&str] = &[
        "p", "div", "br", "h1", "h2", "h3", "h4", "h5", "h6", "li", "ul", "ol", "tr", "table", "section",
        "article", "blockquote", "hr", "body", "pre", "dt", "dd", "aside", "header", "footer", "figure",
    ];
    for t in tokens(src) {
        if let Some(tag) = &skip {
            if matches!(&t, Token::Close(n) if n == tag) {
                skip = None;
            }
            continue;
        }
        match t {
            Token::Open(n, _) => {
                if ["head", "script", "style", "rt", "rp", "svg"].contains(&n.as_str()) {
                    skip = Some(n);
                    continue;
                }
                if BLOCK.contains(&n.as_str()) {
                    out.push('\n');
                }
                if first.is_none() && ["h1", "h2", "h3"].contains(&n.as_str()) {
                    heading = Some(String::new());
                }
            }
            Token::Empty(n) => if BLOCK.contains(&n.as_str()) { out.push('\n') },
            Token::Close(n) => {
                if BLOCK.contains(&n.as_str()) {
                    out.push('\n');
                }
                if ["h1", "h2", "h3"].contains(&n.as_str()) {
                    if let Some(h) = heading.take().filter(|h| !h.trim().is_empty()) {
                        first.get_or_insert(h.trim().to_owned());
                    }
                }
            }
            Token::Text(s) => {
                // HTML 原始碼裡的換行只是排版用，等同空白；中文字之間則直接拿掉
                let s = unescape(s);
                let mut prev = out.chars().next_back();
                let mut chars = s.chars().peekable();
                while let Some(c) = chars.next() {
                    if c == '\n' || c == '\r' || c == '\t' {
                        while chars.peek().is_some_and(|c| c.is_ascii_whitespace()) {
                            chars.next();
                        }
                        let ascii = |c: Option<char>| c.is_some_and(|c| c.is_ascii_graphic());
                        if ascii(prev) && ascii(chars.peek().copied()) {
                            out.push(' ');
                            if let Some(h) = &mut heading { h.push(' ') }
                        }
                        prev = Some(' ');
                        continue;
                    }
                    out.push(c);
                    if let Some(h) = &mut heading { h.push(c) }
                    prev = Some(c);
                }
            }
        }
    }
    (out, first)
}

enum Token<'a> {
    Open(String, Vec<(String, String)>),
    /// 自我結束的標籤，例如 <br/>。有屬性的仍以 Open 回報。
    Empty(String),
    Close(String),
    Text(&'a str),
}

fn attr<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// 很寬容的 XML/HTML 切詞器：很多 EPUB 的網頁並不合規，嚴格解析反而讀不到。
fn tokens(src: &str) -> Vec<Token<'_>> {
    let mut out = Vec::new();
    let mut rest = src;
    while let Some(lt) = rest.find('<') {
        if lt > 0 {
            out.push(Token::Text(&rest[..lt]));
        }
        rest = &rest[lt..];
        if let Some(r) = rest.strip_prefix("<!--") {
            rest = r.find("-->").map_or("", |e| &r[e + 3..]);
            continue;
        }
        if let Some(r) = rest.strip_prefix("<![CDATA[") {
            let end = r.find("]]>").unwrap_or(r.len());
            out.push(Token::Text(&r[..end]));
            rest = r.get(end + 3..).unwrap_or("");
            continue;
        }
        // 找標籤結尾，注意引號裡的 > 不算
        let mut quote = None;
        let end = rest.char_indices().skip(1).find_map(|(i, c)| {
            match (quote, c) {
                (None, '>') => return Some(i),
                (None, '"' | '\'') => quote = Some(c),
                (Some(q), c) if q == c => quote = None,
                _ => {}
            }
            None
        });
        let Some(end) = end else { return out };
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        if tag.starts_with(['!', '?']) {
            continue;
        }
        let local = |n: &str| n.rsplit(':').next().unwrap_or(n).to_ascii_lowercase();
        if let Some(n) = tag.strip_prefix('/') {
            out.push(Token::Close(local(n.trim())));
            continue;
        }
        let closed = tag.ends_with('/');
        let tag = tag.trim_end_matches('/');
        let (name, mut a) = tag.split_once(|c: char| c.is_whitespace()).unwrap_or((tag, ""));
        let mut attrs = Vec::new();
        while let Some((k, v)) = a.split_once('=') {
            let v = v.trim_start();
            let (value, next) = match v.chars().next() {
                Some(q @ ('"' | '\'')) => {
                    let v = &v[1..];
                    v.split_once(q).unwrap_or((v, ""))
                }
                _ => v.split_once(char::is_whitespace).unwrap_or((v, "")),
            };
            let key = k.split_whitespace().last().unwrap_or("");
            attrs.push((local(key), unescape(value)));
            a = next;
        }
        let name = local(name);
        if closed && attrs.is_empty() {
            out.push(Token::Empty(name));
        } else if closed {
            out.push(Token::Open(name.clone(), attrs));
            out.push(Token::Close(name));
        } else {
            out.push(Token::Open(name, attrs));
        }
    }
    if !rest.is_empty() {
        out.push(Token::Text(rest));
    }
    out
}

/// 還原 &amp; &#20013; 這類跳脫字元。
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.char_indices().take(12).find(|(_, c)| *c == ';').map(|x| x.0);
        let decoded = end.and_then(|e| {
            let name = &rest[1..e];
            let c = match name {
                "amp" => '&', "lt" => '<', "gt" => '>', "quot" => '"', "apos" => '\'',
                "nbsp" => ' ', "hellip" => '…', "mdash" => '—', "ndash" => '–', "middot" => '·',
                "ldquo" => '“', "rdquo" => '”', "lsquo" => '‘', "rsquo" => '’',
                _ => {
                    let n = name.strip_prefix('#')?;
                    let code = match n.strip_prefix(['x', 'X']) {
                        Some(h) => u32::from_str_radix(h, 16).ok()?,
                        None => n.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((c, e))
        });
        match decoded {
            Some((c, e)) => { out.push(c); rest = &rest[e + 1..]; }
            None => { out.push('&'); rest = &rest[1..]; }
        }
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------- 測試

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;

    pub const TRAD: &str = "某某小說\r\n作者：測試\r\n\r\n第一章 風起\r\n　　清晨的山谷籠罩著薄霧，少年背著竹簍走過石橋。\r\n　　「你要去哪裡？」老人問。\r\n\r\n第二章 雨落\r\n　　第二回見到她，是在下雨的車站。\r\n　　他說，這個時候還沒有人來過這裡。\r\n";
    pub const SIMP: &str = "第一章 风起\n　　清晨的山谷笼罩着薄雾，少年背着竹篓走过石桥。\n　　“你要去哪里？”老人问。\n第二章 雨落\n　　他说，这个时候还没有人来过这里。\n";

    #[test]
    fn detects_encodings() {
        for (text, enc, name) in [(TRAD, BIG5, "Big5"), (SIMP, GBK, "GBK"), (TRAD, UTF_8, "UTF-8")] {
            let bytes = enc.encode(text).0;
            let p = parse_txt(&bytes, None).unwrap();
            assert_eq!(p.encoding, name);
            assert!(p.text.contains("山谷"), "{}", p.text);
        }
        let utf16: Vec<u8> = TRAD.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(parse_txt(&utf16, None).unwrap().text.contains("山谷"));
        let with_bom = [&[0xFF, 0xFE][..], &utf16].concat();
        assert_eq!(parse_txt(&with_bom, None).unwrap().encoding, "UTF-16LE");
        // UTF-8 檔尾被截斷
        let cut = TRAD.repeat(20);
        assert_eq!(parse_txt(&cut.as_bytes()[..cut.len() - 4], None).unwrap().encoding, "UTF-8");
        // 手動指定編碼
        assert_eq!(parse_txt(&BIG5.encode(TRAD).0, Some(BIG5)).unwrap().encoding, "Big5");
        // 指定錯了要能自己救回來，不可以匯入成亂碼
        for (text, real, wrong, name) in [(TRAD, UTF_8, BIG5, "UTF-8"), (TRAD, UTF_8, GB18030, "UTF-8"), (TRAD, BIG5, UTF_8, "Big5")] {
            let p = parse_txt(&real.encode(text).0, Some(wrong)).unwrap();
            assert_eq!(p.encoding, name);
            assert!(p.text.contains("山谷"));
        }
    }

    #[test]
    fn splits_chapters() {
        let p = parse_txt(TRAD.as_bytes(), None).unwrap();
        let t: Vec<_> = p.chapters.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(t, ["開頭", "第一章 風起", "第二章 雨落"]);
        assert!(p.text[p.chapters[1].start..].starts_with("第一章 風起\n清晨"));
        assert_eq!(p.chapters.last().unwrap().end, p.text.len());
    }

    #[test]
    fn heading_rules() {
        for s in ["第一章", "第12章 出發", "第１２回　夜戰", "第三百二十一章風雪夜歸人", "楔子", "番外一 春天",
                  "正文 第五章 回家", "【第十章】", "Chapter 7", "第一卷 起點", "第 3 話 相遇"] {
            assert!(is_heading(s), "{s}");
        }
        for s in ["第二回見到她，是在下雨的車站", "第一章他看完了。", "第三回合開始", "第一節課很無聊", "第二部分",
                  "第一次見面", "序列號", "他翻到第三章", "第二章的內容很有趣"] {
            assert!(!is_heading(s), "{s}");
        }
    }

    #[test]
    fn drops_table_of_contents() {
        let p = parse_txt("第一章 甲\n第二章 乙\n第一章 甲\n內文一\n第二章 乙\n內文二\n".as_bytes(), None).unwrap();
        let t: Vec<_> = p.chapters.iter().map(|c| (c.title.as_str(), c.heading)).collect();
        assert_eq!(t, [("開頭", false), ("第一章 甲", true), ("第二章 乙", true)]);
    }

    #[test]
    fn long_text_is_chunked() {
        let p = parse_txt("沒有章節的長篇文字，一直往下寫。\n".repeat(10_000).as_bytes(), None).unwrap();
        assert!(p.chapters.len() > 5);
        assert!(p.chapters.iter().all(|c| c.end - c.start <= MAX_CHAPTER));
        assert!(p.chapters.windows(2).all(|w| w[0].end == w[1].start));
        // 整本只有一行
        let p = parse_txt("一整行都沒有換行。".repeat(20_000).as_bytes(), None).unwrap();
        assert!(p.chapters.len() > 5);
        // 沒有標點的超長行也不能當掉
        parse_txt("字".repeat(50_000).as_bytes(), None).unwrap();
        assert!(parse_txt(b" \n ", None).is_err());
    }

    pub fn sample_epub(extra: &[(&str, &str)]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let files = [
            ("META-INF/container.xml", r#"<container><rootfiles><rootfile full-path="OEBPS/c.opf"/></rootfiles></container>"#),
            ("OEBPS/c.opf", r#"<package><metadata><dc:title>測試 &amp; 書</dc:title></metadata><manifest>
                <item id="n" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
                <item id="a" href="t/a%20b.xhtml"/><item id="b" href="t/b.xhtml"/><item id="c" href="t/c.xhtml"/></manifest>
                <spine toc="n"><itemref idref="a"/><itemref idref="c"/><itemref idref="b"/></spine></package>"#),
            ("OEBPS/toc.ncx", r#"<ncx><navMap><navPoint><navLabel><text>起點</text></navLabel><content src="t/a%20b.xhtml#x"/></navPoint></navMap></ncx>"#),
            ("OEBPS/t/a b.xhtml", "<html><head><title>不該出現</title></head><body><p>漢<ruby>字<rt>zi</rt></ruby>&nbsp;&#20013;\n   文</p><!-- 註解 --><p>第二段<br/>換行</p></body></html>"),
            ("OEBPS/t/c.xhtml", "<body><p>延續上一章</p></body>"),
            ("OEBPS/t/b.xhtml", "<body><h2>終點</h2><p>結束 the\nend</p></body>"),
        ];
        for (n, s) in files.iter().chain(extra) {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(s.as_bytes()).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    #[test]
    fn reads_epub() {
        let p = parse_epub(&sample_epub(&[])).unwrap();
        assert_eq!(p.title.as_deref(), Some("測試 & 書"));
        assert_eq!(p.text, "起點\n漢字 中文\n第二段\n換行\n延續上一章\n終點\n結束 the end\n");
        let t: Vec<_> = p.chapters.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(t, ["起點", "終點"]);
    }

    #[test]
    fn rejects_bad_epub() {
        assert!(parse_epub(b"nope").is_err());
        let drm = r#"<encryption><EncryptedData><EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#aes128-cbc"/></EncryptedData></encryption>"#;
        assert!(parse_epub(&sample_epub(&[("META-INF/encryption.xml", drm)])).unwrap_err().contains("DRM"));
    }
}
