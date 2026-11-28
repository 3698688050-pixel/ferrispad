//! ferrispad — 一个轻量 Windows 记事本替代品（Rust + egui）。
//!
//! 功能：多编码读写（UTF-8 / UTF-8 BOM / UTF-16 LE/BE / GB18030）、换行风格保持、
//! 行号、自动换行、查找、跳转行、最近打开、暗/亮主题、拖放打开。

#![windows_subsystem = "windows"]

use std::path::{Path, PathBuf};

use eframe::egui;
use egui::{FontFamily, FontId, Key, KeyboardShortcut, Modifiers, TextStyle};

use ferrispad_core::{
    char_count, char_index_of_line, find_all, line_col_at, line_count, Document, Encoding, Eol,
    Prefs,
};

const APP_NAME: &str = "FerrisPad";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 256x256 RGBA 原始像素，由 assets/ferrispad.ico 导出；用于任务栏/标题栏图标。
/// 编译后的 exe 里已经通过 build.rs 嵌入了 .ico 资源，这里只补运行时的窗口图标。
const ICON_RGBA: &[u8] = include_bytes!("../assets/icon_rgba.bin");
const ICON_SIZE: u32 = 256;

fn window_icon() -> egui::IconData {
    egui::IconData {
        rgba: ICON_RGBA.to_vec(),
        width: ICON_SIZE,
        height: ICON_SIZE,
    }
}

fn main() -> eframe::Result {
    let prefs = Prefs::load();
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            .with_inner_size([
                prefs.win_w.clamp(480.0, 1400.0),
                prefs.win_h.clamp(360.0, 900.0),
            ])
            .with_min_inner_size([360.0, 240.0])
            .with_icon(window_icon()),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    // 命令行里带了文件就直接打开
    let initial = std::env::args().nth(1).map(PathBuf::from);

    eframe::run_native(
        APP_NAME,
        native_options,
        Box::new(move |cc| Ok(Box::new(FerrisPad::new(cc, initial)))),
    )
}

#[derive(Default)]
struct FindState {
    open: bool,
    query: String,
    case_sensitive: bool,
    hits: Vec<(usize, usize)>,
    cursor: usize,
    /// 需要在下一帧把光标挪到这个字符下标
    jump_to: Option<(usize, usize)>,
}

struct FerrisPad {
    doc: Document,
    prefs: Prefs,
    find: FindState,
    goto_line: String,
    show_goto: bool,
    /// 关窗前等待用户确认
    pending_close: Option<PendingClose>,
    toast: Option<(String, f64)>,
    /// 需要在下一帧请求焦点
    focus_find: bool,
}

enum PendingClose {
    Window,
    App,
}

impl FerrisPad {
    fn new(cc: &eframe::CreationContext<'_>, initial: Option<PathBuf>) -> Self {
        let prefs = Prefs::load();
        let mut app = Self {
            doc: Document::default(),
            prefs,
            find: FindState::default(),
            goto_line: String::new(),
            show_goto: false,
            pending_close: None,
            toast: None,
            focus_find: false,
        };
        app.apply_style(&cc.egui_ctx);

        if let Some(path) = initial {
            app.open_path(&path);
        }
        app
    }

    fn apply_style(&self, ctx: &egui::Context) {
        ctx.set_theme(if self.prefs.dark {
            egui::ThemePreference::Dark
        } else {
            egui::ThemePreference::Light
        });

        let body = FontId::new(self.prefs.font_size, FontFamily::Proportional);
        let mono = FontId::new(self.prefs.font_size, FontFamily::Monospace);
        ctx.all_styles_mut(|style| {
            style.text_styles.insert(TextStyle::Body, body.clone());
            style.text_styles.insert(TextStyle::Button, body.clone());
            style.text_styles.insert(
                TextStyle::Small,
                FontId::new(body.size - 3.0, body.family.clone()),
            );
            style.text_styles.insert(
                TextStyle::Heading,
                FontId::new(body.size + 5.0, body.family.clone()),
            );
            style.text_styles.insert(TextStyle::Monospace, mono.clone());
            style.spacing.item_spacing = egui::vec2(6.0, 4.0);
        });
    }

    fn toast(&mut self, ctx: &egui::Context, msg: impl Into<String>) {
        self.toast = Some((msg.into(), ctx.input(|i| i.time) + 2.6));
    }

    // ---- 文件操作 ----

