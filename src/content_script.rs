//! JavaScript injected into web pages (content webviews).
//!
//! * [`init_script`]: runs at document start in every frame of every page. Captures browser
//!   shortcuts, reports page metadata (favicon, theme colour, title, SPA url, audible state) and
//!   provides small helpers the core calls with `evaluate_script` (find in page, mute).
//! * [`reader_toggle_script`]: builds/removes the reader-mode overlay.
//!
//! The scripts only ever post the four messages the core accepts from content
//! (`pageMeta`, `shortcut`, `blockedCount`, `findResult`).

use crate::shortcuts;

const INIT_TEMPLATE: &str = r#"(function () {
  'use strict';
  if (window.__asterInit) return;
  Object.defineProperty(window, '__asterInit', { value: true });

  var TOP = (function () { try { return window.top === window; } catch (e) { return false; } })();
  var BINDINGS = __ASTER_BINDINGS__;
  var IS_MAC = /Mac|iPhone|iPad/.test(navigator.platform || '');

  function post(msg) {
    try {
      if (window.ipc && typeof window.ipc.postMessage === 'function') {
        window.ipc.postMessage(JSON.stringify(msg));
      }
    } catch (e) { /* ignore */ }
  }

  // ---------------------------------------------------------------- shortcuts
  function keyMatches(e, key) {
    var k = (e.key || '');
    if (k.toLowerCase() === key.toLowerCase()) return true;
    // Layout-independent fallback for letters/digits (e.g. Alt+D producing a symbol on macOS).
    if (key.length === 1) {
      var up = key.toUpperCase();
      if (up >= 'A' && up <= 'Z') return e.code === 'Key' + up;
      if (up >= '0' && up <= '9') return e.code === 'Digit' + up || e.code === 'Numpad' + up;
      if (key === '=' || key === '+') return e.code === 'Equal' || e.code === 'NumpadAdd';
      if (key === '-') return e.code === 'Minus' || e.code === 'NumpadSubtract';
    }
    return false;
  }
  window.addEventListener('keydown', function (e) {
    if (e.isComposing || e.repeat && /^(Escape|F5|F6|F12)$/.test(e.key)) return;
    var ctrl = IS_MAC ? e.metaKey : e.ctrlKey;
    var otherMeta = IS_MAC ? e.ctrlKey : e.metaKey;
    if (otherMeta) return;
    for (var i = 0; i < BINDINGS.length; i++) {
      var b = BINDINGS[i];
      if (b[0] !== ctrl || b[1] !== e.shiftKey || b[2] !== e.altKey) continue;
      if (!keyMatches(e, b[3])) continue;
      if (b[4] !== 'escape') {
        // Escape stays usable by the page (closing its own dialogs, leaving fullscreen).
        e.preventDefault();
        e.stopImmediatePropagation();
      }
      post({ cmd: 'shortcut', action: b[4] });
      return;
    }
  }, true);

  // ---------------------------------------------------------------- find in page
  function countMatches(text) {
    if (!text || !document.body) return 0;
    var needle = text.toLowerCase();
    var walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, {
      acceptNode: function (n) {
        var p = n.parentNode;
        if (!p) return NodeFilter.FILTER_REJECT;
        var tag = p.nodeName;
        if (tag === 'SCRIPT' || tag === 'STYLE' || tag === 'NOSCRIPT' || tag === 'TEMPLATE') {
          return NodeFilter.FILTER_REJECT;
        }
        return NodeFilter.FILTER_ACCEPT;
      }
    });
    var count = 0, node;
    while ((node = walker.nextNode()) && count < 10000) {
      var hay = node.nodeValue.toLowerCase();
      var idx = hay.indexOf(needle);
      while (idx !== -1 && count < 10000) {
        count++;
        idx = hay.indexOf(needle, idx + needle.length);
      }
    }
    return count;
  }
  var lastFind = '';
  Object.defineProperty(window, '__asterFind', { value: function (text, forward) {
    if (!TOP) return;
    var matches = 0;
    try {
      if (text !== lastFind) {
        lastFind = text;
        var sel = window.getSelection();
        if (sel) sel.removeAllRanges();
      }
      matches = countMatches(text);
      if (matches > 0 && typeof window.find === 'function') {
        // find(string, caseSensitive, backwards, wrapAround)
        window.find(text, false, !forward, true);
      }
    } catch (e) { /* ignore */ }
    post({ cmd: 'findResult', matches: matches });
  } });
  Object.defineProperty(window, '__asterStopFind', { value: function () {
    lastFind = '';
    try { var sel = window.getSelection(); if (sel) sel.removeAllRanges(); } catch (e) {}
  } });

  // ---------------------------------------------------------------- mute
  var muted = false;
  function applyMute(root) {
    try {
      var media = (root || document).querySelectorAll('video, audio');
      for (var i = 0; i < media.length; i++) media[i].muted = muted;
    } catch (e) {}
  }
  Object.defineProperty(window, '__asterSetMuted', { value: function (m) {
    muted = !!m;
    applyMute(document);
    var frames = document.querySelectorAll('iframe');
    for (var i = 0; i < frames.length; i++) {
      try {
        var w = frames[i].contentWindow;
        if (w && w.__asterSetMuted) w.__asterSetMuted(muted);
      } catch (e) { /* cross-origin */ }
    }
    scheduleMeta();
  } });
  document.addEventListener('play', function (e) {
    if (muted && e.target && 'muted' in e.target) e.target.muted = true;
  }, true);

  // ---------------------------------------------------------------- page metadata
  if (!TOP) return;

  function isAudible() {
    try {
      var media = document.querySelectorAll('video, audio');
      for (var i = 0; i < media.length; i++) {
        var m = media[i];
        if (!m.paused && !m.ended && !m.muted && m.volume > 0 && m.readyState > 2) return true;
      }
    } catch (e) {}
    return false;
  }
  function favicon() {
    var links = document.querySelectorAll('link[rel]');
    var best = null, bestSize = -1;
    for (var i = 0; i < links.length; i++) {
      var l = links[i];
      var rel = (l.getAttribute('rel') || '').toLowerCase().split(/\s+/);
      if (rel.indexOf('icon') === -1) continue;
      if (!l.href) continue;
      var size = 0;
      var s = (l.getAttribute('sizes') || '').toLowerCase();
      if (s === 'any') size = 1000; else { var m = /(\d+)x(\d+)/.exec(s); if (m) size = +m[1]; }
      // Prefer something around 32px for a crisp tab icon, but any icon beats none.
      var score = size === 0 ? 16 : (size >= 32 ? 1000 - size : size);
      if (score > bestSize) { best = l.href; bestSize = score; }
    }
    if (best) return best;
    if (location.protocol === 'http:' || location.protocol === 'https:') {
      return location.origin + '/favicon.ico';
    }
    return null;
  }
  function themeColor() {
    var metas = document.querySelectorAll('meta[name="theme-color" i]');
    var dark = window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches;
    var fallback = null;
    for (var i = 0; i < metas.length; i++) {
      var media = metas[i].getAttribute('media');
      var c = (metas[i].getAttribute('content') || '').trim();
      if (!c) continue;
      if (!media) { if (!fallback) fallback = c; continue; }
      try { if (window.matchMedia(media).matches) return c; } catch (e) {}
      if (!fallback && /dark/.test(media) === dark) fallback = c;
    }
    return fallback;
  }
  var lastSent = '';
  var metaTimer = 0;
  function sendMeta() {
    metaTimer = 0;
    var msg = {
      cmd: 'pageMeta',
      favicon: favicon(),
      themeColor: themeColor(),
      title: document.title || null,
      url: location.href,
      audible: isAudible()
    };
    var s = JSON.stringify(msg);
    if (s === lastSent) return;
    lastSent = s;
    post(msg);
  }
  function scheduleMeta() {
    if (metaTimer) return;
    metaTimer = setTimeout(sendMeta, 250);
  }

  function observeHead() {
    try {
      var target = document.head || document.documentElement;
      new MutationObserver(function (records) {
        for (var i = 0; i < records.length; i++) {
          var r = records[i];
          var n = r.target;
          if (r.type === 'attributes' || r.type === 'characterData') { scheduleMeta(); return; }
          var nodes = [].concat([].slice.call(r.addedNodes), [].slice.call(r.removedNodes));
          for (var j = 0; j < nodes.length; j++) {
            var name = nodes[j].nodeName;
            if (name === 'LINK' || name === 'META' || name === 'TITLE' || name === '#text') {
              scheduleMeta(); return;
            }
          }
          if (n && (n.nodeName === 'TITLE')) { scheduleMeta(); return; }
        }
      }).observe(target, { subtree: true, childList: true, attributes: true,
                           characterData: true, attributeFilter: ['href', 'content', 'rel', 'sizes', 'media'] });
    } catch (e) {}
  }

  ['play', 'playing', 'pause', 'ended', 'volumechange', 'emptied'].forEach(function (ev) {
    document.addEventListener(ev, scheduleMeta, true);
  });
  ['pushState', 'replaceState'].forEach(function (fn) {
    var orig = history[fn];
    if (typeof orig !== 'function') return;
    history[fn] = function () {
      var r = orig.apply(this, arguments);
      scheduleMeta();
      return r;
    };
  });
  window.addEventListener('popstate', scheduleMeta);
  window.addEventListener('hashchange', scheduleMeta);
  window.addEventListener('load', scheduleMeta);
  // Back/forward cache: the page comes back without running this script again, while the tab
  // still shows the metadata of the page we left. Report it even if nothing changed here.
  window.addEventListener('pageshow', function (e) {
    if (e.persisted) { lastSent = ''; scheduleMeta(); }
  });
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', function () { observeHead(); sendMeta(); });
  } else {
    observeHead();
    scheduleMeta();
  }
  try {
    window.matchMedia('(prefers-color-scheme: dark)').addEventListener('change', scheduleMeta);
  } catch (e) {}
})();"#;

