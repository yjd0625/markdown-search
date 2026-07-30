use std::sync::Mutex;

use rusqlite::Connection;

/// 应用共享状态。
/// 文件内容不再常驻 Rust 内存（大目录会爆内存），而是存入 SQLite 内存库：
/// - `files` 普通表：id / path / name / content（供逐行精匹配）
/// - `trigrams` 字符三元组倒排索引（tri, doc_id）：供快速收窄候选文件
/// 搜索时先用 trigram 索引拿到候选文件（保证超集），再在 Rust 里逐行做精确/正则/模糊精匹配，
/// 既保证结果完全一致，又让大目录搜索从「扫全部文件」变成「只扫命中候选」。
#[derive(Default)]
pub struct AppState {
    pub db: Mutex<Option<Connection>>,
    pub scanning: Mutex<bool>,
    pub root: Mutex<String>,
}
