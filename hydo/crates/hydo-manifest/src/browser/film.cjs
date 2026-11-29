// hydo's full-size frames of a walk (Milestone 399, `browser.explore.film: full`,
// docs/design/ui-exploration.md, `hydo report --video`).
//
// `browser.explore.film: full` loads this file with NODE_OPTIONS=--require into the walker
// (walk.mjs), into the read-back check (walk.mjs --read-back) and into the pass after a power cut
// (show.mjs). The walker does not change: this file watches what it does through playwright-core.
//
// - Before each action on an element (a click, a fill, a choice, a drag) it waits for the element,
//   scrolls it into view as Playwright's own action would, and measures the element's box and the
//   page's scroll position. When the page scrolled or changed its address since the last frame,
//   it saves a frame of the page as it is just before the action.
// - When the walker saves a frame of its filmstrip (film.jsonl, Milestone 334), this file saves a
//   full-size frame too, a JPEG of the viewport at 1.5 times its CSS size (1920 by 1080 for the
//   walk's 1280 by 720), and adds to the filmstrip's line: `full` (the frame), `aims` (each action
//   of the line with its kind, `box` and `point` in CSS pixels of the viewport, the `scroll`
//   position, and `before` when it has a frame of its own), `marks` (the boxes of the watched
//   error and busy elements in view), `scale`, `viewport`, and `fulls` (every full-size file of
//   the line with its size, for the controller's copy).
// - The steps of the walk's setup and of its sign-ins have no line of the walker. Each such step
//   on an element or a page gets its own line, `k: "setup-<n>"`, with a small frame and a full one
//   of the page after it.
//
// A frame is taken through a DevTools session of the page, so the page itself does not change.
// The page keeps its own size and device pixel ratio; only the capture is larger.
'use strict';
const fs = require('fs');
const path = require('path');

const script = path.basename(process.argv[1] || '');
const readBack = process.argv[2] === '--read-back';
const tag = script === 'show.mjs' ? 'show' : script !== 'walk.mjs' ? null : readBack ? 'check' : String(Number(process.argv[2] || 0));
if (tag === null) return;
let pw;
try {
  pw = require(require.resolve('playwright-core', { paths: [process.cwd()] }));
} catch {
  return;
}
if (!pw._instrumentation || typeof pw._instrumentation.addListener !== 'function') return;

const dir = process.env.HYDO_WEB_DIR || '/tmp/hydo/web';
const shots = path.join(dir, 'shots');
const FILM = path.join(shots, 'film.jsonl');
const watch = JSON.parse(process.env.HYDO_WEB_WATCH || '{}');
// the texts that every frame after a restart boxes: the `show` entries without a page
const walkCfg = JSON.parse(process.env.HYDO_WEB_WALK || '{}');
const afterTexts = (Array.isArray(walkCfg.show) ? walkCfg.show : []).filter((e) => !e.page).flatMap((e) => e.text || []);
fs.mkdirSync(shots, { recursive: true });
const stepOf = /^\d+$/.test(tag) ? Number(tag) : null;
// the capture's scale over CSS pixels and its JPEG quality; the small frame is the walker's own
const SCALE = 1.5;
const QUALITY = 75;
const SMALL = 0.375;
const appendFileSync = fs.appendFileSync;

const shortPath = (u) => {
  try {
    const x = new URL(u);
    return x.protocol === 'about:' ? u : x.pathname + x.search;
  } catch {
    return String(u || '');
  }
};
const round = (b) => (b ? { x: Math.round(b.x), y: Math.round(b.y), w: Math.round(b.width), h: Math.round(b.height) } : null);
const centre = (b) => (b ? { x: Math.round(b.x + b.w / 2), y: Math.round(b.y + b.h / 2) } : null);

