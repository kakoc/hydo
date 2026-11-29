// hydo report --video (Milestone 399): window.render(t) draws the frame at t seconds from the
// timeline in timeline.js (window.TL); hydo calls it for every frame and saves a screenshot of
// the page. The screenshots of the run are drawn as they are, scaled and zoomed; boxes, the
// pointer, its rings, the fault cards and the captions are drawn on top.
(function () {
  const TL = window.TL;
  const $ = (s) => document.querySelector(s);
  const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
  const ease = (x) => (x < 0.5 ? 4 * x * x * x : 1 - Math.pow(-2 * x + 2, 3) / 2);
  const lerp = (a, b, k) => a + (b - a) * k;
  const VW = 1600, VH = 900;
  // the brand's colours keep their meanings: a fault's colour only for that fault, the red only
  // for a broken promise; what to look at is drawn in the ink colours, dark with a light edge,
  // which shows on a light page and on a dark one
  const COLOURS = { look: '#1b2230', bad: '#ff4d5e', crash: '#ff9a3c', cut: '#ffc93c', clock: '#a78bfa', net: '#4aa8ff', good: '#2fd39a' };
  const CARD = { look: '#dfe5ee', bad: '#ff4d5e', crash: '#ff9a3c', cut: '#ffc93c', clock: '#a78bfa', net: '#4aa8ff', good: '#2fd39a' };

  function keys(kf, t, names) {
    if (!kf || !kf.length) return null;
    if (t <= kf[0].t) return pick(kf[0], names);
    for (let i = 1; i < kf.length; i++) {
      if (t <= kf[i].t) {
        const a = kf[i - 1], b = kf[i];
        const k = ease((t - a.t) / Math.max(1e-6, b.t - a.t));
        const o = {};
        for (const n of names) o[n] = lerp(a[n], b[n], k);
        return o;
      }
    }
    return pick(kf[kf.length - 1], names);
  }
  function pick(k, names) { const o = {}; for (const n of names) o[n] = k[n]; return o; }
  function window01(t, from, to, r = 0.35) {
    if (t < from || t > to) return 0;
    return Math.min(1, (t - from) / r, (to - t) / r);
  }

  const layers = [$('#layerA'), $('#layerB')];
  const srcOf = [null, null];
  async function setShot(li, shot, t, alpha) {
    const L = layers[li];
    const img = L.querySelector('img');
    L.style.display = shot ? 'block' : 'none';
    if (!shot) return;
    if (srcOf[li] !== shot.img) {
      img.src = shot.img;
      await img.decode();
      srcOf[li] = shot.img;
    }
    const IW = shot.iw, IH = shot.ih, BASE = VW / IW;
    img.style.width = IW + 'px';
    img.style.height = IH + 'px';
    L.style.width = IW + 'px';
    L.style.height = IH + 'px';
    L.style.opacity = alpha;
    const lt = t - shot.from;
    const cam = keys(shot.cam || [{ t: 0, z: 1, fx: IW / 2, fy: IH / 2 }], lt, ['z', 'fx', 'fy']);
    const S = BASE * cam.z;
    let tx = VW / 2 - cam.fx * S, ty = VH / 2 - cam.fy * S;
    tx = clamp(tx, VW - IW * S, 0);
    ty = clamp(ty, VH - IH * S, 0);
    L.style.transform = `translate(${tx}px, ${ty}px) scale(${S})`;
    const ov = L.querySelector('.ov');
    let html = '';
    for (const b of shot.boxes || []) {
      const a = window01(lt, b.from, b.to ?? 1e9, 0.3);
      if (a <= 0) continue;
      const p = b.pad ?? 10;
      const c = COLOURS[b.kind || 'look'] || COLOURS.look;
      const spot = (b.spot ?? 0) * a;
      html += `<div class="box" style="left:${b.x - p}px;top:${b.y - p}px;width:${b.w + 2 * p}px;height:${b.h + 2 * p}px;opacity:${a};border-color:${c};` +
        `box-shadow:0 0 0 3px #ffffff,0 0 0 9999px rgba(5,7,10,${spot.toFixed(3)}),0 0 26px ${c}99"></div>`;
    }
    for (const c of shot.clicks || []) {
      const dt = lt - c.t;
      if (dt < 0 || dt > 0.9) continue;
      const k = dt / 0.9;
      const r = 16 + 60 * ease(Math.min(1, k * 1.2));
      html += `<div class="ring" style="left:${c.x - r}px;top:${c.y - r}px;width:${2 * r}px;height:${2 * r}px;opacity:${(1 - k).toFixed(3)}"></div>`;
      if (dt < 0.45) html += `<div class="dot" style="left:${c.x}px;top:${c.y}px;opacity:${(1 - dt / 0.45).toFixed(3)}"></div>`;
    }
    const pk = keys(shot.pointer, lt, ['x', 'y']);
    if (pk && lt >= (shot.pointerFrom ?? 0)) {
      let press = 1;
      for (const c of shot.clicks || []) { const dt = lt - c.t; if (dt >= 0 && dt < 0.16) press = 0.86; }
      // the arrow keeps its size on the screen while the screenshot zooms
      const k = 1.5 / cam.z;
      html += `<svg class="ptr" style="left:${pk.x}px;top:${pk.y}px;transform:scale(${press * k})" viewBox="0 0 28 40"><use href="#arrow"/></svg>`;
    }
    ov.innerHTML = html;
  }

  window.render = async function (t) {
    const started = TL.shots.filter((s) => s.from <= t && t < s.to);
    started.sort((a, b) => a.from - b.from);
    const top = started[started.length - 1] || null;
    const under = started.length > 1 ? started[started.length - 2] : null;
    const fade = top ? clamp((t - top.from) / (top.fade ?? 0.45), 0, 1) : 0;
    await setShot(0, under, t, 1);
    await setShot(1, top, t, under ? ease(fade) : 1);
    const shown = top && (!under || fade > 0.5) ? top : under;
    $('#url').textContent = shown ? shown.url || '' : '';
    $('#win').style.opacity = window01(t, TL.window.from, TL.window.to, 0.5);
    // the fault cards: black over the window, the fault's colour and words
    const d = (TL.darks || []).find((x) => x.from <= t && t < x.to);
    const dark = $('#dark');
    if (d) {
      dark.style.opacity = window01(t, d.from, d.to, 0.35);
      $('#dark .big').innerHTML = d.big;
      $('#dark .big').style.color = CARD[d.colour] || CARD.look;
      $('#dark .small').innerHTML = d.small;
      const ta = window01(t, d.from + 0.3, d.to - 0.2, 0.4);
      $('#dark .big').style.opacity = ta;
      $('#dark .small').style.opacity = ta;
    } else dark.style.opacity = 0;
    // the clock before a fault: the guest's seconds since the last screen
    const c = (TL.clocks || []).find((x) => x.from <= t && t < x.to);
    const ck = $('#clock');
    if (c) {
      ck.style.opacity = window01(t, c.from, c.to, 0.3);
      const k = clamp((t - c.from - 0.3) / Math.max(0.1, c.to - c.from - 0.8), 0, 1);
      ck.innerHTML = `${c.label}<b>+${Math.round(lerp(c.v0, c.v1, k))} s</b>`;
    } else ck.style.opacity = 0;
    // a fault that acts while the screens run, named on the window
    const chip = (TL.chips || []).find((x) => x.from <= t && t < x.to);
    const ch = $('#chip');
    if (chip) {
      ch.style.opacity = window01(t, chip.from, chip.to, 0.35);
      ch.style.borderLeftColor = CARD[chip.colour] || CARD.look;
      ch.innerHTML = chip.html;
    } else ch.style.opacity = 0;
    const cap = TL.captions.find((x) => x.from <= t && t < x.to);
    const capEl = $('#cap .step'), subEl = $('#cap .sub');
    if (cap) {
      capEl.style.opacity = window01(t, cap.from, cap.to, 0.4);
      capEl.innerHTML = (cap.n ? `<span class="n">${cap.n}</span>` : '') + cap.step;
      const sub = (cap.subs || []).find((x) => x.from <= t && t < x.to);
      subEl.style.left = cap.n ? '76px' : '0px';
      subEl.style.opacity = sub ? window01(t, sub.from, sub.to, 0.35) : 0;
      subEl.innerHTML = sub ? sub.html : '';
      subEl.style.color = sub && sub.bad ? COLOURS.bad : '';
    } else { capEl.style.opacity = 0; subEl.style.opacity = 0; }
    for (const card of TL.cards) {
      const el = document.getElementById(card.id);
      if (el.dataset.done !== '1') { el.innerHTML = card.html; el.dataset.done = '1'; }
      el.style.opacity = window01(t, card.from, card.to, 0.6);
    }
  };
  window.__ready = false;
  (async () => {
    await document.fonts.ready;
    const urls = [...new Set(TL.shots.map((s) => s.img)), 'icon.svg'];
    await Promise.all(urls.map((u) => { const i = new Image(); i.src = u; return i.decode().catch(() => {}); }));
    window.__ready = true;
  })();
})();
