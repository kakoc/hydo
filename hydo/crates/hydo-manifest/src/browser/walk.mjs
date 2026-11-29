// hydo's walker: a seeded walk through a web app's pages (Milestone 258,
// docs/design/ui-exploration.md, `browser.explore:` in hydo.yaml).
//
//   node walk.mjs <step> [<walk>] [<guest part of the schedule>]
//
// Each workload step runs one part of the walk in a fresh browser that keeps the cookies, the
// local storage and the page of the part before ($HYDO_WEB_DIR/walk/state.json). <walk> is the
// value of the schedule's I= token: <seed hex>[,n<actions>][,x<step>.<k>[-<last>]]...[,rec]; without it
// the walk is seed 0. Every action reads the page's accessibility tree (Playwright's
// ariaSnapshot) and draws what to do from its own stream (seed, step, k): click a link or a
// button, fill a text field with a seeded value, choose an option, press Enter, click twice, go
// back, reload, or wait. The element is chosen by rendezvous hashing of its role, name and place,
// so leaving one action out (x<step>.<k>) leaves the other actions' choices as they were. A time
// or a date in a name ("1 minute ago", "now", "2026-10-16 00:00:42") counts as one word for the
// choice (Milestone 264), so that a clock step, which changes such names, does not change which
// control the walk takes. When a menu or a dialog is open, an action most often acts in it
// (Milestone 267).
//
// The watcher (hook.cjs, loaded with NODE_OPTIONS=--require) watches every page as it watches a
// team's Playwright tests, and check.mjs judges what it saw. This file also writes the walk as a
// Playwright test, repro.spec.ts, which the controller copies into the run directory's screens/.
// With rec, the last step that takes an action also leaves a video and a Playwright trace there,
// and the walk repeats the actions that the same schedule without rec took, which the host writes
// to $HYDO_WEB_DIR/walk-script.txt, instead of choosing them again (Milestone 270). Every run
// prints each action it took as a `walk-act <step>.<k> <json>` line for that script.
//
// Since Milestone 334 every run keeps a filmstrip of the walk: after the page opens and after
// every action a small JPEG of the page (480×270, film-<step>-<k>.jpg) and one line in
// film.jsonl with the action's sentence, the page's path and what the watcher saw go wrong since
// the action before. Every step also records a Playwright trace, which the controller copies out
// only when the run fails (index line `only: failed`).
//
//   node walk.mjs --read-back <acked file>
//
// is the check `browser.read_back` (Milestone 334): it opens the pages that the configuration
// names, in a fresh browser with the walk's session (or after its setup steps, as in a recovery
// boot after a power cut), and looks there for every object whose id the server acknowledged in
// a write ($HYDO_ACKED's `<METHOD>:<path>=<id>` words). An object that no page shows is a
// finding. Exit 0: every object is shown, or none was to be looked for; 1: one is not.
//
// The configuration is $HYDO_WEB_WALK (JSON, written by the expansion of `browser.explore`):
//   start, actions, setup, avoid, within, values, settle_ms, quiet_ms, text, routes, read_back
import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
// playwright-core is loaded when a browser starts, so that `--read-back ... --list` runs without it
const chromium = { launch: async (o) => (await import('playwright-core')).chromium.launch(o) };

const dir = process.env.HYDO_WEB_DIR || '/tmp/hydo/web';
const cfg = JSON.parse(process.env.HYDO_WEB_WALK || '{}');
const readingBack = process.argv[2] === '--read-back';
const step = readingBack ? 0 : Number(process.argv[2] || 0);
const walk = parseWalk(readingBack ? '' : process.argv[3] || '');
const guest = readingBack ? '' : process.argv[4] || '';
const ackedFile = (readingBack ? process.argv[3] : process.argv[5]) || '';
const watch = JSON.parse(process.env.HYDO_WEB_WATCH || '{}');
const actions = walk.actions || cfg.actions || 10;
const settle = cfg.settle_ms ?? 700;
const quiet = cfg.quiet_ms ?? 3000;
const start = new URL(cfg.start || 'http://localhost:3000/');
const within = cfg.within || '/';
const avoid = (cfg.avoid || ['log ?out', 'sign ?out']).map((a) => new RegExp(a, 'i'));
// Milestone 390: the sign-in page, on which an account's `sign_in` steps sign in again (the
// accounts below), and the drags between lists (`drag`)
const signedOut = new RegExp(cfg.signed_out || '(^|/)(login|log-in|signin|sign-in|sign_in)(/|$)', 'i');
const drags = Array.isArray(cfg.drag) ? cfg.drag : [];
// Milestone 390: a schedule with a reaction to the walk (A=walk.action..., A=walk.write_acked...)
// gets the walk's records on the console as they happen; every other run prints what it printed
const reacting = /(^|\s)A=walk\./.test(guest);
// Milestone 396: the reload check (`reload_check`: the share of actions, in percent, after which
// a fresh load of the page must show what the walk's page shows), a second account whose walk
// runs beside the first one (`second`), and each browser's time zone and locale (`zone`, and
// `second.zone`). With `second.twin` the second browser repeats the first one's actions in its
// own zone, and the dates both saved must name the same local times. A walk without these keys
// runs as before.
const reloadCfg = cfg.reload_check || null;
const second = cfg.second || null;
const twin = !!(second && second.twin);
const contextZone = (z) => ({ locale: (z && z.locale) || 'en-US', timezoneId: (z && z.timezone) || 'UTC' });
const title = readingBack ? 'read back' : `walk step ${step}`;
globalThis.__hydoWalkTest = title; // the stub @playwright/test hands it to hook.cjs
const own = path.join(dir, 'walk');
const shots = path.join(dir, 'shots');
fs.mkdirSync(own, { recursive: true });
fs.mkdirSync(shots, { recursive: true });

function parseWalk(v) {
  const w = { seed: 0n, actions: 0, skip: new Set(), rec: false, recStep: undefined };
  if (!v) return w;
  const [seed, ...fields] = v.split(',');
  w.seed = BigInt(`0x${seed}`);
  for (const f of fields) {
    if (f === 'rec') w.rec = true;
    else if (/^rec\d+$/.test(f)) {
      // rec<step>: record that step (Milestone 267: the step of a failure)
      w.rec = true;
      w.recStep = Number(f.slice(3));
    } else if (f.startsWith('n')) w.actions = Number(f.slice(1));
    else if (f.startsWith('x')) {
      // x<step>.<k>, or x<step>.<k>-<last> (Milestone 264)
      const m = /^x(\d+)\.(\d+)(?:-(\d+))?$/.exec(f);
      if (m) for (let k = Number(m[2]); k <= Number(m[3] ?? m[2]); k++) w.skip.add(`${m[1]}.${k}`);
    }
  }
  return w;
}

