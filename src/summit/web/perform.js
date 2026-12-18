// Summit: Perform (perform.html). Two decks, a mixer, Summit's playlists and library, driving the audio engine through
// /api/perform (perform.py). The page polls the engine's state ~30×/s and draws positions between polls from the engine
// clock (state.time) and each deck's rate, so waveforms scroll smoothly at the display's frame rate.
//
// Made to be picked up without a manual: everything says what it does on hover (and which controller control does the
// same), empty places say what goes there, tracks drag anywhere they can go (decks, playlists, a new playlist, Liked),
// destructive things can be undone from the toast, and things that can't be done say why instead of doing nothing.
(function () {
  const H = S.H, esc = H.esc;
  const $ = (sel, root = document) => root.querySelector(sel);
  const NAMES = ['A', 'B'];
  const PADC = ['#2f7bff', '#6fffe0', '#7cc8ff', '#a48bff', '#d8f6ff', '#38b6ff', '#3dffc0', '#7a7dff'];
  const cap = (el, e) => { try { el.setPointerCapture(e.pointerId); } catch (err) {} };  // keeps the drag when the pointer leaves
  const phone = () => matchMedia('(max-width: 760px)').matches;

  // ---- server calls (errors carry the server's message) ----
  async function call(path, method = 'GET', body) {
    const r = await fetch(path, { method, headers: body ? { 'Content-Type': 'application/json' } : {}, body: body ? JSON.stringify(body) : undefined });
    if (!r.ok) {
      let msg = `${r.status}`;
      try { msg = (await r.json()).detail || msg; } catch (e) {}
      const err = new Error(msg); err.status = r.status; throw err;
    }
    return r.json();
  }
  const send = cmd => call('/api/perform/command', 'POST', cmd).catch(e => alertMsg(plain(e.message, cmd.type)));

  // Server and engine messages, in plain language with what to do next.
  function plain(msg, what) {
    msg = String(msg || '');
    if (/file not found/i.test(msg)) return `The music file isn't where Summit last saw it (moved, renamed or on a drive that isn't connected). Reconnect the drive, or rescan the library from Tools.`;
    if (/no track/i.test(msg)) return `That track isn't in Summit's library any more. Reload the page to refresh the list.`;
    if (/audio engine failed|output/i.test(msg)) return `No sound output: ${msg}. Check System Settings › Sound (is your headphone output there?), then press Start audio.`;
    if (/library not loaded/i.test(msg)) return `Summit is still loading the library. Try again in a moment.`;
    if (/^5\d\d$|^Failed to fetch/i.test(msg)) return `Summit's server didn't answer. It restarts by itself; if this stays, quit and reopen Summit.`;
    return what ? `${what}: ${msg}` : msg;
  }

  // ---- page state ----
  const st = {
    s: null, recv: 0, offs: [], off: null,
    disp: [null, null], lastFrame: 0,
    waves: [null, null], waveTry: [0, 0], zoom: [8, 8],
    hold: {}, wasPlaying: [false, false],
    alerts: { user: null, engine: null, server: null },
    audioOff: false, ctlOpen: true, sideOpen: true, more: [false, false],
  };
  try {
    st.audioOff = localStorage.getItem('summit.perform.audioOff') === '1';
    st.ctlOpen = localStorage.getItem('summit.perform.ctl') !== '0';
    st.sideOpen = localStorage.getItem('summit.perform.side') !== '0';
  } catch (e) {}
  const remember = (k, v) => { try { localStorage.setItem(k, v); } catch (e) {} };

  // ---- alerts (top bar): engine errors, server lost, failed loads ----
  function alertMsg(msg) { st.alerts.user = msg; renderAlert(); }
  function renderAlert() {
    const msg = st.alerts.server || st.alerts.engine || st.alerts.user;
    $('#alert').hidden = !msg;
    $('#alertTxt').textContent = msg || '';
  }
  $('#alertX').onclick = () => { st.alerts.user = null; st.alerts.dismissedEngine = st.alerts.engine; st.alerts.engine = null; renderAlert(); };

  // ---- toast with an optional action (Undo) ----
  let toastT = 0;
  function toast(msg, action, fn) {
    const el = $('#pfToast');
    el.innerHTML = `<span>${esc(msg)}</span>${action ? `<button class="small" id="pfToastAct">${esc(action)}</button>` : ''}<button class="bare" id="pfToastX" title="Close">×</button>`;
    el.hidden = false;
    clearTimeout(toastT); toastT = setTimeout(() => (el.hidden = true), action ? 7000 : 3200);
    if (action) $('#pfToastAct').onclick = () => { el.hidden = true; fn(); };
    $('#pfToastX').onclick = () => (el.hidden = true);
  }

  // ---- "not now, because…": refusals shake what was aimed at and say why ----
  function refuse(el, msg) {
    if (el) { el.classList.remove('shake'); void el.offsetWidth; el.classList.add('shake'); }
    toast(msg);
  }

  // ---- knobs and faders ----
  // kind: knob | v | h. get(state) -> value; set(v) sends the command; def: the double-click value; tip: what it does;
  // val(v): the value as text, shown in a bubble while it moves.
  const ctls = [];
  function knobPath(a0, a1, r = 14) {
    const p = a => [17 + r * Math.cos(a), 17 + r * Math.sin(a)];
    const [x0, y0] = p(a0), [x1, y1] = p(a1);
    return `M${x0.toFixed(2)} ${y0.toFixed(2)} A${r} ${r} 0 ${a1 - a0 > Math.PI ? 1 : 0} 1 ${x1.toFixed(2)} ${y1.toFixed(2)}`;
  }
  const bub = document.createElement('div'); bub.className = 'vbub'; bub.hidden = true; document.body.appendChild(bub);
  let bubT = 0;
  function showVal(c) {
    if (!c.val) return;
    bub.textContent = c.val(c.value); bub.hidden = false;
    const r = c.el.getBoundingClientRect();
    bub.style.left = `${Math.max(4, Math.min(innerWidth - bub.offsetWidth - 4, r.left + r.width / 2 - bub.offsetWidth / 2))}px`;
    bub.style.top = `${Math.max(4, r.top - bub.offsetHeight - 6)}px`;
    clearTimeout(bubT); bubT = setTimeout(() => (bub.hidden = true), 900);
  }
  function makeCtl(el, o) {
    const c = Object.assign({ el, value: o.def ?? 0.5, min: 0, max: 1, def: 0.5, sens: 1 }, o);
    if (c.kind === 'knob') {
      el.innerHTML = `<svg viewBox="0 0 34 34"><path class="trk" d="${knobPath(Math.PI * 0.75, Math.PI * 2.25)}"/><path class="val"/><circle class="cap" cx="17" cy="17" r="10"/><line class="ptr" x1="17" y1="17" x2="17" y2="9"/></svg>`;
    } else {
      el.innerHTML = '<div class="fill"></div><div class="th"></div>';
    }
    el.tabIndex = 0;
    const how = c.kind === 'h' ? 'Drag sideways or scroll' : 'Drag up/down or scroll';
    el.title = `${c.tip}\n${how} to change (hold Shift for fine), double-click to reset${c.ctl ? `.\nController: ${c.ctl}` : '.'}`;
    const span = () => (c.kind === 'h' ? el.clientWidth : c.kind === 'v' ? el.clientHeight : 160);
    el.addEventListener('pointerdown', e => {
      if (e.button !== 0) return;
      e.preventDefault(); cap(el, e); el.focus();
      const x0 = e.clientX, y0 = e.clientY, v0 = c.value;
      showVal(c);
      const move = ev => {
        const d = c.kind === 'h' ? (ev.clientX - x0) : c.kind === 'v' && c.invert ? (ev.clientY - y0) : -(ev.clientY - y0);
        setCtl(c, v0 + d / span() * (c.max - c.min) * (ev.shiftKey ? 0.2 : 1) * c.sens, true);
      };
      const up = () => { el.removeEventListener('pointermove', move); el.removeEventListener('pointerup', up); el.removeEventListener('pointercancel', up); };
      el.addEventListener('pointermove', move); el.addEventListener('pointerup', up); el.addEventListener('pointercancel', up);
    });
    el.addEventListener('dblclick', () => setCtl(c, c.def, true));
    el.addEventListener('wheel', e => {
      e.preventDefault();
      const dir = c.kind === 'h' ? Math.sign(e.deltaX || -e.deltaY) : -Math.sign(e.deltaY);
      setCtl(c, c.value + dir * (c.max - c.min) / 50 * (c.invert ? -1 : 1), true);
    }, { passive: false });
    el.addEventListener('keydown', e => {
      const k = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 }[e.key];
      if (k) { e.preventDefault(); e.stopPropagation(); setCtl(c, c.value + k * (c.max - c.min) / 50 * (c.invert && c.kind === 'v' ? -1 : 1), true); }
    });
    ctls.push(c); drawCtl(c);
    return c;
  }
  function setCtl(c, v, user) {
    v = Math.max(c.min, Math.min(c.max, v));
    if (c.snap && Math.abs(v - c.def) < (c.max - c.min) * 0.015) v = c.def;  // a detent at the centre
    c.value = v; drawCtl(c);
    if (user) { st.hold[c.key] = performance.now() + 400; queueSend(c); showVal(c); }
  }
  function queueSend(c) {  // one request in flight per control; the newest value wins
    c.pending = true;
    if (c.busy) return;
    c.busy = true; c.pending = false;
    Promise.resolve(c.set(c.value)).finally(() => { c.busy = false; if (c.pending) queueSend(c); });
  }
  function drawCtl(c) {
    const f = (c.value - c.min) / (c.max - c.min);
    if (c.kind === 'knob') {
      const a0 = Math.PI * 0.75, a = a0 + f * Math.PI * 1.5, ac = a0 + ((c.def - c.min) / (c.max - c.min)) * Math.PI * 1.5;
      const from = c.bipolar ? Math.min(a, ac) : a0, to = c.bipolar ? Math.max(a, ac) : a;
      c.el.querySelector('.val').setAttribute('d', to - from > 0.01 ? knobPath(from, to) : '');
      c.el.querySelector('.ptr').setAttribute('transform', `rotate(${(a - Math.PI * 1.5) * 180 / Math.PI} 17 17)`);
      if (c.kill) c.el.parentElement.classList.toggle('kill', c.value < 0.02);
    } else {
      const th = c.el.querySelector('.th'), fill = c.el.querySelector('.fill');
      const pos = c.kind === 'v' && !c.invert ? 1 - f : f;  // v: max at the top unless inverted (pitch: + at the bottom)
      const cf = c.bipolar ? (c.kind === 'v' && !c.invert ? 1 - (c.def - c.min) / (c.max - c.min) : (c.def - c.min) / (c.max - c.min)) : (c.kind === 'v' && !c.invert ? 1 : 0);
      const lo = Math.min(pos, cf), hi = Math.max(pos, cf);
      if (c.kind === 'v') { th.style.top = `${pos * 100}%`; fill.style.top = `${lo * 100}%`; fill.style.height = `${(hi - lo) * 100}%`; }
      else { th.style.left = `${pos * 100}%`; fill.style.left = `${lo * 100}%`; fill.style.width = `${(hi - lo) * 100}%`; }
    }
  }
  function syncCtls(s) {
    const now = performance.now();
    for (const c of ctls) {
      if ((st.hold[c.key] || 0) > now || c.busy) continue;
      const v = c.get(s);
      if (v != null && Math.abs(v - c.value) > 1e-4) setCtl(c, v, false);
    }
  }

  // ---- decks ----
  const T = {
    cue: 'Cue. Stopped: sets the cue point here, or hold it on the cue point to preview. Playing: back to the cue point and stop.\nController: CUE',
    play: 'Play / pause.\nController: ▶‖',
    sync: 'Sync: match this deck\'s tempo (and beat, when both play) to the other deck. Moving the tempo fader leaves sync.\nController: SYNC',
    pfl: 'Headphones: hear this deck in your headphones before it\'s in the mix (cue / PFL). Turn Cue mix left to hear only this.\nController: the headphone button',
    keylock: 'Key lock: change the tempo without changing the key.\nController: SHIFT + SYNC',
    eject: 'Eject this track (Undo brings it back)',
    zin: 'Zoom in (or scroll on the waveform)', zout: 'Zoom out (or scroll on the waveform)',
    wz: 'Click to jump there (on a playing deck it lands on the beat). Drag to scrub, scroll to zoom.\nController: jog wheel',
    wo: 'The whole track. Click to jump there, drag to scrub.',
    head: 'Drag this track to a playlist, or to the other deck',
  };
  const deckHTML = d => `
    <section class="deck" data-d="${d}" id="deck${d}">
      <div class="dhead" data-f="head" title="${T.head}">
        <span class="dletter">${NAMES[d]}</span>
        <span class="dart" data-f="art"></span>
        <div class="dmeta"><b data-f="title">Empty deck</b><span data-f="artist"></span></div>
        <div class="dnums"><span class="bpm" data-f="bpm" title="Tempo now (with the tempo fader)">—</span><span class="sub" data-f="bpm0" title="The track's own tempo"></span><span class="sub"><span class="key" data-f="key" title="Key (Camelot)">—</span> <span data-f="key2"></span></span></div>
        <button class="small ghost" data-act="eject" title="${T.eject}">⏏</button>
      </div>
      <div class="dtimes"><span title="Elapsed"><b data-f="el">0:00.0</b></span><span class="st" data-f="status"></span><span class="rem" data-f="remw" title="Remaining at this tempo"><b data-f="rem">-0:00.0</b></span></div>
      <div class="wz" data-f="wz" title="${T.wz}"><canvas></canvas><div class="zoom"><button class="small" data-act="zout" title="${T.zout}">−</button><button class="small" data-act="zin" title="${T.zin}">+</button></div><div class="msg" data-f="msg" hidden></div></div>
      <div class="wo" data-f="wo" title="${T.wo}"><canvas></canvas></div>
      <div class="dbody">
        <div class="dctl">
          <div class="trow">
            <button class="tp cue" data-act="cue" title="${T.cue}">Cue</button>
            <button class="tp play" data-act="play" title="${T.play}">▶︎ ❙❙</button>
            <span class="grow"></span>
            <button class="small tog" data-act="sync" title="${T.sync}">Sync</button>
            <button class="small tog" data-act="pfl" title="${T.pfl}">🎧</button>
            <button class="small ghost more" data-act="more" title="Hot cues, loops and tempo">More ▾</button>
          </div>
          <div class="xtra">
            <div class="pads" data-f="pads">${Array.from({ length: 8 }, (_, i) => `<button class="pad" data-pad="${i}" style="--pc:${PADC[i]}">${i + 1}<small>—</small><span class="x" data-clear="${i}" title="Clear hot cue ${i + 1}">×</span></button>`).join('')}</div>
            <div class="loops"><span class="lbl">Loop</span>${[1, 2, 4, 8].map(b => `<button class="small tog" data-loop="${b}" title="Loop ${b} beat${b > 1 ? 's' : ''} from here; click again to leave the loop.\nController: pads in Loop mode">${b}</button>`).join('')}<button class="small" data-loop="0" title="Leave the loop and play on">Exit</button></div>
            <div class="pitchrow"><span class="lbl">Tempo</span><span class="pv" data-f="pv" title="Tempo change">0.00%</span>
              <span class="seg" data-f="range">${[8, 16, 50].map(r => `<button data-range="${r}" title="Tempo fader range ±${r}%">±${r}</button>`).join('')}</span>
              <button class="small tog" data-act="keylock" title="${T.keylock}">Key lock</button></div>
          </div>
        </div>
        <div class="pitchcol"><span class="lbl">−</span><div class="fader v center" data-f="pitch" style="--kc:var(--dc)"></div><span class="lbl">+</span></div>
      </div>
    </section>`;
  const EQTIP = { high: 'High: cymbals, hats and air', mid: 'Mid: vocals and leads', low: 'Low: kick and bass' };
  const stripHTML = d => `
    <div class="strip" data-d="${d}">
      <div class="knobs">${['high', 'mid', 'low'].map(b => `<div class="kw"><div class="knob" data-k="eq.${b}.${d}"></div><label>${b === 'high' ? 'Hi' : b === 'mid' ? 'Mid' : 'Low'}</label></div>`).join('')}
        <div class="kw"><div class="knob" data-k="filter.${d}"></div><label>Filter</label></div></div>
      <div class="vol"><div class="fader v" data-k="volume.${d}"></div><label>${NAMES[d]}</label></div>
    </div>`;
  const mixerHTML = `
    <section class="mixer" id="mixer">
      <div class="panel-head"><h2>Mixer</h2><span class="grow"></span><button class="small ghost mxtog" id="mxTog" title="EQ, filters, volumes and headphone settings">Show all ▾</button></div>
      <div class="mx">${stripHTML(0)}
        <div class="meters" title="Levels: Mst = the mix, Cue = decks with 🎧 on"><div class="mpair"><div class="bars"><div class="bar"><i data-m="master0"></i></div><div class="bar"><i data-m="master1"></i></div></div><label>Mst</label></div>
          <div class="mpair"><div class="bars"><div class="bar"><i data-m="cue0"></i></div><div class="bar"><i data-m="cue1"></i></div></div><label>Cue</label></div></div>
        ${stripHTML(1)}</div>
      <div class="mxb">
        <div class="mx2">
          <div class="kw"><div class="knob" data-k="master"></div><label>Master</label></div>
          <div class="kw"><div class="knob" data-k="cuemix"></div><label>Cue mix</label></div>
          <div class="kw"><div class="knob" data-k="phones"></div><label>Phones</label></div>
        </div>
        <div class="hpmode"><span>Headphones</span><span class="seg" id="hpmode"><button data-v="blend" title="Blend: cue and mix together, balanced by Cue mix.\nController: SHIFT + headphone button">Blend</button><button data-v="split" title="Split: cue in your left ear, the mix in your right.\nController: SHIFT + headphone button">Split</button></span></div>
        <div class="xf"><span>A</span><div class="fader h center" data-k="xfader"></div><span>B</span></div>
      </div>
    </section>`;
  $('#decks').innerHTML = deckHTML(0) + mixerHTML + deckHTML(1);
  const deckEl = [$('#deck0'), $('#deck1')];
  const F = (d, f) => deckEl[d].querySelector(`[data-f="${f}"]`);
  const D = (s, d) => s && s.decks && s.decks[d];
  const dB = v => (v < 0.02 ? 'kill' : v <= 0.5 ? `${Math.round(20 * Math.log10(v / 0.5))} dB` : `+${(12 * (v - 0.5)).toFixed(1)} dB`);
  const pctv = v => `${Math.round(v * 100)}%`;

  for (const d of [0, 1]) {
    for (const band of ['high', 'mid', 'low']) {
      makeCtl($(`[data-k="eq.${band}.${d}"]`), { key: `eq.${band}.${d}`, kind: 'knob', bipolar: true, snap: true, kill: true,
        tip: `${EQTIP[band]}, deck ${NAMES[d]}: left cuts (all the way: gone), right boosts.`, ctl: band === 'low' ? `LOW knob, deck ${NAMES[d]}` : null,
        get: s => D(s, d) && D(s, d).eq[band], set: v => send({ type: 'eq', deck: d, band, value: v }), val: v => `${band === 'high' ? 'Hi' : band === 'mid' ? 'Mid' : 'Low'} ${dB(v)}` });
    }
    makeCtl($(`[data-k="filter.${d}"]`), { key: `filter.${d}`, kind: 'knob', bipolar: true, snap: true,
      tip: `Filter, deck ${NAMES[d]}: left muffles (low-pass), right thins out (high-pass), centre is off.`, ctl: `FILTER knob, deck ${NAMES[d]}`,
      get: s => D(s, d) && D(s, d).filter, set: v => send({ type: 'filter', deck: d, value: v }),
      val: v => (Math.abs(v - 0.5) < 0.01 ? 'Filter off' : v < 0.5 ? `Low-pass ${Math.round((0.5 - v) * 200)}%` : `High-pass ${Math.round((v - 0.5) * 200)}%`) });
    makeCtl($(`[data-k="volume.${d}"]`), { key: `volume.${d}`, kind: 'v', def: 0.8,
      tip: `Deck ${NAMES[d]} volume.`, ctl: `volume fader ${NAMES[d]}`,
      get: s => D(s, d) && D(s, d).volume, set: v => send({ type: 'volume', deck: d, value: v }), val: v => `Deck ${NAMES[d]} ${pctv(v)}` });
    makeCtl(F(d, 'pitch'), { key: `pitch.${d}`, kind: 'v', invert: true, min: -1, max: 1, def: 0, bipolar: true, snap: true, sens: 0.6,
      tip: `Tempo, deck ${NAMES[d]}: down is faster, up is slower (like a CDJ).`, ctl: `pitch fader ${NAMES[d]}`,
      get: s => { const x = D(s, d); return !x ? null : x.pitch != null ? x.pitch : ((x.rate || 1) - 1) * 100 / (x.pitch_range || 8); },
      set: v => send({ type: 'pitch', deck: d, value: v }),
      val: v => { const x = D(st.s, d) || {}, p = v * (x.pitch_range || 8), b = x.bpm ? ` · ${(x.bpm * (1 + p / 100)).toFixed(1)} BPM` : ''; return `${p >= 0 ? '+' : ''}${p.toFixed(2)}%${b}`; } });
  }
  makeCtl($('[data-k="master"]'), { key: 'master', kind: 'knob', def: 0.8, tip: 'Master: how loud the mix is in your headphones.', ctl: 'MASTER knob',
    get: s => s.master_volume, set: v => send({ type: 'master_volume', value: v }), val: v => `Master ${pctv(v)}` });
  makeCtl($('[data-k="phones"]'), { key: 'phones', kind: 'knob', def: 0.8, tip: 'Phones: overall headphone volume.', ctl: 'headphone volume knob',
    get: s => s.headphone_volume, set: v => send({ type: 'headphone_volume', value: v }), val: v => `Phones ${pctv(v)}` });
  makeCtl($('[data-k="cuemix"]'), { key: 'cuemix', kind: 'knob', bipolar: true, snap: true,
    tip: 'Cue mix (Blend): left = only the decks with 🎧 on, right = only the mix, middle = both.',
    get: s => s.cue_mix, set: v => send({ type: 'cue_mix', value: v }), val: v => `${Math.round((1 - v) * 100)}% cue · ${Math.round(v * 100)}% mix` });
  makeCtl($('[data-k="xfader"]'), { key: 'xfader', kind: 'h', bipolar: true, snap: true, tip: 'Crossfader: left plays A, right plays B, middle plays both.', ctl: 'crossfader',
    get: s => s.crossfader, set: v => send({ type: 'crossfader', value: v }), val: v => (Math.abs(v - 0.5) < 0.01 ? 'A + B' : v < 0.5 ? `A ${Math.round((0.5 - v) * 200)}%` : `B ${Math.round((v - 0.5) * 200)}%`) });
  $('#mxTog').onclick = () => { const on = $('#mixer').classList.toggle('open'); $('#mxTog').textContent = on ? 'Less ▴' : 'Show all ▾'; };
  $('#hpmode').onclick = e => { const b = e.target.closest('button'); if (b) { send({ type: 'headphone_mode', mode: b.dataset.v }); hold('hpmode'); markSeg($('#hpmode'), 'v', b.dataset.v); } };
  const hold = k => (st.hold[k] = performance.now() + 500);
  const held = k => (st.hold[k] || 0) > performance.now();
  const markSeg = (root, attr, v) => root.querySelectorAll('button').forEach(b => b.classList.toggle('on', String(b.dataset[attr]) === String(v) || (v != null && v !== '' && +b.dataset[attr] === +v)));

  // A button that can't do anything right now looks off and says why (a disabled button gives no tooltip in WebKit).
  function dis(b, why) {
    b.classList.toggle('dis', !!why);
    if (why) { b.dataset.why = why; if (!b.dataset.tip) b.dataset.tip = b.title; b.title = why; }
    else if (b.dataset.tip != null) { b.title = b.dataset.tip; delete b.dataset.tip; delete b.dataset.why; }
  }

  // ---- deck controls ----
  for (const d of [0, 1]) {
    const el = deckEl[d];
    const cue = el.querySelector('[data-act="cue"]');
    cue.addEventListener('pointerdown', e => { if (e.button === 0 && !cue.classList.contains('dis')) { cap(cue, e); send({ type: 'cue', deck: d, down: true }); } });
    const cueUp = () => { if (!cue.classList.contains('dis')) send({ type: 'cue', deck: d, down: false }); };
    cue.addEventListener('pointerup', cueUp); cue.addEventListener('pointercancel', cueUp);
    el.addEventListener('click', e => {
      const b = e.target.closest('button'); if (!b) return;
      if (b.classList.contains('dis')) { refuse(b, b.dataset.why); return; }
      const x = D(st.s, d) || {};
      const clr = e.target.closest('[data-clear]');
      if (clr) { e.stopPropagation(); clearCue(d, +clr.dataset.clear); return; }
      if (b.dataset.pad != null) {
        if ((e.shiftKey || e.altKey) && x.hotcues && x.hotcues[+b.dataset.pad] != null) { clearCue(d, +b.dataset.pad); return; }
        send({ type: 'hotcue', deck: d, index: +b.dataset.pad, action: 'trigger' }); if (x.hotcues && x.hotcues[+b.dataset.pad] != null) pauseAppPlayer(); return;
      }
      if (b.dataset.loop != null) { const n = +b.dataset.loop; send({ type: 'loop', deck: d, beats: n && loopBeats(x) === n ? 0 : n }); return; }
      if (b.dataset.range) { send({ type: 'pitch_range', deck: d, percent: +b.dataset.range }); return; }
      switch (b.dataset.act) {
        case 'play': if (!x.playing) pauseAppPlayer(); send({ type: 'toggle_play', deck: d }); break;
        case 'sync': send({ type: 'sync', deck: d }); break;
        case 'pfl': send({ type: 'pfl', deck: d, on: !x.pfl }); break;
        case 'keylock': send({ type: 'keylock', deck: d, on: !x.keylock }); break;
        case 'eject': eject(d); break;
        case 'more': st.more[d] = !st.more[d]; el.classList.toggle('more', st.more[d]); b.textContent = st.more[d] ? 'Less ▴' : 'More ▾'; break;
        case 'zin': st.zoom[d] = Math.max(2, st.zoom[d] / 1.5); break;
        case 'zout': st.zoom[d] = Math.min(64, st.zoom[d] * 1.5); break;
      }
    });
    // Waveforms: a click jumps there (on the beat, keeping the phase, when the deck plays and has a grid); a drag scrubs.
    const scrubber = (box, toTime) => box.addEventListener('pointerdown', e => {
      if (e.target.closest('button') || e.button !== 0) return;
      const x = D(st.s, d); if (!x || x.status !== 'ready' || !x.duration) return;
      e.preventDefault(); cap(box, e);
      const x0 = e.clientX, p0 = st.disp[d] ?? x.position;
      let moved = false, busy = false, want = null;
      const go = () => { if (busy || want == null) return; busy = true; const t = want; want = null; call('/api/perform/command', 'POST', { type: 'seek', deck: d, seconds: t }).catch(() => {}).finally(() => { busy = false; go(); }); };
      const move = ev => {
        if (!moved && Math.abs(ev.clientX - x0) < 4) return;
        moved = true; box.classList.add('drag'); st.scrub = d;
        want = Math.max(0, Math.min(x.duration, toTime(ev, x, p0, x0))); st.disp[d] = want; go();
      };
      const up = ev => {
        box.classList.remove('drag'); st.scrub = null;
        box.removeEventListener('pointermove', move); box.removeEventListener('pointerup', up); box.removeEventListener('pointercancel', up);
        if (!moved && ev.type === 'pointerup') jumpTo(d, toTime(ev, x, p0, x0, true));
      };
      box.addEventListener('pointermove', move); box.addEventListener('pointerup', up); box.addEventListener('pointercancel', up);
    });
    const wz = F(d, 'wz'), wo = F(d, 'wo');
    scrubber(wz, (ev, x, p0, x0, click) => {
      const r = wz.getBoundingClientRect(), pps = r.width / st.zoom[d];
      return click ? p0 + (ev.clientX - r.left - r.width / 2) / pps : p0 - (ev.clientX - x0) / pps;
    });
    scrubber(wo, (ev, x) => { const r = wo.getBoundingClientRect(); return (ev.clientX - r.left) / r.width * x.duration; });
    wz.addEventListener('wheel', e => { e.preventDefault(); st.zoom[d] = Math.max(2, Math.min(64, st.zoom[d] * (e.deltaY > 0 ? 1.15 : 1 / 1.15))); }, { passive: false });
    // The deck is a drop target (load) and its header a drag source (to a playlist or the other deck)
    dropTarget(el, { accepts: () => true, drop: ids => loadTo(d, ids[0], el) });
    F(d, 'head').addEventListener('dragstart', e => {
      const id = st.s && st.s.tracks && st.s.tracks[d];
      if (!id) { e.preventDefault(); return; }
      startDrag(e, [id], `deck${d}`);
    });
  }
  function jumpTo(d, t) {
    const x = D(st.s, d); if (!x) return;
    if (x.playing && x.bpm && x.beat_offset != null) {  // land on the beat, keeping where in the beat it was
      const beat = 60 / x.bpm, pos = st.disp[d] ?? x.position, ph = ((pos - x.beat_offset) % beat + beat) % beat;
      t = x.beat_offset + Math.round((t - x.beat_offset - ph) / beat) * beat + ph;
    }
    t = Math.max(0, Math.min(x.duration, t));
    st.disp[d] = t; send({ type: 'seek', deck: d, seconds: t });
  }
  const loopBeats = x => (x && x.loop && x.loop.beats ? x.loop.beats : x && x.loop && x.bpm ? Math.round((x.loop.end - x.loop.start) * x.bpm / 60 * 4) / 4 : 0);
  function pauseAppPlayer() { try { if (H.player.playing) H.player.toggle(); } catch (e) {} }
  function clearCue(d, i) {
    const x = D(st.s, d), at = x && x.hotcues && x.hotcues[i];
    send({ type: 'hotcue', deck: d, index: i, action: 'clear' });
    if (at != null) toast(`Hot cue ${i + 1} cleared`, 'Undo', () => send({ type: 'hotcue', deck: d, index: i, action: 'set', seconds: at }));
  }

  const trackOfId = id => { const i = id != null ? H.data.byId[id] : null; return i != null ? H.data.tracks[i] : null; };
  async function loadTo(d, id, aim) {
    const x = D(st.s, d), t = trackOfId(id);
    if (x && x.playing) {  // never replace a playing track
      const other = D(st.s, 1 - d);
      refuse(aim || deckEl[d], `Deck ${NAMES[d]} is playing. Pause it first${other && !other.playing ? `, or load onto deck ${NAMES[1 - d]}` : ''}.`);
      return false;
    }
    try {
      await call('/api/perform/load', 'POST', { deck: d, id });
      st.alerts.user = null; renderAlert();
      if (st.audioOff) setAudioOff(false);
      return true;
    } catch (e) { alertMsg(`Couldn't load ${t ? `“${t.title}”` : 'that track'} onto deck ${NAMES[d]}. ${plain(e.message)}`); return false; }
  }
  function eject(d) {
    const x = D(st.s, d), id = st.s && st.s.tracks && st.s.tracks[d];
    if (!x || x.status === 'empty') return;
    const back = { id, pos: st.disp[d] ?? x.position, playing: x.playing, t: trackOfId(id) };
    send({ type: 'eject', deck: d });
    if (id) toast(`Ejected “${back.t ? back.t.title : 'track'}” from deck ${NAMES[d]}`, 'Undo', async () => {
      if (!(await call('/api/perform/load', 'POST', { deck: d, id }).catch(e => { alertMsg(plain(e.message)); }))) return;
      for (let k = 0; k < 100; k++) {  // wait for it to decode, then put it back where it was
        await new Promise(r => setTimeout(r, 100));
        const y = D(st.s, d); if (y && y.status === 'ready' && st.s.tracks[d] === id) break;
      }
      await send({ type: 'seek', deck: d, seconds: back.pos });
      if (back.playing) send({ type: 'play', deck: d });
    });
  }

  // ---- engine on / off ----
  function setAudioOff(off) { st.audioOff = off; remember('summit.perform.audioOff', off ? '1' : '0'); }
  $('#audioBtn').onclick = async () => {
    const running = st.s && st.s.engine && st.s.engine.running;
    if (running && st.s.decks && st.s.decks.some(x => x.playing) && !confirm('A deck is playing. Stop audio? (Both decks are emptied.)')) return;
    try { onState(await call('/api/perform/engine', running ? 'DELETE' : 'POST')); setAudioOff(running); }
    catch (e) { alertMsg(plain(e.message)); }
  };

  // ---- poll ----
  async function poll() {
    const visible = H.mode === 'perform' && !document.hidden;
    try {
      onState(await call('/api/perform/state'));
      if (st.alerts.server) { st.alerts.server = null; renderAlert(); }
    } catch (e) {
      st.alerts.server = 'Summit\'s server isn\'t answering; retrying… If this stays, quit and reopen Summit.'; renderAlert();
    }
    setTimeout(poll, visible ? 33 : 1000);
  }
  let started = false;
  function onState(s) {
    const now = performance.now();
    st.s = s; st.recv = now;
    const eng = s.engine || {};
    if (!eng.running && !started && !st.audioOff) { started = true; call('/api/perform/engine', 'POST').then(onState).catch(e => alertMsg(plain(e.message))); }
    started = started || eng.running;
    if (s.time != null) {
      const o = s.time - now / 1000;
      if (st.off != null && Math.abs(o - st.off) > 1) st.offs = [];  // engine restarted
      st.offs.push(o); if (st.offs.length > 30) st.offs.shift();
      st.off = Math.max(...st.offs);  // the poll that came back fastest
    }
    const outErr = s.output && s.output.error ? `No sound card: ${s.output.error}. Decks play silently. Check System Settings › Sound, then Stop audio and Start audio.` : null;
    const anyErr = eng.error ? plain(eng.error) : outErr;
    const errMsg = anyErr && anyErr !== st.alerts.dismissedEngine ? anyErr : null;
    if (errMsg !== st.alerts.engine) { st.alerts.engine = errMsg; renderAlert(); }
    renderHead(s);
    for (const d of [0, 1]) renderDeck(s, d);
    if (s.decks) { syncCtls(s); if (!held('hpmode')) markSeg($('#hpmode'), 'v', s.headphone_mode); renderMeters(s); }
    renderCtlPanel(s);
    browserRef(s);
  }

  const pct = v => (v == null ? '—' : `${(v * 100).toFixed(v < 0.1 ? 1 : 0)}%`);
  function outText(s) {
    const o = s.output || {};
    const dev = o.device === 'null' ? 'No sound card (silent)' : o.device || 'Output';
    return `${esc(dev)}${s.sample_rate ? ` · ${(s.sample_rate / 1000).toFixed(1)} kHz` : ''}${o.buffer_frames ? ` · ${o.buffer_frames} fr` : ''} · load ${pct(o.load)}`;
  }
  function renderHead(s) {
    const e = s.engine || {}, el = $('#eng');
    el.className = 'eng' + (e.kind === 'fake' ? ' fake' : '');
    el.innerHTML = !e.running ? '<span class="led"></span>Audio off: press Start audio'
      : e.kind === 'fake' ? '<span class="led busy"></span>Stand-in engine: no sound'
      : `<span class="led${s.output && s.output.error ? ' busy' : ' on'}"></span>${outText(s)}`;
    el.title = !e.running ? 'The audio engine is off, so the sound card is free for other apps.'
      : s.output ? `Sound goes to: ${s.output.device || '—'} · buffer ${s.output.buffer_frames || '—'} frames · audio thread busy ${pct(s.output.load)} of the time (worst lately ${pct(s.output.load_max)})` : '';
    $('#audioBtn').textContent = e.running ? 'Stop audio' : 'Start audio';
    $('#audioBtn').title = e.running ? 'Stop the audio engine and let go of the sound card (empties both decks)' : 'Start the audio engine';
    $('#audioBtn').classList.toggle('primary', !e.running);
    const m = s.midi || {};
    $('#ctlLed').className = 'led' + (m.connected ? ' on' : '');
    $('#ctlTxt').textContent = m.connected ? (m.port || 'Controller') : 'No controller';
  }

  // ---- deck rendering (state rate) ----
  const fmt = (t, tenths = true) => {
    t = Math.max(0, t || 0); const m = Math.floor(t / 60), sec = t - m * 60;
    return `${m}:${(tenths ? sec.toFixed(1) : Math.floor(sec).toString()).padStart(tenths ? 4 : 2, '0')}`;
  };
  const setText = (el, v) => { if (el.textContent !== v) el.textContent = v; };
  const camelot = k => { const m = /^(\d{1,2})([AB])$/i.exec(k || ''); return m ? { n: +m[1], l: m[2].toUpperCase() } : null; };
  const shiftKey = (k, semis) => { const c = camelot(k); if (!c) return null; const n = ((c.n - 1 + 7 * semis) % 12 + 12) % 12 + 1; return `${n}${c.l}`; };
  const trackOf = (s, d) => trackOfId(s.tracks && s.tracks[d]);

  function renderDeck(s, d) {
    const x = D(s, d), el = deckEl[d], t = trackOf(s, d), running = s.engine && s.engine.running;
    const status = x ? x.status : 'empty';
    const base = x && x.path ? x.path.split('/').pop() : '';
    setText(F(d, 'title'), t ? t.title : base || 'Empty deck');
    setText(F(d, 'artist'), t ? t.artist || '' : '');
    F(d, 'head').draggable = !!t;
    el.classList.toggle('empty', status === 'empty');
    const art = t ? `url("/art/${t.id}?s=96")` : '';
    if (F(d, 'art').dataset.u !== art) { F(d, 'art').dataset.u = art; F(d, 'art').style.backgroundImage = art; }
    const bpm = x && x.bpm, eff = x && x.effective_bpm;
    F(d, 'bpm').innerHTML = eff ? `${eff.toFixed(1)}<small>BPM</small>` : bpm ? `${bpm.toFixed(1)}<small>BPM</small>` : '—';
    setText(F(d, 'bpm0'), bpm ? `orig ${bpm.toFixed(1)}` : '');
    const key = t && t.key, rate = x ? x.rate || 1 : 1, semis = 12 * Math.log2(rate);
    setText(F(d, 'key'), key || '—');
    const shifted = key && x && !x.keylock && Math.abs(semis) >= 0.5 ? shiftKey(key, Math.round(semis)) : null;
    setText(F(d, 'key2'), shifted ? `→ ${shifted}` : '');
    F(d, 'key2').title = shifted ? `Key lock is off: the tempo change moves the key ${semis >= 0 ? '+' : ''}${semis.toFixed(1)} semitones` : '';
    setText(F(d, 'status'), status === 'loading' ? 'Loading…' : x && x.loop ? `Looping ${loopBeats(x)} beat${loopBeats(x) === 1 ? '' : 's'}` : x && x.synced ? 'Synced' : '');
    const msg = F(d, 'msg');
    const m = !running ? 'Audio is off. Press Start audio (top right).'
      : status === 'error' ? `This file wouldn't play: ${x.error || 'unknown error'}. Try another copy of the track.`
      : status === 'loading' ? 'Loading…' : status === 'empty' || !x ? 'Drag a track here, or double-click one in the browser' : '';
    msg.hidden = !m; setText(msg, m); msg.classList.toggle('err', status === 'error');
    el.querySelector('[data-act="play"]').classList.toggle('on', !!(x && x.playing));
    el.querySelector('[data-act="cue"]').classList.toggle('on', !!(x && x.status === 'ready' && !x.playing && Math.abs((x.position || 0) - (x.cue_point || 0)) < 0.02));
    el.querySelector('[data-act="pfl"]').classList.toggle('on', !!(x && x.pfl));
    el.querySelector('[data-act="sync"]').classList.toggle('on', !!(x && x.synced));
    el.querySelector('[data-act="keylock"]').classList.toggle('on', !!(x && x.keylock));
    markSeg(F(d, 'range'), 'range', x ? x.pitch_range : 8);
    const lb = loopBeats(x);
    el.querySelectorAll('[data-loop]').forEach(b => b.classList.toggle('on', +b.dataset.loop > 0 && +b.dataset.loop === lb));
    setText(F(d, 'pv'), `${(rate - 1) * 100 >= 0 ? '+' : ''}${((rate - 1) * 100).toFixed(2)}%`);
    const hc = (x && x.hotcues) || [];
    F(d, 'pads').querySelectorAll('.pad').forEach((p, i) => {
      const v = hc[i];
      p.classList.toggle('set', v != null);
      setText(p.querySelector('small'), v != null ? fmt(v, false) : '—');
      if (!p.classList.contains('dis')) p.title = v != null ? `Hot cue ${i + 1} at ${fmt(v)}: jump there and play. Shift-click or × to clear.\nController: pad ${i % 4 + 1} in Hot Cue mode`
        : `Hot cue ${i + 1}: click to save this spot.\nController: pad ${i % 4 + 1} in Hot Cue mode`;
    });
    // what can't be pressed now, and why
    const noTrack = !running ? 'Audio is off: press Start audio first' : !x || status === 'empty' ? 'Load a track onto this deck first' : status === 'loading' ? 'Still loading…' : status === 'error' ? 'This track didn\'t load' : null;
    el.querySelectorAll('.tp, .pad, [data-loop], [data-range], [data-act="keylock"], [data-act="pfl"]').forEach(b => dis(b, noTrack));
    const other = D(s, 1 - d);
    dis(el.querySelector('[data-act="sync"]'), noTrack || (!x.bpm ? 'This track has no BPM, so it can\'t sync'
      : !other || other.status !== 'ready' ? `Load a track onto deck ${NAMES[1 - d]} first: sync matches that deck` : !other.bpm ? `Deck ${NAMES[1 - d]}'s track has no BPM` : null));
    el.querySelectorAll('[data-loop]').forEach(b => { if (!noTrack && +b.dataset.loop && !x.bpm) dis(b, 'Loops are counted in beats: this track has no BPM'); });
    el.querySelector('[data-act="eject"]').hidden = !x || status === 'empty';
    if (x && x.status === 'ready' && x.path && (!st.waves[d] || st.waves[d].path !== x.path) && performance.now() > st.waveTry[d]) fetchWave(d, x.path);
    if ((!x || x.status !== 'ready') && st.waves[d] && (!x || st.waves[d].path !== x.path)) st.waves[d] = null;
    if (x && x.playing && !st.wasPlaying[d]) pauseAppPlayer();  // the app's own player stays quiet while a deck plays
    st.wasPlaying[d] = !!(x && x.playing);
  }

  async function fetchWave(d, path) {
    st.waveTry[d] = performance.now() + 1500;  // empty (not analysed yet): try again shortly
    try {
      const buf = new Uint8Array(await (await fetch(`/api/perform/waveform/${d}`)).arrayBuffer());
      if (buf.length < 7) return;
      const bps = buf[0] | (buf[1] << 8) | (buf[2] << 16) | (buf[3] << 24);
      const x = D(st.s, d); if (!x || x.path !== path || !bps) return;
      st.waves[d] = { path, bps, data: buf.subarray(4), n: Math.floor((buf.length - 4) / 3), ow: 0 };
    } catch (e) {}
  }

  // ---- meters ----
  const dbScale = v => Math.max(0, Math.min(1, (20 * Math.log10(Math.max(v, 1e-5)) + 48) / 48));
  function renderMeters(s) {
    const L = s.levels || {};
    for (const bus of ['master', 'cue']) for (const ch of [0, 1]) {
      const v = dbScale(((L[bus] || [])[ch]) || 0);
      document.querySelector(`[data-m="${bus}${ch}"]`).style.transform = `scaleY(${1 - v})`;
    }
  }

  // ---- drawing (every frame) ----
  function posNow(d, now) {
    const s = st.s, x = D(s, d); if (!x || x.status !== 'ready') return null;
    let p = x.position || 0;
    if (x.playing && st.off != null && s.time != null) {
      p += Math.max(0, (now / 1000 + st.off) - s.time) * (x.rate || 1);
      if (x.loop && x.loop.end > x.loop.start && p >= x.loop.end) p = x.loop.start + (p - x.loop.start) % (x.loop.end - x.loop.start);
    }
    return Math.min(p, x.duration || p);
  }
  function smooth(d, now, dt) {
    const target = posNow(d, now), x = D(st.s, d);
    if (target == null) { st.disp[d] = null; return null; }
    if (st.scrub === d) return st.disp[d];
    let p = st.disp[d];
    if (p == null || !x.playing) p = target;
    else {
      p += dt * (x.rate || 1);
      const err = target - p;
      p = Math.abs(err) > 0.15 ? target : p + err * 0.12;
    }
    st.disp[d] = p;
    return p;
  }
  function fitCanvas(cv) {
    const r = window.devicePixelRatio || 1, w = cv.clientWidth, h = cv.clientHeight;
    if (!w || !h) return null;
    if (cv.width !== Math.round(w * r) || cv.height !== Math.round(h * r)) { cv.width = Math.round(w * r); cv.height = Math.round(h * r); }
    const ctx = cv.getContext('2d'); ctx.setTransform(r, 0, 0, r, 0, 0);
    return { ctx, w, h };
  }
  const css = getComputedStyle(document.querySelector('.pf'));
  const COL = { low: css.getPropertyValue('--wlow').trim() || '#2f7bff', mid: css.getPropertyValue('--wmid').trim() || '#7cc8ff', high: css.getPropertyValue('--whigh').trim() || '#f2fbff' };
  function drawBands(ctx, W, h, colMax) {
    const mid = h / 2;
    for (const [bi, col, sc] of [[0, COL.low, 1], [1, COL.mid, 0.78], [2, COL.high, 0.55]]) {
      ctx.fillStyle = col;
      ctx.globalAlpha = bi === 0 ? 0.95 : bi === 1 ? 0.85 : 0.9;
      ctx.beginPath();
      for (let k = 0; k < W; k++) {
        const v = colMax(k); if (!v) continue;
        const a = (v[bi] / 255) * mid * sc;
        if (a > 0.3) ctx.rect(k, mid - a, 1, a * 2);
      }
      ctx.fill();
    }
    ctx.globalAlpha = 1;
  }
  function binsMax(wv, b0, b1, out) {
    b0 = Math.max(0, b0); b1 = Math.min(wv.n, Math.max(b1, b0 + 1));
    if (b0 >= wv.n || b1 <= 0) return null;
    let l = 0, m = 0, h = 0; const a = wv.data;
    for (let b = b0; b < b1; b++) { const i = b * 3; if (a[i] > l) l = a[i]; if (a[i + 1] > m) m = a[i + 1]; if (a[i + 2] > h) h = a[i + 2]; }
    out[0] = l; out[1] = m; out[2] = h; return out;
  }
  const tmp = [0, 0, 0];
  function drawZoom(d, pos) {
    const c = fitCanvas(F(d, 'wz').querySelector('canvas')); if (!c) return;
    const { ctx, w, h } = c, x = D(st.s, d), wv = st.waves[d];
    ctx.clearRect(0, 0, w, h);
    if (pos == null || !x) return;
    const span = st.zoom[d], pps = w / span, dt = 1 / pps, tl = pos - span / 2;
    const k0 = Math.floor(tl / dt), shift = (k0 * dt - tl) * pps;
    ctx.save(); ctx.translate(shift, 0);
    if (x.loop) { ctx.fillStyle = 'rgba(111,255,224,.12)'; ctx.fillRect((x.loop.start - k0 * dt) * pps, 0, (x.loop.end - x.loop.start) * pps, h); }
    if (wv) drawBands(ctx, w + 2, h, k => { const t0 = (k0 + k) * dt; return t0 < 0 ? null : binsMax(wv, Math.floor(t0 * wv.bps), Math.floor((t0 + dt) * wv.bps), tmp); });
    if (x.bpm && x.beat_offset != null) {  // beat grid; every 4th beat from the grid's start is brighter
      const beat = 60 / x.bpm, n0 = Math.ceil((tl - x.beat_offset) / beat), n1 = Math.floor((tl + span - x.beat_offset) / beat);
      const tick = Math.min(8, h / 6);
      if (span / beat < 200) for (let n = n0; n <= n1; n++) {
        const xp = (x.beat_offset + n * beat - k0 * dt) * pps;
        ctx.fillStyle = n % 4 === 0 ? 'rgba(255,255,255,.38)' : 'rgba(255,255,255,.13)';
        ctx.fillRect(Math.round(xp), 0, 1, n % 4 === 0 ? h : tick); if (n % 4 !== 0) ctx.fillRect(Math.round(xp), h - tick, 1, tick);
      }
    }
    const mark = (t, col, label) => {
      const xp = Math.round((t - k0 * dt) * pps); if (xp < -20 || xp > w + 20) return;
      ctx.fillStyle = col; ctx.fillRect(xp, 0, 1.5, h);
      if (label && h > 40) { ctx.fillRect(xp, 0, 13, 12); ctx.fillStyle = '#020814'; ctx.font = '700 9px sans-serif'; ctx.fillText(label, xp + 3, 9.5); }
    };
    (x.hotcues || []).forEach((t, i) => t != null && mark(t, PADC[i], String(i + 1)));
    if (x.cue_point != null) { const xp = (x.cue_point - k0 * dt) * pps; ctx.fillStyle = '#ffd84d'; ctx.beginPath(); ctx.moveTo(xp - 6, h); ctx.lineTo(xp + 6, h); ctx.lineTo(xp, h - 8); ctx.fill(); }
    ctx.restore();
    ctx.fillStyle = 'rgba(3,6,15,.35)'; ctx.fillRect(0, 0, w / 2, h);  // what's played is dimmer; the playhead in the middle
    ctx.fillStyle = '#fff'; ctx.shadowColor = '#7cc8ff'; ctx.shadowBlur = 8; ctx.fillRect(Math.round(w / 2) - 1, 0, 2, h); ctx.shadowBlur = 0;
  }
  function drawOverview(d, pos) {
    const c = fitCanvas(F(d, 'wo').querySelector('canvas')); if (!c) return;
    const { ctx, w, h } = c, x = D(st.s, d), wv = st.waves[d];
    ctx.clearRect(0, 0, w, h);
    if (!x || x.status !== 'ready' || !x.duration) return;
    const r = window.devicePixelRatio || 1;
    if (wv && (wv.ow !== w || wv.oh !== h || !wv.overview)) {  // the whole track, drawn once per size
      const cv = wv.overview || document.createElement('canvas');
      cv.width = Math.round(w * r); cv.height = Math.round(h * r);
      const o = cv.getContext('2d'); o.setTransform(r, 0, 0, r, 0, 0);
      const per = wv.n / w;
      drawBands(o, Math.ceil(w), h, k => binsMax(wv, Math.floor(k * per), Math.floor((k + 1) * per), tmp));
      wv.overview = cv; wv.ow = w; wv.oh = h;
    }
    if (wv && wv.overview) ctx.drawImage(wv.overview, 0, 0, w, h);
    const X = t => (t / x.duration) * w;
    if (x.loop) { ctx.fillStyle = 'rgba(111,255,224,.25)'; ctx.fillRect(X(x.loop.start), 0, Math.max(1, X(x.loop.end) - X(x.loop.start)), h); }
    if (pos != null) { ctx.fillStyle = 'rgba(3,6,15,.55)'; ctx.fillRect(0, 0, X(pos), h); }
    (x.hotcues || []).forEach((t, i) => { if (t != null) { ctx.fillStyle = PADC[i]; ctx.fillRect(Math.round(X(t)), 0, 2, h); } });
    if (x.cue_point != null) { ctx.fillStyle = '#ffd84d'; ctx.beginPath(); const xp = X(x.cue_point); ctx.moveTo(xp - 4, h); ctx.lineTo(xp + 4, h); ctx.lineTo(xp, h - 6); ctx.fill(); }
    if (pos != null) { ctx.fillStyle = '#fff'; ctx.fillRect(Math.round(X(pos)) - 1, 0, 2, h); }
  }
  function frame(now) {
    const dt = st.lastFrame ? Math.min(0.1, (now - st.lastFrame) / 1000) : 0;
    st.lastFrame = now;
    if (H.mode === 'perform' && st.s) {
      for (const d of [0, 1]) {
        const p = smooth(d, now, dt), x = D(st.s, d);
        drawZoom(d, p); drawOverview(d, p);
        const dur = x && x.duration || 0, rate = x && x.rate || 1;
        setText(F(d, 'el'), fmt(p ?? 0));
        const rem = p != null ? (dur - p) / rate : 0;
        setText(F(d, 'rem'), `-${fmt(rem)}`);
        F(d, 'remw').classList.toggle('end', !!(x && x.playing && rem < 30));
      }
    }
    requestAnimationFrame(frame);
  }

  // ---- controller panel (status, pairing, and why: each MIDI message and the command it became) ----
  let midiPorts = null, midiAt = 0;
  async function refreshPorts() {
    midiAt = performance.now();
    try { midiPorts = await call('/api/perform/midi'); } catch (e) { midiPorts = { error: e.message }; }
    renderCtlPanel(st.s || {}, true);
  }
  const hex = a => (Array.isArray(a) ? a.map(b => (+b).toString(16).toUpperCase().padStart(2, '0')).join(' ') : String(a ?? ''));
  function whyRow(m) {
    if (typeof m === 'string') return `<div class="wr"><span class="raw">${esc(m)}</span><span class="cmd none"></span></div>`;
    const raw = m.bytes ?? m.raw ?? m.midi ?? m.data ?? m.msg;
    let cmd = m.commands ?? m.command ?? m.cmd ?? m.became;
    if (Array.isArray(cmd)) cmd = cmd.length ? cmd.map(c => (typeof c === 'string' ? c : JSON.stringify(c))).join(' · ') : null;
    else if (cmd && typeof cmd === 'object') cmd = JSON.stringify(cmd);
    const note = m.note || '';
    return `<div class="wr"><span class="raw">${esc(hex(raw))}</span><span class="cmd${cmd ? '' : ' none'}">${esc(cmd || 'no command')}${note ? `<span class="muted"> · ${esc(note)}</span>` : ''}</span></div>`;
  }
  let ctlSig = '';
  function renderCtlPanel(s, force) {
    const p = $('#ctlPanel'), m = s.midi || {}, e = s.engine || {};
    $('#bottom').classList.toggle('noctl', !st.ctlOpen); p.hidden = !st.ctlOpen;
    $('#ctlBtn').classList.toggle('on', st.ctlOpen);
    if (!st.ctlOpen) return;
    if (e.running && !m.connected && e.kind !== 'fake' && performance.now() - midiAt > 3000) refreshPorts();
    const recent = (m.recent || []).slice(-40).reverse();
    const sig = JSON.stringify([e.running, e.kind, m.connected, m.port, m.shift, m.vinyl, recent, midiPorts]);
    if (sig === ctlSig && !force) return;
    ctlSig = sig;
    const ports = (midiPorts && midiPorts.ports) || [];
    p.innerHTML = `
      <div class="panel-head"><h2>Controller</h2><button class="small ghost" id="ctlX" title="Hide this panel (the controller button at the top brings it back)">×</button></div>
      <div class="ctlstat"><span class="led${m.connected ? ' on' : ''}"></span><span>${m.connected ? `Connected: <b>${esc(m.port || '')}</b>` : !e.running ? 'Audio is off' : e.kind === 'fake' ? 'Not available with the stand-in engine' : 'Not connected'}</span></div>
      ${m.connected ? `<div class="small muted">Shift <b style="color:var(${m.shift ? '--green' : '--faint'})">${m.shift ? 'held' : 'up'}</b> · Vinyl (scratch) mode <b style="color:var(${m.vinyl ? '--green' : '--faint'})">${m.vinyl ? 'on' : 'off'}</b></div>` : ''}
      ${e.running && !m.connected ? `
        <div class="hint">Hercules DJControl MIX. Over USB it connects by itself. Over Bluetooth, pair it once:</div>
        <ol><li>Switch the controller on (Bluetooth LED blinking).</li><li>Open <b>Audio MIDI Setup</b> › Window › <b>Show MIDI Studio</b>.</li>
          <li>Click the <b>Bluetooth</b> button (Bluetooth Configuration), then <b>Connect</b> next to DJControl MIX.</li><li>Summit connects to it by itself, and again whenever it comes back.</li></ol>
        ${e.kind === 'fake' ? '' : `<div class="ports">${ports.map(n => `<div class="port"><span>${esc(n)}</span><button class="small" data-port="${esc(n)}" title="Use this MIDI port as the controller">Connect</button></div>`).join('')
          || `<span class="muted small">${midiPorts && midiPorts.error ? esc(midiPorts.error) : 'No MIDI devices found yet.'}</span>`}</div>`}` : ''}
      <h3>Why: last messages from the controller</h3>
      <div class="why">${recent.length ? recent.map(whyRow).join('') : `<div class="empty">${m.connected ? 'Move a knob or press a button on the controller: each message and what it did shows here.' : 'Once the controller is connected, each message it sends and what it did shows here.'}</div>`}</div>`;
  }
  $('#ctlPanel').addEventListener('click', async e => {
    if (e.target.closest('#ctlX')) { setCtlOpen(false); return; }
    const b = e.target.closest('[data-port]'); if (!b) return;
    try { midiPorts = await call('/api/perform/midi/connect', 'POST', { name: b.dataset.port || null }); renderCtlPanel(st.s || {}, true); if (!midiPorts.ok) toast(`Couldn't open ${b.dataset.port || 'the controller'}: is it on and paired?`); }
    catch (err) { alertMsg(plain(err.message)); }
  });
  function setCtlOpen(on) { st.ctlOpen = on; remember('summit.perform.ctl', on ? '1' : '0'); renderCtlPanel(st.s || {}, true); }
  $('#ctlBtn').onclick = () => setCtlOpen(!st.ctlOpen);

  // ---- drag and drop: tracks go to decks, playlists, a new playlist, Liked, and between rows of a playlist ----
  let drag = null;  // { ids, from }
  const ghost = document.createElement('div'); ghost.className = 'dghost'; document.body.appendChild(ghost);
  function startDrag(e, ids, from) {
    drag = { ids, from };
    const t = trackOfId(ids[0]);
    ghost.innerHTML = ids.length > 1 ? `<b>${ids.length} tracks</b><span>${esc(t ? t.title : '')} and ${ids.length - 1} more</span>` : `<b>${esc(t ? t.title : 'Track')}</b><span>${esc(t ? t.artist : '')}</span>`;
    e.dataTransfer.setData('text/plain', ids.map(id => { const x = trackOfId(id); return x ? `${x.artist} - ${x.title}` : id; }).join('\n'));
    e.dataTransfer.effectAllowed = 'copyMove';
    try { e.dataTransfer.setDragImage(ghost, 12, 12); } catch (err) {}
    requestAnimationFrame(() => document.body.classList.add('dragging'));
  }
  document.addEventListener('dragend', () => { drag = null; document.body.classList.remove('dragging'); document.querySelectorAll('.over').forEach(x => x.classList.remove('over')); clearInsert(); });
  function dropTarget(el, { accepts, drop }) {
    el.addEventListener('dragover', e => { if (drag && accepts(el)) { e.preventDefault(); e.dataTransfer.dropEffect = 'copy'; el.classList.add('over'); } });
    el.addEventListener('dragleave', e => { if (!el.contains(e.relatedTarget)) el.classList.remove('over'); });
    el.addEventListener('drop', e => { if (!drag || !accepts(el)) return; e.preventDefault(); el.classList.remove('over'); const ids = drag.ids; drop(ids, e); });
  }

  // ---- playlists (sidebar) ----
  const P = { src: 'all', closed: new Set(), renaming: null };
  try { P.src = localStorage.getItem('summit.perform.src') || 'all'; P.closed = new Set(JSON.parse(localStorage.getItem('summit.perform.closed') || '[]')); } catch (e) {}
  const isMirror = p => !!H.rbMirrorOf(p);
  const editable = p => p && typeof p.id === 'number' && !isMirror(p);
  const curPl = () => (P.src.startsWith('pl:') ? H.data.playlists.find(p => String(p.id) === P.src.slice(3)) : P.src.startsWith('rb:') ? (H.data.rbPlaylists || []).find(p => p.id === P.src.slice(3)) : null);
  const myPlaylists = () => H.data.playlists.filter(p => p.kind === 'playlist');
  function setSrc(src) {
    P.src = src; remember('summit.perform.src', src);
    B.sel.clear(); $('#blist').scrollTop = 0;
    B.sort = src.startsWith('pl:') || src.startsWith('rb:') ? 'order' : B.sort === 'order' ? 'title' : B.sort; B.dir = 1;
    renderSide(); buildList();
  }
  function renderSide() {
    const side = $('#side'), was = $('#slist input.rn'), typed = was ? was.value : null;  // keep what's being typed
    $('#bottom').classList.toggle('noside', !st.sideOpen);
    side.classList.toggle('closed', !st.sideOpen);
    $('#sideOpen').hidden = st.sideOpen;
    if (!H.data) return;
    const d = H.data, folders = d.folders || [];
    const row = p => {
      const ro = !editable(p), on = P.src === `pl:${p.id}`;
      if (P.renaming === p.id) return `<div class="si pl on" data-pl="${p.id}"><input class="rn" value="${esc(p.name)}" data-rn="${p.id}" aria-label="Playlist name"></div>`;
      return `<div class="si pl${on ? ' on' : ''}${ro ? ' ro' : ''}" data-pl="${p.id}" title="${ro ? `${esc(p.name)}: mirrored from rekordbox, read-only here (change it in rekordbox)` : `${esc(p.name)}: click to show, drop tracks here to add them, double-click to rename`}">
        <span class="nm">${esc(p.name)}</span>${ro ? '<span class="rb">rb</span>' : ''}<span class="n">${p.ids.length}</span>${ro ? '' : `<button class="bare x" data-del="${p.id}" title="Delete playlist (Undo brings it back)">×</button>`}</div>`;
    };
    const tree = parent => {
      const fs = folders.filter(f => (f.parent || null) === parent);
      const ps = myPlaylists().filter(p => (p.folder || null) === parent).sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: 'base', numeric: true }));
      return fs.map(f => {
        const open = !P.closed.has(f.id), inner = tree(f.id);
        return `<div class="si fo" data-fo="${f.id}" title="${open ? 'Collapse' : 'Expand'} ${esc(f.name)}"><span class="tw">${open ? '▾' : '▸'}</span><span class="nm">${esc(f.name)}</span></div>${open ? `<div class="sub">${inner || '<div class="si none">Empty folder</div>'}</div>` : ''}`;
      }).join('') + ps.map(row).join('');
    };
    const rbs = (d.rekordbox || {}).mirror ? [] : (d.rbPlaylists || []);
    $('#slist').innerHTML = `
      <div class="si src${P.src === 'all' ? ' on' : ''}" data-src="all" title="Every track in Summit"><span class="nm">All tracks</span><span class="n">${d.tracks.length}</span></div>
      <div class="si src drop${P.src === 'liked' ? ' on' : ''}" data-src="liked" title="Your liked tracks. Drop tracks here to like them."><span class="nm">♥ Liked</span><span class="n">${d.liked.length}</span></div>
      <div class="si newdrop" id="newDrop" title="Drop tracks here to start a new playlist with them">＋ Drop here: new playlist</div>
      ${tree(null)}
      ${rbs.length ? `<div class="sh">rekordbox (read-only)</div>${rbs.map(p => `<div class="si pl ro${P.src === `rb:${p.id}` ? ' on' : ''}" data-rb="${esc(p.id)}" title="${esc([...(p.folders || []), p.name].join(' › '))}: from rekordbox's collection export, read-only"><span class="nm">${esc(p.name)}</span><span class="n">${p.ids.length}</span></div>`).join('')}` : ''}`;
    const rn = $('#slist input.rn');
    if (rn) { if (typed != null) rn.value = typed; rn.focus(); if (typed == null) rn.select(); }
    $('#srcName').textContent = srcLabel();
    $('#srcName').title = `Showing: ${srcLabel()}`;
  }
  const srcLabel = () => { const p = curPl(); return P.src === 'all' ? 'All tracks' : P.src === 'liked' ? 'Liked' : p ? p.name : 'All tracks'; };
  // sidebar clicks: show a source, open/close a folder, delete; double-click renames
  $('#slist').addEventListener('click', e => {
    const del = e.target.closest('[data-del]');
    if (del) { e.stopPropagation(); deletePl(+del.dataset.del); return; }
    const fo = e.target.closest('[data-fo]');
    if (fo) { const id = +fo.dataset.fo; P.closed.has(id) ? P.closed.delete(id) : P.closed.add(id); remember('summit.perform.closed', JSON.stringify([...P.closed])); renderSide(); return; }
    if (e.target.closest('input')) return;
    const si = e.target.closest('[data-src],[data-pl],[data-rb]'); if (!si) return;
    setSrc(si.dataset.src || (si.dataset.pl ? `pl:${si.dataset.pl}` : `rb:${si.dataset.rb}`));
    if (phone()) setSideOpen(false);
  });
  $('#slist').addEventListener('dblclick', e => {
    const si = e.target.closest('[data-pl]'); if (!si || si.classList.contains('ro')) return;
    P.renaming = +si.dataset.pl; renderSide();
  });
  async function commitRename(rn, cancel) {
    const id = +rn.dataset.rn, name = rn.value.trim();
    if (P.renaming !== id) return;
    P.renaming = null;
    const p = H.data.playlists.find(x => x.id === id);
    if (!cancel && p && name && name !== p.name) { try { await H.renamePlaylist(id, name); } catch (err) { toast(`Couldn't rename: ${err.message}`); } }
    renderSide();
  }
  $('#slist').addEventListener('keydown', e => {
    const rn = e.target.closest('input.rn'); if (!rn) return;
    e.stopPropagation();
    if (e.key === 'Enter') commitRename(rn);
    if (e.key === 'Escape') commitRename(rn, true);
  });
  $('#slist').addEventListener('focusout', e => { const rn = e.target.closest('input.rn'); if (rn && rn.isConnected) commitRename(rn); });
  // drops on the sidebar: a playlist adds, Liked likes, the "new" target makes a playlist with them
  $('#slist').addEventListener('dragover', e => {
    if (!drag) return;
    const t = e.target.closest('.si'); $('#slist').querySelectorAll('.over').forEach(x => x !== t && x.classList.remove('over'));
    if (!t || !(t.id === 'newDrop' || t.dataset.src === 'liked' || (t.dataset.pl && !t.classList.contains('ro')))) return;
    e.preventDefault(); e.dataTransfer.dropEffect = 'copy'; t.classList.add('over');
  });
  $('#slist').addEventListener('dragleave', e => { if (!$('#slist').contains(e.relatedTarget)) $('#slist').querySelectorAll('.over').forEach(x => x.classList.remove('over')); });
  $('#slist').addEventListener('drop', async e => {
    if (!drag) return;
    const t = e.target.closest('.si'); if (!t) return;
    e.preventDefault(); t.classList.remove('over');
    const idxs = drag.ids.map(id => H.data.byId[id]).filter(i => i != null);
    if (t.id === 'newDrop') return newPlaylist(idxs);
    if (t.dataset.src === 'liked') {
      const add = idxs.filter(i => !H.data.tracks[i].liked);
      for (const i of add) await H.toggleLike(i);
      toast(add.length ? `Liked ${add.length} track${add.length > 1 ? 's' : ''}` : 'Already liked', add.length ? 'Undo' : null, async () => { for (const i of add) await H.toggleLike(i); });
      return;
    }
    if (t.dataset.pl && !t.classList.contains('ro')) addTo(+t.dataset.pl, idxs, t);
  });
  async function addTo(pid, idxs, el) {
    const p = H.data.playlists.find(x => x.id === pid); if (!p) return;
    try {
      const before = p.ids.slice(), n = await H.addToPlaylist(pid, idxs);
      if (el) { el.classList.remove('flash'); void el.offsetWidth; el.classList.add('flash'); }
      toast(n ? `Added ${n} to “${p.name}”${n < idxs.length ? ` (${idxs.length - n} already there)` : ''}` : `Already in “${p.name}”`, n ? 'Undo' : null, () => H.setPlaylistIds(pid, before));
    } catch (err) { toast(`Couldn't add to “${p.name}”: ${err.message}`); }
  }
  async function newPlaylist(idxs = []) {
    const mine = new Set(myPlaylists().map(p => p.name));
    let name = 'New playlist', k = 2; while (mine.has(name)) name = `New playlist ${k++}`;
    try {
      const r = await H.createPlaylist(name, idxs);
      P.renaming = r.id;
      if (!st.sideOpen) setSideOpen(true); else renderSide();
      if (idxs.length) toast(`New playlist with ${idxs.length} track${idxs.length > 1 ? 's' : ''}: type its name`);
    } catch (err) { toast(`Couldn't make a playlist: ${err.message}`); }
  }
  $('#newPl').onclick = () => newPlaylist(B.sel.size ? [...B.sel].map(id => H.data.byId[id]).filter(i => i != null) : []);
  async function deletePl(pid) {
    const p = H.data.playlists.find(x => x.id === pid); if (!p) return;
    const keep = { name: p.name, ids: p.ids.slice(), kind: p.kind, data: p.data, folder: p.folder };
    try { await H.deletePlaylist(pid); } catch (err) { toast(`Couldn't delete: ${err.message}`); return; }
    if (P.src === `pl:${pid}`) setSrc('all');
    toast(`Deleted “${keep.name}”`, 'Undo', async () => {
      const r = await api('/api/playlists', 'POST', { name: keep.name, ids: keep.ids, kind: keep.kind, data: keep.data, folder: keep.folder || 0 });
      H.data.playlists.push({ id: r.id, name: keep.name, kind: keep.kind, data: keep.data, ids: keep.ids, version: r.version, folder: keep.folder });
      H.emit('playlists');
    });
  }
  const api = (path, method, body) => H.api(path, method, body);
  function setSideOpen(on) { st.sideOpen = on; if (!phone()) remember('summit.perform.side', on ? '1' : '0'); renderSide(); drawRows(true); }
  $('#sideX').onclick = () => setSideOpen(false);
  $('#sideOpen').onclick = () => setSideOpen(true);

  // ---- browser: the chosen source's tracks ----
  const B = { q: '', sort: 'title', dir: 1, only: false, list: [], ref: null, genres: {}, sel: new Set(), anchor: null };
  try { Object.assign(B, JSON.parse(localStorage.getItem('summit.perform.browser') || '{}'), { list: [], ref: null, genres: {}, sel: new Set() }); } catch (e) {}
  const saveB = () => remember('summit.perform.browser', JSON.stringify({ sort: B.sort === 'order' ? 'title' : B.sort, dir: B.dir, only: B.only }));
  function baseList() {
    const d = H.data;
    if (P.src === 'all') return d.tracks.map((_, i) => i);
    if (P.src === 'liked') return H.likedList();
    const p = curPl();
    return p ? H.playlistTracks(p) : d.tracks.map((_, i) => i);
  }
  const norm = s => String(s || '').toLowerCase().normalize('NFKD').replace(/[̀-ͯ]/g, '');
  function fits(t, ref) {
    if (!ref) return { bpm: false, key: false };
    const bpm = !!(t.bpm && ref.bpm && Math.abs(t.bpm - ref.bpm) / ref.bpm <= 0.06);
    const a = camelot(t.key), b = camelot(ref.key);
    const key = !!(a && b && (a.n === b.n || (a.l === b.l && ((a.n - b.n + 12) % 12 === 1 || (b.n - a.n + 12) % 12 === 1))));
    return { bpm, key };
  }
  // A playlist in its own order, unfiltered, can be reordered by dragging rows.
  const canReorder = () => editable(curPl()) && B.sort === 'order' && !B.q && !(B.only && B.ref);
  function buildList() {
    const Tr = H.data.tracks, w = norm(B.q).split(/\s+/).filter(Boolean);
    let L = baseList();
    if (w.length) L = L.filter(i => { const t = Tr[i], hay = norm(`${t.title} ${t.artist} ${t.album} ${B.genres[t.id] || ''}`); return w.every(x => hay.includes(x)); });
    if (B.only && B.ref) L = L.filter(i => { const f = fits(Tr[i], B.ref); return f.bpm && f.key; });
    const k = B.sort, dir = B.dir;
    if (k !== 'order' || dir < 0) {
      const ck = i => camelot(Tr[i].key);
      const val = i => (k === 'order' ? 0 : k === 'genre' ? norm(B.genres[Tr[i].id]) : k === 'key' ? (ck(i) ? ck(i).n * 2 + (ck(i).l === 'B') : 99) : k === 'bpm' ? Tr[i].bpm ?? 999 : norm(Tr[i][k]));
      L = k === 'order' ? L.slice().reverse() : L.slice().sort((a, b) => { const x = val(a), y = val(b); return (x < y ? -1 : x > y ? 1 : 0) * dir; });
    }
    B.list = L;
    const pl = curPl(), inPl = !!pl;
    $('#bth').classList.toggle('pl', inPl);
    $('#bth').querySelectorAll('[data-k]').forEach(s => { s.classList.toggle('on', s.dataset.k === k); s.dataset.arrow = s.dataset.k === k ? (dir > 0 ? '▲' : '▼') : ''; });
    $('#onlyMatch').classList.toggle('on', B.only);
    setText($('#bcount'), `${L.length.toLocaleString()} track${L.length === 1 ? '' : 's'}${editable(pl) ? (canReorder() ? ' · drag rows to reorder' : ' · sort by # to reorder') : pl ? ' · read-only' : ''}`);
    $('#brows').style.height = `${L.length * rowH()}px`;
    const empty = $('#bempty');
    empty.hidden = L.length > 0;
    empty.innerHTML = L.length ? '' : B.q ? `No tracks match “${esc(B.q)}”${P.src !== 'all' ? ` in ${esc(srcLabel())}. <button class="small" id="searchAll">Search all tracks</button>` : '.'}`
      : B.only && B.ref ? 'Nothing here fits the deck you\'re hearing. Turn off <b>Matches</b> to see everything.'
      : editable(pl) ? 'This playlist is empty. <b>Drag tracks here</b> (from the browser or a deck), or pick <b>All tracks</b> and drag from there onto the playlist\'s name.'
      : P.src === 'liked' ? 'No liked tracks yet. Drag tracks onto ♥ Liked.' : 'Nothing here.';
    selBar();
    drawRows(true);
  }
  const rowH = () => (phone() ? 44 : 30);
  let lastRange = '';
  function drawRows(force) {
    const box = $('#blist'), rh = rowH(), head = 28;
    const top = Math.max(0, box.scrollTop - head), n0 = Math.max(0, Math.floor(top / rh) - 6), n1 = Math.min(B.list.length, Math.ceil((top + box.clientHeight) / rh) + 6);
    const sig = `${n0}:${n1}:${rh}`;
    if (!force && sig === lastRange) return;
    lastRange = sig;
    const Tr = H.data.tracks, onDeck = (st.s && st.s.tracks) || [], pl = curPl(), ed = editable(pl), order = B.sort === 'order' && pl;
    let html = '';
    for (let r = n0; r < n1; r++) {
      const i = B.list[r], t = Tr[i], f = fits(t, B.ref), deck = onDeck.indexOf(t.id), sel = B.sel.has(t.id);
      const why = f.bpm && f.key ? ` · fits the deck you're hearing (${t.bpm} BPM, ${t.key})` : '';
      html += `<div class="brow${f.bpm && f.key ? ' match' : ''}${deck >= 0 ? ' ondeck' : ''}${sel ? ' sel' : ''}" style="top:${r * rh}px" draggable="true" data-id="${esc(t.id)}" data-r="${r}"
        title="${esc(t.title)} · ${esc(t.artist)}${why}\nDrag to a deck or a playlist · double-click to load · ⌘/Shift-click to pick several">
        <span class="cov" style="background-image:url(/art/${esc(t.id)}?s=48)">${order ? `<i>${r + 1}</i>` : ''}</span><span class="t" data-deck="${deck >= 0 ? NAMES[deck] : ''}">${esc(t.title)}</span><span class="a">${esc(t.artist)}</span>
        <span class="n${f.bpm ? ' ok' : ''}">${t.bpm ?? '—'}</span><span class="n${f.key ? ' ok' : ''}">${esc(t.key || '—')}</span><span class="g">${esc(B.genres[t.id] || '')}</span>
        <span class="ld"><button class="small" data-load="0" title="Load onto deck A">A</button><button class="small" data-load="1" title="Load onto deck B">B</button><button class="small add" data-add="1" title="Add to a playlist…">＋</button>${ed ? `<button class="small rmv" data-rm="1" title="Remove from “${esc(pl.name)}” (Undo brings it back)">×</button>` : ''}</span></div>`;
    }
    $('#brows').innerHTML = html;
  }
  function selBar() {
    const n = B.sel.size, bar = $('#selbar');
    bar.hidden = n < 2;
    if (n >= 2) bar.innerHTML = `<b>${n} selected</b><span class="muted">drag them together, or</span><button class="small" data-sel="add">＋ Add to playlist…</button><button class="small" data-sel="new">New playlist from these</button><button class="small ghost" data-sel="clear" title="Clear the selection (Esc)">Clear</button>`;
  }
  $('#selbar').addEventListener('click', e => {
    const b = e.target.closest('[data-sel]'); if (!b) return;
    const idxs = [...B.sel].map(id => H.data.byId[id]).filter(i => i != null);
    if (b.dataset.sel === 'add') plMenu(b, idxs);
    if (b.dataset.sel === 'new') newPlaylist(idxs);
    if (b.dataset.sel === 'clear') { B.sel.clear(); selBar(); drawRows(true); }
  });
  // "Add to playlist" menu (also the tap alternative to dragging on a phone)
  function plMenu(anchor, idxs) {
    const old = $('#pfmenu'); if (old) { old.remove(); if (old.anchor === anchor) return; }
    const m = document.createElement('div'); m.id = 'pfmenu'; m.className = 'menu'; m.anchor = anchor;
    const ids = idxs.map(i => H.data.tracks[i].id);
    m.innerHTML = `<div class="mhead">Add ${idxs.length > 1 ? `${idxs.length} tracks` : 'to'}…</div>
      <button data-m="new" class="new">＋ New playlist</button>
      ${myPlaylists().filter(editable).map(p => { const has = ids.every(id => p.ids.includes(id)); return `<button data-m="${p.id}" class="${has ? 'has' : ''}"><span class="grow">${has ? '✓ ' : ''}${esc(H.playlistLabel(p))}</span><span class="muted small">${p.ids.length}</span></button>`; }).join('')}
      <button data-m="liked">♥ Liked</button>`;
    document.body.appendChild(m);
    const r = anchor.getBoundingClientRect();
    m.style.left = `${Math.max(8, Math.min(r.right - m.offsetWidth, innerWidth - m.offsetWidth - 8))}px`;
    m.style.top = `${r.bottom + 6 + m.offsetHeight < innerHeight ? r.bottom + 6 : Math.max(8, r.top - 6 - m.offsetHeight)}px`;
    const close = () => { m.remove(); document.removeEventListener('mousedown', out, true); document.removeEventListener('keydown', key, true); };
    const out = e => { if (!m.contains(e.target) && !anchor.contains(e.target)) close(); };
    const key = e => { if (e.key === 'Escape') { e.stopPropagation(); close(); } };
    document.addEventListener('mousedown', out, true); document.addEventListener('keydown', key, true);
    m.onclick = async e => {
      const b = e.target.closest('[data-m]'); if (!b) return;
      close();
      if (b.dataset.m === 'new') return newPlaylist(idxs);
      if (b.dataset.m === 'liked') { const add = idxs.filter(i => !H.data.tracks[i].liked); for (const i of add) await H.toggleLike(i); toast(add.length ? `Liked ${add.length}` : 'Already liked'); return; }
      addTo(+b.dataset.m, idxs, $(`#slist [data-pl="${b.dataset.m}"]`));
    };
  }

  // The deck you're hearing: playing, and the louder in the master (volume × crossfader); else the one loaded last.
  function browserRef(s) {
    let ref = null, best = -1;
    if (s.decks) s.decks.forEach((x, d) => {
      const t = trackOf(s, d); if (!t || x.status !== 'ready') return;
      const xf = d === 0 ? Math.min(1, 2 * (1 - s.crossfader)) : Math.min(1, 2 * s.crossfader);
      const w = (x.playing ? 10 : 0) + (x.volume || 0) * xf;
      if (w > best) { best = w; ref = { d, bpm: x.effective_bpm || x.bpm || t.bpm, key: x.keylock || !x.rate ? t.key : shiftKey(t.key, Math.round(12 * Math.log2(x.rate))) || t.key }; }
    });
    const sig = ref ? `${ref.d}:${ref.bpm && ref.bpm.toFixed(1)}:${ref.key}` : '';
    const decks = (s.tracks || []).join(',');
    if (sig === B.refSig && decks === B.decks) return;
    const refChanged = sig !== B.refSig;
    B.refSig = sig; B.ref = ref; B.decks = decks;
    $('#bref').innerHTML = ref ? `Green = fits deck <b>${NAMES[ref.d]}</b> (${ref.bpm ? ref.bpm.toFixed(1) : '—'} BPM ±6%, key ${esc(ref.key || '—')} or a neighbour)` : '';
    dis($('#onlyMatch'), ref ? null : 'Load a track onto a deck first: matches are tracks that mix well with it');
    if (refChanged && B.only) buildList(); else drawRows(true);
  }

  // browser interactions
  $('#blist').addEventListener('scroll', () => drawRows(false), { passive: true });
  window.addEventListener('resize', () => { $('#brows').style.height = `${B.list.length * rowH()}px`; drawRows(true); });
  $('#bth').onclick = e => {
    const k = e.target.dataset.k; if (!k) return;
    if (k === 'order' && !curPl()) return;
    B.dir = B.sort === k ? -B.dir : 1; B.sort = k; saveB(); buildList();
  };
  let qT = 0;
  $('#bq').addEventListener('input', e => { clearTimeout(qT); qT = setTimeout(() => { B.q = e.target.value; $('#blist').scrollTop = 0; buildList(); }, 120); });
  $('#bq').addEventListener('keydown', e => { e.stopPropagation(); if (e.key === 'Escape') { e.target.value = ''; B.q = ''; buildList(); } });
  $('#onlyMatch').onclick = e => { if (e.currentTarget.classList.contains('dis')) { refuse(e.currentTarget, e.currentTarget.dataset.why); return; } B.only = !B.only; saveB(); buildList(); };
  $('#bempty').addEventListener('click', e => { if (e.target.id === 'searchAll') setSrc('all'); });
  $('#brows').addEventListener('click', e => {
    const row = e.target.closest('.brow'); if (!row) return;
    const id = row.dataset.id, i = H.data.byId[id];
    const b = e.target.closest('button');
    if (b) {
      if (b.dataset.load) { loadTo(+b.dataset.load, id, deckEl[+b.dataset.load]); return; }
      if (b.dataset.add) { plMenu(b, B.sel.has(id) && B.sel.size > 1 ? [...B.sel].map(x => H.data.byId[x]) : [i]); return; }
      if (b.dataset.rm) { removeFromPl([id]); return; }
      return;
    }
    // selection: click picks one, ⌘/Ctrl toggles, Shift extends
    if (e.metaKey || e.ctrlKey) { B.sel.has(id) ? B.sel.delete(id) : B.sel.add(id); B.anchor = id; }
    else if (e.shiftKey && B.anchor) {
      const a = B.list.indexOf(H.data.byId[B.anchor]), z = +row.dataset.r;
      if (a >= 0) { for (let r = Math.min(a, z); r <= Math.max(a, z); r++) B.sel.add(H.data.tracks[B.list[r]].id); }
    } else { B.sel = new Set([id]); B.anchor = id; }
    selBar(); drawRows(true);
  });
  $('#brows').addEventListener('dblclick', e => {
    const r = e.target.closest('.brow'); if (!r || e.target.closest('button')) return;
    const x = (st.s && st.s.decks) || [], ready = d => x[d] && x[d].status === 'ready', playing = d => x[d] && x[d].playing;
    if (playing(0) && playing(1)) { refuse(deckEl[0].parentElement, 'Both decks are playing. Pause one, then load onto it.'); return; }
    const d = playing(0) ? 1 : playing(1) ? 0 : ready(0) && !ready(1) ? 1 : 0;  // the deck that isn't playing (an empty one first)
    loadTo(d, r.dataset.id, deckEl[d]);
  });
  $('#brows').addEventListener('dragstart', e => {
    const r = e.target.closest('.brow'); if (!r) return;
    const id = r.dataset.id;
    if (!B.sel.has(id)) { B.sel = new Set([id]); B.anchor = id; selBar(); drawRows(true); }
    const ids = B.list.map(i => H.data.tracks[i].id).filter(x => B.sel.has(x));  // in list order
    startDrag(e, ids, 'browser');
  });
  window.addEventListener('keydown', e => {
    if (/^(INPUT|SELECT|TEXTAREA)$/.test(e.target.tagName)) return;
    if (e.key === 'Escape' && B.sel.size) { B.sel.clear(); selBar(); drawRows(true); }
    if ((e.metaKey || e.ctrlKey) && e.key === 'a' && H.mode === 'perform') { e.preventDefault(); B.sel = new Set(B.list.map(i => H.data.tracks[i].id)); selBar(); drawRows(true); }
  });
  // Dropping on the list of a playlist: from elsewhere it adds there; within it (own order) it moves the rows.
  let ins = null;
  function clearInsert() { $('#insline').hidden = true; ins = null; $('#blist').classList.remove('over'); }
  $('#blist').addEventListener('dragover', e => {
    const pl = curPl();
    if (!drag || !editable(pl)) return;
    e.preventDefault(); e.dataTransfer.dropEffect = drag.from === 'browser' ? 'move' : 'copy';
    $('#blist').classList.add('over');
    if (!canReorder() || !B.list.length) { $('#insline').hidden = true; ins = B.list.length; return; }
    const r = $('#brows').getBoundingClientRect(), rh = rowH();
    ins = Math.max(0, Math.min(B.list.length, Math.round((e.clientY - r.top) / rh)));
    const line = $('#insline'); line.hidden = false; line.style.top = `${ins * rh + 28 - 1}px`;
  });
  $('#blist').addEventListener('dragleave', e => { if (!$('#blist').contains(e.relatedTarget)) clearInsert(); });
  $('#blist').addEventListener('drop', async e => {
    const pl = curPl();
    if (!drag || !editable(pl)) return;
    e.preventDefault();
    const ids = drag.ids, at = ins, from = drag.from; clearInsert();
    const before = pl.ids.slice();
    if (from === 'browser' && canReorder()) {  // move within the playlist
      const moving = new Set(ids), targetId = at < B.list.length ? H.data.tracks[B.list[at]].id : null;
      const edit = cur => { const rest = cur.filter(x => !moving.has(x)), k = targetId && !moving.has(targetId) ? rest.indexOf(targetId) : -1; rest.splice(k < 0 ? (targetId ? cur.filter(x => !moving.has(x)).length : rest.length) : k, 0, ...ids.filter(x => cur.includes(x))); return rest; };
      if (targetId && moving.has(targetId)) return;  // dropped onto itself
      await H.editPlaylist(pl.id, edit);
      toast(`Moved ${ids.length > 1 ? `${ids.length} tracks` : `“${trackOfId(ids[0]).title}”`}`, 'Undo', () => H.setPlaylistIds(pl.id, before));
      return;
    }
    const add = ids.filter(id => !pl.ids.includes(id));
    if (!add.length) { toast(`Already in “${pl.name}”`); return; }
    const targetId = canReorder() && at < B.list.length ? H.data.tracks[B.list[at]].id : null;
    await H.editPlaylist(pl.id, cur => { const out = cur.filter(x => !add.includes(x)), k = targetId ? out.indexOf(targetId) : -1; out.splice(k < 0 ? out.length : k, 0, ...add); return out; });
    toast(`Added ${add.length} to “${pl.name}”`, 'Undo', () => H.setPlaylistIds(pl.id, before));
  });
  async function removeFromPl(ids) {
    const pl = curPl(); if (!editable(pl)) return;
    const before = pl.ids.slice(), gone = new Set(B.sel.has(ids[0]) && B.sel.size > 1 ? [...B.sel] : ids);
    await H.editPlaylist(pl.id, cur => cur.filter(x => !gone.has(x)));
    B.sel.clear();
    toast(`Removed ${gone.size > 1 ? `${gone.size} tracks` : `“${trackOfId([...gone][0]).title}”`} from “${pl.name}”`, 'Undo', () => H.setPlaylistIds(pl.id, before));
  }

  // Space would start the app's own player over the mix (the host's shortcut): not on this page.
  window.addEventListener('keydown', e => { if (e.code === 'Space' && !/^(INPUT|SELECT|TEXTAREA)$/.test(e.target.tagName)) { e.preventDefault(); e.stopImmediatePropagation(); } }, true);

  // ---- start ----
  S.ready.then(async () => {
    if (phone()) st.sideOpen = false;  // the playlist list folds away on a phone; the bar above the browser opens it
    if (P.src.startsWith('pl:') && !curPl()) P.src = 'all';
    if (P.src.startsWith('rb:') && !curPl()) P.src = 'all';
    if (curPl() && B.sort !== 'order') B.sort = 'order';
    renderSide(); buildList();
    H.on('playlists', () => { if (P.src !== 'all' && P.src !== 'liked' && !curPl()) P.src = 'all'; renderSide(); buildList(); });
    H.on('likes', () => { renderSide(); if (P.src === 'liked') buildList(); });
    poll();
    requestAnimationFrame(frame);
    try { B.genres = await call('/api/perform/genres'); buildList(); } catch (e) {}
  });
})();