// our own DevTools session of each page, made with the context's newCDPSession before this file
// wraps it, so that our captures are not taken for the walker's
let newCDP = null;
const sessions = new WeakMap();
async function session(page) {
  if (!sessions.has(page)) sessions.set(page, await newCDP.call(page.context(), page));
  return sessions.get(page);
}
async function viewport(page) {
  const cdp = await session(page);
  const m = await cdp.send('Page.getLayoutMetrics');
  return m.cssVisualViewport || m.visualViewport;
}
async function scrollOf(page) {
  try {
    const v = await viewport(page);
    return { x: Math.round(v.pageX), y: Math.round(v.pageY) };
  } catch {
    sessions.delete(page);
    return null;
  }
}
let seq = 0;
async function shot(page, scale, quality, name) {
  for (let i = 0; i < 2; i++) {
    try {
      const cdp = await session(page);
      const v = await viewport(page);
      const r = await cdp.send('Page.captureScreenshot', {
        format: 'jpeg',
        quality,
        clip: { x: v.pageX, y: v.pageY, width: v.clientWidth, height: v.clientHeight, scale },
      });
      const buf = Buffer.from(r.data, 'base64');
      fs.writeFileSync(path.join(shots, name), buf);
      return {
        file: name,
        bytes: buf.length,
        scroll: { x: Math.round(v.pageX), y: Math.round(v.pageY) },
        viewport: { w: Math.round(v.clientWidth), h: Math.round(v.clientHeight) },
      };
    } catch {
      sessions.delete(page); // a new document in another process: a new session, once
    }
  }
  return null;
}
// the watched error and busy elements in view, with their boxes and texts
async function marksOf(page) {
  const alerts = Array.isArray(watch.alert) ? watch.alert : [];
  const busy = Array.isArray(watch.busy) ? watch.busy : [];
  if (!alerts.length && !busy.length) return [];
  return page
    .evaluate(([alerts, busy]) => {
      const out = [];
      for (const [kind, list] of [['alert', alerts], ['busy', busy]]) {
        for (const s of list) {
          let els = [];
          try {
            els = document.querySelectorAll(s);
          } catch (_) {
            continue;
          }
          for (const e of els) {
            const r = e.getBoundingClientRect();
            const st = getComputedStyle(e);
            if (r.width < 2 || r.height < 2 || st.visibility === 'hidden' || st.display === 'none' || Number(st.opacity) === 0) continue;
            if (r.bottom < 0 || r.right < 0 || r.top > innerHeight || r.left > innerWidth) continue;
            out.push({ kind, x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height), text: (e.innerText || '').trim().replace(/\s+/g, ' ').slice(0, 200) });
            if (out.length >= 8) return out;
          }
        }
      }
      return out;
    }, [alerts, busy])
    .catch(() => []);
}
// the boxes of elements that show these texts, in view (show.mjs: the texts an entry names)
async function textBoxes(page, texts) {
  const out = [];
  for (const t of texts || []) {
    try {
      const loc = page.getByText(t).first();
      if (!(await loc.isVisible())) continue;
      await loc.scrollIntoViewIfNeeded({ timeout: 2000 }).catch(() => {});
      const b = round(await loc.boundingBox({ timeout: 2000 }));
      if (b) out.push({ kind: 'text', ...b, text: t });
    } catch (_) {
      /* not on the page */
    }
  }
  return out;
}

// the last full-size frame of each page: its file, scroll position and address
const last = new WeakMap();
async function full(page, texts) {
  const name = `full-${tag}-${String(++seq).padStart(3, '0')}.jpg`;
  const all = [...(texts || []), ...(tag === 'check' || tag === 'show' ? afterTexts : [])];
  const extra = all.length ? await textBoxes(page, all) : [];
  const s = await shot(page, SCALE, QUALITY, name);
  if (!s) return null;
  const marks = [];
  for (const m of [...(await marksOf(page)), ...extra]) {
    if (!marks.some((x) => x.x === m.x && x.y === m.y && x.w === m.w && x.h === m.h)) marks.push(m);
  }
  last.set(page, { file: s.file, scroll: s.scroll, url: page.url() });
  return { ...s, marks };
}
function fields(f, aims) {
  const fulls = {};
  if (f) fulls[f.file] = f.bytes;
  for (const a of aims) if (a.before) fulls[a.before.file] = a.before.bytes;
  const out = { full: f ? f.file : undefined, scale: SCALE, aims: aims.map(({ before, ...a }) => (before ? { ...a, before: before.file } : a)), fulls };
  if (f) Object.assign(out, { scroll: f.scroll, viewport: f.viewport, marks: f.marks });
  return out;
}

// the state of the lines: an action of the walker ('act': the walker read the page's tree and
// acts; its frame ends the line) or a step of the setup or a sign-in ('setup': each step is a line)
let mode = 'setup';
let aims = [];
let pending = null; // a setup step that waits for the frame of the page after it
let setupN = 0;
let extra = null; // what the walker's next filmstrip line gets
let lastAim = null;