// ------------------------------------------------------------------ the seeded streams
const M = (1n << 64n) - 1n;
function mix(z) {
  z = (z + 0x9e3779b97f4a7c15n) & M;
  z = ((z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n) & M;
  z = ((z ^ (z >> 27n)) * 0x94d049bb133111ebn) & M;
  return z ^ (z >> 31n);
}
function fnv(s) {
  let h = 0xcbf29ce484222325n;
  for (const b of Buffer.from(s)) {
    h ^= BigInt(b);
    h = (h * 0x100000001b3n) & M;
  }
  return h;
}
class Stream {
  constructor(s) {
    this.s = s;
  }
  next() {
    this.s = (this.s + 0x9e3779b97f4a7c15n) & M;
    return mix(this.s);
  }
  below(n) {
    return Number(this.next() % BigInt(n));
  }
}
const WALK_SALT = 0x5741_4c4b_c0ff_ee58n;
const streamOf = (k) => mix(walk.seed ^ WALK_SALT ^ mix((BigInt(step) << 20n) | BigInt(k)));
// Milestone 396: which account takes the k-th action of a step, and whether the reload check
// follows it, each from a stream of its own, so that leaving one action out (x<step>.<k>)
// changes neither for the others
const USER_SALT = 0x7573_6572_7332_0396n;
const RELOAD_SALT = 0x7265_6c6f_6164_0396n;
const drawOf = (salt, k) => mix(walk.seed ^ salt ^ mix((BigInt(step) << 20n) | BigInt(k)));

// ------------------------------------------------------------------ the accounts (Milestone 396)
// Each browser of the walk: the first account's, and with `second` the second account's. A
// browser has its own context (cookies, storage, time zone, locale), its own saved session
// between steps (walk/state.json, walk/state-b.json), its own sign-in steps and its own counts of
// the families it acted on. `who` is the account that acts now.
function account(id, c) {
  return {
    id,
    label: id === 'a' ? 'the first account' : 'the second account',
    setup: c.setup || [],
    signIn: Array.isArray(c.sign_in) && c.sign_in.length ? c.sign_in : null,
    zone: contextZone(c.zone),
    statePath: path.join(path.join(dir, 'walk'), id === 'a' ? 'state.json' : 'state-b.json'),
    uses: {},
    before: null,
    signIns: 0,
    slot: -1,
    page: null,
    context: null,
  };
}
const accounts = [account('a', cfg)];
if (second) accounts.push(account('b', second));
let who = accounts[0];
const userOf = (k) => (second && !twin && drawOf(USER_SALT, k) & 1n ? accounts[1] : accounts[0]);

// ------------------------------------------------------------------ records
const log = (line) => process.stdout.write(`hydo-web: ${line}\n`);
// Milestone 390: an assertion record of the walk, printed when it happens, so that a reaction
// acts inside a step: `A=walk.action#<k>@<step>+<ms>:kill-<svc>` at the k-th action that the
// walk starts from that step on, `A=walk.write_acked@<step>+<ms>:cut` after the first write that
// the server answered 2xx. The workload's other output reaches the console only at the step's
// end; in a run whose schedule has such a reaction the workload's shell writes each record to the
// console as it comes (browser.rs, the walk's `run`).
function record(id, msg, details) {
  if (!reacting) return;
  process.stdout.write(`HYDO-ASSERT ${JSON.stringify({ t: 'reachable', id, ok: true, msg, details })}\n`);
}
function event(ev) {
  fs.appendFileSync(path.join(dir, 'events.jsonl'), JSON.stringify({ t: Date.now(), ...ev }) + '\n');
}
function indexLine(file, why, extra = {}) {
  const index = path.join(shots, 'index.jsonl');
  let have = '';
  try {
    have = fs.readFileSync(index, 'utf8');
  } catch {
    have = '';
  }
  if (!have.split('\n').some((l) => l.includes(`"file":${JSON.stringify(file)}`))) {
    fs.appendFileSync(index, JSON.stringify({ file, test: title, url: '', why, ...extra }) + '\n');
  }
}

// ------------------------------------------------------------------ the filmstrip (Milestone 334)
// After the page opens and after every action: a JPEG of the viewport at three eighths of its size
// (480×270, a few kilobytes), taken through the page's DevTools session so that the page itself
// does not change, and one line in film.jsonl. The controller copies both out of the guest after
// the verdict, and at a power cut before the cut, so that `hydo report --html` shows the walk of
// the failing run action by action. A frame that cannot be taken (the page went away) keeps its
// line without a file.
const FILM = path.join(shots, 'film.jsonl');
const EVENTS = path.join(dir, 'events.jsonl');
let eventsRead = 0;
// a DevTools session per page (Milestone 396: a page per account)
const cdps = new WeakMap();
const shortPath = (u) => {
  try {
    const x = new URL(u);
    return x.protocol === 'about:' ? u : x.pathname + x.search;
  } catch {
    return String(u || '');
  }
};
function eventsSoFar() {
  try {
    eventsRead = fs.statSync(EVENTS).size;
  } catch {
    eventsRead = 0;
  }
}
// what the watcher (hook.cjs, in this process) recorded since the frame before: the errors, the
// failed requests and the error elements that appeared
function newNotes() {
  let buf;
  try {
    buf = fs.readFileSync(EVENTS);
  } catch {
    return [];
  }
  const text = buf.subarray(eventsRead).toString('utf8');
  const end = text.lastIndexOf('\n');
  if (end < 0) return [];
  eventsRead += Buffer.byteLength(text.slice(0, end + 1));
  const out = [];
  const what = { exception: 'uncaught exception', rejection: 'unhandled promise rejection', console: 'console.error' };
  for (const l of text.slice(0, end).split('\n')) {
    let e;
    try {
      e = JSON.parse(l);
    } catch {
      continue;
    }
    if (e.kind === 'error') out.push(`${what[e.what] || 'error'}: ${String(e.message).slice(0, 160)}`);
    else if (e.kind === 'request' && (e.status === undefined || e.status >= 500)) {
      out.push(`${e.method} ${e.path} ${e.status !== undefined ? `answered ${e.status}` : `got no answer (${e.error})`}`);
    } else if (e.kind === 'alert' && e.on) out.push(`error shown: ${String(e.text || e.selector).slice(0, 160)}`);
  }
  return out.slice(0, 8);
}
async function frame(page, k, what, extra = {}) {
  const name = `film-${readingBack ? 'check' : step}-${typeof k === 'number' ? String(k).padStart(3, '0') : k}${who.id !== 'a' && typeof k !== 'number' ? `-${who.id}` : ''}.jpg`;
  let file;
  for (let i = 0; i < 2 && !file; i++) {
    try {
      if (!cdps.has(page)) cdps.set(page, await page.context().newCDPSession(page));
      const cdp = cdps.get(page);
      const m = await cdp.send('Page.getLayoutMetrics');
      const v = m.cssVisualViewport || m.visualViewport;
      const r = await cdp.send('Page.captureScreenshot', {
        format: 'jpeg',
        quality: 50,
        clip: { x: v.pageX, y: v.pageY, width: v.clientWidth, height: v.clientHeight, scale: 0.375 },
      });
      const jpeg = Buffer.from(r.data, 'base64');
      fs.writeFileSync(path.join(shots, name), jpeg);
      file = name;
      extra = { ...extra, bytes: jpeg.length };
    } catch {
      cdps.delete(page); // a new document in another process: a new session, once
    }
  }
  // Milestone 396: a frame of the second account's browser names it
  if (who.id !== 'a' && !readingBack) extra = { user: who.id, ...extra };
  const line = { step: readingBack ? null : step, k, file, what, url: shortPath(page.url()), t: Date.now(), notes: newNotes(), ...extra };
  fs.appendFileSync(FILM, JSON.stringify(line) + '\n');
}

// The walk as Playwright code, for repro.spec.ts: each step's lines in walk/repro-<step>.json.
const code = [];
// Milestone 396: the second account's lines act on its own page, `pageB`
const forB = (l) => l.replace(/(^|[\s(])page\./g, '$1pageB.');
const emit = (...lines) => code.push(...(who.id === 'a' ? lines : lines.map(forB)));
const q = (s) => JSON.stringify(s);
const locate = (page, c) => (c.name ? page.getByRole(c.role, { name: c.name, exact: true }).nth(c.m) : page.getByRole(c.role).nth(c.j));
function locatorCode(c) {
  return c.name
    ? `page.getByRole(${q(c.role)}, { name: ${q(c.name)}, exact: true }).nth(${c.m})`
    : `page.getByRole(${q(c.role)}).nth(${c.j})`;
}

// ------------------------------------------------------------------ the page's controls
const CLICK = new Set(['link', 'button', 'menuitem', 'menuitemcheckbox', 'menuitemradio', 'tab', 'checkbox', 'radio', 'switch', 'option', 'treeitem']);
const FILL = new Set(['textbox', 'searchbox', 'spinbutton']);

function unquote(line) {
  // ariaSnapshot quotes a whole key in '...' when it needs it ('' is one ')
  const m = /^(\s*)- '(.*)'(:.*)?$/.exec(line);
  return m ? `${m[1]}- ${m[2].replace(/''/g, "'")}${m[3] || ''}` : line;
}

// A name as the walk's choice sees it: every time and date as <time> (Milestone 264). A memo's
// age ("now", "1 minute ago", "in 30 days") or a time stamp changes with the guest's clock, and a
// clock step would otherwise change the walk; the locator keeps the real name.
const TIMES = [
  /\b(?:just now|now|today|yesterday|tomorrow)\b/gi,
  /\b(?:less than |about |almost |over )?(?:a few|an?|\d+) (?:second|sec|minute|min|hour|day|week|month|year)s?(?: ago)?\b/gi,
  /\b\d{4}-\d{2}-\d{2}(?:[ T]\d{1,2}:\d{2}(?::\d{2})?)?\b/g,
  /\b\d{1,2}\/\d{1,2}\/\d{2,4}\b/g, // 11/15/2026 (Milestone 267: Memos's archived memos)
  /\b(?:jan|feb|mar|apr|may|jun|jul|aug|sep|sept|oct|nov|dec)[a-z]* \d{1,2}(?:, \d{4})?\b/gi,
  /\b\d{1,2}:\d{2}(?::\d{2})?(?: ?[ap]\.?m\.?)?(?![\w])/gi,
];
function timeless(name) {
  let n = name;
  for (const r of TIMES) n = n.replace(r, '<time>');
  return n.replace(/\bin <time>/gi, '<time>');
}

// What opens over a page: a dialog, a menu, a list of options. A user acts in the one that opened
// last (Milestone 267).
const OVERLAY = new Set(['dialog', 'alertdialog', 'menu', 'listbox']);

// The rows of a page (Milestone 390): a memo of Memos is an article with a link "now", a button
// "More" and its text, and a list's entries are list items. A control whose role and name repeat
// on the page, such as each memo's "More", is chosen by the text of its row, not by its place, so
// that a fault that changes the order of the rows (a clock step reorders Memos's memos) changes
// which row the walk takes only when the rows' texts change.
const ROW = new Set(['article', 'listitem', 'row', 'treeitem']);
// the words of a row that name it: the names and texts in it before a row inside it begins
const ROW_WORDS = 12;
const rowText = (words) => timeless(words.join(' ')).replace(/\s+/g, ' ').trim().slice(0, 120);

// The controls of an ariaSnapshot, in document order: {role, name, m (place among the same role
// and name), j (place among the same role), key, item and km (the name without its times, for a
// control whose role and key repeat the text of its row, and the place among the same role, key
// and item), url, disabled, over (the overlays it is in, numbered in document order)}.
function controls(snapshot) {
  const out = [];
  const byName = new Map();
  const byRole = new Map();
  const open = []; // the overlays around the line: {indent, id}
  const rows = []; // the rows around the line: {indent, words, closed}
  let overlays = 0;
  let last = null;
  for (const raw of snapshot.split('\n')) {
    const line = unquote(raw);
    const u = /^\s*- \/url: (.*)$/.exec(line);
    if (u && last) {
      last.url = u[1].trim().replace(/^"(.*)"$/, '$1');
      continue;
    }
    const m = /^(\s*)- ([a-z]+)(?: "((?:[^"\\]|\\.)*)")?((?: \[[^\]]*\])*)(?::\s*(.*))?$/.exec(line);
    if (!m) continue;
    const indent = m[1].length;
    while (open.length && open[open.length - 1].indent >= indent) open.pop();
    while (rows.length && rows[rows.length - 1].indent >= indent) rows.pop();
    const over = open.map((o) => o.id);
    if (OVERLAY.has(m[2])) open.push({ indent, id: ++overlays });
    const role = m[2];
    let name = '';
    try {
      name = m[3] === undefined ? '' : JSON.parse(`"${m[3]}"`);
    } catch {
      name = m[3] || '';
    }
    // the text after the colon: `- paragraph: beta memo`, `- text: "12.50"`
    let said = (m[5] || '').trim();
    if (/^".*"$/.test(said)) {
      try {
        said = JSON.parse(said);
      } catch {
        /* keep it as written */
      }
    }
    const row = rows.length ? rows[rows.length - 1] : null;
    if (row && !row.closed) for (const w of [name, said]) if (w && row.words.length < ROW_WORDS) row.words.push(w);
    if (ROW.has(role)) {
      for (const r of rows) r.closed = true;
      rows.push({ indent, words: name ? [name] : [], closed: false });
    }
    const j = byRole.get(role) || 0;
    byRole.set(role, j + 1);
    const key = `${role}\u0000${name}`;
    const n = byName.get(key) || 0;
    byName.set(key, n + 1);
    const tk = timeless(name);
    const c = { role, name, m: n, j, key: tk, item: '', km: 0, row, url: undefined, disabled: /\[disabled/.test(m[4] || ''), over };
    out.push(c);
    last = role === 'link' ? c : null;
  }
  // a role and key that repeat: the text of each one's row; then the place among the same three
  const keys = new Map();
  for (const c of out) keys.set(`${c.role}\u0000${c.key}`, (keys.get(`${c.role}\u0000${c.key}`) || 0) + 1);
  const byItem = new Map();
  for (const c of out) {
    if (keys.get(`${c.role}\u0000${c.key}`) > 1 && c.row) c.item = rowText(c.row.words);
    delete c.row;
    const ik = `${c.role}\u0000${c.key}\u0000${c.item}`;
    c.km = byItem.get(ik) || 0;
    byItem.set(ik, c.km + 1);
  }
  return out;
}

function allowed(c) {
  if (c.disabled) return false;
  if (avoid.some((r) => r.test(c.name))) return false;
  if (c.role === 'link' && c.url !== undefined) {
    let u;
    try {
      u = new URL(c.url, start);
    } catch {
      return false;
    }
    if (u.protocol !== 'http:' && u.protocol !== 'https:') return false;
    if (u.origin !== start.origin || !u.pathname.startsWith(within)) return false;
  }
  return true;
}

// A family of controls: the role, and the name with every number as # (the 30 day buttons of a
// calendar are one family, as the rows of a list are). The walk first chooses a family, then a
// control of it, so that a page with many alike controls does not hold the walk on them.
const family = (c) => `${c.role}\u0000${c.key.replace(/\d+/g, '#')}`;
// How often the walk acted on each family in this step. Milestone 258 carried the counts from
// step to step; once two walks parted, their counts parted, and so did every later choice of the
// walk. Since Milestone 267 each step starts with none, so a step that starts on the same page
// makes the same choices.
// (the counts are each account's own, `who.uses`, since Milestone 396)

// Three times in four the walk prefers the families it used least in the step, so that it
// reaches new pages instead of pressing the first button again; the fourth time any family may
// come again (a repeated click is a user too). Then rendezvous hashing, for the family and then
// the control: the one with the smallest hash of (stream, its key) wins, and it wins as long as
// it is on the page, whatever else is. A control that would not take the action (`ok`, Playwright's trial of it: hidden, covered, disabled) gives way to the next in the
// same order, at most TRIES of them; when none takes it, the result is null and the walk presses
// Escape, as a user does in a dialog that does not answer (Milestone 267: the unnamed buttons of
// Memos's "Link memo" dialog never took a click, and held a walk for 8 actions in a row).
const TRIES = 4;
async function choose(list, r, s, ok) {
  let pool = list;
  if (r.below(4) > 0) {
    const least = Math.min(...list.map((c) => who.uses[family(c)] || 0));
    pool = list.filter((c) => (who.uses[family(c)] || 0) === least);
  }
  const fams = [...new Set(pool.map(family))]
    .map((f) => [mix(s ^ fnv(f)), f])
    .sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0))
    .map(([, f]) => f);
  let first;
  let chosen;
  let tries = 0;
  for (const fam of fams) {
    for (const c of ranked(pool.filter((x) => family(x) === fam), mix(s))) {
      first ??= c;
      if (!ok || tries >= TRIES) break;
      tries++;
      if (await ok(c)) {
        chosen = c;
        break;
      }
    }
    if (chosen || !ok || tries >= TRIES) break;
  }
  const c = ok ? chosen : first;
  if (c) who.uses[family(c)] = (who.uses[family(c)] || 0) + 1;
  return c;
}

// The controls by rendezvous hashing, the winner first.
function ranked(list, s) {
  return list
    .map((c) => [mix(s ^ fnv(`${c.role}\u0000${c.key}\u0000${c.item}\u0000${c.km}`)), c])
    .sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0))
    .map(([, c]) => c);
}

function pick(list, s) {
  let best;
  let bestH;
  for (const c of list) {
    const h = mix(s ^ fnv(`${c.role}\u0000${c.key}\u0000${c.item}\u0000${c.km}`));
    if (bestH === undefined || h < bestH) {
      best = c;
      bestH = h;
    }
  }
  return best;
}

// The front of the page (Milestone 267): the controls of the overlay that opened last (a menu, a
// dialog, a list of options), which a user acts on next. Memos's share link sits behind Share,
// Manage share links, Create new link and its copy button, and an emoji behind Add reaction:
// each opens a few controls on a page of dozens, and a choice among all of them took the four in
// a row in 1 of 40 walks. Within the overlay, the controls that the action before made appear
// come first (the row of the share link that Create new link added). The front is read from the
// page alone. A front of the controls new on the whole page was tried and left out: it depends
// on two pages, and without its clock step Memos's seed 46 then took 38 of 72 actions otherwise.
const sig = (c) => `${c.role}\u0000${c.key}`;
// the controls of the snapshot before, in this step (each account's own, `who.before`)
function front(all) {
  const top = Math.max(0, ...all.flatMap((c) => c.over));
  if (top === 0) return [];
  const fresh = who.before ? all.filter((c) => !who.before.has(sig(c))) : [];
  const inside = all.filter((c) => c.over.includes(top));
  const newer = inside.filter((c) => fresh.includes(c));
  return newer.length && newer.length < inside.length ? newer : inside;
}

// Whether a text field takes text: Memos shows each memo's text as a read-only textbox, and a
// fill of it waited 3 s and did nothing (an eighth of Memos's actions before Milestone 267).
async function editable(page, list) {
  const out = [];
  for (const c of list) {
    if (await locate(page, c).isEditable({ timeout: 1000 }).catch(() => false)) out.push(c);
  }
  return out;
}

// ------------------------------------------------------------------ values to type
const TEXT = [
  'hydo',
  'Hello from hydo',
  '',
  ' ',
  'a'.repeat(300),
  'Ünïcödé ✓ 日本語 🙂',
  '<b>bold</b> & "quotes"',
  "it's",
  '0',
  '-1',
  '12.50',
  '#tag',
  '**bold** and a list:\n- one\n- two',
];
const BY_TYPE = {
  email: ['hydo@example.com', 'not-an-email', ''],
  number: ['0', '1', '-1', '999999999', '1.5', ''],
  password: ['hydo-pass-1', ''],
  date: ['2026-01-01', '1970-01-01', '2099-12-31'],
  'datetime-local': ['2026-01-01T00:00', '1970-01-01T00:00', '2099-12-31T23:59'],
  time: ['00:00', '12:30', '23:59'],
  url: ['https://example.com/', 'not a url', ''],
  tel: ['+1 555 0100', '0', ''],
  color: ['#000000', '#ff0000'],
};
const watched = (cfg.text || []).map((t) => t.toLowerCase());
function valueFor(type, r) {
  const pool = (BY_TYPE[type] || [...TEXT, ...(cfg.values || [])]).filter((v) => !watched.some((w) => v.toLowerCase().includes(w)));
  return pool[r.below(pool.length)];
}

// ------------------------------------------------------------------ the actions
const KINDS = [
  ['click', 12],
  ['fill', 6],
  ['commit', 4],
  ['submit', 2],
  ['double', 2],
  ['select', 2],
  ['back', 1],
  ['reload', 1],
  ['home', 1],
  ['wait', 1],
  ['drag', 3],
];
const T = { timeout: 3000 };
// the largest video or trace that the controller copies out (hydo-control's screens::FILE_MAX,
// Milestone 334: 640 KiB before, when a run copied at most 1 MiB of files in all)
const RECORDING_MAX = 3 * 1024 * 1024;
// the names of controls that only close an overlay
const DISMISS = /^(close|cancel|dismiss|skip|not now|no thanks|×|✕)$/i;
// the names of buttons that commit what a form holds
const COMMIT = /^(save|submit|create|send|post|update|confirm|ok|done|apply|publish|place)\b/i;

// Milestone 390: a check box, a radio button or a switch that a styled label covers. Vikunja's
// done check boxes are an <input class="is-sr-only"> inside a <label> that draws the box, and
// the input takes no click of its own; a user clicks the label.
const TOGGLE = new Set(['checkbox', 'radio', 'switch']);
const LABEL_OF = '(e) => (e.labels && e.labels[0]) || e.closest("label")';
async function labelOf(page, c) {
  if (!TOGGLE.has(c.role)) return null;
  try {
    const h = await locate(page, c).evaluateHandle((e) => (e.labels && e.labels[0]) || e.closest('label'), null, { timeout: 1000 });
    return h.asElement();
  } catch {
    return null;
  }
}
const labelCode = (loc) => `await ${loc}.evaluateHandle(${LABEL_OF}).then((l) => l.asElement().click());`;

// Milestone 390: drag and drop between lists. Each entry of `drag` names the items that can be
// dragged and the places they can be dropped on, as CSS selectors (Vikunja's Kanban cards and
// buckets: {items: .kanban-card, into: .bucket .tasks}). An item is chosen by its text, a place
// by its place among the places; the place that holds the item is left out.
const textKey = (t) => timeless(String(t || '').replace(/\s+/g, ' ').trim()).slice(0, 120);
async function dragsOn(page) {
  const out = [];
  for (const [ri, d] of drags.entries()) {
    let info;
    try {
      info = await page.evaluate(
        ({ items, into }) => {
          const is = [...document.querySelectorAll(items)];
          const zs = [...document.querySelectorAll(into)];
          return { items: is.map((e) => e.innerText || e.textContent || ''), home: is.map((e) => zs.findIndex((z) => z.contains(e))), zones: zs.length };
        },
        { items: d.items, into: d.into },
      );
    } catch {
      continue;
    }
    if (info.items.length === 0 || info.zones < 2) continue;
    const seen = new Map();
    const items = info.items.map((t, i) => {
      const key = textKey(t);
      const n = seen.get(key) || 0;
      seen.set(key, n + 1);
      return { ri, i, key, n, home: info.home[i] };
    });
    out.push({ ri, items, zones: info.zones });
  }
  return out;
}
const dragCode = (d, i, z) => `await page.locator(${q(d.items)}).nth(${i}).dragTo(page.locator(${q(d.into)}).nth(${z}));`;