    fn open_path(&mut self, path: &Path) {
        match Document::load(path) {
            Ok(doc) => {
                self.doc = doc;
                self.prefs.push_recent(path);
                self.prefs.save();
                self.find.hits.clear();
            }
            Err(e) => {
                self.toast(&egui::Context::default(), format!("打开失败：{e}"));
            }
        }
    }

    fn do_open_dialog(&mut self, ctx: &egui::Context) {
        let mut dlg = rfd::FileDialog::new()
            .add_filter(
                "文本文件",
                &[
                    "txt", "md", "log", "ini", "cfg", "json", "toml", "csv", "xml", "yml", "yaml",
                ],
            )
            .add_filter("所有文件", &["*"]);
        if let Some(dir) = self.doc.path.as_ref().and_then(|p| p.parent()) {
            dlg = dlg.set_directory(dir);
        }
        if let Some(path) = dlg.pick_file() {
            self.open_path(&path);
        }
        ctx.request_repaint();
    }

    fn do_save(&mut self, ctx: &egui::Context, force_dialog: bool) {
        let target = match (&self.doc.path, force_dialog) {
            (Some(p), false) => Some(p.clone()),
            _ => rfd::FileDialog::new()
                .add_filter("文本文件", &["txt"])
                .add_filter("所有文件", &["*"])
                .set_file_name("新建文本文档.txt")
                .save_file(),
        };
        if let Some(path) = target {
            match self.doc.save(&path) {
                Ok(()) => {
                    self.prefs.push_recent(&path);
                    self.prefs.save();
                    self.toast(ctx, format!("已保存：{}", path.display()));
                }
                Err(e) => self.toast(ctx, format!("保存失败：{e}")),
            }
        }
        ctx.request_repaint();
    }

    fn do_new(&mut self, ctx: &egui::Context) {
        if self.doc.is_dirty() {
            self.pending_close = Some(PendingClose::App);
            // 新建前也要问，但这里简化为提示
            self.toast(ctx, "当前文件有未保存修改，请先保存");
            return;
        }
        self.doc = Document::default();
        self.find = FindState::default();
        ctx.request_repaint();
    }

    // ---- 查找 ----

    fn refresh_hits(&mut self) {
        self.find.hits = find_all(&self.doc.text, &self.find.query, self.find.case_sensitive);
        self.find.cursor = 0;
    }

    fn find_next(&mut self, backwards: bool) {
        if self.find.hits.is_empty() {
            self.refresh_hits();
            if self.find.hits.is_empty() {
                return;
            }
        }
        let n = self.find.hits.len();
        self.find.cursor = if backwards {
            (self.find.cursor + n - 1) % n
        } else {
            (self.find.cursor + 1) % n
        };
        self.find.jump_to = Some(self.find.hits[self.find.cursor]);
    }

    fn goto_line_index(&mut self) {
        if let Ok(line) = self.goto_line.trim().parse::<usize>() {
            let idx = char_index_of_line(&self.doc.text, line.max(1));
            self.find.jump_to = Some((idx, idx));
        }
        self.show_goto = false;
        self.goto_line.clear();
    }

    // ---- 编辑器 ----

