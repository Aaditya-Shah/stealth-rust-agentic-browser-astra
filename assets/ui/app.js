/* Aster browser chrome UI.
 * Vanilla JS, no build step. Talks to the Rust core through window.ipc.postMessage and
 * receives messages through window.Aster.receive (see docs/PROTOCOL.md).
 * When window.ipc is missing (opened in a normal browser), a small mock backend is installed
 * at the bottom of this file so the UI can be developed and tested standalone. */
(() => {
'use strict';

/* ================================================================ utils */
const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));
const raf = (fn) => requestAnimationFrame(fn);
const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
const ESC = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };
const esc = (s) => String(s == null ? '' : s).replace(/[&<>"']/g, (c) => ESC[c]);
const icon = (name, cls = '') => `<svg class="ic ${cls}"><use href="#i-${name}"/></svg>`;
const isInternal = (url) => typeof url === 'string' && url.startsWith('aster://');
const internalKey = (url) => (url || '').replace(/^aster:\/\//, '').split(/[/?#]/)[0] || 'newtab';
const prefersReducedMotion = () => document.documentElement.dataset.motion === 'reduce' ||
  matchMedia('(prefers-reduced-motion: reduce)').matches;

function h(tag, attrs, html) {
  const el = document.createElement(tag);
  if (attrs) for (const k in attrs) {
    const v = attrs[k];
    if (v == null || v === false) continue;
    if (k === 'class') el.className = v;
    else if (k === 'style') el.style.cssText = v;
    else el.setAttribute(k, v === true ? '' : v);
  }
  if (html != null) el.innerHTML = html;
  return el;
}

function hostOf(url) {
  if (!url) return '';
  if (isInternal(url)) return url;
  try { return new URL(url).hostname.replace(/^www\./, ''); } catch { return url; }
}
function hashHue(s) {
  let x = 0;
  for (let i = 0; i < s.length; i++) x = (x * 31 + s.charCodeAt(i)) | 0;
  return Math.abs(x) % 360;
}
const INTERNAL_META = {
  newtab: { title: 'New Tab', icon: 'sparkle' },
  settings: { title: 'Settings', icon: 'gear' },
  history: { title: 'History', icon: 'clock' },
  bookmarks: { title: 'Bookmarks', icon: 'bookmark' },
  downloads: { title: 'Downloads', icon: 'download' },
  privacy: { title: 'Privacy audit', icon: 'shield' },
  extensions: { title: 'Extensions', icon: 'puzzle' },
  devtools: { title: 'Developer Tools', icon: 'code' },
  insights: { title: 'Insights', icon: 'sparkle' },
  moneySaved: { title: 'Money saved', icon: 'coin' },
  'weekly-saved': { title: 'Weekly Saved', icon: 'clock' },
  rewind: { title: 'Rewind', icon: 'clock' },
  about: { title: 'About Aster', icon: 'info' },
};
function tabTitle(t) {
  if (!t) return '';
  if (isInternal(t.url)) { const m = INTERNAL_META[internalKey(t.url)]; if (m && (!t.title || t.title === t.url)) return m.title; }
  return t.title || hostOf(t.url) || 'Untitled';
}
/** Favicon markup: internal glyph, image (with letter fallback), or a letter avatar. */
function favHTML(url, favicon, title) {
  if (isInternal(url)) {
    const m = INTERNAL_META[internalKey(url)] || INTERNAL_META.newtab;
    return `<span class="fav"><span class="sys">${icon(m.icon)}</span></span>`;
  }
  const host = hostOf(url) || title || '?';
  const letter = esc((siteName(host) || host).charAt(0) || '?');
  const letterHTML = `<span class="letter" style="--h:${hashHue(host)}">${letter}</span>`;
  if (favicon && /^(https?:|data:)/.test(favicon)) {
    return `<span class="fav" data-host="${esc(host)}"><img src="${esc(favicon)}" alt="" data-fallback="1"></span>`;
  }
  return `<span class="fav">${letterHTML}</span>`;
}
// Broken favicons fall back to a letter avatar (capture-phase listener, one for the whole doc).
document.addEventListener('error', (e) => {
  const img = e.target;
  if (img && img.tagName === 'IMG' && img.dataset.fallback) {
    const fav = img.parentElement;
    const host = (fav && fav.dataset.host) || '?';
    if (fav) fav.innerHTML = `<span class="letter" style="--h:${hashHue(host)}">${esc((siteName(host) || host).charAt(0))}</span>`;
  }
}, true);

function fmtTime(ms) {
  return new Date(ms).toLocaleTimeString(LOCALE, { hour: 'numeric', minute: '2-digit' });
}
/** Masks a secret token, keeping only a short prefix. */
function maskToken(s) {
  s = String(s || '');
  if (s.length <= 8) return '••••••••';
  return s.slice(0, 4) + '••••••••••••' + s.slice(-2);
}
function fmtBytes(n) {
  if (n == null) return '';
  const u = ['B', 'KB', 'MB', 'GB', 'TB']; let i = 0;
  while (n >= 1000 && i < u.length - 1) { n /= 1000; i++; }
  return (i ? n.toFixed(n < 10 ? 1 : 0) : n) + ' ' + u[i];
}
// navigator.language can be a POSIX tag such as "C" in some Linux sessions; Intl throws on those.
const LOCALE = (() => { try { const l = navigator.language || 'en-US'; new Intl.NumberFormat(l); return l; } catch { return 'en-US'; } })();
const NUM = new Intl.NumberFormat(LOCALE);
let NUMC; try { NUMC = new Intl.NumberFormat(LOCALE, { notation: 'compact', maximumFractionDigits: 1 }); } catch { NUMC = NUM; }
function fmtNum(n) { return NUM.format(n || 0); }
function fmtCompact(n) { return (n || 0) < 10000 ? fmtNum(n) : NUMC.format(n); }
/** The memorable part of a host: "en.wikipedia.org" -> "wikipedia", "bbc.co.uk" -> "bbc". */
function siteName(host) {
  // IP addresses have no "memorable part": 127.0.0.1 must not become "0".
  if (/^[\d.]+$/.test(host || '') || /[:[\]]/.test(host || '')) return host;
  const parts = (host || '').split('.').filter(Boolean);
  if (parts.length < 2) return parts[0] || '';
  let i = parts.length - 2;
  if (parts[i].length <= 3 && parts.length >= 3 && /^(co|com|org|net|gov|ac|edu)$/.test(parts[i])) i--;
  return parts[i];
}
function dayLabel(ms) {
  const d = new Date(ms); const today = new Date(); today.setHours(0, 0, 0, 0);
  const that = new Date(d); that.setHours(0, 0, 0, 0);
  const diff = Math.round((today - that) / 86400000);
  if (diff === 0) return 'Today';
  if (diff === 1) return 'Yesterday';
  if (diff < 7) return d.toLocaleDateString(LOCALE, { weekday: 'long' });
  return d.toLocaleDateString(LOCALE, { weekday: 'long', month: 'long', day: 'numeric', year: d.getFullYear() === today.getFullYear() ? undefined : 'numeric' });
}
/** Parses any CSS colour to [r,g,b] using the browser itself. */
const colorProbe = document.createElement('span');
function toRGB(color) {
  if (!color) return null;
  const m = /^#([0-9a-f]{3,8})$/i.exec(color.trim());
  if (m) {
    let x = m[1];
    if (x.length <= 4) x = x.split('').map((c) => c + c).join('');
    return [parseInt(x.slice(0, 2), 16), parseInt(x.slice(2, 4), 16), parseInt(x.slice(4, 6), 16)];
  }
  colorProbe.style.color = ''; colorProbe.style.color = color;
  if (!colorProbe.style.color) return null;
  document.body.appendChild(colorProbe);
  const c = getComputedStyle(colorProbe).color; colorProbe.remove();
  const n = c.match(/[\d.]+/g);
  return n && n.length >= 3 ? [+n[0], +n[1], +n[2]] : null;
}
function looksLikeUrl(s) {
  s = s.trim();
  if (!s || /\s/.test(s)) return false;
  return /^(https?|aster|file):/i.test(s) || /^localhost(:\d+)?(\/|$)/i.test(s) || /^[\w-]+(\.[\w-]+)+(:\d+)?(\/.*)?$/.test(s);
}
/** Fuzzy subsequence match. Returns score (higher is better) or -1. */
function fuzzy(q, text) {
  if (!q) return 0;
  text = text.toLowerCase(); q = q.toLowerCase();
  const direct = text.indexOf(q);
  if (direct >= 0) return 1000 - direct * 2 - text.length * 0.1 + (direct === 0 || /\W/.test(text[direct - 1]) ? 200 : 0);
  let ti = 0, score = 0, streak = 0;
  for (let qi = 0; qi < q.length; qi++) {
    const c = q[qi]; if (c === ' ') continue;
    const found = text.indexOf(c, ti);
    if (found < 0) return -1;
    streak = found === ti ? streak + 1 : 0;
    score += 10 + streak * 6 + (found === 0 || /\W/.test(text[found - 1]) ? 14 : 0) - Math.min(found - ti, 10);
    ti = found + 1;
  }
  return score - text.length * 0.1;
}
function highlight(text, q) {
  text = String(text || '');
  if (!q) return esc(text);
  const i = text.toLowerCase().indexOf(q.toLowerCase());
  if (i < 0) return esc(text);
  return esc(text.slice(0, i)) + '<mark>' + esc(text.slice(i, i + q.length)) + '</mark>' + esc(text.slice(i + q.length));
}

/* ================================================================ state */
const S = {
  state: { tabs: [], groups: [], activeId: null, focusMode: false, isMaximized: false, platform: 'windows', memory: { awakeTabs: 0, sleepingTabs: 0 } },
  workspaces: [],       // { id, name }[] — synced from app state (session persistence per workspace)
  activeWorkspaceId: null,
  settings: null,
  tabsById: new Map(),
  groupsById: new Map(),
  bookmarked: new Map(),   // url -> bool
  stats: null,
  downloads: new Map(),    // id -> DownloadEntry (live updates)
  hidden: new Set(),       // tokens currently hiding the native content view
  sidebarShown: true,
  ready: false,
};
const active = () => S.tabsById.get(S.state.activeId) || null;
const activeIsWeb = () => { const t = active(); return !!t && !isInternal(t.url); };
const root = document.documentElement;
const app = $('#app');

/* ================================================================== ipc */
function send(cmd, fields) {
  const msg = Object.assign({ cmd }, fields || {});
  try { window.ipc.postMessage(JSON.stringify(msg)); } catch (e) { console.warn('[aster] ipc failed', e); }
}
let reqSeq = 1;
const pending = new Map();
/** request {reqId, kind, query?, limit?} -> Promise<data> */
function request(kind, extra) {
  const reqId = reqSeq++;
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => { pending.delete(reqId); reject(new Error('timeout: ' + kind)); }, 10000);
    pending.set(reqId, { resolve, reject, timer });
    send('request', Object.assign({ reqId, kind }, extra || {}));
  });
}

/* ======================================================= theme/settings */
const darkMQ = matchMedia('(prefers-color-scheme: dark)');
function applyTheme() {
  const t = (S.settings && S.settings.theme) || 'system';
  root.dataset.theme = t === 'system' ? (darkMQ.matches ? 'dark' : 'light') : t;
}
darkMQ.addEventListener && darkMQ.addEventListener('change', applyTheme);

function applyAccent(color) {
  const rgb = toRGB(color) || [10, 132, 255];
  root.style.setProperty('--accent', `rgb(${rgb.join(',')})`);
  root.style.setProperty('--accent-rgb', rgb.join(', '));
  const lum = (0.299 * rgb[0] + 0.587 * rgb[1] + 0.114 * rgb[2]) / 255;
  root.style.setProperty('--accent-text', lum > 0.72 ? '#1d1d1f' : '#fff');
}

function applySettings(next) {
  const prev = S.settings;
  S.settings = next;
  applyTheme();
  applyAccent(next.accent);
  root.dataset.compact = String(!!next.compact);
  root.dataset.motion = next.reduceMotion ? 'reduce' : 'auto';
  const sideChanged = !prev || prev.sidebarSide !== next.sidebarSide;
  app.classList.toggle('sb-right', next.sidebarSide === 'right');
  if (!prev) {
    S.sidebarShown = next.sidebarVisible !== false;
    app.classList.toggle('sb-hidden', !S.sidebarShown);
    app.classList.toggle('sb-collapsed', !S.sidebarShown);
  } else if ((next.sidebarVisible !== false) !== S.sidebarShown) {
    setSidebar(next.sidebarVisible !== false, false);
  }
  if (sideChanged || !prev || prev.compact !== next.compact) layoutChanged();
  // one-line notice the first time developer tools become available this session
  if (prev && !prev.devToolsEnabled && next.devToolsEnabled && !S._devNoticed) {
    S._devNoticed = true;
    toast('Developer tools on — only test systems you own or are authorized to test', 'info');
  }
  renderChrome();
  if (Page.current && Page.current.onSettings) Page.current.onSettings(prev);
}

/* ============================================ layout + content rect */
let lastRectKey = '';
let animating = 0;
function cssPx(name) { return parseFloat(getComputedStyle(root).getPropertyValue(name)) || 0; }
/** Exact content rect of the frame, CSS px relative to the window. */
function measureRect() {
  const r = $('#frame').getBoundingClientRect();
  return { x: Math.round(r.left), y: Math.round(r.top), width: Math.round(r.width), height: Math.round(r.height) };
}
/** Where the frame WILL be once current transitions settle (layout is formulaic). */
function predictRect() {
  const W = window.innerWidth, H = window.innerHeight;
  const inset = cssPx('--inset'), top = cssPx('--topbar'), sbw = cssPx('--sbw');
  const focus = app.classList.contains('focus');
  const sb = S.sidebarShown && !focus ? sbw : 0;
  const right = app.classList.contains('sb-right');
  const y = focus ? inset : top;
  const x = (right ? 0 : sb) + inset;
  return { x: Math.round(x), y: Math.round(y), width: Math.round(W - sb - 2 * inset), height: Math.round(H - y - inset) };
}
function sendRect(rect) {
  const key = `${rect.x},${rect.y},${rect.width},${rect.height}`;
  if (key === lastRectKey) return;
  lastRectKey = key;
  S.contentRect = rect;
  send('setContentRect', rect);
}
let rectRAF = 0;
function reportRect() {
  if (animating) return;
  cancelAnimationFrame(rectRAF);
  rectRAF = raf(() => sendRect(measureRect()));
}
/** Call around any change that moves the frame. Shrinking: report the final rect immediately so
 * the native view never covers chrome that is animating in; growing: report after the animation. */
function layoutChanged() {
  const cur = S.contentRect || measureRect();
  const next = predictRect();
  const grows = next.x <= cur.x && next.y <= cur.y && next.x + next.width >= cur.x + cur.width && next.y + next.height >= cur.y + cur.height;
  if (!grows) sendRect(next);
  animating++;
  let tries = 0;
  const same = (a, b) => a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height;
  const done = () => {
    // wait until the frame has really settled where the layout says it will be (spring tails)
    if (animating === 1 && !same(measureRect(), predictRect()) && tries++ < 12) { setTimeout(done, 40); return; }
    animating = Math.max(0, animating - 1);
    if (!animating) sendRect(measureRect());
  };
  setTimeout(done, prefersReducedMotion() ? 20 : 380);
}
new ResizeObserver(reportRect).observe($('#frame'));
window.addEventListener('resize', reportRect);

/* =================================== native content visibility (overlays) */
function hideContent(token, on) {
  const before = S.hidden.size;
  if (on) S.hidden.add(token); else S.hidden.delete(token);
  const after = S.hidden.size;
  if ((before === 0) !== (after === 0)) {
    send('setContentVisible', { visible: after === 0 });
    renderCover();
  }
}
function renderCover() {
  const t = active();
  const covered = S.hidden.size > 0 && t && !isInternal(t.url);
  $('#frame').classList.toggle('covered', !!covered);
  if (covered) {
    $('.cover-fav').innerHTML = favHTML(t.url, t.favicon, t.title);
    $('.cover-title').textContent = tabTitle(t);
  }
}
function rectsOverlap(a, b) {
  return !!a && !!b && a.left < b.x + b.width && a.right > b.x && a.top < b.y + b.height && a.bottom > b.y;
}

/* =================================================== sidebar / focus */
function setSidebar(show, persist = true) {
  if (show === S.sidebarShown) return;
  S.sidebarShown = show;
  if (show) {
    app.classList.remove('sb-collapsed');
    app.classList.add('sb-hidden');
    void app.offsetWidth;
    app.classList.remove('sb-hidden');
    layoutChanged();
  } else {
    if ($('#omni').classList.contains('editing')) $('#omni-input').blur();
    app.classList.add('sb-hidden');
    app.classList.add('sb-collapsed');
    layoutChanged();
  }
  if (persist) send('setSetting', { key: 'sidebarVisible', value: show });
}
function applyFocusMode(on) {
  if (app.classList.contains('focus') === on) return;
  app.classList.toggle('focus', on);
  layoutChanged();
}

/* ======================================================== tab list render */
const GROUP_COLORS = {
  grey: '#8E8E93', gray: '#8E8E93', blue: '#0A84FF', red: '#FF453A', yellow: '#E5B000', green: '#30C35A',
  pink: '#FF375F', purple: '#BF5AF2', cyan: '#32ADE6', orange: '#FF9500',
};
const groupColor = (c) => GROUP_COLORS[c] || c || GROUP_COLORS.blue;
const rowEls = new Map();    // tab id -> row element (list rows)
const tileEls = new Map();   // tab id -> tile element (pinned grid)
const groupEls = new Map();  // group id -> group element
let lastOrderKey = '';

function makeRow(t) {
  const el = h('div', { class: 'tab', role: 'listitem', 'data-tab': t.id });
  el.innerHTML = '<span class="fav-slot"></span><span class="t-title"></span><span class="t-badges"></span>' +
    `<button class="t-close" data-act="closeTabBtn" title="Close tab (Ctrl+W)" tabindex="-1">${icon('x')}</button>`;
  el._p = {};
  return el;
}
function makeTile(t) {
  const el = h('div', { class: 'tile', 'data-tab': t.id });
  el.innerHTML = '<span class="fav-slot"></span><i class="tile-dot"></i>';
  el._p = {};
  return el;
}
function setFav(slot, t, p) {
  const key = t.loading && !t.sleeping ? 'L' : `${t.url}|${t.favicon || ''}`;
  if (p.fav === key) return;
  p.fav = key;
  slot.innerHTML = key === 'L' ? '<span class="fav"><span class="spinner"></span></span>' : favHTML(t.url, t.favicon, t.title);
}
function updateRow(el, t, isActive) {
  const p = el._p;
  setFav(el.firstChild, t, p);
  const title = tabTitle(t);
  if (p.title !== title) { p.title = title; el.children[1].textContent = title; el.title = title + (isInternal(t.url) ? '' : '\n' + t.url); }
  const badges = (t.sleeping ? 's' : '') + (t.audible || t.muted ? (t.muted ? 'm' : 'a') : '');
  if (p.badges !== badges) {
    p.badges = badges;
    let b = '';
    if (t.audible || t.muted) b += `<button class="t-audio" data-act="muteTabBtn" title="${t.muted ? 'Unmute' : 'Mute'} tab" tabindex="-1">${icon(t.muted ? 'muted' : 'sound')}</button>`;
    if (t.sleeping) b += `<span title="Sleeping — memory freed">${icon('moon')}</span>`;
    el.children[2].innerHTML = b;
  }
  el.classList.toggle('active', isActive);
  el.classList.toggle('sleeping', !!t.sleeping);
  el.classList.toggle('audible', !!t.audible);
  el.classList.toggle('muted', !!t.muted);
  el.setAttribute('aria-current', isActive ? 'page' : 'false');
}
function updateTile(el, t, isActive) {
  setFav(el.firstChild, t, el._p);
  el.title = tabTitle(t);
  el.classList.toggle('active', isActive);
  el.classList.toggle('sleeping', !!t.sleeping);
  el.classList.toggle('audible', !!t.audible && !t.muted);
  el.classList.toggle('loading', !!t.loading && !t.sleeping);
}
function makeGroup(g) {
  const el = h('div', { class: 'group', 'data-group': g.id });
  el.innerHTML = `<div class="g-head" data-act="toggleGroup"><span class="g-chip"><span class="g-dot"></span><span class="g-name"></span></span>` +
    `<span class="g-count"></span><span class="g-chev">${icon('chev-down')}</span></div><div class="g-body"><div class="g-inner"></div></div>`;
  el._p = {};
  return el;
}
function updateGroup(el, g, count) {
  const p = el._p;
  if (p.color !== g.color) {
    p.color = g.color;
    const c = groupColor(g.color); const rgb = toRGB(c) || [10, 132, 255];
    el.style.setProperty('--gc', c); el.style.setProperty('--gc-rgb', rgb.join(','));
  }
  if (p.name !== g.name && !el.querySelector('.g-name-input')) { p.name = g.name; $('.g-name', el).textContent = g.name || 'Untitled group'; }
  if (p.count !== count) { p.count = count; $('.g-count', el).textContent = count; }
  el.classList.toggle('collapsed', !!g.collapsed);
}
/** Puts `els` into `parent` in order with the fewest DOM moves; removes anything else. */
function reconcile(parent, els) {
  let i = 0;
  for (const el of els) {
    const cur = parent.children[i];
    if (cur !== el) parent.insertBefore(el, cur || null);
    i++;
  }
  while (parent.children.length > els.length) parent.lastElementChild.remove();
}
/** FLIP: animate elements from their previous positions to their new ones. */
function flip(els, before) {
  if (prefersReducedMotion()) return;
  const moved = [];
  for (const el of els) {
    const a = before.get(el); if (!a || !el.isConnected) continue;
    const b = el.getBoundingClientRect();
    const dx = a.left - b.left, dy = a.top - b.top;
    if (Math.abs(dx) < 0.5 && Math.abs(dy) < 0.5) continue;
    el.style.transition = 'none';
    el.style.transform = `translate(${dx}px, ${dy}px)`;
    moved.push(el);
  }
  if (!moved.length) return;
  void document.body.offsetWidth;
  for (const el of moved) {
    el.style.transition = 'transform .36s var(--spring), background-color .14s ease, box-shadow .2s ease, opacity .22s ease';
    el.style.transform = '';
    const clear = () => { el.style.transition = ''; el.removeEventListener('transitionend', clear); };
    el.addEventListener('transitionend', clear);
  }
}

/** Visual order of the sidebar: pinned first, then ungrouped tabs and groups (at their first tab). */
function sidebarModel() {
  const pinned = [], items = [], groups = new Map();
  const aw = S.activeWorkspaceId;
  for (const t of S.state.tabs) {
    if (t.workspaceId != null && t.workspaceId !== aw) continue;
    if (t.pinned) { pinned.push(t); continue; }
    const g = t.group != null ? S.groupsById.get(t.group) : null;
    if (g) {
      let entry = groups.get(g.id);
      if (!entry) { entry = { group: g, tabs: [] }; groups.set(g.id, entry); items.push(entry); }
      entry.tabs.push(t);
    } else items.push({ tab: t });
  }
  return { pinned, items };
}
function visualTabOrder() {
  const m = sidebarModel(); const out = m.pinned.slice();
  for (const it of m.items) if (it.tab) out.push(it.tab); else out.push(...it.tabs);
  return out;
}

function renderTabs() {
  if (DnD.active) return; // never yank rows out from under the pointer
  const { pinned, items } = sidebarModel();
  const activeId = S.state.activeId;
  const orderKey = pinned.map((t) => t.id).join(',') + '|' + items.map((it) => it.tab ? it.tab.id : 'g' + it.group.id + ':' + it.tabs.map((t) => t.id).join(',')).join(',');
  const orderChanged = orderKey !== lastOrderKey;
  let before = null;
  const all = [];
  if (orderChanged && lastOrderKey) {
    before = new Map();
    for (const el of rowEls.values()) before.set(el, el.getBoundingClientRect());
    for (const el of tileEls.values()) before.set(el, el.getBoundingClientRect());
    for (const el of groupEls.values()) before.set(el, el.getBoundingClientRect());
  }
  const firstRender = !lastOrderKey;
  lastOrderKey = orderKey;
  const seenRows = new Set(), seenTiles = new Set(), seenGroups = new Set();

  // pinned grid
  const tiles = pinned.map((t) => {
    let el = tileEls.get(t.id);
    if (!el) { el = makeTile(t); tileEls.set(t.id, el); }
    updateTile(el, t, t.id === activeId); seenTiles.add(t.id); all.push(el);
    return el;
  });
  reconcile($('#pinned'), tiles);

  // list
  const top = items.map((it) => {
    if (it.tab) {
      const t = it.tab; let el = rowEls.get(t.id);
      if (!el) { el = makeRow(t); rowEls.set(t.id, el); if (!firstRender) el.classList.add('enter'); }
      updateRow(el, t, t.id === activeId); seenRows.add(t.id); all.push(el);
      return el;
    }
    const g = it.group; let gel = groupEls.get(g.id);
    if (!gel) { gel = makeGroup(g); groupEls.set(g.id, gel); }
    updateGroup(gel, g, it.tabs.length); seenGroups.add(g.id); all.push(gel);
    const rows = it.tabs.map((t) => {
      let el = rowEls.get(t.id);
      if (!el) { el = makeRow(t); rowEls.set(t.id, el); if (!firstRender) el.classList.add('enter'); }
      updateRow(el, t, t.id === activeId); seenRows.add(t.id); all.push(el);
      return el;
    });
    reconcile($('.g-inner', gel), rows);
    return gel;
  });
  reconcile($('#tablist'), top);

  for (const [id, el] of rowEls) if (!seenRows.has(id)) { el.remove(); rowEls.delete(id); }
  for (const [id, el] of tileEls) if (!seenTiles.has(id)) { el.remove(); tileEls.delete(id); }
  for (const [id, el] of groupEls) if (!seenGroups.has(id)) { el.remove(); groupEls.delete(id); }
  if (before) flip(all, before);
  setTimeout(() => { for (const el of rowEls.values()) el.classList.remove('enter'); }, 420);
}
/** Single-tab update (Rust `tab` message): no structural change, patch in place. */
function patchTab(t) {
  const isActive = t.id === S.state.activeId;
  const row = rowEls.get(t.id); if (row) updateRow(row, t, isActive);
  const tile = tileEls.get(t.id); if (tile) updateTile(tile, t, isActive);
}

