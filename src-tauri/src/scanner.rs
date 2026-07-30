use std::path::Path;

use encoding_rs::GB18030;

/// 扫描时默认跳过的目录名（缓存、依赖、构建产物等）。
const EXCLUDED_DIRS: &[&str] = &[
    ".git", "node_modules", "target", "dist", "build", ".output", ".next", ".svelte-kit",
    ".venv", "venv", "__pycache__", ".idea", ".vscode", "bin", "obj",
];

/// 视为 Markdown 的扩展名（小写）。
const MD_EXTS: &[&str] = &["md", "markdown", "mdown", "mkd"];

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    pub file_count: usize,
    pub total_bytes: u64,
    pub root: String,
    pub elapsed_ms: u64,
}

pub fn is_markdown(path: &Path) -> bool {
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => MD_EXTS.contains(&ext.to_lowercase().as_str()),
        None => false,
    }
}

/// 是否跳过某个目录（basename 命中默认名单或用户自定义名单）。
pub fn should_skip(dir_name: &str, excludes: &[String]) -> bool {
    EXCLUDED_DIRS.contains(&dir_name) || excludes.iter().any(|e| e == dir_name)
}

/// 把字节解码为 String：优先 UTF-8，失败则回退 GB18030（兼容 GBK）。
pub fn decode_bytes(bytes: &[u8]) -> String {
    match String::from_utf8(bytes.to_vec()) {
        Ok(s) => s,
        Err(_) => {
            let (cow, _, _) = GB18030.decode(bytes);
            cow.into_owned()
        }
    }
}
