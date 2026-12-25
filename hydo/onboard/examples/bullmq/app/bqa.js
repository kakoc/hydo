// bqa: a small application on BullMQ 6.9.1 for hydo's test (bug campaign Y). One program, three
// roles:
//   node bqa.js api      HTTP on :3000: POST /add?name=<job|flaky>&id=<id> adds a job with jobId
//                        <id>; GET /job?id=<id> reads one job; GET /counts reads the queue's counts
//   node bqa.js worker   a Worker (concurrency 2) that writes each step of each job to the effects
//                        file (synced): "start", then "work" (job) or "try" (flaky, which throws)
//   node bqa.js migrate  the PostgreSQL schema migration (BullMQ's runMigrations)
// The backend is BQ_BACKEND: postgres (createPostgresBackend) or redis.
'use strict';
const http = require('http');
const fs = require('fs');
const { Queue, Worker, createPostgresBackend, runMigrations } = require('bullmq');

const BACKEND = process.env.BQ_BACKEND || 'postgres';
const PG = process.env.BQ_PG || 'postgres://postgres:postgres@postgres:5432/postgres';
const REDIS = { host: process.env.BQ_REDIS_HOST || 'redis', port: 6379, maxRetriesPerRequest: null };
const FX = process.env.BQ_FX || '/fx/effects';
const NAME = 'hydo';
const sleep = ms => new Promise(r => setTimeout(r, ms));

function opts(extra) {
  return Object.assign({ connection: BACKEND === 'postgres' ? PG : REDIS }, extra || {});
}
function make(Cls, ...args) {
  return BACKEND === 'postgres' ? new Cls(...args, createPostgresBackend) : new Cls(...args);
}

// log appends one line to the effects file and syncs it before the step goes on.
function log(line) {
  const fd = fs.openSync(FX, 'a');
  try {
    fs.writeSync(fd, `${line} ${process.env.HOSTNAME || process.pid} ${Date.now()}\n`);
    fs.fsyncSync(fd);
  } finally {
    fs.closeSync(fd);
  }
}

async function migrate() {
  if (BACKEND !== 'postgres') return;
  const { Pool } = require('pg');
  for (let i = 0; ; i++) {
    const pool = new Pool({ connectionString: PG });
    try {
      const client = await pool.connect();
      try {
        await runMigrations(client);
      } finally {
        client.release();
      }
      await pool.end();
      console.log('migrations done');
      return;
    } catch (e) {
      console.error('migrate:', e.message);
      await pool.end().catch(() => {});
      await sleep(1000);
    }
  }
}

async function api() {
  await migrate();
  const queue = make(Queue, NAME, opts());
  queue.on('error', e => console.error('queue error:', e.message));
  const srv = http.createServer(async (req, res) => {
    const u = new URL(req.url, 'http://x');
    const send = (code, obj) => {
      res.writeHead(code, { 'content-type': 'application/json' });
      res.end(JSON.stringify(obj));
    };
    try {
      if (req.method === 'POST' && u.pathname === '/add') {
        const name = u.searchParams.get('name') || 'job';
        const id = u.searchParams.get('id');
        const job = await queue.add(name, { id }, {
          jobId: id,
          attempts: name === 'flaky' ? 3 : 1,
          backoff: { type: 'fixed', delay: 500 },
          removeOnComplete: false,
          removeOnFail: false,
        });
        return send(200, { id: job.id });
      }
      if (u.pathname === '/job') {
        const job = await queue.getJob(u.searchParams.get('id'));
        if (!job) return send(404, { error: 'no such job' });
        return send(200, {
          id: job.id, name: job.name, state: await job.getState(), attemptsMade: job.attemptsMade,
          stalledCounter: job.stalledCounter, failedReason: job.failedReason,
          processedOn: job.processedOn, finishedOn: job.finishedOn,
        });
      }
      if (u.pathname === '/counts') {
        return send(200, await queue.getJobCounts('wait', 'active', 'delayed', 'prioritized', 'waiting-children', 'paused', 'completed', 'failed'));
      }
      if (u.pathname === '/health') return send(200, { ok: true });
      send(404, { error: 'not found' });
    } catch (e) {
      send(500, { error: String(e && e.message) });
    }
  });
  srv.listen(3000, () => console.log('api on :3000, backend', BACKEND));
}

async function worker() {
  // The schema first: a Worker whose first schema check fails keeps that failure (bullmq PR
  // #5207), and runMigrations is safe when several processes run it at once.
  await migrate();
  const w = make(Worker, NAME, async job => {
    log(`start ${job.data.id} ${job.name} ${job.attemptsMade}`);
    await sleep(1000);
    if (job.name === 'flaky') {
      log(`try ${job.data.id} ${job.name} ${job.attemptsMade}`);
      throw new Error('flaky');
    }
    log(`work ${job.data.id} ${job.name} ${job.attemptsMade}`);
    return 'ok';
  }, opts({ concurrency: 2, lockDuration: 15000, stalledInterval: 10000 }));
  w.on('completed', job => log(`completed ${job.data.id} ${job.name} ${job.attemptsMade}`));
  w.on('failed', (job, err) => job && log(`failed ${job.data.id} ${job.name} ${job.attemptsMade} ${String(err && err.message).replace(/\s+/g, '_')}`));
  w.on('error', e => console.error('worker error:', e.message));
  console.log('worker, backend', BACKEND);
}

const role = process.argv[2];
({ api, worker, migrate }[role] || (() => { console.error('usage: bqa api|worker|migrate'); process.exit(2); }))()
  .catch(e => { console.error(e); process.exit(1); });