function line(obj) {
  appendFileSync(FILM, JSON.stringify(obj) + '\n');
}
async function flush(after) {
  const p = pending;
  if (!p) return;
  pending = null;
  const f = after || (await full(p.page));
  const k = `setup-${++setupN}`;
  const small = await shot(p.page, SMALL, 50, `film-${tag}-${k}.jpg`);
  line({
    step: stepOf,
    k,
    file: small ? small.file : undefined,
    what: p.what,
    url: shortPath(p.page.url()),
    t: Date.now(),
    notes: [],
    bytes: small ? small.bytes : undefined,
    ...fields(f, [p.aim]),
  });
}

// the words of a step of the setup: `fill "Username" with "hydo"`, `click "Create Repository"`
function nameOf(loc) {
  const s = String(loc);
  const m = /getBy(?:Label|Placeholder|Text|Title|AltText)\('((?:\\.|[^'])*)'|getByRole\('[^']*', \{ name: '((?:\\.|[^'])*)'/.exec(s);
  return m ? (m[1] ?? m[2]).replace(/\\'/g, "'") : s.slice(0, 80);
}
function words(loc, m, args) {
  const n = JSON.stringify(nameOf(loc));
  if (['fill', 'type', 'pressSequentially'].includes(m)) {
    const v = String(args[0] ?? '');
    return /pass(word)?|secret|token/i.test(nameOf(loc)) ? `fill ${n} with a password` : `fill ${n} with ${JSON.stringify(v.length > 40 ? `${v.slice(0, 40)}…` : v)}`;
  }
  if (m === 'selectOption') {
    const o = args[0];
    const label = o && typeof o === 'object' && !Array.isArray(o) ? o.label ?? o.value ?? o.index : o;
    return `choose ${JSON.stringify(String(label))} in ${n}`;
  }
  if (m === 'press') return `press ${args[0]} in ${n}`;
  if (m === 'dragTo') return `drag ${n} to ${JSON.stringify(nameOf(args[0]))}`;
  if (m === 'dblclick') return `click ${n} twice`;
  if (m === 'check' || m === 'uncheck' || m === 'setChecked') return `${m === 'uncheck' ? 'uncheck' : 'check'} ${n}`;
  return `click ${n}`;
}
const optsAt = { fill: 1, type: 1, pressSequentially: 1, press: 1, selectOption: 1, setChecked: 1, dragTo: 1 };

async function aimAt(loc, m, args) {
  const page = loc.page();
  if (mode === 'setup' && pending) await flush();
  const o = args[optsAt[m] ?? 0] || {};
  const wait = typeof o.timeout === 'number' && o.timeout > 0 ? Math.min(o.timeout, 10000) : 10000;
  await loc.waitFor({ state: 'visible', timeout: wait }).catch(() => {});
  await loc.scrollIntoViewIfNeeded({ timeout: 2000 }).catch(() => {});
  const box = round(await loc.boundingBox({ timeout: 2000 }).catch(() => null));
  const scroll = await scrollOf(page);
  const was = last.get(page);
  let before = null;
  if (!was || !scroll || was.scroll.x !== scroll.x || was.scroll.y !== scroll.y || was.url !== page.url()) before = await full(page);
  const aim = { kind: m, box, point: centre(box), scroll };
  if (before) aim.before = before;
  if (m === 'dragTo' && args[0] && typeof args[0].boundingBox === 'function') {
    const to = round(await args[0].boundingBox({ timeout: 2000 }).catch(() => null));
    if (to) aim.to = centre(to);
  }
  return aim;
}
function note(page, aim, what) {
  lastAim = aim;
  if (mode === 'act') aims.push(aim);
  else pending = { page, aim, what };
}