// No control of the chosen ones takes a click: press Escape, which closes a menu or a dialog
async function escape(page) {
  const lines = [];
  const act = { do: 'escape' };
  let what = 'press Escape (no control took the click)';
  try {
    await page.keyboard.press('Escape');
    lines.push("await page.keyboard.press('Escape');");
  } catch (e) {
    const why = String((e && e.message) || e).split('\n')[0].slice(0, 120);
    what += `: not done (${why})`;
    lines.push(`// not done in hydo's run: ${why}`);
  }
  await page.waitForTimeout(settle);
  lines.push(`await page.waitForTimeout(${settle});`);
  return { what, lines, act };
}

// A control as the script of a recording replay names it (Milestone 270): its role and accessible
// name, its place among the controls of that role and name (m) or of that role (j, without a
// name), and the name without its times with its place (key, km)
const ctl = (c) => ({ role: c.role, name: c.name, m: c.m, j: c.j, key: c.key, ...(c.item ? { item: c.item } : {}), km: c.km });

async function act(page, k) {
  const r = new Stream(streamOf(k));
  let snap = '';
  try {
    snap = await page.locator('body').ariaSnapshot({ timeout: 5000 });
  } catch {
    snap = '';
  }
  const seen = controls(snap).filter(allowed);
  const ahead = front(seen);
  who.before = new Set(seen.map(sig));
  const ks = r.next();
  // seven times in eight the action stays in the overlay, when it has a control to act on (an
  // action elsewhere closes it); the draw comes from the action's own stream. There the walk does
  // not leave the page (back, reload, the start page): a user finishes what opened first
  let all = seen;
  let atFront = false;
  if (ahead.length && mix(ks ^ fnv('\u0000front')) % 8n > 0n) {
    const fe = await editable(page, ahead.filter((c) => FILL.has(c.role)));
    if (fe.length || ahead.some((c) => CLICK.has(c.role) || c.role === 'combobox')) {
      all = ahead;
      atFront = true;
    }
  }
  // In an overlay, three times in four the walk leaves out the controls that only close it
  // (Close, Cancel): a dialog's purpose is behind its other controls. Memos's Manage share links
  // dialog has Close and Create new link, and 3 of 4 walks that opened it closed it at once.
  if (atFront && mix(ks ^ fnv('\u0000stay')) % 4n > 0n) {
    const stay = all.filter((c) => !DISMISS.test(c.name.trim()));
    if (stay.some((c) => CLICK.has(c.role) || c.role === 'combobox' || FILL.has(c.role))) all = stay;
  }
  const clickable = all.filter((c) => CLICK.has(c.role));
  const fillable = await editable(page, all.filter((c) => FILL.has(c.role)));
  // Milestone 390: the drags the page allows, read only for a manifest with `drag` and never in
  // an overlay
  const draggable = drags.length && !atFront ? await dragsOn(page) : [];
  const have = {
    click: clickable.length > 0,
    fill: fillable.length > 0,
    commit: fillable.length > 0,
    submit: fillable.length > 0,
    double: all.some((c) => c.role === 'button'),
    select: all.some((c) => c.role === 'combobox'),
    back: !atFront,
    reload: !atFront,
    home: !atFront,
    wait: true,
    drag: draggable.length > 0,
  };
  // whether a control takes a click: Playwright's trial of it, without the click; a check box
  // that its label covers takes it through the label (Milestone 390)
  const via = new Map();
  const clicks = async (c) => {
    if (await locate(page, c).click({ trial: true, timeout: 500 }).then(() => true, () => false)) return true;
    const l = await labelOf(page, c);
    if (l && (await l.click({ trial: true, timeout: 500 }).then(() => true, () => false))) {
      via.set(c, l);
      return true;
    }
    return false;
  };
  // The kind by weighted rendezvous hashing (Milestone 264): each kind the page allows scores
  // -ln(u)/weight, with u from the action's stream and the kind's name, and the lowest wins. So a
  // kind that the page allows or not (a select on one page and not on the next) changes the
  // choice only when it wins; a roll over the sum of the weights moved every other kind with it,
  // and a clock step that changed the page changed the rest of the walk.
  const kinds = KINDS.filter(([kind]) => have[kind]);
  let kind = kinds[0][0];
  let best;
  for (const [kd, w] of kinds) {
    const u = (Number(mix(ks ^ fnv(kd)) >> 11n) + 0.5) / 2 ** 53;
    const score = -Math.log(u) / w;
    if (best === undefined || score < best) {
      best = score;
      kind = kd;
    }
  }
  const s2 = r.next();
  const lines = [];
  let what;
  // the action as the script of a recording replay reads it (Milestone 270)
  const done = { do: kind };
  try {
    if (kind === 'click' || kind === 'double') {
      const list = kind === 'double' ? all.filter((c) => c.role === 'button') : clickable;
      const c = await choose(list, r, s2, clicks);
      if (!c) return escape(page);
      done.c = ctl(c);
      const loc = locatorCode(c);
      what = `${kind === 'double' ? 'click twice' : 'click'} ${c.role} ${q(c.name)}`;
      const el = locate(page, c);
      if (kind === 'double') {
        // two clicks as fast as a user's double click on a submit button: the second may find the
        // button gone or disabled, which is the page handling it
        await el.click(T);
        await el.click({ timeout: 300 }).catch(() => {});
        lines.push(`await ${loc}.click();`, `await ${loc}.click({ timeout: 300 }).catch(() => {});`);
      } else if (via.has(c)) {
        done.c.via = 'label';
        what = `click the label of ${c.role} ${q(c.name)}`;
        await via.get(c).click(T);
        lines.push(labelCode(loc));
      } else {
        await el.click(T);
        lines.push(`await ${loc}.click();`);
      }
    } else if (kind === 'fill' || kind === 'submit' || kind === 'commit') {
      const c = await choose(fillable, r, s2);
      done.c = ctl(c);
      const el = c.name ? page.getByRole(c.role, { name: c.name, exact: true }).nth(c.m) : page.getByRole(c.role).nth(c.j);
      const type = await el.evaluate((e) => (e.tagName === 'INPUT' ? e.type : e.tagName.toLowerCase()), null, T);
      const v = valueFor(type, r);
      done.value = v;
      const loc = locatorCode(c);
      await el.fill(v, T);
      lines.push(`await ${loc}.fill(${q(v)});`);
      what = `fill ${c.role} ${q(c.name)} with ${q(v.length > 40 ? `${v.slice(0, 40)}…` : v)}`;
      if (kind === 'submit') {
        await el.press('Enter', T);
        lines.push(`await ${loc}.press('Enter');`);
        what += ' and press Enter';
      } else if (kind === 'commit') {
        // fill, then the button that commits it (Save, Submit, Create, Add, ...), read from the
        // page as it is after the fill: a form often enables its button only then
        await page.waitForTimeout(100);
        let after = '';
        try {
          after = await page.locator('body').ariaSnapshot({ timeout: 5000 });
        } catch {
          after = '';
        }
        const commits = controls(after)
          .filter(allowed)
          .filter((x) => x.role === 'button' && COMMIT.test(x.name));
        if (commits.length) {
          const b = pick(commits, r.next());
          done.then = ctl(b);
          const bl = locatorCode(b);
          const be = b.name ? page.getByRole(b.role, { name: b.name, exact: true }).nth(b.m) : page.getByRole(b.role).nth(b.j);
          lines.push('await page.waitForTimeout(100);', `await ${bl}.click();`);
          what += ` and click ${b.role} ${q(b.name)}`;
          await be.click(T);
        }
      }
    } else if (kind === 'select') {
      const c = await choose(all.filter((x) => x.role === 'combobox'), r, s2, clicks);
      if (!c) return escape(page);
      done.c = ctl(c);
      const el = locate(page, c);
      const n = await el.evaluate((e) => (e.tagName === 'SELECT' ? e.options.length : 0), null, T);
      const loc = locatorCode(c);
      if (n > 0) {
        const i = r.below(n);
        done.index = i;
        await el.selectOption({ index: i }, T);
        lines.push(`await ${loc}.selectOption({ index: ${i} });`);
        what = `choose option ${i} of ${c.role} ${q(c.name)}`;
      } else {
        done.do = 'click';
        await el.click(T);
        lines.push(`await ${loc}.click();`);
        what = `click ${c.role} ${q(c.name)}`;
      }
    } else if (kind === 'drag') {
      // the entry, the item by its text and the place by rendezvous, from the action's stream
      const d = draggable[Number(mix(s2 ^ fnv('\u0000drag')) % BigInt(draggable.length))];
      const it = ranked(d.items.map((x) => ({ role: 'drag', key: x.key, item: '', km: x.n, x })), s2)[0].x;
      const zones = [...Array(d.zones).keys()].filter((z) => z !== it.home);
      const z = zones.length ? ranked(zones.map((n) => ({ role: 'zone', key: String(n), item: '', km: 0, n })), r.next())[0].n : it.home;
      const rule = drags[d.ri];
      done.drag = { rule: d.ri, key: it.key, n: it.n, into: z };
      what = `drag ${q(it.key.slice(0, 40))} (${rule.items}) to the ${ordinal(z)} ${rule.into}`;
      await page.locator(rule.items).nth(it.i).dragTo(page.locator(rule.into).nth(z), T);
      lines.push(dragCode(rule, it.i, z));
    } else if (kind === 'back') {
      what = 'go back';
      await page.goBack({ timeout: 10000 });
      lines.push('await page.goBack();');
    } else if (kind === 'reload') {
      what = 'reload the page';
      await page.reload({ timeout: 10000 });
      lines.push('await page.reload();');
    } else if (kind === 'home') {
      what = `open ${start.pathname}`;
      await page.goto(start.href, { timeout: 10000 });
      lines.push(`await page.goto(${q(start.pathname + start.search)});`);
    } else {
      const ms = [1000, 2000, 5000][r.below(3)];
      done.ms = ms;
      what = `wait ${ms / 1000} s`;
      await page.waitForTimeout(ms);
      lines.push(`await page.waitForTimeout(${ms});`);
    }
  } catch (e) {
    // the control went away or never became ready: the action is part of the walk all the same
    const why = String((e && e.message) || e).split('\n')[0].slice(0, 120);
    what = `${what || kind}: not done (${why})`;
    lines.push(`// not done in hydo's run: ${why}`);
    done.failed = true;
  }
  await page.waitForTimeout(settle);
  lines.push(`await page.waitForTimeout(${settle});`);
  return { what, lines, act: done };
}

// ------------------------------------------------------------------ the recording replay
// A walk with rec repeats the actions of the run it replays (Milestone 270). Recording costs the
// browser time, so the pages answer later, and a walk that chose its actions again from what the
// pages showed took other actions than the failing run: two of Memos's share-link walks passed
// when recorded (Milestone 267). The schedule `I=<walk>,rec[<step>]` means the actions that the
// same schedule without rec took. Each run prints them, one `walk-act <step>.<k> <json>` line per
// action, and the host writes those lines of the run without rec to SCRIPT before the workload
// starts. An action finds its control by the same role and accessible name, and the same place
// among the controls of that name; a control that is not there is left out with a line that says
// so, and nothing takes its place.
const SCRIPT = path.join(dir, 'walk-script.txt');
// how long a replayed action waits for its control to appear: a recorded page answers later
const FIND_MS = 10000;
function readScript() {
  if (!walk.rec) return null;
  let text;
  try {
    text = fs.readFileSync(SCRIPT, 'utf8');
  } catch {
    return null;
  }
  const out = new Map();
  for (const line of text.split('\n')) {
    const m = /^(\d+\.\d+) (\{.*\})$/.exec(line.trim());
    if (!m) continue;
    try {
      out.set(m[1], JSON.parse(m[2]));
    } catch {
      /* a line cut short: the action counts as not in the script */
    }
  }
  return out;
}
const script = readScript();

const ordinal = (i) => {
  const n = i + 1;
  const t = n % 100;
  const u = n % 10;
  return `${n}${t >= 11 && t <= 13 ? 'th' : u === 1 ? 'st' : u === 2 ? 'nd' : u === 3 ? 'rd' : 'th'}`;
};
const named = (c) => (c.name ? `${c.role} ${q(c.name)}${c.m ? ` (the ${ordinal(c.m)} of that name)` : ''}` : `the ${ordinal(c.j)} ${c.role} without a name`);

// The control of a scripted action: the same role, name and place, once it is visible. A name
// with a time in it ("1 minute ago") may read otherwise, because the clock moved on while the
// browser recorded; then the control with the same name without its times and the same place
// among them is the same control, as the walk's own choice counts them (Milestone 264).
async function findCtl(page, c) {
  if (c.item) {
    // Milestone 390: a control of a row is found by its row's text, as the walk chose it
    const until = Date.now() + FIND_MS;
    for (;;) {
      let snap = '';
      try {
        snap = await page.locator('body').ariaSnapshot({ timeout: 5000 });
      } catch {
        snap = '';
      }
      const x = controls(snap).find((y) => y.role === c.role && y.key === c.key && y.item === c.item && y.km === c.km);
      if (x) return x;
      if (Date.now() >= until) return null;
      await page.waitForTimeout(500);
    }
  }
  try {
    await locate(page, c).waitFor({ state: 'visible', timeout: FIND_MS });
    return c;
  } catch {
    /* not there as it was named */
  }
  if (!c.name || timeless(c.name) === c.name) return null;
  let snap = '';
  try {
    snap = await page.locator('body').ariaSnapshot({ timeout: 5000 });
  } catch {
    return null;
  }
  return controls(snap).find((x) => x.role === c.role && x.key === c.key && x.item === (c.item || '') && x.km === c.km) || null;
}

const LEFT_OUT = `not on the page within ${FIND_MS / 1000} s; the run that this replays acted on it here, so the replay leaves the action out and takes no other control`;