    fn editor(&mut self, ui: &mut egui::Ui) {
        let row_h = ui.text_style_height(&TextStyle::Monospace);
        let show_gutter = self.prefs.show_line_numbers && !self.prefs.word_wrap;
        let total_lines = line_count(&self.doc.text);

        let gutter_w = if show_gutter {
            let digits = total_lines.to_string().len().max(2);
            (digits as f32) * row_h * 0.62 + 14.0
        } else {
            0.0
        };

        let wrap = self.prefs.word_wrap;
        egui::ScrollArea::both()
            .id_salt("ferris-editor-scroll")
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, viewport| {
                ui.horizontal_top(|ui| {
                    if show_gutter {
                        let (rect, _) = ui
                            .allocate_exact_size(egui::vec2(gutter_w, row_h), egui::Sense::hover());
                        let painter = ui.painter();
                        let first =
                            ((viewport.min.y - rect.top()) / row_h).floor().max(0.0) as usize;
                        let last = (((viewport.max.y - rect.top()) / row_h).ceil() as usize + 1)
                            .min(total_lines);
                        let color = if self.prefs.dark {
                            egui::Color32::from_gray(110)
                        } else {
                            egui::Color32::from_gray(140)
                        };
                        for line in first..last {
                            let y = rect.top() + (line as f32) * row_h + row_h * 0.5;
                            painter.text(
                                egui::pos2(rect.right() - 6.0, y),
                                egui::Align2::RIGHT_CENTER,
                                (line + 1).to_string(),
                                FontId::new(row_h * 0.62, FontFamily::Monospace),
                                color,
                            );
                        }
                    }

                    let mut edit = egui::TextEdit::multiline(&mut self.doc.text)
                        .code_editor()
                        .desired_width(if wrap {
                            ui.available_width()
                        } else {
                            f32::INFINITY
                        })
                        .desired_rows(1)
                        .frame(egui::Frame::NONE)
                        .margin(egui::Margin::symmetric(4, 2));
                    if wrap {
                        edit = edit.min_size(egui::vec2(ui.available_width(), 0.0));
                    }

                    let out = edit.show(ui);

                    // 把外部请求的跳转应用到选区
                    if let Some((start, end)) = self.find.jump_to.take() {
                        let id = out.response.id;
                        let mut state =
                            egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                        let range = egui::text::CCursorRange::two(
                            egui::text::CCursor::new(start),
                            egui::text::CCursor::new(end),
                        );
                        state.cursor.set_char_range(Some(range));
                        egui::TextEdit::store_state(ui.ctx(), id, state);
                        ui.scroll_to_cursor(Some(egui::Align::Center));
                        out.response.request_focus();
                    }

                    // 状态栏要用的行列
                    if let Some(range) = out.cursor_range {
                        let idx: usize = range.primary.index.into();
                        let (l, c) = line_col_at(&self.doc.text, idx);
                        ui.data_mut(|d| {
                            d.insert_temp(egui::Id::unique("ferris-cursor"), (l, c));
                        });
                    }
                });
            });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let (line, col) = ui
            .data(|d| d.get_temp::<(usize, usize)>(egui::Id::unique("ferris-cursor")))
            .unwrap_or((1, 1));

        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(format!("行 {line}，列 {col}")).weak());
            ui.separator();
            ui.label(
                egui::RichText::new(format!(
                    "{} 字符 / {} 行",
                    char_count(&self.doc.text),
                    line_count(&self.doc.text)
                ))
                .weak(),
            );
            ui.separator();

            egui::ComboBox::from_id_salt("ferris-encoding")
                .selected_text(self.doc.encoding.short())
                .width(96.0)
                .show_ui(ui, |ui| {
                    for enc in Encoding::ALL {
                        if ui
                            .selectable_label(self.doc.encoding == enc, enc.label())
                            .clicked()
                        {
                            self.doc.encoding = enc;
                            ui.close();
                        }
                    }
                });

            egui::ComboBox::from_id_salt("ferris-eol")
                .selected_text(self.doc.eol.short())
                .width(78.0)
                .show_ui(ui, |ui| {
                    for eol in Eol::ALL {
                        if ui
                            .selectable_label(self.doc.eol == eol, eol.label())
                            .clicked()
                        {
                            self.doc.eol = eol;
                            ui.close();
                        }
                    }
                });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.doc.is_dirty() {
                    ui.label(
                        egui::RichText::new("● 已修改")
                            .color(egui::Color32::from_rgb(220, 150, 60)),
                    );
                } else {
                    ui.label(egui::RichText::new("已保存").weak());
                }
                ui.separator();
                ui.label(egui::RichText::new(self.doc.display_name()).weak());
            });
        });
    }

    fn find_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("查找");
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.find.query)
                    .desired_width(220.0)
                    .hint_text("要查找的文本"),
            );
            if self.focus_find {
                resp.request_focus();
                self.focus_find = false;
            }
            let changed = resp.changed();
            if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                self.find_next(false);
            }

            ui.checkbox(&mut self.find.case_sensitive, "区分大小写");

            if ui.button("上一个").clicked() {
                self.find_next(true);
            }
            if ui.button("下一个").clicked() {
                self.find_next(false);
            }
            if ui.button("关闭").clicked() {
                self.find.open = false;
            }

            if changed || self.find.case_sensitive {
                self.refresh_hits();
            }

            ui.separator();
            let n = self.find.hits.len();
            if self.find.query.is_empty() {
                ui.label(egui::RichText::new("输入关键字").weak());
            } else if n == 0 {
                ui.label(egui::RichText::new("无匹配").color(egui::Color32::from_rgb(200, 90, 90)));
            } else {
                ui.label(egui::RichText::new(format!("{} / {}", self.find.cursor + 1, n)).weak());
            }
        });
    }

    fn menu(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("文件", |ui| {
                if ui.button("新建        Ctrl+N").clicked() {
                    self.do_new(ui.ctx());
                    ui.close();
                }
                if ui.button("打开…       Ctrl+O").clicked() {
                    let ctx = ui.ctx().clone();
                    ui.close();
                    self.do_open_dialog(&ctx);
                }
                if ui.button("保存        Ctrl+S").clicked() {
                    let ctx = ui.ctx().clone();
                    ui.close();
                    self.do_save(&ctx, false);
                }
                if ui.button("另存为…     Ctrl+Shift+S").clicked() {
                    let ctx = ui.ctx().clone();
                    ui.close();
                    self.do_save(&ctx, true);
                }
                ui.separator();
                if self.prefs.recent.is_empty() {
                    ui.label(egui::RichText::new("（无最近文件）").weak());
                } else {
                    ui.menu_button("最近打开", |ui| {
                        let recents = self.prefs.recent.clone();
                        for r in recents {
                            if ui.button(&r).clicked() {
                                self.open_path(Path::new(&r));
                                ui.close();
                            }
                        }
                        ui.separator();
                        if ui.button("清空列表").clicked() {
                            self.prefs.recent.clear();
                            self.prefs.save();
                            ui.close();
                        }
                    });
                }
                ui.separator();
                if ui.button("退出").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });

            ui.menu_button("编辑", |ui| {
                if ui.button("查找…       Ctrl+F").clicked() {
                    self.find.open = true;
                    self.focus_find = true;
                    ui.close();
                }
                if ui.button("查找下一个   F3").clicked() {
                    self.find_next(false);
                    ui.close();
                }
                if ui.button("跳转到行…   Ctrl+G").clicked() {
                    self.show_goto = true;
                    ui.close();
                }
                ui.separator();
                if ui.button("全选        Ctrl+A").clicked() {
                    let n = char_count(&self.doc.text);
                    self.find.jump_to = Some((0, n));
                    ui.close();
                }
            });

            ui.menu_button("视图", |ui| {
                if ui.checkbox(&mut self.prefs.word_wrap, "自动换行").changed() {
                    self.prefs.save();
                }
                if ui
                    .checkbox(&mut self.prefs.show_line_numbers, "显示行号")
                    .changed()
                {
                    self.prefs.save();
                }
                if ui.checkbox(&mut self.prefs.dark, "深色主题").changed() {
                    self.prefs.save();
                    self.apply_style(ui.ctx());
                }
                ui.separator();
                if ui.button("放大字号").clicked() {
                    self.prefs.font_size = (self.prefs.font_size + 1.0).min(48.0);
                    self.prefs.save();
                    self.apply_style(ui.ctx());
                }
                if ui.button("缩小字号").clicked() {
                    self.prefs.font_size = (self.prefs.font_size - 1.0).max(8.0);
                    self.prefs.save();
                    self.apply_style(ui.ctx());
                }
                if ui.button("重置字号").clicked() {
                    self.prefs.font_size = 15.0;
                    self.prefs.save();
                    self.apply_style(ui.ctx());
                }
            });

            ui.menu_button("帮助", |ui| {
                ui.label(format!("{APP_NAME} {VERSION}"));
                ui.label("Rust + egui 写的小记事本");
                ui.separator();
                ui.label("Ctrl+S 保存 / Ctrl+O 打开");
                ui.label("Ctrl+F 查找 / Ctrl+G 跳转行");
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(self.doc.display_name()).weak());
            });
        });
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let hit = |ctx: &egui::Context, m: Modifiers, k: Key| -> bool {
            ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)))
        };

        if hit(ctx, Modifiers::COMMAND, Key::S) {
            let shift = ctx.input(|i| i.modifiers.shift);
            self.do_save(ctx, shift);
        }
        if hit(ctx, Modifiers::COMMAND, Key::O) {
            self.do_open_dialog(ctx);
        }
        if hit(ctx, Modifiers::COMMAND, Key::N) {
            self.do_new(ctx);
        }
        if hit(ctx, Modifiers::COMMAND, Key::F) {
            self.find.open = true;
            self.focus_find = true;
        }
        if hit(ctx, Modifiers::COMMAND, Key::G) {
            self.show_goto = true;
        }
        if hit(ctx, Modifiers::NONE, Key::F3) {
            self.find_next(false);
        }
        if hit(ctx, Modifiers::COMMAND, Key::Equals) || hit(ctx, Modifiers::COMMAND, Key::Plus) {
            self.prefs.font_size = (self.prefs.font_size + 1.0).min(48.0);
            self.prefs.save();
            self.apply_style(ctx);
        }
        if hit(ctx, Modifiers::COMMAND, Key::Minus) {
            self.prefs.font_size = (self.prefs.font_size - 1.0).max(8.0);
            self.prefs.save();
            self.apply_style(ctx);
        }
        if hit(ctx, Modifiers::NONE, Key::Escape) {
            self.find.open = false;
            self.show_goto = false;
        }
    }

    fn handle_drops(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if let Some(first) = dropped.into_iter().next().filter(|p| p.is_file()) {
            self.open_path(&first);
        }
    }
}