/// The script injected at document start into every page.
pub fn init_script() -> String {
    INIT_TEMPLATE.replace("__ASTER_BINDINGS__", &shortcuts::bindings_js())
}

/// `window.__asterFind(text, forward)` call with safely encoded arguments.
pub fn find_call(text: &str, forward: bool) -> String {
    let text = serde_json::Value::String(text.to_string());
    format!("window.__asterFind&&window.__asterFind({text},{forward})")
}

pub const STOP_FIND: &str = "window.__asterStopFind&&window.__asterStopFind()";

pub fn mute_call(muted: bool) -> String {
    format!("window.__asterSetMuted&&window.__asterSetMuted({muted})")
}

/// Toggles a clean reading view of the current page (an overlay in a closed shadow root so the
/// page's CSS can't touch it). Calling it again removes the overlay.
pub const READER_TOGGLE: &str = r#"(function () {
  'use strict';
  var HOST_ID = '__aster_reader_host';
  var existing = document.getElementById(HOST_ID);
  if (existing) {
    existing.remove();
    document.documentElement.style.overflow = existing.__prevOverflow || '';
    return false;
  }
  if (!document.body) return false;

  function textLen(el) { return (el.innerText || el.textContent || '').trim().length; }
  function score(el) {
    var ps = el.querySelectorAll('p');
    var s = 0;
    for (var i = 0; i < ps.length; i++) {
      var l = textLen(ps[i]);
      if (l > 40) s += l;
    }
    var cls = ((el.className && el.className.baseVal !== undefined ? el.className.baseVal : el.className) || '') + ' ' + (el.id || '');
    if (/article|content|post|entry|story|body|main|text/i.test(cls)) s *= 1.25;
    if (/comment|footer|sidebar|nav|menu|related|share|promo|ad-|advert/i.test(cls)) s *= 0.3;
    var links = 0, la = el.querySelectorAll('a');
    for (var j = 0; j < la.length && j < 400; j++) links += textLen(la[j]);
    var total = textLen(el) || 1;
    s *= Math.max(0.1, 1 - links / total);
    return s;
  }
  var candidates = document.querySelectorAll('article, main, [role="main"], section, div');
  var best = null, bestScore = 0;
  for (var i = 0; i < candidates.length && i < 3000; i++) {
    var c = candidates[i];
    var sc = score(c);
    // Prefer the innermost element that still holds most of the text.
    if (sc > bestScore * 1.05 || (best && best.contains(c) && sc > bestScore * 0.85)) {
      best = c; bestScore = sc;
    }
  }
  if (!best || bestScore < 200) best = document.body;

  var ALLOWED = { P:1, H1:1, H2:1, H3:1, H4:1, H5:1, H6:1, IMG:1, FIGURE:1, FIGCAPTION:1, PRE:1,
    CODE:1, BLOCKQUOTE:1, UL:1, OL:1, LI:1, A:1, EM:1, STRONG:1, B:1, I:1, TABLE:1, THEAD:1,
    TBODY:1, TR:1, TD:1, TH:1, BR:1, HR:1, SPAN:1, DIV:1, SECTION:1, ARTICLE:1, PICTURE:1,
    SOURCE:1, SUP:1, SUB:1, MARK:1, DL:1, DT:1, DD:1, SMALL:1, TIME:1 };
  var DROP = /(^|\s|-)(share|social|comment|related|promo|advert|ad|newsletter|subscribe|popup|modal|banner|cookie)(s)?($|\s|-)/i;
  function clean(src) {
    var out = document.createDocumentFragment();
    for (var n = src.firstChild; n; n = n.nextSibling) {
      if (n.nodeType === 3) { out.appendChild(document.createTextNode(n.nodeValue)); continue; }
      if (n.nodeType !== 1) continue;
      var tag = n.nodeName;
      var cls = (typeof n.className === 'string' ? n.className : '') + ' ' + (n.id || '');
      if (DROP.test(cls)) continue;
      try { if (getComputedStyle(n).display === 'none') continue; } catch (e) {}
      if (!ALLOWED[tag]) {
        if (/^(NAV|ASIDE|FOOTER|HEADER|FORM|BUTTON|SCRIPT|STYLE|NOSCRIPT|IFRAME|SVG|CANVAS|INPUT|SELECT|TEXTAREA|VIDEO|AUDIO|OBJECT|EMBED|TEMPLATE)$/.test(tag)) continue;
        out.appendChild(clean(n));
        continue;
      }
      var el = document.createElement(tag === 'DIV' || tag === 'SECTION' || tag === 'ARTICLE' || tag === 'SPAN' ? (tag === 'SPAN' ? 'span' : 'div') : tag.toLowerCase());
      if (tag === 'A' && n.href) { el.setAttribute('href', n.href); el.setAttribute('target', '_blank'); el.setAttribute('rel', 'noopener'); }
      if (tag === 'IMG') {
        var srcUrl = n.currentSrc || n.src || n.getAttribute('data-src') || '';
        if (!srcUrl || (n.naturalWidth && n.naturalWidth < 48)) continue;
        el.setAttribute('src', srcUrl);
        if (n.alt) el.setAttribute('alt', n.alt);
        el.setAttribute('loading', 'lazy');
        out.appendChild(el);
        continue;
      }
      if (tag === 'SOURCE') continue;
      el.appendChild(clean(n));
      if (el.childNodes.length === 0 && tag !== 'BR' && tag !== 'HR') continue;
      out.appendChild(el);
    }
    return out;
  }

  var content = clean(best);
  var titleEl = document.querySelector('h1');
  var title = (titleEl && textLen(titleEl) > 0 ? titleEl.textContent : document.title || '').trim();
  var words = ((best.innerText || '').match(/\S+/g) || []).length;
  var minutes = Math.max(1, Math.round(words / 230));

  var host = document.createElement('div');
  host.id = HOST_ID;
  host.style.cssText = 'position:fixed;inset:0;z-index:2147483647;';
  var root = host.attachShadow({ mode: 'closed' });
  var style = document.createElement('style');
  style.textContent = [
    ':host{all:initial}',
    '.wrap{position:fixed;inset:0;overflow:auto;background:#fbfaf7;color:#1f1f1f;',
    ' font:20px/1.7 Charter,"Iowan Old Style","Palatino Linotype",Georgia,serif;-webkit-font-smoothing:antialiased}',
    '@media (prefers-color-scheme: dark){.wrap{background:#18181a;color:#e6e3dc}a{color:#8ab4ff}',
    ' .meta{color:#9a968e}blockquote{border-color:#444}pre,code{background:#26262a}}',
    'article{max-width:42rem;margin:0 auto;padding:4.5rem 1.5rem 6rem}',
    'h1.t{font:700 2.1rem/1.2 -apple-system,"Segoe UI",Inter,system-ui,sans-serif;margin:0 0 .6rem;letter-spacing:-.01em}',
    '.meta{font:14px/1.4 -apple-system,"Segoe UI",system-ui,sans-serif;color:#6d6a64;margin-bottom:2.4rem}',
    'h1,h2,h3,h4{font-family:-apple-system,"Segoe UI",Inter,system-ui,sans-serif;line-height:1.3;margin:2rem 0 .8rem}',
    'p{margin:0 0 1.2em}img{max-width:100%;height:auto;border-radius:10px;display:block;margin:1.6rem auto}',
    'a{color:#0a66d8;text-decoration:underline;text-underline-offset:2px}',
    'blockquote{margin:1.4rem 0;padding:.2rem 1.2rem;border-left:3px solid #d8d4cc;font-style:italic}',
    'pre{overflow:auto;padding:1rem;border-radius:8px;background:#f0eee9;font-size:15px;line-height:1.5}',
    'code{font-family:ui-monospace,"Cascadia Code",Consolas,monospace;font-size:.85em;background:#f0eee9;padding:.1em .3em;border-radius:4px}',
    'pre code{background:none;padding:0}figure{margin:1.6rem 0}figcaption{font-size:14px;opacity:.7;text-align:center}',
    'table{border-collapse:collapse;width:100%;font-size:16px}td,th{border:1px solid rgba(128,128,128,.3);padding:.4rem .6rem}',
    '.close{position:fixed;top:14px;right:18px;width:34px;height:34px;border-radius:17px;border:0;cursor:pointer;',
    ' background:rgba(128,128,128,.16);color:inherit;font:20px/34px system-ui,sans-serif}',
    '.close:hover{background:rgba(128,128,128,.28)}'
  ].join('\n');
  var wrap = document.createElement('div');
  wrap.className = 'wrap';
  var btn = document.createElement('button');
  btn.className = 'close';
  btn.title = 'Close reader view';
  btn.textContent = '×';
  var art = document.createElement('article');
  var h = document.createElement('h1');
  h.className = 't';
  h.textContent = title;
  var meta = document.createElement('div');
  meta.className = 'meta';
  meta.textContent = location.hostname.replace(/^www\./, '') + ' · ' + minutes + ' min read';
  art.appendChild(h);
  art.appendChild(meta);
  // Drop a duplicated leading h1 from the extracted content.
  var firstH1 = content.querySelector && content.querySelector('h1');
  if (firstH1 && firstH1.textContent.trim() === title) firstH1.remove();
  art.appendChild(content);
  wrap.appendChild(btn);
  wrap.appendChild(art);
  root.appendChild(style);
  root.appendChild(wrap);
  host.__prevOverflow = document.documentElement.style.overflow;
  document.documentElement.style.overflow = 'hidden';
  function close() {
    host.remove();
    document.documentElement.style.overflow = host.__prevOverflow || '';
    window.removeEventListener('keydown', onKey, true);
  }
  function onKey(e) { if (e.key === 'Escape') close(); }
  btn.addEventListener('click', close);
  window.addEventListener('keydown', onKey, true);
  document.documentElement.appendChild(host);
  wrap.focus();
  return true;
})()"#;