async function replay(page, a) {
  const lines = [];
  const done = { ...a };
  delete done.failed;
  let what = a.do;
  const missing = (c, verb) => {
    done.missing = true;
    what = `${verb} ${named(c)}: ${LEFT_OUT}`;
    lines.push(`// left out in hydo's recording replay: ${named(c)} was not on the page`);
  };
  const renamed = (c, was) => (c.name !== was.name ? ` (named ${q(was.name)} in the run that this replays)` : '');
  try {
    if (a.do === 'click' || a.do === 'double') {
      const verb = a.do === 'double' ? 'click twice' : 'click';
      const c = await findCtl(page, a.c);
      if (!c) missing(a.c, verb);
      else {
        const loc = locatorCode(c);
        const el = locate(page, c);
        const label = a.c.via === 'label' ? await labelOf(page, c) : null;
        what = `${label ? 'click the label of' : verb} ${c.role} ${q(c.name)}${renamed(c, a.c)}`;
        if (label) {
          await label.click(T);
          lines.push(labelCode(loc));
        } else {
          await el.click(T);
          lines.push(`await ${loc}.click();`);
        }
        if (a.do === 'double') {
          await el.click({ timeout: 300 }).catch(() => {});
          lines.push(`await ${loc}.click({ timeout: 300 }).catch(() => {});`);
        }
      }
    } else if (a.do === 'fill' || a.do === 'submit' || a.do === 'commit') {
      const c = await findCtl(page, a.c);
      if (!c) missing(a.c, 'fill');
      else if (a.value === undefined) {
        what = `fill ${named(c)}: not done (the run that this replays typed no value)`;
      } else {
        const loc = locatorCode(c);
        const el = locate(page, c);
        const v = a.value;
        what = `fill ${c.role} ${q(c.name)}${renamed(c, a.c)} with ${q(v.length > 40 ? `${v.slice(0, 40)}…` : v)}`;
        await el.fill(v, T);
        lines.push(`await ${loc}.fill(${q(v)});`);
        if (a.do === 'submit') {
          await el.press('Enter', T);
          lines.push(`await ${loc}.press('Enter');`);
          what += ' and press Enter';
        } else if (a.do === 'commit') {
          await page.waitForTimeout(100);
          lines.push('await page.waitForTimeout(100);');
          if (a.then) {
            const b = await findCtl(page, a.then);
            if (!b) {
              done.missing = true;
              what += ` and click ${named(a.then)}: ${LEFT_OUT}`;
              lines.push(`// left out in hydo's recording replay: ${named(a.then)} was not on the page`);
            } else {
              lines.push(`await ${locatorCode(b)}.click();`);
              what += ` and click ${b.role} ${q(b.name)}`;
              await locate(page, b).click(T);
            }
          }
        }
      }
    } else if (a.do === 'select') {
      const c = await findCtl(page, a.c);
      if (!c) missing(a.c, 'choose an option of');
      else {
        await locate(page, c).selectOption({ index: a.index }, T);
        lines.push(`await ${locatorCode(c)}.selectOption({ index: ${a.index} });`);
        what = `choose option ${a.index} of ${c.role} ${q(c.name)}`;
      }
    } else if (a.do === 'drag') {
      // Milestone 390: the same item by its text, onto the same place
      const rule = drags[a.drag.rule];
      const on = rule ? (await dragsOn(page)).find((d) => d.ri === a.drag.rule) : null;
      const it = on && on.items.find((x) => x.key === a.drag.key && x.n === a.drag.n);
      if (!it || a.drag.into >= on.zones) {
        done.missing = true;
        what = `drag ${q(a.drag.key.slice(0, 40))}: ${LEFT_OUT}`;
        lines.push(`// left out in hydo's recording replay: the item ${q(a.drag.key.slice(0, 40))} or its place was not on the page`);
      } else {
        what = `drag ${q(it.key.slice(0, 40))} (${rule.items}) to the ${ordinal(a.drag.into)} ${rule.into}`;
        await page.locator(rule.items).nth(it.i).dragTo(page.locator(rule.into).nth(a.drag.into), T);
        lines.push(dragCode(rule, it.i, a.drag.into));
      }
    } else if (a.do === 'escape') {
      what = 'press Escape';
      await page.keyboard.press('Escape');
      lines.push("await page.keyboard.press('Escape');");
    } else if (a.do === 'back') {
      what = 'go back';
      await page.goBack({ timeout: 10000 });
      lines.push('await page.goBack();');
    } else if (a.do === 'reload') {
      what = 'reload the page';
      await page.reload({ timeout: 10000 });
      lines.push('await page.reload();');
    } else if (a.do === 'home') {
      what = `open ${start.pathname}`;
      await page.goto(start.href, { timeout: 10000 });
      lines.push(`await page.goto(${q(start.pathname + start.search)});`);
    } else if (a.do === 'wait') {
      what = `wait ${a.ms / 1000} s`;
      await page.waitForTimeout(a.ms);
      lines.push(`await page.waitForTimeout(${a.ms});`);
    } else {
      done.missing = true;
      what = `${a.do}: an action this walker does not know; the replay leaves it out`;
    }
  } catch (e) {
    const why = String((e && e.message) || e).split('\n')[0].slice(0, 120);
    what = `${what}: not done (${why})${a.failed ? ', as in the run that this replays' : ''}`;
    lines.push(`// not done in hydo's recording replay: ${why}`);
    done.failed = true;
  }
  if (a.failed && !done.failed && !done.missing) what += ' (the run that this replays could not do it)';
  await page.waitForTimeout(settle);
  lines.push(`await page.waitForTimeout(${settle});`);
  return { what, lines, act: done };
}

// ------------------------------------------------------------------ signing in again
// Milestone 390: a session that ends during the walk. Before, `setup` ran only in a step without
// a saved session, so a walk whose session ended (Vikunja's seed 9 under disk errors) stayed on
// the sign-in page for the rest of the run. With `sign_in`, a page whose path `signed_out`
// matches, at a step's start or after an action, runs those steps, at most three times a step.
// A sign-in is part of the walk: it takes no action's place, and a recording replay signs in
// where its page asks.
// whether the page is the sign-in page. An app that finds its session ended sends a page that
// just opened there after its first requests, so on a page that just opened the requests end
// first (at most 3 s); after an action the wait after it (settle_ms) has passed.
async function askedToSignIn(page, opened) {
  if (opened) await page.waitForLoadState('networkidle', { timeout: 3000 }).catch(() => {});
  try {
    return signedOut.test(new URL(page.url()).pathname);
  } catch {
    return false;
  }
}
async function signInAgain(page, at) {
  if (!who.signIn || who.signIns >= 3) return;
  if (!(await askedToSignIn(page, at === 'start'))) return;
  const p = new URL(page.url()).pathname;
  who.signIns++;
  const where = typeof at === 'number' ? `after ${step}.${at}` : `at the start of step ${step}`;
  emit(`// hydo signed in again here (${where}): the page ${p} asked for it`);
  let what;
  try {
    await setup(page, who.signIn);
    what = `sign in again: the page ${p} asked for it ${where}`;
  } catch (e) {
    what = `sign in again: the page ${p} asked for it ${where}; not done (${String((e && e.message) || e).split('\n')[0].slice(0, 120)})`;
  }
  log(`walk ${step}: ${who.id === 'a' ? '' : `(${who.label}) `}${what}`);
  await frame(page, `sign-in-${who.signIns}`, what);
}

// ------------------------------------------------------------------ setup steps (sign in)
// Each is one of {open: <path>}, {click: <name>[, role]}, {fill: <label>, with: <value>},
// {type: <label>, with: <value>} (key by key) and {select: <label>, with: <option>} (both
// Milestone 396), {press: <key>}, {see: <text>}, {wait: <ms>}.
async function setup(page, steps = cfg.setup || []) {
  for (const s of steps) {
    if (s.open !== undefined) {
      await page.goto(new URL(s.open, start).href, { timeout: 30000 });
      emit(`await page.goto(${q(s.open)});`);
    } else if (s.click !== undefined) {
      const loc = s.role
        ? page.getByRole(s.role, { name: s.click, exact: true })
        : page.getByRole('button', { name: s.click, exact: true }).or(page.getByRole('link', { name: s.click, exact: true }));
      await loc.first().click({ timeout: 10000 });
      emit(
        s.role
          ? `await page.getByRole(${q(s.role)}, { name: ${q(s.click)}, exact: true }).first().click();`
          : `await page.getByRole('button', { name: ${q(s.click)}, exact: true }).or(page.getByRole('link', { name: ${q(s.click)}, exact: true })).first().click();`,
      );
    } else if (s.fill !== undefined) {
      await page.getByLabel(s.fill, { exact: true }).or(page.getByPlaceholder(s.fill, { exact: true })).first().fill(String(s.with ?? ''), { timeout: 10000 });
      emit(`await page.getByLabel(${q(s.fill)}, { exact: true }).or(page.getByPlaceholder(${q(s.fill)}, { exact: true })).first().fill(${q(String(s.with ?? ''))});`);
    } else if (s.type !== undefined) {
      // Milestone 396: key by key, as a search field that reads keys needs
      await page.getByLabel(s.type, { exact: true }).or(page.getByPlaceholder(s.type, { exact: true })).first().pressSequentially(String(s.with ?? ''), { delay: 50, timeout: 10000 });
      emit(`await page.getByLabel(${q(s.type)}, { exact: true }).or(page.getByPlaceholder(${q(s.type)}, { exact: true })).first().pressSequentially(${q(String(s.with ?? ''))}, { delay: 50 });`);
    } else if (s.select !== undefined) {
      // Milestone 396: an option of a list by its label
      await page.getByLabel(s.select, { exact: true }).first().selectOption({ label: String(s.with ?? '') }, { timeout: 10000 });
      emit(`await page.getByLabel(${q(s.select)}, { exact: true }).first().selectOption({ label: ${q(String(s.with ?? ''))} });`);
    } else if (s.press !== undefined) {
      await page.keyboard.press(s.press);
      emit(`await page.keyboard.press(${q(s.press)});`);
    } else if (s.see !== undefined) {
      await page.getByText(s.see).first().waitFor({ timeout: 15000 });
      emit(`await page.getByText(${q(s.see)}).first().waitFor();`);
    } else if (s.wait !== undefined) {
      await page.waitForTimeout(Number(s.wait));
      emit(`await page.waitForTimeout(${Number(s.wait)});`);
    }
  }
}

// ------------------------------------------------------------------ repro.spec.ts
// The H= tokens of the schedule that act on a fake's route map to page.route; every other fault
// becomes a comment at the step where hydo injected it.
function faultsOf(text) {
  const out = [];
  for (const tok of text.split(/\s+/)) {
    const m = /^([A-Z])=(.*)$/.exec(tok);
    if (!m || m[1] === 'I') continue;
    // the step of the fault: <target>@<at>..., or T=<at>:... and C=<at>
    const at = /@(\d+)/.exec(m[2]) || /^(\d+)(:|$)/.exec(m[2]);
    out.push({ tok, letter: m[1], value: m[2], at: at ? Number(at[1]) : 0 });
  }
  return out;
}
function routeOf(f) {
  // H=<fake>.<route>@<from>-<to>:<kind>[=<v>]
  const m = /^([a-z][a-z0-9_]*)(?:\.([a-z][a-z0-9_]*))?@(\d+)-(\d+):(.*)$/.exec(f.value);
  if (!m) return null;
  const r = m[2] ? (cfg.routes || {})[`${m[1]}.${m[2]}`] : { path: '/', method: '' };
  if (!r) return null;
  const glob = `**${r.path.replace(/\{[^}]*\}/g, '*')}${m[2] ? '' : '**'}`;
  const how = m[5];
  const method = r.method ? `if (route.request().method() !== ${q(r.method)}) return route.fallback(); ` : '';
  let body;
  const kv = Object.fromEntries(how.split(',').map((p) => p.split('=')));
  // effect=yes: the server acts before the fault, as hydo's fake does
  const acted = kv.effect === 'yes' ? 'route.fetch().then(() => ' : '(';
  if ('status' in kv) body = `${acted}route.fulfill({ status: ${Number(kv.status)} }))`;
  else if ('delay' in kv) body = `new Promise((r) => setTimeout(r, ${Number(kv.delay)})).then(() => route.continue())`;
  else if ('drop' in kv) body = 'route.fetch().then(() => new Promise(() => {}))'; // the server acts, the answer never comes
  else if ('reset' in kv) body = `${acted}route.abort('connectionreset'))`;
  else return null;
  // p=<percent>: hydo's fake chose which requests fail, by the schedule's own stream; here every
  // matching request fails
  const note = kv.p ? ` (hydo failed ${kv.p} % of the requests; this fails all of them)` : '';
  return { from: Number(m[3]), to: Number(m[4]), glob, note, handler: `async (route) => { ${method}return ${body}; }` };
}
function reproSpec(steps) {
  const faults = faultsOf(guest);
  const out = [];
  out.push(`// The walk that hydo made${guest ? `, schedule: ${guest}` : ''}.`);
  out.push('// Run it against your own instance of the app, without hydo:');
  out.push(`//   BASE_URL=${start.origin} npx playwright test repro.spec.ts`);
  out.push("// Faults on the page's own requests are page.route handlers; a fault of the backend is a");
  out.push('// comment at the step where hydo injected it: do the same to your instance there.');
  out.push("import { expect, test } from '@playwright/test';");
  out.push('');
  // Milestone 396: the first browser's zone, and the second account's browser
  const [za, zb] = [accounts[0].zone, second ? accounts[1].zone : null];
  const zoned = cfg.zone ? `, timezoneId: ${q(za.timezoneId)}, locale: ${q(za.locale)}` : '';
  out.push(`test.use({ baseURL: process.env.BASE_URL || ${q(start.origin)}${zoned} });`);
  out.push(`test.setTimeout(${(steps.length + 1) * 120000});`);
  out.push('');
  out.push(`test(${q(`hydo walk ${process.argv[3] || '0'}`)}, async ({ page${second ? ', browser' : ''} }) => {`);
  out.push('  const uncaught = [];');
  out.push("  page.on('pageerror', (e) => uncaught.push(e.message));");
  out.push("  page.on('console', (m) => m.type() === 'error' && console.log(`console.error: ${m.text()}`));");
  if (second) {
    out.push(`  // ${twin ? 'the twin: the second account repeats each action in its own zone' : "the second account's browser, whose actions are interleaved with the first one's"}`);
    out.push(`  const contextB = await browser.newContext({ baseURL: process.env.BASE_URL || ${q(start.origin)}, timezoneId: ${q(zb.timezoneId)}, locale: ${q(zb.locale)} });`);
    out.push('  const pageB = await contextB.newPage();');
    out.push("  pageB.on('pageerror', (e) => uncaught.push(e.message));");
  }
  for (const [s, st] of steps.entries()) {
    out.push(`  // step ${s}`);
    for (const f of faults) {
      if (f.letter === 'H') {
        const r = routeOf(f);
        if (r && r.from === s) out.push(`  await page.route(${q(r.glob)}, ${r.handler}); // ${f.tok}${r.note}`);
        else if (r && r.to === s) out.push(`  await page.unroute(${q(r.glob)}); // the end of ${f.tok}`);
        else if (!r && f.at === s) out.push(`  // hydo: ${f.tok} (a fault of an outside service) acts from here`);
      } else if (f.at === s) {
        out.push(`  // hydo: ${f.tok} acts from here (hydo guide faults explains the token)`);
      }
    }
    for (const l of st) out.push(`  ${l}`);
  }
  out.push("  // hydo's watcher fails a run on an uncaught exception or an unhandled rejection; so does this test");
  out.push("  expect(uncaught, 'uncaught exceptions and unhandled rejections in the page').toEqual([]);");
  out.push('});');
  return out.join('\n') + '\n';
}

