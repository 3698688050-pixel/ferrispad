//! ferrispad_core — 文件读写、编码检测、偏好持久化等与 UI 无关的核心逻辑。
//!
//! 这里的东西都能用 `cargo test` 离线验证，不碰窗口、不碰对话框。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------
// 编码
// ---------------------------------------------------------------------------

/// 文件编码。只支持 Windows 上真会遇到的那几种。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Gb18030,
}

impl Encoding {
    pub const ALL: [Encoding; 5] = [
        Encoding::Utf8,
        Encoding::Utf8Bom,
        Encoding::Utf16Le,
        Encoding::Utf16Be,
        Encoding::Gb18030,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8 BOM",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
            Encoding::Gb18030 => "GB18030 / GBK",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8BOM",
            Encoding::Utf16Le => "UTF-16LE",
            Encoding::Utf16Be => "UTF-16BE",
            Encoding::Gb18030 => "GBK",
        }
    }
}

/// 换行风格。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eol {
    Crlf,
    Lf,
    Cr,
}

impl Eol {
    pub const ALL: [Eol; 3] = [Eol::Crlf, Eol::Lf, Eol::Cr];

    pub fn label(self) -> &'static str {
        match self {
            Eol::Crlf => "CRLF (Windows)",
            Eol::Lf => "LF (Unix)",
            Eol::Cr => "CR (old Mac)",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Eol::Crlf => "CRLF",
            Eol::Lf => "LF",
            Eol::Cr => "CR",
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Eol::Crlf => "\r\n",
            Eol::Lf => "\n",
            Eol::Cr => "\r",
        }
    }
}

const BOM_UTF8: [u8; 3] = [0xEF, 0xBB, 0xBF];
const BOM_UTF16LE: [u8; 2] = [0xFF, 0xFE];
const BOM_UTF16BE: [u8; 2] = [0xFE, 0xFF];

/// 嗅探编码。优先级：BOM > 合法 UTF-8 > GB18030。
pub fn sniff_encoding(bytes: &[u8]) -> Encoding {
    if bytes.starts_with(&BOM_UTF8) {
        return Encoding::Utf8Bom;
    }
    if bytes.starts_with(&BOM_UTF16LE) {
        return Encoding::Utf16Le;
    }
    if bytes.starts_with(&BOM_UTF16BE) {
        return Encoding::Utf16Be;
    }
    if std::str::from_utf8(bytes).is_ok() {
        return Encoding::Utf8;
    }
    Encoding::Gb18030
}

/// 把 `\r\n` 和单独的 `\r` 全部折叠成 `\n`。内部统一用 `\n`，只在写盘时还原。
pub fn normalize_newlines(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    out
}

/// 检测换行风格。取出现次数最多的那种，都为空时返回平台默认。
pub fn sniff_eol(text: &str) -> Eol {
    let mut crlf = 0usize;
    let mut lf = 0usize;
    let mut cr = 0usize;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    crlf += 1;
                    i += 2;
                    continue;
                }
                cr += 1;
            }
            b'\n' => lf += 1,
            _ => {}
        }
        i += 1;
    }
    let max = crlf.max(lf).max(cr);
    if max == 0 {
        return if cfg!(windows) { Eol::Crlf } else { Eol::Lf };
    }
    if crlf == max {
        Eol::Crlf
    } else if lf == max {
        Eol::Lf
    } else {
        Eol::Cr
    }
}

/// 按指定编码解码。返回的文本已把换行折叠成 `\n`。
pub fn decode_with(bytes: &[u8], encoding: Encoding) -> String {
    let raw = match encoding {
        Encoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
        Encoding::Utf8Bom => {
            let body = bytes.strip_prefix(&BOM_UTF8).unwrap_or(bytes);
            String::from_utf8_lossy(body).into_owned()
        }
        Encoding::Utf16Le | Encoding::Utf16Be => {
            let body = if encoding == Encoding::Utf16Le {
                bytes.strip_prefix(&BOM_UTF16LE).unwrap_or(bytes)
            } else {
                bytes.strip_prefix(&BOM_UTF16BE).unwrap_or(bytes)
            };
            let units: Vec<u16> = body
                .chunks_exact(2)
                .map(|p| {
                    if encoding == Encoding::Utf16Le {
                        u16::from_le_bytes([p[0], p[1]])
                    } else {
                        u16::from_be_bytes([p[0], p[1]])
                    }
                })
                .collect();
            String::from_utf16_lossy(&units)
        }
        Encoding::Gb18030 => {
            let (cow, _, _) = encoding_rs::GB18030.decode(bytes);
            cow.into_owned()
        }
    };
    normalize_newlines(&raw)
}

/// 自动嗅探并解码。返回 (文本, 编码)。
pub fn decode_auto(bytes: &[u8]) -> (String, Encoding) {
    let enc = sniff_encoding(bytes);
    (decode_with(bytes, enc), enc)
}