impl eframe::App for FerrisPad {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // 关闭确认
        if ctx.input(|i| i.viewport().close_requested())
            && self.doc.is_dirty()
            && self.pending_close.is_none()
        {
            self.pending_close = Some(PendingClose::Window);
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }

        self.handle_drops(&ctx);
        self.shortcuts(&ctx);

        egui::Panel::top("ferris-menu").show(ui, |ui| self.menu(ui));

        if self.find.open {
            egui::Panel::top("ferris-find").show(ui, |ui| self.find_bar(ui));
        }

        egui::Panel::bottom("ferris-status").show(ui, |ui| self.status_bar(ui));

        egui::CentralPanel::default_margins().show(ui, |ui| {
            self.editor(ui);
        });

        // 跳转行小窗
        if self.show_goto {
            let mut open = self.show_goto;
            egui::Window::new("跳转到行")
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 90.0))
                .show(&ctx, |ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.goto_line)
                            .desired_width(120.0)
                            .hint_text("行号"),
                    );
                    resp.request_focus();
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        self.goto_line_index();
                    }
                    ui.horizontal(|ui| {
                        if ui.button("跳转").clicked() {
                            self.goto_line_index();
                        }
                        if ui.button("取消").clicked() {
                            self.show_goto = false;
                        }
                    });
                });
            self.show_goto = open;
        }

        // 关闭确认对话框
        if let Some(kind) = self.pending_close.take() {
            let mut handled = false;
            egui::Window::new("未保存的修改")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(&ctx, |ui| {
                    ui.label(format!("「{}」有未保存的修改。", self.doc.display_name()));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("保存并退出").clicked() {
                            self.do_save(&ctx, self.doc.path.is_none());
                            if !self.doc.is_dirty() {
                                match kind {
                                    PendingClose::Window => {
                                        ctx.send_viewport_cmd(egui::ViewportCommand::Close)
                                    }
                                    PendingClose::App => {
                                        self.doc = Document::default();
                                    }
                                }
                            }
                            handled = true;
                        }
                        if ui.button("不保存").clicked() {
                            match kind {
                                PendingClose::Window => {
                                    self.doc.mark_clean();
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close)
                                }
                                PendingClose::App => {
                                    self.doc = Document::default();
                                }
                            }
                            handled = true;
                        }
                        if ui.button("取消").clicked() {
                            handled = true;
                        }
                    });
                });
            if !handled {
                self.pending_close = Some(kind);
            }
        }

        // 轻提示
        if let Some((msg, until)) = self.toast.clone() {
            let now = ctx.input(|i| i.time);
            if now < until {
                egui::Area::new(egui::Id::unique("ferris-toast"))
                    .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -44.0))
                    .interactable(false)
                    .show(&ctx, |ui| {
                        egui::Frame::popup(ui.style())
                            .inner_margin(egui::Margin::symmetric(12, 8))
                            .show(ui, |ui| ui.label(msg.clone()));
                    });
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            } else {
                self.toast = None;
            }
        }

        // 记住窗口尺寸
        let screen = ctx.input(|i| i.viewport().inner_rect);
        if let Some(r) = screen {
            let w = r.width();
            let h = r.height();
            if (w - self.prefs.win_w).abs() > 1.0 || (h - self.prefs.win_h).abs() > 1.0 {
                self.prefs.win_w = w;
                self.prefs.win_h = h;
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.prefs.save();
    }
}
