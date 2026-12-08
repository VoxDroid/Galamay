// Mock AI chat page for tests. Plain script, no build step.
//
// It behaves like a provider's chat page: a composer, a send button, a stop
// button shown while a reply streams, a message list, chat ids in the URL
// (/c/<id>), and a reply that streams in chunks. Tests script what the "AI"
// says next through window.mockChat (see the API at the bottom).
//
// State lives in sessionStorage so a reload keeps the conversation and resumes
// a reply that was still streaming, like a real provider does.
(() => {
  'use strict';

  const KEY = 'mockchat.v1';
  const $ = (sel) => document.querySelector(sel);
  const list = $('#messages');
  const composer = $('#composer');
  const sendBtn = $('#send');
  const stopBtn = $('#stop');
  const banners = $('#banners');

  /** @type {{chats: Record<string, any[]>, queue: any[], banner: string|null, sent: string[], nextId: number, defaultDelay: number}} */
  let db = load();
  let timer = null;
  let stalled = false;
  let holdUntil = 0;

  function load() {
    try {
      const raw = sessionStorage.getItem(KEY);
      if (raw) return JSON.parse(raw);
    } catch {
      // ignore
    }
    return { chats: {}, queue: [], banner: null, sent: [], nextId: 1, defaultDelay: 40 };
  }

  function save() {
    sessionStorage.setItem(KEY, JSON.stringify(db));
  }

  function chatId() {
    const m = /^\/c\/([A-Za-z0-9_-]+)/.exec(location.pathname);
    return m ? m[1] : null;
  }

  function messages() {
    const id = chatId();
    return id ? (db.chats[id] ??= []) : [];
  }

  function lastAssistant() {
    const msgs = messages();
    const last = msgs[msgs.length - 1];
    return last && last.role === 'assistant' ? last : null;
  }

  function generating() {
    const a = lastAssistant();
    return Boolean(a && a.status === 'streaming');
  }

  // ---- rendering (text only, through DOM APIs) ------------------------------

  function renderMarkdown(container, text) {
    container.replaceChildren();
    const lines = text.split('\n');
    let para = [];
    let code = null;
    const flushPara = () => {
      if (para.length === 0) return;
      const p = document.createElement('p');
      para.forEach((line, i) => {
        if (i > 0) p.appendChild(document.createElement('br'));
        p.appendChild(document.createTextNode(line));
      });
      container.appendChild(p);
      para = [];
    };
    const flushCode = () => {
      const pre = document.createElement('pre');
      const c = document.createElement('code');
      if (code.lang) c.className = `language-${code.lang}`;
      c.textContent = code.lines.join('\n') + (code.lines.length ? '\n' : '');
      pre.appendChild(c);
      container.appendChild(pre);
      code = null;
    };
    for (const line of lines) {
      const fence = /^```\s*([A-Za-z0-9_-]*)\s*$/.exec(line);
      if (code) {
        if (/^```\s*$/.test(line)) flushCode();
        else code.lines.push(line);
      } else if (fence) {
        flushPara();
        code = { lang: fence[1], lines: [] };
      } else if (line.trim() === '') {
        flushPara();
      } else {
        para.push(line);
      }
    }
    flushPara();
    if (code) flushCode(); // unclosed fence while streaming
  }

  function buildMessage(m) {
    const el = document.createElement('div');
    el.className = 'msg';
    el.dataset.role = m.role;
    if (m.role === 'user') {
      const t = document.createElement('div');
      t.className = 'msg-text';
      t.textContent = m.text;
      el.appendChild(t);
      return el;
    }
    updateAssistant(el, m);
    return el;
  }

  function updateAssistant(el, m) {
    let content = el.querySelector('.msg-content');
    if (!content) {
      content = document.createElement('div');
      content.className = 'msg-content';
      el.appendChild(content);
    }
    renderMarkdown(content, m.text.slice(0, m.shown));
    el.dataset.status = m.status;
    if (m.status === 'stopped') el.dataset.stopped = 'true';
    const done = m.status !== 'streaming';
    let actions = el.querySelector('.msg-actions');
    if (done && !actions) {
      actions = document.createElement('div');
      actions.className = 'msg-actions';
      const copy = document.createElement('button');
      copy.type = 'button';
      copy.className = 'copy';
      copy.textContent = 'Copy';
      actions.appendChild(copy);
      if (m.status === 'cutoff') {
        const cont = document.createElement('button');
        cont.type = 'button';
        cont.className = 'continue';
        cont.textContent = 'Continue generating';
        actions.appendChild(cont);
      }
      el.appendChild(actions);
    }
  }

  function renderAll() {
    list.replaceChildren(...messages().map(buildMessage));
    renderControls();
  }

  function renderLast() {
    const msgs = messages();
    const m = msgs[msgs.length - 1];
    const el = list.lastElementChild;
    if (m && m.role === 'assistant' && el && el.dataset.role === 'assistant' && list.children.length === msgs.length) {
      updateAssistant(el, m);
    } else {
      renderAll();
      return;
    }
    renderControls();
  }

  function renderControls() {
    stopBtn.hidden = !generating();
    sendBtn.disabled = composer.value.trim() === '' || generating() || Date.now() < holdUntil;
  }

  function renderBanner() {
    banners.replaceChildren();
    const ids = {
      signed_out: ['signin-required', 'You are signed out. Sign in to continue.'],
      captcha: ['captcha-challenge', 'Verify you are human.'],
      message_cap: ['message-cap-banner', 'You have reached your message limit.'],
      needs_user: ['needs-user', 'Something needs your attention.'],
      error: ['error-banner', 'Something went wrong.'],
    };
    const b = db.banner && ids[db.banner];
    if (!b) return;
    const div = document.createElement('div');
    div.className = 'banner';
    div.id = b[0];
    div.textContent = b[1];
    banners.appendChild(div);
  }

  // ---- the "AI" ---------------------------------------------------------------

  function splitChunks(text, chunks) {
    if (Array.isArray(chunks)) return chunks;
    const n = Math.max(1, Math.min(chunks || 4, text.length || 1));
    const size = Math.ceil(text.length / n);
    const out = [];
    for (let i = 0; i < text.length; i += size) out.push(text.slice(i, i + size));
    return out.length ? out : [''];
  }

  function startReply() {
    const script = db.queue.shift() || { text: 'OK.' };
    const parts = splitChunks(script.text, script.chunks);
    const m = {
      role: 'assistant',
      text: parts.join(''),
      shown: 0,
      bounds: parts.reduce((acc, p) => (acc.push((acc[acc.length - 1] || 0) + p.length), acc), []),
      step: 0,
      status: 'streaming',
      delay: script.delayMs ?? db.defaultDelay,
      stallAt: script.stallAfterChunks ?? null,
      cutoffAt: script.cutoffAfterChunks ?? null,
    };
    messages().push(m);
    save();
    renderAll();
    schedule(script.startDelayMs ?? 30);
  }

  function schedule(ms) {
    clearTimeout(timer);
    timer = setTimeout(tick, ms);
  }

  function tick() {
    const m = lastAssistant();
    if (!m || m.status !== 'streaming') return;
    if (m.stallAt !== null && m.step >= m.stallAt && !stalled && !m.resumed) {
      stalled = true; // waits for mockChat.resume()
      return;
    }
    if (m.cutoffAt !== null && m.step >= m.cutoffAt) {
      m.status = 'cutoff';
      save();
      renderLast();
      return;
    }
    m.shown = m.bounds[m.step] ?? m.text.length;
    m.step += 1;
    if (m.step >= m.bounds.length) m.status = 'done';
    save();
    renderLast();
    if (m.status === 'streaming') schedule(m.delay);
  }

  function send() {
    const text = composer.value;
    if (text.trim() === '' || generating()) return;
    let id = chatId();
    if (!id) {
      id = `chat${Date.now().toString(36)}${db.nextId++}`;
      db.chats[id] = [];
      history.replaceState(null, '', `/c/${id}`);
    }
    messages().push({ role: 'user', text });
    db.sent.push(text);
    composer.value = '';
    save();
    renderAll();
    startReply();
  }

  sendBtn.addEventListener('click', send);
  stopBtn.addEventListener('click', () => {
    const m = lastAssistant();
    if (!m || m.status !== 'streaming') return;
    clearTimeout(timer);
    m.status = 'stopped';
    save();
    renderLast();
  });
  composer.addEventListener('input', renderControls);
  composer.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      send();
    }
  });
  $('#new-chat').addEventListener('click', () => {
    clearTimeout(timer);
    history.pushState(null, '', '/');
    renderAll();
  });
  window.addEventListener('popstate', renderAll);

  // ---- test API (main world) ---------------------------------------------------

  window.mockChat = {
    /** Script the next reply: {text, chunks?, delayMs?, startDelayMs?, stallAfterChunks?, cutoffAfterChunks?} */
    enqueue(reply) {
      db.queue.push(reply);
      save();
    },
    setBanner(kind) {
      db.banner = kind || null;
      save();
      renderBanner();
    },
    resume() {
      const m = lastAssistant();
      stalled = false;
      if (m) {
        m.resumed = true;
        save();
      }
      schedule(0);
    },
    /** Keeps the send button disabled for a while, like a slow provider page. */
    holdSendButton(ms) {
      holdUntil = Date.now() + ms;
      renderControls();
      setTimeout(renderControls, ms + 1);
    },
    rerender() {
      renderAll();
    },
    sent() {
      return db.sent.slice();
    },
    messages() {
      return messages().map((m) => ({ role: m.role, text: m.text, status: m.status }));
    },
    reset() {
      clearTimeout(timer);
      sessionStorage.removeItem(KEY);
      db = load();
      history.replaceState(null, '', '/');
      renderAll();
      renderBanner();
    },
  };

  renderAll();
  renderBanner();
  // Resume a reply that was streaming when the page was reloaded.
  const pending = lastAssistant();
  if (pending && pending.status === 'streaming') schedule(pending.delay);
})();