let inside = false;
function wrapLocator(proto) {
  for (const m of ['click', 'dblclick', 'fill', 'press', 'pressSequentially', 'type', 'selectOption', 'check', 'uncheck', 'setChecked', 'tap', 'dragTo']) {
    const orig = proto[m];
    if (typeof orig !== 'function' || orig.__hydoFilm) continue;
    const f = async function (...args) {
      const o = args[optsAt[m] ?? 0] || {};
      if (inside || o.trial) return orig.apply(this, args);
      // the second click of the walk's double click stays as fast as a user's (its timeout is
      // 300 ms): no measurement, the box of the first click
      if (typeof o.timeout === 'number' && o.timeout <= 300 && lastAim) {
        note(this.page(), { ...lastAim, before: undefined, kind: m, again: true }, words(this, m, args));
        return orig.apply(this, args);
      }
      inside = true;
      let aim = null;
      try {
        aim = await aimAt(this, m, args);
      } catch (_) {
        aim = null;
      } finally {
        inside = false;
      }
      if (aim) note(this.page(), aim, words(this, m, args));
      return orig.apply(this, args);
    };
    f.__hydoFilm = true;
    proto[m] = f;
  }
  // the walker's action starts by reading the page's tree
  const snap = proto.ariaSnapshot;
  if (typeof snap === 'function' && !snap.__hydoFilm) {
    const f = async function (...args) {
      if (!inside && mode === 'setup' && String(this) === "locator('body')") {
        if (pending) await flush();
        mode = 'act';
        aims = [];
      }
      return snap.apply(this, args);
    };
    f.__hydoFilm = true;
    proto.ariaSnapshot = f;
  }
}
function wrapPage(proto) {
  for (const [m, said] of [
    ['goto', (u) => `open ${shortPath(u)}`],
    ['goBack', () => 'go back'],
    ['reload', () => 'reload the page'],
  ]) {
    const orig = proto[m];
    if (typeof orig !== 'function' || orig.__hydoFilm) continue;
    const f = async function (...args) {
      if (inside) return orig.apply(this, args);
      if (mode === 'setup' && pending) await flush();
      const r = await orig.apply(this, args);
      const aim = { kind: m, url: m === 'goto' ? shortPath(new URL(String(args[0]), this.url() || 'http://x/').href) : shortPath(this.url()) };
      note(this, aim, said(aim.url));
      return r;
    };
    f.__hydoFilm = true;
    proto[m] = f;
  }
}

// the walker's filmstrip frame: its small capture through its own DevTools session, then its line
async function beforeFilm(page) {
  inside = true;
  try {
    const f = await full(page);
    if (pending) await flush(f);
    extra = fields(f, mode === 'act' ? aims : []);
  } catch (_) {
    extra = null;
  } finally {
    inside = false;
  }
  aims = [];
}
fs.appendFileSync = function (p, data, ...rest) {
  if (extra && typeof p === 'string' && path.resolve(p) === FILM && typeof data === 'string') {
    try {
      const v = JSON.parse(data);
      data = JSON.stringify({ ...v, ...extra }) + '\n';
    } catch (_) {
      /* not one line of JSON: as it is */
    }
    extra = null;
    mode = 'setup';
  }
  return appendFileSync.call(this, p, data, ...rest);
};

let patched = false;
pw._instrumentation.addListener({
  runAfterCreateBrowserContext: async (context) => {
    const cproto = Object.getPrototypeOf(context);
    if (!newCDP) {
      newCDP = cproto.newCDPSession;
      cproto.newCDPSession = async function (page, ...rest) {
        const s = await newCDP.call(this, page, ...rest);
        const send = s.send.bind(s);
        s.send = async (method, params) => {
          if (!inside && method === 'Page.captureScreenshot' && params && params.clip && params.clip.scale === SMALL) await beforeFilm(page);
          return send(method, params);
        };
        return s;
      };
    }
    if (cproto.newPage.__hydoFilm) return;
    const np = cproto.newPage;
    cproto.newPage = async function (...args) {
      const page = await np.apply(this, args);
      if (!patched) {
        patched = true;
        wrapPage(Object.getPrototypeOf(page));
        wrapLocator(Object.getPrototypeOf(page.locator('body')));
      }
      return page;
    };
    cproto.newPage.__hydoFilm = true;
  },
});

// show.mjs: a frame of its own, with the boxes of the texts it names
globalThis.__hydoFilm = {
  async frame(page, k, what, texts, more = {}) {
    inside = true;
    try {
      const f = await full(page, texts);
      // the page's own opening is this line's action, not a line of its own
      let own = [];
      if (pending && pending.page === page && pending.aim.kind === 'goto') {
        own = [pending.aim];
        pending = null;
      } else if (pending) await flush(f);
      const small = await shot(page, SMALL, 50, `film-${tag}-${k}.jpg`);
      line({ step: stepOf, k, file: small ? small.file : undefined, what, url: shortPath(page.url()), t: Date.now(), notes: [], bytes: small ? small.bytes : undefined, ...more, ...fields(f, own) });
    } finally {
      inside = false;
    }
    mode = 'setup';
  },
  flush: () => flush(),
};