/* ======================================================= chrome render */
function renderChrome() {
  const t = active();
  const st = S.state;
  app.classList.toggle('maximized', !!st.isMaximized);
  root.dataset.platform = st.platform || '';
  if (renderChrome._max !== !!st.isMaximized) {
    renderChrome._max = !!st.isMaximized;
    const lbl = st.isMaximized ? 'Restore' : 'Maximize';
    $$('.wc.max').forEach((b) => { b.title = lbl; b.setAttribute('aria-label', lbl); });
  }
  // navigation
  const web = t && !isInternal(t.url);
  $$('[data-act="back"]').forEach((b) => b.classList.toggle('disabled', !(t && t.canGoBack)));
  $$('[data-act="forward"]').forEach((b) => b.classList.toggle('disabled', !(t && t.canGoForward)));
  const reload = $('#btn-reload');
  const loading = !!(t && t.loading && web);
  if (reload._loading !== loading) {
    reload._loading = loading;
    reload.innerHTML = icon(loading ? 'x' : 'reload');
    reload.title = loading ? 'Stop loading' : 'Reload (Ctrl+R)';
  }
  $('#progress').classList.toggle('on', loading);
  // address field (display mode)
  const omni = $('#omni');
  if (!omni.classList.contains('editing')) {
    const internal = t && isInternal(t.url);
    const newtab = internal && internalKey(t.url) === 'newtab';
    omni.classList.toggle('empty', !t || newtab);
    omni.classList.toggle('insecure', !!(web && !t.secure));
    const lockIc = !t || newtab ? 'search' : internal || t.secure ? 'lock' : 'unlock';
    const lock = $('.omni-lock');
    if (lock._ic !== lockIc) { lock._ic = lockIc; lock.innerHTML = `<use href="#i-${lockIc}"/>`; }
    lock.style.display = internal && !newtab ? 'none' : '';
    $('.omni-host').textContent = !t || newtab ? 'Search or enter website' : internal ? 'aster://' + internalKey(t.url) : hostOf(t.url);
  }
  // top bar title
  const titleBtn = $('#tb-title');
  const key = t ? `${t.id}|${t.url}|${t.title}|${t.favicon}|${t.loading}` : '';
  if (titleBtn._k !== key) {
    titleBtn._k = key;
    $('.tb-fav').innerHTML = t ? (t.loading && web ? '<span class="fav"><span class="spinner"></span></span>' : favHTML(t.url, t.favicon, t.title)) : '';
    $('.tb-name').textContent = t ? tabTitle(t) : '';
    $('.tb-host').textContent = web ? hostOf(t.url) : '';
    document.title = t ? `${tabTitle(t)} — Aster` : 'Aster';
  }
  // tint (Safari-style) from the page's theme-color
  const rgb = web && t.themeColor ? toRGB(t.themeColor) : null;
  const tb = $('#topbar');
  if (rgb) { tb.style.setProperty('--tint-rgb', rgb.join(',')); tb.style.setProperty('--tint-a', root.dataset.theme === 'dark' ? '.2' : '.16'); }
  else tb.style.setProperty('--tint-a', '0');
  // actions
  const shield = $('#btn-shield');
  const blocking = !S.settings || S.settings.trackerBlocking !== false;
  shield.classList.toggle('on', blocking && !!web);
  shield.classList.toggle('off', !blocking);
  shield.classList.toggle('disabled', !web);
  const count = web ? t.blocked || 0 : 0;
  const badge = $('#shield-count');
  badge.textContent = count > 99 ? '99+' : String(count);
  badge.classList.toggle('show', count > 0);
  $('#btn-reader').classList.toggle('disabled', !web);
  const star = $('#btn-star');
  const marked = !!(t && S.bookmarked.get(t.url));
  star.classList.toggle('on', marked);
  star.classList.toggle('disabled', !web);
  star.title = marked ? 'Remove bookmark (Ctrl+D)' : 'Bookmark (Ctrl+D)';
  const z = $('#btn-zoom');
  const zoom = t && web ? t.zoom || 1 : 1;
  z.hidden = Math.abs(zoom - 1) < 0.001;
  z.textContent = Math.round(zoom * 100) + '%';
  // footer
  const mem = st.memory || {};
  $('#st-awake').textContent = mem.awakeTabs != null ? mem.awakeTabs : st.tabs.filter((x) => !x.sleeping).length;
  $('#st-sleep').textContent = mem.sleepingTabs != null ? mem.sleepingTabs : st.tabs.filter((x) => x.sleeping).length;
  const blocked = S.stats ? S.stats.blockedTotal : st.tabs.reduce((n, x) => n + (x.blocked || 0), 0);
  $('#st-blocked').textContent = fmtCompact(blocked);
  const dlBusy = Array.from(S.downloads.values()).some((d) => d.state === 'in_progress');
  $('#btn-downloads').classList.toggle('active', dlBusy);
  // workspace switcher label
  const wsBtn = $('#btn-workspace');
  if (wsBtn) {
    const ws = S.workspaces.find((w) => w.id === S.activeWorkspaceId);
    const name = (ws && ws.name) || (S.activeWorkspaceId ? String(S.activeWorkspaceId) : 'Default');
    $('.ws-name', wsBtn).textContent = name;
    wsBtn.title = name ? 'Workspaces — ' + name : 'Workspaces';
  }
  renderCover();
}

/* ================================================== state application */
let lastActiveKey = '';
function applyState(st) {
  const prevFocus = S.state.focusMode;
  S.state = Object.assign(S.state, st);
  S.tabsById = new Map(S.state.tabs.map((t) => [t.id, t]));
  S.groupsById = new Map((S.state.groups || []).map((g) => [g.id, g]));
  if (st.workspaces) S.workspaces = st.workspaces.slice();
  if (st.activeWorkspaceId != null) S.activeWorkspaceId = st.activeWorkspaceId;
  if (!!st.focusMode !== !!prevFocus || app.classList.contains('focus') !== !!st.focusMode) applyFocusMode(!!st.focusMode);
  renderTabs();
  renderChrome();
  syncPage();
  const t = active();
  const k = t ? t.id + '|' + t.url : '';
  if (k !== lastActiveKey) {
    lastActiveKey = k;
    const row = t && (rowEls.get(t.id) || tileEls.get(t.id));
    if (row && row.scrollIntoView) row.scrollIntoView({ block: 'nearest', behavior: prefersReducedMotion() ? 'auto' : 'smooth' });
    if (Find.open && t) Find.close();
  }
  // after createGroup from the UI, start renaming the new group as soon as it appears
  if (S.pendingRename != null) {
    const pt = S.tabsById.get(S.pendingRename);
    if (pt && pt.group != null) { S.pendingRename = null; setTimeout(() => renameGroup(pt.group), 60); }
  }
}
function applyTab(t) {
  const prev = S.tabsById.get(t.id);
  if (!prev) return; // unknown tab: wait for the next full state
  const merged = Object.assign(prev, t);
  const structural = prev.pinned !== merged.pinned || prev.group !== merged.group;
  if (structural) renderTabs(); else patchTab(merged);
  if (t.id === S.state.activeId) { renderChrome(); syncPage(); }
}

/* ======================================================= drag & drop */
const DnD = { active: false };
function initDnD() {
  const scroll = $('#tabs-scroll');
  scroll.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    const el = e.target.closest('.tab, .tile');
    if (!el || e.target.closest('button')) return;
    const startX = e.clientX, startY = e.clientY;
    const id = +el.dataset.tab;
    const move = (ev) => {
      if (!DnD.active) {
        if (Math.hypot(ev.clientX - startX, ev.clientY - startY) < 5) return;
        startDrag(el, id, ev);
      }
      dragMove(ev);
    };
    const up = (ev) => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', up);
      if (DnD.active) { ev.preventDefault(); endDrag(ev.type === 'pointercancel'); }
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', up);
  });
}
function startDrag(el, id, ev) {
  const r = el.getBoundingClientRect();
  const ghost = $('#drag-ghost');
  ghost.innerHTML = '';
  const clone = el.cloneNode(true); clone.classList.remove('enter', 'drag-src'); clone.style.transform = '';
  ghost.appendChild(clone);
  ghost.style.width = r.width + 'px'; ghost.style.height = r.height + 'px';
  ghost.style.borderRadius = el.classList.contains('tile') ? '11px' : '9px';
  ghost.hidden = false;
  Object.assign(DnD, {
    active: true, el, id, offX: ev.clientX - r.left, offY: ev.clientY - r.top, tile: el.classList.contains('tile'),
    target: null, ghost, lastX: ev.clientX,
  });
  el.classList.add('drag-src');
  $('#tabs-scroll').classList.add('dnd');
  document.body.style.cursor = 'grabbing';
}
function dragMove(ev) {
  const g = DnD.ghost;
  const tilt = clamp((ev.clientX - DnD.lastX) * 0.4, -3, 3); DnD.lastX = ev.clientX;
  g.style.transform = `translate(${ev.clientX - DnD.offX}px, ${ev.clientY - DnD.offY}px) scale(1.04) rotate(${tilt}deg)`;
  autoScroll(ev.clientY);
  const tgt = hitTest(ev.clientX, ev.clientY);
  if (!tgt) return;
  const key = `${tgt.kind}|${tgt.groupId}|${tgt.beforeId}`;
  if (key === DnD.key) return;
  DnD.key = key; DnD.target = tgt;
  placeDragged(tgt);
}
function autoScroll(y) {
  const sc = $('#tabs-scroll'); const r = sc.getBoundingClientRect();
  if (y < r.top + 30) sc.scrollTop -= 8; else if (y > r.bottom - 30) sc.scrollTop += 8;
}
/** Figures out where the pointer would drop the dragged tab. */
function hitTest(x, y) {
  const sc = $('#tabs-scroll').getBoundingClientRect();
  if (x < sc.left - 40 || x > sc.right + 60) return DnD.target;
  const pin = $('#pinned');
  const pr = pin.getBoundingClientRect();
  pin.classList.remove('drop-over');
  $$('.group.drop-into').forEach((g) => g.classList.remove('drop-into'));
  if (y >= pr.top - 4 && y <= pr.bottom + 4 && pr.height > 0) {
    pin.classList.add('drop-over');
    const tiles = $$('.tile', pin).filter((t) => t !== DnD.el);
    let beforeId = null;
    for (const t of tiles) {
      const r = t.getBoundingClientRect();
      if (y < r.bottom && (y < r.top || x < r.left + r.width / 2)) { beforeId = +t.dataset.tab; break; }
    }
    return { kind: 'pin', groupId: null, beforeId };
  }
  // list rows + group headers, in visual order
  const nodes = [];
  for (const child of $('#tablist').children) {
    if (child.classList.contains('group')) {
      nodes.push({ el: $('.g-head', child), head: child });
      if (!child.classList.contains('collapsed')) for (const r of $('.g-inner', child).children) if (r !== DnD.el) nodes.push({ el: r, gid: +child.dataset.group });
    } else if (child !== DnD.el) nodes.push({ el: child, gid: null });
  }
  for (const n of nodes) {
    const r = n.el.getBoundingClientRect();
    if (y > r.bottom) continue;
    const upper = y < r.top + r.height / 2;
    if (n.head) {
      const gid = +n.head.dataset.group;
      const collapsed = n.head.classList.contains('collapsed');
      if (collapsed && y >= r.top) { n.head.classList.add('drop-into'); return { kind: 'list', groupId: gid, beforeId: null, intoCollapsed: true }; }
      if (upper) return { kind: 'list', groupId: null, beforeId: firstTabIn(n.head), beforeGroup: gid };
      const first = $('.g-inner', n.head).firstElementChild;
      return { kind: 'list', groupId: gid, beforeId: first && first !== DnD.el ? +first.dataset.tab : nextOf(first) };
    }
    if (upper) return { kind: 'list', groupId: n.gid, beforeId: +n.el.dataset.tab };
    // lower half: after this row, in the same container
    const next = nextSiblingRow(n.el);
    if (n.gid != null && !next) {
      // after the last row of a group: inside the group unless pointer is well below its middle
      return { kind: 'list', groupId: n.gid, beforeId: null };
    }
    return { kind: 'list', groupId: n.gid, beforeId: next ? +next.dataset.tab : null, afterId: +n.el.dataset.tab };
  }
  return { kind: 'list', groupId: null, beforeId: null };
}
function nextSiblingRow(el) {
  let n = el.nextElementSibling;
  while (n && n === DnD.el) n = n.nextElementSibling;
  return n && n.classList.contains('tab') ? n : null;
}
function nextOf(el) { const n = el && nextSiblingRow(el); return n ? +n.dataset.tab : null; }
function firstTabIn(groupEl) { for (const f of $('.g-inner', groupEl).children) if (f !== DnD.el) return +f.dataset.tab; return null; }
/** Moves the (invisible) source element into place so neighbours slide apart (FLIP). */
function placeDragged(tgt) {
  const before = new Map();
  const els = [...$$('#tablist .tab, #tablist .group, #pinned .tile')];
  for (const el of els) before.set(el, el.getBoundingClientRect());
  let el = DnD.el;
  const wantTile = tgt.kind === 'pin';
  if (wantTile !== DnD.tile) {
    // swap representation (row <-> tile) so the placeholder has the right shape
    const t = S.tabsById.get(DnD.id);
    const repl = wantTile ? makeTile(t) : makeRow(t);
    if (wantTile) updateTile(repl, t, false); else updateRow(repl, t, false);
    repl.classList.add('drag-src');
    el.remove(); el = repl; DnD.el = repl; DnD.tile = wantTile;
  }
  if (tgt.kind === 'pin') {
    const ref = tgt.beforeId != null ? tileEls.get(tgt.beforeId) : null;
    $('#pinned').insertBefore(el, ref || null);
  } else if (tgt.intoCollapsed) {
    el.remove(); // will land at the end of the collapsed group; no visual slot
  } else {
    const ref = tgt.beforeId != null ? rowEls.get(tgt.beforeId) : null;
    if (tgt.groupId != null) {
      const inner = $('.g-inner', groupEls.get(tgt.groupId));
      inner.insertBefore(el, ref && ref.parentElement === inner ? ref : null);
    } else if (tgt.beforeGroup != null) {
      $('#tablist').insertBefore(el, groupEls.get(tgt.beforeGroup));
    } else if (ref && ref.parentElement === $('#tablist')) {
      $('#tablist').insertBefore(el, ref);
    } else if (tgt.afterId != null && rowEls.get(tgt.afterId) && rowEls.get(tgt.afterId).parentElement === $('#tablist')) {
      $('#tablist').insertBefore(el, rowEls.get(tgt.afterId).nextSibling);
    } else {
      $('#tablist').appendChild(el);
    }
  }
  flip(els.filter((x) => x !== el), before);
}
function endDrag(cancelled) {
  const { id, el, ghost, target } = DnD;
  DnD.active = false; DnD.key = null;
  document.body.style.cursor = '';
  $('#tabs-scroll').classList.remove('dnd');
  $('#pinned').classList.remove('drop-over');
  $$('.group.drop-into').forEach((g) => g.classList.remove('drop-into'));
  const finish = () => { ghost.hidden = true; ghost.style.transform = ''; el.classList.remove('drag-src'); };
  if (cancelled || !target) { finish(); lastOrderKey = ''; renderTabs(); return; }
  // animate the ghost into its slot
  if (el.isConnected && !prefersReducedMotion()) {
    const r = el.getBoundingClientRect();
    ghost.style.transition = 'transform .28s var(--spring)';
    ghost.style.transform = `translate(${r.left}px, ${r.top}px) scale(1)`;
    setTimeout(() => { ghost.style.transition = ''; finish(); }, 280);
  } else finish();
  commitDrop(id, target);
}
/** Turns the drop target into protocol commands and applies them optimistically. */
function commitDrop(id, tgt) {
  const t = S.tabsById.get(id); if (!t) return;
  const wantPinned = tgt.kind === 'pin';
  const wantGroup = wantPinned ? null : tgt.groupId;
  // where does it go in the *full* tabs array? -> before tab `beforeId` (or end of its container)
  const order = S.state.tabs.filter((x) => x.id !== id);
  let index;
  if (tgt.beforeId != null && S.tabsById.has(tgt.beforeId)) {
    index = order.findIndex((x) => x.id === tgt.beforeId);
  } else if (wantPinned) {
    const lastPinned = order.map((x) => x.pinned).lastIndexOf(true);
    index = lastPinned + 1;
  } else if (wantGroup != null) {
    let last = -1; order.forEach((x, i) => { if (x.group === wantGroup && !x.pinned) last = i; });
    index = last >= 0 ? last + 1 : order.length;
  } else index = order.length;
  if (index < 0) index = order.length;
  const curIndex = S.state.tabs.findIndex((x) => x.id === id);
  if (!!t.pinned !== wantPinned) send('pinTab', { id, pinned: wantPinned });
  if (!wantPinned && (t.group == null ? null : t.group) !== wantGroup) send('setTabGroup', { id, group: wantGroup });
  if (index !== curIndex) send('moveTab', { id, index });
  // optimistic local update so nothing snaps back while Rust answers
  t.pinned = wantPinned; t.group = wantGroup;
  order.splice(index, 0, t);
  S.state.tabs = order;
  lastOrderKey = '';
  renderTabs();
}

/* ============================================================= actions */
const isMac = () => S.state.platform === 'macos';
const MOD = () => (isMac() ? '⌘' : 'Ctrl');

/* ---- browsing modes ---------------------------------------------------- */
const MODES = [
  ['lite', 'Lite', 'The v1 essentials. No extensions, dev tools, proxy or agent bridge.'],
  ['standard', 'Standard', 'Extensions and the agent bridge available. Developer tools off.'],
  ['stealth', 'Stealth', 'Standard plus developer and security tools, on.'],
  ['custom', 'Custom', 'Your own mix — set whenever you flip an individual feature.'],
];
const mode = () => (S.settings && S.settings.mode) || 'standard';
/** A feature is "available" when the mode (or an explicit per-feature flag) allows it. */
function modeAllows(feature) {
  const s = S.settings || {};
  const m = mode();
  switch (feature) {
    case 'extensions': return m !== 'lite' && s.extensionsEnabled !== false;
    case 'devtools': return !!s.devToolsEnabled || m === 'stealth';
    case 'agent': return m !== 'lite';
    default: return true;
  }
}
function openInternal(name, section) {
  const url = 'aster://' + name + (section ? '#' + section : '');
  const existing = S.state.tabs.find((t) => isInternal(t.url) && internalKey(t.url) === name);
  const t = active();
  if (existing) {
    if (existing.id !== S.state.activeId) send('activateTab', { id: existing.id });
    if (section) {
      if (existing.id === S.state.activeId && Page.current && Page.current.goto) Page.current.goto(section);
      else S.pendingSection = section;
    }
  } else if (t && isInternal(t.url) && internalKey(t.url) === 'newtab') {
    send('navigate', { input: url, id: t.id });
  } else send('newTab', { url });
}
function closeTabAnimated(id) {
  const t = S.tabsById.get(id);
  const el = rowEls.get(id) || tileEls.get(id);
  if (!el || prefersReducedMotion()) { send('closeTab', { id }); showUndoToast(t); return; }
  el.classList.add('closing');
  setTimeout(() => { send('closeTab', { id }); showUndoToast(t); }, 130);
}
function cycleTab(delta) {
  const order = visualTabOrder(); if (!order.length) return;
  const i = order.findIndex((t) => t.id === S.state.activeId);
  const next = order[(i + delta + order.length) % order.length];
  if (next) send('activateTab', { id: next.id });
}
function gotoTab(n) {
  const order = visualTabOrder(); const t = n < 0 ? order[order.length - 1] : order[n];
  if (t) send('activateTab', { id: t.id });
}
function focusAddress() {
  if (S.sidebarShown && !app.classList.contains('focus')) {
    const inp = $('#omni-input'); inp.focus(); inp.select();
  } else {
    const t = active();
    Palette.show('address', t && !isInternal(t.url) ? t.url : '');
  }
}
function sleepBackgroundTabs() {
  let n = 0;
  for (const t of S.state.tabs) if (t.id !== S.state.activeId && !t.sleeping && !isInternal(t.url)) { send('sleepTab', { id: t.id }); n++; }
  toast(n ? `Put ${n} tab${n === 1 ? '' : 's'} to sleep` : 'No background tabs to put to sleep', n ? 'success' : 'info');
}
function toggleTheme() {
  const cur = root.dataset.theme;
  setSetting('theme', cur === 'dark' ? 'light' : 'dark');
}
function setSetting(key, value) {
  if (S.settings) { const next = Object.assign({}, S.settings, { [key]: value }); applySettings(next); }
  send('setSetting', { key, value });
}
async function clearHistoryFlow() {
  if (await confirmDialog({ title: 'Clear all history?', text: 'This removes every page from your browsing history. This can’t be undone.', ok: 'Clear History', danger: true, icon: 'clock' })) {
    send('clearHistory'); toast('History cleared', 'success'); if (Page.current && Page.current.refresh) Page.current.refresh();
  }
}
async function clearDataFlow() {
  if (await confirmDialog({ title: 'Clear browsing data?', text: 'Cookies, cache and history will be removed. You’ll be signed out of most websites.', ok: 'Clear Data', danger: true, icon: 'trash' })) {
    send('clearBrowsingData'); toast('Browsing data cleared', 'success');
  }
}
function toggleFocus() {
  const on = !app.classList.contains('focus');
  applyFocusMode(on);
  send('toggleFocusMode');
  if (on) setTimeout(() => toast(`Focus mode — ${MOD()} Shift F to exit`), 80);
}

const ACTIONS = {
  newTab: () => send('newTab', {}),
  closeTab: () => { const t = active(); if (t) closeTabAnimated(t.id); },
  reopenClosedTab: () => send('reopenClosedTab'),
  undoCloseTab: () => { send('UndoCloseTab'); dismissUndoToast(); },
  focusAddressBar: focusAddress,
  commandPalette: () => Palette.toggle(),
  reload: () => {
    const t = active(); if (!t) return;
    if (isInternal(t.url)) Page.reload();
    else if (t.loading) send('stop'); else send('reload');
  },
  back: () => send('back'),
  forward: () => send('forward'),
  home: () => send('home'),
  nextTab: () => cycleTab(1),
  prevTab: () => cycleTab(-1),
  lastTab: () => gotoTab(-1),
  toggleBookmark: () => { if (activeIsWeb()) { send('toggleBookmark', {}); const s = $('#btn-star'); s.classList.remove('pop'); void s.offsetWidth; s.classList.add('pop'); } },
  history: () => openInternal('history'),
  downloads: () => openInternal('downloads'),
  bookmarks: () => openInternal('bookmarks'),
  settings: () => openInternal('settings'),
  extensions: () => openInternal('extensions'),
  insights: () => openInternal('insights'),
  weeklySaved: () => openInternal('weekly-saved'),
  rewind: () => openInternal('rewind'),
  about: () => openInternal('about'),
  find: () => Find.show(),
  toggleSidebar: () => { if (app.classList.contains('focus')) toggleFocus(); else setSidebar(!S.sidebarShown); },
  toggleFocusMode: toggleFocus,
  zoomIn: () => { if (activeIsWeb()) send('zoom', { delta: 0.1 }); },
  zoomOut: () => { if (activeIsWeb()) send('zoom', { delta: -0.1 }); },
  zoomReset: () => { if (activeIsWeb()) send('zoomReset'); },
  readerMode: () => { if (activeIsWeb()) send('readerMode'); },
  exportTables: () => { if (activeIsWeb()) send('exportTables'); },
  readAloud: () => { if (activeIsWeb()) send('readAloud'); },
  privacyAudit: () => openInternal('privacy'),
  devtools: () => send('devtools'),
  openDevtools: () => { if (modeAllows('devtools')) openInternal('devtools'); else toast('Turn on Developer Tools in Settings first', 'info'); },
  print: () => send('print'),
  voice: () => Voice.toggle(),
  agent: () => Agent.toggle(),
  escape: () => closeTopOverlay(),
};
for (let i = 1; i <= 8; i++) ACTIONS['tab' + i] = () => gotoTab(i - 1);

function runAction(action) {
  const fn = ACTIONS[action];
  if (fn) fn(); else console.warn('[aster] unknown action', action);
}
function closeTopOverlay() {
  if (Voice.open) return Voice.cancel();
  if (Menu.open) return Menu.close();
  if (Dialog.open) return Dialog.close(false);
  if (Palette.open) return Palette.hide();
  if (Suggest.open) return Suggest.close();
  if (Find.open) return Find.close();
  if (document.activeElement === $('#omni-input')) return $('#omni-input').blur();
  return false;
}

/* =========================================================== keyboard */
function keyToAction(e) {
  const k = e.key && e.key.length === 1 ? e.key.toLowerCase() : e.key;
  if (k === 'Escape') return 'escape';
  if (k === 'F5') return 'reload';
  if (k === 'F6') return 'focusAddressBar';
  if (k === 'F12') return 'devtools';
  if (e.ctrlKey && k === 'Tab') return e.shiftKey ? 'prevTab' : 'nextTab';
  const mod = isMac() ? e.metaKey : e.ctrlKey;
  if (e.altKey && !mod && !e.shiftKey) {
    if (k === 'ArrowLeft') return 'back';
    if (k === 'ArrowRight') return 'forward';
    if (k === 'd' || e.code === 'KeyD') return 'focusAddressBar';
    return null;
  }
  if (!mod || e.altKey) return null;
  if (/^Digit[1-9]$/.test(e.code || '')) { const n = +e.code.slice(5); return n === 9 ? 'lastTab' : 'tab' + n; }
  if (e.shiftKey) {
    switch (e.code) {
      case 'KeyT': return 'reopenClosedTab';
      case 'KeyZ': return 'undoCloseTab';
      case 'KeyB': return 'bookmarks';
      case 'KeyS': return 'toggleSidebar';
      case 'KeyF': return 'toggleFocusMode';
      case 'KeyR': return 'readerMode';
      case 'KeyI': return 'devtools';
      case 'Equal': return 'zoomIn';
    }
    return k === '+' ? 'zoomIn' : null;
  }
  switch (k) {
    case 't': return 'newTab';
    case 'w': return 'closeTab';
    case 'l': return 'focusAddressBar';
    case 'k': return 'commandPalette';
    case 'r': return 'reload';
    case 'd': return 'toggleBookmark';
    case 'h': return 'history';
    case 'j': return 'downloads';
    case ',': return 'settings';
    case 'f': return 'find';
    case 'p': return 'print';
    case '=': case '+': return 'zoomIn';
    case '-': return 'zoomOut';
    case '0': return 'zoomReset';
  }
  return null;
}
document.addEventListener('keydown', (e) => {
  if (e.defaultPrevented) return;
  const action = keyToAction(e);
  if (!action) return;
  const inField = /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName);
  if (inField && (action === 'back' || action === 'forward')) return; // word navigation in fields
  if (action === 'escape') { if (closeTopOverlay() === false) return; }
  else runAction(action);
  e.preventDefault();
});

/* ========================================================= delegation */
const ACT_HANDLERS = {
  winClose: () => send('windowClose'),
  winMin: () => send('windowMinimize'),
  winMax: () => send('windowToggleMaximize'),
  closeTabBtn: (el) => { const row = el.closest('[data-tab]'); if (row) closeTabAnimated(+row.dataset.tab); },
  muteTabBtn: (el) => { const t = S.tabsById.get(+el.closest('[data-tab]').dataset.tab); if (t) { t.muted = !t.muted; patchTab(t); send('muteTab', { id: t.id, muted: t.muted }); } },
  toggleGroup: (el, e) => {
    if (e.target.closest('.g-name-input')) return;
    const g = S.groupsById.get(+el.closest('[data-group]').dataset.group); if (!g) return;
    g.collapsed = !g.collapsed; renderTabs(); send('updateGroup', { id: g.id, collapsed: g.collapsed });
  },
  addressPalette: () => focusAddress(),
  shieldMenu: (el) => shieldMenu(el),
  moreMenu: (el) => moreMenu(el),
  workspaceMenu: (el) => workspaceMenu(el),
  findNext: () => Find.run(true),
  findPrev: () => Find.run(false),
  findClose: () => Find.close(),
  closePalette: () => Palette.hide(),
  openSettingsTabs: () => openInternal('settings', 'tabs'),
  openSettingsPrivacy: () => openInternal('settings', 'privacy'),
  voiceClose: () => Voice.cancel(),
  voiceSubmit: () => Voice.submitTyped(),
  agentCancel: () => Agent.cancel(),
  agentClose: () => Agent.hide(),
  agentSubmit: () => Agent.submitInput(),
};
document.addEventListener('click', (e) => {
  const el = e.target.closest('[data-act]');
  if (!el || el.closest('.menu')) return;
  const act = el.dataset.act;
  if (ACT_HANDLERS[act]) ACT_HANDLERS[act](el, e);
  else if (ACTIONS[act]) runAction(act);
});
// tabs: activate on press (snappy), close on middle click
$('#sidebar').addEventListener('pointerdown', (e) => {
  const row = e.target.closest('.tab, .tile');
  if (!row || e.target.closest('button') || e.button !== 0) return;
  const id = +row.dataset.tab;
  if (id !== S.state.activeId) {
    S.state.activeId = id; renderTabs(); renderChrome(); syncPage();
    send('activateTab', { id });
  }
});
$('#sidebar').addEventListener('auxclick', (e) => {
  const row = e.target.closest('.tab, .tile');
  if (row && e.button === 1) { e.preventDefault(); closeTabAnimated(+row.dataset.tab); }
});
$('#sidebar').addEventListener('dblclick', (e) => {
  const name = e.target.closest('.g-name');
  if (name) { e.preventDefault(); renameGroup(+name.closest('[data-group]').dataset.group); }
});
document.addEventListener('contextmenu', (e) => {
  if (/^(INPUT|TEXTAREA)$/.test(e.target.tagName)) return;
  e.preventDefault();
  const row = e.target.closest('.tab, .tile');
  if (row) return tabMenu(+row.dataset.tab, e.clientX, e.clientY);
  const g = e.target.closest('.g-head');
  if (g) return groupMenu(+g.closest('[data-group]').dataset.group, e.clientX, e.clientY);
});
// window drag + double-click maximize on empty title-bar areas
const NO_DRAG = 'button, input, select, textarea, a, .omni, .tab, .tile, .findbar, .g-head, .frame, [data-nodrag]';
document.addEventListener('mousedown', (e) => {
  if (e.button !== 0) return;
  const edge = e.target.closest('[data-edge]');
  if (edge) { e.preventDefault(); send('windowResize', { edge: edge.dataset.edge }); return; }
  if (!e.target.closest('[data-drag]') || e.target.closest(NO_DRAG)) return;
  e.preventDefault();
  if (e.detail >= 2) send('windowToggleMaximize'); else send('windowDrag');
});

