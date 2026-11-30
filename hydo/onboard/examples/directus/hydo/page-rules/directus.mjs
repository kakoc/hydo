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
//   studio     the data studio's list pages, as the walk's account ana, show the rows of the
//              database for tasks and for projects: the item count of the header, and the ids of
//              the first page. The studio reads them through Directus's data cache in Redis,
//              which CACHE_AUTO_PURGE purges at every create, update and delete.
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
  // The data studio's own reads, as its list page sends them: the item count
  // (aggregate[countDistinct]=id) and the first page of the list, with the Referer of the list
  // page. Directus keys its cache by the user and the exact query, and serves the studio's reads
  // from the cache when CACHE_AUTO_PURGE is on (api/src/utils/should-skip-cache.ts), so these are
  // the answers that the list page shows.
  const base = process.env.DIRECTUS_URL || 'http://10.89.0.13:8055';
  const get = async (path, token, referer) => {
    const r = await fetch(base + path, { headers: { authorization: `Bearer ${token}`, referer } });
    if (!r.ok) throw new Error(`GET ${path}: ${r.status}`);
    return (await r.json()).data;
  };
  let token;
  try {
    const r = await fetch(`${base}/auth/login`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ email: 'ana@example.com', password: 'hydo-pass-1' }),
    });
    token = (await r.json()).data.access_token;
  } catch (e) {
    console.log(`could not sign in as ana@example.com: ${e.message}`);
    process.exit(3);
  }
  const FIELDS = { tasks: 'due_date,hours,status,title,id', projects: 'description,name,id' };
  let bad = 0;
  const said = [];
  for (const kind of KINDS) {
    const want = rows(kind).map((r) => Number(r[0]));
    const referer = `${base}/admin/content/${kind}`;
    let count;
    let listed;
    // Directus purges the cache before it answers a write, so a stale answer does not end by
    // itself: the rule asks for 30 s
    for (let i = 0; i < 4; i++) {
      try {
        count = Number((await get(`/items/${kind}?aggregate%5BcountDistinct%5D=id`, token, referer))[0].countDistinct.id);
        listed = (await get(`/items/${kind}?limit=25&fields=${FIELDS[kind]}&sort%5B%5D=id&page=1`, token, referer)).map((o) => o.id);
      } catch (e) {
        console.log(`the studio's read of ${kind} failed: ${e.message}`);
        process.exit(3);
      }
      if (count === want.length && want.slice(0, 25).every((id) => listed.includes(id))) break;
      await new Promise((res) => setTimeout(res, 10000));
    }
    const missing = want.slice(0, 25).filter((id) => !listed.includes(id));
    if (count !== want.length || missing.length) {
      bad++;
      console.log(
        `the data studio's list /admin/content/${kind} counts ${count} and lists ${listed.length} (the ids ${listed.join(', ') || 'none'}), and the table ${kind} has ${want.length}` +
          (missing.length ? `: the list lacks ${missing.map((id) => `${kind}/${id}`).join(', ')}` : '') +
          ', for 30 s after the run (answers of the data cache in Redis)',
      );
    }
    said.push(`${want.length} ${kind}`);
  }
  if (bad) process.exit(1);
  console.log(`the data studio's lists show the database's rows: ${said.join(', ')}`);
  process.exit(0);
}

console.log(`directus.mjs: no rule ${rule}`);
process.exit(2);