// ------------------------------------------------------------------ what the accounts made (Milestone 396)
// walk/users.json keeps, from step to step, which account made each object that a write returned
// an id of, the objects of its path (`projects/1` of `POST /api/v2/projects/1/tasks/bulk`), the
// objects an acknowledged share write named, and the guest clock's span of the walk. A recovery
// boot after a power cut walks no more, and its read-back check finds each object's account in
// $HYDO_ACKED (a `walk-b:` word).
const USERS = path.join(own, 'users.json');
const book = (() => {
  try {
    return JSON.parse(fs.readFileSync(USERS, 'utf8'));
  } catch {
    return { owner: {}, parents: {}, made: {}, shared: [], shared_done: false, t_min: 0, t_max: 0 };
  }
})();
const clockSeen = () => {
  const now = Date.now();
  book.t_min = book.t_min ? Math.min(book.t_min, now) : now;
  book.t_max = Math.max(book.t_max || 0, now);
};
clockSeen();
// a share write: what the second account may see from it on (`second.shares`, a regular
// expression over `<METHOD> <path>`)
const SHARES = new RegExp(
  (second && second.shares) || '^(PUT|POST|PATCH) \\S*/(share|shares|sharing|users|members|teams|collaborators|permissions|invites?)(/|$)',
  'i',
);
// the `<kind>/<id>` pairs of a path, in order (`/api/v2/projects/1/tasks/bulk`: projects/1)
function pairsOf(p) {
  const seg = p.split('/').filter(Boolean);
  const out = [];
  for (let i = 0; i + 1 < seg.length; i++) {
    if (/^[a-z][a-z_-]*$/i.test(seg[i]) && !/^(api|v\d+)$/i.test(seg[i]) && /^(\d+|(?=[A-Za-z0-9_-]*\d)[A-Za-z0-9_-]{6,})$/.test(seg[i + 1])) {
      out.push(`${seg[i]}/${seg[i + 1]}`);
    }
  }
  return out;
}
// the kind of the objects that a read answers (GET /api/v1/tasks/all answers tasks)
const readKind = (p) => kindOf(p.replace(/\/(all|search|list)(?=\/|$)/gi, ''));
function sharedKey(key, seen = new Set()) {
  if (book.shared.includes(key)) return true;
  if (seen.has(key)) return false;
  seen.add(key);
  return (book.parents[key] || []).some((x) => sharedKey(x, seen));
}
// an object that only the other account made and did not share
const privateOf = (key, u) => book.owner[key] && book.owner[key] !== u.id && !sharedKey(key);
const otherOf = (u) => accounts.find((x) => x !== u);
const label = (u) => (u.id === 'a' ? 'the first account' : 'the second account');

// The bodies that the pages send. Playwright has no body of a request whose body is a Blob or a
// buffer (Vikunja's requests), so an init script copies each fetch's and XMLHttpRequest's body as
// text to the walker before it goes; the request takes the first copy of its method and address.
const BODIES = `(() => {
  const keep = (m, url, b) => {
    try {
      const u = new URL(String(url), location.href).href;
      const send = (t) => { try { window.__hydoSent(String(m || 'GET').toUpperCase(), u, String(t).slice(0, 8000)); } catch (_) {} };
      if (typeof b === 'string') send(b);
      else if (b instanceof Blob) b.text().then(send, () => {});
      else if (b instanceof ArrayBuffer || ArrayBuffer.isView(b)) send(new TextDecoder().decode(b));
      else if (b instanceof URLSearchParams) send(b.toString());
    } catch (_) {}
  };
  const f = window.fetch;
  window.fetch = function (input, init) {
    try {
      if (input instanceof Request) { if (!init || init.body === undefined) input.clone().text().then((t) => keep(input.method, input.url, t), () => {}); else keep((init && init.method) || input.method, input.url, init.body); }
      else if (init && init.body !== undefined && init.body !== null) keep(init.method, input, init.body);
    } catch (_) {}
    return f.apply(this, arguments);
  };
  const open = XMLHttpRequest.prototype.open;
  const send = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.open = function (m, url) { this.__hydo = [m, url]; return open.apply(this, arguments); };
  XMLHttpRequest.prototype.send = function (b) { if (this.__hydo && b !== undefined && b !== null) keep(this.__hydo[0], this.__hydo[1], b); return send.apply(this, arguments); };
})();`;
async function watchBodies(u) {
  u.bodies = [];
  await u.context.exposeBinding('__hydoSent', (_src, m, url, body) => {
    u.bodies.push({ m, url, body });
    if (u.bodies.length > 200) u.bodies.shift();
  });
  await u.context.addInitScript(BODIES);
}
function bodyOf(u, req) {
  const direct = req.postData();
  const i = (u.bodies || []).findIndex((b) => b.m === req.method() && b.url === req.url());
  if (i < 0) return direct || '';
  const [b] = u.bodies.splice(i, 1);
  return direct || b.body;
}

// Which account made the objects of a write's answer, and inside which objects of its path (a
// share's answer names the account it shares with, which the walk did not make). Milestone 396:
// the reload check looks for the links to them, and two accounts judge who may see them.
function madeBy(u, method, p, raw, ids) {
  const pairs = pairsOf(p);
  const sharing = second && SHARES.test(`${method} ${p}`);
  if (method !== 'DELETE' && !sharing) {
    const kind = kindOf(p);
    // the objects it is inside: those of its path, and those that a field `<word>_id` or
    // `parent_<word>_id` of the answer names (Vikunja's project inside a shared project:
    // POST /api/v2/projects answers {"parent_project_id": 1})
    const holder = (o) => {
      const out = [];
      for (const [f, x] of Object.entries(scalars(o))) {
        const m = /^(?:parent_)?([a-z]+)_id$/.exec(f);
        if (m && (typeof x === 'number' ? x > 0 : typeof x === 'string' && /^[A-Za-z0-9_-]+$/.test(x))) out.push(`${m[1]}s/${x}`);
      }
      return out;
    };
    const answer = jsonOf(raw);
    const listed = Array.isArray(answer) ? answer : answer && typeof answer === 'object' && answer.id === undefined ? Object.values(answer).flatMap((f) => (Array.isArray(f) ? f : [f])) : [answer];
    for (const id of ids) {
      const key = `${kind}/${id}`;
      if (pairs.includes(key) || book.owner[key]) continue;
      const obj = listed.find((o) => o && typeof o === 'object' && String(o.id) === id);
      book.owner[key] = u.id;
      book.parents[key] = [...new Set([...pairs, ...holder(obj)])].filter((x) => x !== key);
      book.made[key] = `${method} ${p}`;
    }
  }
}

// What one step of an account's browser saw the server answer: the reads (for the lost update)
// and the writes, with the action they came in (`slot`).
function watchServer(u, ackedFile) {
  u.reads = new Map(); // key -> {t, obj}
  u.writes = []; // {slot, t, sentAt, method, path, key, sent, answer, ids}
  const sentAt = new Map();
  u.context.on('request', (req) => sentAt.set(req, Date.now()));
  u.context.on('response', async (res) => {
    const req = res.request();
    const t = req.resourceType();
    if ((t !== 'fetch' && t !== 'xhr') || res.status() < 200 || res.status() > 299) return;
    let p;
    try {
      p = new URL(req.url()).pathname;
    } catch {
      return;
    }
    if (watch.requests && !p.startsWith(watch.requests)) return;
    const method = req.method();
    let raw = '';
    let body;
    try {
      body = await res.body();
      raw = body.toString('utf8');
    } catch {
      raw = '';
    }
    clockSeen();
    if (!isWrite(method, p)) {
      // a read: the objects it answers, for the lost update and the check that no account sees
      // the other's private objects
      if (!second) return;
      let v;
      try {
        v = JSON.parse(raw);
      } catch {
        return;
      }
      const kind = readKind(p);
      let headers = {};
      try {
        headers = await req.allHeaders();
      } catch {
        headers = {};
      }
      // a list, one object, or an object that holds the list ({"tasks": [...]}); the objects
      // inside an object with an id are other kinds (a task's labels)
      const objs = Array.isArray(v)
        ? v
        : v && typeof v === 'object'
          ? v.id !== undefined
            ? [v]
            : Object.values(v).flatMap((f) => (Array.isArray(f) ? f : []))
          : [];
      for (const o of objs.slice(0, 200)) {
        if (!o || typeof o !== 'object' || (typeof o.id !== 'number' && typeof o.id !== 'string')) continue;
        const key = `${kind}/${o.id}`;
        u.reads.set(key, { t: Date.now(), obj: o, url: req.url(), headers });
        if (privateOf(key, u)) {
          event({ kind: 'leak', test: title, step, k: u.slot, user: u.id, ok: false, object: key, how: `the answer to GET ${p}`, url: shortPath(u.page && u.page.url()) });
        }
      }
      return;
    }
    const sent = bodyOf(u, req).slice(0, 8000);
    const ids = idsOf(raw);
    const one = { slot: u.slot, t: Date.now(), sentAt: sentAt.get(req) || Date.now(), method, path: p, sent, answer: raw.slice(0, 8000), ids };
    const pairs = pairsOf(p);
    one.key = ids.length && method !== 'DELETE' && !pairs.some((x) => x.endsWith(`/${ids[0]}`)) ? `${kindOf(p)}/${ids[0]}` : pairs[pairs.length - 1] || '';
    u.writes.push(one);
    const sharing = SHARES.test(`${method} ${p}`);
    if (u.id === 'a' && sharing && pairs.length) {
      const key = pairs[pairs.length - 1];
      if (!book.shared.includes(key)) book.shared.push(key);
    }
    if (second && !twin) await lostUpdate(u, one);
    // the second account's objects carry its mark in $HYDO_ACKED too, for the read-back check
    if (u.id !== 'a' && ackedFile) {
      try {
        const at = `${method}:${p.replace(/\s+/g, '')}`;
        fs.appendFileSync(ackedFile, (ids.length ? ids.map((id) => `walk-b:${at}=${id}`) : [`walk-b:${at}`]).join('\n') + '\n');
      } catch {
        /* no acknowledged-work file in this guest */
      }
    }
  });
}

// ------------------------------------------------------------------ the reload check (Milestone 396)
// After an action (`reload_check`: a drawn share of them, or all), a second page of the same
// account loads the page's address again, and the texts of the two pages' main regions are
// compared, with the links to the objects the walk made. A text that the walk's page shows and a
// fresh load does not is a value shown but not stored (an optimistic change that the server
// refused, a value the page kept); a text that the fresh load shows and the walk's page did not
// is a value stored but not shown (a stale page). Overlays, toasts, busy elements, form fields
// and `reload_check.ignore` are left out; times, generated ids and badges are blanked. A
// difference counts when it is still there 2 s later in both pages.
const reloadShare = reloadCfg ? Number(reloadCfg.share ?? 25) : 0;
const reloadWants = (k) => reloadShare >= 100 || (reloadShare > 0 && Number(drawOf(RELOAD_SALT, k) % 100n) < reloadShare);
const LEFT_OUT_OF_PAGES = [
  '[role=toolbar]',
  '[role=dialog]',
  '[role=alertdialog]',
  '[role=menu]',
  '[role=listbox]',
  '[role=tooltip]',
  '[role=status]',
  '[role=alert]',
  '[aria-live]',
  'dialog',
  'input',
  'textarea',
  'select',
  '[contenteditable]:not([contenteditable=false])',
  'script',
  'style',
  'noscript',
  '[aria-hidden=true]',
  ...(watch.alert || []),
  ...(watch.busy || []),
  ...((reloadCfg && reloadCfg.ignore) || []),
];
async function pageLines(page) {
  try {
    return await page.evaluate(
      ({ region, out }) => {
        const root = (region && document.querySelector(region)) || document.querySelector('main, [role=main]') || document.body;
        if (!root) return { lines: [], links: [] };
        const skip = (el) => {
          for (const s of out) {
            try {
              if (el.closest(s)) return true;
            } catch {
              /* a selector this browser does not take */
            }
          }
          return false;
        };
        const seen = (el) => (el.checkVisibility ? el.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true }) : !!el.getClientRects().length);
        const blocks = new Map();
        const order = [];
        const tw = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
        for (let n = tw.nextNode(); n; n = tw.nextNode()) {
          const text = n.nodeValue.replace(/\s+/g, ' ').trim();
          const el = n.parentElement;
          if (!text || !el || skip(el) || !seen(el)) continue;
          let b = el;
          while (b !== root && /^(inline|contents)/.test(getComputedStyle(b).display)) b = b.parentElement;
          if (!blocks.has(b)) {
            blocks.set(b, []);
            order.push(b);
          }
          blocks.get(b).push(text);
        }
        const links = [...root.querySelectorAll('a[href]')]
          .filter((a) => !skip(a) && seen(a))
          .map((a) => {
            try {
              return new URL(a.href).pathname;
            } catch {
              return '';
            }
          })
          .filter(Boolean);
        return { lines: order.map((b) => blocks.get(b).join(' ').slice(0, 200)), links };
      },
      { region: (reloadCfg && reloadCfg.region) || '', out: LEFT_OUT_OF_PAGES },
    );
  } catch {
    return null;
  }
}
// a line as the comparison sees it: times as <time>, generated ids as <id>, badges as <count>
function plainLine(l) {
  let x = timeless(l)
    .replace(/\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b/gi, '<id>')
    .replace(/\b(?=[A-Za-z0-9_-]*\d)(?=[A-Za-z0-9_-]*[A-Za-z])[A-Za-z0-9_-]{10,}\b/g, '<id>')
    .replace(/\b\d{5,}\b/g, '<n>')
    .replace(/\((\d+)\)/g, '(<count>)');
  if (/^\d+\+?$/.test(x.trim())) x = '<count>';
  return x;
}
function lineBag(seen, mine) {
  const bag = new Map();
  for (const l of seen.lines) {
    const x = plainLine(l);
    bag.set(x, (bag.get(x) || 0) + 1);
  }
  // the links to the objects the walk made: `the link to tasks/7`
  for (const key of mine) {
    const [kind, id] = key.split('/');
    if (seen.links.some((p) => new RegExp(`/${esc(kind)}/${esc(id)}(/|$)`).test(p))) bag.set(`the link to ${key}`, 1);
  }
  return bag;
}
const less = (a, b) => [...a].filter(([x, n]) => n > (b.get(x) || 0)).map(([x]) => x);
// The texts of the data that a page shows: the strings of the JSON answers under
// watch.requests, and the texts that the walk typed. A line of the comparison counts only when it
// holds one of them, or is a link to one of the walk's objects: a label of the page's own state
// (an editor's toolbar, a section opened but still empty, as Vikunja's "Color") is no value that
// the server stores. A text that a write sent or answered, or that the walk typed (`written`, of
// both accounts, kept from step to step in walk/values.json), counts as whole words, or as the
// whole line when it is one word. A text that only a read answered (`u.values`) counts when it has two words at least: a
// word of a read ("task", the view "Table", the project "Favorites") would otherwise make a label
// with the same word ("Add to Favorites") a value.
const VALUES = path.join(own, 'values.json');
const written = new Set(
  (() => {
    try {
      return JSON.parse(fs.readFileSync(VALUES, 'utf8'));
    } catch {
      return [];
    }
  })(),
);
function watchValues(u) {
  u.values = new Set();
  u.context.on('response', async (res) => {
    const req = res.request();
    const t = req.resourceType();
    if ((t !== 'fetch' && t !== 'xhr') || res.status() < 200 || res.status() > 299 || u.values.size + written.size > 8000) return;
    try {
      if (watch.requests && !new URL(res.url()).pathname.startsWith(watch.requests)) return;
      const into = req.method() === 'GET' ? u.values : written;
      const take = (x, depth) => {
        if (depth > 6 || into.size > 4000) return;
        if (typeof x === 'string') {
          const y = x.replace(/\s+/g, ' ').trim();
          if (y.length >= 3 && y.length <= 200) into.add(y);
        } else if (Array.isArray(x)) x.slice(0, 200).forEach((z) => take(z, depth + 1));
        else if (x && typeof x === 'object') Object.values(x).forEach((z) => take(z, depth + 1));
      };
      take(JSON.parse((await res.body()).toString('utf8')), 0);
      if (into === written) take(jsonOf(req.postData() || ''), 0);
    } catch {
      /* no JSON answer */
    }
  });
}
// whether the line holds v as whole words
function holds(line, v) {
  if (line === v) return true;
  let i = line.indexOf(v);
  while (i >= 0) {
    const before = i === 0 ? '' : line[i - 1];
    const after = line[i + v.length] || '';
    if (!/[\p{L}\p{N}]/u.test(before) && !/[\p{L}\p{N}]/u.test(after)) return true;
    i = line.indexOf(v, i + 1);
  }
  return false;
}
// A value of one word counts only as the whole line (a title "beta" in its own row): a word of a
// write's answer ("task") inside a label ("No task relations yet.") is no value of the line.
function dataLine(u, line) {
  if (line.startsWith('the link to ')) return true;
  const words = (v) => /\S\s+\S/.test(v);
  for (const raw of written) for (const v of new Set([raw, plainLine(raw)])) if (words(v) ? holds(line, v) : line === v) return true;
  for (const raw of u.values || []) for (const v of new Set([raw, plainLine(raw)])) if (words(v) && holds(line, v)) return true;
  return false;
}
async function settled(page, ms) {
  await page.waitForLoadState('networkidle', { timeout: ms }).catch(() => {});
}
async function reloadCheck(u, k, what) {
  const page = u.page;
  let url;
  try {
    url = new URL(page.url());
  } catch {
    return;
  }
  if (!/^https?:$/.test(url.protocol) || signedOut.test(url.pathname)) return;
  await settled(page, 5000);
  // with two accounts: a write of the other account since this page loaded can make the page
  // older than a fresh load without any fault of the page (an app without live updates), so the
  // check waits for a page that loaded after the other account's last write
  const other = second && !twin ? otherOf(u) : null;
  const theirs = other && other.writes ? Math.max(0, ...other.writes.map((w) => w.t)) : 0;
  if (theirs > (u.loadedAt || 0)) {
    event({ kind: 'reload', test: title, step, k, user: u.id, url: shortPath(url.href), what, skipped: true });
    return;
  }
  const mine = Object.keys(book.owner).filter((x) => book.owner[x] === u.id);
  const b1 = await pageLines(page);
  if (!b1) return;
  let fresh;
  let lost = [];
  let gained = [];
  let labels = 0;
  try {
    fresh = await u.context.newPage();
    await fresh.goto(url.href, { timeout: 30000 });
    await settled(fresh, 10000);
    await fresh.waitForTimeout(settle);
    const f1 = await pageLines(fresh);
    if (!f1) throw new Error('the fresh page went away');
    const [bb, fb] = [lineBag(b1, mine), lineBag(f1, mine)];
    lost = less(bb, fb);
    gained = less(fb, bb);
    if (lost.length || gained.length) {
      await page.waitForTimeout(2000);
      const b2 = await pageLines(page);
      const f2 = await pageLines(fresh);
      if (b2 && f2) {
        const [bb2, fb2] = [lineBag(b2, mine), lineBag(f2, mine)];
        const l2 = new Set(less(bb2, fb2));
        const g2 = new Set(less(fb2, bb2));
        lost = lost.filter((x) => l2.has(x));
        gained = gained.filter((x) => g2.has(x));
      }
    }
    // only the lines of data count: a label of the page's own state is no stored value
    const all = lost.length + gained.length;
    lost = lost.filter((x) => dataLine(u, x));
    gained = gained.filter((x) => dataLine(u, x));
    labels = all - lost.length - gained.length;
  } catch (e) {
    log(`walk ${step}.${k}: the reload check could not load ${shortPath(url.href)} again: ${String((e && e.message) || e).split('\n')[0].slice(0, 120)}`);
    await fresh?.close().catch(() => {});
    return;
  }
  await fresh.close().catch(() => {});
  event({ kind: 'reload', test: title, step, k, user: u.id, url: shortPath(url.href), what, lost: lost.slice(0, 10), gained: gained.slice(0, 10), nlost: lost.length, ngained: gained.length, ...(labels ? { labels } : {}) });
  if (lost.length || gained.length) log(`walk ${step}.${k}: the reload check: ${lost.length} texts not shown again, ${gained.length} shown only after the reload`);
}