/* ======================================================= group rename */
function renameGroup(gid) {
  const gel = groupEls.get(gid); const g = S.groupsById.get(gid);
  if (!gel || !g) return;
  const nameEl = $('.g-name', gel);
  const input = h('input', { class: 'g-name-input', value: g.name || '', spellcheck: 'false', placeholder: 'Name this group' });
  nameEl.replaceWith(input);
  input.focus(); input.select();
  let done = false;
  const finish = (commit) => {
    if (done) return; done = true;
    const name = input.value.trim();
    input.replaceWith(nameEl);
    if (commit && name !== g.name) { g.name = name; send('updateGroup', { id: gid, name }); }
    gel._p.name = null; updateGroup(gel, g, gel._p.count);
  };
  input.addEventListener('keydown', (e) => {
    e.stopPropagation();
    if (e.key === 'Enter') finish(true);
    if (e.key === 'Escape') finish(false);
  });
  input.addEventListener('blur', () => finish(true));
  input.addEventListener('pointerdown', (e) => e.stopPropagation());
}
const COLOR_CYCLE = ['blue', 'purple', 'pink', 'orange', 'green', 'cyan', 'red', 'yellow', 'grey'];
function nextGroupColor() {
  const used = new Set((S.state.groups || []).map((g) => g.color));
  return COLOR_CYCLE.find((c) => !used.has(c)) || COLOR_CYCLE[(S.state.groups || []).length % COLOR_CYCLE.length];
}
function newGroupWith(tabIds) {
  S.pendingRename = tabIds[0];
  send('createGroup', { name: '', color: nextGroupColor(), tabIds });
}

/* ============================================================== menus */
const Menu = {
  open: false, el: $('#menu'), items: [], sel: -1,
  show(items, x, y, opts = {}) {
    this.close(true);
    const el = this.el;
    el.innerHTML = ''; el.classList.remove('closing');
    this.items = [];
    for (const it of items) {
      if (!it) continue;
      if (it.sep) { el.appendChild(h('div', { class: 'm-sep' })); continue; }
      if (it.head) { el.appendChild(h('div', { class: 'm-head' }, esc(it.head))); continue; }
      if (it.info) { el.appendChild(h('div', { class: 'm-info' }, `<div class="big">${esc(it.info.big)}</div><div class="sub">${esc(it.info.sub || '')}</div>`)); continue; }
      if (it.zoom) {
        const t = active(); const z = Math.round(((t && t.zoom) || 1) * 100);
        const row = h('div', { class: 'm-zoom' }, `<span class="lbl">Zoom</span><button data-z="-1" title="Zoom out">${icon('minus')}</button><span class="zv">${z}%</span><button data-z="1" title="Zoom in">${icon('plus')}</button>`);
        row.addEventListener('click', (e) => {
          const b = e.target.closest('[data-z]'); if (!b) return;
          runAction(b.dataset.z === '1' ? 'zoomIn' : 'zoomOut');
          const tt = active(); const cur = ((tt && tt.zoom) || 1) + (b.dataset.z === '1' ? 0.1 : -0.1);
          $('.zv', row).textContent = Math.round(clamp(cur, 0.25, 5) * 100) + '%';
        });
        el.appendChild(row); continue;
      }
      if (it.colors) {
        const row = h('div', { class: 'm-colors' });
        for (const c of COLOR_CYCLE) {
          const b = h('button', { title: c, class: c === it.colors.value ? 'on' : '', style: `--sw:${groupColor(c)}` });
          b.addEventListener('click', () => { it.colors.onPick(c); this.close(); });
          row.appendChild(b);
        }
        el.appendChild(row); continue;
      }
      const b = h('button', { class: 'm-item' + (it.danger ? ' danger' : ''), role: 'menuitem', disabled: it.disabled || null, tabindex: '-1' },
        (it.swatch ? `<span class="m-swatch" style="--sw:${esc(it.swatch)}"></span>` : it.icon ? icon(it.icon) : '<svg class="ic"></svg>') +
        `<span>${esc(it.label)}</span>` + (it.check ? `<span class="m-check">${icon('check', 'sm')}</span>` : it.kbd ? `<span class="m-kbd">${esc(it.kbd)}</span>` : ''));
      b.addEventListener('click', () => { this.close(); it.run && it.run(); });
      b.addEventListener('mousemove', () => this.select(this.items.indexOf(b)));
      el.appendChild(b); this.items.push(b);
    }
    el.hidden = false; this.open = true; this.sel = -1;
    // position: prefer staying inside the sidebar so the web view doesn't need hiding
    const W = window.innerWidth, H = window.innerHeight;
    const mw = el.offsetWidth, mh = el.offsetHeight;
    let left = x, top = y;
    if (opts.anchor) {
      const r = opts.anchor.getBoundingClientRect();
      left = opts.alignRight ? r.right - mw : r.left; top = r.bottom + 6;
      el.style.transformOrigin = opts.alignRight ? 'top right' : 'top left';
    } else el.style.transformOrigin = 'top left';
    if (opts.inSidebar && S.sidebarShown) {
      const sr = $('#sidebar').getBoundingClientRect();
      if (mw <= sr.width - 8) left = clamp(left, sr.left + 4, sr.right - mw - 4);
    }
    if (left + mw > W - 6) left = W - mw - 6;
    if (top + mh > H - 6) top = Math.max(6, y - mh);
    left = Math.max(6, left);
    el.style.left = left + 'px'; el.style.top = top + 'px';
    const mr = { left, top, right: left + mw, bottom: top + mh };
    if (activeIsWeb() && rectsOverlap(mr, S.contentRect)) hideContent('menu', true);
    el.focus({ preventScroll: true });
  },
  select(i) {
    this.items.forEach((b, j) => b.classList.toggle('sel', j === i));
    this.sel = i;
  },
  move(d) {
    const n = this.items.length; if (!n) return;
    let i = this.sel;
    for (let k = 0; k < n; k++) { i = (i + d + n) % n; if (!this.items[i].disabled) break; }
    this.select(i);
  },
  close(immediate) {
    if (!this.open) return;
    this.open = false;
    const el = this.el;
    hideContent('menu', false);
    if (immediate || prefersReducedMotion()) { el.hidden = true; return; }
    el.classList.add('closing');
    setTimeout(() => { if (!this.open) el.hidden = true; }, 120);
  },
};
Menu.el.tabIndex = -1;
Menu.el.addEventListener('keydown', (e) => {
  if (e.key === 'ArrowDown') { Menu.move(1); e.preventDefault(); }
  else if (e.key === 'ArrowUp') { Menu.move(-1); e.preventDefault(); }
  else if (e.key === 'Enter' && Menu.sel >= 0) { Menu.items[Menu.sel].click(); e.preventDefault(); }
  else if (e.key === 'Escape') { Menu.close(); e.preventDefault(); e.stopPropagation(); }
});
document.addEventListener('pointerdown', (e) => { if (Menu.open && !e.target.closest('#menu')) Menu.close(); }, true);
window.addEventListener('blur', () => Menu.close());
window.addEventListener('resize', () => Menu.close(true));

function tabMenu(id, x, y) {
  const t = S.tabsById.get(id); if (!t) return;
  const groups = (S.state.groups || []).filter((g) => g.id !== t.group);
  const items = [
    { label: 'New Tab', icon: 'plus', kbd: `${MOD()} T`, run: () => send('newTab', {}) },
    { label: 'Duplicate Tab', icon: 'copy', run: () => send('duplicateTab', { id }) },
    { label: t.pinned ? 'Unpin Tab' : 'Pin Tab', icon: 'pin', run: () => send('pinTab', { id, pinned: !t.pinned }) },
    { label: t.muted ? 'Unmute Tab' : 'Mute Tab', icon: t.muted ? 'sound' : 'muted', run: () => send('muteTab', { id, muted: !t.muted }) },
    { label: 'Sleep Now', icon: 'moon', disabled: t.sleeping || id === S.state.activeId || isInternal(t.url), run: () => send('sleepTab', { id }) },
    { sep: true },
    !t.pinned && { label: 'Add to New Group', icon: 'layers', run: () => newGroupWith([id]) },
    ...(!t.pinned ? groups.map((g) => ({ label: `Move to ${g.name || 'Untitled group'}`, swatch: groupColor(g.color), run: () => send('setTabGroup', { id, group: g.id }) })) : []),
    t.group != null && { label: 'Remove from Group', icon: 'x', run: () => send('setTabGroup', { id, group: null }) },
    !t.pinned && { sep: true },
    !isInternal(t.url) && { label: 'Copy Link', icon: 'external', run: () => copyText(t.url) },
    { label: 'Close Other Tabs', icon: 'layers', disabled: S.state.tabs.length < 2, run: () => send('closeOtherTabs', { id }) },
    { label: 'Close Tab', icon: 'x', kbd: `${MOD()} W`, run: () => closeTabAnimated(id) },
  ];
  Menu.show(items, x, y, { inSidebar: true });
}
function groupMenu(gid, x, y) {
  const g = S.groupsById.get(gid); if (!g) return;
  const tabs = S.state.tabs.filter((t) => t.group === gid);
  Menu.show([
    { head: g.name || 'Untitled group' },
    { colors: { value: g.color, onPick: (c) => { g.color = c; renderTabs(); send('updateGroup', { id: gid, color: c }); } } },
    { label: 'Rename Group', icon: 'wand', run: () => renameGroup(gid) },
    { label: g.collapsed ? 'Expand Group' : 'Collapse Group', icon: g.collapsed ? 'chev-down' : 'chev-up', run: () => { g.collapsed = !g.collapsed; renderTabs(); send('updateGroup', { id: gid, collapsed: g.collapsed }); } },
    { sep: true },
    { label: 'Ungroup', icon: 'layers', run: () => send('removeGroup', { id: gid }) },
    { label: `Close ${tabs.length} Tab${tabs.length === 1 ? '' : 's'}`, icon: 'x', danger: true, run: () => tabs.forEach((t) => send('closeTab', { id: t.id })) },
  ], x, y, { inSidebar: true });
}
function moreMenu(anchor) {
  const t = active(); const web = activeIsWeb();
  Menu.show([
    { label: 'New Tab', icon: 'plus', kbd: `${MOD()} T`, run: () => send('newTab', {}) },
    { label: 'Reopen Closed Tab', icon: 'reload', kbd: `${MOD()} ⇧ T`, run: () => send('reopenClosedTab') },
    { sep: true },
    { zoom: true },
    { label: 'Find in Page…', icon: 'search', kbd: `${MOD()} F`, run: () => Find.show() },
    { label: 'Reader', icon: 'reader', kbd: `${MOD()} ⇧ R`, disabled: !web, run: () => send('readerMode') },
    { label: 'Print…', icon: 'print', kbd: `${MOD()} P`, disabled: !web, run: () => send('print') },
    { label: t && S.bookmarked.get(t.url) ? 'Remove Bookmark' : 'Bookmark Page', icon: 'star', kbd: `${MOD()} D`, disabled: !web, run: () => runAction('toggleBookmark') },
    { sep: true },
    { label: 'History', icon: 'clock', kbd: `${MOD()} H`, run: () => openInternal('history') },
    { label: 'Bookmarks', icon: 'bookmark', kbd: `${MOD()} ⇧ B`, run: () => openInternal('bookmarks') },
    { label: 'Downloads', icon: 'download', kbd: `${MOD()} J`, run: () => openInternal('downloads') },
    { label: 'Extensions', icon: 'puzzle', run: () => openInternal('extensions') },
    { sep: true },
    modeAllows('agent') && { label: 'Assistant', icon: 'bolt', run: () => Agent.toggle() },
    { label: 'Focus Mode', icon: 'focus', kbd: `${MOD()} ⇧ F`, run: toggleFocus },
    { label: 'Developer Tools', icon: 'code', kbd: 'F12', run: () => send('devtools') },
    modeAllows('devtools') && { label: 'Developer & Security Tools', icon: 'bug', run: () => runAction('openDevtools') },
    { label: 'Settings', icon: 'gear', kbd: `${MOD()} ,`, run: () => openInternal('settings') },
  ], 0, 0, { anchor, alignRight: true });
}
function shieldMenu(anchor) {
  const t = active();
  const on = !S.settings || S.settings.trackerBlocking !== false;
  Menu.show([
    { info: { big: on ? `${fmtNum(t ? t.blocked : 0)} tracker${t && t.blocked === 1 ? '' : 's'} blocked` : 'Protection is off', sub: on ? `on ${hostOf(t && t.url)} · ${fmtNum(S.stats ? S.stats.blockedTotal : 0)} in total` : 'Trackers can follow you across websites' } },
    { sep: true },
    { label: 'Block Trackers', icon: 'shield', check: on, run: () => { setSetting('trackerBlocking', !on); toast(on ? 'Tracker blocking turned off' : 'Tracker blocking turned on', on ? 'info' : 'success'); } },
    { label: 'Privacy Settings…', icon: 'gear', run: () => openInternal('settings', 'privacy') },
  ], 0, 0, { anchor, alignRight: true });
}
function workspaceMenu(anchor) {
  const activeId = S.activeWorkspaceId;
  Menu.show([
    { head: 'Workspaces' },
    ...(S.workspaces || []).map((w) => ({
      label: w.name,
      check: w.id === activeId,
      run: () => { Menu.close(); send('WorkspaceSwitch', { id: w.id }); },
    })),
    { sep: true },
    { label: 'New Workspace…', icon: 'plus', run: () => { Menu.close(); createWorkspaceDialog(); } },
  ], 0, 0, { anchor, alignRight: true });
}
function copyText(text) {
  const ok = () => toast('Link copied', 'success');
  if (navigator.clipboard && navigator.clipboard.writeText) navigator.clipboard.writeText(text).then(ok, () => fallbackCopy(text, ok));
  else fallbackCopy(text, ok);
}
function fallbackCopy(text, ok) {
  const ta = h('textarea', { style: 'position:fixed;opacity:0' }); ta.value = text; document.body.appendChild(ta); ta.select();
  try { document.execCommand('copy'); ok(); } catch { /* ignore */ } ta.remove();
}

/* ============================================================ dialogs */
const Dialog = {
  open: false, resolve: null,
  close(v) {
    if (!this.open) return;
    this.open = false;
    const wrap = $('#dialog-wrap');
    wrap.classList.add('closing');
    setTimeout(() => { wrap.hidden = true; wrap.classList.remove('closing'); }, 160);
    hideContent('dialog', false);
    const r = this.resolve; this.resolve = null; r && r(v);
  },
};
function confirmDialog({ title, text, ok = 'OK', cancel = 'Cancel', danger, icon: ic = 'info' }) {
  Dialog.close(false);
  return new Promise((resolve) => {
    const d = $('#dialog');
    d.innerHTML = `<div class="d-icon" style="background:${danger ? 'linear-gradient(160deg,#FF7A70,#F2392D)' : 'linear-gradient(160deg,rgba(var(--accent-rgb),.8),var(--accent))'}">${icon(ic)}</div>` +
      `<h3>${esc(title)}</h3><p>${esc(text)}</p><div class="d-actions"><button class="btn" data-d="0">${esc(cancel)}</button>` +
      `<button class="btn ${danger ? 'danger fill' : 'primary'}" data-d="1">${esc(ok)}</button></div>`;
    const wrap = $('#dialog-wrap'); wrap.hidden = false; wrap.classList.remove('closing');
    Dialog.open = true; Dialog.resolve = resolve;
    hideContent('dialog', true);
    d.onclick = (e) => { const b = e.target.closest('[data-d]'); if (b) Dialog.close(b.dataset.d === '1'); };
    $('.scrim', wrap).onclick = () => Dialog.close(false);
    setTimeout(() => $('[data-d="1"]', d).focus(), 30);
  });
}
function createWorkspaceDialog() {
  const d = $('#dialog');
  const wrap = $('#dialog-wrap');
  d.innerHTML = `<div class="d-icon" style="background:linear-gradient(160deg,rgba(var(--accent-rgb),.8),var(--accent))">${icon('plus')}</div>` +
    `<h3>New Workspace</h3><p>Give your new workspace a name.</p>` +
    `<div class="d-actions"><input id="ws-name" type="text" spellcheck="false" placeholder="e.g. Work, Personal" autofocus>` +
    `<button class="btn" data-d="0">Cancel</button><button class="btn primary" data-d="1">Create</button></div>`;
  wrap.hidden = false; wrap.classList.remove('closing');
  Dialog.open = true;
  hideContent('dialog', true);
  const input = $('#ws-name');
  const done = (commit) => {
    Dialog.close(commit);
    if (!commit) return;
    const name = input.value.trim();
    if (!name) { toast('Workspace name is required', 'error'); return; }
    send('WorkspaceCreate', { name });
  };
  d.onclick = (e) => { const b = e.target.closest('[data-d]'); if (b) done(b.dataset.d === '1'); };
  $('.scrim', wrap).onclick = () => done(false);
  input.onkeydown = (e) => { if (e.key === 'Enter') done(true); else if (e.key === 'Escape') done(false); };
  setTimeout(() => input.focus(), 30);
}

/* ============================================================= toasts */
const TOAST_IC = { info: 'info', success: 'check', error: 'x' };
function toast(text, kind = 'info', action = null, ms = null) {
  const island = activeIsWeb() && S.hidden.size === 0 && !app.classList.contains('focus');
  const el = h('div', { class: 'toast ' + kind, role: 'status' }, `<span class="t-ic">${icon(TOAST_IC[kind] || 'info')}</span><span>${esc(text)}</span>`);
  if (action && action.label && action.cmd) {
    const btn = h('button', { class: 't-act', type: 'button' }, esc(action.label));
    btn.addEventListener('click', () => { send(action.cmd); dismissToast(el, true); });
    el.appendChild(btn);
  }
  let host;
  if (island) {
    host = $('#island');
    for (const old of host.children) dismissToast(old, true);
    $('.tb-center').classList.add('islanding');
  } else {
    host = $('#toasts');
    const fr = $('#frame').getBoundingClientRect();
    host.style.left = fr.left + 'px'; host.style.right = (window.innerWidth - fr.right) + 'px';
    while (host.children.length >= 3) host.firstElementChild.remove();
  }
  host.appendChild(el);
  el._t = setTimeout(() => dismissToast(el), ms != null ? ms : (action ? 8000 : 2800));
}
function dismissToast(el, fast) {
  clearTimeout(el._t);
  if (el.classList.contains('out')) return;
  el.classList.add('out');
  setTimeout(() => {
    el.remove();
    if (!$('#island').children.length) $('.tb-center').classList.remove('islanding');
  }, fast ? 0 : 240);
}

/* ============================================================ undo close toast */
/** Currently-showing undo toast (30s restore window after a tab close). */
let undoToastEl = null;
/** Dismiss the undo toast, e.g. when the user restores the tab. */
function dismissUndoToast() {
  if (undoToastEl) { dismissToast(undoToastEl); undoToastEl = null; }
}
/** Show an undo toast after a tab is closed, auto-dismissing after 30s. */
function showUndoToast(t) {
  if (!t) return;
  dismissUndoToast();
  const el = toast('Closed ' + tabTitle(t), 'info', { label: 'Restore', cmd: 'undoCloseTab' }, 30000);
  undoToastEl = el;
}

/* ================================================ voice + agent assistant */
const isTypingTarget = (el) => !!el && (/^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName) || el.isContentEditable);
const anyModalOpen = () => Menu.open || Dialog.open || Palette.open || Suggest.open;

const Voice = {
  open: false, holdMode: false, rec: null, transcript: '', armed: false, armTimer: 0,
  supported: !!(window.SpeechRecognition || window.webkitSpeechRecognition),
  /** Alt pressed: get ready; open shortly unless a key combo (e.g. Alt+Arrow) cancels it. */
  arm() {
    if (this.open || this.armed) return;
    if (!(S.settings && S.settings.voiceEnabled)) return;
    if (anyModalOpen() || isTypingTarget(document.activeElement)) return;
    this.armed = true;
    this.armTimer = setTimeout(() => { if (this.armed) this.start(true); }, 160);
  },
  disarm() { this.armed = false; clearTimeout(this.armTimer); },
  toggle() { if (this.open) this.cancel(); else this.start(false); },
  start(hold) {
    this.disarm();
    if (this.open) return;
    this.open = true; this.holdMode = !!hold; this.transcript = '';
    const wrap = $('#voice-wrap'); wrap.hidden = false; wrap.classList.remove('closing');
    $('#voice').classList.toggle('held', !!hold);
    $('.voice-status', wrap).textContent = this.supported ? (hold ? 'Listening…' : 'Listening — or type below') : 'Type your task';
    $('.voice-transcript', wrap).textContent = '';
    $('#voice-input').value = '';
    hideContent('voice', true);
    if (!hold) setTimeout(() => $('#voice-input').focus(), 40);
    this.listen();
  },
  listen() {
    const Ctor = window.SpeechRecognition || window.webkitSpeechRecognition;
    if (!Ctor) return;
    try {
      const rec = this.rec = new Ctor();
      rec.lang = LOCALE; rec.interimResults = true; rec.continuous = true;
      rec.onresult = (e) => {
        let txt = '';
        for (let i = 0; i < e.results.length; i++) txt += e.results[i][0].transcript;
        this.transcript = txt.trim();
        const tr = $('.voice-transcript', $('#voice-wrap')); if (tr) tr.textContent = this.transcript;
      };
      rec.onerror = () => {};
      rec.start();
    } catch { this.rec = null; }
  },
  stopRec() { if (this.rec) { try { this.rec.stop(); } catch { /* ignore */ } this.rec = null; } },
  /** Alt released. */
  release() {
    this.disarm();
    if (!this.open || !this.holdMode) return;
    this.finish($('#voice-input').value.trim() || this.transcript);
  },
  submitTyped() { this.finish($('#voice-input').value.trim() || this.transcript); },
  finish(text) {
    this.hide();
    text = (text || '').trim();
    if (text) Agent.run(text);
    else toast(this.supported ? 'Didn’t catch that' : 'Nothing to run', 'info');
  },
  cancel() { this.hide(); },
  hide() {
    this.stopRec(); this.disarm();
    if (!this.open) return;
    this.open = false; this.holdMode = false;
    const wrap = $('#voice-wrap');
    wrap.classList.add('closing');
    setTimeout(() => { if (!this.open) { wrap.hidden = true; wrap.classList.remove('closing'); } }, 160);
    hideContent('voice', false);
  },
};
$('#voice-input').addEventListener('keydown', (e) => {
  if (e.key === 'Enter') { e.preventDefault(); Voice.submitTyped(); }
  else if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); Voice.cancel(); }
});
// hold-to-talk: Alt (capture phase so combos can cancel before the main shortcut handler)
document.addEventListener('keydown', (e) => {
  if (e.key === 'Alt' && !e.repeat) Voice.arm();
  else if (Voice.armed && e.key !== 'Alt') Voice.disarm();
}, true);
document.addEventListener('keyup', (e) => { if (e.key === 'Alt') Voice.release(); }, true);
window.addEventListener('blur', () => Voice.disarm());

const AGENT_PHASES = {
  started: { icon: 'bolt', label: 'Started' },
  thinking: { icon: 'sparkle', label: 'Thinking' },
  action: { icon: 'play', label: 'Action' },
  observation: { icon: 'search', label: 'Observation' },
  result: { icon: 'check', label: 'Result' },
  error: { icon: 'info', label: 'Error' },
};
const Agent = {
  open: false, running: false,
  show() {
    if (!this.open) { this.open = true; const el = $('#agent'); el.hidden = false; el.classList.remove('closing'); hideContent('agent', true); }
  },
  hide() {
    if (!this.open) return;
    this.open = false;
    const el = $('#agent'); el.classList.add('closing');
    setTimeout(() => { if (!this.open) { el.hidden = true; el.classList.remove('closing'); } }, 200);
    hideContent('agent', false);
  },
  toggle() { if (this.open) this.hide(); else { this.show(); setTimeout(() => $('#agent-input').focus(), 80); } },
  clear() { $('#agent-steps').innerHTML = ''; },
  setRunning(on) {
    this.running = on;
    $('#agent').classList.toggle('running', on);
    $('#agent-state').textContent = on ? 'Working…' : '';
  },
  scroll() { const s = $('#agent-steps'); s.scrollTop = s.scrollHeight; },
  echo(text) {
    const row = h('div', { class: 'ag-step ag-you' }, `<span class="ag-ic">${icon('arrow-up', 'sm')}</span><div class="ag-body"><div class="ag-txt"></div></div>`);
    $('.ag-txt', row).textContent = text;
    $('#agent-steps').appendChild(row); this.scroll();
  },
  step(phase, text, n) {
    const meta = AGENT_PHASES[phase] || AGENT_PHASES.action;
    const row = h('div', { class: 'ag-step ag-' + phase }, `<span class="ag-ic">${icon(meta.icon, 'sm')}</span><div class="ag-body"><div class="ag-label">${esc(meta.label)}${n != null ? ' · step ' + esc(n) : ''}</div><div class="ag-txt"></div></div>`);
    if (text) $('.ag-txt', row).textContent = text; else $('.ag-txt', row).remove();
    $('#agent-steps').appendChild(row); this.scroll();
  },
  run(prompt) {
    prompt = (prompt || '').trim(); if (!prompt) return;
    this.show(); this.clear(); this.echo(prompt); this.setRunning(true);
    send('agentTask', { prompt });
  },
  submitInput() {
    const inp = $('#agent-input'); const v = inp.value.trim();
    if (!v) { inp.focus(); return; }
    inp.value = '';
    if (this.running) { this.echo(v); send('agentTask', { prompt: v }); }
    else this.run(v);
  },
  cancel() {
    if (this.running) { send('agentCancel', {}); this.step('error', 'Run cancelled'); this.setRunning(false); }
    else this.hide();
  },
  onMessage(msg) {
    this.show();
    if (msg.phase === 'started') { this.setRunning(true); }
    this.step(msg.phase, msg.text, msg.step);
    if (msg.phase === 'result' || msg.phase === 'error') this.setRunning(false);
  },
};
$('#agent-input').addEventListener('keydown', (e) => {
  if (e.key === 'Enter') { e.preventDefault(); Agent.submitInput(); }
  else if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); Agent.hide(); }
});

/* ======================================================= find in page */
const Find = {
  open: false, count: null,
  show() {
    const bar = $('#findbar');
    if (app.classList.contains('focus')) toggleFocus();
    bar.hidden = false; this.open = true;
    $('.tb-center').classList.add('finding');
    const inp = $('#find-input'); inp.focus(); inp.select();
    if (inp.value) this.run(true);
  },
  close() {
    if (!this.open) return;
    this.open = false;
    $('#findbar').hidden = true; $('#findbar').classList.remove('nomatch');
    $('.tb-center').classList.remove('finding');
    $('#find-count').textContent = '';
    if (activeIsWeb()) send('stopFind'); else if (window.getSelection) window.getSelection().removeAllRanges();
  },
  run(forward) {
    const text = $('#find-input').value;
    if (!text) { this.result(null); if (activeIsWeb()) send('stopFind'); return; }
    if (activeIsWeb()) { send('findInPage', { text, forward }); return; }
    // internal page: search our own DOM
    const page = $('#page');
    const n = (page.innerText.toLowerCase().match(new RegExp(text.toLowerCase().replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'g')) || []).length;
    if (window.find && n) {
      const inp = $('#find-input');
      window.find(text, false, !forward, true);
      inp.focus();
    }
    this.result(n);
  },
  result(n) {
    const c = $('#find-count');
    if (n == null) { c.textContent = ''; $('#findbar').classList.remove('nomatch'); return; }
    c.textContent = n === 0 ? 'No matches' : n === 1 ? '1 match' : `${n} matches`;
    $('#findbar').classList.toggle('nomatch', n === 0);
  },
};
let findTimer = 0;
$('#find-input').addEventListener('input', () => { clearTimeout(findTimer); findTimer = setTimeout(() => Find.run(true), 90); });
$('#find-input').addEventListener('keydown', (e) => {
  if (e.key === 'Enter') { Find.run(!e.shiftKey); e.preventDefault(); }
  else if (e.key === 'Escape') { Find.close(); e.preventDefault(); e.stopPropagation(); }
});

