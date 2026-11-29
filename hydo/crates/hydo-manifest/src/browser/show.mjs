// The pages after a power cut (Milestone 399, `browser.explore.film: full`,
// docs/design/ui-exploration.md, `hydo report --video`).
//
//   node show.mjs <verdict>
//
// The controller runs it in the recovery boot of a run whose check failed, after the verdict, so
// it changes nothing that the run decided. It signs in with the walk's `sign_in` steps (else
// `browser.read_back.setup`), and opens the pages of `browser.explore.show` whose `when` fits the
// failing check, else the paths that the verdict names, else the walk's start page. film.cjs,
// loaded with NODE_OPTIONS=--require, saves each step of the sign-in and each page as a line of
// the filmstrip with a full-size frame, and the boxes of the watched error elements and of the
// entry's texts. It always exits 0: it is no check.
//
// The configuration is $HYDO_WEB_WALK (as the walker's).
import fs from 'node:fs';
import path from 'node:path';

const cfg = JSON.parse(process.env.HYDO_WEB_WALK || '{}');
const verdict = process.argv[2] || process.env.HYDO_VERDICT || '';
const start = new URL(cfg.start || 'http://localhost:3000/');
const dir = process.env.HYDO_WEB_DIR || '/tmp/hydo/web';
fs.mkdirSync(path.join(dir, 'shots'), { recursive: true });
const log = (l) => process.stdout.write(`hydo-web: show: ${l}\n`);
const film = globalThis.__hydoFilm;

// the failing check's id, and the app's paths that its output names (not the guest's folders)
const id = (/\[([^\]]+)\]/.exec(verdict) || [])[1] || '';
const SYSTEM = /^\/(data|var|tmp|opt|etc|dev|proc|sys|usr|bin|sbin|lib|home|root|run|srv|mnt)(\/|$)/;
function pathsOf(text) {
  const out = [];
  for (const m of text.matchAll(/(?:^|[\s(`'"=])(\/[A-Za-z0-9._~%!$&*+,;=:@/-]*[A-Za-z0-9_/-])/g)) {
    const p = m[1];
    if (SYSTEM.test(p) || out.includes(p)) continue;
    out.push(p);
    if (out.length >= 3) break;
  }
  return out;
}
function pages() {
  const named = (cfg.show || []).filter((e) => {
    if (!e.page) return false;
    try {
      return !e.when || new RegExp(e.when).test(id);
    } catch {
      return false;
    }
  });
  if (named.length) return named.map((e) => ({ page: e.page, text: e.text || [], why: 'browser.explore.show' }));
  const from = pathsOf(verdict.replace(/^HYDO-ORACLE: \S+ \[[^\]]*\]\s*/, ''));
  if (from.length) return from.map((p) => ({ page: p, text: [], why: 'named by the check' }));
  return [{ page: start.pathname + start.search, text: [], why: "the walk's start page" }];
}

// a step of the sign-in, as the walker runs it
async function step(page, s) {
  if (s.open !== undefined) await page.goto(new URL(s.open, start).href, { timeout: 30000 });
  else if (s.click !== undefined) {
    const loc = s.role
      ? page.getByRole(s.role, { name: s.click, exact: true })
      : page.getByRole('button', { name: s.click, exact: true }).or(page.getByRole('link', { name: s.click, exact: true }));
    await loc.first().click({ timeout: 10000 });
  } else if (s.fill !== undefined) {
    await page.getByLabel(s.fill, { exact: true }).or(page.getByPlaceholder(s.fill, { exact: true })).first().fill(String(s.with ?? ''), { timeout: 10000 });
  } else if (s.type !== undefined) {
    await page.getByLabel(s.type, { exact: true }).or(page.getByPlaceholder(s.type, { exact: true })).first().pressSequentially(String(s.with ?? ''), { delay: 50, timeout: 10000 });
  } else if (s.select !== undefined) {
    await page.getByLabel(s.select, { exact: true }).first().selectOption({ label: String(s.with ?? '') }, { timeout: 10000 });
  } else if (s.press !== undefined) await page.keyboard.press(s.press);
  else if (s.see !== undefined) await page.getByText(s.see).first().waitFor({ timeout: 15000 });
  else if (s.wait !== undefined) await page.waitForTimeout(Number(s.wait));
}

async function main() {
  if (!film) {
    log('film.cjs is not loaded, so no frame is saved');
    return;
  }
  const { chromium } = await import('playwright-core');
  const browser = await chromium.launch({ headless: true });
  const z = cfg.zone || {};
  const context = await browser.newContext({ viewport: { width: 1280, height: 720 }, locale: z.locale || 'en-US', timezoneId: z.timezone || 'UTC' });
  const page = await context.newPage();
  const steps = (Array.isArray(cfg.sign_in) && cfg.sign_in.length ? cfg.sign_in : cfg.read_back && cfg.read_back.setup) || [];
  try {
    if (steps.length) {
      if (!steps.some((s) => s.open !== undefined)) await page.goto(start.href, { timeout: 30000 });
      for (const s of steps) await step(page, s);
      await film.flush();
      log(`signed in (${steps.length} steps)`);
    }
  } catch (e) {
    const why = String((e && e.message) || e).split('\n')[0].slice(0, 160);
    log(`the sign-in failed: ${why}`);
    await film.frame(page, 'show-sign-in', `sign in after the restart: not done (${why})`, [], { failed: true });
  }
  let n = 0;
  for (const p of pages()) {
    n++;
    let what = `open ${p.page} after the restart`;
    try {
      await page.goto(new URL(p.page, start).href, { timeout: 30000 });
      await page.waitForLoadState('networkidle', { timeout: 10000 }).catch(() => {});
      await page.waitForTimeout(1000);
    } catch (e) {
      what += `: not opened (${String((e && e.message) || e).split('\n')[0].slice(0, 160)})`;
    }
    await film.frame(page, `show-${n}`, what, p.text, { show: p.why, check: id || undefined });
    log(`${what} (${p.why})`);
  }
  await context.close().catch(() => {});
  await browser.close().catch(() => {});
}

main()
  .catch((e) => log(`stopped: ${String((e && e.message) || e).split('\n')[0].slice(0, 200)}`))
  .finally(() => process.exit(0));
