import './style.css';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open, save } from '@tauri-apps/plugin-dialog';
import { marked } from 'marked';

const $ = (id) => document.getElementById(id);

const rootInput = $('rootInput');
const pickBtn = $('pickBtn');
const rescanBtn = $('rescanBtn');
const scanStatus = $('scanStatus');
const queryInput = $('queryInput');
const historyData = $('historyData');
const modeSelect = $('modeSelect');
const caseChk = $('caseChk');
const resultStatus = $('resultStatus');
const resultsEl = $('results');
const previewEl = $('preview');
const previewTitle = $('previewTitle');
const openBtn = $('openBtn');

// 新增 UI
const historyBtn = $('historyBtn');
const historyPanel = $('historyPanel');
const historyList = $('historyList');
const historyClear = $('historyClear');
const excludeBtn = $('excludeBtn');
const excludeModal = $('excludeModal');
const excludeInput = $('excludeInput');
const excludeCancel = $('excludeCancel');
const excludeSave = $('excludeSave');
const replaceBtn = $('replaceBtn');
const replaceModal = $('replaceModal');
const repQuery = $('repQuery');
const repReplace = $('repReplace');
const repMode = $('repMode');
const repCase = $('repCase');
const repPreviewBtn = $('repPreviewBtn');
const repApplyBtn = $('repApplyBtn');
const repCancel = $('repCancel');
const repPreview = $('repPreview');
const exportBtn = $('exportBtn');
const exportMenu = $('exportMenu');
const splitter = $('splitter');
const mainEl = document.querySelector('.main');

let currentRoot = '';
let selectedPath = '';
let currentExcludes = [];
let history = [];
let lastResults = null;
let lastQuery = '';
let lastMode = 'exact';
let lastCase = false;

marked.setOptions({ breaks: true, gfm: true });

function escapeHtml(s) {
  return String(s).replace(/[&<>"]/g, (c) => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;',
  }[c]));
}

// ---------- 结果列表高亮（按区间） ----------
function highlight(text, ranges) {
  if (!ranges || !ranges.length) return escapeHtml(text);
  const sorted = [...ranges].sort((a, b) => a[0] - b[0]);
  let out = '';
  let i = 0;
  for (const [s, e] of sorted) {
    if (s < 0 || e > text.length || s > e) continue;
    out += escapeHtml(text.slice(i, s));
    out += '<mark>' + escapeHtml(text.slice(s, e)) + '</mark>';
    i = e;
  }
  out += escapeHtml(text.slice(i));
  return out;
}

// ---------- 预览内高亮（遍历文本节点，避免破坏 HTML 标签） ----------
function exactRanges(text, query, cs) {
  const ranges = [];
  if (!query) return ranges;
  if (cs) {
    let i = 0;
    while ((i = text.indexOf(query, i)) !== -1) { ranges.push([i, i + query.length]); i += query.length; }
  } else {
    const low = text.toLowerCase();
    const q = query.toLowerCase();
    let i = 0;
    while ((i = low.indexOf(q, i)) !== -1) { ranges.push([i, i + q.length]); i += q.length; }
  }
  return ranges;
}
function regexRanges(text, re) {
  const ranges = [];
  let m;
  re.lastIndex = 0;
  while ((m = re.exec(text)) !== null) {
    if (m[0].length === 0) { re.lastIndex++; continue; }
    ranges.push([m.index, m.index + m[0].length]);
  }
  return ranges;
}
function highlightPreview(query, mode, cs) {
  if (mode === 'filename') return;
  const full = previewEl.textContent;
  let ranges = [];
  if (mode === 'exact' || mode === 'fuzzy') {
    ranges = exactRanges(full, query, cs);
  } else if (mode === 'regex') {
    try { const re = new RegExp(query, cs ? 'g' : 'gi'); ranges = regexRanges(full, re); } catch (e) { ranges = []; }
  }
  if (!ranges.length) return;
  const walker = document.createTreeWalker(previewEl, NodeFilter.SHOW_TEXT, null);
  const nodes = [];
  let n;
  while ((n = walker.nextNode())) nodes.push(n);
  let offset = 0;
  for (const node of nodes) {
    const len = node.nodeValue.length;
    const sub = ranges
      .filter(([s, e]) => e > offset && s < offset + len)
      .map(([s, e]) => [Math.max(s, offset) - offset, Math.min(e, offset + len) - offset]);
    if (sub.length) {
      const frag = document.createDocumentFragment();
      let i = 0;
      for (const [s, e] of sub) {
        if (s > i) frag.appendChild(document.createTextNode(node.nodeValue.slice(i, s)));
        const mk = document.createElement('mark');
        mk.textContent = node.nodeValue.slice(s, e);
        frag.appendChild(mk);
        i = e;
      }
      if (i < len) frag.appendChild(document.createTextNode(node.nodeValue.slice(i)));
      node.parentNode.replaceChild(frag, node);
    }
    offset += len;
  }
}