/* ================================================ suggestions dropdown */
const ENGINES = {
  google: { name: 'Google', color: '#4285F4' }, duckduckgo: { name: 'DuckDuckGo', color: '#DE5833' },
  bing: { name: 'Bing', color: '#008373' }, brave: { name: 'Brave Search', color: '#FB542B' },
  startpage: { name: 'Startpage', color: '#6573FF' }, ecosia: { name: 'Ecosia', color: '#36A75B' },
};
const engineName = () => (ENGINES[S.settings && S.settings.searchEngine] || ENGINES.google).name;
function goItem(q) {
  const url = looksLikeUrl(q);
  return { kind: 'go', title: q, url: q, label: url ? 'Open' : `Search ${engineName()}` };
}
function mergeSuggestions(q, data, keepTabs = true) {
  const ql = q.trim().toLowerCase();
  const out = [goItem(q)]; const seen = new Set();
  for (const s of data || []) {
    if (!s || !s.url) continue;
    if (s.kind === 'search' && (s.title || '').trim().toLowerCase() === ql) continue;
    if (s.kind === 'tab' && !keepTabs) continue;
    const k = (s.kind === 'tab' ? 'tab:' : '') + s.url;
    if (seen.has(k)) continue; seen.add(k);
    out.push(s);
  }
  // open tabs first after the direct hit, as Safari does
  return [out[0], ...out.slice(1).filter((s) => s.kind === 'tab'), ...out.slice(1).filter((s) => s.kind !== 'tab')].slice(0, 9);
}
function openSuggestion(s, newTab, targetId) {
  if (s.kind === 'tab' && s.tabId != null && !newTab) { send('activateTab', { id: s.tabId }); return; }
  if (s.kind === 'go') {
    if (newTab) { send('newTab', {}); send('navigate', { input: s.title }); }
    else send('navigate', targetId != null ? { input: s.title, id: targetId } : { input: s.title });
    return;
  }
  if (newTab) send('newTab', { url: s.url });
  else send('navigate', targetId != null ? { input: s.url, id: targetId } : { input: s.url });
}
function suggestionRow(s, q, i, sel) {
  let ico, kind = '';
  if (s.kind === 'go') { ico = icon(looksLikeUrl(s.title) ? 'globe' : 'search'); kind = s.label; }
  else if (s.kind === 'tab') { const t = S.tabsById.get(s.tabId); ico = favHTML(s.url, t && t.favicon, s.title); kind = 'Switch to Tab'; }
  else if (s.kind === 'bookmark') ico = icon('star');
  else if (s.kind === 'history') ico = icon('clock');
  else if (s.kind === 'search') ico = icon('search');
  else ico = icon('globe');
  const title = s.kind === 'go' ? (looksLikeUrl(s.title) ? s.title : `“${s.title}”`) : s.title || s.url;
  const sub = s.kind === 'go' || s.kind === 'search' ? '' : s.url.replace(/^https?:\/\/(www\.)?/, '');
  return `<div class="s-row${i === sel ? ' sel' : ''}" data-i="${i}" role="option"><span class="s-ico">${ico}</span>` +
    `<span class="s-txt"><span class="s-title">${highlight(title, q)}</span>${sub ? `<span class="s-url">${highlight(sub, q)}</span>` : ''}</span>` +
    (kind ? `<span class="s-kind">${esc(kind)}</span>` : '') + '</div>';
}
const Suggest = {
  open: false, el: $('#suggest'), items: [], sel: 0, seq: 0, input: null, anchor: null, q: '', targetId: null,
  attach(input, anchorFn, opts = {}) {
    input.addEventListener('input', () => this.query(input, anchorFn(), input.value, opts));
    input.addEventListener('keydown', (e) => this.key(e, input, opts));
    input.addEventListener('blur', () => setTimeout(() => { if (this.input === input && document.activeElement !== input) this.close(); }, 150));
  },
  query(input, anchor, q, opts) {
    this.input = input; this.anchor = anchor; this.q = q; this.opts = opts;
    const seq = ++this.seq;
    clearTimeout(this.t);
    if (!q.trim()) { this.close(); return; }
    if (!this.open) this.items = [goItem(q)];
    else this.items = [goItem(q), ...this.items.slice(1)];
    this.sel = 0; this.render();
    this.t = setTimeout(() => {
      request('suggest', { query: q, limit: 8 }).then((data) => {
        if (seq !== this.seq || !this.open) return;
        this.items = mergeSuggestions(q, data); this.sel = 0; this.render();
      }).catch(() => {});
    }, 40);
  },
  render() {
    const el = this.el;
    el.innerHTML = this.items.map((s, i) => suggestionRow(s, this.q, i, this.sel)).join('');
    if (!this.open) {
      el.hidden = false; this.open = true;
      el.style.animation = 'none'; void el.offsetWidth; el.style.animation = '';
    }
    const r = this.anchor.getBoundingClientRect();
    const W = window.innerWidth;
    const width = Math.min(Math.max(r.width, this.opts.minWidth || 0), W - r.left - 12);
    el.style.left = r.left + 'px'; el.style.top = (r.bottom + 6) + 'px'; el.style.width = width + 'px';
    const er = { left: r.left, right: r.left + width, top: r.bottom + 6, bottom: r.bottom + 6 + el.offsetHeight };
    hideContent('suggest', activeIsWeb() && rectsOverlap(er, S.contentRect));
  },
  key(e, input, opts) {
    if (!this.open || this.input !== input) {
      if (e.key === 'Enter' && input.value.trim()) { e.preventDefault(); openSuggestion(goItem(input.value.trim()), e.shiftKey || e.ctrlKey || e.metaKey, opts.targetId && opts.targetId()); this.done(input); }
      else if (e.key === 'Escape' && opts.onEscape) { e.preventDefault(); e.stopPropagation(); opts.onEscape(); }
      return;
    }
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      const n = this.items.length; this.sel = (this.sel + (e.key === 'ArrowDown' ? 1 : -1) + n) % n;
      $$('.s-row', this.el).forEach((r, i) => r.classList.toggle('sel', i === this.sel));
      const s = this.items[this.sel];
      if (s && s.kind !== 'go' && s.kind !== 'search') input.value = s.url; else if (s) input.value = s.title;
    } else if (e.key === 'Enter') {
      e.preventDefault();
      const s = this.items[this.sel] || goItem(input.value);
      openSuggestion(s.kind === 'go' ? goItem(input.value.trim()) : s, e.shiftKey || e.ctrlKey || e.metaKey, opts.targetId && opts.targetId());
      this.done(input);
    } else if (e.key === 'Escape') {
      e.preventDefault(); e.stopPropagation(); this.close();
    }
  },
  done(input) { this.close(); input.blur(); },
  close() {
    if (!this.open) return;
    this.open = false; this.seq++;
    this.el.hidden = true;
    hideContent('suggest', false);
  },
};
Suggest.el.addEventListener('mousedown', (e) => e.preventDefault()); // keep focus in the field
Suggest.el.addEventListener('mousemove', (e) => {
  const r = e.target.closest('.s-row'); if (!r) return;
  const i = +r.dataset.i; if (i === Suggest.sel) return;
  Suggest.sel = i; $$('.s-row', Suggest.el).forEach((x, j) => x.classList.toggle('sel', j === i));
});
Suggest.el.addEventListener('click', (e) => {
  const r = e.target.closest('.s-row'); if (!r) return;
  const s = Suggest.items[+r.dataset.i]; const input = Suggest.input;
  if (s && input) { openSuggestion(s, e.shiftKey || e.ctrlKey || e.metaKey, Suggest.opts.targetId && Suggest.opts.targetId()); Suggest.done(input); }
});

/* address field (sidebar) */
const omniInput = $('#omni-input');
function omniEditValue() {
  const t = active();
  if (!t || (isInternal(t.url) && internalKey(t.url) === 'newtab')) return '';
  return t.url;
}
omniInput.addEventListener('focus', () => {
  $('#omni').classList.add('editing');
  omniInput.value = omniEditValue();
  requestAnimationFrame(() => omniInput.select());
});
omniInput.addEventListener('blur', () => {
  $('#omni').classList.remove('editing');
  omniInput.value = '';
  renderChrome();
});
Suggest.attach(omniInput, () => $('#omni'), {
  minWidth: 460,
  onEscape: () => { omniInput.value = omniEditValue(); omniInput.select(); omniInput.blur(); },
});

/* ==================================================== command palette */
const COMMANDS = [
  { id: 'newTab', label: 'New Tab', icon: 'plus', color: 'c-accent', kbd: ['mod', 'T'], kw: 'open create', run: () => send('newTab', {}) },
  { id: 'reopen', label: 'Reopen Closed Tab', icon: 'reload', color: 'c-blue', kbd: ['mod', '⇧', 'T'], kw: 'undo restore', run: () => send('reopenClosedTab') },
  { id: 'closeTab', label: 'Close Tab', icon: 'x', color: 'c-gray', kbd: ['mod', 'W'], run: () => ACTIONS.closeTab() },
  { id: 'duplicate', label: 'Duplicate Tab', icon: 'copy', color: 'c-gray', kw: 'clone copy', run: () => { const t = active(); if (t) send('duplicateTab', { id: t.id }); } },
  { id: 'pin', label: 'Pin / Unpin Tab', icon: 'pin', color: 'c-orange', run: () => { const t = active(); if (t) send('pinTab', { id: t.id, pinned: !t.pinned }); } },
  { id: 'mute', label: 'Mute / Unmute Tab', icon: 'muted', color: 'c-gray', kw: 'sound audio silence', run: () => { const t = active(); if (t) send('muteTab', { id: t.id, muted: !t.muted }); } },
  { id: 'group', label: 'Add Tab to New Group', icon: 'layers', color: 'c-purple', kw: 'organize', run: () => { const t = active(); if (t && !t.pinned) newGroupWith([t.id]); } },
  { id: 'workspaceCreate', label: 'New Workspace…', icon: 'workspace', color: 'c-purple', kw: 'workspace create new container', run: createWorkspaceDialog },
  { id: 'closeOthers', label: 'Close Other Tabs', icon: 'layers', color: 'c-gray', run: () => { const t = active(); if (t) send('closeOtherTabs', { id: t.id }); } },
  { id: 'sleep', label: 'Sleep Background Tabs', icon: 'moon', color: 'c-indigo', kw: 'memory free hibernate discard', run: sleepBackgroundTabs },
  { id: 'settings', label: 'Settings', icon: 'gear', color: 'c-gray', kbd: ['mod', ','], kw: 'preferences options', run: () => openInternal('settings') },
  { id: 'history', label: 'History', icon: 'clock', color: 'c-blue', kbd: ['mod', 'H'], run: () => openInternal('history') },
  { id: 'bookmarks', label: 'Bookmarks', icon: 'bookmark', color: 'c-yellow', kbd: ['mod', '⇧', 'B'], kw: 'favorites', run: () => openInternal('bookmarks') },
  { id: 'downloads', label: 'Downloads', icon: 'download', color: 'c-blue', kbd: ['mod', 'J'], run: () => openInternal('downloads') },
  { id: 'extensions', label: 'Extensions', icon: 'puzzle', color: 'c-green', kw: 'addons plugins chrome web store', run: () => openInternal('extensions') },
  { id: 'theme', label: 'Toggle Light / Dark Appearance', icon: 'half', color: 'c-indigo', kw: 'theme dark mode light mode', run: toggleTheme },
  { id: 'sidebar', label: 'Toggle Sidebar', icon: 'sidebar', color: 'c-gray', kbd: ['mod', '⇧', 'S'], run: () => ACTIONS.toggleSidebar() },
  { id: 'side', label: 'Move Sidebar to Other Side', icon: 'sidebar', color: 'c-gray', kw: 'left right position', run: () => setSetting('sidebarSide', S.settings && S.settings.sidebarSide === 'right' ? 'left' : 'right') },
  { id: 'focus', label: 'Focus Mode', icon: 'focus', color: 'c-teal', kbd: ['mod', '⇧', 'F'], kw: 'distraction free fullscreen zen', run: toggleFocus },
  { id: 'reader', label: 'Reader Mode', icon: 'reader', color: 'c-orange', kbd: ['mod', '⇧', 'R'], kw: 'read article', run: () => ACTIONS.readerMode() },
  { id: 'readAloud', label: 'Read This Page Aloud', icon: 'sound', color: 'c-teal', kw: 'listen speak text to speech tts narrate voice accessibility', run: () => ACTIONS.readAloud() },
  { id: 'find', label: 'Find in Page', icon: 'search', color: 'c-gray', kbd: ['mod', 'F'], run: () => Find.show() },
  { id: 'bookmark', label: 'Bookmark This Page', icon: 'star', color: 'c-yellow', kbd: ['mod', 'D'], run: () => ACTIONS.toggleBookmark() },
  { id: 'copy', label: 'Copy Page Link', icon: 'external', color: 'c-gray', kw: 'url share', run: () => { const t = active(); if (t && !isInternal(t.url)) copyText(t.url); } },
  { id: 'zoomIn', label: 'Zoom In', icon: 'plus', color: 'c-gray', kbd: ['mod', '+'], run: () => ACTIONS.zoomIn() },
  { id: 'zoomOut', label: 'Zoom Out', icon: 'minus', color: 'c-gray', kbd: ['mod', '−'], run: () => ACTIONS.zoomOut() },
  { id: 'zoomReset', label: 'Actual Size', icon: 'search', color: 'c-gray', kbd: ['mod', '0'], kw: 'zoom reset 100', run: () => ACTIONS.zoomReset() },
  { id: 'trackers', label: 'Toggle Tracker Blocking', icon: 'shield', color: 'c-blue', kw: 'privacy adblock', run: () => setSetting('trackerBlocking', !(S.settings && S.settings.trackerBlocking)) },
  { id: 'privacyAudit', label: 'Privacy Audit', icon: 'shield', color: 'c-blue', kw: 'trackers blocked security report audit', run: () => openInternal('privacy') },
  { id: 'insights', label: 'Insights', icon: 'sparkle', color: 'c-purple', kw: 'data time money memory saved trackers stats savings usage estimate', run: () => openInternal('insights') },
  { id: 'moneySaved', label: 'Money Saved', icon: 'coin', color: 'c-green', kw: 'money saved dollars trackers blocked estimate report', run: () => openInternal('moneySaved') },
  { id: 'weeklySaved', label: 'Weekly Saved', icon: 'clock', color: 'c-teal', kw: 'week iso time data saved rollup baseline', run: () => openInternal('weekly-saved') },
  { id: 'rewind', label: 'Rewind — find anything from today', icon: 'clock', color: 'c-indigo', kw: 'rewind today recent seen find anything history search', run: () => openInternal('rewind') },
  { id: 'clearHistory', label: 'Clear History…', icon: 'clock', color: 'c-red', kw: 'delete erase privacy', run: clearHistoryFlow },
  { id: 'clearData', label: 'Clear Browsing Data…', icon: 'trash', color: 'c-red', kw: 'cookies cache delete privacy', run: clearDataFlow },
  { id: 'devtools', label: 'Developer Tools', icon: 'code', color: 'c-gray', kbd: ['F12'], kw: 'inspect console', run: () => send('devtools') },
  { id: 'devWorkspace', label: 'Developer & Security Tools', icon: 'bug', color: 'c-gray', kw: 'proxy inspect network scan flows live edit', run: () => runAction('openDevtools') },
  { id: 'assistant', label: 'Open Assistant', icon: 'bolt', color: 'c-purple', kw: 'agent ai task automate', run: () => Agent.toggle() },
  { id: 'voice', label: 'Voice Command', icon: 'mic', color: 'c-red', kw: 'speak talk microphone', run: () => Voice.toggle() },
  { id: 'providers', label: 'AI Providers', icon: 'sparkle', color: 'c-purple', kw: 'api key model openai anthropic gemini ollama', run: () => openInternal('settings', 'providers') },
  { id: 'modeStealth', label: 'Switch to Stealth Mode', icon: 'shield', color: 'c-indigo', kw: 'browsing mode preset developer', run: () => setSetting('mode', 'stealth') },
  { id: 'modeLite', label: 'Switch to Lite Mode', icon: 'focus', color: 'c-teal', kw: 'browsing mode preset minimal', run: () => setSetting('mode', 'lite') },
  { id: 'print', label: 'Print…', icon: 'print', color: 'c-gray', kbd: ['mod', 'P'], run: () => send('print') },
  { id: 'exportTables', label: 'Export Tables to Spreadsheet', icon: 'grid', color: 'c-green', kw: 'csv spreadsheet excel table data export download', run: () => ACTIONS.exportTables() },
  { id: 'home', label: 'Go to Start Page', icon: 'home', color: 'c-accent', kw: 'home', run: () => send('home') },
  { id: 'about', label: 'About Aster', icon: 'info', color: 'c-accent', kw: 'version', run: () => openInternal('about') },
];
const SUGGESTED_COMMANDS = ['newTab', 'settings', 'history', 'theme', 'focus', 'sleep', 'extensions', 'clearHistory'];
const kbdHTML = (keys) => (keys || []).map((k) => `<kbd>${esc(k === 'mod' ? (isMac() ? '⌘' : 'Ctrl') : k)}</kbd>`).join('');

const Palette = {
  open: false, mode: 'all', sel: 0, items: [], remote: [], q: '', seq: 0,
  toggle() { if (this.open) this.hide(); else this.show('all'); },
  show(mode, initial) {
    Menu.close(true); Suggest.close();
    this.mode = mode; this.remote = [];
    const wrap = $('#palette-wrap');
    wrap.hidden = false; wrap.classList.remove('closing');
    if (!this.open) hideContent('palette', true);
    this.open = true;
    const inp = $('#pal-input');
    inp.placeholder = mode === 'address' ? 'Search or enter website' : 'Search tabs, bookmarks, history, or type a command';
    inp.value = initial || '';
    inp.focus(); inp.select();
    this.update();
  },
  hide() {
    if (!this.open) return;
    this.open = false; this.seq++;
    const wrap = $('#palette-wrap');
    wrap.classList.add('closing');
    setTimeout(() => { if (!this.open) { wrap.hidden = true; wrap.classList.remove('closing'); } }, 150);
    hideContent('palette', false);
    $('#pal-input').blur();
  },
  update() {
    const q = $('#pal-input').value; this.q = q;
    this.compute();
    const qt = q.trim();
    if (qt) {
      const seq = ++this.seq;
      clearTimeout(this.t);
      this.t = setTimeout(() => request('suggest', { query: qt, limit: 8 }).then((data) => {
        if (seq !== this.seq || !this.open) return;
        this.remote = data || []; this.compute(true);
      }).catch(() => {}), 50);
    } else this.remote = [];
  },
  compute(keepSel) {
    const q = this.q.trim();
    const items = [];
    const push = (section, list) => { list.forEach((it, i) => { it.section = i === 0 ? section : null; items.push(it); }); };
    const tabItem = (t, ql) => ({
      icoCls: 'c-tab', ico: favHTML(t.url, t.favicon, t.title), title: highlight(tabTitle(t), ql),
      sub: esc(isInternal(t.url) ? '' : hostOf(t.url)), right: t.id === S.state.activeId ? 'Current' : (t.sleeping ? 'Sleeping' : 'Switch to Tab'),
      run: () => send('activateTab', { id: t.id }),
    });
    const cmdItem = (c) => ({ icoCls: c.color, ico: icon(c.icon), title: highlight(c.label, q), sub: '', rightHTML: kbdHTML(c.kbd), run: c.run });
    if (!q) {
      if (this.mode === 'all') {
        const tabs = visualTabOrder().filter((t) => t.id !== S.state.activeId).slice(0, 6);
        if (tabs.length) push('Open Tabs', tabs.map((t) => tabItem(t, '')));
        push('Suggestions', SUGGESTED_COMMANDS.map((id) => cmdItem(COMMANDS.find((c) => c.id === id))));
      }
    } else {
      const go = goItem(q);
      push('', [{ icoCls: 'c-accent', ico: icon(looksLikeUrl(q) ? 'globe' : 'search'), title: esc(looksLikeUrl(q) ? q : `Search ${engineName()} for “${q}”`), sub: '', right: looksLikeUrl(q) ? 'Open' : '', run: (nt) => openSuggestion(go, nt, this.mode === 'address' && active() ? active().id : null), newTab: true }]);
      const tabUrls = new Set();
      if (this.mode === 'all') {
        const tabs = S.state.tabs.map((t) => ({ t, s: Math.max(fuzzy(q, tabTitle(t)), isInternal(t.url) ? 0 : fuzzy(q, hostOf(t.url)) - 30) })).filter((x) => x.s > 0).sort((a, b) => b.s - a.s).slice(0, 5);
        tabs.forEach((x) => tabUrls.add(x.t.url));
        if (tabs.length) push('Tabs', tabs.map((x) => tabItem(x.t, q)));
        const cmds = COMMANDS.map((c) => ({ c, s: Math.max(fuzzy(q, c.label), fuzzy(q, c.kw || '') - 60) })).filter((x) => x.s > 0).sort((a, b) => b.s - a.s).slice(0, 5);
        if (cmds.length) push('Commands', cmds.map((x) => cmdItem(x.c)));
      }
      const rem = mergeSuggestions(q, this.remote, this.mode === 'address').slice(1).filter((s) => !(s.kind !== 'tab' && tabUrls.has(s.url)));
      if (rem.length) push(this.mode === 'address' ? 'Suggestions' : 'Bookmarks & History', rem.map((s) => {
        const t = s.kind === 'tab' ? S.tabsById.get(s.tabId) : null;
        return {
          icoCls: s.kind === 'bookmark' ? 'c-yellow' : s.kind === 'tab' ? 'c-tab' : s.kind === 'history' ? 'c-blue' : 'c-gray',
          ico: s.kind === 'tab' ? favHTML(s.url, t && t.favicon, s.title) : icon(s.kind === 'bookmark' ? 'star' : s.kind === 'history' ? 'clock' : s.kind === 'search' ? 'search' : 'globe'),
          title: highlight(s.title || s.url, q), sub: s.kind === 'search' ? '' : highlight(s.url.replace(/^https?:\/\/(www\.)?/, ''), q),
          right: s.kind === 'tab' ? 'Switch to Tab' : '', newTab: true,
          run: (nt) => openSuggestion(s, nt, this.mode === 'address' && active() ? active().id : null),
        };
      }));
    }
    this.items = items;
    if (!keepSel || this.sel >= items.length) this.sel = 0;
    this.render();
  },
  render() {
    const list = $('#pal-list');
    if (!this.items.length) { list.innerHTML = `<div class="p-empty">${this.q ? 'No results' : 'Type to search or enter a website'}</div>`; return; }
    let html = '';
    this.items.forEach((it, i) => {
      if (it.section) html += `<div class="p-sec">${esc(it.section)}</div>`;
      html += `<div class="p-row${i === this.sel ? ' sel' : ''}" data-i="${i}" role="option"><span class="p-ico ${it.icoCls || ''}">${it.ico}</span>` +
        `<span class="p-txt"><span class="p-title">${it.title}</span>${it.sub ? `<span class="p-sub">${it.sub}</span>` : ''}</span>` +
        `<span class="p-right">${it.rightHTML || esc(it.right || '')}</span></div>`;
    });
    list.innerHTML = html;
  },
  select(i, scroll) {
    this.sel = i;
    $$('.p-row', $('#pal-list')).forEach((r) => r.classList.toggle('sel', +r.dataset.i === i));
    if (scroll) { const r = $(`.p-row[data-i="${i}"]`); if (r) r.scrollIntoView({ block: 'nearest' }); }
  },
  run(i, newTab) {
    const it = this.items[i]; if (!it) return;
    this.hide();
    setTimeout(() => it.run(newTab && it.newTab), 0);
  },
};
$('#pal-input').addEventListener('input', () => Palette.update());
$('#pal-input').addEventListener('keydown', (e) => {
  const n = Palette.items.length;
  if (e.key === 'ArrowDown' || (e.key === 'Tab' && !e.shiftKey) || (e.ctrlKey && e.key === 'n')) { e.preventDefault(); if (n) Palette.select((Palette.sel + 1) % n, true); }
  else if (e.key === 'ArrowUp' || (e.key === 'Tab' && e.shiftKey) || (e.ctrlKey && e.key === 'p')) { e.preventDefault(); if (n) Palette.select((Palette.sel - 1 + n) % n, true); }
  else if (e.key === 'Enter') { e.preventDefault(); Palette.run(Palette.sel, e.shiftKey || e.ctrlKey || e.metaKey); }
  else if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); Palette.hide(); }
});
$('#pal-list').addEventListener('mousemove', (e) => { const r = e.target.closest('.p-row'); if (r && +r.dataset.i !== Palette.sel) Palette.select(+r.dataset.i); });
$('#pal-list').addEventListener('click', (e) => { const r = e.target.closest('.p-row'); if (r) Palette.run(+r.dataset.i, e.shiftKey || e.ctrlKey || e.metaKey); });

/* ===================================================== internal pages */
const Page = { current: null, key: null };
function syncPage() {
  const t = active();
  const pageEl = $('#page');
  let key = null;
  if (t && isInternal(t.url)) key = 'i:' + internalKey(t.url) + ':' + t.id;
  else if (t && MOCK) key = 'm:' + t.id + ':' + t.url;
  if (key === Page.key) {
    if (t && isInternal(t.url) && Page.current && Page.current.onTab) Page.current.onTab(t);
    return;
  }
  if (Page.current && Page.current.destroy) Page.current.destroy();
  Page.key = key; Page.current = null;
  pageEl.innerHTML = ''; pageEl.scrollTop = 0;
  if (!key) return;
  if (key.startsWith('i:')) {
    const fn = PAGES[internalKey(t.url)] || PAGES.newtab;
    Page.current = fn(pageEl, t) || {};
    const hash = t.url.split('#')[1] || S.pendingSection;
    S.pendingSection = null;
    if (hash && Page.current.goto) Page.current.goto(hash, true);
  } else Page.current = mockWebPage(pageEl, t);
}
Page.reload = () => { Page.key = null; syncPage(); };
/** Opens a URL from an internal page: same tab, or a background tab with Ctrl/Cmd/middle click. */
function openFromPage(url, e) {
  if (e && (e.ctrlKey || e.metaKey || e.button === 1)) send('newTab', { url, background: true });
  else { const t = active(); send('navigate', t ? { input: url, id: t.id } : { input: url }); }
}
function pageHeader(ic, color, title, sub, extra = '') {
  return `<div class="ip-head"><span class="ip-icon" style="background:${color}">${icon(ic)}</span><div><h1>${esc(title)}</h1>` +
    `<div class="sub">${sub}</div></div>${extra}</div>`;
}
const GRAD = {
  blue: 'linear-gradient(160deg,#4BA3FF,#0A6CFF)', yellow: 'linear-gradient(160deg,#FFD95A,#F5A800)', green: 'linear-gradient(160deg,#5BD87B,#25A84A)',
  purple: 'linear-gradient(160deg,#C77DFF,#8E3FD9)', gray: 'linear-gradient(160deg,#A9A9B1,#6E6E76)', red: 'linear-gradient(160deg,#FF7A70,#F2392D)',
  orange: 'linear-gradient(160deg,#FFB547,#FF8A00)', indigo: 'linear-gradient(160deg,#8A88FF,#4F4DD6)', teal: 'linear-gradient(160deg,#5FD3E6,#1BA2BC)',
  accent: 'linear-gradient(160deg,rgba(var(--accent-rgb),.75),rgb(var(--accent-rgb)))',
};
function debounce(fn, ms) { let t; return (...a) => { clearTimeout(t); t = setTimeout(() => fn(...a), ms); }; }

/* ----------------------------------------------------------- new tab */
function pageNewtab(el) {
  const s = S.settings || {};
  el.innerHTML = `<div class="nt ip"><div class="wall ${esc(s.newtabWallpaper || 'aurora')}"><i></i><i></i><i></i><i></i></div>
    <div class="nt-inner">
      <div class="nt-clock" aria-live="off"></div><div class="nt-greet"></div>
      <label class="nt-search">${icon('search')}<input type="text" spellcheck="false" autocomplete="off" aria-label="Search or enter website"><kbd>${isMac() ? '⌘' : 'Ctrl'} K</kbd></label>
      <div class="nt-sites"></div>
      <div class="nt-sec nt-bm" hidden><h5>Bookmarks</h5><div class="nt-chips"></div></div>
      <div class="nt-stats" hidden></div>
    </div></div>`;
  const clock = $('.nt-clock', el), greet = $('.nt-greet', el);
  const tick = () => {
    const d = new Date();
    clock.textContent = d.toLocaleTimeString(LOCALE, { hour: 'numeric', minute: '2-digit' }).replace(/\s?[AP]\.?M\.?$/i, '');
    const hr = d.getHours();
    const part = hr < 5 ? 'Good night' : hr < 12 ? 'Good morning' : hr < 18 ? 'Good afternoon' : 'Good evening';
    greet.textContent = `${part} · ${d.toLocaleDateString(LOCALE, { weekday: 'long', month: 'long', day: 'numeric' })}`;
  };
  tick();
  const timer = setInterval(tick, 1000);
  const input = $('.nt-search input', el);
  const placeholder = () => { input.placeholder = `Search ${engineName()} or enter website`; };
  placeholder();
  Suggest.attach(input, () => $('.nt-search', el), { targetId: () => S.state.activeId });
  setTimeout(() => { if (!document.activeElement || document.activeElement === document.body) input.focus({ preventScroll: true }); }, 60);

  const sites = $('.nt-sites', el);
  const renderSites = (hist) => {
    if (S.settings && S.settings.showNewtabShortcuts === false) { sites.hidden = true; return; }
    sites.hidden = false;
    const byHost = new Map();
    for (const e of hist || []) {
      if (!/^https?:/.test(e.url)) continue;
      const host = hostOf(e.url);
      const cur = byHost.get(host) || { host, visits: 0, url: e.url, title: e.title, best: 0 };
      cur.visits += e.visitCount || 1;
      if ((e.visitCount || 1) > cur.best) { cur.best = e.visitCount || 1; cur.url = e.url; }
      byHost.set(host, cur);
    }
    const top = Array.from(byHost.values()).sort((a, b) => b.visits - a.visits).slice(0, 8);
    const favFor = (host) => { const t = S.state.tabs.find((x) => x.favicon && hostOf(x.url) === host); return t && t.favicon; };
    sites.innerHTML = top.map((x) => {
      const name = siteName(x.host) || x.host;
      const label = name.charAt(0).toUpperCase() + name.slice(1);
      return `<button class="nt-site" data-url="${esc(x.url)}" title="${esc(x.title || x.host)}"><span class="glyph">${favHTML(x.url, favFor(x.host), x.title)}</span><span class="lbl">${esc(label)}</span></button>`;
    }).join('');
  };
  request('history', { query: '', limit: 300 }).then(renderSites).catch(() => {});
  request('bookmarks').then((bms) => {
    const list = (bms || []).slice().sort((a, b) => (b.created || 0) - (a.created || 0)).slice(0, 8);
    if (!list.length) return;
    $('.nt-bm', el).hidden = false;
    $('.nt-chips', el).innerHTML = list.map((b) => `<button class="nt-chip" data-url="${esc(b.url)}" title="${esc(b.url)}">${favHTML(b.url, null, b.title)}<span>${esc(b.title || hostOf(b.url))}</span></button>`).join('');
  }).catch(() => {});
  const renderStats = (st) => {
    if (!st) return;
    const box = $('.nt-stats', el); box.hidden = false;
    box.innerHTML = `<span class="st" style="color:var(--accent)">${icon('shield')}<span><b>${fmtNum(st.blockedTotal)}</b> trackers blocked</span></span><span class="sep"></span>` +
      `<span class="st">${icon('moon')}<span><b>${fmtNum(st.sleepingTabs)}</b> tab${st.sleepingTabs === 1 ? '' : 's'} sleeping</span></span><span class="sep"></span>` +
      `<span class="st">${icon('cpu')}<span><b>${fmtNum(st.awakeTabs)}</b> awake</span></span>`;
  };
  refreshStats().then(renderStats);
  el.addEventListener('click', onClick);
  el.addEventListener('auxclick', onClick);
  function onClick(e) { const b = e.target.closest('[data-url]'); if (b) { e.preventDefault(); openFromPage(b.dataset.url, e); } }
  return {
    destroy() { clearInterval(timer); if (Suggest.input === input) Suggest.close(); },
    onSettings(prev) {
      const ns = S.settings;
      if (!prev || prev.newtabWallpaper !== ns.newtabWallpaper) $('.wall', el).className = 'wall ' + (ns.newtabWallpaper || 'aurora');
      placeholder();
      if (prev && prev.showNewtabShortcuts !== ns.showNewtabShortcuts) { request('history', { query: '', limit: 300 }).then(renderSites).catch(() => {}); }
    },
  };
}
function refreshStats() {
  return request('stats').then((st) => { S.stats = st; renderChrome(); return st; }).catch(() => S.stats);
}

