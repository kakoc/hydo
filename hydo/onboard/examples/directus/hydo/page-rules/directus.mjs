// directus.mjs <rule> <dump dir> <$HYDO_ACKED>: Directus's own promises over its database and its
// data studio. The invariants of hydo.yaml first write what PostgreSQL holds into the dump
// folder (psql in the database's image), then run this file in the browser's image.
//
// The walk writes one word to $HYDO_ACKED for each write that Directus answered 2xx:
// `<METHOD>:<path>=<id>`, such as POST:/items/tasks=5 or PATCH:/items/tasks/5=5, or without the
// id, such as DELETE:/items/tasks/5 or PATCH:/items/tasks for a change of several items.
//
//   saved      every task and project that Directus answered as created is in its table, unless
//              an acknowledged DELETE removed it afterwards.
//   revisions  every row of tasks and projects has the activity row of its creation and a
//              revision. Directus keeps the whole history of a collection whose accountability is
//              "all" (the default), and writes both in the transaction of the change
//              (api/src/services/items.ts, createOne and updateMany).
//   studio     the data studio, signed in as the walk's account, shows the item count of the
//              database for tasks and for projects ("12 Items" in the header of the list). The
//              studio reads its lists through Directus's data cache in Redis, which
//              CACHE_AUTO_PURGE purges at every create, update and delete.
//
// Exit 0: it holds; 1: it does not; 3: cannot check now (the dump or the page could not be read).
import fs from 'node:fs';

const [rule, dir, acked] = process.argv.slice(2);
let words = [];
try {
  words = fs.readFileSync(acked, 'utf8').split(/\s+/).filter(Boolean);
} catch {
  words = [];
}

function rows(name) {
  // psql -At output: one row per line, the columns separated by |
  try {
    const t = fs.readFileSync(`${dir}/${name}.txt`, 'utf8');
    return t.split('\n').filter(Boolean).map((l) => l.split('|'));
  } catch (e) {
    console.log(`the dump ${dir}/${name}.txt could not be read: ${e.message}`);
    process.exit(3);
  }
}

const KINDS = ['tasks', 'projects'];

if (rule === 'saved') {
  let bad = 0;
  let judged = 0;
  for (const kind of KINDS) {
    const have = new Set(rows(kind).map((r) => r[0]));
    const made = new Map(); // id -> the word
    const gone = new Set();
    for (const w of words) {
      let m;
      if ((m = new RegExp(`^POST:/items/${kind}=(\\d+)$`).exec(w))) made.set(m[1], w);
      else if ((m = new RegExp(`^DELETE:/items/${kind}/(\\d+)(?:=\\d+)?$`).exec(w))) gone.add(m[1]);
      else if (new RegExp(`^DELETE:/items/${kind}$`).test(w)) gone.add('*');
    }
    for (const [id, w] of made) {
      if (gone.has(id) || gone.has('*')) continue;
      judged++;
      if (!have.has(id)) {
        bad++;
        console.log(`the ${kind.slice(0, -1)} ${id} that Directus answered as created (${w}) is not in the table ${kind}`);
      }
    }
  }
  if (bad) process.exit(1);
  console.log(`every acknowledged creation is in its table (${judged} judged)`);
  process.exit(0);
}

if (rule === 'revisions') {
  let bad = 0;
  let judged = 0;
  const acts = rows('activity'); // collection|item|action
  const revs = rows('revisions'); // collection|item
  for (const kind of KINDS) {
    const created = new Set(acts.filter((a) => a[0] === kind && a[2] === 'create').map((a) => a[1]));
    const revised = new Set(revs.filter((r) => r[0] === kind).map((r) => r[1]));
    for (const [id] of rows(kind)) {
      judged++;
      if (!created.has(id)) {
        bad++;
        console.log(`the row ${kind}/${id} has no activity row of its creation in directus_activity`);
      } else if (!revised.has(id)) {
        bad++;
        console.log(`the row ${kind}/${id} has no revision in directus_revisions`);
      }
    }
  }
  if (bad) process.exit(1);
  console.log(`every row of tasks and projects has its creation's activity and a revision (${judged} judged)`);
  process.exit(0);
}

if (rule === 'studio') {
  const { chromium } = await import(process.env.RULES_PLAYWRIGHT || '/opt/hydo/web/walk/node_modules/playwright-core/index.mjs');
  const base = process.env.DIRECTUS_URL || 'http://10.89.0.13:8055';
  const want = {};
  for (const kind of KINDS) want[kind] = rows(kind).length;
  let browser;
  try {
    browser = await chromium.launch({ headless: true, ...(process.env.RULES_CHANNEL ? { channel: process.env.RULES_CHANNEL } : {}) });
  } catch (e) {
    console.log(`the browser did not start: ${e.message}`);
    process.exit(3);
  }
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 800 } })).newPage();
  try {
    await page.goto(`${base}/admin/login`, { timeout: 30000 });
    await page.getByPlaceholder('Email', { exact: true }).or(page.getByLabel('Email', { exact: true })).first().fill('ana@example.com');
    await page.getByPlaceholder('Password', { exact: true }).or(page.getByLabel('Password', { exact: true })).first().fill('hydo-pass-1');
    await page.getByRole('button', { name: 'Sign In', exact: true }).click();
    await page.waitForURL(/\/admin\/(content|users|insights)/, { timeout: 30000 });
  } catch (e) {
    console.log(`could not sign in to the data studio as ana@example.com: ${e.message.split('\n')[0]}`);
    await browser.close();
    process.exit(3);
  }
  let bad = 0;
  for (const kind of KINDS) {
    // the header of the list: "1 Item", "12 Items", or nothing for an empty collection
    let shown = null;
    for (let i = 0; i < 4; i++) {
      await page.goto(`${base}/admin/content/${kind}`, { timeout: 30000 });
      await page.waitForTimeout(2500);
      const head = (await page.locator('header').first().innerText().catch(() => '')).replace(/\s+/g, ' ');
      const m = /(\d[\d,]*) Items?\b/.exec(head);
      shown = m ? Number(m[1].replace(/,/g, '')) : (await page.getByText('No Items').count()) > 0 ? 0 : null;
      if (shown === want[kind]) break;
      await page.waitForTimeout(5000);
    }
    if (shown === null) {
      console.log(`the list /admin/content/${kind} showed no item count`);
      await browser.close();
      process.exit(3);
    }
    if (shown !== want[kind]) {
      bad++;
      console.log(
        `the data studio's list /admin/content/${kind} shows ${shown} item${shown === 1 ? '' : 's'}, and the table ${kind} has ${want[kind]}, for 30 s after the run (read through the data cache in Redis)`,
      );
    }
  }
  await browser.close();
  if (bad) process.exit(1);
  console.log(`the data studio shows the database's counts: ${KINDS.map((k) => `${want[k]} ${k}`).join(', ')}`);
  process.exit(0);
}

console.log(`directus.mjs: no rule ${rule}`);
process.exit(2);