/// Feature #189 — "Table to spreadsheet". Finds every data table on the page and downloads it
/// as a CSV (one table → straight download; several → a small picker). Self-contained: builds the
/// CSV in-page and triggers a normal download, which flows through Aster's download pipeline.
pub const TABLE_EXPORT: &str = r#"(function () {
  'use strict';
  var HOST_ID = '__aster_tablexport';
  var old = document.getElementById(HOST_ID);
  if (old) { old.remove(); }

  function cellText(td) {
    return (td.innerText || td.textContent || '').replace(/\s+/g, ' ').trim();
  }
  function csvField(s) {
    if (/[",\n\r]/.test(s)) return '"' + s.replace(/"/g, '""') + '"';
    return s;
  }
  function tableToCsv(tbl) {
    var rows = tbl.querySelectorAll('tr');
    var out = [];
    for (var i = 0; i < rows.length; i++) {
      var cells = rows[i].querySelectorAll('th,td');
      if (!cells.length) continue;
      var line = [];
      for (var j = 0; j < cells.length; j++) line.push(csvField(cellText(cells[j])));
      out.push(line.join(','));
    }
    return out.join('\r\n');
  }
  function download(csv, name) {
    try {
      var blob = new Blob(['\ufeff' + csv], { type: 'text/csv;charset=utf-8' });
      var url = URL.createObjectURL(blob);
      var a = document.createElement('a');
      a.href = url; a.download = name;
      document.documentElement.appendChild(a);
      a.click();
      setTimeout(function () { a.remove(); URL.revokeObjectURL(url); }, 4000);
    } catch (e) { /* ignore */ }
  }
  function slug() {
    return (location.hostname.replace(/^www\./, '') || 'page').replace(/[^a-z0-9.-]+/gi, '-');
  }

  var all = [].slice.call(document.querySelectorAll('table'));
  var tables = all.filter(function (t) { return t.querySelectorAll('tr').length >= 2; });

  // A tiny shadow-root notice / picker so page CSS can't touch it.
  var host = document.createElement('div');
  host.id = HOST_ID;
  host.style.cssText = 'position:fixed;z-index:2147483647;left:50%;bottom:26px;transform:translateX(-50%);';
  var root = host.attachShadow({ mode: 'closed' });
  var st = document.createElement('style');
  st.textContent = [
    ':host{all:initial}',
    '.box{font:14px/1.5 -apple-system,"Segoe UI",system-ui,sans-serif;background:#1f2430;color:#f4f6fb;',
    ' border-radius:14px;box-shadow:0 12px 40px rgba(0,0,0,.4);padding:14px 16px;min-width:260px;max-width:min(92vw,520px)}',
    '.ttl{font-weight:600;margin-bottom:8px}',
    '.row{display:flex;align-items:center;justify-content:space-between;gap:12px;padding:6px 0;border-top:1px solid rgba(255,255,255,.08)}',
    'button{font:inherit;cursor:pointer;border:0;border-radius:9px;padding:6px 12px;background:#3b82f6;color:#fff}',
    'button.ghost{background:rgba(255,255,255,.12)}',
    '.bar{display:flex;gap:8px;margin-top:10px;justify-content:flex-end}'
  ].join('');
  root.appendChild(st);
  var box = document.createElement('div'); box.className = 'box'; root.appendChild(box);
  function close() { host.remove(); }
  function title(t) { var d = document.createElement('div'); d.className = 'ttl'; d.textContent = t; box.appendChild(d); }

  if (tables.length === 0) {
    title('No data tables found on this page.');
    var bar0 = document.createElement('div'); bar0.className = 'bar';
    var ok0 = document.createElement('button'); ok0.textContent = 'OK'; ok0.onclick = close;
    bar0.appendChild(ok0); box.appendChild(bar0);
    document.documentElement.appendChild(host);
    setTimeout(close, 4000);
    return false;
  }
  if (tables.length === 1) {
    download(tableToCsv(tables[0]), slug() + '.csv');
    title('Downloaded 1 table as CSV.');
    document.documentElement.appendChild(host);
    setTimeout(close, 2500);
    return true;
  }
  title('Found ' + tables.length + ' tables — pick one, or download all.');
  tables.forEach(function (tbl, i) {
    var row = document.createElement('div'); row.className = 'row';
    var label = document.createElement('span');
    label.textContent = 'Table ' + (i + 1) + ' · ' + tbl.querySelectorAll('tr').length + ' rows';
    var b = document.createElement('button'); b.textContent = 'Download';
    b.onclick = function () { download(tableToCsv(tbl), slug() + '-table' + (i + 1) + '.csv'); };
    row.appendChild(label); row.appendChild(b); box.appendChild(row);
  });
  var bar = document.createElement('div'); bar.className = 'bar';
  var allBtn = document.createElement('button'); allBtn.textContent = 'Download all';
  allBtn.onclick = function () {
    tables.forEach(function (tbl, i) {
      setTimeout(function () { download(tableToCsv(tbl), slug() + '-table' + (i + 1) + '.csv'); }, i * 350);
    });
  };
  var closeBtn = document.createElement('button'); closeBtn.className = 'ghost'; closeBtn.textContent = 'Close';
  closeBtn.onclick = close;
  bar.appendChild(closeBtn); bar.appendChild(allBtn); box.appendChild(bar);
  document.documentElement.appendChild(host);
  return true;
})()"#;