/* ---------------------------------------------------------- settings */
const SECTIONS = [
  ['general', 'General', 'gear', 'gray'], ['appearance', 'Appearance', 'half', 'indigo'], ['privacy', 'Privacy & Security', 'shield', 'blue'],
  ['tabs', 'Tabs & Memory', 'cpu', 'purple'], ['search', 'Search', 'search', 'gray'], ['downloads', 'Downloads', 'download', 'blue'],
  ['providers', 'AI Providers', 'sparkle', 'purple'], ['agent', 'Agent & Voice', 'bolt', 'teal'],
  ['extensions', 'Extensions', 'puzzle', 'green'], ['developer', 'Developer', 'code', 'gray'], ['about', 'About', 'info', 'accent'],
];
// sections hidden unless the current mode / feature flags allow them
const SECTION_GATE = { extensions: 'extensions', agent: 'agent', developer: 'devtools' };
const DL_CONC = Array.from({ length: 16 }, (_, i) => [i + 1, String(i + 1)]);
const ACCENTS = [['#0A84FF', 'Blue'], ['#5E5CE6', 'Indigo'], ['#BF5AF2', 'Purple'], ['#FF375F', 'Pink'], ['#FF453A', 'Red'], ['#FF9F0A', 'Orange'], ['#FFD60A', 'Yellow'], ['#30D158', 'Green'], ['#40C8E0', 'Teal'], ['#8E8E93', 'Graphite']];
const WALLS = [['aurora', 'Aurora'], ['sunset', 'Sunset'], ['ocean', 'Ocean'], ['graphite', 'Graphite'], ['none', 'None']];
const sw = (key, desc) => `<span class="switch" role="switch" tabindex="0" data-key="${key}" data-type="bool" aria-label="${esc(desc || key)}"></span>`;
const row = (title, desc, control) => `<div class="row"><div class="r-txt"><div class="r-title">${title}</div>${desc ? `<div class="r-desc">${desc}</div>` : ''}</div>${control}</div>`;
const seg = (key, opts) => `<div class="seg" data-key="${key}" data-type="seg" style="--n:${opts.length};--i:0"><i class="seg-thumb"></i>${opts.map(([v, l, ic]) => `<button data-v="${esc(v)}">${ic ? icon(ic) : ''}${esc(l)}</button>`).join('')}</div>`;
const sel = (key, opts, num) => `<select class="select" data-key="${key}" data-type="${num ? 'num' : 'str'}">${opts.map(([v, l]) => `<option value="${esc(v)}">${esc(l)}</option>`).join('')}</select>`;

function pageSettings(el) {
  el.innerHTML = `<div class="set"><nav class="set-nav">
      <div class="brand"><img src="./logo.png" alt=""><div><b>Aster</b><span>Settings</span></div></div>
      ${SECTIONS.map(([id, label, ic, c]) => `<button data-sec="${id}"><span class="sq" style="background:${GRAD[c]}">${icon(ic)}</span>${esc(label)}</button>`).join('')}
    </nav><div class="set-main"><div class="set-body">
    <section class="set-sec" id="sec-general"><h2><span class="sq" style="background:${GRAD.gray}">${icon('gear')}</span>General</h2>
      <div class="card mode-card">
        <div class="mode-top"><div class="r-txt"><div class="r-title">Browsing mode</div><div class="r-desc">A quick preset for how much of Aster is switched on.</div></div></div>
        <div class="seg mode-seg" data-key="mode" data-type="seg" style="--n:${MODES.length};--i:0"><i class="seg-thumb"></i>${MODES.map(([v, l]) => `<button data-v="${v}" title="${esc(MODES.find((m) => m[0] === v)[2])}">${esc(l)}</button>`).join('')}</div>
        <div class="mode-desc js-modedesc"></div>
        <div class="sec-note">Turning a plugin or a developer feature on or off switches you to <b>Custom</b>.</div>
      </div>
      <div class="card rows">
        ${row('Restore previous session', 'Reopen your tabs when Aster starts. Restored tabs stay asleep until you open them.', sw('restoreSession'))}
        ${row('Show shortcuts on the Start Page', 'Your most visited sites, as tiles.', sw('showNewtabShortcuts'))}
        ${row('Default page zoom', '', sel('defaultZoom', [[0.5, '50%'], [0.67, '67%'], [0.75, '75%'], [0.8, '80%'], [0.9, '90%'], [1, '100%'], [1.1, '110%'], [1.25, '125%'], [1.5, '150%'], [1.75, '175%'], [2, '200%']], true))}
      </div></section>
    <section class="set-sec" id="sec-appearance"><h2><span class="sq" style="background:${GRAD.indigo}">${icon('half')}</span>Appearance</h2>
      <div class="card"><div class="themes" data-key="theme" data-type="opts">
        ${[['system', 'Automatic', 'sys'], ['light', 'Light', 'light'], ['dark', 'Dark', 'dark']].map(([v, l, c]) => `<button class="theme-opt" data-v="${v}"><span class="tprev ${c}"><span class="tp-l"></span><span class="tp-d"></span><span class="tp-dots"><i></i><i></i><i></i></span><span class="tp-side"><i></i><i></i><i></i></span><span class="tp-win"></span></span>${l}</button>`).join('')}
      </div></div>
      <div class="card rows">
        ${row('Accent color', '', `<div class="swatches" data-key="accent" data-type="opts">${ACCENTS.map(([c, n]) => `<button class="swatch" data-v="${c}" title="${n}" style="--sw:${c}"></button>`).join('')}</div>`)}
        ${row('Sidebar', 'Where your tabs live.', seg('sidebarSide', [['left', 'Left'], ['right', 'Right']]))}
        ${row('Show sidebar', `Toggle any time with ${MOD()} Shift S.`, sw('sidebarVisible'))}
        ${row('Compact layout', 'Denser tab rows and a slimmer toolbar.', sw('compact'))}
        ${row('Reduce motion', 'Minimise animations throughout Aster.', sw('reduceMotion'))}
      </div>
      <h4>Start Page wallpaper</h4>
      <div class="card"><div class="walls" data-key="newtabWallpaper" data-type="opts">
        ${WALLS.map(([v, l]) => `<button class="wall-opt" data-v="${v}"><span class="wp"><span class="wall ${v}" style="z-index:0"><i></i><i></i><i></i><i></i></span></span>${l}</button>`).join('')}
      </div></div></section>
    <section class="set-sec" id="sec-privacy"><h2><span class="sq" style="background:${GRAD.blue}">${icon('shield')}</span>Privacy &amp; Security</h2>
      <div class="card rows">
        ${row('Block trackers', '<span class="js-blocked">Stops cross-site trackers and fingerprinting scripts.</span>', sw('trackerBlocking'))}
        ${row('HTTPS-Only mode', 'Upgrade every connection to HTTPS, and warn before loading insecure sites.', sw('httpsOnly'))}
      </div>
      <div class="card rows">
        ${row('Clear history', 'Remove every page from your browsing history.', '<button class="btn" data-do="clearHistory">Clear History…</button>')}
        ${row('Clear browsing data', 'Cookies, site data, cache and history.', '<button class="btn danger" data-do="clearData">Clear Data…</button>')}
      </div></section>
    <section class="set-sec" id="sec-tabs"><h2><span class="sq" style="background:${GRAD.purple}">${icon('cpu')}</span>Tabs &amp; Memory</h2>
      <div class="card"><div class="row" style="display:block;padding:14px 16px">
        <div class="r-title">Memory Saver</div>
        <div class="r-desc">Sleeping tabs keep their place, title and icon, but free all of their memory until you return to them.</div>
        <div class="mem-bar"><i class="js-awake" style="background:var(--green)"></i><i class="js-asleep" style="background:var(--indigo)"></i></div>
        <div class="mem-legend"><span class="js-awake-l" style="--c:var(--green)"></span><span class="js-asleep-l" style="--c:var(--indigo)"></span></div>
      </div></div>
      <div class="card rows">
        ${row('Put background tabs to sleep after', 'Pinned and playing tabs are listed first; any background tab can sleep.', sel('sleepTabsAfterMins', [[0, 'Never'], [5, '5 minutes'], [10, '10 minutes'], [15, '15 minutes'], [20, '20 minutes'], [30, '30 minutes'], [60, '1 hour'], [120, '2 hours'], [240, '4 hours']], true))}
        ${row('Keep at most this many tabs loaded', 'Older background tabs sleep to save memory. Pinned and playing tabs stay.', sel('maxAwakeTabs', [[0, 'No limit'], [5, '5 tabs'], [10, '10 tabs'], [15, '15 tabs'], [20, '20 tabs'], [30, '30 tabs'], [50, '50 tabs']], true))}
        ${row('Sleep background tabs now', 'Frees memory immediately.', '<button class="btn" data-do="sleepNow">' + icon('moon') + 'Sleep Now</button>')}
      </div></section>
    <section class="set-sec" id="sec-search"><h2><span class="sq" style="background:${GRAD.gray}">${icon('search')}</span>Search</h2>
      <div class="card rows engine-list" data-key="searchEngine" data-type="opts">
        ${Object.entries(ENGINES).map(([id, e]) => `<div class="row row-click" data-v="${id}"><span class="engine-ico" style="background:${e.color}">${esc(e.name.charAt(0))}</span><div class="r-txt"><div class="r-title">${esc(e.name)}</div></div><span class="radio"></span></div>`).join('')}
      </div>
      <p class="sec-note">Used by the address bar, the command palette and the Start Page.</p></section>
    <section class="set-sec" id="sec-downloads"><h2><span class="sq" style="background:${GRAD.blue}">${icon('download')}</span>Downloads</h2>
      <div class="card rows">
        ${row('Save files to', '<span class="js-dldir"></span>', `<input class="field js-dlinput" style="width:220px" placeholder="System Downloads folder" spellcheck="false"><button class="btn sm" data-do="dlDefault">Default</button>`)}
        ${row('Ask where to save each file', '', sw('askWhereToSave'))}
        ${row('Simultaneous downloads', 'How many files Aster fetches at once (1–16).', sel('downloadConcurrency', DL_CONC, true))}
        ${row('Downloads list', '', `<button class="btn" data-do="openDownloads">Show Downloads</button>`)}
      </div></section>
    <section class="set-sec" id="sec-extensions"><h2><span class="sq" style="background:${GRAD.green}">${icon('puzzle')}</span>Extensions</h2>
      <div class="card rows">
        ${row('Enable extensions', 'Run Chrome extensions you have installed.', '<span class="switch js-xen" role="switch" tabindex="0"></span>')}
        ${row('Allow installs from the Chrome Web Store', '', '<span class="switch js-xws" role="switch" tabindex="0"></span>')}
        ${row('Manage extensions', '<span class="js-xcount"></span>', `<button class="btn" data-do="openExtensions">Open Extensions</button>`)}
      </div></section>
    <section class="set-sec" id="sec-providers"><h2><span class="sq" style="background:${GRAD.purple}">${icon('sparkle')}</span>AI Providers</h2>
      <p class="sec-note" style="margin:-4px 4px 12px">The model provider Aster uses for voice, the assistant and the agent bridge. Keys are stored by the core and never shown again.</p>
      <div class="js-providers prov-wrap"><div class="prov-empty">Loading providers…</div></div></section>
    <section class="set-sec" id="sec-agent"><h2><span class="sq" style="background:${GRAD.teal}">${icon('bolt')}</span>Agent &amp; Voice</h2>
      <div class="card rows">
        ${row('Voice commands', 'Hold Alt anywhere to speak a task, release to run it. A text box is always there too.', sw('voiceEnabled'))}
        ${row('Active provider', '<span class="js-activeprov">—</span>', '<button class="btn" data-do="openProviders">Choose…</button>')}
      </div>
      <h4>Agent bridge (MCP + CLI)</h4>
      <div class="card rows">
        ${row('Enable agent bridge', 'Let external agents and the command line drive this browser over a local MCP server.', sw('agentBridgeEnabled'))}
      </div>
      <div class="js-bridge"></div></section>
    <section class="set-sec" id="sec-developer"><h2><span class="sq" style="background:${GRAD.gray}">${icon('code')}</span>Developer</h2>
      <div class="x-engine warn dev-note">${icon('info')}<div><b>Developer tools let you inspect and test.</b><p>Only test systems you own or are authorized to test. Live page editing changes your view only — never the real site or other visitors.</p></div></div>
      <div class="card rows">
        ${row('Developer tools', 'A request &amp; network inspector, a capture proxy, local page editing and a non-destructive security scanner.', sw('devToolsEnabled'))}
        ${row('Developer &amp; Security workspace', 'Open the aster://devtools page.', '<button class="btn js-opendev" data-do="openDev">' + icon('code') + 'Open…</button>')}
      </div>
      <p class="sec-note">Stealth mode turns these on. Toggling this switches you to Custom.</p></section>
    <section class="set-sec" id="sec-about"><h2><span class="sq" style="background:${GRAD.accent}">${icon('info')}</span>About</h2>
      <div class="card"><div class="about-card"><img src="./logo.png" alt=""><div><b>Aster</b><div class="kv js-version">Version —</div><div class="r-desc">A calm, private, featherweight browser.</div></div><span class="spacer"></span><button class="btn" data-do="openAbout">About Aster</button></div></div>
      <div class="card rows">${row('Reset all settings', 'Restore every setting on this page to its default.', '<button class="btn danger" data-do="reset">Reset…</button>')}</div>
    </section>
    </div></div></div>`;

  const main = $('.set-main', el);
  let xcfg = null;
  let provData = null, provFilter = '', provExpanded = null, bridge = null;
  const activeProviderId = () => (S.settings && S.settings.activeProvider) || (provData && provData.active) || '';
  function sync() {
    const s = S.settings || {};
    for (const c of $$('[data-key]', el)) {
      const key = c.dataset.key, v = s[key];
      switch (c.dataset.type) {
        case 'bool': c.classList.toggle('on', !!v); c.setAttribute('aria-checked', String(!!v)); break;
        case 'seg': { const btns = $$('button', c); const i = Math.max(0, btns.findIndex((b) => b.dataset.v === String(v))); c.style.setProperty('--i', i); btns.forEach((b, j) => b.classList.toggle('on', j === i)); break; }
        case 'num': { const opts = Array.from(c.options); let best = opts[0]; for (const o of opts) if (Math.abs(+o.value - +v) < Math.abs(+best.value - +v)) best = o; c.value = best.value; break; }
        case 'str': c.value = v; break;
        case 'opts': for (const o of $$('[data-v]', c)) { const on = String(o.dataset.v).toLowerCase() === String(v).toLowerCase(); o.classList.toggle('on', on); const r = $('.radio', o); if (r) r.classList.toggle('on', on); } break;
      }
    }
    const dl = $('.js-dlinput', el);
    if (document.activeElement !== dl) dl.value = s.downloadsDir || '';
    $('.js-dldir', el).textContent = s.downloadsDir ? s.downloadsDir : 'Your system Downloads folder';
    const st = S.stats, mem = S.state.memory || {};
    const awake = mem.awakeTabs || 0, asleep = mem.sleepingTabs || 0, total = Math.max(1, awake + asleep);
    $('.js-awake', el).style.width = (awake / total * 100) + '%';
    $('.js-asleep', el).style.width = (asleep / total * 100) + '%';
    $('.js-awake-l', el).textContent = `${awake} awake`;
    $('.js-asleep-l', el).textContent = `${asleep} sleeping`;
    if (st) {
      $('.js-version', el).textContent = 'Version ' + (st.version || '—');
      $('.js-blocked', el).textContent = `Stops cross-site trackers and fingerprinting scripts. ${fmtNum(st.blockedTotal)} blocked so far · ${fmtNum(st.rules)} rules.`;
    }
    if (xcfg) {
      $('.js-xen', el).classList.toggle('on', !!xcfg.config.enabled);
      $('.js-xws', el).classList.toggle('on', !!xcfg.config.allowWebstoreInstall);
      $('.js-xcount', el).textContent = `${xcfg.items.length} installed` + (xcfg.needsRestart ? ' · restart needed' : '');
    }
    // mode preset + description
    const m = mode();
    const md = MODES.find((x) => x[0] === m);
    $('.js-modedesc', el).textContent = md ? md[2] : '';
    // gate feature sections by mode / flags
    for (const [secId, feat] of Object.entries(SECTION_GATE)) {
      const on = modeAllows(feat);
      const sec = $('#sec-' + secId, el); if (sec) sec.style.display = on ? '' : 'none';
      const nav = $(`[data-sec="${secId}"]`, el); if (nav) nav.style.display = on ? '' : 'none';
    }
    const dev = $('.js-opendev', el); if (dev) dev.classList.toggle('disabled', !(S.settings && S.settings.devToolsEnabled));
    // active provider name
    const ap = $('.js-activeprov', el);
    if (ap) { const p = provData && (provData.items || []).find((x) => x.id === activeProviderId()); ap.textContent = p ? p.name : (activeProviderId() || 'None selected'); }
  }
  function loadExt() { request('extensions').then((d) => { xcfg = d; sync(); }).catch(() => {}); }

  /* ---- AI providers ------------------------------------------------- */
  const PROV_STYLES = [['openai', 'OpenAI'], ['anthropic', 'Anthropic'], ['google', 'Google'], ['ollama', 'Ollama']];
  const styleLabel = (s) => (PROV_STYLES.find((x) => x[0] === s) || [s, s])[1];
  function provRowHTML(p) {
    const act = p.id === activeProviderId();
    const status = p.keyless ? '<span class="tag full">no key needed</span>'
      : p.configured ? '<span class="tag full">key saved</span>' : '<span class="tag partial">needs key</span>';
    const hue = hashHue(p.id || p.name || '');
    const open = provExpanded === p.id;
    const letter = esc((p.name || '?').charAt(0).toUpperCase());
    let cfg = '';
    if (open) {
      const models = p.models || [];
      const modelCtl = models.length
        ? `<select class="select js-pmodel">${['', ...models].map((mo) => `<option value="${esc(mo)}"${mo === (p.model || '') ? ' selected' : ''}>${esc(mo || 'Default model')}</option>`).join('')}</select>`
        : `<input class="field js-pmodel" placeholder="Model name" value="${esc(p.model || '')}" spellcheck="false">`;
      cfg = `<div class="prov-cfg"><div class="prov-cfg-inner">
          ${p.keyless ? '' : `<label class="pf"><span>${icon('key')}API key</span><span class="pf-row"><input type="password" class="field js-pkey" placeholder="${p.configured ? '•••••••• saved — type to replace' : (p.keyHint ? 'e.g. ' + esc(p.keyHint) : 'Paste API key')}" spellcheck="false" autocomplete="off"><button class="btn sm" data-pact="savekey">Save</button></span></label>`}
          <label class="pf"><span>Endpoint</span><input type="text" class="field js-pep" placeholder="${esc(p.baseUrl || '')}" value="${esc(p.endpoint || '')}" spellcheck="false"></label>
          <label class="pf"><span>Model</span>${modelCtl}</label>
          <div class="prov-cfg-act">
            <span class="switch js-pen${p.enabled ? ' on' : ''}" data-pact="toggle" role="switch" tabindex="0" aria-checked="${!!p.enabled}"></span><span class="pf-enlbl">Enabled</span>
            <span class="spacer"></span>
            <button class="btn sm" data-pact="test">${icon('bolt')}Test</button>
            ${p.custom ? `<button class="btn sm danger" data-pact="remove">Remove</button>` : ''}
          </div></div></div>`;
    }
    return `<div class="prov${act ? ' active' : ''}${p.enabled ? '' : ' off'}${open ? ' open' : ''}" data-pid="${esc(p.id)}">
        <div class="prov-top">
          <button class="prov-pick" data-pact="pick" title="Use this provider" aria-label="Use ${esc(p.name)}"><span class="radio${act ? ' on' : ''}"></span></button>
          <span class="prov-ico" style="--h:${hue}">${letter}</span>
          <button class="prov-main" data-pact="expand">
            <div class="prov-name">${esc(p.name)}<span class="tag src">${esc(styleLabel(p.apiStyle))}</span>${p.custom ? '<span class="tag src">custom</span>' : ''}${status}</div>
            <div class="prov-sub">${esc(p.baseUrl || '')}${p.model ? ' · ' + esc(p.model) : ''}</div>
          </button>
          <button class="prov-exp" data-pact="expand" title="Configure"><svg class="ic"><use href="#i-chev-down"/></svg></button>
        </div>${cfg}</div>`;
  }
  function renderProviders() {
    const wrap = $('.js-providers', el); if (!wrap) return;
    if (!provData) { wrap.innerHTML = `<div class="prov-empty">Loading providers…</div>`; return; }
    const items = provData.items || [];
    const q = provFilter.trim().toLowerCase();
    const filtered = q ? items.filter((p) => (p.name || '').toLowerCase().includes(q) || (p.id || '').toLowerCase().includes(q) || (p.apiStyle || '').toLowerCase().includes(q)) : items;
    const shown = filtered.slice(0, 60);
    const activeP = items.find((p) => p.id === activeProviderId());
    wrap.innerHTML = `
      <div class="prov-bar">
        <div class="ip-search" style="max-width:none;margin:0;flex:1">${icon('search')}<input class="field js-provsearch" type="search" placeholder="Search ${fmtNum(items.length)} providers" spellcheck="false" value="${esc(provFilter)}"></div>
      </div>
      <div class="prov-active-line">${activeP ? `Active · <b>${esc(activeP.name)}</b>` : 'No active provider selected'}</div>
      <div class="card prov-list">${shown.map(provRowHTML).join('') || `<div class="prov-empty">No providers match “${esc(provFilter)}”.</div>`}</div>
      ${filtered.length > shown.length ? `<p class="sec-note">Showing ${shown.length} of ${fmtNum(filtered.length)}. Keep typing to narrow it down.</p>` : ''}
      <details class="prov-add card"${provData._addOpen ? ' open' : ''}><summary>Add a custom provider</summary>
        <div class="prov-add-form">
          <label class="pf"><span>Name</span><input class="field js-a-name" placeholder="My gateway" spellcheck="false"></label>
          <label class="pf"><span>ID</span><input class="field js-a-id" placeholder="my-gateway" spellcheck="false"></label>
          <label class="pf"><span>API style</span><select class="select js-a-style">${PROV_STYLES.map(([v, l]) => `<option value="${v}">${l}</option>`).join('')}</select></label>
          <label class="pf"><span>Base URL</span><input class="field js-a-base" placeholder="https://api.example.com/v1" spellcheck="false"></label>
          <label class="pf"><span>Models</span><input class="field js-a-models" placeholder="model-a, model-b" spellcheck="false"></label>
          <label class="pf"><span>Env var</span><input class="field js-a-env" placeholder="MY_API_KEY" spellcheck="false"></label>
          <label class="pf pf-inline"><span class="switch js-a-keyless" data-pact="akeyless" role="switch" tabindex="0"></span><span>No API key required</span></label>
          <label class="pf"><span>API key</span><input type="password" class="field js-a-key" placeholder="Optional — stored by the core" spellcheck="false" autocomplete="off"></label>
          <div class="prov-add-act"><button class="btn primary" data-pact="add">${icon('plus')}Add provider</button></div>
        </div>
      </details>`;
  }
  function provConfig(id, patch) { send('setProviderConfig', Object.assign({ id }, patch)); }
  function loadProviders() { request('providers').then((d) => { provData = d || { items: [] }; renderProviders(); sync(); }).catch(() => { provData = { items: [] }; renderProviders(); }); }

  /* ---- agent bridge ------------------------------------------------- */
  function renderBridge() {
    const box = $('.js-bridge', el); if (!box) return;
    const on = !!(S.settings && S.settings.agentBridgeEnabled);
    if (!on) { box.innerHTML = `<div class="bridge-off card">The agent bridge is off. Turn it on to expose a local MCP server for external agents and the CLI.</div>`; return; }
    if (!bridge) { box.innerHTML = `<div class="bridge-off card">Starting the bridge…</div>`; return; }
    const tools = bridge.tools || [];
    box.innerHTML = `<div class="card bridge-card">
        <div class="bridge-row"><span class="bridge-dot${bridge.running ? ' on' : ''}"></span><b>${bridge.running ? 'Bridge running' : 'Bridge stopped'}</b><span class="spacer"></span><span class="bridge-port">port ${esc(bridge.port)}</span></div>
        <div class="bridge-urls">
          ${bridge.mcpUrl ? `<div class="bridge-u"><span>MCP URL</span><code>${esc(bridge.mcpUrl)}</code><button class="icon-btn sm" data-bcopy="${esc(bridge.mcpUrl)}" title="Copy">${icon('copy')}</button></div>` : ''}
          ${bridge.rpcUrl ? `<div class="bridge-u"><span>RPC URL</span><code>${esc(bridge.rpcUrl)}</code><button class="icon-btn sm" data-bcopy="${esc(bridge.rpcUrl)}" title="Copy">${icon('copy')}</button></div>` : ''}
          ${bridge.token ? `<div class="bridge-u"><span>Token</span><code class="js-token" data-full="${esc(bridge.token)}">${esc(maskToken(bridge.token))}</code><button class="icon-btn sm" data-btoggle="1" title="Show / hide">${icon('key')}</button><button class="icon-btn sm" data-bcopy="${esc(bridge.token)}" title="Copy">${icon('copy')}</button></div>` : ''}
        </div>
        <div class="bridge-act"><button class="btn" data-bmcp="1">${icon('link')}Copy MCP config</button></div>
        ${tools.length ? `<div class="bridge-tools"><h5>${tools.length} tool${tools.length === 1 ? '' : 's'} exposed</h5>${tools.map((t) => `<div class="bt"><code>${esc(t.name)}</code><span>${esc(t.description || '')}</span></div>`).join('')}</div>` : ''}
      </div>`;
  }
  function loadBridge() {
    if (!(S.settings && S.settings.agentBridgeEnabled)) { bridge = null; renderBridge(); return; }
    request('bridgeInfo').then((d) => { bridge = d; renderBridge(); }).catch(() => { bridge = null; renderBridge(); });
  }

  sync(); refreshStats().then(sync); loadExt(); loadProviders(); loadBridge();

  function setX(patch) {
    if (!xcfg) return;
    xcfg.config = Object.assign({}, xcfg.config, patch);
    send('setExtensionConfig', { config: xcfg.config }); sync();
  }
  function toggleSwitch(c) {
    if (c.classList.contains('js-xen')) return setX({ enabled: !xcfg.config.enabled });
    if (c.classList.contains('js-xws')) return setX({ allowWebstoreInstall: !xcfg.config.allowWebstoreInstall });
    const key = c.dataset.key; if (!key) return;
    setSetting(key, !(S.settings && S.settings[key]));
  }
  el.addEventListener('click', async (e) => {
    const nav = e.target.closest('[data-sec]');
    if (nav) return goto(nav.dataset.sec);
    const swc = e.target.closest('.switch');
    if (swc) return toggleSwitch(swc);
    const opt = e.target.closest('[data-v]');
    if (opt) {
      const holder = opt.closest('[data-key]');
      if (holder) { setSetting(holder.dataset.key, opt.dataset.v); return; }
    }
    const act = e.target.closest('[data-do]');
    if (!act) return;
    switch (act.dataset.do) {
      case 'clearHistory': return clearHistoryFlow();
      case 'clearData': return clearDataFlow();
      case 'sleepNow': return sleepBackgroundTabs();
      case 'dlDefault': $('.js-dlinput', el).value = ''; return setSetting('downloadsDir', null);
      case 'openDownloads': return openInternal('downloads');
      case 'openExtensions': return openInternal('extensions');
      case 'openProviders': return goto('providers');
      case 'openDev': return runAction('openDevtools');
      case 'openAbout': return openInternal('about');
      case 'reset':
        if (await confirmDialog({ title: 'Reset all settings?', text: 'Your history, bookmarks and tabs are kept. Only preferences go back to their defaults.', ok: 'Reset', danger: true, icon: 'reload' })) { send('resetSettings'); toast('Settings reset', 'success'); }
    }
  });
  el.addEventListener('keydown', (e) => {
    const swc = e.target.closest('.switch');
    if (swc && (e.key === ' ' || e.key === 'Enter')) { e.preventDefault(); toggleSwitch(swc); }
  });
  el.addEventListener('change', (e) => {
    const c = e.target.closest('select[data-key]');
    if (c) setSetting(c.dataset.key, c.dataset.type === 'num' ? +c.value : c.value);
    if (e.target.classList.contains('js-dlinput')) setSetting('downloadsDir', e.target.value.trim() || null);
  });
  $('.js-dlinput', el).addEventListener('keydown', (e) => { if (e.key === 'Enter') e.target.blur(); });

  /* ---- providers + bridge interactions (scoped to their containers) ---- */
  const provItem = (pid) => provData && (provData.items || []).find((x) => x.id === pid);
  el.addEventListener('input', (e) => {
    if (e.target.classList.contains('js-provsearch')) {
      provFilter = e.target.value; renderProviders();
      const s = $('.js-provsearch', el); if (s) { s.focus(); const v = s.value; s.value = ''; s.value = v; }
    }
  });
  el.addEventListener('toggle', (e) => { if (e.target.classList.contains('prov-add') && provData) provData._addOpen = e.target.open; }, true);
  el.addEventListener('change', (e) => {
    const prov = e.target.closest('.prov'); if (!prov) return;
    const pid = prov.dataset.pid; const p = provItem(pid); if (!p) return;
    if (e.target.classList.contains('js-pmodel')) { p.model = e.target.value; provConfig(pid, { model: e.target.value }); }
    else if (e.target.classList.contains('js-pep')) { p.endpoint = e.target.value.trim(); provConfig(pid, { endpoint: e.target.value.trim() }); }
  });
  async function provClick(e) {
    const bcopy = e.target.closest('[data-bcopy]'); if (bcopy) { copyText(bcopy.dataset.bcopy); return; }
    if (e.target.closest('[data-btoggle]')) { const c = $('.js-token', el); if (c) { const show = c.textContent.indexOf('•') >= 0; c.textContent = show ? c.dataset.full : maskToken(c.dataset.full); } return; }
    if (e.target.closest('[data-bmcp]')) {
      const snippet = JSON.stringify({ mcpServers: { aster: { url: bridge && bridge.mcpUrl, headers: bridge && bridge.token ? { Authorization: 'Bearer ' + bridge.token } : undefined } } }, null, 2);
      copyText(snippet); toast('MCP config copied', 'success'); return;
    }
    const act = e.target.closest('[data-pact]'); if (!act || !$('.js-providers', el).contains(act)) return;
    const pact = act.dataset.pact;
    if (pact === 'akeyless') { act.classList.toggle('on'); return; }
    if (pact === 'add') return provAdd();
    const prov = act.closest('.prov'); if (!prov) return;
    const pid = prov.dataset.pid; const p = provItem(pid); if (!p) return;
    switch (pact) {
      case 'pick': setSetting('activeProvider', pid); renderProviders(); sync(); break;
      case 'expand': provExpanded = provExpanded === pid ? null : pid; renderProviders(); break;
      case 'toggle': p.enabled = !p.enabled; provConfig(pid, { enabled: p.enabled }); renderProviders(); break;
      case 'savekey': {
        const inp = $('.js-pkey', prov); const v = inp ? inp.value.trim() : '';
        if (!v) { if (inp) inp.focus(); return; }
        provConfig(pid, { apiKey: v }); p.configured = true; if (inp) inp.value = ''; renderProviders();
        break;
      }
      case 'test': send('testProvider', { id: pid }); toast('Testing ' + p.name + '…'); break;
      case 'remove':
        if (await confirmDialog({ title: `Remove “${p.name}”?`, text: 'This custom provider and its stored key are deleted.', ok: 'Remove', danger: true, icon: 'sparkle' })) {
          send('removeProvider', { id: pid });
          if (provData) provData.items = provData.items.filter((x) => x.id !== pid);
          provExpanded = null; renderProviders();
        }
        break;
    }
  }
  function provAdd() {
    const v = (c) => { const n = $(c, el); return n ? n.value.trim() : ''; };
    const id = v('.js-a-id') || v('.js-a-name').toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');
    const name = v('.js-a-name');
    if (!name || !id) { toast('Give the provider a name and ID', 'error'); return; }
    const keyless = $('.js-a-keyless', el).classList.contains('on');
    const apiKey = v('.js-a-key');
    const def = { id, name, apiStyle: v('.js-a-style') || 'openai', baseUrl: v('.js-a-base'), models: v('.js-a-models').split(',').map((s) => s.trim()).filter(Boolean), envKey: v('.js-a-env'), keyless };
    send('addProvider', { def, config: { enabled: true, apiKey: apiKey || undefined, endpoint: undefined, model: def.models[0] } });
    toast('Adding ' + name + '…');
    setTimeout(loadProviders, 400);
  }
  el.addEventListener('click', provClick);
  el.addEventListener('keydown', (e) => {
    if ((e.key === ' ' || e.key === 'Enter') && e.target.closest('.js-providers [data-pact]')) {
      const t = e.target.closest('[data-pact]');
      if (t && (t.classList.contains('switch') || t.dataset.pact === 'akeyless')) { e.preventDefault(); provClick({ target: t, closest: () => t }); }
    }
  });
  // scroll spy
  const secs = $$('.set-sec', el);
  const spy = () => {
    let cur = secs[0].id;
    for (const s of secs) if (s.offsetTop - main.scrollTop < 120) cur = s.id;
    $$('[data-sec]', el).forEach((b) => b.classList.toggle('on', 'sec-' + b.dataset.sec === cur));
  };
  main.addEventListener('scroll', spy, { passive: true });
  spy();
  function goto(id, instant) {
    const sec = $('#sec-' + id, el); if (!sec) return;
    main.scrollTo({ top: sec.offsetTop - 18, behavior: instant || prefersReducedMotion() ? 'auto' : 'smooth' });
    $$('[data-sec]', el).forEach((b) => b.classList.toggle('on', b.dataset.sec === id));
  }
  function onSet(prev) {
    sync();
    renderProviders();
    if (!prev || prev.agentBridgeEnabled !== (S.settings && S.settings.agentBridgeEnabled)) loadBridge();
    else renderBridge();
  }
  return { goto, onSettings: onSet, onTab: sync, refresh: () => { sync(); loadProviders(); loadBridge(); }, onToast: () => { loadProviders(); } };
}

