use std::path::Path;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::Manager;

use crate::index;
use crate::scanner;
use crate::searcher;
use crate::state::AppState;

/// 持久化设置：自定义排除目录 + 搜索历史。
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub excludes: Vec<String>,
    pub history: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplaceFileInfo {
    pub path: String,
    pub replacements: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplaceResult {
    pub files: Vec<ReplaceFileInfo>,
    pub total_replacements: usize,
    pub dry_run: bool,
}

// ---------- 设置持久化 ----------

fn settings_path(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|p| p.join("settings.json"))
}

fn load_settings(app: &tauri::AppHandle) -> Settings {
    if let Some(p) = settings_path(app) {
        if let Ok(s) = std::fs::read_to_string(&p) {
            if let Ok(s) = serde_json::from_str::<Settings>(&s) {
                return s;
            }
        }
    }
    Settings::default()
}

fn save_settings(app: &tauri::AppHandle, s: &Settings) {
    if let Some(p) = settings_path(app) {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(j) = serde_json::to_string_pretty(s) {
            let _ = std::fs::write(&p, j);
        }
    }
}

// ---------- 命令 ----------

/// 扫描指定目录（exe 所在目录或用户选择的目录），建立 SQLite trigram 倒排索引。
#[tauri::command]
pub fn scan(
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
    root: String,
    excludes: Vec<String>,
) -> Result<scanner::ScanSummary, String> {
    if let Ok(mut g) = state.scanning.lock() {
        *g = true;
    }
    let conn = index::open_db();
    let summary = index::build_index(&conn, &root, &excludes, &app, state.inner());
    if let Ok(mut guard) = state.db.lock() {
        *guard = Some(conn);
    }
    if let Ok(mut guard) = state.root.lock() {
        *guard = root;
    }
    if let Ok(mut guard) = state.scanning.lock() {
        *guard = false;
    }
    summary
}

/// 在已索引内容中搜索。
#[tauri::command]
pub fn search(
    state: tauri::State<AppState>,
    query: String,
    mode: String,
    case_sensitive: bool,
    max_hits: usize,
) -> Result<searcher::SearchResult, String> {
    let guard = state.db.lock().map_err(|_| "索引锁损坏".to_string())?;
    let conn = guard.as_ref().ok_or("尚未建立索引，请先扫描")?;
    searcher::search(conn, &query, &mode, case_sensitive, max_hits)
}

/// 读取文件最新内容（直接读磁盘，保证预览为当前文件）。
#[tauri::command]
pub fn get_file(path: String) -> Result<String, String> {
    let bytes = std::fs::read(&path).map_err(|e| format!("读取失败: {}", e))?;
    Ok(scanner::decode_bytes(&bytes))
}

/// 用系统默认程序打开文件。
#[tauri::command]
pub fn open_file(path: String) -> Result<(), String> {
    if !Path::new(&path).exists() {
        return Err(format!("文件不存在: {}", path));
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/c", "start", "", &path])
            .spawn()
            .map_err(|e| format!("打开失败: {}", e))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&path)
            .spawn()
            .map_err(|e| format!("打开失败: {}", e))?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(&path)
            .spawn()
            .map_err(|e| format!("打开失败: {}", e))?;
    }
    Ok(())
}

/// 返回 exe 所在目录，作为默认扫描根目录。
#[tauri::command]
pub fn get_default_root() -> String {
    // AppImage 下 current_exe() 指向挂载目录内的包装路径，
    // 应改用 APPIMAGE 环境变量指向用户实际放置的 AppImage 文件位置。
    if let Ok(appimage) = std::env::var("APPIMAGE") {
        if let Some(parent) = Path::new(&appimage).parent() {
            return parent.to_string_lossy().into_owned();
        }
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_string_lossy().into_owned()))
        .unwrap_or_else(|| ".".to_string())
}

/// 读取持久化设置（排除目录 + 搜索历史）。
#[tauri::command]
pub fn get_settings(app: tauri::AppHandle) -> Settings {
    load_settings(&app)
}

/// 保存自定义排除目录（basename 列表），返回最新设置。
#[tauri::command]
pub fn set_excludes(app: tauri::AppHandle, excludes: Vec<String>) -> Settings {
    let mut s = load_settings(&app);
    s.excludes = excludes
        .into_iter()
        .map(|e| e.trim().to_string())
        .filter(|e| !e.is_empty())
        .collect();
    save_settings(&app, &s);
    s
}