// ------------------------------------------------------------------ two accounts (Milestone 396)
// After each action of one account: its page shows no link to an object that only the other
// account made and did not share (and no answer of its reads names one, watchServer). At the end
// of a step each account opens up to three of the other's newest private objects at their
// read-back page (`browser.read_back.objects[].page`), and none may show there.
async function noLeak(u, k) {
  const other = otherOf(u);
  const theirs = Object.keys(book.owner).filter((x) => privateOf(x, u));
  if (!theirs.length) return;
  const seen = await pageLines(u.page);
  if (!seen) return;
  for (const key of theirs) {
    const [kind, id] = key.split('/');
    const at = seen.links.find((p) => new RegExp(`/${esc(kind)}/${esc(id)}(/|$)`).test(p));
    if (at) event({ kind: 'leak', test: title, step, k, user: u.id, ok: false, object: key, how: `a link to ${at}`, url: shortPath(u.page.url()), owner: other.id });
  }
  event({ kind: 'leak', test: title, step, k, user: u.id, ok: true, judged: theirs.length });
}
async function openTheirs(u) {
  const rb = cfg.read_back;
  if (!rb || !rb.objects) return;
  const theirs = Object.keys(book.owner)
    .filter((x) => privateOf(x, u))
    .slice(-3);
  for (const key of theirs) {
    const line = book.made[key];
    const id = key.split('/')[1];
    const e = (rb.objects || []).find((x) => x.page && new RegExp(x.writes || '^(POST|PUT) ').test(line || ''));
    if (!e) continue;
    const m = new RegExp(e.writes || '^(POST|PUT) ').exec(line);
    const vals = { ...((m && m.groups) || {}), id };
    const where = fill(e.page, vals, encodeURIComponent);
    const shows = fill(e.shows || `a[href$="/${key}"]`, vals);
    const p = await u.context.newPage();
    try {
      await p.goto(new URL(where, start).href, { timeout: 30000 });
      await settled(p, 5000);
      await p.waitForTimeout(settle);
      const n = await p.locator(shows).count().catch(() => 0);
      event({ kind: 'leak', test: title, step, k: 'end', user: u.id, ok: n === 0, object: key, how: `its page ${where}, which shows ${shows}`, url: where, owner: otherOf(u).id, judged: 1 });
    } catch {
      /* the page did not open: nothing shown */
    }
    await p.close().catch(() => {});
  }
}

// A change one account saved reaches the other account: after an action that typed a text and
// whose write the server acknowledged on an object both accounts see (one the other account made,
// or one inside a shared object), a fresh load of the page shows the text in the account that
// typed it, and then in the other account's browser at the same address within 5 s.
async function bodyHas(page, text, ms) {
  const until = Date.now() + ms;
  for (;;) {
    const all = await page.evaluate(() => (document.body ? document.body.innerText : '')).catch(() => '');
    if (all.replace(/\s+/g, ' ').includes(text)) return true;
    if (Date.now() >= until) return false;
    await page.waitForTimeout(500);
  }
}
async function changeReaches(u, k, act) {
  const v = typeof act.value === 'string' ? act.value.replace(/\s+/g, ' ').trim() : '';
  if (v.length < 3 || act.failed) return;
  const w = u.writes.filter((x) => x.slot === k && x.sent.includes(JSON.stringify(v).slice(1, -1)) && x.key);
  const both = w.find((x) => sharedKey(x.key) || (book.owner[x.key] && book.owner[x.key] !== u.id));
  if (!both) return;
  let url;
  try {
    url = new URL(u.page.url());
  } catch {
    return;
  }
  const other = otherOf(u);
  const mine = await u.context.newPage();
  let shownHere = false;
  try {
    await mine.goto(url.href, { timeout: 30000 });
    await settled(mine, 5000);
    shownHere = await bodyHas(mine, v, 3000);
  } catch {
    shownHere = false;
  }
  await mine.close().catch(() => {});
  if (!shownHere) return; // the page does not show the text even to its own account
  const theirs = await other.context.newPage();
  let shown = false;
  try {
    await theirs.goto(url.href, { timeout: 30000 });
    await settled(theirs, 5000);
    shown = await bodyHas(theirs, v, 5000);
  } catch {
    shown = false;
  }
  await theirs.close().catch(() => {});
  event({ kind: 'reach', test: title, step, k, user: u.id, other: other.id, ok: shown, value: v.slice(0, 80), object: both.key, url: shortPath(url.href), write: `${both.method} ${both.path}` });
}

// A lost update: one account's write of an object sends back, for a field, the value it read
// before the other account's acknowledged change of that field, and so stores the older copy
// over the change without having read it. Judged at each acknowledged write of an object that the
// other account wrote earlier in the step.
const scalars = (o) => {
  const out = {};
  if (o && typeof o === 'object' && !Array.isArray(o)) for (const [f, x] of Object.entries(o)) if (x === null || typeof x !== 'object') out[f] = x;
  return out;
};
// a body as an object: JSON, and a JSON Patch (RFC 6902, Vikunja's PATCH) as the object its add
// and replace operations write
const jsonOf = (s) => {
  let v;
  try {
    v = JSON.parse(s);
  } catch {
    return undefined;
  }
  if (Array.isArray(v) && v.length && v.every((o) => o && typeof o === 'object' && typeof o.op === 'string' && typeof o.path === 'string')) {
    const out = {};
    for (const o of v) {
      if (o.op !== 'add' && o.op !== 'replace') continue;
      const keys = o.path.split('/').slice(1).map((k) => k.replace(/~1/g, '/').replace(/~0/g, '~'));
      let at = out;
      keys.forEach((k, i) => {
        if (i === keys.length - 1) at[k] = o.value;
        else at = at[k] && typeof at[k] === 'object' ? at[k] : (at[k] = {});
      });
    }
    return out;
  }
  return v;
};
// The other account's own view of the field after the write: its last read of the object, sent
// again with its headers (the app's sign-in token among them). A field that each account has its
// own value of, such as Vikunja's is_favorite, keeps the other account's value there, and is no
// lost update.
async function readAgain(u, key, f) {
  const r = u.reads.get(key);
  if (!r || !r.url) return { seen: false };
  const headers = Object.fromEntries(Object.entries(r.headers || {}).filter(([h]) => !/^(host|cookie|content-length|:)/i.test(h)));
  try {
    const res = await u.context.request.get(r.url, { headers, timeout: 10000 });
    const v = jsonOf(await res.text());
    const list = Array.isArray(v) ? v : v && typeof v === 'object' ? (v.id !== undefined ? [v] : Object.values(v).flatMap((x) => (Array.isArray(x) ? x : []))) : [];
    const o = list.find((x) => x && typeof x === 'object' && `${key.split('/')[0]}/${x.id}` === key);
    if (!o || !(f in o)) return { seen: false };
    return { seen: true, value: o[f] };
  } catch {
    return { seen: false };
  }
}
async function lostUpdate(v, w2) {
  if (!w2.key || w2.method === 'DELETE' || w2.method === 'GET') return;
  const u = otherOf(v);
  const before = (u.writes || []).filter((x) => x.key === w2.key && x.t < w2.sentAt && x.method !== 'DELETE');
  if (!before.length) return;
  const w1 = before[before.length - 1];
  const read = v.reads.get(w2.key);
  const body2 = scalars(jsonOf(w2.sent));
  const body1 = scalars(jsonOf(w1.sent));
  let found = null;
  let kept = [];
  if (read && read.t < w1.t) {
    const was = scalars(read.obj);
    for (const [f, x1] of Object.entries(body1)) {
      if (!(f in was) || !(f in body2)) continue;
      if (x1 !== was[f] && body2[f] === was[f] && body2[f] !== x1) {
        // the other account reads the object again: a field it still sees as it saved it is its
        // own (per account), not lost
        const again = await readAgain(u, w2.key, f);
        if (again.seen && again.value === x1) {
          kept.push(f);
          continue;
        }
        found = { field: f, lost: x1, written: body2[f], ...(again.seen ? { stored: again.value } : {}) };
        break;
      }
    }
  }
  event({
    kind: 'lost',
    test: title,
    step,
    k: v.slot,
    user: v.id,
    other: u.id,
    ok: !found,
    object: w2.key,
    write: `${w2.method} ${w2.path}`,
    their: `${w1.method} ${w1.path}`,
    theirK: w1.slot,
    readK: read ? 'before' : 'none',
    ...(kept.length ? { kept } : {}),
    ...(found || {}),
  });
}