/* ----------------------------------------------------------- history */
function pageHistory(el) {
  el.innerHTML = `<div class="ip"><div class="ip-wrap">${pageHeader('clock', GRAD.blue, 'History', '<span class="js-count">Loading…</span>',
    `<div class="ip-search">${icon('search')}<input class="field" type="search" placeholder="Search history" spellcheck="false"></div><button class="btn danger" data-do="clear">Clear History…</button>`)}
    <div class="js-list"></div></div></div>`;
  const list = $('.js-list', el), input = $('input', el);
  let entries = [];
  const draw = () => {
    if (!entries.length) {
      list.innerHTML = `<div class="empty-state">${icon('clock')}<h3>${input.value ? 'No matching pages' : 'Your history is empty'}</h3><p>${input.value ? 'Try a different search.' : 'Pages you visit will show up here.'}</p></div>`;
    } else {
      let html = '', lastDay = '';
      for (const e of entries) {
        const day = dayLabel(e.lastVisit);
        if (day !== lastDay) { if (lastDay) html += '</div></div>'; html += `<div class="day"><h3>${esc(day)}</h3><div class="card" style="padding:4px">`; lastDay = day; }
        html += `<div class="hrow" data-url="${esc(e.url)}"><span class="time">${esc(fmtTime(e.lastVisit))}</span>${favHTML(e.url, null, e.title)}` +
          `<span class="h-title">${highlight(e.title || e.url, input.value)}</span><span class="h-host">${esc(hostOf(e.url))}</span>` +
          `<button class="icon-btn sm h-x" data-rm="1" title="Remove from history">${icon('x')}</button></div>`;
      }
      list.innerHTML = html + '</div></div>';
    }
    $('.js-count', el).textContent = entries.length ? `${fmtNum(entries.length)} page${entries.length === 1 ? '' : 's'}${input.value ? ' found' : ''}` : 'Nothing yet';
  };
  const load = () => request('history', { query: input.value.trim(), limit: 1000 })
    .then((d) => { entries = (d || []).slice().sort((a, b) => b.lastVisit - a.lastVisit); draw(); }).catch(() => { entries = []; draw(); });
  input.addEventListener('input', debounce(load, 120));
  load();
  const click = (e) => {
    if (e.target.closest('[data-do="clear"]')) return clearHistoryFlow();
    const r = e.target.closest('.hrow'); if (!r) return;
    if (e.target.closest('[data-rm]')) {
      const url = r.dataset.url;
      send('removeHistory', { url });
      r.classList.add('gone');
      setTimeout(() => { entries = entries.filter((x) => x.url !== url); draw(); }, 220);
      return;
    }
    openFromPage(r.dataset.url, e);
  };
  el.addEventListener('click', click); el.addEventListener('auxclick', click);
  return { refresh: load };
}

/* --------------------------------------------------------- bookmarks */
function pageBookmarks(el) {
  let view = 'grid';
  try { view = localStorage.getItem('aster.bmView') || 'grid'; } catch { /* storage unavailable */ }
  el.innerHTML = `<div class="ip"><div class="ip-wrap">${pageHeader('star', GRAD.yellow, 'Bookmarks', '<span class="js-count">Loading…</span>',
    `<div class="ip-search">${icon('search')}<input class="field" type="search" placeholder="Search bookmarks" spellcheck="false"></div>` +
    `<div class="seg js-view" style="--n:2;--i:${view === 'list' ? 1 : 0};min-width:0"><i class="seg-thumb"></i><button data-view="grid" title="Grid">${icon('grid')}</button><button data-view="list" title="List">${icon('list')}</button></div>`)}
    <div class="js-list"></div></div></div>`;
  const list = $('.js-list', el), input = $('input', el);
  let all = [];
  const draw = () => {
    const q = input.value.trim().toLowerCase();
    const items = all.filter((b) => !q || (b.title || '').toLowerCase().includes(q) || b.url.toLowerCase().includes(q));
    $('.js-count', el).textContent = `${fmtNum(all.length)} bookmark${all.length === 1 ? '' : 's'}`;
    $$('.js-view button', el).forEach((b) => b.classList.toggle('on', b.dataset.view === view));
    if (!items.length) {
      list.innerHTML = `<div class="empty-state">${icon('star')}<h3>${q ? 'No matching bookmarks' : 'No bookmarks yet'}</h3><p>${q ? 'Try a different search.' : `Press ${MOD()} D on any page to save it here.`}</p></div>`;
      return;
    }
    list.className = 'js-list ' + (view === 'list' ? 'bm-list card' : 'bm-grid');
    list.innerHTML = items.map((b) => `<div class="bm" data-url="${esc(b.url)}" data-id="${b.id}" style="--h:${hashHue(hostOf(b.url))}" title="${esc(b.url)}">` +
      `<div class="bm-art">${favHTML(b.url, null, b.title)}</div><div class="bm-meta"><div class="bm-title">${highlight(b.title || hostOf(b.url), q)}</div><div class="bm-host">${esc(hostOf(b.url))}${b.folder ? ' · ' + esc(b.folder) : ''}</div></div>` +
      `<button class="bm-x" data-rm="1" title="Remove bookmark">${icon('x')}</button></div>`).join('');
  };
  const load = () => request('bookmarks').then((d) => { all = (d || []).slice().sort((a, b) => (b.created || 0) - (a.created || 0)); draw(); }).catch(() => draw());
  input.addEventListener('input', draw);
  load();
  const click = (e) => {
    const v = e.target.closest('[data-view]');
    if (v) { view = v.dataset.view; try { localStorage.setItem('aster.bmView', view); } catch { /* ignore */ } $('.js-view', el).style.setProperty('--i', view === 'list' ? 1 : 0); draw(); return; }
    const b = e.target.closest('.bm'); if (!b) return;
    if (e.target.closest('[data-rm]')) {
      const id = +b.dataset.id;
      send('removeBookmark', { id }); S.bookmarked.set(b.dataset.url, false); renderChrome();
      b.classList.add('gone');
      setTimeout(() => { all = all.filter((x) => x.id !== id); draw(); }, 220);
      return;
    }
    openFromPage(b.dataset.url, e);
  };
  el.addEventListener('click', click); el.addEventListener('auxclick', click);
  return { refresh: load };
}

/* --------------------------------------------------------- downloads */
const FILE_COLORS = {
  pdf: ['#FF6B5E', '#E0362A'], zip: ['#B0A08A', '#8A7A62'], dmg: ['#A0A8B8', '#6F7787'], exe: ['#6CB6FF', '#2F7FE0'], msi: ['#6CB6FF', '#2F7FE0'],
  png: ['#5FD3A0', '#1FA86A'], jpg: ['#5FD3A0', '#1FA86A'], jpeg: ['#5FD3A0', '#1FA86A'], gif: ['#5FD3A0', '#1FA86A'], svg: ['#FFB547', '#FF8A00'],
  mp4: ['#C77DFF', '#8E3FD9'], mov: ['#C77DFF', '#8E3FD9'], mp3: ['#FF7EB3', '#E0457F'], doc: ['#5B9BFF', '#2D62D8'], docx: ['#5B9BFF', '#2D62D8'],
  xls: ['#4CD07D', '#1E9A4C'], xlsx: ['#4CD07D', '#1E9A4C'], csv: ['#4CD07D', '#1E9A4C'], txt: ['#A9A9B1', '#75757D'],
};
function pageDownloads(el) {
  el.innerHTML = `<div class="ip"><div class="ip-wrap">${pageHeader('download', GRAD.blue, 'Downloads', '<span class="js-count">Loading…</span>', '<span class="spacer"></span><button class="btn" data-do="clear">Clear List</button>')}<div class="js-list"></div></div></div>`;
  const list = $('.js-list', el);
  let items = [];
  const draw = () => {
    const merged = new Map(items.map((d) => [d.id, d]));
    for (const d of S.downloads.values()) merged.set(d.id, Object.assign({}, merged.get(d.id), d));
    const all = Array.from(merged.values()).sort((a, b) => (b.started || 0) - (a.started || 0));
    const busy = all.filter((d) => d.state === 'in_progress').length;
    $('.js-count', el).textContent = all.length ? `${all.length} file${all.length === 1 ? '' : 's'}${busy ? ` · ${busy} in progress` : ''}` : 'Nothing downloaded yet';
    if (!all.length) { list.className = 'js-list'; list.innerHTML = `<div class="empty-state">${icon('download')}<h3>No downloads</h3><p>Files you download will appear here.</p></div>`; return; }
    list.className = 'js-list card';
    list.innerHTML = all.map((d) => {
      const name = d.fileName || (d.path || '').split(/[\\/]/).pop() || 'download';
      const ext = (name.split('.').pop() || '').toLowerCase().slice(0, 4);
      const [c1, c2] = FILE_COLORS[ext] || ['#A9A9B1', '#75757D'];
      const st = d.state === 'completed' ? '<span class="st-done">Completed</span>' : d.state === 'failed' ? '<span class="st-failed">Failed</span>' : '<span>Downloading…</span>';
      const meta = [d.sizeBytes != null ? esc(fmtBytes(d.sizeBytes)) : '', esc(hostOf(d.url)), st, d.started ? esc(dayLabel(d.started) + ', ' + fmtTime(d.started)) : ''].filter(Boolean).join(' · ');
      return `<div class="dl" data-id="${d.id}"><span class="ficon" style="--c1:${c1};--c2:${c2}">${esc(ext.toUpperCase())}</span>` +
        `<div class="d-txt"><div class="d-name" title="${esc(d.path)}">${esc(name)}</div><div class="d-meta">${meta}</div>${d.state === 'in_progress' ? '<div class="d-prog"><i></i></div>' : ''}</div>` +
        `<div class="d-act">${d.state === 'completed' ? `<button class="btn sm" data-do="open">Open</button><button class="btn sm" data-do="folder" title="Show in folder">${icon('folder')}</button>` : ''}` +
        `${d.state === 'failed' ? `<button class="btn sm" data-do="retry">Retry</button>` : ''}</div></div>`;
    }).join('');
  };
  const load = () => request('downloads').then((d) => { items = d || []; draw(); }).catch(() => draw());
  load();
  el.addEventListener('click', (e) => {
    const b = e.target.closest('[data-do]'); if (!b) return;
    if (b.dataset.do === 'clear') { send('clearDownloads'); items = []; S.downloads.clear(); draw(); renderChrome(); return; }
    const id = +b.closest('.dl').dataset.id;
    if (b.dataset.do === 'open') send('openDownload', { id });
    if (b.dataset.do === 'folder') send('showDownloadInFolder', { id });
    if (b.dataset.do === 'retry') { const d = items.find((x) => x.id === id) || S.downloads.get(id); if (d) send('newTab', { url: d.url, background: true }); }
  });
  return { refresh: load, onDownload: draw };
}

/* -------------------------------------------------------- extensions */
const STORE_ID = /^[a-p]{32}$/;
function parseStoreInput(s) {
  s = s.trim();
  if (STORE_ID.test(s)) return s;
  const m = s.match(/(?:chromewebstore\.google\.com|chrome\.google\.com\/webstore)\/detail\/(?:[^/]+\/)?([a-p]{32})/);
  return m ? m[1] : null;
}
function pageExtensions(el) {
  el.innerHTML = `<div class="ip"><div class="ip-wrap">${pageHeader('puzzle', GRAD.green, 'Extensions', '<span class="js-count">Loading…</span>',
    `<span class="spacer"></span><span class="switch js-master" role="switch" tabindex="0" title="Enable extensions"></span>`)}
    <div class="js-restart"></div><div class="js-engine"></div>
    <div class="card" style="margin-bottom:18px"><div class="x-install">
      <button class="btn primary" data-do="folder">${icon('folder')}Load Unpacked Folder…</button>
      <button class="btn" data-do="crx">${icon('file')}Install .crx File…</button>
      <div class="store"><input class="field js-store" placeholder="Chrome Web Store link or 32-letter extension ID" spellcheck="false"><button class="btn" data-do="store">${icon('store')}Install from Web Store</button></div>
      <div class="sec-note js-storenote" style="margin:2px 2px 0"></div>
    </div></div>
    <div class="js-list"></div></div></div>`;
  let data = null;
  const draw = () => {
    if (!data) return;
    const { config, items, needsRestart, engineSupport } = data;
    $('.js-count', el).textContent = `${items.length} installed · ${items.filter((x) => x.enabled).length} enabled`;
    $('.js-master', el).classList.toggle('on', !!config.enabled);
    $('.js-restart', el).innerHTML = needsRestart ? `<div class="x-banner">${icon('reload')}<div><b>Restart to apply changes</b><span>Extensions are loaded when Aster starts. Your tabs will be restored.</span></div><button class="btn" data-do="restart">Restart Aster</button></div>` : '';
    const ok = engineSupport && engineSupport.extensions;
    $('.js-engine', el).innerHTML = `<div class="x-engine ${ok ? 'ok' : 'warn'}">${icon(ok ? 'shield' : 'info')}<div><b>${ok ? 'This engine can run Chrome extensions' : 'Extensions are limited on this platform'}</b><p>${esc((engineSupport && engineSupport.notes) || '')}</p></div></div>`;
    const ws = config.allowWebstoreInstall !== false;
    $('.js-store', el).disabled = !ws; $('[data-do="store"]', el).disabled = !ws;
    $('.js-storenote', el).textContent = ws ? 'Paste a link like chromewebstore.google.com/detail/…/<id>, or just the ID.' : 'Installing from the Chrome Web Store is turned off in Settings.';
    const list = $('.js-list', el);
    if (!items.length) { list.className = 'js-list'; list.innerHTML = `<div class="empty-state">${icon('puzzle')}<h3>No extensions yet</h3><p>Load an unpacked folder, a .crx file, or install from the Chrome Web Store.</p></div>`; return; }
    list.className = 'js-list card';
    list.innerHTML = items.map((x) => {
      const c = x.compatibility || { level: 'partial', notes: [] };
      const perms = x.permissions || [];
      return `<div class="x-item${x.enabled ? '' : ' disabled'}" data-id="${esc(x.id)}"><span class="x-icon">${x.icon ? `<img src="${esc(x.icon)}" alt="">` : icon('puzzle')}</span>` +
        `<div class="x-main"><div class="x-name"><b>${esc(x.name)}</b><span class="x-ver">${esc(x.version)}</span>` +
        `<span class="tag ${esc(c.level)}">${c.level === 'full' ? 'Fully supported' : c.level === 'partial' ? 'Partial' : 'Unsupported'}</span>` +
        `<span class="tag src">MV${esc(x.manifestVersion)}</span><span class="tag src">${esc(x.source === 'webstore' ? 'Web Store' : x.source === 'crx' ? 'CRX' : 'Unpacked')}</span></div>` +
        `<div class="x-desc">${esc(x.description)}</div>` +
        (c.notes && c.notes.length ? `<ul class="x-notes">${c.notes.map((n) => `<li>${esc(n)}</li>`).join('')}</ul>` : '') +
        (perms.length ? `<div class="x-perms">${perms.slice(0, 8).map((p) => `<span>${esc(p)}</span>`).join('')}${perms.length > 8 ? `<span>+${perms.length - 8}</span>` : ''}</div>` : '') +
        `</div><div class="x-side"><span class="switch${x.enabled ? ' on' : ''}" role="switch" tabindex="0" data-toggle="1" aria-checked="${x.enabled}"></span><button class="btn sm danger" data-do="remove">Remove</button></div></div>`;
    }).join('');
  };
  const load = () => request('extensions').then((d) => { data = d; draw(); }).catch((e) => {
    $('.js-count', el).textContent = 'Couldn’t load extensions';
    console.warn(e);
  });
  const later = () => { setTimeout(load, 500); setTimeout(load, 2000); };
  load();
  el.addEventListener('click', async (e) => {
    const swEl = e.target.closest('.switch');
    if (swEl && data) {
      if (swEl.classList.contains('js-master')) { data.config = Object.assign({}, data.config, { enabled: !data.config.enabled }); send('setExtensionConfig', { config: data.config }); draw(); later(); return; }
      const id = swEl.closest('.x-item').dataset.id; const x = data.items.find((i) => i.id === id);
      if (x) { x.enabled = !x.enabled; send('toggleExtension', { id, enabled: x.enabled }); draw(); later(); }
      return;
    }
    const b = e.target.closest('[data-do]'); if (!b) return;
    switch (b.dataset.do) {
      case 'folder': send('installExtensionFolder', {}); later(); break;
      case 'crx': send('installExtensionCrx', {}); later(); break;
      case 'store': {
        const inp = $('.js-store', el); const raw = inp.value.trim();
        if (!raw) { inp.focus(); return; }
        if (!parseStoreInput(raw)) { toast('That doesn’t look like a Web Store link or extension ID', 'error'); inp.focus(); return; }
        send('installFromWebStore', { input: raw }); inp.value = ''; toast('Installing from the Chrome Web Store…'); later(); break;
      }
      case 'restart': send('restartBrowser'); break;
      case 'remove': {
        const id = b.closest('.x-item').dataset.id; const x = data && data.items.find((i) => i.id === id);
        if (await confirmDialog({ title: `Remove “${x ? x.name : 'extension'}”?`, text: 'Its files and settings are deleted from this profile.', ok: 'Remove', danger: true, icon: 'puzzle' })) {
          send('removeExtension', { id }); if (data) data.items = data.items.filter((i) => i.id !== id); draw(); later();
        }
      }
    }
  });
  el.addEventListener('keydown', (e) => {
    if (e.target.classList.contains('js-store') && e.key === 'Enter') $('[data-do="store"]', el).click();
    if (e.target.classList.contains('switch') && (e.key === ' ' || e.key === 'Enter')) { e.preventDefault(); e.target.click(); }
  });
  return { refresh: load, onToast: later };
}

