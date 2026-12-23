// What the browser tool runs in pages to read them and find things in them. It runs in a
// world of its own (a BiDi sandbox in Firefox, an isolated world in Chromium): it shares
// the page's DOM but not its variables, so the page neither sees it nor can change what
// it reports. Installed once per document, as gx.
//
// A snapshot is the page as an indented list of what a person would see: headings, text,
// and controls, each control with a ref (e12). An element keeps its ref while it lives,
// and numbers are never used twice in a session (the caller passes the next one), so a
// ref from an earlier page finds nothing rather than the wrong thing.
(() => {
  if (globalThis.gx) return;
  const refs = new Map(); // number -> WeakRef(element)
  const ids = new WeakMap(); // element -> number
  const docId = Math.random().toString(36).slice(2);
  let next = 1;

  const squash = (s) => String(s ?? '').replace(/[\s\u00a0\u200b\ufeff]+/g, ' ').trim();
  const clip = (s, n) => (s.length > n ? s.slice(0, n - 1).trimEnd() + '…' : s);
  const style = (el) => getComputedStyle(el);
  const isEl = (n) => n && n.nodeType === 1;

  /** The element around one, out of shadow roots and slots too. */
  const up = (el) => el.assignedSlot || el.parentElement || (el.getRootNode().host ?? null);
  const inside = (el, outer) => {
    for (let e = el; e; e = up(e)) if (e === outer) return true;
    return false;
  };
  const kids = (el) => {
    if (el.shadowRoot) return el.shadowRoot.childNodes;
    if (el.localName === 'slot') {
      const given = el.assignedNodes();
      if (given.length) return given;
    }
    return el.childNodes;
  };

  // --- Finding elements -------------------------------------------------------------

  const shown = (el) => {
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0 && style(el).visibility === 'visible';
  };
  const queryAll = (root, sel, out = []) => {
    out.push(...root.querySelectorAll(sel));
    if (!out.length) {
      for (const el of root.querySelectorAll('*')) {
        if (el.shadowRoot) queryAll(el.shadowRoot, sel, out);
        if (out.length) break;
      }
    }
    return out;
  };
  /** The element a ref or CSS selector names: of several matches the first one on show. */
  const find = (target) => {
    const ref = /^e(\d+)$/.exec(target);
    if (ref) {
      const el = refs.get(+ref[1])?.deref();
      return el && el.isConnected ? el : null;
    }
    const all = queryAll(document, target);
    return all.slice(0, 100).find(shown) ?? all[0] ?? null;
  };
  const refOf = (el) => {
    let n = ids.get(el);
    if (n === undefined) {
      n = next++;
      ids.set(el, n);
      refs.set(n, new WeakRef(el));
    }
    return 'e' + n;
  };

  // --- Roles and names --------------------------------------------------------------

  const INPUT_ROLES = {
    checkbox: 'checkbox', radio: 'radio', range: 'slider', number: 'spinbutton', search: 'searchbox',
    button: 'button', submit: 'button', reset: 'button', image: 'button', file: 'file input',
  };
  const TAG_ROLES = {
    button: 'button', summary: 'button', textarea: 'textbox', option: 'option', h1: 'heading', h2: 'heading',
    h3: 'heading', h4: 'heading', h5: 'heading', h6: 'heading', ul: 'list', ol: 'list', li: 'listitem', table: 'table',
    tr: 'row', td: 'cell', th: 'cell', nav: 'navigation', main: 'main', aside: 'complementary', footer: 'contentinfo',
    form: 'form', dialog: 'dialog', fieldset: 'group', iframe: 'iframe', frame: 'iframe', canvas: 'canvas',
    video: 'video', audio: 'audio', img: 'img', svg: 'img', progress: 'progressbar', meter: 'meter',
  };
  const CONTROLS = new Set([
    'button', 'link', 'checkbox', 'radio', 'switch', 'slider', 'spinbutton', 'searchbox', 'textbox', 'combobox', 'listbox',
    'option', 'menuitem', 'menuitemcheckbox', 'menuitemradio', 'tab', 'treeitem', 'file input', 'clickable', 'scrollbar',
  ]);
  /** Controls named by what is in them. */
  const BY_CONTENT = new Set([
    'button', 'link', 'heading', 'option', 'menuitem', 'menuitemcheckbox', 'menuitemradio', 'tab', 'treeitem',
    'checkbox', 'radio', 'switch', 'clickable', 'tooltip',
  ]);
  const DROP = new Set(['script', 'style', 'noscript', 'template', 'head', 'meta', 'link', 'title', 'base', 'param', 'source', 'track', 'datalist']);

  const role = (el) => {
    const given = squash(el.getAttribute('role')).split(' ')[0];
    if (given && given !== 'none' && given !== 'presentation' && given !== 'generic') return given === 'image' ? 'img' : given;
    const tag = el.localName;
    if (tag === 'input') return el.type === 'hidden' ? '' : INPUT_ROLES[el.type] ?? 'textbox';
    if (tag === 'a' || tag === 'area') return el.hasAttribute('href') ? 'link' : '';
    if (tag === 'select') return el.multiple || el.size > 1 ? 'listbox' : 'combobox';
    if (el.isContentEditable && !up(el)?.isContentEditable) return 'textbox';
    if (given) return '';
    return TAG_ROLES[tag] ?? '';
  };

  /** Not rendered, with everything in it. */
  const gone = (el, s) =>
    s.display === 'none' ||
    el.getAttribute('aria-hidden') === 'true' ||
    ((el.clientHeight === 0 || el.clientWidth === 0) && s.overflowX !== 'visible' && s.overflowY !== 'visible' && s.position !== 'fixed' && s.display !== 'inline' && s.display !== 'contents');

  /** The text in an element, without what controls hold, up to a length. */
  const content = (el, max = 300) => {
    let out = '';
    const walk = (n) => {
      if (out.length > max) return;
      if (n.nodeType === 3) {
        out += n.data;
        return;
      }
      if (!isEl(n) || DROP.has(n.localName) || /^(select|textarea|iframe)$/.test(n.localName)) return;
      if (n !== el) {
        const s = style(n);
        if (gone(n, s) || s.visibility !== 'visible') return;
        if (n.localName === 'img') out += ` ${n.alt} `;
        else if (n.localName === 'svg') out += ` ${n.getAttribute('aria-label') ?? n.querySelector('title')?.textContent ?? ''} `;
        if (!s.display.startsWith('inline')) out += ' ';
      }
      for (const k of kids(n)) walk(k);
      if (n.localName === 'br' || (n !== el && !style(n).display.startsWith('inline'))) out += ' ';
    };
    walk(el);
    return squash(out);
  };

  const name = (el, r) => {
    const by = el.getAttribute('aria-labelledby');
    if (by) {
      const root = el.getRootNode();
      const t = squash(by.split(/\s+/).map((i) => root.getElementById?.(i)?.textContent ?? '').join(' '));
      if (t) return t;
    }
    const label = squash(el.getAttribute('aria-label'));
    if (label) return label;
    const tag = el.localName;
    if (tag === 'input' && /^(button|submit|reset|image)$/.test(el.type)) return squash(el.value || el.alt || el.title) || el.type;
    if (/^(input|select|textarea|meter|progress)$/.test(tag)) {
      const t = squash([...(el.labels ?? [])].map((l) => content(l)).join(' '));
      if (t) return t;
      return squash(el.placeholder || el.title || el.name);
    }
    if (tag === 'img') return squash(el.alt || el.title);
    if (tag === 'svg') return squash(el.querySelector('title')?.textContent);
    if (tag === 'fieldset') return squash(el.querySelector('legend')?.textContent);
    if (tag === 'table') return squash(el.caption?.textContent);
    if (BY_CONTENT.has(r)) {
      const t = content(el);
      if (t) return t;
    }
    return squash(el.title || (r === 'textbox' ? el.getAttribute('data-placeholder') || el.getAttribute('aria-placeholder') : ''));
  };

  const states = (el, r) => {
    const out = [];
    const aria = (k) => el.getAttribute('aria-' + k);
    if (r === 'heading') out.push('level=' + (aria('level') ?? (/^h[1-6]$/.test(el.localName) ? el.localName[1] : '2')));
    if (/^(checkbox|radio|switch|menuitemcheckbox|menuitemradio)$/.test(r)) {
      const on = el.localName === 'input' ? (el.indeterminate ? 'mixed' : el.checked) : aria('checked') === 'mixed' ? 'mixed' : aria('checked') === 'true';
      out.push(on === 'mixed' ? 'mixed' : on ? 'checked' : 'unchecked');
    }
    if (aria('expanded')) out.push(aria('expanded') === 'true' ? 'expanded' : 'collapsed');
    else if (el.localName === 'summary') out.push(el.parentElement?.open ? 'expanded' : 'collapsed');
    if (aria('selected') === 'true') out.push('selected');
    if (aria('pressed') === 'true') out.push('pressed');
    if (aria('current') && aria('current') !== 'false') out.push('current');
    if (el.disabled || aria('disabled') === 'true' || (CONTROLS.has(r) && el.matches(':disabled'))) out.push('disabled');
    if (el.readOnly && /^(input|textarea)$/.test(el.localName) && /box|spin/.test(r)) out.push('readonly');
    if (el.required || aria('required') === 'true') out.push('required');
    if (aria('invalid') && aria('invalid') !== 'false') out.push('invalid');
    if (el.localName === 'input' && /^(password|email|tel|url|date|time|datetime-local|month|week|color)$/.test(el.type)) out.push(el.type);
    if (el === el.getRootNode().activeElement && el !== document.body && CONTROLS.has(r)) out.push('focused');
    return out;
  };

  // The fields the vault typed into, and what they held then: a page may draw the field
  // anew, or turn a password field into a text field to show it.
  const vaultFields = new WeakSet();
  const vaultValues = new Set();
  const fromVault = (target) => {
    const el = find(target);
    if (!el) return false;
    vaultFields.add(el);
    if (typeof el.value === 'string' && el.value) vaultValues.add(el.value);
    return true;
  };
  const isSecret = (el) => typeof el.value === 'string'
    && (el.type === 'password' || el.autocomplete === 'one-time-code' || vaultFields.has(el) || vaultValues.has(el.value));

  const value = (el, r) => {
    if (/^(input|textarea)$/.test(el.localName) && isSecret(el)) return el.value ? '(filled)' : '';
    if (el.localName === 'select') {
      const all = [...el.options];
      const text = (o) => clip(squash(o.label || o.text), 40);
      const picked = all.filter((o) => o.selected).map(text).join(', ');
      const more = all.length > 15 ? ` | … ${all.length} in all` : '';
      return `${picked} (options: ${all.slice(0, 15).map(text).join(' | ')}${more})`;
    }
    if (el.localName === 'input' && el.type === 'file') return [...el.files].map((f) => f.name).join(', ');
    if (/^(textbox|searchbox|spinbutton|slider|combobox)$/.test(r)) {
      if ('value' in el && typeof el.value === 'string') return clip(squash(el.value), 200);
      if (el.isContentEditable) return clip(content(el), 200);
      return squash(el.getAttribute('aria-valuetext') ?? el.getAttribute('aria-valuenow'));
    }
    if (el.localName === 'progress' || el.localName === 'meter') return String(el.value);
    return '';
  };

  // --- The snapshot -----------------------------------------------------------------

  const BR = { br: true };
  const screen = () => ({ left: 0, top: 0, right: innerWidth, bottom: innerHeight });
  const inView = (r, c = screen()) => r.bottom > c.top && r.right > c.left && r.top < c.bottom && r.left < c.right;
  /** What of a box is left on show by the one around it. */
  const within = (r, c) => ({ left: Math.max(r.left, c.left), top: Math.max(r.top, c.top), right: Math.min(r.right, c.right), bottom: Math.min(r.bottom, c.bottom) });

  /** What is in a node, as text pieces ({t, v}), breaks and nodes ({r, n, …, k}). */
  const walk = (n, ctx, out) => {
    if (n.nodeType === 3) {
      if (n.data.trim()) out.push({ t: n.data, v: ctx.v });
      else if (n.data) out.push({ t: ' ', v: ctx.v });
      return;
    }
    if (!isEl(n) || DROP.has(n.localName) || n === ctx.skip || ctx.count-- <= 0) return;
    const el = n;
    const s = style(el);
    let r = role(el);
    // Files are chosen through a hidden field behind a styled button on most pages.
    if (r === 'file input' && (s.display === 'none' || s.visibility !== 'visible' || el.getClientRects().length === 0)) {
      out.push(BR, { r, n: name(el, r), a: ['hidden: use upload', ...states(el, r)], ref: refOf(el), x: value(el, r), k: [], v: ctx.v }, BR);
      return;
    }
    if (gone(el, s)) return;
    if (el.localName === 'label' && el.control) {
      const field = el.control;
      const fr = role(field);
      if (field.getClientRects().length && style(field).visibility === 'visible') {
        // Its text names the field, which has a line of its own.
        const k = [];
        for (const c of kids(el)) walk(c, ctx, k);
        out.push(...k.filter((c) => c.ref));
        return;
      }
      if (fr === 'file input') return;
      // A styled label in place of a field that is not shown.
      out.push(BR, { r: fr, n: clip(content(el), 200), a: states(field, fr), ref: refOf(el), x: value(field, fr), k: [], v: inView(el.getBoundingClientRect()), control: true }, BR);
      return;
    }
    if (el.localName === 'br') {
      out.push(BR);
      return;
    }
    const seen = s.visibility === 'visible';
    const rect = el.getBoundingClientRect();
    const v = s.display === 'contents' ? ctx.v : inView(rect, s.position === 'fixed' ? undefined : ctx.clip);
    const block = !s.display.startsWith('inline') && s.display !== 'contents';
    const pointer = seen && s.cursor === 'pointer';
    if (!r && pointer && !ctx.pointer && !ctx.control && rect.width > 0 && el.localName !== 'label') r = 'clickable';
    else if (!r && !ctx.control && seen && el.tabIndex >= 0 && el.hasAttribute('tabindex')) r = 'clickable';
    if (el.localName === 'svg' && !name(el, r)) return;
    let control = CONTROLS.has(r) && seen;
    if (control && r === 'option' && ctx.control === 'listbox' && el.localName === 'option') return;
    const scroller =
      el !== document.body && el !== document.documentElement && el.scrollHeight > el.clientHeight + 40 &&
      /auto|scroll/.test(s.overflowY) && el.clientHeight > 40;
    const clips = s.overflowY !== 'visible' && s.display !== 'contents' && el !== document.body && el !== document.documentElement;
    const inner = { ...ctx, v, clip: clips ? within(rect, ctx.clip) : ctx.clip, pointer: ctx.pointer || pointer, control: control ? r : ctx.control };
    const k = [];
    if (r !== 'iframe' && el.localName !== 'select' && el.localName !== 'textarea' && el.localName !== 'svg' && el.localName !== 'canvas' && r !== 'textbox') {
      for (const c of kids(el)) walk(c, inner, k);
    }
    ctx.count = inner.count;
    if (!r && !scroller) {
      // Only a box: what is in it goes to the box around it.
      if (block) out.push(BR, ...k, BR);
      else out.push(...k);
      return;
    }
    if (!seen && !k.length) return;
    let label = clip(name(el, r), BY_CONTENT.has(r) ? 200 : 120);
    // Its name says the text in it: only the controls in it are left to show.
    const rest = control || r === 'heading' ? k.filter((c) => c.ref) : k;
    if (r === 'img' && !label && !control) return;
    const a = states(el, r);
    if (scroller) a.push('scrollable');
    const named = control || scroller || /^(iframe|canvas|video|dialog|alertdialog)$/.test(r);
    const node = { r: r || 'region', n: label, a, ref: named && seen ? refOf(el) : undefined, x: control ? value(el, r) : '', k: rest, v, control };
    if (r === 'link') node.u = el.getAttribute('href');
    if (r === 'iframe') node.frame = true;
    out.push(BR, node, BR);
  };

  /** Joins text pieces into lines and drops containers that only wrap one thing. */
  const tidy = (items) => {
    const out = [];
    let text = '', v = false;
    const flush = () => {
      const t = squash(text);
      if (t) out.push({ r: 'text', x: clip(t, 500), v, k: [], a: [] });
      text = '';
      v = false;
    };
    for (const i of items) {
      if (i.br) flush();
      else if (i.t !== undefined) {
        text += i.t;
        v ||= i.v && i.t !== ' ';
      } else {
        flush();
        i.k = tidy(i.k);
        const plain = !i.ref && !i.n && !i.a.length;
        if (/^(list|listitem|rowgroup|cell|gridcell|columnheader|rowheader|paragraph|group|img|figure|form|table|grid|article|complementary|region|strong|emphasis|code|term|definition|time)$/.test(i.r) && plain) {
          if (!i.k.length) continue;
          const keep = /^(listitem|table|grid|article|cell|gridcell|columnheader|rowheader)$/.test(i.r) && (i.k.length > 1 || i.r === 'cell');
          if (!keep) {
            out.push(...i.k);
            continue;
          }
        }
        if (!i.k.length && plain && !i.x) continue;
        out.push(i);
      }
    }
    flush();
    return out;
  };

  const describe = (i) => {
    if (i.r === 'text') return i.x;
    let s = i.r;
    if (i.n) s += ` "${i.n}"`;
    if (i.a.length) s += ` [${i.a.join(', ')}]`;
    if (i.ref) s += ` [${i.ref}]`;
    if (i.u && !i.n) s += ` ${clip(i.u, 80)}`;
    if (i.x) s += `: ${i.x}`;
    return s;
  };
  /** Everything in a short node on one line, or null when it does not fit one. */
  const oneLine = (items, sep) => {
    let s = '';
    for (const i of items) {
      let d;
      if (/^(cell|gridcell|columnheader|rowheader)$/.test(i.r)) {
        d = i.k.length ? oneLine(i.k, ', ') : describe(i);
        if (d === null) return null;
      } else if (i.k.length || i.frame) return null;
      else d = describe(i);
      s += (s ? sep : '') + d;
      if (s.length > 300) return null;
    }
    return s;
  };
  const print = (items, depth, out) => {
    for (const i of items) {
      const pad = '  '.repeat(Math.min(depth, 12)) + '- ';
      const line = { v: i.v, l: pad + (i.r === 'text' ? 'text: ' : '') + describe(i) };
      if (i.frame) line.f = i.ref;
      if (i.control) line.c = true;
      if (i.r === 'heading' && i.k.length === 1 && !i.k[0].k.length && i.k[0].n === i.n) {
        out.push({ ...line, c: true, l: `${pad}heading [${i.a.join(', ')}]: ${describe(i.k[0])}` });
        continue;
      }
      if (/^(row|listitem)$/.test(i.r) && !i.n && i.k.length) {
        const s = oneLine(i.k, i.r === 'row' ? ' | ' : ', ');
        if (s !== null) {
          out.push({ ...line, c: i.k.some(hasControl), v: i.v, l: `${pad}${i.r}: ${s}` });
          continue;
        }
      }
      if (i.k.length) line.l += ':';
      out.push(line);
      print(i.k, depth + 1, out);
    }
  };
  const hasControl = (i) => i.control || i.k.some(hasControl);

  const modal = () => {
    const all = [...document.querySelectorAll('dialog[open], [role=dialog], [role=alertdialog], [aria-modal=true]')];
    return all.filter((d) => (d.localName === 'dialog' ? d.matches(':modal') : d.getAttribute('aria-modal') === 'true') && shown(d)).pop();
  };

  const view = () => {
    const d = document.scrollingElement ?? document.documentElement;
    return { x: Math.round(scrollX), y: Math.round(scrollY), w: innerWidth, h: innerHeight, max: Math.max(0, Math.round((d?.scrollHeight ?? 0) - innerHeight)) };
  };

  /**
   * The lines of the page or of one element: {l: text, v: on screen, c: has a control,
   * f: the iframe's ref}. What is in frames is for the caller to add.
   */
  const snapshot = (from, target) => {
    next = Math.max(next, from);
    const root = target ? find(target) : document.body ?? document.documentElement;
    if (!root) return { missing: true, next };
    const ctx = () => ({ v: true, clip: screen(), pointer: false, control: '', count: 30000 });
    const items = [];
    // A modal dialog comes last in the page and first in what matters.
    const m = target ? null : modal();
    if (m) walk(m, ctx(), items);
    const all = { ...ctx(), skip: m };
    walk(root, all, items);
    const lines = [];
    print(tidy(items), 0, lines);
    if (all.count <= 0) lines.push({ v: true, l: '- … the page is too large to read whole: give selector for a part of it' });
    return { next, doc: docId, lines, view: view(), title: document.title, focus: document.hasFocus() };
  };

  // --- Acting -----------------------------------------------------------------------

  const say = (target) => {
    const el = find(target);
    if (!el) return null;
    const r = role(el) || el.localName;
    const n = clip(name(el, r) || content(el, 60), 60);
    return n ? `${r} "${n}"` : r;
  };
  const measure = (target, jump) => {
    const el = find(target);
    if (!el) return null;
    if (jump) el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    const r = el.getBoundingClientRect();
    const v = view();
    return [r.left, r.top, r.width, r.height, innerWidth, innerHeight, +(v.y > 0), +(v.y < v.max)];
  };
  const at = (x, y) => {
    let el = document.elementFromPoint(x, y);
    while (el?.shadowRoot) {
      const deeper = el.shadowRoot.elementFromPoint(x, y);
      if (!deeper || deeper === el) break;
      el = deeper;
    }
    return el;
  };
  const hits = (target, x, y) => {
    const el = find(target);
    const hit = at(x, y);
    return !!(el && hit && inside(hit, el));
  };
  /**
   * A point where a click reaches the element, inside bounds (left, top, right, bottom):
   * near (fx, fy) of its largest box, else at the first of a few other places. Without
   * one, what covers it.
   */
  const point = (target, fx, fy, bounds) => {
    const el = find(target);
    if (!el) return null;
    const boxes = [...el.getClientRects()].filter((r) => r.width >= 1 && r.height >= 1);
    if (!boxes.length) return { cover: '' };
    boxes.sort((a, b) => b.width * b.height - a.width * a.height);
    let cover = null;
    for (const r of boxes.slice(0, 4)) {
      const l = Math.max(r.left, bounds[0]), t = Math.max(r.top, bounds[1]);
      const w = Math.min(r.right, bounds[2]) - l, h = Math.min(r.bottom, bounds[3]) - t;
      if (w < 1 || h < 1) continue;
      for (const [a, b] of [[fx, fy], [0.5, 0.5], [0.15, 0.5], [0.85, 0.5], [0.5, 0.15], [0.5, 0.85], [0.1, 0.1], [0.9, 0.9]]) {
        const x = Math.round(l + w * a), y = Math.round(t + h * b);
        const hit = at(x, y);
        if (hit && inside(hit, el)) return { x, y };
        cover ??= hit;
      }
    }
    // A label passes its click on to its field.
    if (cover && el.labels && [...el.labels].some((lb) => inside(cover, lb))) {
      const r = boxes[0];
      return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) };
    }
    if (!cover) return { cover: '' };
    let c = cover;
    for (let e = cover; e; e = up(e)) if (/dialog/.test(role(e)) || e.id) { c = e; break; }
    const r = role(c);
    return { cover: `${r || c.localName}${c.id ? '#' + c.id : ''}${r && name(c, r) ? ` "${clip(name(c, r), 60)}"` : ''}` };
  };

  const change = (el) => {
    el.dispatchEvent(new Event('input', { bubbles: true, composed: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  };
  /** Focuses a field. `caret`: 'end', or 'all' to select what is in it. */
  const focus = (target, caret) => {
    const el = find(target);
    if (!el) return 'missing';
    if (!active() || !inside(active(), el)) {
      const field = el.localName === 'label' && el.control ? el.control : el;
      field.focus();
    }
    const a = active();
    if (!a || /^i?frame$/.test(a.localName)) return 'frame';
    if (typeof a.value === 'string' && a.select) {
      if (caret === 'all') a.select();
      else try { a.setSelectionRange(a.value.length, a.value.length); } catch { /* not a text field */ }
    } else if (a.isContentEditable) {
      const s = getSelection();
      s.selectAllChildren(a);
      if (caret !== 'all') s.collapseToEnd();
    }
    if (a.disabled || a.readOnly) return a.disabled ? 'disabled' : 'readonly';
    return a.isContentEditable || /^(input|textarea|select)$/.test(a.localName) ? 'ok' : 'other';
  };
  /** What an element is, if it is a control that takes no text; null for the rest. */
  const textless = (target) => {
    let el = find(target);
    if (el?.localName === 'label' && el.control) el = el.control;
    if (!el || el.isContentEditable) return null;
    const r = role(el);
    return /^(button|link|checkbox|radio|switch|menuitem|menuitemcheckbox|menuitemradio|tab|option|file input)$/.test(r) ? r : null;
  };
  /** Sets a field that takes no typing (a date, a colour, a slider); null for the rest. */
  const set = (target, text) => {
    const el = find(target);
    const kinds = { date: 'YYYY-MM-DD', time: 'HH:MM', 'datetime-local': 'YYYY-MM-DDTHH:MM', month: 'YYYY-MM', week: 'YYYY-Www', color: '#rrggbb', range: 'a number' };
    if (el?.localName !== 'input' || !kinds[el.type]) return null;
    const own = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
    const before = el.value;
    el.focus();
    own.call(el, text);
    if (el.value !== text && !(el.type === 'range' && +el.value === +text) && el.value.toLowerCase() !== text.toLowerCase()) {
      const got = el.value;
      own.call(el, before);
      return `a ${el.type} field takes ${kinds[el.type]}${el.type === 'range' ? ` from ${el.min || 0} to ${el.max || 100} in steps of ${el.step || 1}` : ''}, not ${JSON.stringify(text)}${got ? ` (nearest: ${got})` : ''}`;
    }
    change(el);
    return 'ok';
  };
  const select = (target, values) => {
    let el = find(target);
    if (!el) return { error: 'missing' };
    if (el.localName === 'label' && el.control) el = el.control;
    if (el.localName !== 'select') return { error: 'not a <select> list: click it, then click the option in the list that opens' };
    if (el.disabled) return { error: 'the list is disabled' };
    const all = [...el.options];
    const text = (o) => squash(o.label || o.text);
    const picked = [];
    for (const v of values) {
      const want = squash(v);
      const o = all.find((o) => o.value === v) ?? all.find((o) => text(o) === want) ?? all.find((o) => text(o).toLowerCase() === want.toLowerCase());
      if (!o) return { error: `no option ${JSON.stringify(v)}. Options: ${clip(all.map(text).join(' | '), 1500)}` };
      if (o.disabled) return { error: `the option ${JSON.stringify(text(o))} is disabled` };
      picked.push(o);
    }
    if (!el.multiple && picked.length !== 1) return { error: 'this list takes one option' };
    el.focus();
    for (const o of all) o.selected = picked.includes(o);
    change(el);
    return { picked: picked.map(text) };
  };
  /** The file field an element stands for: itself, its label's, or the one near it. */
  const fileField = (target) => {
    const el = find(target);
    if (!el) return null;
    const is = (e) => e?.localName === 'input' && e.type === 'file';
    if (is(el)) return el;
    if (is(el.control)) return el.control;
    for (let e = el; e; e = up(e)) {
      const all = (e.shadowRoot ?? e).querySelectorAll('input[type=file]');
      if (all.length === 1) return all[0];
      if (all.length > 1) return null;
    }
    return null;
  };

  /**
   * Drags with the events of HTML drag and drop, which a synthesized mouse does not set
   * off: the browser hands such a drag to the desktop. Null when what is at (x, y) is not
   * dragged that way; else whether the place at (x2, y2) took the drop. The mouse button
   * is down meanwhile, so the click its release would make is kept from the page.
   */
  let swallow = null;
  const dnd = async (x, y, x2, y2) => {
    let el = at(x, y);
    while (el && el.getAttribute('draggable') !== 'true') el = up(el);
    if (!el) return null;
    swallow = (e) => {
      e.stopImmediatePropagation();
      e.preventDefault();
    };
    addEventListener('click', swallow, true);
    const data = new DataTransfer();
    const pause = (ms) => new Promise((r) => setTimeout(r, ms));
    const send = (type, to, px, py, cancelable = true) =>
      to.dispatchEvent(new DragEvent(type, { bubbles: true, composed: true, cancelable, dataTransfer: data, clientX: px, clientY: py, screenX: px, screenY: py, button: 0, buttons: type === 'drop' || type === 'dragend' ? 0 : 1 }));
    if (!send('dragstart', el, x, y)) return null;
    await pause(60);
    let over = null, takes = false;
    for (let i = 1; i <= 10; i++) {
      const px = Math.round(x + ((x2 - x) * i) / 10), py = Math.round(y + ((y2 - y) * i) / 10);
      const to = at(px, py) ?? document.documentElement;
      send('drag', el, px, py);
      if (to !== over) {
        takes = !send('dragenter', to, px, py);
        if (over) send('dragleave', over, px, py, false);
        over = to;
      }
      takes = !send('dragover', to, px, py) || takes;
      await pause(25);
    }
    // Where it is let go, as things may have moved out of its way.
    const to = at(x2, y2) ?? over;
    takes = !send('dragover', to, x2, y2) || takes;
    if (takes) send('drop', to, x2, y2);
    else send('dragleave', to, x2, y2, false);
    send('dragend', el.isConnected ? el : document.documentElement, x2, y2, false);
    return takes;
  };
  const dndEnd = () => {
    if (swallow) removeEventListener('click', swallow, true);
    swallow = null;
    return true;
  };

  // --- Frames and scrolling ---------------------------------------------------------

  const frameRef = (from, el) => {
    next = Math.max(next, from);
    return { ref: el && /^i?frame$/.test(el.localName) ? refOf(el) : null, next };
  };
  const active = () => {
    let a = document.activeElement;
    while (a?.shadowRoot?.activeElement) a = a.shadowRoot.activeElement;
    return a;
  };

  /** Whether an element has room to scroll that way. */
  const room = (el, dx, dy) => {
    const s = style(el);
    const root = el === document.scrollingElement;
    const may = (o) => (root ? o !== 'hidden' && o !== 'clip' : /auto|scroll/.test(o));
    const left = (at, size, all, d) => (d > 0 ? at + size < all - 1 : at > 0);
    if (dy) return may(s.overflowY) && left(el.scrollTop, root ? innerHeight : el.clientHeight, el.scrollHeight, dy);
    return may(s.overflowX) && left(Math.abs(el.scrollLeft), root ? innerWidth : el.clientWidth, el.scrollWidth, dx);
  };
  /** What the wheel scrolls when it is turned over an element. */
  const scrollerOf = (el, dx, dy) => {
    const root = document.scrollingElement;
    for (let e = el; e; e = up(e)) if (e !== root && e !== document.body && room(e, dx, dy)) return e;
    return root && room(root, dx, dy) ? root : null;
  };
  let scroller = null;
  const scrolled = (dy) => {
    const e = scroller?.isConnected ? scroller : document.scrollingElement;
    if (!e) return { at: 0, max: 0 };
    const root = e === document.scrollingElement;
    const at = dy ? e.scrollTop : Math.abs(e.scrollLeft);
    const size = dy ? (root ? innerHeight : e.clientHeight) : root ? innerWidth : e.clientWidth;
    return { at: Math.round(at), max: Math.max(0, Math.round((dy ? e.scrollHeight : e.scrollWidth) - size)), size };
  };
  /**
   * Where to turn the wheel to scroll an element, or what is around it, or the page (or
   * its largest scrolling part, when the page itself does not scroll). Starts from the
   * pointer; x is null when no point on screen does it, end true when it is at its end.
   */
  const wheel = (target, dx, dy, mx, my) => {
    const el = target ? find(target) : null;
    if (target && !el) return { missing: true };
    const area = (e) => {
      const r = e.getBoundingClientRect();
      const w = Math.min(r.right, innerWidth) - Math.max(r.left, 0), h = Math.min(r.bottom, innerHeight) - Math.max(r.top, 0);
      return w > 0 && h > 0 ? w * h : 0;
    };
    const largest = (within) =>
      [...within.querySelectorAll('*')]
        .filter((e) => (e.scrollHeight > e.clientHeight + 1 || e.scrollWidth > e.clientWidth + 1) && e.clientHeight > 40 && room(e, dx, dy))
        .map((e) => [area(e), e]).sort((a, b) => b[0] - a[0])[0]?.[1] ?? null;
    const root = document.scrollingElement;
    if (el) scroller = (room(el, dx, dy) && el !== document.body ? el : null) ?? largest(el) ?? scrollerOf(el, dx, dy);
    // The page itself, at its end or not; a part of it only when the page never scrolls.
    else scroller = root && (room(root, dx, dy) || room(root, -dx, -dy)) ? root : largest(document);
    if (!scroller || !room(scroller, dx, dy)) return { end: true, ...scrolled(dy) };
    const r = scroller === root ? { left: 0, top: 0, right: innerWidth, bottom: innerHeight } : scroller.getBoundingClientRect();
    const l = Math.max(r.left, 0), t = Math.max(r.top, 0), w = Math.min(r.right, innerWidth) - l, h = Math.min(r.bottom, innerHeight) - t;
    const tries = [[mx, my]];
    for (const [a, b] of [[0.5, 0.5], [0.5, 0.25], [0.5, 0.75], [0.25, 0.5], [0.75, 0.5], [0.03, 0.5], [0.97, 0.5], [0.5, 0.95]]) tries.push([Math.round(l + w * a), Math.round(t + h * b)]);
    for (const [x, y] of tries) {
      const hit = x >= l && y >= t && x < l + w && y < t + h ? at(x, y) : null;
      if (hit && !/^i?frame$/.test(hit.localName) && scrollerOf(hit, dx, dy) === scroller) return { x, y, ...scrolled(dy) };
    }
    return { x: null, ...scrolled(dy) };
  };
  /** Scrolls what `wheel` found from script: by pixels, or to an end. */
  const scrollBy = (dx, dy) => {
    (scroller?.isConnected ? scroller : document.scrollingElement)?.scrollBy({ left: dx, top: dy, behavior: 'instant' });
    return true;
  };

  /** Resolves when the page has not changed for `quiet` ms, or after `max`. */
  const settle = (quiet, max) =>
    new Promise((done) => {
      let t;
      const end = () => {
        o.disconnect();
        clearTimeout(t);
        clearTimeout(m);
        done(true);
      };
      const o = new MutationObserver(() => {
        clearTimeout(t);
        t = setTimeout(end, quiet);
      });
      o.observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
      t = setTimeout(end, quiet);
      const m = setTimeout(end, max);
    });

  /** Whether each condition of a wait holds now. */
  const check = (text, not, target) => {
    const all = text || not ? squash(document.body?.innerText).toLowerCase() : '';
    const el = target ? find(target) : null;
    return [!text || all.includes(squash(text).toLowerCase()), !not || !all.includes(squash(not).toLowerCase()), !target || !!(el && shown(el))];
  };

  /** Draws the refs on the controls on screen, or takes them away. */
  let sheet = null;
  const labels = (on) => {
    sheet?.remove();
    sheet = null;
    if (!on) return 0;
    sheet = document.createElement('div');
    sheet.style.cssText = 'all:initial;position:fixed;inset:0;width:100%;height:100%;pointer-events:none;z-index:2147483647;background:none;border:0;margin:0;padding:0;overflow:hidden';
    const root = sheet.attachShadow({ mode: 'closed' });
    const colors = ['#d6336c', '#1971c2', '#2f9e44', '#e8590c', '#7048e8', '#0c8599'];
    let n = 0;
    for (const [num, weak] of refs) {
      const el = weak.deref();
      if (!el?.isConnected || !shown(el)) continue;
      const r = el.getBoundingClientRect();
      if (!inView(r) || /^(iframe|canvas|video|dialog)$/.test(el.localName)) continue;
      const hit = at(Math.min(Math.max(r.left + r.width / 2, 0), innerWidth - 1), Math.min(Math.max(r.top + r.height / 2, 0), innerHeight - 1));
      if (!hit || !(inside(hit, el) || inside(el, hit))) continue;
      const c = colors[n++ % colors.length];
      const box = document.createElement('div');
      box.style.cssText = `position:absolute;left:${r.left}px;top:${r.top}px;width:${r.width}px;height:${r.height}px;outline:2px solid ${c};outline-offset:-1px`;
      const tag = document.createElement('div');
      tag.textContent = 'e' + num;
      const above = r.top >= 14 ? r.top - 14 : r.top;
      tag.style.cssText = `position:absolute;left:${Math.max(0, r.left - 1)}px;top:${above}px;font:bold 11px/14px sans-serif;padding:0 3px;color:#fff;background:${c}`;
      root.append(box, tag);
    }
    document.documentElement.append(sheet);
    try {
      sheet.popover = 'manual';
      sheet.showPopover();
    } catch { /* no top layer here */ }
    return n;
  };

  globalThis.gx = {
    snapshot, say, measure, hits, point, focus, textless, fromVault, set, select, fileField, settle, check, labels, view, find, wheel, scrolled, scrollBy, dnd, dndEnd,
    frameAt: (from, x, y) => frameRef(from, at(x, y)),
    frameFocused: (from) => frameRef(from, active()),
    doc: () => docId,
    text: (target) => {
      const el = target ? find(target) : document.body;
      return el ? el.innerText ?? el.textContent : null;
    },
    click: (target) => {
      const el = find(target);
      el?.click();
      return !!el;
    },
    frame: (target) => {
      const el = find(target);
      return !el ? 'none' : !/^i?frame$/.test(el.localName) ? 'not a frame' : el.contentWindow || 'empty';
    },
    origin: (target) => {
      const el = find(target);
      if (!el) return null;
      const r = el.getBoundingClientRect(), s = style(el);
      return [r.left + el.clientLeft + parseFloat(s.paddingLeft || 0), r.top + el.clientTop + parseFloat(s.paddingTop || 0)];
    },
    has: (target) => {
      const el = find(target);
      const a = active();
      return !!(el && a && inside(a, el));
    },
    active: (target) => document.activeElement === find(target),
  };
})();
