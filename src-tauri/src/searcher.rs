use std::time::Instant;

use rusqlite::Connection;

use crate::index::{all_files, filename_search, get_content, trigram_candidates, trigram_candidates_regex};

/// 单条命中。
/// `ranges` 为 text 内的「字符索引」区间（UTF-16 BMP 下与 JS 字符串下标一致），
/// 供前端用 <mark> 高亮。模糊模式下每个区间长度为 1（单个匹配字符）。
#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub path: String,
    pub file_name: String,
    pub line: usize, // 1-based；文件名模式为 0
    pub text: String,
    pub ranges: Vec<(usize, usize)>,
    pub score: f64,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub hits: Vec<Hit>,
    pub truncated: bool,
    pub total: usize,
    pub elapsed_ms: u64,
}

fn file_name_of(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

/// 精确匹配：返回命中字符区间。
fn line_ranges_exact(line: &str, query: &str, case_sensitive: bool) -> Vec<(usize, usize)> {
    if query.is_empty() {
        return vec![];
    }
    let hay: Vec<char> = if case_sensitive {
        line.chars().collect()
    } else {
        line.chars().map(|c| c.to_ascii_lowercase()).collect()
    };
    let needle: Vec<char> = if case_sensitive {
        query.chars().collect()
    } else {
        query.chars().map(|c| c.to_ascii_lowercase()).collect()
    };
    let mut ranges = vec![];
    if needle.is_empty() {
        return ranges;
    }
    let mut start = 0;
    while start + needle.len() <= hay.len() {
        if &hay[start..start + needle.len()] == needle.as_slice() {
            ranges.push((start, start + needle.len()));
            start += needle.len().max(1);
        } else {
            start += 1;
        }
    }
    ranges
}

/// 正则匹配：把 byte 区间转换为字符区间。
fn line_ranges_regex(line: &str, re: &regex::Regex) -> Vec<(usize, usize)> {
    let mut ranges = vec![];
    for m in re.find_iter(line) {
        let s = line[..m.start()].chars().count();
        let e = line[..m.end()].chars().count();
        ranges.push((s, e));
    }
    ranges
}

/// 模糊匹配（子序列 + 简单评分），返回匹配字符下标与得分。
fn fuzzy_indices(text: &str, pattern: &str, case_sensitive: bool) -> Option<(Vec<usize>, f64)> {
    if pattern.is_empty() {
        return Some((vec![], 0.0));
    }
    let t: Vec<char> = text.chars().collect();
    let p: Vec<char> = pattern.chars().collect();
    let norm = |c: char| if case_sensitive { c } else { c.to_ascii_lowercase() };
    let mut ti = 0usize;
    let mut pi = 0usize;
    let mut last: isize = -2;
    let mut score = 0.0f64;
    let mut indices = Vec::new();
    while pi < p.len() {
        let pc = norm(p[pi]);
        let mut found: Option<usize> = None;
        for j in ti..t.len() {
            if norm(t[j]) == pc {
                found = Some(j);
                break;
            }
        }
        match found {
            Some(j) => {
                indices.push(j);
                if last == (j as isize - 1) {
                    score += 8.0; // 连续命中奖励
                } else {
                    score += 1.0;
                }
                if j == 0 || !t[j - 1].is_alphanumeric() {
                    score += 4.0; // 词首/边界奖励
                }
                last = j as isize;
                ti = j + 1;
                pi += 1;
            }
            None => return None,
        }
    }
    // 文本越短越优先
    score -= (t.len() as f64) * 0.05;
    Some((indices, score))
}

/// 在已建立索引（SQLite）的内容中执行搜索。
/// 先用 trigram 倒排索引拿到候选文件（精确/模糊/正则），文件名模式走 LIKE；
/// 没有可索引词元时回退为全量扫描。拿到候选后逐行做精匹配，
/// 保证结果与原逐文件扫描完全一致，但大目录只需处理候选文件。
pub fn search(
    conn: &Connection,
    query: &str,
    mode: &str,
    case_sensitive: bool,
    max_hits: usize,
) -> Result<SearchResult, String> {
    let start = Instant::now();
    let mut hits: Vec<Hit> = Vec::new();
    let mut truncated = false;

    if mode == "filename" {
        for fr in filename_search(conn, query, case_sensitive) {
            let name = fr.name.clone();
            let hay = if case_sensitive {
                fr.path.clone()
            } else {
                fr.path.to_lowercase()
            };
            let needle = if case_sensitive {
                query.to_string()
            } else {
                query.to_lowercase()
            };
            if let Some(pos) = hay.find(&needle) {
                let start_ch = fr.path[..pos].chars().count();
                let end_ch = fr.path[..pos + needle.len()].chars().count();
                hits.push(Hit {
                    path: fr.path.clone(),
                    file_name: name,
                    line: 0,
                    text: fr.path,
                    ranges: vec![(start_ch, end_ch)],
                    score: 0.0,
                });
                if hits.len() >= max_hits {
                    truncated = true;
                    break;
                }
            }
        }
    } else {
        // 正则模式：预编译一次
        let re = if mode == "regex" {
            Some(regex::Regex::new(query).map_err(|e| format!("正则错误: {}", e))?)
        } else {
            None
        };

        // 先用 trigram 倒排索引收窄候选（保证超集，结果经逐行精匹配后 100% 正确）；
        // 拿不到可索引三元组（如查询过短）则全量扫描
        let candidates = match mode {
            "regex" => trigram_candidates_regex(conn, query)
                .unwrap_or_else(|| all_files(conn).into_iter().map(|f| (f.id, f.path, f.name)).collect()),
            _ => trigram_candidates(conn, query)
                .unwrap_or_else(|| all_files(conn).into_iter().map(|f| (f.id, f.path, f.name)).collect()),
        };

        'outer: for (id, path, name) in candidates {
            let content = match get_content(conn, id) {
                Some(c) => c,
                None => continue,
            };
            for (idx, line) in content.lines().enumerate() {
                let (hit_ranges, score) = match mode {
                    "exact" => (line_ranges_exact(line, query, case_sensitive), 0.0),
                    "regex" => match &re {
                        Some(r) => (line_ranges_regex(line, r), 0.0),
                        None => (vec![], 0.0),
                    },
                    "fuzzy" => match fuzzy_indices(line, query, case_sensitive) {
                        Some((idxs, s)) if !idxs.is_empty() => {
                            (idxs.into_iter().map(|i| (i, i + 1)).collect(), s)
                        }
                        _ => (vec![], 0.0),
                    },
                    _ => (vec![], 0.0),
                };

                if !hit_ranges.is_empty() {
                    hits.push(Hit {
                        path: path.clone(),
                        file_name: name.clone(),
                        line: idx + 1,
                        text: line.to_string(),
                        ranges: hit_ranges,
                        score,
                    });
                    if hits.len() >= max_hits {
                        truncated = true;
                        break 'outer;
                    }
                }
            }
        }
    }

    if mode == "fuzzy" {
        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    if hits.len() > max_hits {
        hits.truncate(max_hits);
        truncated = true;
    }

    let total = hits.len();
    Ok(SearchResult {
        hits,
        truncated,
        total,
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}
