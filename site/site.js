// Progressive enhancement for Wisp Study's project site (home, tutorial shelf,
// and all 27 bilingual tutorials). Every page stays completely readable without
// this file; with it, readers gain full-site ⌘K search with verbatim arrival
// highlights, a three-column tutorial shelf with ScrollSpy & figure index,
// screenshot Lightbox, copyable code & section links, shelf/tool filtering,
// and a light/dark paper toggle.
(() => {
  const $ = (selector, root = document) => root.querySelector(selector);
  const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];
  const docEl = document.documentElement;
  docEl.classList.add('js');

  const IS_EN = docEl.lang === 'en';
  const SCRIPT_SRC = document.currentScript ? document.currentScript.src : location.href;
  const SITE_ROOT = new URL('./', SCRIPT_SRC);
  const RELEASE = new URL('release.json', SITE_ROOT);
  const NAV_URL = new URL(IS_EN ? 'nav-en.json' : 'nav-zh.json', SITE_ROOT);
  const SEARCH_URL = new URL(IS_EN ? 'search-en.json' : 'search-zh.json', SITE_ROOT);

  const platform = (navigator.userAgentData && navigator.userAgentData.platform) || navigator.platform || '';
  const agent = navigator.userAgent || '';
  const IS_MAC = /Mac|iPhone|iPad|iPod/i.test(platform) || /Mac/i.test(agent);
  const MOBILE = /Android|iPhone|iPad|iPod/.test(agent) || (/Mac/.test(platform) && navigator.maxTouchPoints > 1);
  const SHORTCUT_KEY = IS_MAC ? '⌘K' : 'Ctrl K';

  // ---- Localized UI strings ----
  const SAY = IS_EN ? {
    // Existing homepage demos & downloads
    chip: label => 'Screening: ' + label,
    taken: label => `Recorded: ${label}. You took the assistant's suggestion. The reason stays the paragraph it wrote, and you can change it at any time in the paper's details.`,
    other: label => `Recorded: ${label}. The assistant suggested “Uncertain”. You chose another, and yours is the one that counts.`,
    hero: tag => 'Download ' + tag,
    day: date => date.toLocaleDateString('en-US', { year: 'numeric', month: 'long', day: 'numeric' }),
    latest: (tag, day) => `Latest version ${tag}${day ? ', released ' + day : ''}. `,
    notes: 'What changed in this version',
    stop: '.',
    button: (label, kind) => label ? (kind ? `${label} (.${kind})` : label) : (kind ? 'Download .' + kind : 'Download'),
    gap: '\u2003',
    // Top bar & theme
    searchBtn: 'Search',
    searchAria: 'Search tutorials, tools and FAQ',
    toDark: 'Switch to dark paper',
    toLight: 'Switch to light paper',
    shelfOpen: 'All tutorials',
    shelfClose: 'Close tutorial list',
    // Search palette
    searchPlaceholder: 'Search 27 tutorials, 241 sections, tools and FAQ…',
    searchClear: 'Clear search',
    searchLoading: 'Loading index…',
    searchFailed: 'Search index is only available on the built site.',
    searchEmptyTitle: 'No matching sections found',
    searchEmptySub: 'Try shorter terms, a feature name (Zotero, MCP, PDF), or switch category tabs.',
    searchRecent: 'Recently read',
    searchPopular: 'Try searching',
    searchCount: n => `${n} result${n === 1 ? '' : 's'}`,
    searchKeys: [['↑↓', 'Select'], ['↵', 'Jump & highlight'], ['Esc', 'Close']],
    tabs: [
      ['all', 'All'],
      ['tut', 'Tutorials'],
      ['tool', 'Tools'],
      ['faq', 'FAQ'],
      ['idea', 'Ideas'],
    ],
    popular: ['Zotero', 'impact factor', 'Word track changes', 'MCP', 'mind map', 'citation check', 'no model', 'shortcuts'],
    // Three-column reading & TOC
    allTutorials: 'ALL 27 TUTORIALS',
    railFilter: 'Filter tutorials…',
    railEmpty: 'No matching tutorials',
    focusOn: 'Focus',
    focusOff: 'Exit focus',
    focusAriaOn: 'Hide sidebars for focused reading',
    focusAriaOff: 'Show tutorial shelf and outline',
    tocOutline: 'Outline',
    tocFigs: n => `Figs (${n})`,
    tocToggle: n => `Contents · ${n}`,
    // Lightbox
    zoomLabel: 'Zoom',
    lbFit: 'Fit to screen',
    lbActual: '1:1 Actual size',
    lbClose: 'Close',
    lbPrev: 'Previous figure',
    lbNext: 'Next figure',
    // Copy & anchors
    copy: 'Copy',
    copied: 'Copied ✓',
    copyLink: 'Copy link to section',
    linkCopied: 'Copied',
    // Homepage polish
    prevStep: 'Previous',
    nextStep: 'Next',
    interactiveScreen: 'Interactive · try clicking a button',
    interactiveCite: 'Interactive · click a citation',
    guidesAll: 'All',
    guidesFind: 'Search all tutorials',
    toolAll: 'All',
    toolRead: 'Read-only',
    toolWrite: 'Write',
    faqExpand: 'Expand all',
    faqCollapse: 'Collapse all',
    // Shelf filter
    shelfPlaceholder: 'Filter by title, workflow or feature (e.g. Zotero, referee, PDF)…',
    shelfAll: 'All',
    shelfNoModel: 'No model needed',
    shelfShown: (n, total) => `Showing ${n} of ${total} tutorials`,
    shelfFullSearch: 'Search inside all 241 sections',
    shelfEmptyText: q => `No tutorial titles match “${q}”. Try searching inside all 241 tutorial sections instead.`,
    shelfReset: 'Reset filter',
    // BYOK Web Assistant entry
    askFab: 'Ask',
    askFabBusy: 'Answering…',
    askFabAria: 'Open documentation assistant (bring your own API)',
    askFromSearch: q => `Ask assistant: “${q}”`,
    askFromSearchTag: 'Web API →',
    // Default phase labels for homepage guides fallback before nav-en.json loads
    phases: [
      { num: 'I', name: 'Collect', range: [0, 5] },
      { num: 'II', name: 'Read', range: [5, 14] },
      { num: 'III', name: 'Organise', range: [14, 16] },
      { num: 'IV', name: 'Write', range: [16, 23] },
      { num: 'V', name: 'Follow', range: [23, 27] },
    ],
  } : {
    chip: label => '收录：' + label,
    taken: label => '记下了：' + label + '。你采纳了助手的建议，判断理由沿用它写的那一段，之后在文献详情里随时可以改。',
    other: label => '记下了：' + label + '。助手建议的是「不确定」，你另选了一个，以你的为准。',
    hero: tag => '下载 ' + tag,
    day: date => date.toLocaleDateString('zh-CN', { year: 'numeric', month: 'long', day: 'numeric' }),
    latest: (tag, day) => `最新版本 ${tag}${day ? '，' + day + '发布' : ''}。`,
    notes: '这一版改了什么',
    stop: '。',
    button: (label, kind) => (label ? label + ' ' : '') + (kind ? '下载 .' + kind : '下载'),
    gap: '\u3000',
    searchBtn: '检索',
    searchAria: '检索全站教程、工具与问答',
    toDark: '切换到深色纸面',
    toLight: '切换到浅色纸面',
    shelfOpen: '全部教程',
    shelfClose: '收起教程目录',
    searchPlaceholder: '检索 27 篇教程、241 个小节、工具与问答…',
    searchClear: '清空搜索',
    searchLoading: '正在载入索引…',
    searchFailed: '检索索引需在构建后的站点中加载。',
    searchEmptyTitle: '没有找到匹配的小节',
    searchEmptySub: '试试更短的关键词、功能名（Zotero、MCP、分区、修订），或切换分类标签。',
    searchRecent: '最近阅读',
    searchPopular: '试试搜这些',
    searchCount: n => `共 ${n} 条结果`,
    searchKeys: [['↑↓', '选择'], ['↵', '跳转并高亮原句'], ['Esc', '关闭']],
    tabs: [
      ['all', '全部'],
      ['tut', '教程'],
      ['tool', '工具'],
      ['faq', '问答'],
      ['idea', '理念'],
    ],
    popular: ['Zotero', '影响因子', 'Word 修订', 'MCP', '思维导图', '引文核查', '不需要模型', '快捷键'],
    allTutorials: '全部 27 篇教程',
    railFilter: '筛选教程…',
    railEmpty: '没有匹配的教程',
    focusOn: '专注阅读',
    focusOff: '退出专注',
    focusAriaOn: '收起左右栏，专注阅读正文',
    focusAriaOff: '恢复教程目录和大纲',
    tocOutline: '大纲',
    tocFigs: n => `插图 (${n})`,
    tocToggle: n => `本篇目录 · ${n} 节`,
    zoomLabel: '放大',
    lbFit: '适应屏幕',
    lbActual: '1:1 原始大小',
    lbClose: '关闭',
    lbPrev: '上一张图',
    lbNext: '下一张图',
    copy: '复制',
    copied: '已复制 ✓',
    copyLink: '复制本节链接',
    linkCopied: '已复制',
    prevStep: '上一步',
    nextStep: '下一步',
    interactiveScreen: '可交互 · 试着点一下按钮',
    interactiveCite: '可交互 · 点一下高亮出处',
    guidesAll: '全部',
    guidesFind: '按关键词检索全部教程',
    toolAll: '全部',
    toolRead: '只读',
    toolWrite: '写入',
    faqExpand: '展开全部',
    faqCollapse: '收起全部',
    shelfPlaceholder: '按标题、场景或功能筛选，如 Zotero、审稿、PDF…',
    shelfAll: '全部',
    shelfNoModel: '无需模型',
    shelfShown: (n, total) => `显示 ${n} / ${total} 篇教程`,
    shelfFullSearch: '在 241 个小节正文里全文检索',
    shelfEmptyText: q => `27 篇教程标题和简介里没有找到「${q}」，可以到全部 241 个小节正文里检索。`,
    shelfReset: '显示全部',
    askFab: '助手',
    askFabBusy: '回答中…',
    askFabAria: '打开文档助手（使用你自己的网页 API）',
    askFromSearch: q => `向助手提问：「${q}」`,
    askFromSearchTag: '网页 API →',
    phases: [
      { num: '一', name: '收集', range: [0, 5] },
      { num: '二', name: '阅读', range: [5, 14] },
      { num: '三', name: '整理', range: [14, 16] },
      { num: '四', name: '写作', range: [16, 23] },
      { num: '五', name: '跟进', range: [23, 27] },
    ],
  };

  // Synonym expansion so domain terms match naturally in both languages
  const SYNONYMS = [
    ['zotero', 'endnote', 'bibtex', 'ris', '迁移', '导入', 'migrate', 'import'],
    ['if', 'jcr', '影响因子', '分区', '中科院', '预警', 'impact factor', 'zone', 'rank'],
    ['润色', '改稿', '批注', '修订', 'word', 'docx', 'revise', 'track changes', 'comment'],
    ['合写', '合作', '署名', '往返包', '共享', '多人', '服务器', 'coauthor', 'share', 'server'],
    ['翻译', '译文', '译稿', '术语', '双语', 'translate', 'translation', 'glossary'],
    ['导图', '思维导图', '大纲', 'mindmap', 'mind map', 'outline'],
    ['ppt', 'pptx', '幻灯片', '组会', '汇报', 'slides', 'presentation'],
    ['听', '朗读', '语音', '播客', 'tts', 'listen', 'podcast', 'audio'],
    ['审稿', '审稿人', '挑刺', '投稿', 'referee', 'peer review'],
    ['引文', '引用', '参考文献', '核查', '引文图', 'cited', 'citation', 'reference'],
    ['探索', '画布', '选题', 'explore', 'canvas'],
    ['归纳', '筛选', 'learn', 'screen', 'screening'],
    ['提取', '表格', '词条', 'extract', 'table', 'custom field'],
    ['综述', 'review', 'writing', '写作'],
    ['ocr', '扫描', '识别', '压缩', '合并', '拆分', '删页', 'pdf', 'pages', 'compress'],
    ['mcp', 'cli', '命令行', 'claude', '终端', 'wisp', '自动更新', 'cron'],
    ['不需要模型', '无需模型', '离线', 'no model', 'offline'],
    ['快捷键', 'shortcut', 'shortcuts', 'kbd'],
  ];

  // Inline SVG icons (zero external assets)
  const ICON = {
    search: '<svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"><circle cx="7" cy="7" r="4.8"/><path d="M10.7 10.7 14 14"/></svg>',
    sun: '<svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><circle cx="8" cy="8" r="3.1"/><path d="M8 1.5v1.6M8 12.9v1.6M1.5 8h1.6M12.9 8h1.6M3.4 3.4l1.1 1.1M11.5 11.5l1.1 1.1M12.6 3.4l-1.1 1.1M4.5 11.5l-1.1 1.1"/></svg>',
    moon: '<svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M13.2 9.8A5.6 5.6 0 0 1 6.2 2.8a5.8 5.8 0 1 0 7 7Z"/></svg>',
    sidebar: '<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="1.8" y="2.4" width="12.4" height="11.2" rx="2"/><path d="M5.6 2.4v11.2"/></svg>',
    zoom: '<svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"><circle cx="7" cy="7" r="4.8"/><path d="M10.7 10.7 14 14M7 5v4M5 7h4"/></svg>',
    focus: '<svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.5 6V2.5H6M10 2.5h3.5V6M13.5 10v3.5H10M6 13.5H2.5V10"/></svg>',
    unfocus: '<svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6 2.5V6H2.5M13.5 6H10V2.5M10 13.5V10h3.5M2.5 10H6v3.5"/></svg>',
    spark: '<svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 1.6 9.6 6.4 14.4 8 9.6 9.6 8 14.4 6.4 9.6 1.6 8 6.4 6.4Z"/></svg>',
  };

  function esc(str) {
    return String(str).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
  }

  function light(el) {
    if (!el) return;
    el.classList.remove('lit');
    void el.offsetWidth;
    el.classList.add('lit');
  }

  async function copyText(text) {
    try {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(text);
        return true;
      }
    } catch (_) {}
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.cssText = 'position:fixed;opacity:0;pointer-events:none';
    document.body.appendChild(ta);
    ta.select();
    let ok = false;
    try { ok = document.execCommand('copy'); } catch (_) {}
    ta.remove();
    return ok;
  }

  // ---- Shared cached fetches ----
  let navPromise = null;
  function getNav() {
    if (!navPromise) {
      navPromise = fetch(NAV_URL).then(r => (r.ok ? r.json() : null)).catch(() => null);
    }
    return navPromise;
  }

  let searchPromise = null;
  function getSearchIndex() {
    if (!searchPromise) {
      searchPromise = fetch(SEARCH_URL).then(r => (r.ok ? r.json() : null)).catch(() => null);
    }
    return searchPromise;
  }

  // ---- Theme management ----
  function currentTheme() {
    const explicit = docEl.dataset.theme;
    if (explicit === 'dark' || explicit === 'light') return explicit;
    return matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
  }

  function applyTheme(next, persist) {
    docEl.dataset.theme = next;
    if (persist) {
      try { localStorage.setItem('wisp-theme', next); } catch (_) {}
    }
    updateThemeBtn();
  }

  let themeBtn = null;
  function updateThemeBtn() {
    if (!themeBtn) return;
    const isDark = currentTheme() === 'dark';
    themeBtn.innerHTML = isDark ? ICON.sun : ICON.moon;
    const label = isDark ? SAY.toLight : SAY.toDark;
    themeBtn.setAttribute('aria-label', label);
    themeBtn.title = label;
  }

  // ---- Top bar utilities + reading progress bar ----
  const isTutorialPage = !!($('.doc-cols') && $('.prose'));
  let shelfBtn = null;
  let progressBar = null;

  function initTopBar() {
    const topIn = $('.top-in');
    if (!topIn) return;

    if (isTutorialPage) {
      shelfBtn = document.createElement('button');
      shelfBtn.type = 'button';
      shelfBtn.className = 'top-icon-btn top-shelf-btn';
      shelfBtn.innerHTML = ICON.sidebar;
      shelfBtn.setAttribute('aria-label', SAY.shelfOpen);
      shelfBtn.setAttribute('aria-expanded', 'false');
      shelfBtn.title = SAY.shelfOpen;
      topIn.insertBefore(shelfBtn, topIn.firstChild);

      progressBar = document.createElement('div');
      progressBar.className = 'read-progress';
      progressBar.setAttribute('aria-hidden', 'true');
      $('.top').appendChild(progressBar);
    }

    const tools = document.createElement('div');
    tools.className = 'top-tools';

    const searchBtn = document.createElement('button');
    searchBtn.type = 'button';
    searchBtn.className = 'top-search';
    searchBtn.setAttribute('aria-label', `${SAY.searchAria} (${SHORTCUT_KEY})`);
    searchBtn.title = `${SAY.searchAria} (${SHORTCUT_KEY})`;
    searchBtn.innerHTML = `${ICON.search}<span class="top-search-label">${esc(SAY.searchBtn)}</span><kbd>${esc(SHORTCUT_KEY)}</kbd>`;
    searchBtn.addEventListener('pointerenter', () => getSearchIndex(), { once: true });
    searchBtn.addEventListener('click', () => openSearch(''));

    themeBtn = document.createElement('button');
    themeBtn.type = 'button';
    themeBtn.className = 'top-icon-btn top-theme';
    themeBtn.addEventListener('click', () => applyTheme(currentTheme() === 'dark' ? 'light' : 'dark', true));
    updateThemeBtn();

    tools.append(searchBtn, themeBtn);

    const langLink = $('.lang', topIn);
    if (langLink) topIn.insertBefore(tools, langLink);
    else topIn.appendChild(tools);

    matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => {
      if (!docEl.dataset.theme) updateThemeBtn();
    });
  }

  // ---- Full-site ⌘K / `/` Search Palette ----
  let searchDialog = null;
  let searchInput = null;
  let searchClear = null;
  let searchTabsEl = null;
  let searchBody = null;
  let searchCountEl = null;
  let searchData = null;
  let searchFilter = 'all';
  let searchResults = [];
  let searchSelected = 0;

  function expandSynonyms(token) {
    const out = new Set([token]);
    for (const group of SYNONYMS) {
      if (group.some(w => w === token || (token.length >= 2 && w.includes(token)) || (w.length >= 2 && token.includes(w)))) {
        for (const w of group) out.add(w);
      }
    }
    return [...out];
  }

  function tokenize(raw) {
    return raw.trim().toLowerCase().split(/\s+/).filter(Boolean);
  }

  function scoreItem(item, rawLower, tokens, expandedGroups) {
    const title = (item.t || '').toLowerCase();
    const parent = (item.p || '').toLowerCase();
    const group = (item.g || '').toLowerCase();
    const body = (item.b || '').toLowerCase();
    let score = 0;

    if (title === rawLower) score += 160;
    else if (title.startsWith(rawLower)) score += 110;
    else if (title.includes(rawLower)) score += 85;
    else if (body.includes(rawLower)) score += 36;

    let literalHits = 0;
    for (let i = 0; i < tokens.length; i++) {
      const tok = tokens[i];
      let tokScore = 0;
      if (title.includes(tok)) { tokScore += 42; literalHits++; }
      else if (parent.includes(tok)) { tokScore += 20; literalHits++; }
      else if (group.includes(tok)) { tokScore += 16; literalHits++; }
      else if (body.includes(tok)) { tokScore += 14; literalHits++; }
      else {
        // Synonym fallback
        const syns = expandedGroups[i];
        let synBest = 0;
        for (const s of syns) {
          if (s === tok) continue;
          if (title.includes(s)) synBest = Math.max(synBest, 20);
          else if (parent.includes(s)) synBest = Math.max(synBest, 11);
          else if (body.includes(s)) synBest = Math.max(synBest, 7);
        }
        tokScore += synBest;
      }
      if (tokScore === 0) return 0;
      score += tokScore;
    }

    if (literalHits === tokens.length) score += 18;
    // Slight preference for overview, tool and FAQ entries on ties
    if (item.k === 'p') score += 6;
    if (item.k === 'c' || item.k === 'f') score += 8;
    return score;
  }

  function highlightTerms(text, terms) {
    if (!text) return '';
    const cleanTerms = [...new Set(terms.filter(t => t.length >= 1))].sort((a, b) => b.length - a.length).slice(0, 8);
    if (!cleanTerms.length) return esc(text);
    const pattern = new RegExp(`(${cleanTerms.map(t => t.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('|')})`, 'gi');
    const parts = text.split(pattern);
    return parts.map((part, idx) => (idx % 2 === 1 ? `<mark>${esc(part)}</mark>` : esc(part))).join('');
  }

  function makeSnippet(body, terms) {
    if (!body) return '';
    const lower = body.toLowerCase();
    let bestPos = -1;
    for (const term of terms) {
      const pos = lower.indexOf(term);
      if (pos !== -1 && (bestPos === -1 || pos < bestPos)) bestPos = pos;
    }
    const maxLen = IS_EN ? 150 : 96;
    if (bestPos === -1) {
      const slice = body.slice(0, maxLen);
      return esc(slice) + (body.length > maxLen ? '…' : '');
    }
    const start = Math.max(0, bestPos - Math.floor(maxLen * 0.3));
    const end = Math.min(body.length, start + maxLen);
    const slice = body.slice(start, end);
    return (start > 0 ? '…' : '') + highlightTerms(slice, terms) + (end < body.length ? '…' : '');
  }

  function matchesCategory(item, filter) {
    if (filter === 'all') return true;
    if (filter === 'tut') return item.k === 'p' || item.k === 't';
    if (filter === 'tool') return item.k === 'c';
    if (filter === 'faq') return item.k === 'f';
    if (filter === 'idea') return item.k === 'i';
    return true;
  }

  function getRecent() {
    try {
      const raw = JSON.parse(localStorage.getItem('wisp-recent-' + (IS_EN ? 'en' : 'zh')) || '[]');
      return Array.isArray(raw) ? raw.slice(0, 4) : [];
    } catch (_) {
      return [];
    }
  }

  function saveRecent(entry) {
    try {
      const key = 'wisp-recent-' + (IS_EN ? 'en' : 'zh');
      const prev = getRecent().filter(item => item.u !== entry.u);
      prev.unshift(entry);
      localStorage.setItem(key, JSON.stringify(prev.slice(0, 5)));
    } catch (_) {}
  }

  function ensureSearchDialog() {
    if (searchDialog) return;
    searchDialog = document.createElement('dialog');
    searchDialog.className = 'search-dialog';
    searchDialog.setAttribute('aria-label', SAY.searchAria);
    searchDialog.innerHTML = `
      <div class="search-head">
        ${ICON.search}
        <input class="search-input" type="search" autocomplete="off" spellcheck="false" placeholder="${esc(SAY.searchPlaceholder)}" aria-label="${esc(SAY.searchAria)}">
        <button type="button" class="search-clear" hidden aria-label="${esc(SAY.searchClear)}">×</button>
        <kbd class="search-esc">Esc</kbd>
      </div>
      <div class="search-tabs" role="tablist">
        ${SAY.tabs.map(([id, label], idx) => `<button type="button" role="tab" data-cat="${id}" aria-selected="${idx === 0}">${esc(label)}<span></span></button>`).join('')}
      </div>
      <div class="search-body" role="listbox"></div>
      <div class="search-foot">
        <div class="search-keys">${SAY.searchKeys.map(([k, l]) => `<span><kbd>${esc(k)}</kbd>${esc(l)}</span>`).join('')}</div>
        <span class="search-count"></span>
      </div>
    `;
    document.body.appendChild(searchDialog);

    searchInput = $('.search-input', searchDialog);
    searchClear = $('.search-clear', searchDialog);
    searchTabsEl = $('.search-tabs', searchDialog);
    searchBody = $('.search-body', searchDialog);
    searchCountEl = $('.search-count', searchDialog);

    searchDialog.addEventListener('click', e => {
      if (e.target === searchDialog) searchDialog.close();
    });

    searchInput.addEventListener('input', () => {
      searchClear.hidden = !searchInput.value;
      renderSearch();
    });

    searchClear.addEventListener('click', () => {
      searchInput.value = '';
      searchClear.hidden = true;
      searchInput.focus();
      renderSearch();
    });

    $$('button[data-cat]', searchTabsEl).forEach(btn => {
      btn.addEventListener('click', () => {
        searchFilter = btn.dataset.cat;
        $$('button[data-cat]', searchTabsEl).forEach(b => b.setAttribute('aria-selected', b === btn));
        renderSearch();
        searchInput.focus();
      });
    });

    searchDialog.addEventListener('keydown', e => {
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        if (searchResults.length) selectHit((searchSelected + 1) % searchResults.length);
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        if (searchResults.length) selectHit((searchSelected - 1 + searchResults.length) % searchResults.length);
      } else if (e.key === 'Enter' && searchResults.length) {
        const active = searchBody.querySelector('.search-hit[aria-selected="true"]');
        if (active) {
          e.preventDefault();
          active.click();
        }
      }
    });
  }

  function selectHit(idx) {
    searchSelected = idx;
    const hits = $$('.search-hit', searchBody);
    hits.forEach((el, i) => {
      const on = i === idx;
      el.setAttribute('aria-selected', on);
      if (on) el.scrollIntoView({ block: 'nearest' });
    });
  }

  function navigateToSource(urlRel, query) {
    const dest = new URL(urlRel, SITE_ROOT);
    try {
      sessionStorage.setItem('wisp-hl', JSON.stringify({
        path: dest.pathname,
        hash: dest.hash.slice(1),
        query: query || '',
        ts: Date.now(),
      }));
    } catch (_) {}
    const samePage = dest.pathname === location.pathname || (dest.pathname.endsWith('/index.html') && location.pathname.endsWith('/'));
    if (samePage) {
      if (dest.hash) history.pushState(null, '', dest.hash);
      runArrivalHighlight();
    } else {
      location.href = dest.href;
    }
  }

  function navigateFromSearch(item, query) {
    searchDialog.close();
    navigateToSource(item.u, query);
  }

  function renderSearch() {
    const q = searchInput.value.trim();
    if (!q) {
      searchResults = [];
      $$('button[data-cat] span', searchTabsEl).forEach(s => { s.textContent = ''; });
      searchCountEl.textContent = searchData ? SAY.searchCount(searchData.length) : '';
      const recent = getRecent();
      let html = '';
      if (recent.length) {
        html += `<div class="search-group-label">${esc(SAY.searchRecent)}</div>`;
        html += recent.map(r => {
          const href = new URL(r.u, SITE_ROOT).href;
          return `<a class="search-hit" href="${esc(href)}" role="option"><span class="hit-badge">${esc(r.n || '·')}</span><div><div class="hit-top"><span class="hit-title">${esc(r.t)}</span><span class="hit-crumb">${esc(r.g || '')}</span></div></div><span class="hit-go">↵</span></a>`;
        }).join('');
      }
      html += `<div class="search-group-label">${esc(SAY.searchPopular)}</div>`;
      html += `<div class="search-chips">${SAY.popular.map(term => `<button type="button" data-q="${esc(term)}">${esc(term)}</button>`).join('')}</div>`;
      searchBody.innerHTML = html;
      $$('.search-chips button', searchBody).forEach(btn => {
        btn.addEventListener('click', () => {
          searchInput.value = btn.dataset.q;
          searchClear.hidden = false;
          renderSearch();
          searchInput.focus();
        });
      });
      return;
    }

    if (!searchData) {
      searchBody.innerHTML = `<div class="search-empty">${esc(SAY.searchLoading)}</div>`;
      return;
    }

    const rawLower = q.toLowerCase();
    const tokens = tokenize(q);
    const expanded = tokens.map(expandSynonyms);
    const allTerms = [...new Set([...tokens, ...expanded.flat().filter(s => s.length >= 2)])];

    const scoredAll = [];
    for (const item of searchData) {
      const score = scoreItem(item, rawLower, tokens, expanded);
      if (score > 0) scoredAll.push({ item, score });
    }
    scoredAll.sort((a, b) => b.score - a.score);

    // Update category tab counts
    const counts = {
      all: scoredAll.length,
      tut: scoredAll.filter(x => matchesCategory(x.item, 'tut')).length,
      tool: scoredAll.filter(x => matchesCategory(x.item, 'tool')).length,
      faq: scoredAll.filter(x => matchesCategory(x.item, 'faq')).length,
      idea: scoredAll.filter(x => matchesCategory(x.item, 'idea')).length,
    };
    $$('button[data-cat]', searchTabsEl).forEach(btn => {
      const c = counts[btn.dataset.cat] || 0;
      $('span', btn).textContent = c ? String(c) : '';
    });

    const filtered = scoredAll.filter(x => matchesCategory(x.item, searchFilter)).slice(0, 40);
    searchResults = filtered;
    searchSelected = 0;
    searchCountEl.textContent = SAY.searchCount(counts[searchFilter] || 0);

    const askRowHtml = `<button type="button" class="search-ask-row"><span class="ask-row-main">${ICON.spark}<span class="ask-row-q">${esc(SAY.askFromSearch(q))}</span></span><span class="ask-row-tag">${esc(SAY.askFromSearchTag)}</span></button>`;

    if (!filtered.length) {
      searchBody.innerHTML = `${askRowHtml}<div class="search-empty">${esc(SAY.searchEmptyTitle)}<small>${esc(SAY.searchEmptySub)}</small></div>`;
      $('.search-ask-row', searchBody).addEventListener('click', () => {
        searchDialog.close();
        openAsk(q);
      });
      return;
    }

    const hlTerms = tokens.length ? tokens : allTerms;
    searchBody.innerHTML = filtered.map(({ item }, i) => {
      const href = new URL(item.u, SITE_ROOT).href;
      const badgeCls = item.k === 'c' ? ' is-tool' : item.k === 'f' ? ' is-faq' : item.k === 'i' ? ' is-idea' : '';
      const crumb = item.k === 'p' ? item.g : [item.g, item.p].filter(Boolean).join(' · ');
      const snippet = makeSnippet(item.b, hlTerms);
      return `<a class="search-hit" href="${esc(href)}" role="option" aria-selected="${i === 0}" data-idx="${i}">
        <span class="hit-badge${badgeCls}">${esc(item.n || item.g)}</span>
        <div>
          <div class="hit-top"><span class="hit-title">${highlightTerms(item.t, hlTerms)}</span><span class="hit-crumb">${esc(crumb)}</span></div>
          ${snippet ? `<p class="hit-snippet">${snippet}</p>` : ''}
        </div>
        <span class="hit-go" aria-hidden="true">↵</span>
      </a>`;
    }).join('') + askRowHtml;

    $$('.search-hit', searchBody).forEach((el, idx) => {
      el.addEventListener('pointerenter', () => selectHit(idx));
      el.addEventListener('click', e => {
        if (e.metaKey || e.ctrlKey || e.shiftKey) return;
        e.preventDefault();
        navigateFromSearch(filtered[idx].item, q);
      });
    });
    const askBtn = $('.search-ask-row', searchBody);
    if (askBtn) {
      askBtn.addEventListener('click', () => {
        searchDialog.close();
        openAsk(q);
      });
    }
  }

  async function openSearch(initialQuery = '') {
    ensureSearchDialog();
    if (!searchDialog.open) searchDialog.showModal();
    if (initialQuery) {
      searchInput.value = initialQuery;
      searchClear.hidden = false;
    }
    searchInput.focus();
    searchInput.select();
    renderSearch();
    if (!searchData) {
      const loaded = await getSearchIndex();
      if (loaded) {
        searchData = loaded;
        renderSearch();
      } else {
        searchBody.innerHTML = `<div class="search-empty">${esc(SAY.searchFailed)}</div>`;
      }
    }
  }

  // Global keyboard triggers: ⌘K / Ctrl+K and `/`
  document.addEventListener('keydown', e => {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      if (searchDialog && searchDialog.open) searchDialog.close();
      else openSearch('');
      return;
    }
    if (e.key === '/' && !e.metaKey && !e.ctrlKey && !e.altKey) {
      const active = document.activeElement;
      const typing = active && (active.tagName === 'INPUT' || active.tagName === 'TEXTAREA' || active.isContentEditable);
      if (!typing && !(searchDialog && searchDialog.open) && !(lightbox && lightbox.open)) {
        e.preventDefault();
        openSearch('');
      }
    }
  });

  // ---- Verbatim arrival highlighter (Wisp Study's signature interaction) ----
  function highlightTextNodes(container, tokens) {
    const clean = [...new Set(tokens.filter(t => t.length >= 1))].sort((a, b) => b.length - a.length).slice(0, 6);
    if (!clean.length) return;
    const re = new RegExp(`(${clean.map(t => t.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('|')})`, 'gi');
    const walker = document.createTreeWalker(container, NodeFilter.SHOW_TEXT, {
      acceptNode(node) {
        const parent = node.parentElement;
        if (!parent || ['SCRIPT', 'STYLE', 'MARK', 'BUTTON'].includes(parent.tagName)) return NodeFilter.FILTER_REJECT;
        return re.test(node.nodeValue) ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_SKIP;
      },
    });
    const targets = [];
    let cur;
    while ((cur = walker.nextNode())) {
      re.lastIndex = 0;
      targets.push(cur);
    }
    for (const textNode of targets) {
      const frag = document.createDocumentFragment();
      const parts = textNode.nodeValue.split(re);
      parts.forEach((part, idx) => {
        if (!part) return;
        if (idx % 2 === 1) {
          const mark = document.createElement('mark');
          mark.className = 'hl-hit';
          mark.textContent = part;
          frag.appendChild(mark);
        } else {
          frag.appendChild(document.createTextNode(part));
        }
      });
      textNode.parentNode.replaceChild(frag, textNode);
    }
  }

  function runArrivalHighlight() {
    let payload = null;
    try {
      const raw = sessionStorage.getItem('wisp-hl');
      if (!raw) return;
      payload = JSON.parse(raw);
      sessionStorage.removeItem('wisp-hl');
    } catch (_) {
      return;
    }
    if (!payload || Date.now() - payload.ts > 20000) return;
    const rawPhrase = (payload.query || '').trim().toLowerCase();
    const tokens = rawPhrase ? [...new Set([rawPhrase, ...rawPhrase.split(/[\s，。、；：！？,.;:!?]+/).filter(t => t.length >= 2)])] : [];
    const hash = payload.hash || (location.hash.length > 1 ? decodeURIComponent(location.hash.slice(1)) : '');

    // Clear previous temporary highlights
    $$('mark.hl-hit').forEach(m => m.replaceWith(document.createTextNode(m.textContent)));

    let scope = (hash && document.getElementById(hash)) || $('main') || document.body;
    if (scope && scope.tagName === 'DETAILS') scope.open = true;
    if (hash && hash.startsWith('step-') && typeof window.__wispShowStep === 'function') {
      window.__wispShowStep(hash.slice(5));
    }

    // Find the exact paragraph / item / row inside scope that best matches the query
    let bestEl = scope;
    if (tokens.length && scope) {
      const candidates = $$('p, li, tr, figcaption, blockquote, .note, h3', scope);
      let bestScore = 0;
      for (const el of candidates) {
        if (el.closest('nav') || el.hidden) continue;
        const txt = (el.textContent || '').toLowerCase();
        let sc = 0;
        for (const tok of tokens) {
          if (txt.includes(tok)) sc += tok.length + 2;
        }
        if (sc > bestScore) {
          bestScore = sc;
          bestEl = el;
        }
      }
    }

    if (bestEl) {
      setTimeout(() => {
        bestEl.scrollIntoView({ behavior: 'smooth', block: 'center' });
        bestEl.classList.remove('lit-block');
        void bestEl.offsetWidth;
        bestEl.classList.add('lit-block');
        const exactMatch = rawPhrase && (bestEl.textContent || '').toLowerCase().includes(rawPhrase);
        const hlList = exactMatch ? [rawPhrase] : tokens;
        if (hlList.length) highlightTextNodes(bestEl, hlList);
      }, 120);
    }
  }

  // ---- Screenshot Lightbox ----
  let lightbox = null;
  let lbImg = null;
  let lbStage = null;
  let lbCap = null;
  let lbCount = null;
  let lbZoomBtn = null;
  let lbPrev = null;
  let lbNext = null;
  let lbItems = [];
  let lbIdx = 0;

  function ensureLightbox() {
    if (lightbox) return;
    lightbox = document.createElement('dialog');
    lightbox.className = 'lightbox';
    lightbox.innerHTML = `
      <div class="lb-bar">
        <span class="lb-count"></span>
        <div class="lb-actions">
          <button type="button" class="lb-btn lb-zoom-toggle"></button>
          <button type="button" class="lb-btn lb-close" aria-label="${esc(SAY.lbClose)}">${esc(SAY.lbClose)} ×</button>
        </div>
      </div>
      <div class="lb-stage">
        <button type="button" class="lb-nav prev" aria-label="${esc(SAY.lbPrev)}">‹</button>
        <img class="lb-img" alt="">
        <button type="button" class="lb-nav next" aria-label="${esc(SAY.lbNext)}">›</button>
      </div>
      <div class="lb-cap"><p></p></div>
    `;
    document.body.appendChild(lightbox);
    lbImg = $('.lb-img', lightbox);
    lbStage = $('.lb-stage', lightbox);
    lbCap = $('.lb-cap p', lightbox);
    lbCount = $('.lb-count', lightbox);
    lbZoomBtn = $('.lb-zoom-toggle', lightbox);
    lbPrev = $('.lb-nav.prev', lightbox);
    lbNext = $('.lb-nav.next', lightbox);

    $('.lb-close', lightbox).addEventListener('click', () => lightbox.close());
    lbStage.addEventListener('click', e => {
      if (e.target === lbStage) lightbox.close();
    });
    const toggleZoom = () => {
      const zoomed = lbStage.classList.toggle('is-zoomed');
      lbZoomBtn.textContent = zoomed ? SAY.lbFit : SAY.lbActual;
    };
    lbImg.addEventListener('click', toggleZoom);
    lbZoomBtn.addEventListener('click', toggleZoom);
    lbPrev.addEventListener('click', () => showLightbox(lbIdx - 1));
    lbNext.addEventListener('click', () => showLightbox(lbIdx + 1));

    lightbox.addEventListener('keydown', e => {
      if (e.key === 'ArrowLeft') { e.preventDefault(); showLightbox(lbIdx - 1); }
      else if (e.key === 'ArrowRight') { e.preventDefault(); showLightbox(lbIdx + 1); }
      else if (e.key === ' ') { e.preventDefault(); toggleZoom(); }
    });
  }

  function showLightbox(idx) {
    if (!lbItems.length) return;
    lbIdx = (idx + lbItems.length) % lbItems.length;
    const { img, captionHtml } = lbItems[lbIdx];
    lbStage.classList.remove('is-zoomed');
    lbZoomBtn.textContent = SAY.lbActual;
    lbImg.src = img.currentSrc || img.src;
    lbImg.alt = img.alt || '';
    lbCap.innerHTML = captionHtml || esc(img.alt || '');
    lbCount.textContent = `${lbIdx + 1} / ${lbItems.length}`;
    const multi = lbItems.length > 1;
    lbPrev.hidden = !multi;
    lbNext.hidden = !multi;
    if (!lightbox.open) lightbox.showModal();
  }

  function initLightbox() {
    const figures = $$('figure.shot');
    if (!figures.length) return;
    lbItems = [];
    figures.forEach(fig => {
      const img = $('img', fig);
      if (!img) return;
      const cap = $('figcaption', fig);
      const index = lbItems.length;
      lbItems.push({ fig, img, captionHtml: cap ? cap.innerHTML : '' });
      fig.dataset.zoom = '1';

      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'shot-zoom-btn';
      btn.innerHTML = `${ICON.zoom}<span>${esc(SAY.zoomLabel)}</span>`;
      btn.setAttribute('aria-label', SAY.zoomLabel);
      fig.appendChild(btn);

      const open = () => { ensureLightbox(); showLightbox(index); };
      img.addEventListener('click', open);
      btn.addEventListener('click', open);
    });
  }

  // ---- Code block copy & heading / FAQ anchor links ----
  function initCodeAndAnchors() {
    // Copy buttons for every <figure class="code">
    $$('figure.code').forEach(fig => {
      const cap = $('figcaption', fig);
      const pre = $('pre', fig);
      if (!cap || !pre) return;
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'code-copy';
      btn.textContent = SAY.copy;
      btn.addEventListener('click', async () => {
        const clone = pre.cloneNode(true);
        $$('.p', clone).forEach(p => p.remove());
        const text = clone.textContent.replace(/^\s*\n/, '').replace(/\s+$/, '');
        if (await copyText(text)) {
          btn.textContent = SAY.copied;
          btn.classList.add('copied');
          setTimeout(() => {
            btn.textContent = SAY.copy;
            btn.classList.remove('copied');
          }, 1800);
        }
      });
      cap.appendChild(btn);
    });

    function addAnchor(heading, id, insideSummary) {
      if (!id || $('.anchor-btn', heading)) return;
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'anchor-btn';
      btn.textContent = '#';
      btn.setAttribute('aria-label', SAY.copyLink);
      btn.title = SAY.copyLink;
      btn.addEventListener('click', async e => {
        if (insideSummary) { e.preventDefault(); e.stopPropagation(); }
        const url = new URL('#' + id, location.href).href;
        history.replaceState(null, '', '#' + id);
        if (await copyText(url)) {
          btn.textContent = SAY.linkCopied;
          btn.classList.add('copied');
          setTimeout(() => {
            btn.textContent = '#';
            btn.classList.remove('copied');
          }, 1600);
        }
      });
      heading.appendChild(btn);
    }

    // Tutorial sections & subheadings
    $$('.prose > section[id]').forEach(sec => {
      const h2 = $('h2', sec);
      if (h2) addAnchor(h2, sec.id, false);
      $$('h3', sec).forEach((h3, i) => {
        if (!h3.id) h3.id = `${sec.id}-${i + 1}`;
        addAnchor(h3, h3.id, false);
      });
    });

    // Homepage FAQ deep-link copy buttons
    $$('.faq details[id]').forEach(det => {
      const h3 = $('summary h3', det);
      if (h3) addAnchor(h3, det.id, true);
    });
  }

  // ---- Three-Column Tutorial Reading Experience ----
  function initTutorialPage() {
    if (!isTutorialPage) return;
    document.body.classList.add('is-tutorial');

    const main = $('main');
    const crumbs = $('.crumbs', main);
    const h1 = $('h1', main);
    const kicker = $('.doc-head .kicker', main);
    const slug = (location.pathname.split('/').pop() || '').replace(/\.html$/, '');

    // Record visit for ⌘K "Recently read"
    if (slug && h1) {
      const numMatch = kicker ? kicker.textContent.match(/\b(\d{2})\b/) : null;
      const partText = crumbs ? crumbs.textContent.split('›').pop().trim() : '';
      saveRecent({
        u: `${IS_EN ? 'en/' : ''}tutorials/${slug}.html`,
        n: numMatch ? numMatch[1] : '',
        t: h1.textContent.trim(),
        g: partText,
      });
    }

    // Wrap crumbs with Focus Reading button
    if (crumbs) {
      const metaRow = document.createElement('div');
      metaRow.className = 'doc-meta-row';
      crumbs.parentNode.insertBefore(metaRow, crumbs);
      metaRow.appendChild(crumbs);

      const focusBtn = document.createElement('button');
      focusBtn.type = 'button';
      focusBtn.className = 'focus-btn';
      const setFocus = on => {
        document.body.classList.toggle('focus-mode', on);
        focusBtn.setAttribute('aria-pressed', on);
        focusBtn.innerHTML = `${on ? ICON.unfocus : ICON.focus}<span>${esc(on ? SAY.focusOff : SAY.focusOn)}</span>`;
        focusBtn.setAttribute('aria-label', on ? SAY.focusAriaOff : SAY.focusAriaOn);
        focusBtn.title = on ? SAY.focusAriaOff : SAY.focusAriaOn;
      };
      setFocus(false);
      focusBtn.addEventListener('click', () => setFocus(!document.body.classList.contains('focus-mode')));
      metaRow.appendChild(focusBtn);
    }

    // Build .doc-shell + left global shelf rail + backdrop
    const shell = document.createElement('div');
    shell.className = 'doc-shell';
    const rail = document.createElement('aside');
    rail.className = 'shelf-rail';
    rail.setAttribute('aria-label', SAY.shelfOpen);
    rail.innerHTML = `
      <div class="shelf-rail-head">
        <div class="shelf-rail-top">
          <a class="shelf-rail-title" href="index.html">${esc(SAY.allTutorials)}</a>
          <button type="button" class="shelf-rail-close" aria-label="${esc(SAY.shelfClose)}">×</button>
        </div>
        <input type="search" class="shelf-rail-filter" placeholder="${esc(SAY.railFilter)}" aria-label="${esc(SAY.railFilter)}">
      </div>
      <div class="shelf-rail-body"></div>
    `;
    const backdrop = document.createElement('div');
    backdrop.className = 'shelf-backdrop';

    main.parentNode.insertBefore(shell, main);
    shell.append(rail, main);
    document.body.appendChild(backdrop);

    const setDrawer = open => {
      rail.classList.toggle('open', open);
      backdrop.classList.toggle('open', open);
      if (shelfBtn) shelfBtn.setAttribute('aria-expanded', open);
    };
    if (shelfBtn) {
      shelfBtn.addEventListener('click', () => {
        if (document.body.classList.contains('focus-mode') && innerWidth >= 1260) {
          const fb = $('.focus-btn');
          if (fb) fb.click();
          return;
        }
        setDrawer(!rail.classList.contains('open'));
      });
    }
    $('.shelf-rail-close', rail).addEventListener('click', () => setDrawer(false));
    backdrop.addEventListener('click', () => setDrawer(false));
    document.addEventListener('keydown', e => {
      if (e.key === 'Escape' && rail.classList.contains('open')) setDrawer(false);
    });

    // Populate global 27-tutorial shelf from nav-{lang}.json
    getNav().then(nav => {
      const body = $('.shelf-rail-body', rail);
      if (!nav || !Array.isArray(nav.parts)) return;
      body.innerHTML = nav.parts.map(part => `
        <div class="shelf-rail-group">
          <h3><b>${esc(part.num)}</b>${esc(part.name)}</h3>
          ${part.entries.map(e => `
            <a class="shelf-rail-item" href="${esc(e.slug)}.html" data-search="${esc((e.num + ' ' + e.title + ' ' + e.summary).toLowerCase())}" ${e.slug === slug ? 'aria-current="page"' : ''}>
              <span>${esc(e.num)}</span><span>${esc(e.short)}</span>
            </a>
          `).join('')}
        </div>
      `).join('') + `<p class="shelf-rail-empty" hidden>${esc(SAY.railEmpty)}</p>`;

      const current = $('.shelf-rail-item[aria-current="page"]', body);
      if (current) current.scrollIntoView({ block: 'center' });

      const filterInput = $('.shelf-rail-filter', rail);
      const emptyMsg = $('.shelf-rail-empty', body);
      filterInput.addEventListener('input', () => {
        const q = filterInput.value.trim().toLowerCase();
        let shown = 0;
        $$('.shelf-rail-group', body).forEach(group => {
          let groupShown = 0;
          $$('.shelf-rail-item', group).forEach(item => {
            const hit = !q || item.dataset.search.includes(q);
            item.hidden = !hit;
            if (hit) { groupShown++; shown++; }
          });
          group.hidden = groupShown === 0;
        });
        emptyMsg.hidden = shown > 0;
      });
    });

    // Enhance right-rail TOC: ScrollSpy + Figure Index + Mobile Collapse
    const toc = $('.toc', main);
    const prose = $('.prose', main);
    if (toc && prose) {
      const tocTitle = $('h2', toc);
      const tocList = $('ol', toc);
      const tocLinks = $$('a[href^="#"]', toc);
      const sections = tocLinks.map(a => document.getElementById(a.getAttribute('href').slice(1))).filter(Boolean);

      const head = document.createElement('div');
      head.className = 'toc-head';
      toc.insertBefore(head, toc.firstChild);
      if (tocTitle) head.appendChild(tocTitle);

      // Mobile collapsible toggle
      const toggle = document.createElement('button');
      toggle.type = 'button';
      toggle.className = 'toc-toggle';
      toggle.textContent = `${SAY.tocToggle(tocLinks.length)} ▾`;
      toggle.setAttribute('aria-expanded', 'false');
      head.appendChild(toggle);
      if (innerWidth <= 960) toc.classList.add('collapsed');
      toggle.addEventListener('click', () => {
        const collapsed = toc.classList.toggle('collapsed');
        toggle.setAttribute('aria-expanded', !collapsed);
        toggle.textContent = `${SAY.tocToggle(tocLinks.length)} ${collapsed ? '▾' : '▴'}`;
      });
      tocLinks.forEach(a => a.addEventListener('click', () => {
        if (innerWidth <= 960) {
          toc.classList.add('collapsed');
          toggle.setAttribute('aria-expanded', 'false');
        }
      }));

      // Build Figure Index tab if tutorial has screenshots
      const figures = $$('figure.shot', prose);
      if (figures.length >= 2 && tocList) {
        const figList = document.createElement('ul');
        figList.className = 'toc-figs';
        figList.hidden = true;
        figures.forEach((fig, idx) => {
          if (!fig.id) fig.id = `fig-${idx + 1}`;
          const cap = $('figcaption', fig);
          const b = cap && $('b', cap);
          const label = b ? b.textContent.trim() : (IS_EN ? `Fig. ${idx + 1}` : `图 ${idx + 1}`);
          const text = cap ? cap.textContent.replace(label, '').trim() : ($('img', fig)?.alt || '');
          const shortCap = text.length > (IS_EN ? 54 : 26) ? text.slice(0, IS_EN ? 54 : 26) + '…' : text;
          const li = document.createElement('li');
          li.innerHTML = `<a href="#${esc(fig.id)}"><b>${esc(label)}</b><span>${esc(shortCap)}</span></a>`;
          $('a', li).addEventListener('click', () => {
            if (innerWidth <= 960) {
              toc.classList.add('collapsed');
              toggle.setAttribute('aria-expanded', 'false');
            }
            setTimeout(() => light($('figcaption', fig)), 380);
          });
          figList.appendChild(li);
        });
        toc.appendChild(figList);

        const tabs = document.createElement('div');
        tabs.className = 'toc-tabs';
        tabs.setAttribute('role', 'tablist');
        tabs.innerHTML = `<button type="button" role="tab" aria-selected="true">${esc(SAY.tocOutline)}</button><button type="button" role="tab" aria-selected="false">${esc(SAY.tocFigs(figures.length))}</button>`;
        head.insertBefore(tabs, toggle);
        const [tabOut, tabFig] = $$('button', tabs);
        tabOut.addEventListener('click', () => {
          tabOut.setAttribute('aria-selected', 'true');
          tabFig.setAttribute('aria-selected', 'false');
          tocList.hidden = false;
          figList.hidden = true;
        });
        tabFig.addEventListener('click', () => {
          tabOut.setAttribute('aria-selected', 'false');
          tabFig.setAttribute('aria-selected', 'true');
          tocList.hidden = true;
          figList.hidden = false;
        });
      }

      // ScrollSpy + reading progress hairline (rAF throttled)
      let ticking = false;
      const updateReading = () => {
        ticking = false;
        // Reading progress
        if (progressBar) {
          const rect = prose.getBoundingClientRect();
          const total = Math.max(1, prose.offsetHeight - innerHeight * 0.7);
          const passed = Math.min(total, Math.max(0, -rect.top + 80));
          progressBar.style.transform = `scaleX(${(passed / total).toFixed(4)})`;
        }
        // Active section
        if (sections.length) {
          const offset = 130;
          let activeId = sections[0].id;
          for (const sec of sections) {
            if (sec.getBoundingClientRect().top <= offset) activeId = sec.id;
          }
          const lastSec = sections[sections.length - 1];
          if (scrollY > 120 && innerHeight + scrollY >= document.documentElement.scrollHeight - 24 && lastSec.getBoundingClientRect().top < innerHeight) {
            activeId = lastSec.id;
          }
          tocLinks.forEach(a => {
            const on = a.getAttribute('href') === '#' + activeId;
            if (a.classList.contains('active') !== on) {
              a.classList.toggle('active', on);
              if (on && innerWidth > 960 && !tocList.hidden) {
                a.scrollIntoView({ block: 'nearest' });
              }
            }
          });
        }
      };
      const onScroll = () => {
        if (!ticking) {
          ticking = true;
          requestAnimationFrame(updateReading);
        }
      };
      addEventListener('scroll', onScroll, { passive: true });
      addEventListener('resize', onScroll, { passive: true });
      updateReading();
    }
  }

  // ---- Tutorials Shelf Page Filtering (tutorials/index.html) ----
  function initShelfPage() {
    const shelf = $('.shelf');
    if (!shelf) return;
    const parts = $$('.shelf-part', shelf);
    if (!parts.length) return;

    const allEntries = $$('.entry', shelf);
    const total = allEntries.length;
    const noModelSet = new Set(['migrate', 'pdf', 'pages', 'share']);

    allEntries.forEach(entry => {
      const slug = (entry.getAttribute('href') || '').replace(/\.html$/, '');
      const needs = entry.textContent || '';
      entry.dataset.noModel = (noModelSet.has(slug) || /不需要模型|no model/i.test(needs)) ? '1' : '0';
      entry.dataset.haystack = needs.toLowerCase();
    });
    const noModelCount = allEntries.filter(e => e.dataset.noModel === '1').length;

    const toolbar = document.createElement('div');
    toolbar.className = 'shelf-toolbar';
    const partChips = parts.map((part, idx) => {
      const h2 = $('h2', part);
      const clone = h2.cloneNode(true);
      const sm = $('small', clone);
      if (sm) sm.remove();
      const label = clone.textContent.trim();
      const count = $$('.entry', part).length;
      return `<button type="button" data-part="${idx}" aria-pressed="false">${esc(label)}<small>${count}</small></button>`;
    }).join('');

    toolbar.innerHTML = `
      <div class="shelf-toolbar-row">
        <div class="shelf-search-wrap">
          ${ICON.search}
          <input type="search" class="shelf-filter-input" placeholder="${esc(SAY.shelfPlaceholder)}" aria-label="${esc(SAY.shelfPlaceholder)}">
          <button type="button" class="shelf-filter-clear" hidden aria-label="${esc(SAY.searchClear)}">×</button>
        </div>
        <div class="shelf-chips" role="group">
          <button type="button" data-part="all" aria-pressed="true">${esc(SAY.shelfAll)}<small>${total}</small></button>
          ${partChips}
          <button type="button" data-part="nomodel" aria-pressed="false">${esc(SAY.shelfNoModel)}<small>${noModelCount}</small></button>
        </div>
      </div>
      <div class="shelf-status" hidden>
        <span class="shelf-status-text"></span>
        <button type="button" class="shelf-full-btn">${esc(SAY.shelfFullSearch)} (${esc(SHORTCUT_KEY)}) →</button>
      </div>
    `;
    shelf.parentNode.insertBefore(toolbar, shelf);

    const empty = document.createElement('div');
    empty.className = 'shelf-empty';
    empty.hidden = true;
    empty.innerHTML = `<p class="shelf-empty-msg"></p><div class="cta" style="justify-content:center;margin-top:16px"><button type="button" class="btn primary shelf-open-k">${esc(SAY.shelfFullSearch)} (${esc(SHORTCUT_KEY)})</button><button type="button" class="btn shelf-reset">${esc(SAY.shelfReset)}</button></div>`;
    shelf.after(empty);

    const input = $('.shelf-filter-input', toolbar);
    const clearBtn = $('.shelf-filter-clear', toolbar);
    const statusBar = $('.shelf-status', toolbar);
    const statusText = $('.shelf-status-text', toolbar);
    const chips = $$('.shelf-chips button', toolbar);
    let activePart = 'all';

    function applyFilter() {
      const q = input.value.trim().toLowerCase();
      const tokens = tokenize(q);
      clearBtn.hidden = !q;
      let shown = 0;

      parts.forEach((part, idx) => {
        const partOk = activePart === 'all' || activePart === 'nomodel' || activePart === String(idx);
        let partShown = 0;
        $$('.entry', part).forEach(entry => {
          const modelOk = activePart !== 'nomodel' || entry.dataset.noModel === '1';
          const textOk = !tokens.length || tokens.every(tok => entry.dataset.haystack.includes(tok));
          const hit = partOk && modelOk && textOk;
          entry.hidden = !hit;
          if (hit) { partShown++; shown++; }
        });
        part.hidden = partShown === 0;
      });

      const filtering = activePart !== 'all' || !!q;
      statusBar.hidden = !filtering || shown === 0;
      statusText.textContent = SAY.shelfShown(shown, total);
      empty.hidden = shown > 0;
      if (shown === 0) $('.shelf-empty-msg', empty).textContent = SAY.shelfEmptyText(input.value.trim());
    }

    input.addEventListener('input', applyFilter);
    clearBtn.addEventListener('click', () => { input.value = ''; applyFilter(); input.focus(); });
    chips.forEach(btn => {
      btn.addEventListener('click', () => {
        activePart = btn.dataset.part;
        chips.forEach(c => c.setAttribute('aria-pressed', c === btn));
        applyFilter();
      });
    });
    $('.shelf-full-btn', toolbar).addEventListener('click', () => openSearch(input.value.trim()));
    $('.shelf-open-k', empty).addEventListener('click', () => openSearch(input.value.trim()));
    $('.shelf-reset', empty).addEventListener('click', () => {
      input.value = '';
      activePart = 'all';
      chips.forEach(c => c.setAttribute('aria-pressed', c.dataset.part === 'all'));
      applyFilter();
    });
  }

  // ---- Homepage features (steps, demos, tabbed guides, tool filter, FAQ, downloads) ----
  function initHomePage() {
    // 1. The eight steps: tab list + prev/next navigation
    const tabs = $$('.steps [role=tab]');
    const panels = tabs.map(tab => document.getElementById(tab.getAttribute('aria-controls')));
    let currentStep = 0;

    function showStep(index, focus) {
      if (!tabs.length) return;
      index = Math.max(0, Math.min(tabs.length - 1, index));
      currentStep = index;
      tabs.forEach((tab, i) => {
        const on = i === index;
        tab.setAttribute('aria-selected', on);
        tab.tabIndex = on ? 0 : -1;
        if (panels[i]) panels[i].hidden = !on;
      });
      if (focus) tabs[index].focus();
      const list = tabs[index].parentElement;
      if (list.scrollWidth > list.clientWidth) {
        list.scrollTo({ left: tabs[index].offsetLeft - list.clientWidth / 2 + tabs[index].offsetWidth / 2, behavior: 'smooth' });
      }
      if (stepsNavPrev && stepsNavNext) {
        const sep = IS_EN ? ': ' : '：';
        stepsNavPrev.disabled = index === 0;
        stepsNavNext.disabled = index === tabs.length - 1;
        stepsNavPrev.textContent = index > 0 ? `← ${SAY.prevStep}${sep}${$('span', tabs[index - 1]).textContent}` : `← ${SAY.prevStep}`;
        stepsNavNext.textContent = index < tabs.length - 1 ? `${SAY.nextStep}${sep}${$('span', tabs[index + 1]).textContent} →` : `${SAY.nextStep} →`;
      }
    }
    window.__wispShowStep = letter => {
      const idx = tabs.findIndex(tab => tab.id === 'tab-' + letter);
      if (idx !== -1) showStep(idx);
    };

    let stepsNavPrev = null;
    let stepsNavNext = null;
    if (tabs.length) {
      const panelsWrap = $('.steps-panels');
      if (panelsWrap) {
        const nav = document.createElement('div');
        nav.className = 'steps-nav';
        stepsNavPrev = document.createElement('button');
        stepsNavPrev.type = 'button';
        stepsNavNext = document.createElement('button');
        stepsNavNext.type = 'button';
        stepsNavPrev.addEventListener('click', () => showStep(currentStep - 1));
        stepsNavNext.addEventListener('click', () => showStep(currentStep + 1));
        nav.append(stepsNavPrev, stepsNavNext);
        panelsWrap.appendChild(nav);
      }
      tabs.forEach((tab, i) => {
        tab.addEventListener('click', () => showStep(i));
        tab.addEventListener('keydown', event => {
          const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[event.key];
          const to = event.key === 'Home' ? 0 : event.key === 'End' ? tabs.length - 1 : step ? (i + step + tabs.length) % tabs.length : null;
          if (to === null) return;
          event.preventDefault();
          showStep(to, true);
        });
      });
      const initialStep = location.hash.startsWith('#step-') ? tabs.findIndex(t => t.id === 'tab-' + location.hash.slice(6)) : 0;
      showStep(initialStep >= 0 ? initialStep : 0);
      addEventListener('load', () => setTimeout(() => panels.forEach(panel => $$('img', panel).forEach(img => { new Image().src = img.src; })), 1200));
    }

    // 2. Citations of this page's own figures
    $$('a.cite').forEach(link => link.addEventListener('click', event => {
      const target = document.getElementById(link.hash.slice(1));
      if (!target) return;
      event.preventDefault();
      const step = link.dataset.step;
      if (step) showStep(tabs.findIndex(tab => tab.id === 'tab-' + step));
      (step ? $('#fig3') : target).scrollIntoView({ behavior: 'smooth', block: step ? 'start' : 'center' });
      setTimeout(() => light($('figcaption', target)), 450);
    }));

    // 3. Interactive demo pills + Fig. 4 & Fig. 5
    const verdict = $('#screen-verdict');
    const chip = $('#screen-chip');
    const fig4 = $('#fig4');
    if (fig4 && $('.try-text')) {
      const badge = document.createElement('span');
      badge.className = 'demo-pill';
      badge.textContent = SAY.interactiveScreen;
      $('.try-text').prepend(badge);
    }
    $$('.choices button').forEach(button => button.addEventListener('click', () => {
      $$('.choices button').forEach(other => other.setAttribute('aria-pressed', other === button));
      const label = button.dataset.label;
      if (chip) {
        chip.className = 'chip ' + button.dataset.tone;
        chip.textContent = SAY.chip(label);
      }
      if (verdict) {
        verdict.textContent = button.classList.contains('suggested') ? SAY.taken(label) : SAY.other(label);
        light(verdict);
      }
    }));

    const fig5 = $('#fig5');
    if (fig5) {
      const badge = document.createElement('span');
      badge.className = 'demo-pill';
      badge.textContent = SAY.interactiveCite;
      fig5.prepend(badge);
    }
    $$('button.cite[data-quote]').forEach(button => button.addEventListener('click', () => {
      $$('button.cite[data-quote]').forEach(other => other.setAttribute('aria-pressed', other === button));
      $$('.sheet mark').forEach(mark => mark.classList.toggle('on', mark.id === button.dataset.quote));
      const mark = document.getElementById(button.dataset.quote);
      if (!mark) return;
      const box = mark.getBoundingClientRect();
      if (box.top < 80 || box.bottom > innerHeight - 40) mark.scrollIntoView({ behavior: 'smooth', block: 'center' });
    }));

    // 4. Homepage 27 tutorials (.guides) — calm 5-phase tabbed showcase
    const guides = $('.guides');
    if (guides) {
      const guideLinks = $$('a', guides);
      if (guideLinks.length >= 10) {
        const bar = document.createElement('div');
        bar.className = 'guides-bar';
        const tabList = document.createElement('div');
        tabList.className = 'guides-tabs';
        tabList.setAttribute('role', 'tablist');

        let phases = SAY.phases;
        let buttons = [];
        let activePhaseKey = '0';

        const renderPhaseTabs = () => {
          tabList.innerHTML = '';
          buttons = phases.map((ph, idx) => {
            const count = Math.max(0, Math.min(guideLinks.length, ph.range[1]) - ph.range[0]);
            const btn = document.createElement('button');
            btn.type = 'button';
            btn.setAttribute('role', 'tab');
            btn.dataset.phase = String(idx);
            btn.innerHTML = `${esc(ph.num)} ${esc(ph.name)}<small>${count}</small>`;
            btn.addEventListener('click', () => showPhase(btn.dataset.phase));
            return btn;
          });
          const allBtn = document.createElement('button');
          allBtn.type = 'button';
          allBtn.setAttribute('role', 'tab');
          allBtn.dataset.phase = 'all';
          allBtn.innerHTML = `${esc(SAY.guidesAll)}<small>${guideLinks.length}</small>`;
          allBtn.addEventListener('click', () => showPhase('all'));
          buttons.push(allBtn);
          buttons.forEach(b => tabList.appendChild(b));
          showPhase(activePhaseKey);
        };

        const showPhase = phaseKey => {
          activePhaseKey = phaseKey;
          buttons.forEach(b => b.setAttribute('aria-selected', b.dataset.phase === phaseKey));
          if (phaseKey === 'all') {
            guideLinks.forEach(a => { a.hidden = false; });
          } else {
            const ph = phases[Number(phaseKey)];
            if (!ph) return;
            const [start, end] = ph.range;
            guideLinks.forEach((a, i) => { a.hidden = i < start || i >= end; });
          }
        };

        const findBtn = document.createElement('button');
        findBtn.type = 'button';
        findBtn.className = 'guides-find';
        findBtn.innerHTML = `${ICON.search}<span>${esc(SAY.guidesFind)} (${esc(SHORTCUT_KEY)})</span>`;
        findBtn.addEventListener('click', () => openSearch(''));

        bar.append(tabList, findBtn);
        guides.parentNode.insertBefore(bar, guides);
        renderPhaseTabs();

        // Sync phase ranges dynamically with nav-{lang}.json if tutorials grow
        getNav().then(nav => {
          if (!nav || !Array.isArray(nav.parts)) return;
          let cursor = 0;
          const next = nav.parts.map(part => {
            const start = cursor;
            cursor += (part.entries || []).length;
            return { num: part.num, name: part.name, range: [start, cursor] };
          });
          if (cursor === guideLinks.length && next.length) {
            phases = next;
            renderPhaseTabs();
          }
        });
      }
    }

    // 5. CLI & MCP tool table quick read/write filter
    const toolTable = $('.tool-table');
    if (toolTable) {
      const rows = $$('tbody tr', toolTable);
      const writeCount = rows.filter(r => $('.w', r)).length;
      const readCount = rows.length - writeCount;
      const filterRow = document.createElement('div');
      filterRow.className = 'tool-filter';
      filterRow.innerHTML = `
        <div class="tool-pills" role="group">
          <button type="button" data-mode="all" aria-pressed="true">${esc(SAY.toolAll)} (${rows.length})</button>
          <button type="button" data-mode="read" aria-pressed="false">${esc(SAY.toolRead)} (${readCount})</button>
          <button type="button" data-mode="write" aria-pressed="false">${esc(SAY.toolWrite)} (${writeCount})</button>
        </div>
      `;
      toolTable.parentNode.insertBefore(filterRow, toolTable);
      const pills = $$('button', filterRow);
      pills.forEach(btn => btn.addEventListener('click', () => {
        const mode = btn.dataset.mode;
        pills.forEach(p => p.setAttribute('aria-pressed', p === btn));
        rows.forEach(r => {
          const isW = !!$('.w', r);
          r.hidden = (mode === 'read' && isW) || (mode === 'write' && !isW);
        });
      }));
    }

    // 6. FAQ deep link opening + Expand/Collapse all
    const faqWrap = $('.faq');
    function openAskedFaq() {
      const question = location.hash.length > 1 && document.getElementById(decodeURIComponent(location.hash.slice(1)));
      if (question && question.tagName === 'DETAILS') question.open = true;
    }
    openAskedFaq();
    addEventListener('hashchange', openAskedFaq);

    if (faqWrap) {
      const items = $$('details', faqWrap);
      if (items.length > 1) {
        const bar = document.createElement('div');
        bar.className = 'faq-bar';
        const btn = document.createElement('button');
        btn.type = 'button';
        const sync = () => {
          const allOpen = items.every(d => d.open);
          btn.textContent = allOpen ? SAY.faqCollapse : SAY.faqExpand;
        };
        sync();
        btn.addEventListener('click', () => {
          const open = !items.every(d => d.open);
          items.forEach(d => { d.open = open; });
          sync();
        });
        items.forEach(d => d.addEventListener('toggle', sync));
        bar.appendChild(btn);
        faqWrap.parentNode.insertBefore(bar, faqWrap);
      }
    }

    // 7. Downloads: visitor OS highlight & latest release.json
    const dlGrid = $('.dl-grid');
    if (dlGrid) {
      const os = MOBILE ? '' : /Mac/i.test(platform) ? 'mac' : /Win/i.test(platform) ? 'win' : /Linux/i.test(platform) ? 'linux' : '';
      const mine = os && $(`.dl[data-os=${os}]`);
      if (mine) mine.classList.add('mine');

      const WANTED = {
        mac: [/macos.*arm64/, /macos-universal/],
        'mac-intel': [/macos.*x64/, /macos-universal/],
        win: [/windows.*\.zip$/],
        'win-setup': [/windows.*setup\.exe$/],
        linux: [/linux/],
      };
      fetch(RELEASE).then(response => (response.ok ? response.json() : null)).then(release => {
        if (!release || !release.tag || !Array.isArray(release.assets)) return;
        const version = $('[data-version]');
        if (version) {
          version.textContent = release.tag;
          version.hidden = false;
        }
        const heroDl = $('#hero-download');
        if (heroDl) heroDl.textContent = SAY.hero(release.tag);
        const day = release.published ? SAY.day(new Date(release.published)) : '';
        const line = $('#release-line');
        if (line) {
          line.textContent = SAY.latest(release.tag, day);
          const notes = document.createElement('a');
          notes.href = release.url;
          notes.textContent = SAY.notes;
          line.append(notes, SAY.stop);
        }
        for (const [key, patterns] of Object.entries(WANTED)) {
          const asset = patterns.map(pattern => release.assets.find(a => pattern.test(a.name))).find(Boolean);
          if (!asset) {
            if (key === 'win-setup') $$(`[data-asset="${key}"], [data-file="${key}"], [data-with="${key}"]`).forEach(el => el.remove());
            continue;
          }
          const kind = (asset.name.match(/\.(dmg|zip|tar\.gz|exe)$/) || [])[1];
          const button = $(`[data-asset="${key}"]`);
          if (button) {
            button.href = asset.url;
            button.textContent = SAY.button(button.dataset.label || '', kind);
          }
          const fileEl = $(`[data-file="${key}"]`);
          if (fileEl) fileEl.textContent = `${asset.name}${SAY.gap}${(asset.size / 1048576).toFixed(1)} MB`;
        }
      }).catch(() => {});
    }
  }

  // ---- Lazy-loaded BYOK Web Assistant entry (ask.js) ----
  let askFab = null;
  let askLoadPromise = null;

  function loadAsk() {
    if (window.__wispAsk) return Promise.resolve(window.__wispAsk);
    if (!askLoadPromise) {
      askLoadPromise = new Promise(resolve => {
        const s = document.createElement('script');
        s.src = new URL('ask.js', SITE_ROOT).href;
        s.onload = () => resolve(window.__wispAsk || null);
        s.onerror = () => { askLoadPromise = null; resolve(null); };
        document.head.appendChild(s);
      });
    }
    return askLoadPromise;
  }

  async function openAsk(initialQuestion) {
    const ctrl = await loadAsk();
    if (ctrl) ctrl.open(initialQuestion || '');
  }

  function updateAskFab({ configured, busy, open }) {
    if (!askFab) return;
    askFab.hidden = !!open;
    askFab.classList.toggle('is-busy', !!busy);
    const dot = $('.ask-fab-dot', askFab);
    if (dot) dot.hidden = !(configured || busy);
    const label = $('.ask-fab-label', askFab);
    if (label) label.textContent = busy ? SAY.askFabBusy : SAY.askFab;
  }

  function initAskEntry() {
    window.__wispSite = {
      SITE_ROOT,
      IS_EN,
      getSearchIndex,
      SYNONYMS,
      esc,
      copyText,
      navigateToSource,
      updateAskFab,
    };

    askFab = document.createElement('button');
    askFab.type = 'button';
    askFab.className = 'ask-fab';
    askFab.setAttribute('aria-label', SAY.askFabAria);
    askFab.title = SAY.askFabAria;
    let hasKey = false;
    try { hasKey = !!(sessionStorage.getItem('wisp-ask-key') || localStorage.getItem('wisp-ask-key')); } catch (_) {}
    askFab.innerHTML = `${ICON.spark}<span class="ask-fab-label">${esc(SAY.askFab)}</span><span class="ask-fab-dot"${hasKey ? '' : ' hidden'}></span>`;
    askFab.addEventListener('pointerenter', () => loadAsk(), { once: true });
    askFab.addEventListener('click', () => openAsk(''));
    document.body.appendChild(askFab);

    // Keep the assistant drawer open seamlessly after jumping to a citation on another page
    try {
      if (sessionStorage.getItem('wisp-ask-open') === '1' && innerWidth >= 768) {
        openAsk('');
      }
    } catch (_) {}
  }

  // ---- Boot ----
  initTopBar();
  initHomePage();
  initShelfPage();
  initTutorialPage();
  initLightbox();
  initCodeAndAnchors();
  initAskEntry();
  runArrivalHighlight();
})();