// ------------------------------------------------------------------ the time zones (Milestone 396)
// With `second.twin`, the second account's browser repeats each action of the first one in its
// own zone. The writes of one action are paired in order of their method and path (ids as #),
// and every field whose sent value is a date or a time is compared: the value the server
// answered (or, without one, the value sent), as the local date and time of each browser's own
// zone, must be the same. Left out: years before 1900 (an empty date), times inside the span of
// the guest clock that the walk saw (a creation's or a change's time stamp), a write made while
// the two zones had other dates (a relative choice, such as tomorrow), and one instant in both
// zones within a week of the writes (a choice of now plus a duration).
const DATE_ONLY = /^\d{4}-\d{2}-\d{2}$/;
const INSTANT = /^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}(:\d{2}(\.\d+)?)?(Z|[+-]\d{2}:?\d{2})$/;
const NAIVE = /^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}(:\d{2}(\.\d+)?)?$/;
function datesOf(v, at = '', out = {}, depth = 0) {
  if (depth > 3 || v === null || v === undefined) return out;
  if (typeof v === 'string') {
    if (DATE_ONLY.test(v) || INSTANT.test(v) || NAIVE.test(v)) out[at] = v;
  } else if (Array.isArray(v)) v.slice(0, 20).forEach((x, i) => datesOf(x, `${at}[${i}]`, out, depth + 1));
  else if (typeof v === 'object') for (const [f, x] of Object.entries(v)) datesOf(x, at ? `${at}.${f}` : f, out, depth + 1);
  return out;
}
function localOf(value, zone) {
  if (DATE_ONLY.test(value)) return { local: value, date: true };
  if (NAIVE.test(value)) return { local: value.replace('T', ' ').slice(0, 16), naive: true };
  const d = new Date(value.replace(' ', 'T'));
  if (Number.isNaN(d.getTime())) return null;
  const f = new Intl.DateTimeFormat('en-CA', { timeZone: zone, year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
  const parts = Object.fromEntries(f.formatToParts(d).map((p) => [p.type, p.value]));
  return { local: `${parts.year}-${parts.month}-${parts.day} ${parts.hour}:${parts.minute}`, t: d.getTime() };
}
const today = (zone, t) => localOf(new Date(t).toISOString(), zone).local.slice(0, 10);
const shapeOf = (w) => `${w.method} ${w.path.replace(/\/(\d+|(?=[A-Za-z0-9_-]*\d)[A-Za-z0-9_-]{6,})(?=\/|$)/g, '/#')}`;
function zonesAgree(k) {
  const [a, b] = accounts;
  const wa = a.writes.filter((x) => x.slot === k);
  const wb = b.writes.filter((x) => x.slot === k);
  const used = new Set();
  for (const x of wa) {
    const y = wb.find((z) => !used.has(z) && shapeOf(z) === shapeOf(x));
    if (!y) continue;
    used.add(y);
    const sa = datesOf(jsonOf(x.sent));
    const sb = datesOf(jsonOf(y.sent));
    const aa = datesOf(jsonOf(x.answer));
    const ab = datesOf(jsonOf(y.answer));
    const otherDay = today(a.zone.timezoneId, x.t) !== today(b.zone.timezoneId, y.t);
    for (const f of Object.keys(sa)) {
      if (!(f in sb)) continue;
      const va = aa[f] ?? sa[f];
      const vb = ab[f] ?? sb[f];
      const la = localOf(va, a.zone.timezoneId);
      const lb = localOf(vb, b.zone.timezoneId);
      if (!la || !lb) continue;
      const span = (t) => t !== undefined && t >= book.t_min - 600000 && t <= book.t_max + 600000;
      // a time chosen as now plus a duration ("in 20 hours"): one instant in both zones, as far
      // apart as the two writes, within a week of them
      const fromNow = la.t !== undefined && lb.t !== undefined && Math.abs(la.t - lb.t) <= Math.abs(y.t - x.t) + 60000 && Math.abs(la.t - x.t) < 7 * 86400000;
      if (Number(va.slice(0, 4)) < 1900 || Number(vb.slice(0, 4)) < 1900 || span(la.t) || span(lb.t) || otherDay || fromNow) {
        event({ kind: 'zones', test: title, step, k, ok: true, skipped: true, field: f });
        continue;
      }
      const same = la.date || lb.date ? la.local.slice(0, 10) === lb.local.slice(0, 10) : la.local === lb.local;
      event({
        kind: 'zones',
        test: title,
        step,
        k,
        ok: same,
        field: f,
        write: shapeOf(x),
        a: { zone: a.zone.timezoneId, value: va, local: la.local },
        b: { zone: b.zone.timezoneId, value: vb, local: lb.local },
      });
    }
  }
}

// ------------------------------------------------------------------ one step of the walk
// explore.server: the app's web server, started in this service for the step (as Playwright's
// webServer), and stopped at the step's end
async function startServer() {
  if (!cfg.server) return null;
  const out = fs.openSync(path.join(own, `server-${step}.log`), 'a');
  const child = spawn('/bin/sh', ['-c', cfg.server], { stdio: ['ignore', out, out], detached: true });
  for (let i = 0; i < 300; i++) {
    try {
      await fetch(start.href, { signal: AbortSignal.timeout(1000) });
      return child;
    } catch {
      await new Promise((r) => setTimeout(r, 200));
    }
  }
  log(`walk ${step}: the web server of explore.server did not answer at ${start.href} within 60 s`);
  return child;
}

// What the server acknowledged: every write, answered 2xx. A write is a request under
// watch.requests whose path matches watch.failures_of, or without that key every request that
// is not a GET. Each goes to walk/acks.jsonl with the printable text of the request and the
// answer. $HYDO_ACKED gets one word per resource name in them, `<the path's last part>:<name>`
// (such as CreateMemo:memos/T5k4x8o5), or the path's last part alone: the file is a list of
// words, and a power cut keeps it for the recovery boot. A project's own checks read them.
// Since Milestone 273 each write also adds `<METHOD>:<path>=<id>` for every id of the objects
// that a JSON answer returns (its own `id`, and the `id` of each object in a field or a list of
// it), or `<METHOD>:<path>` without one: a REST API names a new object by a number, as Vikunja's
// `POST /api/v2/projects/1/tasks/bulk` answers {"tasks":[{"id":6,...}]}. watch.failures_of
// matches the path or `<METHOD> <path>` (an API whose reads and writes share a path).
const writesRe = watch.failures_of ? new RegExp(watch.failures_of) : null;
const isWrite = (method, p) => (writesRe ? writesRe.test(p) || writesRe.test(`${method} ${p}`) : method !== 'GET');
// Milestone 401: the last part of a path that a write's answer redirects to names the new object
// (Gitea's `{"redirect": "/hydo/demo/issues/3"}`, or a form's `Location: /hydo/demo/issues/3`).
function idOfPath(p) {
  if (typeof p !== 'string' || !p) return '';
  let last = '';
  try {
    last = new URL(p, start).pathname.split('/').filter(Boolean).pop() || '';
  } catch {
    return '';
  }
  return /^[A-Za-z0-9_-]+$/.test(last) ? last : '';
}
function idsOf(text) {
  let v;
  try {
    v = JSON.parse(text);
  } catch {
    return [];
  }
  const out = [];
  const take = (o) => {
    if (o && typeof o === 'object' && !Array.isArray(o) && (typeof o.id === 'number' || (typeof o.id === 'string' && /^[A-Za-z0-9_-]+$/.test(o.id)))) out.push(String(o.id));
  };
  if (Array.isArray(v)) v.forEach(take);
  else if (v && typeof v === 'object') {
    take(v);
    if (out.length === 0) for (const f of Object.values(v)) Array.isArray(f) ? f.forEach(take) : take(f);
    // Milestone 401: an answer without an id that redirects to the new object's page
    if (out.length === 0 && typeof v.redirect === 'string') {
      const id = idOfPath(v.redirect);
      if (id) out.push(id);
    }
  }
  return [...new Set(out)].slice(0, 20);
}
// Milestone 401: the writes of the setup steps (sign-up, a new repository, ...), counted from 1
// in each run. A write of the setup is any request but a GET that the server answered 2xx, or a
// form's POST that it answered with a redirect, whatever watch.requests and failures_of say.
// Each gives the record `walk.setup_acked` (in a run whose schedule reacts to the walk), so that
// `A=walk.setup_acked#<k>[+<ms>]:cut` cuts the power right after the k-th of them.
let setupWrites = 0;
function watchAcks(context, u) {
  context.on('response', async (res) => {
    const req = res.request();
    const t = req.resourceType();
    const st = res.status();
    // Milestone 401: a form's POST answered with a redirect is a write the server answered too
    const redirected = t === 'document' && req.method() !== 'GET' && st >= 300 && st <= 399;
    if (u.inSetup && req.method() !== 'GET' && (t === 'fetch' || t === 'xhr' || t === 'document') && ((st >= 200 && st <= 299) || redirected)) {
      setupWrites++;
      let sp = '';
      try {
        sp = new URL(req.url()).pathname;
      } catch {
        sp = '';
      }
      record('walk.setup_acked', 'the server answered a write of the walk\'s setup', { step, k: setupWrites, method: req.method(), path: sp });
    }
    if (!redirected && ((t !== 'fetch' && t !== 'xhr') || st < 200 || st > 299)) return;
    let p;
    try {
      p = new URL(req.url()).pathname;
    } catch {
      return;
    }
    if (watch.requests && !p.startsWith(watch.requests)) return;
    if (!isWrite(req.method(), p)) return;
    const printable = (b) =>
      (b || '')
        .toString('latin1')
        .replace(/[^\x20-\x7e]+/g, ' ')
        .trim()
        .slice(0, 600);
    let answer = '';
    let ids = [];
    if (redirected) {
      // Milestone 401: a redirect has no body; its Location names the new object's page
      const loc = res.headers()['location'] || '';
      answer = printable(Buffer.from(`Location: ${loc}`));
      const id = idOfPath(loc);
      if (id) ids = [id];
    } else {
      try {
        const body = await res.body();
        answer = printable(body);
        ids = idsOf(body.toString('utf8'));
      } catch {
        answer = '';
      }
    }
    const sent = printable(req.postDataBuffer());
    const names = [...new Set(`${sent} ${answer}`.match(/\b[a-z][a-z0-9_-]*\/[A-Za-z0-9_-]{6,}\b/g) || [])].slice(0, 6);
    fs.appendFileSync(path.join(own, 'acks.jsonl'), JSON.stringify({ t: Date.now(), step, ...(u.id === 'a' ? {} : { user: u.id }), method: req.method(), path: p, status: res.status(), names, ids, sent, answer }) + '\n');
    record('walk.write_acked', 'the server answered a write of the walk', { step, method: req.method(), path: p });
    if (reloadCfg || second) {
      let raw = '';
      try {
        raw = (await res.body()).toString('utf8');
      } catch {
        raw = '';
      }
      madeBy(u, req.method(), p, raw, ids);
    }
    if (ackedFile) {
      try {
        const last = p.split('/').filter(Boolean).pop() || p;
        const words = names.length ? names.map((n) => `${last}:${n}`) : [last];
        const at = `${req.method()}:${p.replace(/\s+/g, '')}`;
        words.push(...(ids.length ? ids.map((id) => `${at}=${id}`) : [at]));
        fs.appendFileSync(ackedFile, words.join('\n') + '\n');
      } catch {
        /* no acknowledged-work file in this guest */
      }
    }
  });
}

// One account's browser for the step: its context (with its zone, its saved session and, with
// rec, the video), its page, and the setup or the page where its last step ended.
async function openAccount(browser, u, recording) {
  let state = null;
  try {
    state = JSON.parse(fs.readFileSync(u.statePath, 'utf8'));
  } catch {
    state = null;
  }
  u.state = state;
  const opts = { viewport: { width: 1280, height: 720 }, ...u.zone };
  if (state && state.storage) opts.storageState = state.storage;
  if (recording && u.id === 'a') opts.recordVideo = { dir: path.join(own, 'video'), size: { width: 640, height: 360 } };
  u.context = await browser.newContext(opts);
  await u.context.tracing.start({ screenshots: false, snapshots: true, title: u.id === 'a' ? title : `${title} (${u.label})` });
  watchAcks(u.context, u);
  if (reloadCfg) watchValues(u);
  if (second) {
    await watchBodies(u);
    watchServer(u, ackedFile);
  }
  u.page = await u.context.newPage();
  // when the page last loaded a document (the reload check with two accounts)
  u.loadedAt = Date.now();
  u.page.on('domcontentloaded', () => {
    u.loadedAt = Date.now();
  });
  u.signedIn = false;
}
async function openPage(u) {
  who = u;
  const page = u.page;
  const state = u.state;
  let error = '';
  try {
    if (!state || !state.signedIn) {
      if (u.setup.length) log(`walk ${step}: ${u.id === 'a' ? '' : `(${u.label}) `}setup (${u.setup.length} steps)`);
      if (!u.setup.some((s) => s.open !== undefined)) {
        await page.goto(start.href, { timeout: 30000 });
        emit(`await page.goto(${q(start.pathname + start.search)});`);
      }
      u.inSetup = true;
      try {
        await setup(page, u.setup);
      } finally {
        u.inSetup = false;
      }
      u.didSetup = true;
    } else {
      await page.goto(state.url, { timeout: 30000 });
      emit(`await page.goto(${q(new URL(state.url).pathname + new URL(state.url).search)});`);
    }
    u.signedIn = true;
  } catch (e) {
    error = `the walk could not open its page: ${String(e.message || e).split('\n')[0].slice(0, 200)}`;
    log(`walk ${step}: ${u.id === 'a' ? '' : `(${u.label}) `}${error}`);
    emit(`// not done in hydo's run: ${error}`);
  }
  await frame(page, 'start', u.signedIn ? `open ${shortPath(page.url())}` : error, u.signedIn ? {} : { failed: true });
  if (u.signedIn) await signInAgain(page, 'start');
  return error;
}

async function main() {
  const t0 = Date.now();
  const server = await startServer();
  const browser = await chromium.launch({ headless: true });
  // the controller copies these files out through the agent, about 1.5 KB per call, after the
  // verdict: with rec, a video of the last step that takes an action, where a walk's failure
  // shows most often (Milestone 264: a shrunk walk leaves the steps after its failure without
  // actions). Since Milestone 334 every step records a trace (DOM snapshots, no screenshots),
  // which the controller copies only when the run fails; with rec the recorded step's trace is
  // copied always, as before.
  const nsteps = cfg.steps || 1;
  const acts = (s) => Array.from({ length: actions }, (_, k) => k).some((k) => !walk.skip.has(`${s}.${k}`));
  let lastActive = nsteps - 1;
  while (lastActive > 0 && !acts(lastActive)) lastActive--;
  // rec<s> names the step to record (Milestone 267: the step whose failure the replay shows)
  const recording = walk.rec && step === (walk.recStep ?? lastActive);
  for (const u of accounts) await openAccount(browser, u, recording);
  eventsSoFar();
  let status = 'passed';
  let error = '';
  for (const u of accounts) {
    const e = await openPage(u);
    if (e && u.id === 'a') {
      status = 'failed';
      error = e;
    }
  }
  // Milestone 396: the first account's steps that share an object with the second account,
  // once, after both made their accounts
  if (second && Array.isArray(second.share) && second.share.length && !book.shared_done && accounts.every((u) => u.signedIn)) {
    who = accounts[0];
    const back = accounts[0].page.url();
    try {
      log(`walk ${step}: share with the second account (${second.share.length} steps)`);
      await setup(accounts[0].page, second.share);
      book.shared_done = true;
      await accounts[0].page.goto(back, { timeout: 30000 });
      emit(`await page.goto(${q(shortPath(back))});`);
    } catch (e) {
      log(`walk ${step}: share with the second account: not done (${String((e && e.message) || e).split('\n')[0].slice(0, 160)})`);
    }
    await frame(accounts[0].page, 'share', 'share with the second account');
    // the second account's page loads again, so that it shows what was shared with it
    who = accounts[1];
    await accounts[1].page.reload({ timeout: 30000 }).catch(() => {});
    emit('await page.reload();');
  }
  if (walk.rec && !script) {
    log(`walk ${step}: this recording has no script of the run it replays (${SCRIPT}), so the walk chooses its actions again and may take others`);
  }
  let missed = 0;
  for (let k = 0; k < actions; k++) {
    if (walk.skip.has(`${step}.${k}`)) continue;
    const scripted = script ? script.get(`${step}.${k}`) : undefined;
    const u = scripted ? accounts.find((x) => x.id === (scripted.u || 'a')) || accounts[0] : userOf(k);
    who = u;
    u.slot = k;
    record('walk.action', 'the walk starts an action', u.id === 'a' ? { step, k } : { step, k, user: u.id });
    let done;
    if (script) {
      if (!scripted) {
        missed++;
        log(`walk ${step}.${k}: not in the script: the run that this replays took no action ${step}.${k}, so the replay takes none`);
        emit(`// left out in hydo's recording replay: the run that it replays took no action ${step}.${k}`);
        continue;
      }
      done = await replay(u.page, scripted);
      if (done.act.missing) missed++;
    } else {
      done = await act(u.page, k);
    }
    if (u.id !== 'a') done.act.u = u.id;
    if (reloadCfg && typeof done.act.value === 'string' && done.act.value.trim().length >= 3) written.add(done.act.value.replace(/\s+/g, ' ').trim());
    const by = u.id === 'a' ? '' : `(${u.label}) `;
    log(`walk ${step}.${k}: ${by}${done.what}`);
    log(`walk-act ${step}.${k} ${JSON.stringify(done.act)}`);
    emit(...done.lines);
    await frame(u.page, k, done.what, done.act.failed || done.act.missing ? { failed: true } : {});
    await signInAgain(u.page, k);
    if (twin) {
      // the second browser repeats the action in its own zone
      const b = accounts[1];
      who = b;
      b.slot = k;
      const a2 = { ...done.act };
      delete a2.failed;
      delete a2.missing;
      const tw = await replay(b.page, a2);
      log(`walk ${step}.${k}: (the twin in ${b.zone.timezoneId}) ${tw.what}`);
      emit(...tw.lines);
      await frame(b.page, `${String(k).padStart(3, '0')}-twin`, tw.what, tw.act.failed || tw.act.missing ? { failed: true } : {});
      await signInAgain(b.page, k);
      await accounts[0].page.waitForTimeout(500);
      zonesAgree(k);
      await noLeak(b, k);
      who = u;
    }
    if (reloadCfg && reloadWants(k)) await reloadCheck(u, k, done.what);
    if (second) {
      await noLeak(u, k);
      if (!twin) await changeReaches(u, k, done.act);
    }
  }
  if (script) {
    log(`walk ${step}: the recording replay ${missed ? `left out ${missed} action${missed === 1 ? '' : 's'}` : 'repeated every action'} of the run it replays`);
  }
  await accounts[0].page.waitForTimeout(quiet);
  if (second && cfg.read_back) for (const u of accounts) await openTheirs(u);
  for (const u of accounts) {
    try {
      const url = u.page.url();
      if (url.startsWith('http')) {
        fs.writeFileSync(u.statePath, JSON.stringify({ url, signedIn: u.signedIn || !!(u.state && u.state.signedIn), storage: await u.context.storageState() }));
      }
    } catch {
      /* the page went away: the next step starts where this one started */
    }
  }
  clockSeen();
  if (reloadCfg || second) fs.writeFileSync(USERS, JSON.stringify(book));
  if (reloadCfg) fs.writeFileSync(VALUES, JSON.stringify([...written].slice(-4000)));
  // A recording larger than this stays in the guest: the copy out of it must fit the run's copy
  // budget, and a trace's snapshots carry the app's scripts and styles (Memos's: megabytes).
  const keep = (file, why, extra) => {
    let size = 0;
    try {
      size = fs.statSync(path.join(shots, file)).size;
    } catch {
      return;
    }
    if (size > RECORDING_MAX) {
      log(`walk ${step}: ${file} has ${size} bytes, more than ${RECORDING_MAX}; it stays in the guest (${path.join(shots, file)})`);
      return;
    }
    indexLine(file, why, extra);
  };
  for (const u of accounts) {
    const trace = u.id === 'a' ? `walk-step-${step}.trace.zip` : `walk-step-${step}-${u.id}.trace.zip`;
    await u.context.tracing.stop({ path: path.join(shots, trace) }).catch(() => {});
    // only: failed (Milestone 334): the controller copies it when the run fails, or at a power cut
    const whose = u.id === 'a' ? '' : ` (${u.label})`;
    keep(trace, `the Playwright trace of step ${step} of the walk${whose} (npx playwright show-trace)`, recording && u.id === 'a' ? {} : { only: 'failed', step });
  }
  const video = accounts[0].page.video();
  for (const u of accounts) await u.context.close();
  if (video) {
    const file = `walk-step-${step}.webm`;
    await video.saveAs(path.join(shots, file)).catch(() => {});
    keep(file, 'the video of the walk');
  }
  await browser.close();
  if (server) {
    try {
      process.kill(-server.pid, 'SIGTERM');
    } catch {
      /* gone already */
    }
  }
  // the walk so far as one Playwright test
  fs.writeFileSync(path.join(own, `repro-${step}.json`), JSON.stringify(code));
  const steps = [];
  for (let s = 0; s <= step; s++) {
    try {
      steps.push(JSON.parse(fs.readFileSync(path.join(own, `repro-${s}.json`), 'utf8')));
    } catch {
      steps.push(['// this step did not run']);
    }
  }
  fs.writeFileSync(path.join(shots, 'repro.spec.ts'), reproSpec(steps));
  indexLine('repro.spec.ts', 'the walk as a Playwright test');
  const ms = Date.now() - t0;
  event({ kind: 'test', test: title, file: 'walk', status, expected: 'passed', ms, error });
  log(`test "${title}" ${status} in ${(ms / 1000).toFixed(1)} s${error ? `: ${error}` : ''}`);
}

// ------------------------------------------------------------------ the read-back check
// `browser.read_back` (Milestone 334): the pages show what the server acknowledged. Each entry of
// cfg.read_back.objects names the writes it judges (a regular expression over `<METHOD> <path>`
// of an acknowledged write that returned an id), the page that lists such an object (a path,
// with {id} and the regular expression's named groups), how the page shows it (a Playwright
// selector, with the same places), and the writes after which it is gone on purpose (`unless`).
const ACKED_WORD = /^(GET|POST|PUT|PATCH|DELETE):(\S+?)(?:=([A-Za-z0-9_-]+))?$/;
const esc = (x) => String(x).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const fill = (tpl, vals, quote = (x) => x) => tpl.replace(/\{([A-Za-z_][A-Za-z0-9_]*)\}/g, (m, k) => (k in vals ? quote(vals[k]) : m));
// the kind of object a write makes: the last word of its path that is not a number or a verb of
// the API (POST /api/v2/projects/1/tasks/bulk makes tasks), in the singular for the sentences
function kindOf(p) {
  const parts = p.split('/').filter((x) => x && !/^\d+$/.test(x) && !/^(bulk|batch|new|create|api|v\d+)$/i.test(x));
  return parts.pop() || '';
}
const singular = (k) => (k.endsWith('ies') ? `${k.slice(0, -3)}y` : k.endsWith('s') && !k.endsWith('ss') ? k.slice(0, -1) : k) || 'object';

function ackedWrites() {
  let text = '';
  try {
    text = fs.readFileSync(ackedFile, 'utf8');
  } catch {
    text = '';
  }
  const out = [];
  for (const w of text.split(/\s+/)) {
    const m = ACKED_WORD.exec(w);
    if (m) out.push({ method: m[1], path: m[2], id: m[3], line: `${m[1]} ${m[2]}` });
  }
  return out;
}

// The objects to look for: one per entry and id, the last write that returned it.
function wanted(rb, writes) {
  const objs = new Map();
  const goneBy = [];
  for (const [n, e] of (rb.objects || [{}]).entries()) {
    const re = new RegExp(e.writes || '^(POST|PUT) ');
    for (const w of writes) {
      if (!w.id) continue;
      const m = re.exec(w.line);
      if (!m) continue;
      const kind = kindOf(w.path);
      const vals = { ...(m.groups || {}), id: w.id };
      const unless = new RegExp(fill(e.unless || (kind ? `^DELETE \\S*/${esc(kind)}/{id}$` : '^DELETE \\S*/{id}$'), vals, esc));
      const gone = writes.find((x) => unless.test(x.line));
      const key = `${n}\u0000${w.id}`;
      if (gone) {
        objs.delete(key);
        goneBy.push(`${e.name || singular(kind)} ${w.id} (${gone.line})`);
        continue;
      }
      const shows = e.shows || (kind ? `a[href$="/${kind}/{id}"], a[href*="/${kind}/{id}/"]` : 'a[href$="/{id}"]');
      objs.set(key, {
        id: w.id,
        name: `${e.name || singular(kind)} ${w.id}`,
        write: w.line,
        page: fill(e.page || start.pathname + start.search, vals, encodeURIComponent),
        shows: fill(shows, vals),
      });
    }
  }
  return { objs: [...objs.values()], goneBy };
}

// Milestone 396: the objects that the second account made, by its `walk-b:` words
function madeByB() {
  let text = '';
  try {
    text = fs.readFileSync(ackedFile, 'utf8');
  } catch {
    text = '';
  }
  const out = new Set();
  for (const w of text.split(/\s+/)) {
    const m = /^walk-b:(\w+):(\S+?)=([A-Za-z0-9_-]+)$/.exec(w);
    if (m) out.add(`${m[1]} ${m[2]}=${m[3]}`);
  }
  return out;
}

async function readBackMain() {
  const rb = cfg.read_back || {};
  const writes = ackedWrites();
  const { objs, goneBy } = wanted(rb, writes);
  const theirs = madeByB();
  for (const o of objs) if (theirs.has(`${o.write}=${o.id}`)) o.owner = 'b';
  const left = goneBy.length ? `; ${goneBy.length} left out because a later acknowledged write removed them, such as the ${goneBy[0]}` : '';
  // --list: what the check would look for, without a browser (hydo-manifest's tests)
  if (process.argv[4] === '--list') {
    console.log(JSON.stringify({ objects: objs, left_out: goneBy }));
    process.exit(0);
  }
  if (objs.length === 0) {
    console.log(`no acknowledged write that browser.read_back names returned an id (${writes.length} acknowledged writes in all), so no page had an object to show${left}`);
    process.exit(0);
  }
  const wait = rb.wait_ms ?? 10000;
  const server = await startServer();
  const browser = await chromium.launch({ headless: true });
  const stop = async (code) => {
    await browser.close().catch(() => {});
    if (server) {
      try {
        process.kill(-server.pid, 'SIGTERM');
      } catch {
        /* gone already */
      }
    }
    process.exit(code);
  };
  const missing = [];
  let shot = 0;
  let n = 0;
  const byPage = new Map();
  // each account's objects in its own browser: the first account's, then the second's
  for (const u of accounts) {
    const mine = objs.filter((o) => (o.owner || 'a') === u.id);
    if (!mine.length) continue;
    who = u;
    let state = null;
    try {
      state = JSON.parse(fs.readFileSync(u.statePath, 'utf8'));
    } catch {
      state = null;
    }
    const opts = { viewport: { width: 1280, height: 720 }, ...u.zone };
    if (state && state.storage) opts.storageState = state.storage;
    const context = await browser.newContext(opts);
    const page = await context.newPage();
    eventsSoFar();
    // the walk's session; in a recovery boot, or when the walk never signed in, the setup steps
    // (the second account's sign-in steps, or its setup)
    if (!state || !state.signedIn) {
      const steps = u.id === 'a' ? rb.setup || cfg.setup || [] : u.signIn || u.setup;
      try {
        if (!steps.some((x) => x.open !== undefined)) await page.goto(start.href, { timeout: 30000 });
        await setup(page, steps);
      } catch (e) {
        const why = String((e && e.message) || e).split('\n')[0].slice(0, 200);
        await frame(page, 'setup', `sign in again: ${why}`, { failed: true });
        console.log(
          `The pages could not be opened to look for the ${mine.length} objects that the server acknowledged${u.id === 'a' ? '' : ` to ${u.label}`}, such as the ${mine[0].name} (${mine[0].write}): ` +
            `the setup steps of browser.read_back failed: ${why}`,
        );
        await stop(1);
      }
    }
    const pages = new Map();
    for (const o of mine) {
      if (!pages.has(o.page)) pages.set(o.page, []);
      pages.get(o.page).push(o);
      if (!byPage.has(o.page)) byPage.set(o.page, []);
      byPage.get(o.page).push(o);
    }
    let signedAgain = false;
    for (const [p, list] of pages) {
      let open = '';
      try {
        await page.goto(new URL(p, start).href, { timeout: 30000 });
        // Milestone 390: the walk's session ended (a clock step past the token's time): the page
        // asks to sign in, and the check signs in with its setup steps, or the walk's sign_in, once
        const again = u.id === 'a' ? rb.setup || cfg.sign_in : u.signIn;
        if (again && !signedAgain && (await askedToSignIn(page, true))) {
          signedAgain = true;
          await setup(page, again);
          await frame(page, 'sign-in', `sign in again: the walk's session had ended`);
          await page.goto(new URL(p, start).href, { timeout: 30000 });
        }
      } catch (e) {
        open = String((e && e.message) || e).split('\n')[0].slice(0, 160);
      }
      const t0 = Date.now();
      let notYet = list;
      while (!open) {
        const still = [];
        for (const o of notYet) {
          const c = await page.locator(o.shows).count().catch(() => 0);
          if (c === 0) still.push(o);
        }
        notYet = still;
        if (notYet.length === 0 || Date.now() - t0 >= wait) break;
        await page.waitForTimeout(500);
      }
      n++;
      await frame(page, n, `look on ${p} for ${list.length} acknowledged object${list.length === 1 ? '' : 's'}: ${notYet.length} not shown`, notYet.length ? { failed: true } : {});
      if (notYet.length) {
        let file = '';
        try {
          file = `read-back-${++shot}.png`;
          await page.screenshot({ path: path.join(shots, file) });
          indexLine(file, `the page ${p} without ${notYet.length === 1 ? notYet[0].name : `${notYet.length} acknowledged objects`}`);
        } catch {
          file = '';
        }
        for (const o of notYet) missing.push({ ...o, file, open, secs: ((Date.now() - t0) / 1000).toFixed(1) });
      }
    }
    await context.close().catch(() => {});
  }
  if (missing.length === 0) {
    const pages = [...byPage.keys()];
    console.log(
      `every one of the ${objs.length} objects that the server acknowledged and browser.read_back names is shown, on ${pages.length === 1 ? `the page ${pages[0]}` : `${pages.length} pages`}${left}`,
    );
    await stop(0);
  }
  for (const m of missing.slice(1, 20)) console.log(`also not shown on ${m.page}: the ${m.name} (${m.write})`);
  const f = missing[0];
  const how = f.open ? `the page did not open (${f.open})` : `no element matches ${f.shows} after ${f.secs} s`;
  const more = missing.length > 1 ? `; ${missing.length} of ${objs.length} acknowledged objects are not shown` : '';
  const whose = f.owner === 'b' ? ` to the second account` : '';
  console.log(
    `The page ${f.page} does not show the ${f.name} that the server acknowledged${whose} (${f.write} answered with its id): ${how}${more}.` +
      `${f.file ? ` Screenshot: screens/${f.file} in the run directory.` : ''}`,
  );
  await stop(1);
}

(readingBack ? readBackMain() : main()).catch((e) => {
  if (readingBack) {
    console.log(`browser.read_back could not look at the pages: ${String((e && e.message) || e).split('\n')[0].slice(0, 200)}`);
    process.exit(2);
  }
  log(`walk ${step}: the walker stopped: ${String((e && e.stack) || e).split('\n').slice(0, 3).join(' / ')}`);
  event({ kind: 'test', test: title, file: 'walk', status: 'failed', expected: 'passed', ms: 0, error: String(e && e.message) });
  process.exit(1);
});