/// 按指定编码 + 换行风格编码成字节。
pub fn encode_with(text: &str, encoding: Encoding, eol: Eol) -> Vec<u8> {
    // 先把内部的 `\n` 换成目标换行
    let body = if eol == Eol::Lf {
        text.to_owned()
    } else {
        let nl = eol.as_str();
        let mut out = String::with_capacity(text.len() + text.len() / 8);
        for (i, seg) in text.split('\n').enumerate() {
            if i > 0 {
                out.push_str(nl);
            }
            out.push_str(seg);
        }
        out
    };

    match encoding {
        Encoding::Utf8 => body.into_bytes(),
        Encoding::Utf8Bom => {
            let mut out = Vec::with_capacity(body.len() + 3);
            out.extend_from_slice(&BOM_UTF8);
            out.extend_from_slice(body.as_bytes());
            out
        }
        Encoding::Utf16Le => {
            let mut out = Vec::with_capacity(body.len() * 2 + 2);
            out.extend_from_slice(&BOM_UTF16LE);
            for u in body.encode_utf16() {
                out.extend_from_slice(&u.to_le_bytes());
            }
            out
        }
        Encoding::Utf16Be => {
            let mut out = Vec::with_capacity(body.len() * 2 + 2);
            out.extend_from_slice(&BOM_UTF16BE);
            for u in body.encode_utf16() {
                out.extend_from_slice(&u.to_be_bytes());
            }
            out
        }
        Encoding::Gb18030 => {
            let (bytes, _, _) = encoding_rs::GB18030.encode(&body);
            bytes.into_owned()
        }
    }
}

// ---------------------------------------------------------------------------
// 行/列换算
// ---------------------------------------------------------------------------

/// 由字符下标算 (行, 列)，均从 1 开始。
pub fn line_col_at(text: &str, char_index: usize) -> (usize, usize) {
    let mut line = 1usize;
    let mut col = 1usize;
    for (i, c) in text.chars().enumerate() {
        if i >= char_index {
            break;
        }
        if c == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

/// 行号（从 1 开始）→ 该行首字符下标。
pub fn char_index_of_line(text: &str, line: usize) -> usize {
    if line <= 1 {
        return 0;
    }
    let mut cur = 1usize;
    for (i, c) in text.chars().enumerate() {
        if c == '\n' {
            cur += 1;
            if cur == line {
                return i + 1;
            }
        }
    }
    text.chars().count()
}

pub fn line_count(text: &str) -> usize {
    if text.is_empty() {
        return 1;
    }
    text.bytes().filter(|b| *b == b'\n').count() + 1
}

pub fn char_count(text: &str) -> usize {
    text.chars().count()
}

// ---------------------------------------------------------------------------
// 搜索
// ---------------------------------------------------------------------------

/// 不区分大小写的子串搜索，返回所有命中的字符下标。
pub fn find_all(haystack: &str, needle: &str, case_sensitive: bool) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return Vec::new();
    }
    let (hay, pat) = if case_sensitive {
        (haystack.to_owned(), needle.to_owned())
    } else {
        (haystack.to_lowercase(), needle.to_lowercase())
    };
    // to_lowercase 可能改变长度，那样下标就对不上，此时退回大小写敏感搜索
    if hay.len() != haystack.len() {
        return find_all(haystack, needle, true);
    }
    let mut hits = Vec::new();
    let mut from = 0usize;
    while let Some(byte_pos) = hay[from..].find(&pat) {
        let abs = from + byte_pos;
        let start = hay[..abs].chars().count();
        let len = pat.chars().count();
        hits.push((start, start + len));
        from = abs + pat.len().max(1);
        if from >= hay.len() {
            break;
        }
    }
    hits
}

// ---------------------------------------------------------------------------
// 文档
// ---------------------------------------------------------------------------

/// 一个打开的文件。`text` 里换行统一是 `\n`。
#[derive(Debug, Clone)]
pub struct Document {
    pub path: Option<PathBuf>,
    pub text: String,
    pub encoding: Encoding,
    pub eol: Eol,
    /// 上次保存时的文本，用来判断脏
    saved_text: String,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            path: None,
            text: String::new(),
            encoding: Encoding::Utf8,
            eol: if cfg!(windows) { Eol::Crlf } else { Eol::Lf },
            saved_text: String::new(),
        }
    }
}

impl Document {
    pub fn is_dirty(&self) -> bool {
        self.text != self.saved_text
    }

    pub fn mark_clean(&mut self) {
        self.saved_text = self.text.clone();
    }