// ---------- 扫描 ----------
async function doScan(root, excludes) {
  if (!root) return;
  currentRoot = root;
  rootInput.value = root;
  scanStatus.textContent = '扫描中…';
  rescanBtn.disabled = true;
  try {
    const summary = await invoke('scan', { root, excludes: excludes || [] });
    scanStatus.textContent =
      `已索引 ${summary.fileCount} 个文件（${(summary.totalBytes / 1024).toFixed(0)} KB，用时 ${summary.elapsedMs} ms）`;
  } catch (e) {
    scanStatus.textContent = '扫描失败: ' + e;
  } finally {
    rescanBtn.disabled = false;
  }
}

// ---------- 搜索 ----------
let searchTimer = null;
async function doSearch() {
  const query = queryInput.value.trim();
  if (!query) {
    resultsEl.innerHTML = '<div class="empty">输入关键词开始搜索</div>';
    resultStatus.textContent = '';
    lastResults = null;
    return;
  }
  lastQuery = query;
  lastMode = modeSelect.value;
  lastCase = caseChk.checked;
  try {
    const res = await invoke('search', {
      query,
      mode: lastMode,
      caseSensitive: lastCase,
      maxHits: 2000,
    });
    lastResults = res;
    renderResults(res);
  } catch (e) {
    resultStatus.textContent = '搜索错误: ' + e;
  }
}

function groupHits(hits) {
  const groups = new Map();
  for (const h of hits) {
    if (!groups.has(h.path)) groups.set(h.path, []);
    groups.get(h.path).push(h);
  }
  return groups;
}

function renderResults(res) {
  resultStatus.textContent =
    `命中 ${res.hits.length} 处${res.truncated ? '（已截断，前 2000）' : ''} · 用时 ${res.elapsedMs} ms`;
  if (!res.hits.length) {
    resultsEl.innerHTML = '<div class="empty">无匹配结果</div>';
    return;
  }
  const groups = groupHits(res.hits);
  let html = '';
  for (const [path, hits] of groups) {
    const fname = hits[0].fileName;
    html += `<div class="file-group">`;
    html += `<div class="file-head" title="${escapeHtml(path)}">${escapeHtml(fname)} <span class="file-path">${escapeHtml(path)}</span></div>`;
    hits.forEach((h, fileIdx) => {
      const lineLabel = h.line > 0 ? `L${h.line}` : '文件';
      html += `<div class="hit" data-path="${escapeHtml(path)}" data-line="${h.line}" data-hit-index="${fileIdx}">`;
      html += `<span class="hit-line">${lineLabel}</span>`;
      html += `<span class="hit-text">${highlight(h.text, h.ranges)}</span>`;
      html += `</div>`;
    });
    html += `</div>`;
  }
  resultsEl.innerHTML = html;

  resultsEl.querySelectorAll('.hit').forEach((el) => {
    el.addEventListener('click', () =>
      onHitClick(el.dataset.path, parseInt(el.dataset.line, 10), parseInt(el.dataset.hitIndex, 10) || 0)
    );
  });
}

async function onHitClick(path, line, hitIndex = 0) {
  selectedPath = path;
  openBtn.disabled = false;
  previewTitle.textContent = path;
  try {
    const content = await invoke('get_file', { path });
    previewEl.innerHTML = marked.parse(content);
    highlightPreview(lastQuery, lastMode, lastCase);
    scrollToHit(hitIndex);
  } catch (e) {
    previewEl.innerHTML = '<div class="empty">无法读取文件: ' + escapeHtml(String(e)) + '</div>';
  }
}

// 将右侧预览滚动到指定序号的高亮，使与左侧点中的命中精确对齐并居中。
// 用 getBoundingClientRect 手动计算偏移、明确滚动 #preview 容器，
// 不依赖 scrollIntoView（WebView2 行为不可靠，且可能只滚到第一个 mark）。
function scrollToHit(hitIndex) {
  const marks = previewEl.querySelectorAll('mark');
  const target = marks[hitIndex] || marks[0];
  if (!target) {
    previewEl.scrollTop = 0;
    return;
  }
  const paneRect = previewEl.getBoundingClientRect();
  const markRect = target.getBoundingClientRect();
  const offsetWithin = markRect.top - paneRect.top + previewEl.scrollTop;
  const desired = offsetWithin - previewEl.clientHeight / 2 + target.offsetHeight / 2;
  previewEl.scrollTop = Math.max(0, desired);
}

