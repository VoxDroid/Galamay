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
  let composer = $('#composer');
  const sendBtn = $('#send');
  const stopBtn = $('#stop');
  const banners = $('#banners');

  /** @type {{chats: Record<string, any[]>, queue: any[], banner: string|null, sent: string[], nextId: number, defaultDelay: number, editor?: string, lines?: boolean}} */
  let db = load();
  let timer = null;
  let stalled = false;
  let holdUntil = 0;

  // ?editor=rich switches the composer to a rich editor for the rest of the tab's life.
  const wanted = new URLSearchParams(location.search).get('editor');
  if (wanted) {
    db.editor = wanted === 'rich' ? 'rich' : 'textarea';
    save();
  }
  const rich = db.editor === 'rich';

  // ?lines=1 draws each sent message one element per line, like Gemini (`p` per line) and
  // claude.ai (`p` per paragraph) do, for the rest of the tab's life. The text of the message
  // stays the same: a line break between the line elements.
  if (new URLSearchParams(location.search).get('lines') === '1') {
    db.lines = true;
    save();
  }

  // ?page=dark draws the page dark, like a chat site in its dark theme,
  // whatever the browser's own setting (the status chip must read on both).
  if (new URLSearchParams(location.search).get('page') === 'dark') document.documentElement.dataset.page = 'dark';

  // ---- rich editor ------------------------------------------------------------
  //
  // Behaves like ProseMirror or Lexical: the text lives in `model`, the DOM is
  // only a rendering of it. Edits arrive as `beforeinput` and `paste` events,
  // which are cancelled and applied to the model. A DOM change that did not
  // come through those events (a script setting textContent, execCommand,
  // which fires no beforeinput) is not taken: the next render puts the model
  // back. The send button looks at the model, not the DOM.
  let model = '';

  function lineStarts() {
    const lines = model.split('\n');
    const starts = [];
    let at = 0;
    for (const l of lines) {
      starts.push(at);
      at += l.length + 1;
    }
    return { lines, starts };
  }

  function renderEditor(caret) {
    const { lines } = lineStarts();
    composer.replaceChildren(
      ...lines.map((line) => {
        const p = document.createElement('p');
        p.appendChild(line === '' ? document.createElement('br') : document.createTextNode(line));
        return p;
      }),
    );
    if (caret !== undefined && document.activeElement === composer) placeCaret(caret);
    renderControls();
  }

  function placeCaret(offset) {
    const { lines, starts } = lineStarts();
    let i = lines.length - 1;
    while (i > 0 && starts[i] > offset) i--;
    const p = composer.childNodes[i];
    const sel = getSelection();
    if (!p || !sel) return;
    const range = document.createRange();
    const node = p.firstChild;
    if (node && node.nodeType === 3) range.setStart(node, Math.min(offset - starts[i], node.length));
    else range.setStart(p, 0);
    range.collapse(true);
    sel.removeAllRanges();
    sel.addRange(range);
  }

  function offsetOf(node, off) {
    const { lines, starts } = lineStarts();
    if (node === composer) return off >= lines.length ? model.length : starts[off];
    let p = node;
    while (p && p.parentNode !== composer) p = p.parentNode;
    const i = p ? Array.prototype.indexOf.call(composer.childNodes, p) : -1;
    if (i < 0 || i >= lines.length) return model.length;
    if (node.nodeType === 3) return starts[i] + Math.min(off, lines[i].length);
    if (node === p) return off === 0 ? starts[i] : starts[i] + lines[i].length;
    return starts[i];
  }

  function selection() {
    const sel = getSelection();
    if (!sel || sel.rangeCount === 0) return [model.length, model.length];
    const r = sel.getRangeAt(0);
    if (!composer.contains(r.startContainer) || !composer.contains(r.endContainer)) return [model.length, model.length];
    const a = offsetOf(r.startContainer, r.startOffset);
    const b = offsetOf(r.endContainer, r.endOffset);
    return [Math.min(a, b), Math.max(a, b)];
  }

  /** Replaces the selection with `insert`; with nothing selected, `dir` deletes one character back (-1) or forward (1). */
  function edit(insert, dir = 0) {
    let [s, e] = selection();
    if (s === e && insert === '') {
      if (dir < 0 && s > 0) s -= /[\uDC00-\uDFFF]/.test(model[s - 1] ?? '') && s > 1 ? 2 : 1;
      if (dir > 0 && e < model.length) e += /[\uD800-\uDBFF]/.test(model[e] ?? '') ? 2 : 1;
    }
    model = model.slice(0, s) + insert + model.slice(e);
    renderEditor(s + insert.length);
  }

  function composerText() {
    return rich ? model : composer.value;
  }

  function clearComposer() {
    if (rich) {
      model = '';
      renderEditor(0);
    } else composer.value = '';
  }

  if (rich) {
    const ed = document.createElement('div');
    ed.id = 'composer';
    ed.contentEditable = 'true';
    ed.dataset.editor = 'rich';
    ed.setAttribute('role', 'textbox');
    ed.setAttribute('aria-multiline', 'true');
    composer.replaceWith(ed);
    composer = ed;
    composer.addEventListener('beforeinput', (e) => {
      e.preventDefault();
      const t = e.inputType;
      if (t === 'insertLineBreak' || t === 'insertParagraph') edit('\n');
      else if (t.startsWith('insert')) {
        const text = e.data ?? (e.dataTransfer ? e.dataTransfer.getData('text/plain') : '');
        edit(text.replace(/\r\n?/g, '\n'));
      } else if (t === 'deleteContentBackward' || t === 'deleteWordBackward' || t === 'deleteSoftLineBackward') edit('', -1);
      else if (t.startsWith('delete')) edit('', 1);
    });
    composer.addEventListener('paste', (e) => {
      e.preventDefault();
      const text = e.clipboardData ? e.clipboardData.getData('text/plain') : '';
      edit(text.replace(/\r\n?/g, '\n'));
    });
    // Every edit this editor takes is cancelled in beforeinput, so an input event means someone else changed the DOM.
    composer.addEventListener('input', () => renderEditor());
    renderEditor();
  }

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

  /** A stable id for a new message, like the ids real chat pages put on their messages. */
  function newMessageId() {
    db.nextMsg = (db.nextMsg || 1) + 1;
    return `msg-${db.nextMsg}`;
  }

  function buildMessage(m) {
    const el = document.createElement('div');
    el.className = 'msg';
    el.dataset.role = m.role;
    if (m.id) el.dataset.messageId = m.id;
    if (m.role === 'user') {
      const t = document.createElement('div');
      t.className = 'msg-text';
      if (db.lines) {
        t.classList.add('lines');
        m.text.split('\n').forEach((line, i) => {
          if (i > 0) t.appendChild(document.createTextNode('\n'));
          const l = document.createElement('div');
          l.className = 'msg-line';
          l.textContent = line;
          t.appendChild(l);
        });
      } else t.textContent = m.text;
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
    sendBtn.disabled = composerText().trim() === '' || generating() || Date.now() < holdUntil;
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
      id: newMessageId(),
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

  // ---- files: a file input, drop on the composer, a card per file with Remove ----------
  /** Files in the composer: {name, mime, bytes, sha256} as the page read them. */
  let files = [];
  /** Set by the test API: the next files are refused with a toast, as a site does past its upload limit. */
  let refuseFiles = false;
  /**
   * The one way this page takes files (test API `attachMode`): `input` (its file input),
   * `paste`, `drop`, or `paste-name` (a paste types the file names instead of taking them).
   */
  let attachMode = 'input';
  const filesBox = $('#attachments');
  async function digest(file) {
    const d = new Uint8Array(await crypto.subtle.digest('SHA-256', await file.arrayBuffer()));
    return Array.from(d, (b) => b.toString(16).padStart(2, '0')).join('');
  }
  function renderFiles() {
    filesBox.replaceChildren(
      ...files.map((f, i) => {
        const card = document.createElement('span');
        card.className = 'file';
        const label = document.createElement('span');
        label.textContent = f.name;
        const remove = document.createElement('button');
        remove.type = 'button';
        remove.className = 'remove';
        remove.textContent = 'Remove';
        card.append(label);
        remove.addEventListener('click', () => {
          files.splice(i, 1);
          renderFiles();
        });
        card.append(' ', remove);
        return card;
      }),
    );
    renderControls();
  }
  async function takeFiles(list) {
    if (refuseFiles) {
      const toast = document.createElement('div');
      toast.className = 'toast';
      toast.setAttribute('role', 'alert');
      toast.textContent = `${Array.from(list)[0]?.name ?? 'The file'} is too large to upload.`;
      document.body.append(toast);
      setTimeout(() => toast.remove(), 4000);
      return;
    }
    // Taken a moment later, as a site that uploads first.
    await new Promise((r) => setTimeout(r, 150));
    for (const f of Array.from(list)) files.push({ name: f.name, mime: f.type, bytes: f.size, sha256: await digest(f) });
    renderFiles();
  }
  // On the document: the rich editor replaces the composer element.
  const onComposer = (e) => e.target instanceof Node && composer.contains(e.target);
  $('#file-input').addEventListener('change', (e) => {
    if (attachMode === 'input') void takeFiles(e.target.files);
  });
  document.addEventListener('paste', (e) => {
    if (!onComposer(e) || !e.clipboardData || e.clipboardData.files.length === 0) return;
    if (attachMode === 'paste') {
      e.preventDefault();
      void takeFiles(e.clipboardData.files);
    } else if (attachMode === 'paste-name') {
      // Like a page that puts the file's name in as text.
      e.preventDefault();
      composer.value = Array.from(e.clipboardData.files, (f) => f.name).join(' ');
      renderControls();
    }
  });
  document.addEventListener('dragover', (e) => {
    if (onComposer(e)) e.preventDefault();
  });
  document.addEventListener('drop', (e) => {
    if (!onComposer(e) || attachMode !== 'drop') return;
    e.preventDefault();
    if (e.dataTransfer && e.dataTransfer.files.length > 0) void takeFiles(e.dataTransfer.files);
  });

  function send() {
    const text = composerText();
    if (text.trim() === '' || generating()) return;
    let id = chatId();
    if (!id) {
      id = `chat${Date.now().toString(36)}${db.nextId++}`;
      db.chats[id] = [];
      history.replaceState(null, '', `/c/${id}`);
    }
    messages().push({ role: 'user', id: newMessageId(), text });
    db.sent.push(text);
    db.sentFiles = (db.sentFiles || []).concat([files.slice()]);
    files = [];
    renderFiles();
    clearComposer();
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
  if (!rich) composer.addEventListener('input', renderControls);
  composer.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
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
    /**
     * Loads `pairs` older question and answer pairs above the conversation,
     * as a page does when the user scrolls up, also while a reply streams.
     * `redraw: true` draws the whole list anew (new elements, same ids);
     * otherwise the older messages are put in above the ones shown.
     */
    prependHistory(pairs, opts) {
      const older = [];
      for (let i = 0; i < pairs; i++) {
        older.push({ role: 'user', id: newMessageId(), text: `Older question ${i + 1}` });
        const answer = `Older answer ${i + 1}`;
        older.push({ role: 'assistant', id: newMessageId(), text: answer, shown: answer.length, status: 'done' });
      }
      messages().unshift(...older);
      save();
      if (opts && opts.redraw) renderAll();
      else list.prepend(...older.map(buildMessage));
    },
    /** The page's own "regenerate": the last reply is written anew from the next scripted reply, with no new message. */
    regenerate() {
      const msgs = messages();
      const last = msgs[msgs.length - 1];
      if (!last || last.role !== 'assistant' || last.status === 'streaming') return false;
      msgs.pop();
      save();
      renderAll();
      startReply();
      return true;
    },
    sent() {
      return db.sent.slice();
    },
    /** The files each sent message carried, in order: [{name, mime, bytes, sha256}]. */
    sentFiles() {
      return (db.sentFiles || []).slice();
    },
    /** The files waiting in the composer. */
    composerFiles() {
      return files.slice();
    },
    /** Refuse (true) or take (false) the next files, as a site past its upload limit. */
    refuseFiles(on) {
      refuseFiles = on;
    },
    /** The one way the page takes files: 'input', 'paste', 'drop' or 'paste-name'. */
    /** The name the model picker shows; '' shows none. */
    model(name) {
      $('#model-name').textContent = name;
    },
    attachMode(mode) {
      attachMode = mode;
    },
    /** What the composer holds: the rich editor's model, or the textarea's value. */
    composerModel() {
      return composerText();
    },
    editor() {
      return rich ? 'rich' : 'textarea';
    },
    messages() {
      return messages().map((m) => ({ role: m.role, text: m.text, status: m.status }));
    },
    reset() {
      clearTimeout(timer);
      sessionStorage.removeItem(KEY);
      const editor = db.editor;
      db = load();
      if (editor) db.editor = editor;
      save();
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
