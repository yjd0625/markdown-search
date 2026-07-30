use std::collections::HashSet;
use std::path::Path;
use std::time::Instant;

use rusqlite::{params, Connection};
use tauri::Emitter;
use walkdir::WalkDir;

use crate::scanner::{decode_bytes, is_markdown, should_skip};
use crate::state::AppState;

/// 单条文件记录（来自 files 表）。
pub struct FileRecord {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub content: String,
}

/// 创建内存数据库并建表：
/// - files：普通表，存 id/path/name/content（供逐行精匹配）
/// - trigrams：字符三元组倒排索引（tri, doc_id），用于快速收窄「可能包含子串」的候选文件
///
/// 为什么用 trigram 而不是 FTS5：
/// FTS5 基于「词元(token)」，只能匹配整词，无法做子串/中文子串匹配
/// （例如 "cat" 匹配不到 "category"，"中文搜" 匹配不到 "中文搜索"），会漏结果。
/// 字符三元组倒排索引则保证——只要文件里包含某子串，就必然包含该子串的全部三元组，
/// 因此候选集是「超集」，再在 Rust 里逐行做精确/正则/模糊精匹配即可 100% 正确，
/// 同时把大目录搜索从「扫全部文件」降到「只扫候选文件」。
pub fn open_db() -> Connection {
    let conn = Connection::open_in_memory().expect("内存数据库创建失败");
    conn.execute_batch(
        "CREATE TABLE files(id INTEGER PRIMARY KEY, path TEXT UNIQUE, name TEXT, content TEXT);
         CREATE INDEX idx_files_name ON files(name);
         CREATE TABLE trigrams(tri TEXT, doc_id INTEGER);
         CREATE INDEX idx_tri ON trigrams(tri);",
    )
    .expect("建表失败");
    conn
}

/// 递归扫描 root，读取所有 Markdown 文件内容写入内存库并建立 trigram 倒排索引。
/// 用户自定义排除目录（basename）通过 `excludes` 传入。
/// 过程中通过 `scan-progress` 事件汇报进度。
pub fn build_index(
    conn: &Connection,
    root: &str,
    excludes: &[String],
    app: &tauri::AppHandle,
    _state: &AppState,
) -> Result<crate::scanner::ScanSummary, String> {
    let start = Instant::now();
    let root_path = Path::new(root);
    if !root_path.exists() {
        return Err(format!("目录不存在: {}", root));
    }

    // 清空旧数据
    conn.execute_batch("DELETE FROM files; DELETE FROM trigrams;")
        .map_err(|e| e.to_string())?;

    let mut insert_file = conn
        .prepare("INSERT INTO files(path, name, content) VALUES(?, ?, ?)")
        .map_err(|e| e.to_string())?;
    let mut insert_tri = conn
        .prepare("INSERT INTO trigrams(tri, doc_id) VALUES(?, ?)")
        .map_err(|e| e.to_string())?;

    let mut total_bytes: u64 = 0;
    let mut file_count: usize = 0;

    conn.execute_batch("BEGIN").map_err(|e| e.to_string())?;
    for entry in WalkDir::new(root_path)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            if e.file_type().is_dir() {
                if let Some(name) = e.file_name().to_str() {
                    return !should_skip(name, excludes);
                }
            }
            true
        })
    {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !is_markdown(path) {
            continue;
        }

        let path_str = path.to_string_lossy().replace('\\', "/");
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let content = match std::fs::read(path) {
            Ok(bytes) => {
                total_bytes += bytes.len() as u64;
                decode_bytes(&bytes)
            }
            Err(_) => continue,
        };

        let res = insert_file.execute([&path_str, &name, &content]);
        if let Ok(_) = res {
            let id = conn.last_insert_rowid();
            let tris = unique_trigrams(&content);
            for t in &tris {
                let _ = insert_tri.execute(params![t, id]);
            }
            file_count += 1;
        }

        if file_count % 50 == 0 {
            let _ = app.emit(
                "scan-progress",
                serde_json::json!({ "scanned": file_count, "totalBytes": total_bytes }),
            );
        }
    }
    conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;

    Ok(crate::scanner::ScanSummary {
        file_count,
        total_bytes,
        root: root.to_string(),
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}

/// 计算字符串的「去重字符三元组」。长度不足 3 时返回空（无法用于收窄）。
/// 按字符（而非字节）切分，对中文等多字节字符同样正确。
pub fn unique_trigrams(s: &str) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() < 3 {
        return vec![];
    }
    let mut set = HashSet::new();
    for i in 0..chars.len() - 2 {
        set.insert(chars[i..i + 3].iter().collect::<String>());
    }
    set.into_iter().collect()
}

/// 从正则里抽取字面词元（\w+ 段），其余元字符忽略。
fn word_tokens_of(regex_query: &str) -> Vec<String> {
    let re = match regex::Regex::new(r"[A-Za-z0-9_]+") {
        Ok(r) => r,
        Err(_) => return vec![],
    };
    re.find_iter(regex_query)
        .map(|m| m.as_str().to_string())
        .collect()
}