// ---------- 搜索历史 ----------
function populateDatalist() {
  historyData.innerHTML = '';
  for (const q of history) {
    const opt = document.createElement('option');
    opt.value = q;
    historyData.appendChild(opt);
  }
}
function renderHistoryPanel() {
  if (!history.length) {
    historyList.innerHTML = '<div class="history-empty">暂无搜索历史</div>';
    return;
  }
  historyList.innerHTML = '';
  for (const q of history) {
    const item = document.createElement('div');
    item.className = 'history-item';
    item.textContent = q;
    item.addEventListener('click', () => {
      queryInput.value = q;
      hide(historyPanel);
      doSearch();
      recordHistory(q);
    });
    historyList.appendChild(item);
  }
}
async function recordHistory(query) {
  const q = (query || '').trim();
  if (!q) return;
  try {
    history = await invoke('add_history', { query: q });
    populateDatalist();
  } catch (e) { /* 忽略持久化失败 */ }
}

// ---------- 排除目录 ----------
function openExcludeModal() {
  excludeInput.value = currentExcludes.join('\n');
  show(excludeModal);
}
async function saveExcludes() {
  const lines = excludeInput.value.split('\n').map((s) => s.trim()).filter(Boolean);
  currentExcludes = [...new Set(lines)];
  try {
    const s = await invoke('set_excludes', { excludes: currentExcludes });
    history = s.history;
    currentExcludes = s.excludes;
  } catch (e) { /* 忽略 */ }
  hide(excludeModal);
  await doScan(currentRoot, currentExcludes);
  doSearch();
}

// ---------- 跨文件替换 ----------
async function previewReplace() {
  const query = repQuery.value;
  const replacement = repReplace.value;
  const mode = repMode.value;
  const cs = repCase.checked;
  if (!query) { alert('请填写查找内容'); return; }
  try {
    const res = await invoke('replace', {
      query, replacement, mode, caseSensitive: cs, dryRun: true, paths: null,
    });
    renderReplacePreview(res);
  } catch (e) {
    repPreview.innerHTML = `<div class="rep-summary empty">预览失败: ${escapeHtml(String(e))}</div>`;
  }
}
function renderReplacePreview(res) {
  if (!res.files.length) {
    repPreview.innerHTML = '<div class="rep-summary empty">没有文件需要替换</div>';
    repApplyBtn.disabled = true;
    return;
  }
  let html = `<div class="rep-summary">将修改 ${res.files.length} 个文件，共 ${res.totalReplacements} 处替换（仅预览，未写入）</div>`;
  for (const f of res.files) {
    const name = f.path.split('/').pop();
    html += `<div class="rep-file" title="${escapeHtml(f.path)}">${escapeHtml(name)}<span class="rep-count">${f.replacements} 处</span></div>`;
  }
  repPreview.innerHTML = html;
  repApplyBtn.disabled = false;
}
async function applyReplace() {
  const query = repQuery.value;
  const replacement = repReplace.value;
  const mode = repMode.value;
  const cs = repCase.checked;
  if (!query) return;
  if (!confirm('确认执行替换？将修改以上文件，并已自动备份原文件为 .mdsearch.bak。')) return;
  try {
    const res = await invoke('replace', {
      query, replacement, mode, caseSensitive: cs, dryRun: false, paths: null,
    });
    repApplyBtn.disabled = true;
    repPreview.innerHTML = `<div class="rep-summary">已完成：${res.files.length} 个文件，${res.totalReplacements} 处替换</div>`;
    await doScan(currentRoot, currentExcludes);
    doSearch();
  } catch (e) {
    alert('替换失败: ' + e);
  }
}