/// 记录一条搜索历史（去重、置顶、最多保留 50 条），返回最新历史。
#[tauri::command]
pub fn add_history(app: tauri::AppHandle, query: String) -> Vec<String> {
    let q = query.trim().to_string();
    if q.is_empty() {
        return load_settings(&app).history;
    }
    let mut s = load_settings(&app);
    s.history.retain(|h| h != &q);
    s.history.insert(0, q);
    if s.history.len() > 50 {
        s.history.truncate(50);
    }
    save_settings(&app, &s);
    s.history
}

/// 清空搜索历史，返回最新设置。
#[tauri::command]
pub fn clear_history(app: tauri::AppHandle) -> Settings {
    let mut s = load_settings(&app);
    s.history.clear();
    save_settings(&app, &s);
    s
}

/// 执行跨文件替换。dry_run=true 仅统计不写盘；false 写入并备份原文件。
/// paths 为 None 时作用于全部已索引文件。
#[tauri::command]
pub fn replace(
    state: tauri::State<AppState>,
    query: String,
    replacement: String,
    mode: String,
    case_sensitive: bool,
    dry_run: bool,
    paths: Option<Vec<String>>,
) -> Result<ReplaceResult, String> {
    let guard = state.db.lock().map_err(|_| "索引锁损坏".to_string())?;
    let conn = guard
        .as_ref()
        .ok_or("尚未建立索引，请先扫描".to_string())?;

    let targets: Vec<String> = match &paths {
        Some(ps) => ps.clone(),
        None => {
            let mut v = Vec::new();
            if let Ok(mut stmt) = conn.prepare("SELECT path FROM files") {
                if let Ok(rows) = stmt.query_map((), |r| r.get::<_, String>(0)) {
                    for r in rows.flatten() {
                        v.push(r);
                    }
                }
            }
            v
        }
    };

    let re = if mode == "regex" {
        Some(
            regex::Regex::new(&query).map_err(|e| format!("正则错误: {}", e))?,
        )
    } else {
        None
    };

    let mut infos: Vec<ReplaceFileInfo> = Vec::new();
    let mut total = 0usize;

    for path in targets {
        let bytes = std::fs::read(&path).map_err(|e| format!("读取 {} 失败: {}", path, e))?;
        let content = scanner::decode_bytes(&bytes);
        let (new_content, count) =
            apply_replace(&content, &query, &replacement, &re, &mode, case_sensitive);
        if count > 0 {
            if !dry_run {
                // 备份原文件（原始字节）为 <名>.mdsearch.bak
                let bak = format!("{}.mdsearch.bak", path);
                let _ = std::fs::write(&bak, &bytes);
                std::fs::write(&path, new_content.as_bytes())
                    .map_err(|e| format!("写入 {} 失败: {}", path, e))?;
            }
            total += count;
            infos.push(ReplaceFileInfo {
                path,
                replacements: count,
            });
        }
    }

    if !dry_run {
        let mod_paths: Vec<String> = infos.iter().map(|i| i.path.clone()).collect();
        index::reindex_files(conn, &mod_paths);
    }

    Ok(ReplaceResult {
        files: infos,
        total_replacements: total,
        dry_run,
    })
}

/// 文本替换（精确/模糊：按子串；正则：按正则并支持捕获组）。
fn apply_replace(
    content: &str,
    query: &str,
    replacement: &str,
    re: &Option<regex::Regex>,
    mode: &str,
    case_sensitive: bool,
) -> (String, usize) {
    match mode {
        "regex" => {
            if let Some(r) = re {
                let count = r.find_iter(content).count();
                let new = r.replace_all(content, replacement).to_string();
                (new, count)
            } else {
                (content.to_string(), 0)
            }
        }
        "exact" | "fuzzy" => {
            if query.is_empty() {
                return (content.to_string(), 0);
            }
            if case_sensitive {
                let count = content.matches(query).count();
                (content.replace(query, replacement), count)
            } else {
                let lower = content.to_lowercase();
                let q = query.to_lowercase();
                let mut new = String::with_capacity(content.len());
                let mut count = 0;
                let mut i = 0;
                while let Some(pos) = lower[i..].find(&q) {
                    let abs = i + pos;
                    new.push_str(&content[i..abs]);
                    new.push_str(replacement);
                    i = abs + q.len();
                    count += 1;
                }
                new.push_str(&content[i..]);
                (new, count)
            }
        }
        _ => (content.to_string(), 0),
    }
}

/// 导出结果时写文本文件（CSV/JSON/Markdown 由前端组装好内容后传入）。
#[tauri::command]
pub fn write_text_file(path: String, content: String) -> Result<(), String> {
    std::fs::write(&path, content).map_err(|e| format!("写入失败: {}", e))
}