    pub fn display_name(&self) -> String {
        match &self.path {
            Some(p) => p
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.to_string_lossy().into_owned()),
            None => "未命名".to_owned(),
        }
    }

    pub fn full_path_string(&self) -> String {
        match &self.path {
            Some(p) => p.to_string_lossy().into_owned(),
            None => String::new(),
        }
    }

    /// 读文件。文本已归一化成 `\n`。
    pub fn load(path: &Path) -> io::Result<Self> {
        let bytes = fs::read(path)?;
        let (text, encoding) = decode_auto(&bytes);
        let eol = sniff_eol(&String::from_utf8_lossy(&bytes));
        let mut doc = Self {
            path: Some(path.to_path_buf()),
            text,
            encoding,
            eol,
            saved_text: String::new(),
        };
        doc.mark_clean();
        Ok(doc)
    }

    /// 写文件。原子写：先写临时文件再 rename，避免中途失败把原文件毁了。
    pub fn save(&mut self, path: &Path) -> io::Result<()> {
        let bytes = encode_with(&self.text, self.encoding, self.eol);
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(dir)?;
        let tmp = dir.join(format!(
            ".{}.ferrispad-tmp",
            path.file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "untitled".into())
        ));
        fs::write(&tmp, &bytes)?;
        match fs::rename(&tmp, path) {
            Ok(()) => {}
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(e);
            }
        }
        self.path = Some(path.to_path_buf());
        self.mark_clean();
        Ok(())
    }

    /// 换编码重新解释当前字节（用于「用别的编码重开」）。
    pub fn reload_with(&mut self, path: &Path, encoding: Encoding) -> io::Result<()> {
        let bytes = fs::read(path)?;
        self.text = decode_with(&bytes, encoding);
        self.encoding = encoding;
        self.eol = sniff_eol(&String::from_utf8_lossy(&bytes));
        self.mark_clean();
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// 偏好
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub font_size: f32,
    pub word_wrap: bool,
    pub show_line_numbers: bool,
    pub dark: bool,
    pub recent: Vec<String>,
    pub win_w: f32,
    pub win_h: f32,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            font_size: 15.0,
            word_wrap: false,
            show_line_numbers: true,
            dark: true,
            recent: Vec::new(),
            win_w: 960.0,
            win_h: 640.0,
        }
    }
}

impl Prefs {
    pub fn dir() -> PathBuf {
        dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("ferrispad")
    }

    pub fn file() -> PathBuf {
        Self::dir().join("prefs.json")
    }

    pub fn load() -> Self {
        let p = Self::file();
        match fs::read_to_string(&p) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) {
        let p = Self::file();
        if let Some(d) = p.parent() {
            let _ = fs::create_dir_all(d);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = fs::write(&p, s);
        }
    }

    /// 记录到最近列表，去重、置顶、截断到 12 条。
    pub fn push_recent(&mut self, path: &Path) {
        let s = path.to_string_lossy().into_owned();
        self.recent.retain(|p| p != &s);
        self.recent.insert(0, s);
        self.recent.truncate(12);
    }
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_roundtrip() {
        let src = "第一行\nsecond line\n第三行 中文\n";
        let bytes = encode_with(src, Encoding::Utf8, Eol::Lf);
        let (back, enc) = decode_auto(&bytes);
        assert_eq!(enc, Encoding::Utf8);
        assert_eq!(back, src);
    }

    #[test]
    fn utf8_bom_detected_and_stripped() {
        let bytes = encode_with("hello", Encoding::Utf8Bom, Eol::Lf);
        assert_eq!(&bytes[..3], &BOM_UTF8);
        let (text, enc) = decode_auto(&bytes);
        assert_eq!(enc, Encoding::Utf8Bom);
        assert_eq!(text, "hello");
    }

    #[test]
    fn utf16le_roundtrip() {
        let src = "中文 abc\n第二行";
        let bytes = encode_with(src, Encoding::Utf16Le, Eol::Lf);
        assert_eq!(&bytes[..2], &BOM_UTF16LE);
        let (back, enc) = decode_auto(&bytes);
        assert_eq!(enc, Encoding::Utf16Le);
        assert_eq!(back, src);
    }

    #[test]
    fn utf16be_roundtrip() {
        let src = "中文 abc";
        let bytes = encode_with(src, Encoding::Utf16Be, Eol::Lf);
        assert_eq!(&bytes[..2], &BOM_UTF16BE);
        let (back, enc) = decode_auto(&bytes);
        assert_eq!(enc, Encoding::Utf16Be);
        assert_eq!(back, src);
    }

    #[test]
    fn gb18030_detected_for_non_utf8() {
        // 「中文」的 GBK 编码，不是合法 UTF-8
        let gbk = [0xD6u8, 0xD0, 0xCE, 0xC4];
        assert_eq!(sniff_encoding(&gbk), Encoding::Gb18030);
        let (text, _) = decode_auto(&gbk);
        assert_eq!(text, "中文");
    }