/// 给定一组三元组，返回「同时包含全部三元组」的文档 id 集合（候选超集）。
/// 三元组为空时返回 None（调用方应回退为全量扫描）。
fn candidate_ids(conn: &Connection, tris: &[String]) -> Option<HashSet<i64>> {
    let k = tris.len();
    if k == 0 {
        return None;
    }
    let placeholders = vec!["?"; k].join(",");
    let sql = format!(
        "SELECT doc_id FROM trigrams WHERE tri IN ({}) GROUP BY doc_id HAVING COUNT(DISTINCT tri) = ?",
        placeholders
    );
    let mut params: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(k + 1);
    for t in tris {
        params.push(t);
    }
    let k_val: i64 = k as i64;
    params.push(&k_val);

    let mut set = HashSet::new();
    if let Ok(mut stmt) = conn.prepare(&sql) {
        if let Ok(rows) = stmt.query_map(params.as_slice(), |r| r.get::<_, i64>(0)) {
            for r in rows.flatten() {
                set.insert(r);
            }
        }
    }
    Some(set)
}

/// 根据一组文档 id 取回 (id, path, name)。
fn fetch_files(conn: &Connection, ids: &HashSet<i64>) -> Vec<(i64, String, String)> {
    let mut out = Vec::new();
    for id in ids {
        if let Ok(row) = conn.query_row(
            "SELECT id, path, name FROM files WHERE id = ?",
            [id],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
        ) {
            out.push(row);
        }
    }
    out
}

/// 精确/模糊：用整条查询的三元组收窄候选文件。
pub fn trigram_candidates(conn: &Connection, query: &str) -> Option<Vec<(i64, String, String)>> {
    let tris = unique_trigrams(query);
    let ids = candidate_ids(conn, &tris)?;
    Some(fetch_files(conn, &ids))
}

/// 正则：从字面词元里分别收窄再取并集（任一词元命中即可，保证超集正确）。
pub fn trigram_candidates_regex(
    conn: &Connection,
    query: &str,
) -> Option<Vec<(i64, String, String)>> {
    let words = word_tokens_of(query);
    let mut all_ids: HashSet<i64> = HashSet::new();
    let mut any = false;
    for w in &words {
        let tris = unique_trigrams(w);
        if !tris.is_empty() {
            if let Some(ids) = candidate_ids(conn, &tris) {
                all_ids.extend(ids);
                any = true;
            }
        }
    }
    if !any {
        return None;
    }
    Some(fetch_files(conn, &all_ids))
}

/// 取出单个文件内容（按 id）。
pub fn get_content(conn: &Connection, id: i64) -> Option<String> {
    conn.query_row("SELECT content FROM files WHERE id = ?", [id], |r| {
        r.get::<_, String>(0)
    })
    .ok()
}

/// 全量文件列表（回退扫描用）。
pub fn all_files(conn: &Connection) -> Vec<FileRecord> {
    let mut out = Vec::new();
    if let Ok(mut stmt) = conn.prepare("SELECT id, path, name, content FROM files") {
        if let Ok(rows) = stmt.query_map((), |r| {
            Ok(FileRecord {
                id: r.get(0)?,
                path: r.get(1)?,
                name: r.get(2)?,
                content: r.get(3)?,
            })
        }) {
            for r in rows.flatten() {
                out.push(r);
            }
        }
    }
    out
}

/// 文件名/路径匹配（LIKE），大小写可选。
pub fn filename_search(conn: &Connection, query: &str, case_sensitive: bool) -> Vec<FileRecord> {
    let (sql, arg) = if case_sensitive {
        (
            "SELECT id, path, name, content FROM files WHERE path LIKE ? OR name LIKE ?",
            format!("%{}%", query),
        )
    } else {
        (
            "SELECT id, path, name, content FROM files WHERE lower(path) LIKE ? OR lower(name) LIKE ?",
            format!("%{}%", query.to_lowercase()),
        )
    };
    let mut out = Vec::new();
    if let Ok(mut stmt) = conn.prepare(sql) {
        if let Ok(rows) = stmt.query_map([arg.clone(), arg], |r| {
            Ok(FileRecord {
                id: r.get(0)?,
                path: r.get(1)?,
                name: r.get(2)?,
                content: r.get(3)?,
            })
        }) {
            for r in rows.flatten() {
                out.push(r);
            }
        }
    }
    out
}

/// 替换后重新索引指定文件（读取磁盘最新内容，更新 files 内容与 trigram 索引）。
pub fn reindex_files(conn: &Connection, paths: &[String]) {
    for p in paths {
        if let Ok(bytes) = std::fs::read(p) {
            let content = decode_bytes(&bytes);
            if let Ok(id) = conn.query_row(
                "SELECT id FROM files WHERE path = ?",
                [p],
                |r| r.get::<_, i64>(0),
            ) {
                let _ = conn.execute("UPDATE files SET content = ? WHERE id = ?", params![&content, id]);
                let _ = conn.execute("DELETE FROM trigrams WHERE doc_id = ?", [id]);
                let tris = unique_trigrams(&content);
                for t in &tris {
                    let _ = conn.execute("INSERT INTO trigrams(tri, doc_id) VALUES(?, ?)", params![t, id]);
                }
            }
        }
    }
}