// ---------- 导出 ----------
function buildExport(fmt) {
  if (!lastResults || !lastResults.hits.length) return '';
  if (fmt === 'json') {
    return JSON.stringify(lastResults, null, 2);
  }
  const groups = groupHits(lastResults.hits);
  if (fmt === 'csv') {
    const rows = ['path,line,text'];
    for (const h of lastResults.hits) {
      const p = '"' + h.path.replace(/"/g, '""') + '"';
      const t = '"' + h.text.replace(/"/g, '""').replace(/\n/g, ' ') + '"';
      rows.push(`${p},${h.line},${t}`);
    }
    return rows.join('\n');
  }
  // markdown
  let md = `# Markdown 搜索结果\n\n`;
  md += `- 查询：${lastQuery}\n- 模式：${lastMode}\n- 区分大小写：${lastCase ? '是' : '否'}\n- 命中：${lastResults.hits.length} 处\n\n`;
  for (const [path, hits] of groups) {
    md += `## ${hits[0].fileName}\n\n\`${path}\`\n\n`;
    for (const h of hits) {
      md += `- L${h.line}: ${h.text.replace(/\n/g, ' ')}\n`;
    }
    md += '\n';
  }
  return md;
}
async function doExport(fmt) {
  const content = buildExport(fmt);
  if (!content) { alert('没有可导出的结果'); return; }
  const ext = fmt === 'json' ? 'json' : fmt;
  try {
    const out = await save({
      defaultPath: `mdsearch-results.${ext}`,
      filters: [{ name: fmt.toUpperCase(), extensions: [ext] }],
    });
    if (out) await invoke('write_text_file', { path: out, content });
  } catch (e) {
    alert('导出失败: ' + e);
  }
}

// ---------- 小工具 ----------
function show(el) { el.classList.remove('hidden'); }
function hide(el) { el.classList.add('hidden'); }

// ---------- 左右拖拽分隔条 ----------
let splitDragging = false;
splitter.addEventListener('mousedown', (e) => {
  splitDragging = true;
  splitter.classList.add('dragging');
  document.body.style.cursor = 'col-resize';
  document.body.style.userSelect = 'none';
  e.preventDefault();
});
window.addEventListener('mousemove', (e) => {
  if (!splitDragging) return;
  const rect = mainEl.getBoundingClientRect();
  let w = e.clientX - rect.left;
  const min = 220;
  const max = Math.max(min, rect.width - 220);
  if (w < min) w = min;
  if (w > max) w = max;
  resultsEl.style.width = w + 'px';
});
window.addEventListener('mouseup', () => {
  if (!splitDragging) return;
  splitDragging = false;
  splitter.classList.remove('dragging');
  document.body.style.cursor = '';
  document.body.style.userSelect = '';
});

// ---------- 事件绑定 ----------
pickBtn.addEventListener('click', async () => {
  try {
    const picked = await open({ directory: true, defaultPath: currentRoot || undefined });
    if (picked) {
      await doScan(picked, currentExcludes);
      doSearch();
    }
  } catch (e) {
    scanStatus.textContent = '选择失败: ' + e;
  }
});

rescanBtn.addEventListener('click', () => {
  doScan(currentRoot, currentExcludes).then(doSearch);
});

openBtn.addEventListener('click', async () => {
  if (!selectedPath) return;
  try {
    await invoke('open_file', { path: selectedPath });
  } catch (e) {
    alert('打开失败: ' + e);
  }
});

queryInput.addEventListener('input', () => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(doSearch, 200);
});
queryInput.addEventListener('keydown', (e) => {
  if (e.key === 'Enter') {
    clearTimeout(searchTimer);
    doSearch();
    recordHistory(queryInput.value);
  }
});
modeSelect.addEventListener('change', doSearch);
caseChk.addEventListener('change', doSearch);

historyBtn.addEventListener('click', (e) => {
  e.stopPropagation();
  renderHistoryPanel();
  historyPanel.classList.toggle('hidden');
});
historyClear.addEventListener('click', async () => {
  try {
    const s = await invoke('clear_history');
    history = s.history;
  } catch (e) { /* ignore */ }
  renderHistoryPanel();
  populateDatalist();
});
document.addEventListener('click', (e) => {
  if (!historyPanel.contains(e.target) && e.target !== historyBtn) hide(historyPanel);
  if (!exportMenu.contains(e.target) && e.target !== exportBtn) hide(exportMenu);
});

excludeBtn.addEventListener('click', openExcludeModal);
excludeCancel.addEventListener('click', () => hide(excludeModal));
excludeSave.addEventListener('click', saveExcludes);

replaceBtn.addEventListener('click', () => show(replaceModal));
repPreviewBtn.addEventListener('click', previewReplace);
repApplyBtn.addEventListener('click', applyReplace);
repCancel.addEventListener('click', () => hide(replaceModal));

exportBtn.addEventListener('click', (e) => {
  e.stopPropagation();
  exportMenu.classList.toggle('hidden');
});
exportMenu.querySelectorAll('div').forEach((el) => {
  el.addEventListener('click', () => {
    hide(exportMenu);
    doExport(el.dataset.fmt);
  });
});

async function init() {
  await listen('scan-progress', (e) => {
    const p = e.payload;
    scanStatus.textContent = `扫描中… 已处理 ${p.scanned} 个文件`;
  });
  try {
    const s = await invoke('get_settings');
    currentExcludes = s.excludes || [];
    history = s.history || [];
    populateDatalist();
  } catch (e) { /* 忽略，使用默认 */ }
  const root = await invoke('get_default_root');
  await doScan(root, currentExcludes);
  resultsEl.innerHTML = '<div class="empty">输入关键词开始搜索</div>';
}

init();
