# FerrisPad

> 建于 2026-11-28 · 最后更新 2026-11-28

一个用 Rust + [egui](https://github.com/emilk/egui) 写的 Windows 记事本替代品。单文件 exe，无运行时依赖。

## 为什么

Windows 自带记事本在 Win11 上越做越重（包了一层 WinUI，冷启动要一两秒，常驻内存 80 MB 起），
而且打开 GBK 编码的老文件经常猜错。FerrisPad 的目标很窄：**双击秒开、编码猜得准、不丢你原有的换行风格**。

## 功能

- **多编码读写**：UTF-8、UTF-8 BOM、UTF-16 LE/BE、GB18030/GBK。打开时自动嗅探（BOM → 合法 UTF-8 → GBK 兜底），状态栏可手动切换。
- **保持换行风格**：内部统一用 `\n`，保存时按原文件的 CRLF / LF / CR 还原。混合换行会折叠成占多数的那种。
- **行号 + 自动换行**：行号只在不换行时显示（换行后行号和视觉行不对应，会误导）。
- **查找**：Ctrl+F 打开查找栏，实时高亮计数，F3 / Enter 跳下一个，支持区分大小写。
- **跳转到行**：Ctrl+G。
- **最近打开**：文件菜单里，最多 12 条。
- **拖放打开**：把 txt 拖到窗口上。
- **深色/浅色主题**、字号可调（Ctrl+`+` / Ctrl+`-`），偏好写到 `%APPDATA%\ferrispad\prefs.json`。
- **原子保存**：先写 `.文件名.ferrispad-tmp` 再 rename，写到一半崩了不会毁原文件。
- **未保存提醒**：关窗时有改动会拦下来问。

## 快捷键

| 快捷键 | 功能 |
|---|---|
| `Ctrl+N` | 新建 |
| `Ctrl+O` | 打开 |
| `Ctrl+S` | 保存 |
| `Ctrl+Shift+S` | 另存为 |
| `Ctrl+F` | 查找 |
| `F3` | 查找下一个 |
| `Ctrl+G` | 跳转到行 |
| `Ctrl+A` | 全选 |
| `Ctrl+=` / `Ctrl+-` | 放大 / 缩小字号 |
| `Esc` | 关闭查找栏 |

## 构建

需要 Rust 1.80+ 和 `x86_64-pc-windows-gnu`（或 msvc）工具链。

```powershell
cargo build --release
# 产物在 target/release/ferrispad.exe（或 C:\rust-target\release\）
```

体积：release 约 4 MB（LTO + strip）。

## 测试

```powershell
cargo test
```

20 个单元测试覆盖编码往返、BOM 嗅探、换行检测/还原、行列换算、搜索、脏标记、文件存取、最近列表。

## 已知限制

- 只支持 Windows（`dirs` + rfd 走的是 Windows 原生对话框）。
- 大文件（>50 MB）没有做虚拟滚动，`TextEdit` 会一次性布局全文，会卡。记事本定位就是小文件。
- 不支持语法高亮、不支持正则查找。
- 撤销栈由 egui 的 `TextEdit` 管，重启即丢。

## 许可证

MIT