/// Feature #955 — "Page to podcast". Reads the page's main text aloud with the browser's speech
/// engine, behind a small floating control bar (play/pause, stop, speed). Calling it again closes
/// the bar and stops speaking. Self-contained; no network, no data leaves the device.
pub const READ_ALOUD: &str = r#"(function () {
  'use strict';
  var HOST_ID = '__aster_readaloud';
  var existing = document.getElementById(HOST_ID);
  if (existing) { if (existing.__stop) existing.__stop(); return false; }
  if (!('speechSynthesis' in window)) {
    return false;
  }

  function textLen(el) { return (el.innerText || el.textContent || '').trim().length; }
  // Reuse a light version of the reader heuristic to find the main content root.
  function pickRoot() {
    var cands = document.querySelectorAll('article, main, [role="main"], section, div');
    var best = document.body, bestScore = 0;
    for (var i = 0; i < cands.length && i < 2500; i++) {
      var el = cands[i], ps = el.querySelectorAll('p'), s = 0;
      for (var j = 0; j < ps.length; j++) { var l = textLen(ps[j]); if (l > 40) s += l; }
      if (s > bestScore) { best = el; bestScore = s; }
    }
    return best;
  }
  var root = pickRoot();
  var blocks = root.querySelectorAll('h1,h2,h3,h4,p,li,blockquote');
  var chunks = [];
  if (blocks.length) {
    for (var i = 0; i < blocks.length; i++) {
      var t = (blocks[i].innerText || blocks[i].textContent || '').replace(/\s+/g, ' ').trim();
      if (t.length > 1) chunks.push(t);
    }
  }
  if (!chunks.length) {
    var whole = (root.innerText || document.body.innerText || '').replace(/\s+/g, ' ').trim();
    if (whole) chunks = whole.match(/[^.!?]+[.!?]*/g) || [whole];
  }
  if (!chunks.length) return false;

  var synth = window.speechSynthesis;
  var idx = 0, rate = 1, paused = false, stopped = false;

  var host = document.createElement('div');
  host.id = HOST_ID;
  host.style.cssText = 'position:fixed;z-index:2147483647;left:50%;bottom:24px;transform:translateX(-50%);';
  var sr = host.attachShadow({ mode: 'closed' });
  var style = document.createElement('style');
  style.textContent = [
    ':host{all:initial}',
    '.bar{display:flex;align-items:center;gap:10px;font:14px/1 -apple-system,"Segoe UI",system-ui,sans-serif;',
    ' background:#1f2430;color:#f4f6fb;border-radius:999px;padding:8px 14px;box-shadow:0 12px 40px rgba(0,0,0,.4)}',
    'button{font:inherit;cursor:pointer;border:0;border-radius:999px;width:34px;height:34px;background:rgba(255,255,255,.12);color:#fff}',
    'button.play{background:#3b82f6;width:auto;padding:0 16px;height:34px}',
    '.pos{opacity:.75;font-variant-numeric:tabular-nums;min-width:62px;text-align:center}',
    '.rate{opacity:.9;min-width:40px;text-align:center}'
  ].join('');
  sr.appendChild(style);
  var bar = document.createElement('div'); bar.className = 'bar';
  function mk(txt, cls) { var b = document.createElement('button'); if (cls) b.className = cls; b.textContent = txt; bar.appendChild(b); return b; }
  var playBtn = mk('Pause', 'play');
  var slow = mk('−'); var rateLbl = document.createElement('span'); rateLbl.className = 'rate'; rateLbl.textContent = '1.0×'; bar.appendChild(rateLbl);
  var fast = mk('+');
  var pos = document.createElement('span'); pos.className = 'pos'; pos.textContent = '1/' + chunks.length; bar.appendChild(pos);
  var stopBtn = mk('✕');
  sr.appendChild(bar);

  function speakNext() {
    if (stopped || idx >= chunks.length) { if (idx >= chunks.length) finish(); return; }
    pos.textContent = (idx + 1) + '/' + chunks.length;
    var u = new SpeechSynthesisUtterance(chunks[idx]);
    u.rate = rate;
    u.onend = function () { if (!stopped && !paused) { idx++; speakNext(); } };
    u.onerror = function () { if (!stopped) { idx++; speakNext(); } };
    synth.speak(u);
  }
  function finish() { playBtn.textContent = 'Replay'; paused = true; }
  function stop() { stopped = true; try { synth.cancel(); } catch (e) {} host.remove(); }
  host.__stop = stop;

  playBtn.onclick = function () {
    if (idx >= chunks.length) { idx = 0; stopped = false; paused = false; playBtn.textContent = 'Pause'; speakNext(); return; }
    if (paused) { paused = false; playBtn.textContent = 'Pause'; try { synth.resume(); } catch (e) {} if (!synth.speaking) speakNext(); }
    else { paused = true; playBtn.textContent = 'Play'; try { synth.pause(); } catch (e) {} }
  };
  function setRate(r) { rate = Math.max(0.5, Math.min(2.5, r)); rateLbl.textContent = rate.toFixed(1) + '×';
    // Rate changes apply to the next chunk; nudge by restarting the current utterance.
    if (!paused && !stopped && synth.speaking) { try { synth.cancel(); } catch (e) {} speakNext(); } }
  slow.onclick = function () { setRate(rate - 0.1); };
  fast.onclick = function () { setRate(rate + 0.1); };
  stopBtn.onclick = stop;

  document.documentElement.appendChild(host);
  try { synth.cancel(); } catch (e) {}
  speakNext();
  return true;
})()"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_script_has_bindings() {
        let s = init_script();
        assert!(!s.contains("__ASTER_BINDINGS__"));
        assert!(s.contains("\"focusAddressBar\""));
    }

    #[test]
    fn find_call_escapes() {
        let s = find_call("a\"); alert(1); (\"", true);
        assert!(s.contains(r#""a\"); alert(1); (\"""#));
    }

    #[test]
    fn table_export_is_self_contained() {
        // Feature #189: must be a runnable IIFE that reads tables and downloads CSV.
        assert!(TABLE_EXPORT.trim_start().starts_with("(function"));
        assert!(TABLE_EXPORT.contains("querySelectorAll"));
        assert!(TABLE_EXPORT.contains("Blob"));
        // CSV with a UTF-8 BOM so spreadsheets open it cleanly.
        assert!(TABLE_EXPORT.contains("\\ufeff"));
        // No stray full-width punctuation (a past bug): only ASCII dots in member access.
        assert!(!TABLE_EXPORT.contains('．'));
    }

    #[test]
    fn read_aloud_uses_speech_synthesis_and_toggles() {
        // Feature #955: TTS of the page, calling again stops it.
        assert!(READ_ALOUD.trim_start().starts_with("(function"));
        assert!(READ_ALOUD.contains("speechSynthesis"));
        assert!(READ_ALOUD.contains("__stop"));
        assert!(!READ_ALOUD.contains('．'));
    }
}
