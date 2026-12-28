// bga: a small application on pg-boss 12.43.0 for hydo's test (bug campaign AA). One program, two
// roles:
//   node bga.js api      HTTP on :3000: POST /send?id=<uuid>&n=<n> sends a job to the queue tx
//                        with that id; POST /state with a JSON array of ids reads each job's state and retry
//                        count, and the effect rows of each job
//   node bga.js worker   a transactional worker of tx (pg-boss runs the handler and the job's
//                        completion in one transaction): the handler inserts one effect row
//                        (job id, attempt, host) through the transaction, then waits 300 ms
// pg-boss's promise for a transactional worker: the effect rows and the completion commit together
// or not at all, so a completed job has exactly one effect row.
'use strict';
const http = require('http');
const { PgBoss } = require('pg-boss');
const { Pool } = require('pg');

const PG = process.env.BG_PG || 'postgres://postgres:postgres@postgres:5432/postgres';
const Q = 'tx';
const sleep = ms => new Promise(r => setTimeout(r, ms));

function boss() {
  const b = new PgBoss({ connectionString: PG, max: 10, monitorIntervalSeconds: 2, superviseIntervalSeconds: 2 });
  b.on('error', e => console.error('pg-boss error:', e.message));
  return b;
}

async function startBoss() {
  for (;;) {
    const b = boss();
    try {
      await b.start();
      return b;
    } catch (e) {
      console.error('start:', e.message);
      try { await b.stop({ graceful: false }); } catch (_) {}
      await sleep(1000);
    }
  }
}

async function ensureQueue(b) {
  for (;;) {
    try {
      const q = await b.getQueue(Q);
      if (!q) await b.createQueue(Q, { retryLimit: 20, retryDelay: 1, expireInSeconds: 20, heartbeatSeconds: 10 });
      return;
    } catch (e) {
      console.error('queue:', e.message);
      await sleep(1000);
    }
  }
}

async function api() {
  const pool = new Pool({ connectionString: PG, max: 5 });
  pool.on('error', e => console.error('pool error:', e.message));
  for (;;) {
    try {
      await pool.query('CREATE TABLE IF NOT EXISTS fx (job_id uuid NOT NULL, n int, attempt int, host text, at timestamptz DEFAULT clock_timestamp())');
      break;
    } catch (e) {
      console.error('fx table:', e.message);
      await sleep(1000);
    }
  }
  const b = await startBoss();
  await ensureQueue(b);
  http.createServer(async (req, res) => {
    const u = new URL(req.url, 'http://x');
    const reply = (code, obj) => { res.writeHead(code, { 'content-type': 'application/json' }); res.end(JSON.stringify(obj)); };
    try {
      if (req.method === 'POST' && u.pathname === '/send') {
        const id = u.searchParams.get('id');
        const got = await b.send(Q, { n: Number(u.searchParams.get('n')) }, { id });
        reply(200, { id: got });
      } else if (u.pathname === '/state') {
        let body = '';
        for await (const c of req) body += c;
        const ids = JSON.parse(body || '[]');
        const jobs = await pool.query('SELECT id, state, retry_count FROM pgboss.job WHERE name = $1 AND id = ANY($2::uuid[])', [Q, ids]);
        const fx = await pool.query('SELECT job_id, count(*)::int AS rows FROM fx WHERE job_id = ANY($1::uuid[]) GROUP BY job_id', [ids]);
        reply(200, { jobs: jobs.rows, fx: fx.rows });
      } else if (u.pathname === '/health') {
        reply(200, { ok: true });
      } else {
        reply(404, {});
      }
    } catch (e) {
      reply(500, { error: e.message });
    }
  }).listen(3000);
  console.log('bga api on :3000');
}

async function worker() {
  const b = await startBoss();
  await ensureQueue(b);
  const host = process.env.HOSTNAME || String(process.pid);
  for (;;) {
    try {
      await b.work(Q, { transactional: true, localConcurrency: 2, pollingIntervalSeconds: 0.5 }, async (jobs, tx) => {
        const [job] = jobs;
        await tx.executeSql('INSERT INTO fx (job_id, n, attempt, host) VALUES ($1, $2, $3, $4)', [job.id, job.data.n, job.retryCount || 0, host]);
        await sleep(300);
      });
      break;
    } catch (e) {
      console.error('work:', e.message);
      await sleep(1000);
    }
  }
  console.log('bga worker on', Q);
}

const role = process.argv[2];
(role === 'api' ? api() : worker()).catch(e => { console.error(e); process.exit(1); });