/* ------------------------------------------------------------- about */
function pageAbout(el) {
  el.innerHTML = `<div class="about ip"><div class="glow"></div><img class="logo" src="./logo.png" alt="Aster">
    <h1>Aster</h1><div class="ver js-ver">Version —</div>
    <p class="tagline">A calm, private, featherweight browser. Tabs that sleep, trackers that don’t follow, and nothing in your way.</p>
    <div class="credits"><b>Engine</b><span class="js-engine">System WebView (WebView2 · WebKit)</span><b>Windowing</b><span>tao</span><b>Web views</b><span>wry</span><b>Built with</b><span>Rust, and a lot of care</span><b>Typeface</b><span>Your system’s own</span></div>
    <div class="links"><button class="btn" data-go="settings">Settings</button><button class="btn" data-go="extensions">Extensions</button></div></div>`;
  refreshStats().then((st) => { if (st && st.version) $('.js-ver', el).textContent = 'Version ' + st.version; });
  el.addEventListener('click', (e) => { const b = e.target.closest('[data-go]'); if (b) openInternal(b.dataset.go); });
  return {};
}
/* ------------------------------------------------- developer / security */
const SEVERITY = { high: 'unsupported', critical: 'unsupported', medium: 'partial', warning: 'partial', low: 'full', info: 'src', ok: 'full' };
function pageDevtools(el) {
  if (!(S.settings && S.settings.devToolsEnabled) && mode() !== 'stealth') {
    el.innerHTML = `<div class="ip"><div class="ip-wrap">${pageHeader('code', GRAD.gray, 'Developer Tools', 'Turn these on to use them')}
      <div class="empty-state">${icon('code')}<h3>Developer tools are off</h3><p>Enable them in Settings, or switch to Stealth mode.</p>
      <div style="margin-top:14px"><button class="btn primary" data-do="enable">${icon('code')}Enable Developer Tools</button></div></div></div></div>`;
    el.addEventListener('click', (e) => { if (e.target.closest('[data-do="enable"]')) { setSetting('devToolsEnabled', true); setTimeout(() => Page.reload(), 60); } });
    return {};
  }
  let dtab = (el._dt) || 'inspector';
  el.innerHTML = `<div class="ip dt"><div class="ip-wrap">
    ${pageHeader('code', GRAD.gray, 'Developer Tools', '<span>Inspect, capture and test — honestly and locally</span>')}
    <div class="x-engine warn dt-warn">${icon('info')}<div><b>Only test systems you own or are authorized to test.</b><p>These tools are for your own sites and systems. Live page editing changes only your view of a page — never the real site or anyone else’s.</p></div></div>
    <div class="seg dt-tabs" style="--n:3;--i:0"><i class="seg-thumb"></i>
      <button data-dt="inspector">${icon('globe')}Network</button>
      <button data-dt="live">${icon('pencil')}Live edit</button>
      <button data-dt="scan">${icon('bug')}Scanner</button></div>
    <div class="dt-panel" data-panel="inspector">
      <div class="card rows">
        ${row('Capture proxy', 'Route this profile through a loopback proxy and record every request.', sw('proxyEnabled'))}
      </div>
      <div class="dt-flows-head"><span class="js-flowcount">No requests captured</span><span class="spacer"></span><button class="btn sm" data-do="clearFlows">Clear</button></div>
      <div class="card js-flows"><div class="empty-state" style="padding:40px 20px">${icon('globe')}<h3>No requests yet</h3><p>Turn the proxy on, then browse. Captured requests appear here.</p></div></div>
    </div>
    <div class="dt-panel" data-panel="live" hidden>
      <div class="card rows">
        ${row('Edit this page locally', 'Make the current page editable, like “Edit as HTML”. Your changes stay in this view only.', '<span class="switch js-live" role="switch" tabindex="0"></span>')}
      </div>
      <div class="dt-livechip js-livechip" hidden>${icon('pencil')}<span>Editing this page locally — changes are not saved and never leave your browser.</span></div>
      <p class="sec-note">Live edit targets the web page in your active tab. It never modifies the server or what other visitors see.</p>
    </div>
    <div class="dt-panel" data-panel="scan" hidden>
      <div class="card scan-card">
        <label class="pf"><span>Target</span><input class="field js-scan-target" placeholder="https://your-own-site.example" spellcheck="false"></label>
        <label class="pf"><span>Paths</span><input class="field js-scan-paths" placeholder="Optional, comma-separated: /, /login, /api" spellcheck="false"></label>
        <label class="scan-auth"><span class="switch js-scan-auth" role="switch" tabindex="0" aria-checked="false"></span>
          <span><b>I am authorized to test this target.</b><br><span class="sec-note" style="margin:0">Required. Run this only against systems you own or have explicit permission to test.</span></span></label>
        <div class="scan-act"><button class="btn primary js-scan-run" data-do="scan" disabled>${icon('bug')}Run scan</button><span class="js-scan-msg"></span></div>
      </div>
      <div class="js-findings"></div>
    </div>
  </div></div>`;

  const panels = $$('.dt-panel', el);
  const showTab = (name) => {
    dtab = el._dt = name;
    const i = ['inspector', 'live', 'scan'].indexOf(name);
    $('.dt-tabs', el).style.setProperty('--i', Math.max(0, i));
    $$('.dt-tabs button', el).forEach((b) => b.classList.toggle('on', b.dataset.dt === name));
    panels.forEach((p) => { p.hidden = p.dataset.panel !== name; });
    if (name === 'inspector') startFlows(); else stopFlows();
  };

  /* network flows */
  let flowTimer = 0;
  const drawFlows = (flows) => {
    const box = $('.js-flows', el); const list = flows || [];
    $('.js-flowcount', el).textContent = list.length ? `${fmtNum(list.length)} request${list.length === 1 ? '' : 's'} captured` : 'No requests captured';
    if (!list.length) { box.className = 'card js-flows'; return; }
    box.className = 'card js-flows has';
    box.innerHTML = `<div class="flow-row flow-h"><span>Method</span><span>Status</span><span class="flow-url">URL</span><span>Size</span><span></span></div>` + list.map((f) => {
      const status = f.status != null ? f.status : (f.error ? 'ERR' : '…');
      const cls = f.status >= 400 || f.error ? 'bad' : f.status >= 300 ? 'warn' : 'ok';
      const size = f.size != null ? fmtBytes(f.size) : (f.responseSize != null ? fmtBytes(f.responseSize) : '');
      return `<div class="flow-row" data-flow="${esc(f.id)}"><span class="flow-m">${esc(f.method || 'GET')}</span>` +
        `<span class="flow-s ${cls}">${esc(status)}</span>` +
        `<span class="flow-url" title="${esc(f.url || '')}">${esc(f.url || '')}</span>` +
        `<span class="flow-sz">${esc(size)}</span>` +
        `<button class="icon-btn sm" data-do="replay" title="Replay request">${icon('play')}</button></div>`;
    }).join('');
  };
  const pollFlows = () => request('flows').then(drawFlows).catch(() => {});
  function startFlows() { stopFlows(); pollFlows(); flowTimer = setInterval(() => { if (!document.hidden) pollFlows(); }, 1500); }
  function stopFlows() { clearInterval(flowTimer); flowTimer = 0; }

  /* live edit */
  let live = false;
  const setLive = (on) => {
    live = on; send('liveEdit', { on });
    $('.js-live', el).classList.toggle('on', on); $('.js-live', el).setAttribute('aria-checked', String(on));
    $('.js-livechip', el).hidden = !on;
  };

  /* scanner */
  let authorized = false, scanning = false;
  const syncScan = () => {
    $('.js-scan-auth', el).classList.toggle('on', authorized);
    $('.js-scan-auth', el).setAttribute('aria-checked', String(authorized));
    const target = $('.js-scan-target', el).value.trim();
    $('.js-scan-run', el).disabled = !authorized || !target || scanning;
  };
  const runScan = () => {
    const target = $('.js-scan-target', el).value.trim();
    const paths = $('.js-scan-paths', el).value.split(',').map((s) => s.trim()).filter(Boolean);
    if (!authorized) { $('.js-scan-msg', el).textContent = 'Confirm you are authorized first.'; return; }
    if (!target) return;
    scanning = true; syncScan();
    $('.js-scan-msg', el).textContent = 'Scanning…';
    request('scan', { target, authorized, paths }).then((findings) => {
      scanning = false; syncScan(); $('.js-scan-msg', el).textContent = '';
      drawFindings(findings || []);
    }).catch((err) => {
      scanning = false; syncScan();
      $('.js-scan-msg', el).textContent = (err && err.message) || 'Scan failed';
    });
  };
  const drawFindings = (list) => {
    const box = $('.js-findings', el);
    if (!list.length) { box.innerHTML = `<div class="empty-state">${icon('shield')}<h3>No issues found</h3><p>The scan completed with nothing to report.</p></div>`; return; }
    box.innerHTML = `<div class="dt-flows-head"><span>${fmtNum(list.length)} finding${list.length === 1 ? '' : 's'}</span></div><div class="card findings">` + list.map((f) => {
      const sev = (f.severity || f.level || 'info').toLowerCase();
      const tag = SEVERITY[sev] || 'src';
      return `<div class="finding"><span class="tag ${tag}">${esc(sev)}</span><div class="finding-body"><div class="finding-title">${esc(f.title || f.name || 'Finding')}</div>` +
        `${f.detail || f.description ? `<div class="finding-detail">${esc(f.detail || f.description)}</div>` : ''}` +
        `${f.url || f.location ? `<div class="finding-loc">${esc(f.url || f.location)}</div>` : ''}</div></div>`;
    }).join('') + '</div>';
  };

  el.addEventListener('click', (e) => {
    const tabBtn = e.target.closest('[data-dt]'); if (tabBtn) return showTab(tabBtn.dataset.dt);
    const swLive = e.target.closest('.js-live'); if (swLive) return setLive(!live);
    const swAuth = e.target.closest('.js-scan-auth'); if (swAuth) { authorized = !authorized; syncScan(); return; }
    const swKey = e.target.closest('.switch[data-key]'); if (swKey) { const k = swKey.dataset.key; return setSetting(k, !(S.settings && S.settings[k])); }
    const b = e.target.closest('[data-do]'); if (!b) return;
    switch (b.dataset.do) {
      case 'clearFlows': send('clearFlows', {}); drawFlows([]); break;
      case 'replay': { const id = b.closest('[data-flow]').dataset.flow; send('replayFlow', { id }); toast('Replaying request…'); setTimeout(pollFlows, 300); break; }
      case 'scan': runScan(); break;
    }
  });
  el.addEventListener('keydown', (e) => {
    const s = e.target.closest('.switch'); if (s && (e.key === ' ' || e.key === 'Enter')) { e.preventDefault(); s.click(); }
    if (e.target.classList.contains('js-scan-target') && e.key === 'Enter') runScan();
  });
  $('.js-scan-target', el).addEventListener('input', syncScan);

  const syncSwitches = () => {
    const pe = !!(S.settings && S.settings.proxyEnabled);
    const p = $('.switch[data-key="proxyEnabled"]', el); if (p) { p.classList.toggle('on', pe); p.setAttribute('aria-checked', String(pe)); }
  };
  showTab(dtab); syncScan(); syncSwitches();
  return { destroy: stopFlows, onSettings: syncSwitches };
}

/* --------------------------------------------------------- privacy audit */
/* ---------------------------------------------------------- insights */
/** Seconds -> "45s" / "3m 20s" / "1.2 hours". */
function fmtDuration(secs) {
  secs = Math.max(0, Math.round(secs || 0));
  if (secs < 60) return secs + 's';
  if (secs < 3600) { const m = Math.floor(secs / 60), s = secs % 60; return s ? `${m}m ${s}s` : `${m}m`; }
  const hrs = secs / 3600;
  return (hrs < 10 ? hrs.toFixed(1) : String(Math.round(hrs))) + ' hours';
}
/** US dollars, 2 decimals, never below "$0.00". */
function fmtMoney(usd) { return '≈ $' + Math.max(0, usd || 0).toFixed(2); }

function pageInsights(el) {
  el.innerHTML = `<div class="ip"><div class="ip-wrap">${pageHeader('sparkle', GRAD.purple, 'Insights', '<span class="js-sub">Loading…</span>')}
    <div class="stat-grid js-cards"></div>
    <p class="ins-note js-note"></p></div></div>`;
  const stat = (ic, color, value, label, sub) => `<div class="card stat-card"><span class="ins-ic" style="background:${color}">${icon(ic)}</span>` +
    `<div class="ins-val">${esc(value)}</div><div class="ins-lbl">${esc(label)}</div>${sub ? `<div class="ins-sub">${esc(sub)}</div>` : ''}</div>`;
  const draw = (d) => {
    d = d || {};
    const a = d.assume || {};
    const bytesPer = a.bytesPerTracker || 55000, secsPer = a.secsPerTracker || 0.35, mbPerTab = a.mbPerSleepingTab || 90, usdPerGb = a.usdPerGb || 8.0;
    const blocked = d.blockedTotal || 0, sleeping = d.sleepingTabs || 0, slept = d.tabsSlept || 0;
    const bytes = blocked * bytesPer, memMb = sleeping * mbPerTab;
    const sub = sleeping ? `${fmtNum(sleeping)} tab${sleeping === 1 ? '' : 's'} sleeping${slept ? ` · ${fmtNum(slept)} slept this session` : ''}` : (slept ? `${fmtNum(slept)} slept this session` : '');
    $('.js-sub', el).textContent = 'What Aster has saved you so far';
    $('.js-cards', el).innerHTML =
      stat('shield', GRAD.blue, fmtNum(blocked), 'Trackers blocked') +
      stat('download', GRAD.green, fmtBytes(bytes), 'Data saved') +
      stat('clock', GRAD.orange, fmtDuration(blocked * secsPer), 'Time saved') +
      stat('sparkle', GRAD.purple, fmtMoney((bytes / 1e9) * usdPerGb), 'Money saved') +
      stat('cpu', GRAD.teal, `${fmtNum(memMb)} MB`, 'Memory freed', sub) +
      stat('globe', GRAD.gray, fmtNum(d.pagesVisited || 0), 'Pages visited');
    $('.js-note', el).textContent = `Estimates based on ~${fmtBytes(bytesPer)} per blocked tracker and ~$${usdPerGb.toFixed(0)}/GB mobile data.`;
  };
  request('insights').then(draw).catch(() => draw(null));
  return {};
}

/* ------------------------------------------------------------ rewind */
function pageRewind(el) {
  el.innerHTML = `<div class="ip"><div class="ip-wrap">${pageHeader('clock', GRAD.indigo, 'Rewind', '<span class="js-count">Loading…</span>',
    `<div class="ip-search">${icon('search')}<form class="rw-form"><input class="field" type="search" placeholder="Find anything you’ve seen today" spellcheck="false" autocomplete="off"></form></div>`)}
    <div class="js-list"></div></div></div>`;
  const list = $('.js-list', el), input = $('input', el), count = $('.js-count', el);
  const visitOf = (e) => (e.lastVisit != null ? e.lastVisit : e.last_visit) || 0;
  let today = [];
  let timer = null;
  const startOfToday = () => { const d = new Date(); d.setHours(0, 0, 0, 0); return d.getTime(); };
  const todayOnly = (e) => visitOf(e) >= startOfToday();
  const render = (items) => {
    const q = input.value.trim();
    if (!items.length) {
      list.className = 'js-list';
      list.innerHTML = `<div class="empty-state">${icon('clock')}<h3>${q ? 'No matches today' : 'Nothing yet today'}</h3>` +
        `<p>${q ? 'Try a different search.' : 'Nothing yet today — come back after you’ve browsed.'}</p></div>`;
    } else {
      list.className = 'js-list';
      list.innerHTML = `<div class="card" style="padding:4px">` + items.map((e) => {
        const url = e.url || '', title = e.title || url;
        return `<div class="hrow rw" data-url="${esc(url)}"><span class="time">${esc(fmtTime(visitOf(e)))}</span>${favHTML(url, null, title)}` +
          `<div class="rw-body"><div class="rw-title">${highlight(title, q)}</div><div class="rw-sub">${esc(url)}</div></div>` +
          `<span class="h-host">${esc(hostOf(url))}</span></div>`;
      }).join('') + `</div>`;
    }
    count.textContent = today.length ? `${fmtNum(items.length)} page${items.length === 1 ? '' : 's'}${q ? ' found' : ' today'}` : 'Nothing yet today';
  };
  const fetchResults = (q) => {
    request('history', { query: q, limit: 1000 }).then((d) => {
      const items = (d || []).filter(todayOnly).sort((a, b) => visitOf(b) - visitOf(a));
      render(items);
    }).catch(() => { render([]); });
  };
  request('history', { query: '', limit: 1000 })
    .then((d) => { today = (d || []).filter(todayOnly).sort((a, b) => visitOf(b) - visitOf(a)); render(today); })
    .catch(() => { today = []; render([]); });
  input.addEventListener('input', () => { clearTimeout(timer); timer = setTimeout(() => fetchResults(input.value.trim()), 150); });
  el.addEventListener('submit', (e) => { if (!e.target.closest('.rw-form')) return; e.preventDefault(); clearTimeout(timer); send('RewindSearch', { query: input.value.trim() }); fetchResults(input.value.trim()); });
  const click = (e) => { const r = e.target.closest('.hrow'); if (!r) return; openFromPage(r.dataset.url, e); };
  el.addEventListener('click', click); el.addEventListener('auxclick', click);
  return {};
}

function pagePrivacy(el) {
  el.innerHTML = `<div class="ip"><div class="ip-wrap">${pageHeader('shield', GRAD.blue, 'Privacy audit', '<span class="js-sub">Loading…</span>')}
    <div class="card rows js-summary"></div>
    <h4>Trackers blocked by site</h4>
    <div class="js-sites"></div></div></div>`;
  const badge = (on) => `<span class="pa-badge ${on ? 'on' : 'off'}">${on ? 'On' : 'Off'}</span>`;
  const draw = (d) => {
    d = d || {};
    const sites = Array.isArray(d.sites) ? d.sites : [];
    const total = d.totalBlocked || 0;
    $('.js-sub', el).textContent = `${fmtNum(total)} tracker${total === 1 ? '' : 's'} blocked · ${fmtNum(sites.length)} site${sites.length === 1 ? '' : 's'}`;
    $('.js-summary', el).innerHTML =
      row('Trackers blocked', 'Cross-site trackers and fingerprinting scripts Aster has stopped.', `<b class="pa-stat">${fmtNum(total)}</b>`) +
      row('Filter rules', 'Blocklist rules currently loaded.', `<b class="pa-stat">${fmtNum(d.rules || 0)}</b>`) +
      row('Tracker blocking', '', badge(!!d.trackerBlocking)) +
      row('HTTPS-Only mode', '', badge(!!d.httpsOnly)) +
      row('Browsing mode', '', `<span class="pa-mode">${esc(d.mode || '—')}</span>`) +
      row('Tabs', '', `<span class="pa-count">${fmtNum(d.awakeTabs || 0)} awake · ${fmtNum(d.sleepingTabs || 0)} sleeping</span>`);
    const box = $('.js-sites', el);
    if (!sites.length) {
      box.className = 'js-sites';
      box.innerHTML = `<div class="empty-state">${icon('shield')}<h3>Nothing blocked yet</h3><p>No trackers blocked yet — browse a bit and come back.</p></div>`;
      return;
    }
    box.className = 'js-sites card';
    box.innerHTML = `<div class="hrow pa-head"><span class="h-title">Site</span><span class="pa-count">Trackers blocked</span></div>` +
      sites.map((s) => `<div class="hrow">${favHTML('https://' + (s.site || ''), null, s.site)}<span class="h-title">${esc(s.site || '')}</span><span class="pa-count">${fmtNum(s.count || 0)}</span></div>`).join('');
  };
  request('privacyAudit').then(draw).catch(() => draw(null));
  return {};
}

/* -------------------------------------------------------- money saved */
function pageMoneySaved(el) {
  el.innerHTML = `<div class="ip"><div class="ip-wrap">${pageHeader('coin', GRAD.green, 'Money saved', '<span class="js-sub">Loading…</span>')}
    <div class="card rows js-total"></div>
    <h4>Trackers blocked by site</h4>
    <div class="js-sites"></div></div></div>`;
  const draw = (d) => {
    d = d || {};
    // Contract: { totalBlocked, totalUsd, usdPerTracker, sites: [{ site, count, usd }] }
    const sites = Array.isArray(d.sites) ? d.sites : (Array.isArray(d.perSite) ? d.perSite : []);
    const rate = d.usdPerTracker != null ? Number(d.usdPerTracker) : 0.0004098;
    const total = d.totalUsd != null ? d.totalUsd : sites.reduce((t, s) => t + Number(s.usd || 0), 0);
    const count = d.totalBlocked != null ? d.totalBlocked : sites.reduce((t, s) => t + Number(s.count || 0), 0);
    const per1000 = (rate * 1000).toFixed(2);
    $('.js-sub', el).textContent = `≈ $${total.toFixed(2)} saved · ${fmtNum(count)} tracker${count === 1 ? '' : 's'} blocked`;
    $('.js-total', el).innerHTML =
      row('Money saved', `Estimate — blocked trackers × ≈ $${rate.toFixed(6)} each (≈ $${per1000} per 1,000), not real transactions.`, `<b class="pa-stat">${fmtMoney(total)}</b>`) +
      row('Trackers blocked', 'Total trackers Aster has stopped across all sites.', `<b class="pa-stat">${fmtNum(count)}</b>`);
    const box = $('.js-sites', el);
    if (!sites.length) {
      box.className = 'js-sites';
      box.innerHTML = `<div class="empty-state">${icon('coin')}<h3>Nothing saved yet</h3><p>No trackers blocked yet — browse a bit and come back.</p></div>`;
      return;
    }
    box.className = 'js-sites card';
    box.innerHTML = `<div class="hrow pa-head"><span class="h-title">Site</span><span class="pa-count">Trackers</span><span class="pa-count">Saved</span></div>` +
      sites.map((s) => `<div class="hrow">${favHTML('https://' + (s.site || ''), null, s.site)}<span class="h-title">${esc(s.site || '')}</span><span class="pa-count">${fmtNum(s.count || 0)}</span><span class="pa-count">${fmtMoney(s.usd || 0)}</span></div>`).join('');
  };
  request('MoneySavedReport').then(draw).catch(() => draw(null));
  return {};
}

/* ---------------------------------------------------------- weekly saved */
function pageWeeklySaved(el) {
  el.innerHTML = `<div class="ip"><div class="ip-wrap">${pageHeader('clock', GRAD.teal, 'Weekly Saved', '<span class="js-sub">Loading…</span>')}
    <div class="card rows js-weekly"></div></div></div>`;
  const box = $('.js-weekly', el);
  // Contract: { weeks: [{ week: '2026-W50', timeSaved: 7200, dataSaved: 5242880 }, ...] }
  // timeSaved is seconds (-> fmtDuration), dataSaved is bytes (-> fmtBytes). Current week first.
  const draw = (d) => {
    const weeks = (d && Array.isArray(d.weeks) ? d.weeks : (Array.isArray(d) ? d : [])).map((e) => ({
      week: e.week || e.label || e.id || '—',
      time: Number(e.timeSaved != null ? e.timeSaved : e.time || 0),
      data: Number(e.dataSaved != null ? e.dataSaved : e.data || 0),
    }));
    const totalTime = weeks.reduce((t, w) => t + w.time, 0);
    const totalData = weeks.reduce((t, w) => t + w.data, 0);
    $('.js-sub', el).textContent = weeks.length
      ? `${fmtNum(weeks.length)} week${weeks.length === 1 ? '' : 's'} · ${fmtDuration(totalTime)} saved · ${fmtBytes(totalData)}`
      : 'No weekly data yet';
    if (!weeks.length) {
      box.innerHTML = `<div class="empty-state">${icon('clock')}<h3>No weekly data yet</h3><p>Keep browsing and Aster will roll up time & data saved per ISO week.</p></div>`;
      return;
    }
    box.innerHTML =
      `<div class="hrow pa-head"><span class="h-title">Week</span><span class="pa-count">Time saved</span><span class="pa-stat">Data saved</span></div>` +
      weeks.map((w) => `<div class="hrow"><span class="h-title">${esc(w.week)}</span><span class="pa-count">${fmtDuration(w.time)}</span><span class="pa-stat">${fmtBytes(w.data)}</span></div>`).join('') +
      `<div class="hrow" style="border-top:.5px solid var(--hair);font-weight:600"><span class="h-title">Total</span><span class="pa-count">${fmtDuration(totalTime)}</span><span class="pa-stat">${fmtBytes(totalData)}</span></div>`;
  };
  request('WeeklySavedReport').then(draw).catch(() => draw(null));
  return {};
}

const PAGES = { newtab: pageNewtab, settings: pageSettings, history: pageHistory, bookmarks: pageBookmarks, downloads: pageDownloads, privacy: pagePrivacy, insights: pageInsights, moneySaved: pageMoneySaved, 'weekly-saved': pageWeeklySaved, rewind: pageRewind, extensions: pageExtensions, devtools: pageDevtools, about: pageAbout };

/* ============================================ mock web page (dev only) */
const MOCK = !window.ipc;
function mockWebPage(el, t) {
  const hue = hashHue(hostOf(t.url));
  const c = t.themeColor || `hsl(${hue} 62% 46%)`;
  el.innerHTML = `<div class="mock-web"><div class="mw-hero" style="background:linear-gradient(135deg, ${esc(c)}, hsl(${(hue + 50) % 360} 70% 58%))">${esc(tabTitle(t))}</div>
    <div class="mw-body"><p>This is a stand-in for <b>${esc(hostOf(t.url))}</b>. In Aster the real page is a native web view placed exactly in this rounded frame.</p>
    <div class="mw-line" style="width:92%"></div><div class="mw-line" style="width:84%"></div><div class="mw-line" style="width:88%"></div><div class="mw-line" style="width:60%"></div>
    <p style="margin-top:24px">Try ${isMac() ? '⌘' : 'Ctrl'}+K for the command palette, drag tabs between groups, or right-click a tab.</p>
    <div class="mw-line" style="width:90%"></div><div class="mw-line" style="width:76%"></div></div></div>`;
  return {};
}

/* ====================================================== Rust -> UI */
window.Aster = {
  receive(msg) {
    if (typeof msg === 'string') { try { msg = JSON.parse(msg); } catch { return; } }
    if (!msg || !msg.type) return;
    try {
      switch (msg.type) {
        case 'state': applyState(msg.state); afterFirstState(); break;
        case 'tab': applyTab(msg.tab); break;
        case 'settings': applySettings(msg.settings); break;
        case 'response': {
          const p = pending.get(msg.reqId); if (!p) break;
          pending.delete(msg.reqId); clearTimeout(p.timer);
          if (msg.ok) p.resolve(msg.data); else p.reject(new Error(msg.error || 'request failed'));
          break;
        }
        case 'bookmarked': S.bookmarked.set(msg.url, !!msg.bookmarked); renderChrome(); break;
        case 'download': onDownload(msg.download); break;
        case 'toast': toast(msg.text, msg.kind || 'info', msg.action); if (Page.current && Page.current.onToast) Page.current.onToast(); break;
        case 'agent': Agent.onMessage(msg); break;
        case 'focusAddressBar': focusAddress(); break;
        case 'command': runAction(msg.action); break;
        case 'find': Find.result(typeof msg.matches === 'number' ? msg.matches : null); break;
        default: console.warn('[aster] unknown message', msg.type);
      }
    } catch (e) { console.error('[aster] failed to handle', msg.type, e); }
  },
};
function onDownload(d) {
  if (!d) return;
  const prev = S.downloads.get(d.id);
  S.downloads.set(d.id, d);
  const btn = $('#btn-downloads');
  if (!prev && d.state === 'in_progress') { btn.classList.remove('bump'); void btn.offsetWidth; btn.classList.add('bump'); toast(`Downloading ${d.fileName}`); }
  else if (d.state === 'completed' && (!prev || prev.state !== 'completed')) toast(`Downloaded ${d.fileName}`, 'success');
  else if (d.state === 'failed' && (!prev || prev.state !== 'failed')) toast(`Download failed: ${d.fileName}`, 'error');
  renderChrome();
  if (Page.current && Page.current.onDownload) Page.current.onDownload();
}
let booted = false;
function afterFirstState() {
  if (booted) return;
  booted = true;
  S.ready = true;
  refreshStats();
  setInterval(() => { if (!document.hidden) refreshStats(); }, 30000);
  // let the first paint settle before enabling transitions
  raf(() => raf(() => { app.classList.remove('booting'); sendRect(measureRect()); }));
}

/* ================================================================ boot */
function boot() {
  applyTheme();
  initDnD();
  if (MOCK) installMock();
  send('ready');
  raf(() => sendRect(measureRect()));
  setTimeout(() => app.classList.remove('booting'), 600);
}

