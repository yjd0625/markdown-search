# Markdown 搜索 (mdsearch)

单文件 Windows 桌面工具：搜索**程序所在目录及所有子目录**中的 Markdown 文件内容。
支持精确 / 模糊 / 正则 / 文件名 搜索，命中高亮（结果列表 + 预览内）、Markdown 预览、搜索历史、
自定义排除目录、跨文件替换、导出结果。

## 技术栈

- **Tauri 2**：Rust 后端 + WebView2 前端，产物为真正的单文件 `.exe`
- 前端：原生 JS + [Vite](https://vitejs.dev/) + [marked](https://marked.js.org/)（Markdown 渲染）
- **SQLite 内存库 + 字符三元组（trigram）倒排索引**（通过 `rusqlite` 的 `bundled` 特性）：大目录性能与内存占用优化
  - 文件内容不再常驻 Rust 内存，改为存入 SQLite 内存库（`files` 表存原文，供逐行精匹配）
  - `trigrams` 表存「三元组 → 文档」倒排索引，用于快速收窄候选文件
  - 搜索时先用 trigram 索引拿到**候选超集**，再在 Rust 里逐行做精确/正则/模糊精匹配
  - 结果与原逐文件扫描**完全一致**，但大目录只需处理命中候选，速度大幅提升

> **为什么用 trigram 而不是 FTS5？** FTS5 基于「词元(token)」，只能匹配整词，
> 无法做子串 / 中文子串匹配（例如 `"cat"` 匹配不到 `"category"`，`"中文搜"` 匹配不到 `"中文搜索"`），会漏结果。
> 字符三元组倒排索引保证：只要文件里包含某子串，就必然包含该子串的全部三元组，
> 因此候选集是超集，逐行精匹配后 100% 正确，同时对大目录远快于全量扫描。

## 功能

- 精确匹配（可选区分大小写）
- 正则匹配（Rust `regex` 语法）
- 模糊匹配（子序列评分，适合记不清完整词）
- 文件名匹配（按路径/文件名搜索）
- 命中高亮：**结果列表**按行高亮 + **预览内**整篇渲染后高亮（不破坏 HTML 标签）
- Markdown 预览（点击结果定位到对应行）
- 搜索历史（自动记录、点击复用、可清空；持久化在 `%APPDATA%\com.mdsearch.app\settings.json`）
- 自定义排除目录（弹窗编辑目录名列表，持久化，保存后自动重新扫描）
- 跨文件替换（精确 / 正则，支持正则捕获组；先预览后应用；应用前自动备份为 `原名.mdsearch.bak`）
- 导出结果（CSV / JSON / Markdown 三种格式，弹出系统保存对话框）
- 打开文件（系统默认程序）
- 选择其他文件夹 / 重新扫描
- 自动跳过 `.git`、`node_modules`、`target`、`dist` 等目录（可在「排除目录」里增删）
- 编码自动识别 UTF-8 / GBK(GB18030)

## 在本机构建（Windows，仅需一次装环境）

### 前置依赖

1. **Rust**（stable，MSVC toolchain）：https://rustup.rs
2. **C 编译器（重要）**：本项目用 `rusqlite` 的 `bundled` 特性**从源码编译 SQLite**，
   因此需要 C 编译环境。安装 **Visual Studio 生成工具（Build Tools）** 并勾选
   「使用 C++ 的桌面开发」（含 MSVC）。
   - 快速安装：在管理员 PowerShell 执行
     `winget install Microsoft.VisualStudio.2022.BuildTools --override "--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"`
   - 如果你不想装 C 编译器，可把 `Cargo.toml` 里 `rusqlite` 改为不 bundled 的方案（见下方「备选」），
     但 Windows 上链接系统 SQLite 通常更麻烦，**推荐直接装 Build Tools**。
3. **WebView2 运行时**：https://developer.microsoft.com/microsoft-edge/webview2/
   （Win10 / Win11 通常已自带；Tauri 构建时会按需下载 WebView2 SDK，需联网）
4. **Node.js 18+**：https://nodejs.org

### 构建

```bat
cd mdsearch
npm install
npm run tauri build
```

### 产物

- **单文件 exe**：`src-tauri/target/release/mdsearch.exe`
- 安装包（可选）：`src-tauri/target/release/bundle/nsis/MarkdownSearch_0.1.0_x64-setup.exe`

> 真正的单文件就是 `mdsearch.exe` 本身（前端资源已编译进二进制）。
> 把它放进任意含有 Markdown 的文件夹，双击即可，程序会自动索引该目录及所有子目录。

## 开发模式

```bat
cd mdsearch
npm install
npm run tauri dev
```

## 目录结构

```
mdsearch/
├─ package.json / vite.config.js / index.html   # 前端工程
├─ src/
│  ├─ main.js        # UI 逻辑：搜索、结果、预览高亮、历史、排除、替换、导出
│  └─ style.css      # 浅色主题样式
├─ src-tauri/
│  ├─ Cargo.toml     # Rust 依赖（含 rusqlite bundled）
│  ├─ tauri.conf.json
│  ├─ capabilities/default.json   # 权限（core + dialog）
│  ├─ icons/         # 应用图标（已生成）
│  └─ src/
│     ├─ main.rs
│     ├─ lib.rs       # 注册命令、加载插件
│     ├─ state.rs     # 共享状态（SQLite 连接 + 扫描标志 + 根目录）
│     ├─ scanner.rs   # 文件识别 + 编码识别 + 排除判定
│     ├─ index.rs     # SQLite trigram 倒排索引 / 候选收窄 / 重索引
│     ├─ searcher.rs  # 四种搜索模式 + 命中区间
│     └─ commands.rs  # Tauri 命令入口（scan/search/replace/export…）
└─ tools/gen_icons.py  # 图标生成脚本（纯 Python）
```

## 使用提示

- **跨文件替换**：在弹窗里填「查找 / 替换为」，选精确或正则（正则替换支持 `$1` 捕获组）。
  先点「预览」看影响范围，再点「应用替换」。每个被改文件会在同目录生成 `<原名>.mdsearch.bak` 备份。
- **导出**：点「导出」选 CSV / JSON / Markdown，会弹出系统保存框，写出当前搜索结果。
- **排除目录**：点「排除目录」按行填目录名（basename 匹配），保存后自动重新扫描。

## 备选：不想编译 SQLite（无 C 编译器）

把 `src-tauri/Cargo.toml` 中的

```toml
rusqlite = { version = "0.31", features = ["bundled"] }
```

改为不带 `bundled`（需系统已提供 `sqlite3.dll` 且能被找到，Windows 上较麻烦，不推荐）：

```toml
rusqlite = { version = "0.31" }
```

更稳妥的替代是直接保留 `bundled` 并安装 VS Build Tools（见上）。

## 说明

- 当前仓库的 Rust 部分**未在沙箱内编译**（沙箱为 Linux 且无 Rust/WebView2，无法产出 Windows exe）。
  请在本机 Windows 上按上面步骤构建；构建时若报权限/依赖问题，先执行 `cargo update` 再试。
- `npm install` 报告的依赖告警来自 Vite/esbuild 的**开发服务器**相关 advisory，不影响最终打包产物，可忽略。