    #[test]
    fn gb18030_roundtrip() {
        let src = "中文测试 abc 123";
        let bytes = encode_with(src, Encoding::Gb18030, Eol::Lf);
        let (back, enc) = decode_auto(&bytes);
        assert_eq!(enc, Encoding::Gb18030);
        assert_eq!(back, src);
    }

    #[test]
    fn eol_detection() {
        assert_eq!(sniff_eol("a\r\nb\r\nc"), Eol::Crlf);
        assert_eq!(sniff_eol("a\nb\nc"), Eol::Lf);
        assert_eq!(sniff_eol("a\rb\rc"), Eol::Cr);
        assert_eq!(
            sniff_eol("no newline"),
            if cfg!(windows) { Eol::Crlf } else { Eol::Lf }
        );
    }

    #[test]
    fn eol_restored_on_save() {
        let text = "a\nb\nc";
        let crlf = encode_with(text, Encoding::Utf8, Eol::Crlf);
        assert_eq!(String::from_utf8(crlf).unwrap(), "a\r\nb\r\nc");
        let lf = encode_with(text, Encoding::Utf8, Eol::Lf);
        assert_eq!(String::from_utf8(lf).unwrap(), "a\nb\nc");
    }

    #[test]
    fn normalize_mixed_newlines() {
        assert_eq!(normalize_newlines("a\r\nb\rc\nd"), "a\nb\nc\nd");
        assert_eq!(normalize_newlines("plain"), "plain");
    }

    #[test]
    fn line_col_basics() {
        let t = "abc\ndefg\nhi";
        assert_eq!(line_col_at(t, 0), (1, 1));
        assert_eq!(line_col_at(t, 2), (1, 3));
        assert_eq!(line_col_at(t, 4), (2, 1));
        assert_eq!(line_col_at(t, 6), (2, 3));
        assert_eq!(line_col_at(t, 9), (3, 1));
    }

    #[test]
    fn char_index_of_line_roundtrip() {
        let t = "abc\ndefg\nhi";
        assert_eq!(char_index_of_line(t, 1), 0);
        assert_eq!(char_index_of_line(t, 2), 4);
        assert_eq!(char_index_of_line(t, 3), 9);
        assert_eq!(char_index_of_line(t, 99), t.chars().count());
    }

    #[test]
    fn line_and_char_counts() {
        assert_eq!(line_count(""), 1);
        assert_eq!(line_count("a"), 1);
        assert_eq!(line_count("a\nb"), 2);
        assert_eq!(line_count("a\n"), 2);
        assert_eq!(char_count("中文ab"), 4);
    }

    #[test]
    fn find_is_case_insensitive_by_default() {
        let hits = find_all("Foo foo FOO", "foo", false);
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0], (0, 3));
        assert_eq!(hits[1], (4, 7));
    }

    #[test]
    fn find_case_sensitive() {
        let hits = find_all("Foo foo FOO", "foo", true);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0], (4, 7));
    }

    #[test]
    fn find_empty_needle() {
        assert!(find_all("abc", "", false).is_empty());
    }

    #[test]
    fn find_handles_multibyte_offsets() {
        let hits = find_all("中文abc中文", "abc", false);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0], (2, 5));
    }

    #[test]
    fn dirty_tracking() {
        let mut d = Document::default();
        assert!(!d.is_dirty());
        d.text.push('x');
        assert!(d.is_dirty());
        d.mark_clean();
        assert!(!d.is_dirty());
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = std::env::temp_dir().join("ferrispad-test-rt");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");

        let mut d = Document {
            text: "第一行\n第二行 abc".to_owned(),
            encoding: Encoding::Gb18030,
            eol: Eol::Crlf,
            ..Default::default()
        };
        d.save(&path).unwrap();
        assert!(!d.is_dirty());

        let loaded = Document::load(&path).unwrap();
        assert_eq!(loaded.text, "第一行\n第二行 abc");
        assert_eq!(loaded.encoding, Encoding::Gb18030);
        assert_eq!(loaded.eol, Eol::Crlf);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prefs_recent_dedup_and_order() {
        let mut p = Prefs::default();
        p.push_recent(Path::new("C:/a.txt"));
        p.push_recent(Path::new("C:/b.txt"));
        p.push_recent(Path::new("C:/a.txt"));
        assert_eq!(p.recent.len(), 2);
        assert_eq!(p.recent[0], "C:/a.txt");
        assert_eq!(p.recent[1], "C:/b.txt");
    }

    #[test]
    fn prefs_recent_truncates() {
        let mut p = Prefs::default();
        for i in 0..30 {
            p.push_recent(Path::new(&format!("C:/f{i}.txt")));
        }
        assert_eq!(p.recent.len(), 12);
        assert_eq!(p.recent[0], "C:/f29.txt");
    }
}