/* ======================================== standalone mock backend (dev) */
function installMock() {
  const params = new URLSearchParams(location.search);
  const svgFav = (bg, ch, fg = '#fff') => 'data:image/svg+xml,' + encodeURIComponent(`<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'><rect width='32' height='32' rx='8' fill='${bg}'/><text x='16' y='22.5' font-family='Helvetica,Arial,sans-serif' font-weight='700' font-size='17' fill='${fg}' text-anchor='middle'>${ch}</text></svg>`);
  let nid = 1, gid = 1, bid = 1;
  let activeWorkspaceId = 'default';
  const workspaces = [
    { id: 'default', name: 'Default' },
    { id: 'work', name: 'Work' },
    { id: 'personal', name: 'Personal' },
  ];
  const settings = {
    theme: params.get('theme') || 'system', accent: params.get('accent') || '#0A84FF', searchEngine: 'google', trackerBlocking: true,
    sleepTabsAfterMins: 20, restoreSession: true, sidebarVisible: params.get('sidebar') !== '0', sidebarSide: params.get('side') || 'left',
    compact: params.get('compact') === '1', downloadsDir: null, askWhereToSave: false, httpsOnly: false, defaultZoom: 1,
    showNewtabShortcuts: true, newtabWallpaper: params.get('wall') || 'aurora', reduceMotion: false,
    mode: params.get('mode') || 'standard', extensionsEnabled: true, devToolsEnabled: params.get('mode') === 'stealth',
    proxyEnabled: false, agentBridgeEnabled: false, downloadConcurrency: 4, voiceEnabled: true, maxAwakeTabs: 0,
    activeProvider: 'openai', agentBridgePort: 8787,
  };
  const defaults = JSON.parse(JSON.stringify(settings));
  const tab = (url, title, favicon, extra) => Object.assign({ id: nid++, url, title, favicon, loading: false, pinned: false, group: null, sleeping: false, canGoBack: true, canGoForward: false, blocked: 0, themeColor: null, zoom: 1, secure: url.startsWith('https'), audible: false, muted: false }, extra);
  const groups = [
    { id: gid++, name: 'Aster dev', color: 'blue', collapsed: false },
    { id: gid++, name: 'Kyoto trip', color: 'orange', collapsed: params.get('collapse') === '1' },
  ];
  const tabs = [
    tab('https://mail.example.com/inbox', 'Inbox (3)', svgFav('#EA4335', 'M'), { pinned: true, blocked: 4 }),
    tab('https://calendar.example.com/', 'Calendar', svgFav('#1A73E8', '16'), { pinned: true }),
    tab('https://music.example.com/now', 'Now Playing', svgFav('#FA2D48', '♪'), { pinned: true, audible: true }),
    tab('https://github.com/tauri-apps/wry', 'tauri-apps/wry: Cross-platform WebView library in Rust', svgFav('#24292F', 'G'), { pinned: true, sleeping: true }),
    tab('https://doc.rust-lang.org/std/', 'std - Rust', svgFav('#CE422B', 'R'), { group: 1, themeColor: '#2a2f38', blocked: 0 }),
    tab('https://docs.rs/tao/latest/tao/', 'tao — Rust windowing', svgFav('#2C7BE5', 't'), { group: 1, loading: true }),
    tab('https://developer.mozilla.org/en-US/docs/Web/CSS/backdrop-filter', 'backdrop-filter - CSS | MDN', svgFav('#000', 'M'), { group: 1, blocked: 2 }),
    tab('https://www.japan-guide.com/e/e2158.html', 'Kyoto Travel Guide', svgFav('#B22234', 'K'), { group: 2, sleeping: true }),
    tab('https://maps.example.com/kyoto', 'Fushimi Inari — Maps', svgFav('#34A853', '◆'), { group: 2 }),
    tab('https://www.apple.com/macos/', 'macOS — Apple', svgFav('#1d1d1f', '', '#fff'), { themeColor: '#f5f5f7', blocked: 0 }),
    tab('https://www.theverge.com/tech', 'The Verge — Tech', svgFav('#5200FF', 'V'), { blocked: 23, themeColor: '#5200FF' }),
    tab('https://news.ycombinator.com/', 'Hacker News', svgFav('#FF6600', 'Y'), { sleeping: true, themeColor: '#ff6600' }),
    tab('https://en.wikipedia.org/wiki/Aster_(genus)', 'Aster (genus) — Wikipedia', null, { blocked: 0 }),
  ];
  const page = params.get('page');
  if (page) tabs.push(tab('aster://' + page, '', null, { canGoBack: false }));
  else tabs.push(tab('aster://newtab', 'New Tab', null, { canGoBack: false }));
  let activeId = page || !params.get('web') ? tabs[tabs.length - 1].id : tabs[10].id;
  let focusMode = params.get('focus') === '1';
  const now = Date.now(), H = 3600e3;
  const history = [
    ['https://github.com/tauri-apps/wry', 'tauri-apps/wry', 38, 0.2], ['https://doc.rust-lang.org/std/', 'std - Rust', 52, 0.5],
    ['https://news.ycombinator.com/', 'Hacker News', 61, 1.2], ['https://www.theverge.com/tech', 'The Verge', 17, 3],
    ['https://developer.mozilla.org/en-US/docs/Web/CSS', 'CSS | MDN', 29, 5], ['https://www.youtube.com/watch?v=x', 'WWDC Keynote — YouTube', 12, 26],
    ['https://www.figma.com/files', 'Figma', 22, 27], ['https://www.apple.com/macos/', 'macOS — Apple', 9, 30],
    ['https://crates.io/crates/wry', 'wry — crates.io', 14, 50], ['https://en.wikipedia.org/wiki/Aster_(genus)', 'Aster (genus) — Wikipedia', 3, 52],
    ['https://www.japan-guide.com/e/e2158.html', 'Kyoto Travel Guide', 8, 75], ['https://stackoverflow.com/questions/tagged/rust', 'Newest rust questions', 11, 100],
  ].map(([url, title, visitCount, ago]) => ({ url, title, visitCount, lastVisit: now - ago * H }));
  let bookmarks = [
    ['https://github.com/tauri-apps/wry', 'wry', 'Dev'], ['https://doc.rust-lang.org/book/', 'The Rust Book', 'Dev'], ['https://developer.apple.com/design/human-interface-guidelines/', 'Human Interface Guidelines', 'Design'],
    ['https://www.japan-guide.com/e/e2158.html', 'Kyoto Guide', null], ['https://www.figma.com/files', 'Figma', 'Design'], ['https://news.ycombinator.com/', 'Hacker News', null],
  ].map(([url, title, folder], i) => ({ id: bid++, url, title, folder, created: now - i * 9 * H }));
  let downloads = [
    { id: 1, url: 'https://example.com/aster-brand-kit.zip', path: '/Users/you/Downloads/aster-brand-kit.zip', fileName: 'aster-brand-kit.zip', state: 'completed', started: now - 2 * H, finished: now - 2 * H + 4000, sizeBytes: 48200000 },
    { id: 2, url: 'https://example.com/WWDC-keynote.pdf', path: '/Users/you/Downloads/WWDC-keynote.pdf', fileName: 'WWDC-keynote.pdf', state: 'completed', started: now - 26 * H, finished: now - 26 * H, sizeBytes: 3400000 },
    { id: 3, url: 'https://example.com/photo.jpg', path: '/Users/you/Downloads/photo.jpg', fileName: 'photo.jpg', state: 'failed', started: now - 50 * H, finished: null, sizeBytes: null },
  ];
  const extIcon = (bg, ch) => svgFav(bg, ch);
  const ext = {
    config: { enabled: true, watchDirs: [], allowWebstoreInstall: true }, needsRestart: false,
    engineSupport: { extensions: true, notes: 'Microsoft Edge WebView2 loads unpacked Manifest V3 and V2 extensions from the profile.\nBrowser-action popups, the extension toolbar and chrome.tabs APIs that need a real Chrome window are not available yet.' },
    items: [
      { id: 'cjpalhdlnbpafiamejdnhcphjbkeiagm', name: 'uBlock Origin', version: '1.61.2', description: 'Finally, an efficient blocker. Easy on CPU and memory.', enabled: true, manifestVersion: 2, permissions: ['webRequest', 'webRequestBlocking', 'storage', 'tabs', '<all_urls>', 'contextMenus', 'privacy', 'unlimitedStorage', 'webNavigation', 'alarms'], icon: extIcon('#800000', 'u'), compatibility: { level: 'partial', notes: ['The popup panel is not shown (no toolbar).', 'Blocking works through webRequest in WebView2.'] }, source: 'webstore' },
      { id: 'nngceckbapebfimnlniiiahkandclblb', name: 'Bitwarden Password Manager', version: '2025.11.0', description: 'A secure and free password manager for all of your devices.', enabled: true, manifestVersion: 3, permissions: ['storage', 'tabs', 'contextMenus', 'scripting', 'clipboardWrite'], icon: extIcon('#175DDC', 'B'), compatibility: { level: 'full', notes: [] }, source: 'crx' },
      { id: 'abcdefghijklmnopabcdefghijklmnop', name: 'Side Notes', version: '0.4.0', description: 'Take notes beside any page.', enabled: false, manifestVersion: 3, permissions: ['sidePanel', 'storage'], icon: null, compatibility: { level: 'unsupported', notes: ['chrome.sidePanel is not available in WebView2.'] }, source: 'unpacked' },
    ],
  };
  let blockedTotal = 12873;
  // --- AI providers (a handful of real ones, padded past 200 like the real catalog) ---
  const prov = (id, name, apiStyle, baseUrl, models, envKey, extra) => Object.assign({ id, name, apiStyle, baseUrl, models, envKey, keyless: false, enabled: true, configured: false, keyHint: 'sk-…', endpoint: '', model: models[0] || '', custom: false }, extra);
  let providers = [
    prov('openai', 'OpenAI', 'openai', 'https://api.openai.com/v1', ['gpt-4o', 'gpt-4o-mini', 'o3'], 'OPENAI_API_KEY', { configured: true }),
    prov('anthropic', 'Anthropic', 'anthropic', 'https://api.anthropic.com/v1', ['claude-opus-4-8', 'claude-sonnet-4-5', 'claude-haiku-4'], 'ANTHROPIC_API_KEY', { configured: true }),
    prov('google', 'Google Gemini', 'google', 'https://generativelanguage.googleapis.com/v1beta', ['gemini-2.0-flash', 'gemini-1.5-pro'], 'GEMINI_API_KEY'),
    prov('groq', 'Groq', 'openai', 'https://api.groq.com/openai/v1', ['llama-3.3-70b', 'mixtral-8x7b'], 'GROQ_API_KEY'),
    prov('mistral', 'Mistral', 'openai', 'https://api.mistral.ai/v1', ['mistral-large', 'mistral-small'], 'MISTRAL_API_KEY'),
    prov('together', 'Together AI', 'openai', 'https://api.together.xyz/v1', ['meta-llama/Llama-3-70b'], 'TOGETHER_API_KEY'),
    prov('openrouter', 'OpenRouter', 'openai', 'https://openrouter.ai/api/v1', ['auto'], 'OPENROUTER_API_KEY'),
    prov('ollama', 'Ollama (local)', 'ollama', 'http://localhost:11434', ['llama3.2', 'qwen2.5', 'phi4'], '', { keyless: true, configured: true }),
    prov('perplexity', 'Perplexity', 'openai', 'https://api.perplexity.ai', ['sonar', 'sonar-pro'], 'PPLX_API_KEY'),
    prov('deepseek', 'DeepSeek', 'openai', 'https://api.deepseek.com', ['deepseek-chat', 'deepseek-reasoner'], 'DEEPSEEK_API_KEY'),
    prov('cohere', 'Cohere', 'openai', 'https://api.cohere.ai/v1', ['command-r-plus'], 'COHERE_API_KEY'),
    prov('fireworks', 'Fireworks', 'openai', 'https://api.fireworks.ai/inference/v1', ['llama-v3p1-70b'], 'FIREWORKS_API_KEY'),
  ];
  for (let i = providers.length; i < 214; i++) providers.push(prov('provider-' + i, 'Provider ' + i, ['openai', 'anthropic', 'google', 'ollama'][i % 4], 'https://api.provider' + i + '.example/v1', ['model-a', 'model-b'], 'PROVIDER_' + i + '_KEY'));
  let flows = [];
  const seedFlows = () => {
    const base = Date.now();
    flows = [
      { id: 'f1', method: 'GET', url: 'https://example.com/', status: 200, size: 18400, durationMs: 142, time: base - 5000 },
      { id: 'f2', method: 'GET', url: 'https://example.com/app.css', status: 200, size: 42300, durationMs: 61, time: base - 4800 },
      { id: 'f3', method: 'POST', url: 'https://example.com/api/login', status: 401, size: 220, durationMs: 310, time: base - 4000 },
      { id: 'f4', method: 'GET', url: 'https://cdn.example.com/track.js', status: 302, size: 0, durationMs: 12, time: base - 3800 },
      { id: 'f5', method: 'GET', url: 'https://example.com/api/data?page=2', status: 200, size: 9800, durationMs: 88, time: base - 1200 },
    ];
  };
  let agentTimers = [];
  const applyMode = (v) => {
    if (v === 'lite') Object.assign(settings, { extensionsEnabled: false, devToolsEnabled: false, proxyEnabled: false, agentBridgeEnabled: false });
    else if (v === 'standard') Object.assign(settings, { extensionsEnabled: true, devToolsEnabled: false });
    else if (v === 'stealth') Object.assign(settings, { extensionsEnabled: true, devToolsEnabled: true });
    settings.mode = v;
  };
  const out = (m) => setTimeout(() => window.Aster.receive(JSON.parse(JSON.stringify(m))), 0);
  const state = () => ({
    tabs: tabs.map((t) => Object.assign({}, t, { canGoBack: t.canGoBack && !t.url.startsWith('aster://') })), groups, activeId, focusMode, isMaximized: false,
    workspaces, activeWorkspaceId,
    platform: params.get('platform') || (/Mac/.test(navigator.platform) ? 'macos' : /Win/.test(navigator.platform) ? 'windows' : 'linux'),
    memory: { awakeTabs: tabs.filter((t) => !t.sleeping).length, sleepingTabs: tabs.filter((t) => t.sleeping).length },
  });
  const pushState = () => out({ type: 'state', state: state() });
  const find = (id) => tabs.find((t) => t.id === id);
  const act = () => find(activeId);
  const resolve = (input) => {
    input = input.trim();
    if (input.startsWith('aster://')) return input;
    if (looksLikeUrl(input)) return /^\w+:/.test(input) ? input : 'https://' + input;
    return 'https://www.google.com/search?q=' + encodeURIComponent(input);
  };
  const load = (t, url) => {
    t.url = url; t.loading = !url.startsWith('aster://'); t.secure = url.startsWith('https'); t.sleeping = false;
    t.title = url.startsWith('aster://') ? '' : hostOf(url); t.favicon = null; t.themeColor = null; t.blocked = 0;
    pushState(); out({ type: 'bookmarked', url, bookmarked: bookmarks.some((b) => b.url === url) });
    if (t.loading) setTimeout(() => { t.loading = false; t.title = hostOf(url).replace(/^./, (c) => c.toUpperCase()); t.blocked = Math.floor(Math.random() * 9); blockedTotal += t.blocked; out({ type: 'tab', tab: t }); }, 900);
  };
  const reply = (reqId, data) => out({ type: 'response', reqId, ok: true, data });
  window.ipc = {
    postMessage(raw) {
      const m = JSON.parse(raw);
      const t = m.id != null ? find(m.id) : act();
      switch (m.cmd) {
        case 'ready': out({ type: 'settings', settings }); pushState(); break;
        case 'newTab': { const n = tab(m.url || 'aster://newtab', '', null, { canGoBack: false }); const i = tabs.indexOf(act()); tabs.splice(i + 1, 0, n); if (act() && act().group != null && !act().pinned) n.group = act().group; if (!m.background) activeId = n.id; if (m.url && !m.url.startsWith('aster://')) load(n, m.url); else pushState(); break; }
        case 'closeTab': { const i = tabs.findIndex((x) => x.id === m.id); if (i < 0) break; tabs.splice(i, 1); if (activeId === m.id) activeId = (tabs[i] || tabs[i - 1] || {}).id || null; if (!tabs.length) { tabs.push(tab('aster://newtab', '', null)); activeId = tabs[0].id; } pushState(); break; }
        case 'activateTab': activeId = m.id; if (t) t.sleeping = false; pushState(); out({ type: 'bookmarked', url: t ? t.url : '', bookmarked: !!t && bookmarks.some((b) => b.url === t.url) }); break;
        case 'navigate': if (t) load(t, resolve(m.input)); break;
        case 'home': if (t) load(t, 'aster://newtab'); break;
        case 'reload': if (t && !t.url.startsWith('aster://')) { t.loading = true; out({ type: 'tab', tab: t }); setTimeout(() => { t.loading = false; out({ type: 'tab', tab: t }); }, 700); } break;
        case 'stop': if (t) { t.loading = false; out({ type: 'tab', tab: t }); } break;
        case 'moveTab': { const i = tabs.findIndex((x) => x.id === m.id); const [x] = tabs.splice(i, 1); tabs.splice(clamp(m.index, 0, tabs.length), 0, x); pushState(); break; }
        case 'pinTab': if (t) { t.pinned = m.pinned; if (m.pinned) t.group = null; tabs.sort((a, b) => b.pinned - a.pinned); pushState(); } break;
        case 'muteTab': if (t) { t.muted = m.muted; out({ type: 'tab', tab: t }); } break;
        case 'duplicateTab': if (t) { const n = tab(t.url, t.title, t.favicon, { group: t.group, pinned: t.pinned }); tabs.splice(tabs.indexOf(t) + 1, 0, n); activeId = n.id; pushState(); } break;
        case 'sleepTab': if (t && t.id !== activeId) { t.sleeping = true; t.audible = false; pushState(); } break;
        case 'closeOtherTabs': for (let i = tabs.length - 1; i >= 0; i--) if (tabs[i].id !== m.id && !tabs[i].pinned) tabs.splice(i, 1); activeId = m.id; pushState(); break;
        case 'createGroup': { const g = { id: gid++, name: m.name, color: m.color, collapsed: false }; groups.push(g); for (const id of m.tabIds) { const x = find(id); if (x) x.group = g.id; } pushState(); break; }
        case 'updateGroup': { const g = groups.find((x) => x.id === m.id); if (g) { ['name', 'color', 'collapsed'].forEach((k) => { if (m[k] !== undefined) g[k] = m[k]; }); pushState(); } break; }
        case 'removeGroup': { const i = groups.findIndex((x) => x.id === m.id); if (i >= 0) groups.splice(i, 1); tabs.forEach((x) => { if (x.group === m.id) x.group = null; }); pushState(); break; }
        case 'setTabGroup': if (t) { t.group = m.group; pushState(); } break;
        case 'WorkspaceSwitch': { activeWorkspaceId = m.id; pushState(); break; }
        case 'WorkspaceCreate': {
          workspaces.push({ id: 'ws-' + Date.now(), name: m.name });
          if (!activeWorkspaceId) activeWorkspaceId = workspaces[0].id;
          pushState(); toast('Workspace "' + esc(m.name) + '" created', 'success');
          break;
        }
        case 'zoom': if (t) { t.zoom = clamp(Math.round((t.zoom + m.delta) * 10) / 10, 0.3, 3); out({ type: 'tab', tab: t }); } break;
        case 'zoomReset': if (t) { t.zoom = 1; out({ type: 'tab', tab: t }); } break;
        case 'findInPage': out({ type: 'find', matches: m.text.length > 6 ? 0 : (m.text.length * 7) % 23 }); break;
        case 'toggleFocusMode': focusMode = !focusMode; pushState(); break;
        case 'toggleBookmark': { const a = act(); if (!a) break; const i = bookmarks.findIndex((b) => b.url === a.url); if (i >= 0) bookmarks.splice(i, 1); else bookmarks.unshift({ id: bid++, url: a.url, title: a.title, folder: null, created: Date.now() }); out({ type: 'bookmarked', url: a.url, bookmarked: i < 0 }); out({ type: 'toast', text: i < 0 ? 'Added to Bookmarks' : 'Removed from Bookmarks', kind: i < 0 ? 'success' : 'info' }); break; }
        case 'removeBookmark': bookmarks = bookmarks.filter((b) => b.id !== m.id); break;
        case 'removeHistory': { const i = history.findIndex((x) => x.url === m.url); if (i >= 0) history.splice(i, 1); break; }
        case 'clearHistory': history.length = 0; break;
        case 'clearDownloads': downloads = []; break;
        case 'setSetting':
          settings[m.key] = m.value;
          if (m.key === 'mode') applyMode(m.value);
          else if (['extensionsEnabled', 'devToolsEnabled', 'proxyEnabled', 'agentBridgeEnabled', 'voiceEnabled'].includes(m.key)) settings.mode = 'custom';
          if (m.key === 'proxyEnabled') { if (m.value) seedFlows(); else flows = []; }
          out({ type: 'settings', settings });
          if (m.key === 'proxyEnabled') out({ type: 'toast', text: m.value ? 'Capture proxy on · 127.0.0.1:9321' : 'Capture proxy off', kind: m.value ? 'success' : 'info' });
          if (m.key === 'agentBridgeEnabled') out({ type: 'toast', text: m.value ? 'Agent bridge started on :' + settings.agentBridgePort : 'Agent bridge stopped', kind: m.value ? 'success' : 'info' });
          break;
        case 'resetSettings': Object.assign(settings, defaults); out({ type: 'settings', settings }); break;
        case 'setProviderConfig': { const p = providers.find((x) => x.id === m.id); if (p) { if (m.enabled !== undefined) p.enabled = m.enabled; if (m.endpoint !== undefined) p.endpoint = m.endpoint; if (m.model !== undefined) p.model = m.model; if (m.apiKey !== undefined && m.apiKey) p.configured = true; } out({ type: 'toast', text: 'Saved ' + (p ? p.name : 'provider'), kind: 'success' }); break; }
        case 'addProvider': { const d = m.def || {}; providers.push(prov(d.id, d.name, d.apiStyle || 'openai', d.baseUrl || '', d.models || [], d.envKey || '', { keyless: !!d.keyless, custom: true, configured: !!(m.config && m.config.apiKey), model: (m.config && m.config.model) || (d.models || [])[0] || '', enabled: !(m.config && m.config.enabled === false) })); out({ type: 'toast', text: 'Added ' + (d.name || d.id), kind: 'success' }); break; }
        case 'removeProvider': providers = providers.filter((x) => x.id !== m.id); out({ type: 'toast', text: 'Provider removed', kind: 'info' }); break;
        case 'testProvider': { const p = providers.find((x) => x.id === m.id); const okp = !!p && (p.keyless || p.configured); setTimeout(() => out({ type: 'toast', text: okp ? (p.name + ' responded ✓') : ((p ? p.name : 'Provider') + ' — no API key saved'), kind: okp ? 'success' : 'error' }), 700); break; }
        case 'agentTask': {
          agentTimers.forEach(clearTimeout); agentTimers = [];
          const steps = [
            [200, 'started', 'Working on: ' + (m.prompt || '')],
            [600, 'thinking', 'Figuring out how to do that…'],
            [1300, 'action', 'Opening a new tab and searching'],
            [2200, 'observation', 'Read the top results'],
            [3200, 'result', 'Done. Here’s a summary of what I found for “' + (m.prompt || '') + '”.'],
          ];
          steps.forEach(([ms, phase, text], i) => agentTimers.push(setTimeout(() => out({ type: 'agent', phase, text, step: i + 1 }), ms)));
          break;
        }
        case 'agentCancel': agentTimers.forEach(clearTimeout); agentTimers = []; break;
        case 'toggleExtension': { const x = ext.items.find((i) => i.id === m.id); if (x) { x.enabled = m.enabled; ext.needsRestart = true; } break; }
        case 'removeExtension': ext.items = ext.items.filter((i) => i.id !== m.id); ext.needsRestart = true; break;
        case 'setExtensionConfig': ext.config = m.config; ext.needsRestart = true; break;
        case 'installExtensionFolder': case 'installExtensionCrx': case 'installFromWebStore':
          setTimeout(() => { ext.items.push({ id: 'mock' + Date.now(), name: 'Dark Reader', version: '4.9.96', description: 'Dark mode for every website.', enabled: true, manifestVersion: 3, permissions: ['storage', 'tabs', '<all_urls>'], icon: extIcon('#141E24', '☾'), compatibility: { level: 'full', notes: [] }, source: m.cmd === 'installFromWebStore' ? 'webstore' : m.cmd === 'installExtensionCrx' ? 'crx' : 'unpacked' }); ext.needsRestart = true; out({ type: 'toast', text: 'Installed Dark Reader', kind: 'success' }); }, 600);
          break;
        case 'restartBrowser': ext.needsRestart = false; out({ type: 'toast', text: 'Restarting… (mock)', kind: 'info' }); break;
        case 'request': {
          const q = (m.query || '').toLowerCase();
          switch (m.kind) {
            case 'history': reply(m.reqId, history.filter((x) => !q || x.title.toLowerCase().includes(q) || x.url.includes(q)).slice(0, m.limit || 100)); break;
            case 'bookmarks': reply(m.reqId, bookmarks); break;
            case 'downloads': reply(m.reqId, downloads); break;
            case 'extensions': reply(m.reqId, ext); break;
            case 'stats': reply(m.reqId, { blockedTotal, rules: 48213, awakeTabs: tabs.filter((x) => !x.sleeping).length, sleepingTabs: tabs.filter((x) => x.sleeping).length, version: '0.1.0' }); break;
            case 'insights': reply(m.reqId, { blockedTotal, tabsSlept: 3, sleepingTabs: tabs.filter((x) => x.sleeping).length, pagesVisited: history.length, rules: 48213, assume: { bytesPerTracker: 55000, secsPerTracker: 0.35, mbPerSleepingTab: 90, usdPerGb: 8.0 } }); break;
            case 'providers': reply(m.reqId, { active: settings.activeProvider, items: providers }); break;
            case 'bridgeInfo': reply(m.reqId, { running: !!settings.agentBridgeEnabled, port: settings.agentBridgePort, mcpUrl: 'http://127.0.0.1:' + settings.agentBridgePort + '/mcp', rpcUrl: 'http://127.0.0.1:' + settings.agentBridgePort + '/rpc', token: 'astr_' + 'k7Qd92Mne4Rb18Xp', tools: [{ name: 'openTab', description: 'Open a URL in a new tab' }, { name: 'readPage', description: 'Return the readable text of the active tab' }, { name: 'click', description: 'Click an element by selector' }, { name: 'type', description: 'Type text into a field' }, { name: 'screenshot', description: 'Capture the active tab' }] }); break;
            case 'flows': reply(m.reqId, settings.proxyEnabled ? flows : []); break;
            case 'privacyAudit': reply(m.reqId, {
              totalBlocked: blockedTotal, rules: 48213, trackerBlocking: !!settings.trackerBlocking, httpsOnly: !!settings.httpsOnly,
              mode: settings.mode, awakeTabs: tabs.filter((x) => !x.sleeping).length, sleepingTabs: tabs.filter((x) => x.sleeping).length,
              sites: [
                { site: 'doubleclick.net', count: 3182 }, { site: 'google-analytics.com', count: 2641 }, { site: 'facebook.net', count: 1894 },
                { site: 'scorecardresearch.com', count: 1120 }, { site: 'adnxs.com', count: 806 }, { site: 'amazon-adsystem.com', count: 548 },
                { site: 'criteo.com', count: 402 }, { site: 'hotjar.com', count: 231 }, { site: 'taboola.com', count: 149 },
              ],
            }); break;
            case 'MoneySavedReport': {
              const usdPerTracker = 55_000 / (1024 * 1024 * 1024) * 8;
              const msSites = [
                { site: 'doubleclick.net', count: 3182 }, { site: 'google-analytics.com', count: 2641 }, { site: 'facebook.net', count: 1894 },
                { site: 'scorecardresearch.com', count: 1120 }, { site: 'adnxs.com', count: 806 }, { site: 'amazon-adsystem.com', count: 548 },
                { site: 'criteo.com', count: 402 }, { site: 'hotjar.com', count: 231 }, { site: 'taboola.com', count: 149 },
              ];
              const sites = msSites.map((s) => ({ ...s, usd: Math.round(s.count * usdPerTracker * 100) / 100 }));
              const totalBlocked = msSites.reduce((t, s) => t + s.count, 0);
              const totalUsd = Math.round(totalBlocked * usdPerTracker * 100) / 100;
              reply(m.reqId, { type: 'moneySavedReport', totalBlocked, totalUsd, usdPerTracker, sites }); break;
            }
            case 'scan': {
              if (!m.authorized) { out({ type: 'response', reqId: m.reqId, ok: false, data: null, error: 'You must confirm you are authorized to test this target.' }); break; }
              if (!m.target || !/^https?:\/\/.+/i.test(m.target)) { out({ type: 'response', reqId: m.reqId, ok: false, data: null, error: 'Enter a valid http(s) target URL.' }); break; }
              setTimeout(() => reply(m.reqId, [
                { id: 's1', severity: 'medium', title: 'Missing Content-Security-Policy header', detail: 'No CSP header was returned, so injected scripts are not restricted.', url: m.target },
                { id: 's2', severity: 'low', title: 'Cookie without Secure flag', detail: 'A session cookie is set without the Secure attribute.', url: m.target + '/login' },
                { id: 's3', severity: 'info', title: 'Server header discloses version', detail: 'Server: nginx/1.24.0', url: m.target },
              ]), 900);
              break;
            }
            case 'suggest': {
              const res = [];
              tabs.forEach((x) => { if (q && (x.title.toLowerCase().includes(q) || x.url.includes(q))) res.push({ kind: 'tab', title: x.title || x.url, url: x.url, score: 3, tabId: x.id }); });
              bookmarks.forEach((b) => { if (b.title.toLowerCase().includes(q) || b.url.includes(q)) res.push({ kind: 'bookmark', title: b.title, url: b.url, score: 2 }); });
              history.forEach((h2) => { if (h2.title.toLowerCase().includes(q) || h2.url.includes(q)) res.push({ kind: 'history', title: h2.title, url: h2.url, score: 1 }); });
              if (q && !looksLikeUrl(q)) ['', ' rust', ' tutorial'].forEach((s) => res.push({ kind: 'search', title: m.query + s, url: 'https://www.google.com/search?q=' + encodeURIComponent(m.query + s), score: 0.5 }));
              reply(m.reqId, res.slice(0, m.limit || 8)); break;
            }
            default: out({ type: 'response', reqId: m.reqId, ok: false, data: null, error: 'unknown kind' });
          }
          break;
        }
        case 'liveEdit': if (params.get('log') === '1') console.log('[mock] liveEdit', m.on); break;
        case 'clearFlows': flows = []; break;
        case 'replayFlow': out({ type: 'toast', text: 'Replayed request', kind: 'success' }); break;
        case 'setContentRect': case 'setContentVisible': case 'windowDrag': case 'windowResize': case 'windowMinimize': case 'windowToggleMaximize': case 'windowClose':
        case 'stopFind': case 'devtools': case 'print': case 'readerMode': case 'exportTables': case 'readAloud': case 'openDownload': case 'showDownloadInFolder': case 'clearBrowsingData': case 'back': case 'forward': case 'reopenClosedTab':
          if (params.get('log') === '1') console.log('[mock] ' + JSON.stringify(m));
          break;
        default: console.warn('[mock] unhandled', m);
      }
    },
  };
  // a download in flight, for the demo
  setTimeout(() => out({ type: 'download', download: { id: 4, url: 'https://example.com/rust-1.92.tar.gz', path: '/Users/you/Downloads/rust-1.92.tar.gz', fileName: 'rust-1.92.tar.gz', state: 'in_progress', started: Date.now(), finished: null, sizeBytes: null } }), 1500);
  // dev-only handle for automated UI tests (never present when running inside Aster)
  window.__aster = { S, Palette, Menu, Find, Voice, Agent, tabMenu, groupMenu, moreMenu, shieldMenu, runAction, confirmDialog, focusAddress, renameGroup, toast, setSetting, openInternal };
  if (params.get('palette') === '1') setTimeout(() => { Palette.show('all', params.get('q') || ''); }, 400);
  if (params.get('menu') === '1') setTimeout(() => tabMenu(tabs[5].id, 120, 360), 400);
}

boot();
})();
