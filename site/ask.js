// Zero-backend BYOK documentation assistant for Wisp Study's static site.
// Loaded lazily by site.js when the visitor opens the assistant drawer or hands
// off a query from ⌘K search. Runs 100% in the browser: retrieves matching
// sections from search-{zh,en}.json, streams answers directly from the user's
// configured model API (OpenAI chat/completions, Anthropic Messages, or OpenAI
// Responses), and turns every [S1] citation into a clickable jump + highlight.
(() => {
  const api = window.__wispSite;
  if (!api) return;

  const { SITE_ROOT, IS_EN, getSearchIndex, SYNONYMS, esc, copyText, navigateToSource } = api;
  const $ = (sel, root = document) => root.querySelector(sel);
  const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];

  const CFG_KEY = 'wisp-ask-cfg';
  const KEY_KEY = 'wisp-ask-key';
  const CHAT_KEY = 'wisp-ask-chat-' + (IS_EN ? 'en' : 'zh');
  const OPEN_KEY = 'wisp-ask-open';

  const PRESETS = [
    { id: 'deepseek', label: 'DeepSeek', protocol: 'openai-chat', baseUrl: 'https://api.deepseek.com/v1', model: 'deepseek-chat' },
    { id: 'openai', label: 'OpenAI', protocol: 'openai-chat', baseUrl: 'https://api.openai.com/v1', model: 'gpt-4o-mini' },
    { id: 'openrouter', label: 'OpenRouter', protocol: 'openai-chat', baseUrl: 'https://openrouter.ai/api/v1', model: 'openai/gpt-4o-mini' },
    { id: 'anthropic', label: 'Claude', protocol: 'anthropic', baseUrl: 'https://api.anthropic.com/v1', model: 'claude-sonnet-4-20250514' },
    { id: 'gemini', label: 'Gemini', protocol: 'openai-chat', baseUrl: 'https://generativelanguage.googleapis.com/v1beta/openai', model: 'gemini-2.5-flash' },
    { id: 'custom', label: IS_EN ? 'Custom / Local' : '自定义 / 本地', protocol: 'openai-chat', baseUrl: '', model: '' },
  ];

  const T = IS_EN ? {
    title: 'Docs Assistant',
    unsetModel: 'Configure API',
    newChat: 'New',
    settings: 'API',
    close: 'Close assistant',
    privacyHead: 'ZERO BACKEND · BROWSER DIRECT',
    privacyBody: 'No Wisp Study server sits in the middle. Requests go straight from your browser to the API below, sending only your question and the few matching documentation excerpts. Your API key stays strictly in this browser.',
    presets: 'QUICK PRESETS',
    protocol: 'Protocol',
    protoChat: 'OpenAI-compatible (/chat/completions)',
    protoAnthropic: 'Anthropic Messages (/v1/messages)',
    protoResponses: 'OpenAI Responses (/v1/responses)',
    baseUrl: 'Base URL',
    baseUrlHint: 'e.g. https://api.deepseek.com/v1',
    model: 'Model',
    modelHint: 'e.g. deepseek-chat',
    apiKey: 'API Key',
    apiKeyHint: 'Optional for local Ollama',
    showKey: 'Show',
    hideKey: 'Hide',
    sessionOnly: 'Keep key for this session only (cleared automatically when tab closes)',
    testBtn: 'Test connection',
    testing: 'Testing…',
    saveBtn: 'Save & ask',
    clearKey: 'Clear saved key',
    clearedKey: 'Saved API key cleared from this browser.',
    needUrlModel: 'Please enter both Base URL and Model name.',
    needKey: 'Please enter an API key (only optional for localhost endpoints).',
    testOk: ms => `Connected (${ms} ms). Ready to ask.`,
    emptyTitleUnset: 'Ask the 27 tutorials with your own API',
    emptyBodyUnset: 'Connect an OpenAI-compatible, Anthropic, or Responses endpoint in your browser. Answers cite the exact tutorial sections and FAQs—click any citation to jump there and highlight the quote.',
    emptyTitleSet: 'Ask anything about Wisp Study',
    emptyBodySet: 'Every answer retrieves relevant sections from the 27 tutorials, tool reference and FAQ, and links back to the exact paragraph.',
    configureNow: 'Configure web API',
    pageCtxLabel: title => `Prioritize current page: ${title}`,
    placeholder: 'Ask about Wisp Study workflows, tools, or FAQ…',
    placeholderUnset: 'Configure your API first, or type a question…',
    send: 'Send',
    stop: 'Stop',
    disclaimer: 'Generated directly by your configured model; click citations to verify against the page.',
    ctxSummary: n => `Read ${n} site sections · inspect`,
    copy: 'Copy',
    copied: 'Copied ✓',
    retry: 'Retry',
    stopped: 'Generation stopped.',
    openConfig: 'Check API settings',
    errCors: url => `Browser blocked the request (CORS or unreachable host: ${url}). Direct browser calls require the API provider to send CORS headers. Try a CORS-enabled provider (DeepSeek, OpenAI, OpenRouter, Claude, Gemini) or add Access-Control-Allow-Origin to your proxy.`,
    errAuth: code => `Authentication failed (HTTP ${code}). Please check your API key and account permissions.`,
    errNotFound: url => `Endpoint or model not found (HTTP 404 at ${url}). Double-check the Base URL and Model name.`,
    errRate: 'Rate limit or quota exceeded (HTTP 429). Please retry shortly or check your API balance.',
    errHttp: (code, msg) => `Request failed (HTTP ${code})${msg ? ': ' + msg : ''}.`,
    errNoIndex: 'Could not load the site search index. Please make sure the built site is served over HTTP.',
    starters: pageTitle => [
      ...(pageTitle ? [`Summarize the key workflows covered in “${pageTitle}”.`] : []),
      'Which features work completely offline without configuring an AI model?',
      'How do I migrate my existing Zotero library with tags and PDFs?',
      'How do I connect Wisp Study to Claude Code via MCP?',
      'If I copy a paper to another library, does the PDF take double disk space?',
    ].slice(0, 4),
  } : {
    title: '文档助手',
    unsetModel: '配置 API',
    newChat: '新对话',
    settings: '配置',
    close: '关闭助手',
    privacyHead: '无后端中转 · 浏览器直连',
    privacyBody: '本站没有后端服务器。请求直接从你的浏览器发往下方填写的模型服务，只发送你的问题和从本站检索到的几段相关教程；API Key 仅保存在当前浏览器中，随时可清除。',
    presets: '常用服务商预设',
    protocol: '接口协议',
    protoChat: 'OpenAI 兼容（/chat/completions）',
    protoAnthropic: 'Anthropic Messages（/v1/messages）',
    protoResponses: 'OpenAI Responses（/v1/responses）',
    baseUrl: '服务地址（Base URL）',
    baseUrlHint: '如 https://api.deepseek.com/v1',
    model: '模型名',
    modelHint: '如 deepseek-chat',
    apiKey: 'API Key',
    apiKeyHint: '本机 Ollama 可留空',
    showKey: '显示',
    hideKey: '隐藏',
    sessionOnly: '仅本次会话记住 Key（关闭标签页后自动清除）',
    testBtn: '测试连接',
    testing: '测试中…',
    saveBtn: '保存并提问',
    clearKey: '清除已存 Key',
    clearedKey: '已从当前浏览器清除保存的 API Key。',
    needUrlModel: '请先填写服务地址和模型名。',
    needKey: '请填写 API Key（仅本机 localhost 接口可留空）。',
    testOk: ms => `连接成功（${ms} ms），可以直接提问了。`,
    emptyTitleUnset: '接上你自己的网页 API，直接问文档',
    emptyBodyUnset: '支持 OpenAI 兼容、Anthropic 和 OpenAI Responses 三种协议，全程在浏览器本地检索 27 篇教程、工具表与常见问题并直连模型。每个结论都带可点开的出处，点开高亮原文。',
    emptyTitleSet: '关于 Wisp Study，想问什么？',
    emptyBodySet: '每次提问会先从本站 27 篇教程、命令行工具与问答中检索相关小节作为依据，回答里的出处点开即定位高亮。',
    configureNow: '配置网页 API',
    pageCtxLabel: title => `优先结合当前页：${title}`,
    placeholder: '问问怎么用 Wisp Study，如迁入 Zotero、配置 MCP、对照译文…',
    placeholderUnset: '先配置网页 API，或直接输入你想问的问题…',
    send: '发送',
    stop: '停止',
    disclaimer: '回答由你配置的模型直接生成，关键细节请点击出处核对原页。',
    ctxSummary: n => `本次参考了 ${n} 处本站内容 · 展开核对`,
    copy: '复制',
    copied: '已复制 ✓',
    retry: '重试',
    stopped: '已停止生成。',
    openConfig: '检查 API 配置',
    errCors: url => `浏览器未能连接到接口（CORS 跨域拦截或地址不可达：${url}）。网页直连需要服务端返回 CORS 允许头，建议改用支持浏览器直连的服务商（如 DeepSeek、OpenAI、OpenRouter、Claude、Gemini），或在自建代理加上 Access-Control-Allow-Origin 响应头。`,
    errAuth: code => `认证失败（HTTP ${code}），请检查 API Key 是否正确或账户权限是否充足。`,
    errNotFound: url => `接口地址或模型名不存在（HTTP 404，请求地址：${url}），请核对 Base URL 与模型名。`,
    errRate: '触发请求频率限制或余额不足（HTTP 429），请稍后重试或检查账户额度。',
    errHttp: (code, msg) => `请求失败（HTTP ${code}）${msg ? '：' + msg : ''}。`,
    errNoIndex: '未能加载站点检索索引，请在构建后的 HTTP 站点中使用。',
    starters: pageTitle => [
      ...(pageTitle ? [`总结一下「${pageTitle}」这篇教程里的核心操作步骤`] : []),
      '没有配置 AI 模型，Wisp Study 也能用哪些功能？',
      '如何把 Zotero 里的文献、标签和 PDF 迁移进来？',
      '怎么在 Claude Code 里通过 MCP 接入文献库？',
      '把文献复制到另一个文献库，PDF 会多占一份磁盘空间吗？',
    ].slice(0, 4),
  };

  // Common Chinese stopwords ignored during bigram extraction
  const ZH_STOP = new Set([
    '怎么', '怎样', '如何', '可以', '能够', '能否', '是否', '什么', '哪些', '哪个', '哪里',
    '请问', '一下', '有没有', '为什么', '为何', '怎么用', '能不能', '会不会', '是不是',
    '一个', '这个', '那个', '一些', '以及', '或者', '还是', '如果', '然后', '但是', '不过',
    '里面', '时候', '的话', '关于', '需要', '使用', '支持', '进行', '通过', '自己', '我的',
    '我们', '你们', '他们', '这里', '那里', '这样', '那样', '现在', '以后', '之前', '之后',
  ]);
  const EN_STOP = new Set([
    'the', 'and', 'for', 'with', 'that', 'this', 'from', 'into', 'how', 'what', 'when',
    'where', 'why', 'can', 'does', 'are', 'you', 'your', 'about', 'have', 'will', 'use',
    'using', 'wisp', 'study',
  ]);

  const ICON_SPARK = '<svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 1.6 9.6 6.4 14.4 8 9.6 9.6 8 14.4 6.4 9.6 1.6 8 6.4 6.4Z"/></svg>';

  // ---- Config persistence ----
  function loadConfig() {
    let base = { preset: 'deepseek', protocol: 'openai-chat', baseUrl: 'https://api.deepseek.com/v1', model: 'deepseek-chat', sessionOnly: true };
    try {
      const saved = JSON.parse(localStorage.getItem(CFG_KEY) || 'null');
      if (saved && typeof saved === 'object') base = { ...base, ...saved };
    } catch (_) {}
    let apiKey = '';
    try {
      apiKey = sessionStorage.getItem(KEY_KEY) || localStorage.getItem(KEY_KEY) || '';
    } catch (_) {}
    return { ...base, apiKey };
  }

  function saveConfig(cfg) {
    const meta = {
      preset: cfg.preset || 'custom',
      protocol: cfg.protocol || 'openai-chat',
      baseUrl: (cfg.baseUrl || '').trim(),
      model: (cfg.model || '').trim(),
      sessionOnly: !!cfg.sessionOnly,
    };
    try { localStorage.setItem(CFG_KEY, JSON.stringify(meta)); } catch (_) {}
    try {
      if (cfg.sessionOnly) {
        localStorage.removeItem(KEY_KEY);
        if (cfg.apiKey) sessionStorage.setItem(KEY_KEY, cfg.apiKey);
        else sessionStorage.removeItem(KEY_KEY);
      } else {
        sessionStorage.removeItem(KEY_KEY);
        if (cfg.apiKey) localStorage.setItem(KEY_KEY, cfg.apiKey);
        else localStorage.removeItem(KEY_KEY);
      }
    } catch (_) {}
  }

  function clearSavedKey() {
    try { sessionStorage.removeItem(KEY_KEY); } catch (_) {}
    try { localStorage.removeItem(KEY_KEY); } catch (_) {}
  }

  function isLocalUrl(url) {
    return /^https?:\/\/(localhost|127\.0\.0\.1|\[::1\])(?::\d+)?/i.test((url || '').trim());
  }

  function isConfigured(cfg) {
    if (!cfg.baseUrl || !cfg.model) return false;
    return !!cfg.apiKey || isLocalUrl(cfg.baseUrl);
  }

  function resolveEndpoint(protocol, baseUrl) {
    const clean = (baseUrl || '').trim().replace(/\/+$/, '');
    if (!clean) return '';
    if (protocol === 'anthropic') {
      if (/\/messages$/i.test(clean)) return clean;
      if (/\/v1$/i.test(clean)) return clean + '/messages';
      return clean + '/v1/messages';
    }
    if (protocol === 'openai-responses') {
      if (/\/responses$/i.test(clean)) return clean;
      return clean + '/responses';
    }
    // openai-chat
    if (/\/chat\/completions$/i.test(clean)) return clean;
    return clean + '/chat/completions';
  }

  // ---- Chat persistence (sessionStorage keeps thread across citation jumps) ----
  function loadMessages() {
    try {
      const arr = JSON.parse(sessionStorage.getItem(CHAT_KEY) || '[]');
      return Array.isArray(arr) ? arr : [];
    } catch (_) {
      return [];
    }
  }

  function persistMessages(msgs) {
    try {
      // Trim bodies in stored sources so sessionStorage stays compact
      const slim = msgs.slice(-20).map(m => ({
        ...m,
        sources: Array.isArray(m.sources) ? m.sources.map(({ body, ...rest }) => rest) : undefined,
      }));
      sessionStorage.setItem(CHAT_KEY, JSON.stringify(slim));
    } catch (_) {}
  }

  // ---- Client-side bilingual RAG retriever ----
  function extractQuerySignals(text) {
    const lower = (text || '').toLowerCase();
    const literals = new Set();
    const synonyms = new Set();

    // 1. Alphanumeric / English words & numbers (e.g. zotero, 800%, mcp, .bib, jcr)
    const latinMatches = lower.match(/[a-z0-9][a-z0-9_.%-]*/g) || [];
    for (const w of latinMatches) {
      if (w.length >= 2 && !EN_STOP.has(w)) literals.add(w);
    }

    // 2. Domain dictionary substring hits (great for unspaced Chinese questions!)
    for (const group of SYNONYMS) {
      const matched = group.filter(term => term.length >= 2 ? lower.includes(term) : (lower.includes(term) && /[\u4e00-\u9fff]/.test(term)));
      if (matched.length) {
        for (const m of matched) literals.add(m);
        for (const s of group) {
          if (!literals.has(s)) synonyms.add(s);
        }
      }
    }

    // 3. CJK character bigrams & trigrams from Chinese runs
    const cjkRuns = lower.match(/[\u4e00-\u9fff]+/g) || [];
    for (const run of cjkRuns) {
      if (run.length <= 4 && !ZH_STOP.has(run)) literals.add(run);
      for (let i = 0; i <= run.length - 2; i++) {
        const bi = run.slice(i, i + 2);
        if (!ZH_STOP.has(bi)) literals.add(bi);
      }
      for (let i = 0; i <= run.length - 3; i++) {
        const tri = run.slice(i, i + 3);
        if (!ZH_STOP.has(tri)) literals.add(tri);
      }
    }

    return {
      literals: [...literals],
      synonyms: [...synonyms],
    };
  }

  function currentPageRelPath() {
    const rootPath = SITE_ROOT.pathname.replace(/\/+$/, '');
    let p = location.pathname;
    if (rootPath && p.startsWith(rootPath)) p = p.slice(rootPath.length);
    p = p.replace(/^\/+/, '');
    return p || 'index.html';
  }

  function currentTutorialTitle() {
    if (!document.body.classList.contains('is-tutorial')) return '';
    const h1 = $('main h1');
    if (!h1) return '';
    const raw = h1.textContent.trim();
    const cut = [raw.indexOf('：'), raw.indexOf(': ')].filter(x => x > 0);
    return cut.length ? raw.slice(0, Math.min(...cut)).trim() : raw;
  }

  async function retrieveContext(question, prevUserQ, boostPage) {
    const index = await getSearchIndex();
    if (!index || !Array.isArray(index)) return null;

    const sig = extractQuerySignals(question);
    const prevSig = prevUserQ ? extractQuerySignals(prevUserQ) : { literals: [], synonyms: [] };
    const pageRel = currentPageRelPath();

    const scored = [];
    for (const item of index) {
      const title = (item.t || '').toLowerCase();
      const parent = (item.p || '').toLowerCase();
      const group = (item.g || '').toLowerCase();
      const body = (item.b || '').toLowerCase();
      let score = 0;

      for (const tok of sig.literals) {
        const weight = tok.length >= 3 ? 1.35 : 1;
        if (title.includes(tok)) score += 26 * weight;
        if (parent.includes(tok)) score += 11 * weight;
        if (group.includes(tok)) score += 7 * weight;
        if (body.includes(tok)) score += 8 * weight;
      }
      for (const syn of sig.synonyms) {
        if (title.includes(syn)) score += 9;
        else if (body.includes(syn)) score += 3.5;
      }
      // Subtle follow-up continuity from previous turn
      for (const tok of prevSig.literals.slice(0, 8)) {
        if (title.includes(tok)) score += 5;
        else if (body.includes(tok)) score += 2;
      }

      // Boost current tutorial page sections when requested
      const itemPath = (item.u || '').split('#')[0];
      const onCurrent = boostPage && pageRel.includes('tutorials/') && itemPath === pageRel;
      if (onCurrent) {
        score += score > 0 ? 28 : 14;
      }

      // Mild bonus for direct FAQ, CLI tools and specific sections (with anchors)
      if (score > 0 && (item.k === 'f' || item.k === 'c')) score += 6;
      if (score > 0 && item.k === 't') score += 4;

      if (score > 0) scored.push({ item, score, onCurrent });
    }

    scored.sort((a, b) => b.score - a.score);

    // Diversity selection: max 9 sources, at most 3 from the same tutorial page (unless current page)
    const picked = [];
    const perPage = new Map();
    let charBudget = 0;
    const MAX_CHARS = 14000;

    for (const { item, onCurrent } of scored) {
      if (picked.length >= 9) break;
      const pageKey = (item.u || '').split('#')[0];
      const count = perPage.get(pageKey) || 0;
      const cap = onCurrent ? 5 : 3;
      if (count >= cap) continue;
      const snippet = (item.b || '').slice(0, 1800);
      if (charBudget + snippet.length > MAX_CHARS && picked.length >= 4) continue;
      perPage.set(pageKey, count + 1);
      charBudget += snippet.length;
      picked.push({
        sid: `S${picked.length + 1}`,
        badge: item.n || item.g || '',
        title: item.t || '',
        crumb: item.k === 'p' ? item.g : [item.g, item.p].filter(Boolean).join(' · '),
        url: item.u,
        body: snippet,
      });
    }

    // Fallback: if nothing matched at all (e.g. very broad greeting), include overview items
    if (!picked.length) {
      const defaults = index.filter(x => x.k === 'i' || x.k === 'f').slice(0, 6);
      defaults.forEach((item, i) => {
        picked.push({
          sid: `S${i + 1}`,
          badge: item.n || item.g || '',
          title: item.t || '',
          crumb: [item.g, item.p].filter(Boolean).join(' · '),
          url: item.u,
          body: (item.b || '').slice(0, 1400),
        });
      });
    }

    return picked;
  }

  function buildSystemPrompt(sources) {
    const contextText = sources.map(s => {
      const head = `[${s.sid}] ${s.badge ? s.badge + ' · ' : ''}${s.title}${s.crumb ? ' (' + s.crumb + ')' : ''}`;
      return `${head}\n${s.body}`;
    }).join('\n\n---\n\n');

    if (IS_EN) {
      return `You are the documentation assistant on Wisp Study's official website.
Answer the user's question accurately, concisely, and strictly based on the Wisp Study documentation excerpts provided below.
Rules:
1. Cite supporting excerpts inline using [S1], [S2], or [S1 "short verbatim phrase from the excerpt"] so the reader can click to jump directly to that section and highlight the quote.
2. Put key verbatim phrases inside quotes when citing specific facts (keep quoted phrases short, 3-8 words, matching the excerpt verbatim).
3. If the provided excerpts do not cover a detail, state honestly that it is not documented in these excerpts instead of guessing.
4. Reply in the same language the user asked in (default English). Use clear Markdown (short paragraphs, bullet lists, inline code for commands/paths).

Documentation excerpts:
${contextText}`;
    }
    return `你是 Wisp Study 官方网站上的文档助手。
请严格依据下方提供的 Wisp Study 教程、工具与问答摘录，简洁、准确地回答用户的问题。
规则：
1. 每个关键结论后面用 [S1]、[S2] 或 [S1 "摘录里的简短原句"] 标明出处，方便读者点击直接跳到对应教程小节并高亮原文。
2. 引用原句时请保持简短（6–18 个字），并且逐字来自对应摘录，不要改写引号里的字。
3. 如果提供的摘录里没有涵盖某项细节，请如实说明文档未提及，不要编造菜单名、快捷键或参数。
4. 使用与用户提问相同的语言作答（默认简体中文），用清晰的 Markdown 排版（短段落、要点列表、命令和文件名用行内代码）。

本站参考摘录：
${contextText}`;
  }

  // ---- 3-Protocol Direct-Browser Streaming Client ----
  function classifyError(err, status, bodyText, endpoint) {
    if (err && err.name === 'AbortError') return { aborted: true, message: T.stopped };
    if (status) {
      let detail = '';
      try {
        const j = JSON.parse(bodyText);
        detail = (j.error && (j.error.message || j.error)) || j.message || j.detail || '';
        if (typeof detail !== 'string') detail = JSON.stringify(detail);
      } catch (_) {
        detail = (bodyText || '').trim().slice(0, 180);
      }
      if (status === 401 || status === 403) return { message: T.errAuth(status) + (detail ? ` (${detail})` : '') };
      if (status === 404) return { message: T.errNotFound(endpoint) + (detail ? ` (${detail})` : '') };
      if (status === 429) return { message: T.errRate + (detail ? ` (${detail})` : '') };
      return { message: T.errHttp(status, detail) };
    }
    return { message: T.errCors(endpoint) };
  }

  function buildRequest(cfg, systemPrompt, history, stream, maxTokens) {
    const endpoint = resolveEndpoint(cfg.protocol, cfg.baseUrl);
    const headers = { 'Content-Type': 'application/json' };
    let body;

    if (cfg.protocol === 'anthropic') {
      if (cfg.apiKey) headers['x-api-key'] = cfg.apiKey;
      headers['anthropic-version'] = '2023-06-01';
      headers['anthropic-dangerous-direct-browser-access'] = 'true';
      body = {
        model: cfg.model,
        max_tokens: maxTokens || 2048,
        system: systemPrompt,
        messages: history.map(m => ({ role: m.role, content: m.content })),
        stream,
      };
    } else if (cfg.protocol === 'openai-responses') {
      if (cfg.apiKey) headers['Authorization'] = `Bearer ${cfg.apiKey}`;
      body = {
        model: cfg.model,
        instructions: systemPrompt,
        input: history.map(m => ({ role: m.role, content: m.content })),
        stream,
      };
      if (maxTokens) body.max_output_tokens = maxTokens;
    } else {
      if (cfg.apiKey) headers['Authorization'] = `Bearer ${cfg.apiKey}`;
      body = {
        model: cfg.model,
        messages: [
          { role: 'system', content: systemPrompt },
          ...history.map(m => ({ role: m.role, content: m.content })),
        ],
        stream,
        temperature: 0.2,
      };
      if (maxTokens) body.max_tokens = maxTokens;
    }

    return { endpoint, headers, body: JSON.stringify(body) };
  }

  function extractNonStreamText(protocol, data) {
    if (!data || typeof data !== 'object') return '';
    if (protocol === 'anthropic') {
      return (data.content || []).filter(b => b.type === 'text').map(b => b.text).join('');
    }
    if (protocol === 'openai-responses') {
      if (typeof data.output_text === 'string') return data.output_text;
      return (data.output || []).flatMap(o => o.content || []).filter(c => c.text).map(c => c.text).join('');
    }
    return data.choices?.[0]?.message?.content || '';
  }

  function extractStreamDelta(protocol, payload) {
    if (!payload || typeof payload !== 'object') return '';
    if (protocol === 'anthropic') {
      if (payload.type === 'error') throw new Error(payload.error?.message || 'Anthropic stream error');
      if (payload.type === 'content_block_delta' && payload.delta?.type === 'text_delta') return payload.delta.text || '';
      return '';
    }
    if (protocol === 'openai-responses') {
      if (payload.type === 'response.failed') throw new Error(payload.response?.error?.message || 'Response failed');
      if (payload.type === 'response.output_text.delta') return payload.delta || '';
      return '';
    }
    // openai-chat
    if (payload.error) throw new Error(payload.error.message || JSON.stringify(payload.error));
    return payload.choices?.[0]?.delta?.content || '';
  }

  async function callModel(cfg, systemPrompt, history, { stream = true, maxTokens, signal, onDelta } = {}) {
    const { endpoint, headers, body } = buildRequest(cfg, systemPrompt, history, stream, maxTokens);
    let res;
    try {
      res = await fetch(endpoint, { method: 'POST', headers, body, signal });
    } catch (err) {
      throw classifyError(err, 0, '', endpoint);
    }

    if (!res.ok) {
      const txt = await res.text().catch(() => '');
      throw classifyError(null, res.status, txt, endpoint);
    }

    const ctype = (res.headers.get('content-type') || '').toLowerCase();
    if (!stream || !res.body || ctype.includes('application/json')) {
      const json = await res.json();
      const full = extractNonStreamText(cfg.protocol, json);
      if (full && onDelta) onDelta(full);
      return full;
    }

    const reader = res.body.getReader();
    const decoder = new TextDecoder('utf-8');
    let buf = '';
    let acc = '';

    const processLine = line => {
      const trimmed = line.trim();
      if (!trimmed || trimmed.startsWith(':')) return;
      if (!trimmed.startsWith('data:')) return;
      const raw = trimmed.slice(5).trim();
      if (!raw || raw === '[DONE]') return;
      let parsed;
      try { parsed = JSON.parse(raw); } catch (_) { return; }
      const delta = extractStreamDelta(cfg.protocol, parsed);
      if (delta) {
        acc += delta;
        if (onDelta) onDelta(acc);
      }
    };

    try {
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        buf += decoder.decode(value, { stream: true });
        const lines = buf.split(/\r?\n/);
        buf = lines.pop() || '';
        for (const line of lines) processLine(line);
      }
      buf += decoder.decode();
      if (buf) processLine(buf);
    } catch (err) {
      if (err && err.name === 'AbortError') throw { aborted: true, message: T.stopped };
      if (err && err.message && !err.status) throw { message: err.message };
      throw classifyError(err, 0, '', endpoint);
    }

    return acc;
  }

  // ---- XSS-safe Markdown + clickable [S1] citation renderer ----
  function renderInline(raw, sourceMap, citedSet) {
    // 1. Protect inline code spans
    const codes = [];
    let s = raw.replace(/`([^`]+)`/g, (_, code) => {
      const id = codes.push(`<code>${esc(code)}</code>`) - 1;
      return `\u0000CODE${id}\u0000`;
    });

    // 2. Protect citations: [S1 "quote"], [S1 “quote”], [S1, S2]
    const cites = [];
    const citeRe = /\[(S\d+(?:\s*[,，、]\s*S\d+)*)(?:\s+["“「]([^"”」]{1,120})["”」])?\]/g;
    s = s.replace(citeRe, (full, idsPart, quote) => {
      const ids = idsPart.split(/[,，、\s]+/).filter(Boolean);
      const btns = ids.map(sid => {
        const src = sourceMap.get(sid);
        if (!src) return esc(`[${sid}]`);
        citedSet.add(sid);
        const label = quote ? `${sid} “${quote}”` : sid;
        const tip = `${src.badge ? src.badge + ' · ' : ''}${src.title}`;
        return `<button type="button" class="cite" data-sid="${esc(sid)}" data-quote="${esc(quote || '')}" title="${esc(tip)}">${esc(label)}</button>`;
      }).join(' ');
      const id = cites.push(btns) - 1;
      return `\u0000CITE${id}\u0000`;
    });

    // 3. Protect Markdown links (safe URLs only)
    const links = [];
    s = s.replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (_, label, href) => {
      const safe = /^(https?:\/\/|\/|#|\.\.?\/|[a-z0-9_-]+\.html)/i.test(href);
      if (!safe) return esc(label);
      const id = links.push(`<a href="${esc(href)}" target="_blank" rel="noopener">${esc(label)}</a>`) - 1;
      return `\u0000LINK${id}\u0000`;
    });

    // 4. Escape remaining HTML, then apply bold & italic
    s = esc(s);
    s = s.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>');
    s = s.replace(/(^|[^\w*])\*([^*\n]+)\*(?!\w)/g, '$1<em>$2</em>');

    // 5. Restore protected spans
    s = s.replace(/\u0000LINK(\d+)\u0000/g, (_, i) => links[Number(i)]);
    s = s.replace(/\u0000CITE(\d+)\u0000/g, (_, i) => cites[Number(i)]);
    s = s.replace(/\u0000CODE(\d+)\u0000/g, (_, i) => codes[Number(i)]);
    return s;
  }

  function renderMarkdown(text, sources, streaming) {
    const sourceMap = new Map((sources || []).map(s => [s.sid, s]));
    const citedSet = new Set();
    const lines = String(text || '').replace(/\r\n/g, '\n').split('\n');
    const out = [];
    let i = 0;

    while (i < lines.length) {
      const line = lines[i];

      // Fenced code block
      if (/^```/.test(line.trim())) {
        const codeLines = [];
        i++;
        while (i < lines.length && !/^```/.test(lines[i].trim())) {
          codeLines.push(lines[i]);
          i++;
        }
        if (i < lines.length) i++;
        out.push(`<pre><code>${esc(codeLines.join('\n'))}</code></pre>`);
        continue;
      }

      if (!line.trim()) { i++; continue; }

      // Heading
      const hm = line.match(/^(#{1,4})\s+(.+)$/);
      if (hm) {
        const tag = hm[1].length <= 3 ? 'h3' : 'h4';
        out.push(`<${tag}>${renderInline(hm[2], sourceMap, citedSet)}</${tag}>`);
        i++;
        continue;
      }

      // Unordered list
      if (/^\s*[-*•]\s+/.test(line)) {
        const items = [];
        while (i < lines.length && /^\s*[-*•]\s+/.test(lines[i])) {
          items.push(`<li>${renderInline(lines[i].replace(/^\s*[-*•]\s+/, ''), sourceMap, citedSet)}</li>`);
          i++;
        }
        out.push(`<ul>${items.join('')}</ul>`);
        continue;
      }

      // Ordered list
      if (/^\s*\d+[.)]\s+/.test(line)) {
        const items = [];
        while (i < lines.length && /^\s*\d+[.)]\s+/.test(lines[i])) {
          items.push(`<li>${renderInline(lines[i].replace(/^\s*\d+[.)]\s+/, ''), sourceMap, citedSet)}</li>`);
          i++;
        }
        out.push(`<ol>${items.join('')}</ol>`);
        continue;
      }

      // Paragraph (join contiguous plain lines)
      const para = [];
      while (
        i < lines.length &&
        lines[i].trim() &&
        !/^```/.test(lines[i].trim()) &&
        !/^#{1,4}\s+/.test(lines[i]) &&
        !/^\s*[-*•]\s+/.test(lines[i]) &&
        !/^\s*\d+[.)]\s+/.test(lines[i])
      ) {
        para.push(lines[i]);
        i++;
      }
      out.push(`<p>${renderInline(para.join('\n'), sourceMap, citedSet).replace(/\n/g, '<br>')}</p>`);
    }

    if (streaming) {
      if (out.length) {
        out[out.length - 1] = out[out.length - 1].replace(/(<\/(?:p|li|h3|h4)>)$/, '<span class="ask-cursor"></span>$1');
      } else {
        out.push('<p><span class="ask-cursor"></span></p>');
      }
    }

    return { html: out.join(''), cited: [...citedSet] };
  }

  // ---- Drawer UI Controller ----
  let cfg = loadConfig();
  let messages = loadMessages();
  let controller = null;
  let pendingQuestion = '';
  let showingSettings = false;
  let isOpen = false;

  const backdrop = document.createElement('div');
  backdrop.className = 'ask-backdrop';

  const drawer = document.createElement('aside');
  drawer.className = 'ask-drawer';
  drawer.setAttribute('aria-label', T.title);
  drawer.innerHTML = `
    <div class="ask-head">
      <div class="ask-head-id">
        ${ICON_SPARK}
        <span class="ask-head-title">${esc(T.title)}</span>
        <button type="button" class="ask-model-pill"></button>
      </div>
      <div class="ask-head-acts">
        <button type="button" class="ask-hbtn ask-new">${esc(T.newChat)}</button>
        <button type="button" class="ask-hbtn ask-cfg-btn" aria-pressed="false">${esc(T.settings)}</button>
        <button type="button" class="ask-hbtn icon ask-close" aria-label="${esc(T.close)}">×</button>
      </div>
    </div>

    <div class="ask-settings" hidden>
      <div class="ask-privacy"><b>${esc(T.privacyHead)}</b>${esc(T.privacyBody)}</div>
      <div>
        <span class="ask-presets-label">${esc(T.presets)}</span>
        <div class="ask-presets">
          ${PRESETS.map(p => `<button type="button" data-preset="${esc(p.id)}" aria-pressed="false">${esc(p.label)}</button>`).join('')}
        </div>
      </div>
      <div class="ask-field">
        <label for="ask-protocol">${esc(T.protocol)}</label>
        <select id="ask-protocol">
          <option value="openai-chat">${esc(T.protoChat)}</option>
          <option value="anthropic">${esc(T.protoAnthropic)}</option>
          <option value="openai-responses">${esc(T.protoResponses)}</option>
        </select>
      </div>
      <div class="ask-field">
        <label for="ask-url"><span>${esc(T.baseUrl)}</span><small>${esc(T.baseUrlHint)}</small></label>
        <input id="ask-url" type="url" autocomplete="off" spellcheck="false" placeholder="https://api.deepseek.com/v1">
      </div>
      <div class="ask-field">
        <label for="ask-model"><span>${esc(T.model)}</span><small>${esc(T.modelHint)}</small></label>
        <input id="ask-model" type="text" autocomplete="off" spellcheck="false" placeholder="deepseek-chat">
      </div>
      <div class="ask-field">
        <label for="ask-key"><span>${esc(T.apiKey)}</span><small>${esc(T.apiKeyHint)}</small></label>
        <div class="ask-key-wrap">
          <input id="ask-key" type="password" autocomplete="off" spellcheck="false" placeholder="sk-…">
          <button type="button" class="ask-key-eye">${esc(T.showKey)}</button>
        </div>
      </div>
      <label class="ask-check">
        <input id="ask-session-only" type="checkbox">
        <span>${esc(T.sessionOnly)}</span>
      </label>
      <div class="ask-test-msg" hidden aria-live="polite"></div>
      <div class="ask-sacts">
        <button type="button" class="btn primary ask-save-btn">${esc(T.saveBtn)}</button>
        <button type="button" class="btn ask-test-btn">${esc(T.testBtn)}</button>
        <button type="button" class="ask-clear-key" hidden>${esc(T.clearKey)}</button>
      </div>
    </div>

    <div class="ask-chat-pane">
      <div class="ask-thread"></div>
      <div class="ask-composer">
        <div class="ask-page-ctx" hidden>
          <label><input type="checkbox" class="ask-boost-page" checked><span></span></label>
        </div>
        <div class="ask-input-row">
          <textarea class="ask-textarea" rows="1"></textarea>
          <button type="button" class="ask-send">${esc(T.send)}</button>
        </div>
        <div class="ask-disclaimer">${esc(T.disclaimer)}</div>
      </div>
    </div>
  `;
  document.body.append(backdrop, drawer);

  const modelPill = $('.ask-model-pill', drawer);
  const newBtn = $('.ask-new', drawer);
  const cfgBtn = $('.ask-cfg-btn', drawer);
  const closeBtn = $('.ask-close', drawer);
  const settingsEl = $('.ask-settings', drawer);
  const chatPane = $('.ask-chat-pane', drawer);
  const threadEl = $('.ask-thread', drawer);
  const pageCtxEl = $('.ask-page-ctx', drawer);
  const boostCheck = $('.ask-boost-page', drawer);
  const textarea = $('.ask-textarea', drawer);
  const sendBtn = $('.ask-send', drawer);

  // Settings controls
  const presetBtns = $$('.ask-presets button', drawer);
  const protoSel = $('#ask-protocol', drawer);
  const urlIn = $('#ask-url', drawer);
  const modelIn = $('#ask-model', drawer);
  const keyIn = $('#ask-key', drawer);
  const keyEye = $('.ask-key-eye', drawer);
  const sessionCheck = $('#ask-session-only', drawer);
  const testMsg = $('.ask-test-msg', drawer);
  const testBtn = $('.ask-test-btn', drawer);
  const saveBtn = $('.ask-save-btn', drawer);
  const clearKeyBtn = $('.ask-clear-key', drawer);

  const pageTitle = currentTutorialTitle();
  if (pageTitle) {
    pageCtxEl.hidden = false;
    $('span', pageCtxEl).textContent = T.pageCtxLabel(pageTitle);
  }

  function syncFab() {
    if (typeof api.updateAskFab === 'function') {
      api.updateAskFab({ configured: isConfigured(cfg), busy: !!controller, open: isOpen });
    }
  }

  function syncHeader() {
    const ok = isConfigured(cfg);
    modelPill.textContent = ok ? cfg.model : T.unsetModel;
    modelPill.classList.toggle('unset', !ok);
    textarea.placeholder = ok ? T.placeholder : T.placeholderUnset;
    cfgBtn.setAttribute('aria-pressed', showingSettings);
    clearKeyBtn.hidden = !cfg.apiKey;
    syncFab();
  }

  function fillSettingsForm() {
    protoSel.value = cfg.protocol;
    urlIn.value = cfg.baseUrl;
    modelIn.value = cfg.model;
    keyIn.value = cfg.apiKey;
    sessionCheck.checked = cfg.sessionOnly;
    presetBtns.forEach(b => b.setAttribute('aria-pressed', b.dataset.preset === cfg.preset));
    clearKeyBtn.hidden = !cfg.apiKey;
  }

  function readSettingsForm() {
    const activePreset = presetBtns.find(b => b.getAttribute('aria-pressed') === 'true');
    return {
      preset: activePreset ? activePreset.dataset.preset : 'custom',
      protocol: protoSel.value,
      baseUrl: urlIn.value.trim(),
      model: modelIn.value.trim(),
      apiKey: keyIn.value.trim(),
      sessionOnly: sessionCheck.checked,
    };
  }

  function setTestMessage(text, tone) {
    testMsg.hidden = !text;
    testMsg.textContent = text || '';
    testMsg.className = 'ask-test-msg' + (tone ? ' ' + tone : '');
  }

  function setMode(showSettings) {
    showingSettings = showSettings;
    settingsEl.hidden = !showSettings;
    chatPane.hidden = showSettings;
    if (showSettings) {
      fillSettingsForm();
      setTestMessage('', '');
      (keyIn.value ? urlIn : keyIn).focus();
    } else {
      renderThread();
      setTimeout(() => textarea.focus(), 40);
    }
    syncHeader();
  }

  function setOpen(open, opts = {}) {
    isOpen = open;
    drawer.classList.toggle('open', open);
    backdrop.classList.toggle('open', open);
    try {
      if (open) sessionStorage.setItem(OPEN_KEY, '1');
      else sessionStorage.removeItem(OPEN_KEY);
    } catch (_) {}
    if (open) {
      if (opts.showSettings) setMode(true);
      else setMode(false);
    }
    syncFab();
  }

  function jumpToCitation(source, quote) {
    if (!source || !source.url) return;
    // Keep drawer open across tutorial navigation on desktop; close on phones so user sees highlighted page
    if (innerWidth < 768) setOpen(false);
    navigateToSource(source.url, quote || source.title);
  }

  function bindMessageInteractions(container, msg) {
    const srcMap = new Map((msg.sources || []).map(s => [s.sid, s]));
    $$('.cite[data-sid]', container).forEach(btn => {
      btn.addEventListener('click', () => {
        const src = srcMap.get(btn.dataset.sid);
        if (src) jumpToCitation(src, btn.dataset.quote || '');
      });
    });
    $$('.ask-source-chip', container).forEach(btn => {
      btn.addEventListener('click', () => {
        const src = srcMap.get(btn.dataset.sid);
        if (src) jumpToCitation(src, '');
      });
    });
    $$('.ask-ctx-list a', container).forEach(a => {
      a.addEventListener('click', e => {
        if (e.metaKey || e.ctrlKey || e.shiftKey) return;
        e.preventDefault();
        const src = srcMap.get(a.dataset.sid);
        if (src) jumpToCitation(src, '');
      });
    });
    const copyBtn = $('.ask-copy-msg', container);
    if (copyBtn) {
      copyBtn.addEventListener('click', async () => {
        if (await copyText(msg.content || '')) {
          copyBtn.textContent = T.copied;
          setTimeout(() => { copyBtn.textContent = T.copy; }, 1600);
        }
      });
    }
    const retryBtn = $('.ask-retry-msg', container);
    if (retryBtn) {
      retryBtn.addEventListener('click', () => retryFrom(msg));
    }
    const cfgLink = $('.ask-err-cfg', container);
    if (cfgLink) {
      cfgLink.addEventListener('click', () => setMode(true));
    }
  }

  function buildAssistantHtml(msg) {
    const sources = msg.sources || [];
    const ctxHtml = sources.length ? `
      <details class="ask-ctx">
        <summary>${esc(T.ctxSummary(sources.length))}</summary>
        <div class="ask-ctx-list">
          ${sources.map(s => {
            const href = new URL(s.url, SITE_ROOT).href;
            return `<a href="${esc(href)}" data-sid="${esc(s.sid)}"><b>${esc(s.sid)}</b><span>${esc((s.badge ? s.badge + ' · ' : '') + s.title)}</span></a>`;
          }).join('')}
        </div>
      </details>
    ` : '';

    if (msg.error && !msg.content) {
      return `${ctxHtml}<div class="ask-err"><div>${esc(msg.error)}</div><button type="button" class="ask-err-cfg">${esc(T.openConfig)}</button></div>`;
    }

    const { html, cited } = renderMarkdown(msg.content || '', sources, !!msg.streaming);
    const errHtml = msg.error ? `<div class="ask-err">${esc(msg.error)}</div>` : '';

    // Show cited sources (or top 3 if model didn't emit inline brackets) once done
    let srcChipsHtml = '';
    if (!msg.streaming && sources.length) {
      const srcMap = new Map(sources.map(s => [s.sid, s]));
      const list = cited.length ? cited.map(id => srcMap.get(id)).filter(Boolean) : sources.slice(0, 3);
      srcChipsHtml = `<div class="ask-sources">${list.map(s => `<button type="button" class="ask-source-chip" data-sid="${esc(s.sid)}" title="${esc(s.title)}"><b>${esc(s.sid)}</b><span>${esc((s.badge ? s.badge + ' · ' : '') + s.title)}</span></button>`).join('')}</div>`;
    }

    const footHtml = !msg.streaming && msg.content ? `
      <div class="ask-msg-foot">
        <button type="button" class="ask-copy-msg">${esc(T.copy)}</button>
        <button type="button" class="ask-retry-msg">${esc(T.retry)}</button>
      </div>
    ` : '';

    return `${ctxHtml}<div class="ask-md">${html}</div>${errHtml}${srcChipsHtml}${footHtml}`;
  }

  function renderThread() {
    if (!messages.length) {
      const ok = isConfigured(cfg);
      const starters = T.starters(pageTitle);
      threadEl.innerHTML = `
        <div class="ask-empty">
          <h3>${esc(ok ? T.emptyTitleSet : T.emptyTitleUnset)}</h3>
          <p>${esc(ok ? T.emptyBodySet : T.emptyBodyUnset)}</p>
          ${ok ? '' : `<div><button type="button" class="btn primary ask-open-cfg">${esc(T.configureNow)}</button></div>`}
          <div class="ask-starters">
            ${starters.map(q => `<button type="button">${esc(q)}</button>`).join('')}
          </div>
        </div>
      `;
      const openCfg = $('.ask-open-cfg', threadEl);
      if (openCfg) openCfg.addEventListener('click', () => setMode(true));
      $$('.ask-starters button', threadEl).forEach(btn => {
        btn.addEventListener('click', () => submitQuestion(btn.textContent));
      });
      return;
    }

    threadEl.innerHTML = '';
    for (const msg of messages) {
      const wrap = document.createElement('div');
      wrap.className = 'ask-msg ' + msg.role;
      if (msg.role === 'user') {
        wrap.innerHTML = `<div class="ask-bubble">${esc(msg.content)}</div>`;
      } else {
        wrap.innerHTML = buildAssistantHtml(msg);
        bindMessageInteractions(wrap, msg);
      }
      threadEl.appendChild(wrap);
    }
    threadEl.scrollTop = threadEl.scrollHeight;
  }

  function updateComposerButton() {
    if (controller) {
      sendBtn.textContent = T.stop;
      sendBtn.classList.add('stop');
      sendBtn.disabled = false;
    } else {
      sendBtn.textContent = T.send;
      sendBtn.classList.remove('stop');
      sendBtn.disabled = !textarea.value.trim();
    }
    syncFab();
  }

  function resizeTextarea() {
    textarea.style.height = 'auto';
    textarea.style.height = Math.min(132, textarea.scrollHeight) + 'px';
  }

  async function submitQuestion(rawQuestion) {
    const q = (rawQuestion || '').trim();
    if (!q || controller) return;

    if (!isConfigured(cfg)) {
      pendingQuestion = q;
      setMode(true);
      setTestMessage(T.needKey, '');
      return;
    }

    if (showingSettings) setMode(false);
    textarea.value = '';
    resizeTextarea();

    const prevUser = [...messages].reverse().find(m => m.role === 'user')?.content || '';
    messages.push({ role: 'user', content: q });
    const assistantMsg = { role: 'assistant', content: '', sources: [], streaming: true, error: '' };
    messages.push(assistantMsg);
    renderThread();

    controller = new AbortController();
    updateComposerButton();

    const assistantNode = threadEl.lastElementChild;
    const renderLive = (forceBottom = false) => {
      if (!assistantNode) return;
      const wasNearBottom = forceBottom || (threadEl.scrollHeight - threadEl.scrollTop - threadEl.clientHeight < 140);
      assistantNode.innerHTML = buildAssistantHtml(assistantMsg);
      bindMessageInteractions(assistantNode, assistantMsg);
      if (wasNearBottom) {
        threadEl.scrollTop = threadEl.scrollHeight;
      }
    };

    try {
      const sources = await retrieveContext(q, prevUser, !pageCtxEl.hidden && boostCheck.checked);
      if (!sources) {
        assistantMsg.streaming = false;
        assistantMsg.error = T.errNoIndex;
        renderLive();
        return;
      }
      assistantMsg.sources = sources;
      renderLive();

      const systemPrompt = buildSystemPrompt(sources);
      const history = messages
        .slice(0, -1) // exclude current empty assistant msg
        .filter(m => m.content && !m.error)
        .slice(-8)
        .map(m => ({ role: m.role, content: m.content }));

      let rafPending = false;
      const scheduleRender = () => {
        if (rafPending) return;
        rafPending = true;
        requestAnimationFrame(() => {
          rafPending = false;
          renderLive();
        });
      };

      await callModel(cfg, systemPrompt, history, {
        stream: true,
        signal: controller.signal,
        onDelta: fullText => {
          assistantMsg.content = fullText;
          scheduleRender();
        },
      });
    } catch (err) {
      if (err && err.aborted) {
        if (!assistantMsg.content) assistantMsg.error = T.stopped;
      } else {
        assistantMsg.error = (err && err.message) ? err.message : String(err);
      }
    } finally {
      assistantMsg.streaming = false;
      controller = null;
      persistMessages(messages);
      renderLive(true);
      updateComposerButton();
    }
  }

  function retryFrom(targetMsg) {
    if (controller) return;
    const idx = messages.indexOf(targetMsg);
    if (idx <= 0) return;
    const prevUser = messages[idx - 1];
    if (!prevUser || prevUser.role !== 'user') return;
    const q = prevUser.content;
    messages = messages.slice(0, idx - 1);
    persistMessages(messages);
    submitQuestion(q);
  }

  // ---- Event wiring ----
  modelPill.addEventListener('click', () => setMode(!showingSettings));
  cfgBtn.addEventListener('click', () => setMode(!showingSettings));
  closeBtn.addEventListener('click', () => setOpen(false));
  backdrop.addEventListener('click', () => setOpen(false));

  newBtn.addEventListener('click', () => {
    if (controller) controller.abort();
    messages = [];
    persistMessages(messages);
    if (showingSettings) setMode(false);
    else renderThread();
  });

  presetBtns.forEach(btn => {
    btn.addEventListener('click', () => {
      const p = PRESETS.find(x => x.id === btn.dataset.preset);
      if (!p) return;
      presetBtns.forEach(b => b.setAttribute('aria-pressed', b === btn));
      protoSel.value = p.protocol;
      if (p.baseUrl) urlIn.value = p.baseUrl;
      if (p.model) modelIn.value = p.model;
      setTestMessage('', '');
    });
  });

  [protoSel, urlIn, modelIn].forEach(el => {
    el.addEventListener('input', () => {
      const matched = PRESETS.find(p => p.id !== 'custom' && p.baseUrl === urlIn.value.trim() && p.protocol === protoSel.value);
      presetBtns.forEach(b => b.setAttribute('aria-pressed', b.dataset.preset === (matched ? matched.id : 'custom')));
    });
  });

  keyEye.addEventListener('click', () => {
    const show = keyIn.type === 'password';
    keyIn.type = show ? 'text' : 'password';
    keyEye.textContent = show ? T.hideKey : T.showKey;
  });

  clearKeyBtn.addEventListener('click', () => {
    clearSavedKey();
    keyIn.value = '';
    cfg.apiKey = '';
    syncHeader();
    setTestMessage(T.clearedKey, 'ok');
  });

  testBtn.addEventListener('click', async () => {
    const draft = readSettingsForm();
    if (!draft.baseUrl || !draft.model) { setTestMessage(T.needUrlModel, 'err'); return; }
    if (!draft.apiKey && !isLocalUrl(draft.baseUrl)) { setTestMessage(T.needKey, 'err'); return; }
    testBtn.disabled = true;
    testBtn.textContent = T.testing;
    setTestMessage(T.testing, '');
    const t0 = performance.now();
    try {
      await callModel(draft, 'Reply with OK.', [{ role: 'user', content: 'ping' }], { stream: false, maxTokens: 12 });
      setTestMessage(T.testOk(Math.round(performance.now() - t0)), 'ok');
    } catch (err) {
      setTestMessage(err.message || String(err), 'err');
    } finally {
      testBtn.disabled = false;
      testBtn.textContent = T.testBtn;
    }
  });

  saveBtn.addEventListener('click', () => {
    const draft = readSettingsForm();
    if (!draft.baseUrl || !draft.model) { setTestMessage(T.needUrlModel, 'err'); return; }
    if (!draft.apiKey && !isLocalUrl(draft.baseUrl)) { setTestMessage(T.needKey, 'err'); return; }
    cfg = draft;
    saveConfig(cfg);
    setMode(false);
    if (pendingQuestion) {
      const q = pendingQuestion;
      pendingQuestion = '';
      submitQuestion(q);
    }
  });

  let composing = false;
  textarea.addEventListener('compositionstart', () => { composing = true; });
  textarea.addEventListener('compositionend', () => { composing = false; });
  textarea.addEventListener('input', () => {
    resizeTextarea();
    updateComposerButton();
  });
  textarea.addEventListener('keydown', e => {
    if (e.key === 'Enter' && !e.shiftKey && !composing && !e.isComposing) {
      e.preventDefault();
      if (!controller && textarea.value.trim()) submitQuestion(textarea.value);
    }
  });

  sendBtn.addEventListener('click', () => {
    if (controller) {
      controller.abort();
      return;
    }
    if (textarea.value.trim()) submitQuestion(textarea.value);
  });

  document.addEventListener('keydown', e => {
    if (e.key === 'Escape' && isOpen) {
      // Do not close drawer if another modal (search / lightbox) is on top
      if ($('dialog[open]')) return;
      setOpen(false);
    }
  });

  // ---- Expose public controller to site.js ----
  syncHeader();
  updateComposerButton();

  window.__wispAsk = {
    open(initialQuestion) {
      setOpen(true, { showSettings: false });
      if (initialQuestion) submitQuestion(initialQuestion);
    },
    toggle() {
      setOpen(!isOpen);
    },
    openSettings() {
      setOpen(true, { showSettings: true });
    },
  };
})();
