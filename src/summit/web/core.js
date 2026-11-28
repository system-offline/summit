// Summit host (index.html): library data, player, shared state (space / colour / search), API calls,
// global shortcuts and the help layer. Mode pages run in iframes and reach this as window.parent.Summit.
(function () {
  // The look is Ice Wire (shared.css, the end). LOOKS keeps the shape other code reads (palette for cluster colours,
  // and how maps draw: smooth round stars, no drawn sky). The phone's looks are android/…/ui/Theme.kt.
  const LOOKS = {
    icewire: { label: 'Ice Wire', pixel: false, wind: false,
      palette: ['#2f7bff', '#7cc8ff', '#6fffe0', '#a48bff', '#d8f6ff', '#38b6ff', '#5ce1e6', '#6e8bff',
                '#9fe8ff', '#4f6dff', '#3dffc0', '#c6d8ff', '#00d2ff', '#8ef0ff', '#7a7dff', '#b8f2ff'] },
  };
  const look = 'icewire';
  const PALETTE = LOOKS[look].palette.slice();  // cluster data only; swapped in place when the look changes
  const UI = { focus: '#ffffff', selected: '#ffd84d', confirmed: '#3dffb0', suggested: '#8b8fa4', untagged: '#2a3344', danger: '#ff4d8d' };

  const H = {
    PALETTE, UI, LOOKS, look, data: null, space: 'combined', color: 'cluster', results: null, help: false, mode: 'map',
    listeners: {},
    on(ev, fn) { (this.listeners[ev] = this.listeners[ev] || []).push(fn); },
    off(ev, fn) { this.listeners[ev] = (this.listeners[ev] || []).filter(f => f !== fn); },
    emit(ev, ...a) { (this.listeners[ev] || []).forEach(fn => { try { fn(...a); } catch (e) { /* listener from a reloaded frame */ } }); },
  };
  try { H.space = localStorage.getItem('summit.space') || 'combined'; H.help = !!localStorage.getItem('summit.help'); } catch (e) {}
  // Map labels: genres (families) and subgenres (sub-clusters) toggle independently. Both on = follow zoom.
  H.labelShow = { fam: true, sub: true };
  try { Object.assign(H.labelShow, JSON.parse(localStorage.getItem('summit.labels') || '{}')); } catch (e) {}
  // Map in 3D (the galaxy view): every map follows it.
  try { H.view3d = localStorage.getItem('summit.3d') === '1'; } catch (e) {}
  H.set3D = on => { H.view3d = on; try { localStorage.setItem('summit.3d', on ? '1' : ''); } catch (e) {} H.emit('3d', on); };
  H.setLabels = show => { H.labelShow = show; try { localStorage.setItem('summit.labels', JSON.stringify(show)); } catch (e) {} H.emit('labels', show); };

  const api = async (path, method = 'GET', body) => {
    const r = await fetch(path, { method, headers: body ? { 'Content-Type': 'application/json' } : {}, body: body ? JSON.stringify(body) : undefined });
    if (r.status === 409) { const e = new Error('conflict'); e.conflict = await r.json(); throw e; }
    if (!r.ok) throw new Error(`${method} ${path}: ${r.status}`);
    return r.json();
  };
  H.api = api;
  // Opened from another machine (the Windows app, a browser over Tailscale): play the phone's streams, since only
  // WebKit plays AIFF/ALAC, and log plays as that client.
  H.remote = !['127.0.0.1', 'localhost', '[::1]'].includes(location.hostname);
  H.client = H.remote ? 'web' : 'desktop';

  H.ready = api('/api/library').then(d => {
    d.byId = {};
    d.tracks.forEach((t, i) => {
      t.i = i; d.byId[t.id] = i;
      Object.defineProperty(t, 'cluster', { get() { const s = d.spaces[H.space]; return s ? s.c[i] : 0; } });
      Object.defineProperty(t, 'family', { get() { const s = d.spaces[H.space]; return s ? s.f[i] : 0; } });
    });
    let stored = null; try { stored = localStorage.getItem('summit.space'); } catch (e) {}
    H.space = d.spaces[stored] ? stored : d.spaces[d.defaultSpace] ? d.defaultSpace : (Object.keys(d.spaces)[0] || 'combined');
    H.data = d;
    return d;
  });

  // ---- shared state ----
  H.setSpace = s => { H.space = s; shades = null; try { localStorage.setItem('summit.space', s); } catch (e) {} H.emit('space', s); };
  H.setColor = m => { H.color = m; H.emit('color', m); };
  // Two levels: families (density gaps in the embedding) › sub-clusters (structure inside a family).
  H.clusters = () => (H.data.clusters[H.space] || []);
  H.families = () => (H.data.families[H.space] || []);
  H.familyOf = c => (H.clusters()[c] || {}).family ?? 0;
  H.isSplit = f => H.clusters().filter(c => c.family === f).length > 1;
  H.familyName = f => (H.families()[f] || {}).label || `Family ${f + 1}`;
  H.leafName = c => (H.clusters()[c] || {}).label || `Group ${c + 1}`;
  H.clusterName = c => { const f = H.familyOf(c); return H.isSplit(f) ? `${H.familyName(f)} › ${H.leafName(c)}` : H.familyName(f); };
  // Colour: every sub-cluster gets its own hue (siblings never share one, so a family's internal regions are visible);
  // a family's label uses the colour of its largest sub-cluster. Unsplit families are a single colour.
  let shades = null;
  const palette = () => {
    if (!shades) {
      shades = { leaf: {}, family: {} };
      const leaves = [...H.clusters()].sort((a, b) => a.family - b.family || a.id - b.id);
      leaves.forEach((cl, k) => {
        shades.leaf[cl.id] = PALETTE[k % PALETTE.length];
        if (!(cl.family in shades.family)) shades.family[cl.family] = shades.leaf[cl.id];  // ids are largest-first
      });
    }
    return shades;
  };
  H.leafColor = c => palette().leaf[c] || PALETTE[0];
  H.lookStyle = () => ({ pixel: false, wind: false, fx: 0 });
  H.applyLook = doc => { if (doc && doc.documentElement) doc.documentElement.dataset.look = look; };
  H.applyLook(document);
  H.familyHue = f => PALETTE[f % PALETTE.length];  // "Family" colour mode: one distinct colour per family
  H.familyColor = f => palette().family[f] || PALETTE[0];

  // ---- queries ----
  // Search options (the ⚙ by the search box): how many results, and whether names, sound or both count.
  H.searchOpts = { n: 60, mode: 'both' };
  try { Object.assign(H.searchOpts, JSON.parse(localStorage.getItem('summit.search') || '{}')); } catch (e) {}
  H.setSearchOpts = o => {
    Object.assign(H.searchOpts, o);
    try { localStorage.setItem('summit.search', JSON.stringify(H.searchOpts)); } catch (e) {}
    if (H.query) H.search(H.query);  // re-run what's on show with the new options
  };
  let searchSeq = 0;
  H.search = async q => {
    const seq = ++searchSeq;
    H.query = q.trim();
    if (!q.trim()) { H.results = null; H.emit('search', null, ''); return null; }
    const { n, mode } = H.searchOpts;
    const res = await api(`/api/search?q=${encodeURIComponent(q)}&n=${n}&mode=${mode}`);
    if (seq !== searchSeq) return null;
    H.results = res.map(r => r.i);
    H.emit('search', H.results, q);
    return res;
  };
  // How many "Sounds like" tracks the Track panel lists (its picker), remembered in this browser.
  H.similarN = 10;
  try { H.similarN = +localStorage.getItem('summit.similarN') || 10; } catch (e) {}
  H.setSimilarN = n => { H.similarN = n; try { localStorage.setItem('summit.similarN', n); } catch (e) {} };
  H.find = q => api(`/api/search?q=${encodeURIComponent(q)}&n=25`);
  const nbCache = {};
  H.clearNeighbors = () => { for (const k in nbCache) delete nbCache[k]; };  // after a retrain: similar tracks follow your teaching
  H.neighbors = async (i, k = 10) => {
    const key = `${H.space}:${i}:${k}`;
    return nbCache[key] || (nbCache[key] = api(`/api/neighbors?i=${i}&k=${k}&space=${H.space}`));
  };

  // ---- mutations ----
  H.setTag = async (idxs, tag, status) => {
    const d = H.data, res = await api('/api/tags', 'POST', { ids: idxs.map(i => d.tracks[i].id), tag, status });
    idxs.forEach(i => {
      const t = d.tracks[i];
      t.confirmed = t.confirmed.filter(g => g !== tag); t.rejected = t.rejected.filter(g => g !== tag);
      if (status === 'confirmed') t.confirmed.push(tag);
      if (status === 'rejected') t.rejected.push(tag);
    });
    d.scores[tag] = res.scores;
    H.emit('tags', tag);
    return res;
  };
  H.newVibe = async (name, idxs) => {
    const d = H.data, res = await api('/api/vibes', 'POST', { name, ids: idxs.map(i => d.tracks[i].id) });
    if (!d.tags.find(t => t.name === res.tag)) d.tags.push({ name: res.tag, category: 'Vibe' });
    idxs.forEach(i => { const t = d.tracks[i]; if (!t.confirmed.includes(res.tag)) t.confirmed.push(res.tag); });
    d.scores[res.tag] = res.scores;
    H.emit('tags', res.tag);
    return res;
  };
  H.renameCluster = async (c, label) => {
    await api('/api/clusters', 'POST', { space: H.space, cluster: c, label, level: 'cluster' });
    H.data.clusters[H.space][c].label = label;
    H.emit('clusters');
  };
  H.renameFamily = async (f, label) => {
    await api('/api/clusters', 'POST', { space: H.space, cluster: f, label, level: 'family' });
    H.data.families[H.space][f].label = label;
    H.emit('clusters');
  };
  H.createPlaylist = async (name, idxs, kind = 'playlist', data = null, folder = null) => {
    const ids = idxs.map(i => H.data.tracks[i].id), res = await api('/api/playlists', 'POST', { name, ids, kind, data, folder: folder || 0 });
    H.data.playlists.push({ id: res.id, name, kind, data, ids, version: res.version, folder });
    H.emit('playlists');
    return res;
  };
  H.deletePlaylist = async id => {
    await api(`/api/playlists/${id}`, 'DELETE');
    H.data.playlists = H.data.playlists.filter(p => p.id !== id);
    H.emit('playlists');
  };
  // Track ids, not indexes: a playlist can hold tracks that aren't on the map right now, and those must survive edits.
  // Every write names the version it was based on. If the phone changed the playlist meanwhile, the server refuses
  // (409) and sends the current one: edits (add / remove) are re-applied to it; a whole new order is dropped instead.
  const adopt = p => { const i = H.data.playlists.findIndex(x => x.id === p.id); if (i >= 0) H.data.playlists[i] = p; else H.data.playlists.push(p); };
  async function put(pid, body, edit) {
    const p = H.data.playlists.find(p => p.id === pid);
    try { adopt(await api(`/api/playlists/${pid}`, 'PUT', { ...body, base: p.version })); }
    catch (e) {
      if (!e.conflict) throw e;
      adopt(e.conflict.playlist);
      if (edit) adopt(await api(`/api/playlists/${pid}`, 'PUT', { ids: edit(e.conflict.playlist.ids), base: e.conflict.playlist.version }));
      else H.toast(H.t('plChangedElsewhere'));
    }
    H.emit('playlists');
  }
  H.setPlaylistIds = (pid, ids) => put(pid, { ids });
  H.editPlaylist = (pid, edit) => put(pid, { ids: edit(H.data.playlists.find(p => p.id === pid).ids) }, edit);
  H.renamePlaylist = (pid, name) => put(pid, { name });
  H.movePlaylist = (pid, folder) => put(pid, { folder: folder || 0 });
  // Folders of playlists, nestable; the rekordbox export mirrors them. Deleting one moves its contents up a level.
  const sortFolders = () => H.data.folders.sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: 'base' }));
  H.createFolder = async (name, parent = null) => {
    const f = await api('/api/folders', 'POST', { name, parent: parent || 0 });
    H.data.folders.push(f); sortFolders(); H.emit('playlists');
    return f;
  };
  const putFolder = async (fid, body) => {
    const f = await api(`/api/folders/${fid}`, 'PUT', body);
    H.data.folders = H.data.folders.map(x => (x.id === fid ? f : x)); sortFolders(); H.emit('playlists');
  };
  H.renameFolder = (fid, name) => putFolder(fid, { name });
  H.moveFolder = (fid, parent) => putFolder(fid, { parent: parent || 0 });
  H.deleteFolder = async fid => {
    await api(`/api/folders/${fid}`, 'DELETE');
    [H.data.playlists, H.data.folders] = await Promise.all([api('/api/playlists'), api('/api/folders')]);
    H.emit('playlists');
  };
  H.addToPlaylist = async (pid, idxs) => {
    const p = H.data.playlists.find(p => p.id === pid), have = new Set(p.ids);
    const add = [...new Set(idxs.map(i => H.data.tracks[i].id))].filter(id => !have.has(id));
    if (add.length) await H.editPlaylist(pid, ids => [...ids, ...add.filter(id => !ids.includes(id))]);
    return add.length;
  };
  H.removeFromPlaylist = (pid, id) => H.editPlaylist(pid, ids => ids.filter(x => x !== id));
  // Pick up edits made on the phone when the window comes back into view.
  async function syncPlaylists() {
    if (!H.data || document.hidden) return;
    try {
      const [fresh, folders] = await Promise.all([api('/api/playlists'), api('/api/folders')]), sig = ps => ps.map(p => `${p.id}:${p.version}`).join();
      const fsig = fs => JSON.stringify([...fs].sort((a, b) => a.id - b.id));
      if (sig(fresh) !== sig(H.data.playlists) || fsig(folders) !== fsig(H.data.folders)) { H.data.playlists = fresh; H.data.folders = folders; H.emit('playlists'); }
    } catch (e) {}
  }
  document.addEventListener('visibilitychange', syncPlaylists);
  window.addEventListener('focus', syncPlaylists);
  setInterval(syncPlaylists, 20000);
  H.playlistTracks = p => p.ids.map(id => H.data.byId[id]).filter(i => i != null);
  // A Summit playlist (numeric id) or a read-only rekordbox one ("rb:<n>", from the collection export).
  H.findPlaylist = id => H.data.playlists.find(p => p.id === id) || (H.data.rbPlaylists || []).find(p => p.id === id) || null;
  // "Gig › Warmup": where a playlist is filed, for lists that show playlists from every folder.
  H.folderPath = fid => {
    const out = [], seen = new Set();
    for (let f = H.data.folders.find(x => x.id === fid); f && !seen.has(f.id); f = H.data.folders.find(x => x.id === f.parent)) { seen.add(f.id); out.unshift(f.name); }
    return out.join(' › ');
  };
  H.playlistLabel = p => { const path = p.folder ? H.folderPath(p.folder) : ''; return path ? `${path} › ${p.name}` : p.name; };
  // "Add to playlist" menu, drawn in whichever document the button lives in (the host or a mode frame).
  // Old saved flows (kind 'flow') aren't offered here.
  H.playlistMenu = (anchor, idxs) => {
    const doc = anchor.ownerDocument, old = doc.getElementById('plmenu');
    if (old) { old.close(); if (old.anchor === anchor) return; }
    if (!idxs.length) return;
    const ids = idxs.map(i => H.data.tracks[i].id), pls = H.data.playlists.filter(p => p.kind === 'playlist');
    const m = doc.createElement('div');
    m.id = 'plmenu'; m.className = 'menu'; m.anchor = anchor;
    m.innerHTML = `<div class="mhead">${H.t('addToN', { n: idxs.length })}</div>` + pls.map(p => {
      const has = ids.every(id => p.ids.includes(id));
      return `<button data-pl="${p.id}" class="${has ? 'has' : ''}"><span class="grow">${has ? '✓ ' : ''}${H.esc(H.playlistLabel(p))}</span><span class="muted small">${p.ids.length}</span></button>`;
    }).join('') + `<button data-pl="new" class="new">${H.t('newPlaylistDots')}</button>`;
    doc.body.appendChild(m);
    const r = anchor.getBoundingClientRect(), w = doc.defaultView;
    m.style.left = Math.max(8, Math.min(r.left, w.innerWidth - m.offsetWidth - 8)) + 'px';
    m.style.top = (r.bottom + 6 + m.offsetHeight < w.innerHeight ? r.bottom + 6 : Math.max(8, r.top - 6 - m.offsetHeight)) + 'px';
    const outside = e => { if (!m.contains(e.target) && !anchor.contains(e.target)) m.close(); };
    const esc = e => { if (e.key === 'Escape') { e.stopPropagation(); m.close(); } };
    const elsewhere = d => { if (d !== doc) m.close(); };  // a click in another frame never reaches this document
    m.close = () => { m.remove(); doc.removeEventListener('mousedown', outside, true); doc.removeEventListener('keydown', esc, true); H.off('mousedown', elsewhere); };
    doc.addEventListener('mousedown', outside, true); doc.addEventListener('keydown', esc, true); H.on('mousedown', elsewhere);
    m.onclick = async e => {
      const b = e.target.closest('[data-pl]'); if (!b) return;
      m.close();
      try {
        if (b.dataset.pl === 'new') {
          const n = w.prompt(H.t('playlistName'), H.t('newPlaylist'));
          if (n) { await H.createPlaylist(n, idxs); H.toast(H.t('saved', { x: n })); }
          return;
        }
        const p = pls.find(p => p.id === +b.dataset.pl), k = await H.addToPlaylist(p.id, idxs);
        H.toast(k ? H.t('addedTo', { n: k, x: p.name }) : H.t('alreadyIn', { x: p.name }));
      } catch (err) { H.toast(err.message); }
    };
  };

  // Pick a playlist to work with (Tree's ＋ before one is chosen): resolves to its id, a new one's id, or null.
  H.choosePlaylist = (anchor, title) => new Promise(resolve => {
    const doc = anchor.ownerDocument, w = doc.defaultView, old = doc.getElementById('plmenu');
    if (old) old.close();
    const pls = H.data.playlists.filter(p => p.kind === 'playlist');
    const m = doc.createElement('div');
    m.id = 'plmenu'; m.className = 'menu';
    m.innerHTML = `<div class="mhead">${H.esc(title || H.t('choosePl'))}</div>` + pls.map(p =>
      `<button data-pl="${p.id}"><span class="grow">${H.esc(H.playlistLabel(p))}</span><span class="muted small">${p.ids.length}</span></button>`).join('')
      + `<button data-pl="new" class="new">${H.t('newPlaylistDots')}</button>`;
    doc.body.appendChild(m);
    const r = anchor.getBoundingClientRect();
    m.style.left = Math.max(8, Math.min(r.left, w.innerWidth - m.offsetWidth - 8)) + 'px';
    m.style.top = (r.bottom + 6 + m.offsetHeight < w.innerHeight ? r.bottom + 6 : Math.max(8, r.top - 6 - m.offsetHeight)) + 'px';
    let done = false;
    const finish = v => { if (!done) { done = true; resolve(v); } };
    const outside = e => { if (!m.contains(e.target)) m.close(); };
    const esc = e => { if (e.key === 'Escape') { e.stopPropagation(); m.close(); } };
    const elsewhere = d => { if (d !== doc) m.close(); };
    m.close = () => { m.remove(); doc.removeEventListener('mousedown', outside, true); doc.removeEventListener('keydown', esc, true); H.off('mousedown', elsewhere); finish(null); };
    doc.addEventListener('mousedown', outside, true); doc.addEventListener('keydown', esc, true); H.on('mousedown', elsewhere);
    m.onclick = async e => {
      const b = e.target.closest('[data-pl]'); if (!b) return;
      done = true; m.close();
      if (b.dataset.pl !== 'new') { resolve(+b.dataset.pl); return; }
      const n = w.prompt(H.t('playlistName'), H.t('newPlaylist'));
      if (!n) { resolve(null); return; }
      try { resolve((await H.createPlaylist(n, [])).id); } catch (err) { H.toast(err.message); resolve(null); }
    };
  });

  // ---- multi-select in track tables ----
  // ⌘/Ctrl-click toggles a row, Shift-click extends from the last one, ⌘/Ctrl-A selects every row, Esc clears; a plain
  // click still plays (and drops the selection). While anything is selected a bar offers Add to playlist, plus whatever
  // the page adds (e.g. Remove). order() is the table's track indices in display order, including rows not drawn yet,
  // so ranges and select-all cover long lazily-drawn lists; selected tracks that leave the table are dropped.
  H.rowSelect = (root, { order, actions = () => [] }) => {
    const doc = root.ownerDocument, sel = new Set();
    let anchor = null;
    const bar = doc.createElement('div');
    bar.className = 'selbar'; bar.hidden = true; doc.body.appendChild(bar);
    const picked = () => order().filter(j => sel.has(j));
    const paint = () => {
      const live = new Set(order());
      for (const j of [...sel]) if (!live.has(j)) sel.delete(j);
      root.querySelectorAll('tr[data-i]').forEach(r => r.classList.toggle('selected', sel.has(+r.dataset.i)));
      bar.hidden = !sel.size;
      doc.body.classList.toggle('has-sel', sel.size > 0);  // room to scroll the last rows out from under the bar
      if (!sel.size) { anchor = null; return; }
      const extra = actions();
      bar.innerHTML = `<b>${H.t('nSelected', { n: sel.size })}</b><button class="primary small" data-sa="addpl">${H.t('addToPl')}</button>`
        + extra.map((a, k) => `<button class="small${a.danger ? ' danger' : ''}" data-sa="${k}">${H.esc(a.label)}</button>`).join('')
        + `<button class="small ghost" data-sa="clear" title="Esc">${H.t('clearSel')}</button>`;
      bar.extra = extra;
    };
    const clear = () => { sel.clear(); paint(); };
    root.addEventListener('mousedown', e => { if (e.shiftKey && e.target.closest('tr[data-i]')) e.preventDefault(); });  // no text highlight
    root.addEventListener('click', e => {
      const r = e.target.closest('tr[data-i]');
      if (!r || e.target.closest('button, a, input')) return;
      const j = +r.dataset.i;
      if (e.shiftKey && anchor != null) {
        const o = order(), a = o.indexOf(anchor), b = o.indexOf(j);
        if (a < 0 || b < 0) return;
        if (!(e.metaKey || e.ctrlKey)) sel.clear();
        o.slice(Math.min(a, b), Math.max(a, b) + 1).forEach(x => sel.add(x));
      } else if (e.metaKey || e.ctrlKey || e.shiftKey) {
        sel.has(j) ? sel.delete(j) : sel.add(j); anchor = j;
      } else { if (sel.size) clear(); return; }  // a plain click plays, as before
      e.stopImmediatePropagation(); e.preventDefault(); paint();
    }, true);
    doc.addEventListener('keydown', e => {
      if (e.target.closest && e.target.closest('input, select, textarea, [contenteditable]')) return;
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'a' && root.querySelector('tr[data-i]')) {
        e.preventDefault(); order().forEach(j => sel.add(j)); paint();
      } else if (e.key === 'Escape' && sel.size) clear();
    });
    bar.addEventListener('click', async e => {
      const b = e.target.closest('[data-sa]'); if (!b) return;
      const s = b.dataset.sa, idxs = picked();
      if (s === 'clear') return clear();
      if (s === 'addpl') return H.playlistMenu(b, idxs);
      try { await bar.extra[+s].run(idxs); clear(); } catch (err) { H.toast(err.message); }
    });
    new MutationObserver(paint).observe(root, { childList: true, subtree: true });  // re-renders and lazily added rows
    const api = { has: j => sel.has(j), size: () => sel.size, picked, clear, paint };
    doc._summitSel = api;  // the right-click menu acts on the whole selection when you right-click inside it
    return api;
  };

  // ---- library updates: files not on the map yet, and the `summit update` run that adds them ----
  H.pending = () => api('/api/pending');
  H.update = { state: () => api('/api/update'), start: () => api('/api/update', 'POST'), stop: () => api('/api/update', 'DELETE') };

  // ---- navigation: Back / Forward across modes and what each mode is showing (open track, selection, zoom) ----
  // Mode pages register a view {save, load} once ready; anything that changes what you're looking at calls
  // H.navPush() first, so Back returns to the state before it.
  const views = {}, viewWaits = {}, nav = { back: [], fwd: [], busy: false };
  H.registerView = (mode, v) => { views[mode] = v; (viewWaits[mode] || []).forEach(r => r(v)); delete viewWaits[mode]; };
  const viewOf = mode => (views[mode] ? Promise.resolve(views[mode]) : new Promise(r => (viewWaits[mode] = viewWaits[mode] || []).push(r)));
  const here = () => ({ mode: H.mode, q: H.query || '', state: views[H.mode] ? views[H.mode].save() : null });
  H.navPush = () => {
    if (nav.busy || !H.data) return;
    const loc = here(), top = nav.back[nav.back.length - 1];
    if (!top || JSON.stringify(top) !== JSON.stringify(loc)) { nav.back.push(loc); if (nav.back.length > 100) nav.back.shift(); }
    nav.fwd = [];
    H.emit('nav');
  };
  async function travel(from, to) {
    if (!from.length || nav.busy) return;
    const loc = from.pop();
    to.push(here());
    nav.busy = true;
    try {
      H.setMode(loc.mode);
      H.query = loc.q; H.emit('query', loc.q);
      const v = await viewOf(loc.mode);
      if (loc.state) await v.load(loc.state);
    } finally { nav.busy = false; H.emit('nav'); }
  }
  H.back = () => travel(nav.back, nav.fwd);
  H.forward = () => travel(nav.fwd, nav.back);
  H.canBack = () => nav.back.length > 0;
  H.canForward = () => nav.fwd.length > 0;
  // Go to a track: switch to the map, centre on it and open it. Back returns to wherever you were.
  H.goTo = async i => {
    if (i == null) return;
    H.navPush();
    nav.busy = true;
    try { H.setMode('map'); await (await viewOf('map')).show(i); } finally { nav.busy = false; H.emit('nav'); }
  };
  // Explore similar: start a tree in Tree mode from this track.
  H.explore = async i => {
    if (i == null) return;
    H.navPush();
    nav.busy = true;
    try { H.setMode('tree'); await (await viewOf('tree')).plant(i); } finally { nav.busy = false; H.emit('nav'); }
  };
  // Go to a page and call one of its view's methods there (open a playlist, an artist, a device…). Back returns.
  H.open = async (mode, method, ...args) => {
    H.navPush();
    nav.busy = true;
    try { H.setMode(mode); const v = await viewOf(mode); if (method) await v[method](...args); } finally { nav.busy = false; H.emit('nav'); }
  };
  H.openPlaylist = id => H.open('playlists', 'open', id);
  H.openArtist = name => H.open('library', 'artist', name);
  H.showPlaylistOnMap = id => H.open('map', 'showPlaylist', id);
  H.sendToDevice = id => H.open('sync', 'preselect', id);
  // Play a list from the top, or shuffled (the queue is a shuffled copy; the list itself keeps its order).
  H.playList = (idxs, label, shuffle = false) => {
    if (!idxs.length) return;
    const q = idxs.slice();
    if (shuffle) for (let k = q.length - 1; k > 0; k--) { const j = Math.floor(Math.random() * (k + 1)); [q[k], q[j]] = [q[j], q[k]]; }
    player.play(q[0], { queue: q, label: shuffle ? `${H.t('shuffled')} · ${label}` : label });
  };

  // ---- browsing (Library and Search pages): the phone's artist list, sort orders and song search (android/…/data/Library.kt) ----
  const norm = s => (s || '').toLowerCase().normalize('NFD').replace(/\p{Mn}+/gu, '');
  // "A ft B", "A feat. B", "A & B", "A, B", "A x B", "A vs B" credit each artist (so the artist list is people, not credits).
  const SPLIT = /\s+(?:ft\.?|feat\.?|featuring|vs\.?|x|with)\s+|\s*[,&]\s*|\s+and\s+(?=[A-Z])/i;
  const sortKey = s => norm(s).replace(/^the /, '').trim();
  const letterOf = s => { const c = sortKey(s).charAt(0).toUpperCase(); return c >= 'A' && c <= 'Z' ? c : '#'; };
  let browse = null;
  H.browse = () => {
    if (browse) return browse;
    const T = H.data.tracks, titleN = T.map(t => norm(t.title)), artistN = T.map(t => norm(t.artist)), albumN = T.map(t => norm(t.album));
    const hay = T.map((t, i) => `${titleN[i]} ${artistN[i]} ${albumN[i]}`);
    const m = new Map();
    T.forEach((t, i) => (t.artist || '').split(SPLIT).map(a => a.trim()).filter(Boolean).forEach(a => {
      const k = norm(a); if (!m.has(k)) m.set(k, { name: a, norm: k, tracks: [] }); m.get(k).tracks.push(i);
    }));
    const artists = [...m.values()].map(a => ({ ...a, letter: letterOf(a.name),
      tracks: a.tracks.sort((x, y) => albumN[x].localeCompare(albumN[y]) || titleN[x].localeCompare(titleN[y])) }))
      .sort((a, b) => (a.letter === '#') - (b.letter === '#') || sortKey(a.name).localeCompare(sortKey(b.name)));
    const idx = T.map((_, i) => i), words = q => norm(q).split(/\s+/).filter(Boolean);
    browse = {
      artists,
      artist: name => m.has(norm(name)) ? artists.find(a => a.norm === norm(name)) : null,
      byTitle: idx.slice().sort((a, b) => titleN[a].replace(/^the /, '').localeCompare(titleN[b].replace(/^the /, ''))),
      byAdded: idx.slice().sort((a, b) => (T[b].added || 0) - (T[a].added || 0)),
      byBpm: idx.slice().sort((a, b) => (T[a].bpm ?? 999) - (T[b].bpm ?? 999) || titleN[a].localeCompare(titleN[b])),
      titleLetter: i => letterOf(T[i].title),
      // Every word must appear somewhere in title / artist / album. Title matches rank first, then artist, then album.
      songs(q, limit = 200) {
        const w = words(q); if (!w.length) return [];
        const whole = w.join(' ');
        const rank = i => titleN[i].startsWith(whole) ? 0 : titleN[i].includes(whole) ? 1 : artistN[i].startsWith(whole) ? 2
          : w.every(x => titleN[i].includes(x)) ? 3 : artistN[i].includes(whole) ? 4 : 5;
        return idx.filter(i => w.every(x => hay[i].includes(x))).map(i => [rank(i), i]).sort((a, b) => a[0] - b[0]).slice(0, limit).map(r => r[1]);
      },
      searchArtists(q, limit = 8) {
        const w = words(q); if (!w.length) return [];
        return artists.filter(a => w.every(x => a.norm.includes(x)))
          .sort((a, b) => (!a.norm.startsWith(w[0])) - (!b.norm.startsWith(w[0])) || b.tracks.length - a.tracks.length).slice(0, limit);
      },
    };
    return browse;
  };
  // Double-click selects the word under the cursor; going somewhere shouldn't leave that behind.
  H.dblGoTo = (e, i) => { e.preventDefault(); e.view.getSelection().removeAllRanges(); H.goTo(i); };
  H.exportAll = () => api('/api/export', 'POST');
  // Likes: most recent first. Any heart toggles; every frame updates its hearts on the 'likes' event.
  H.likedList = () => H.data.liked.map(id => H.data.byId[id]).filter(i => i != null);
  H.toggleLike = async i => {
    const d = H.data, t = d.tracks[i];
    t.liked = !t.liked;
    d.liked = t.liked ? [t.id, ...d.liked.filter(x => x !== t.id)] : d.liked.filter(x => x !== t.id);
    H.emit('likes', i);
    try { await api('/api/likes', 'POST', { id: t.id, liked: t.liked }); }
    catch (e) { t.liked = !t.liked; H.emit('likes', i); H.toast(e.message); }
  };
  H.heart = i => `<button class="like${H.data.tracks[i].liked ? ' on' : ''}" data-like="${i}" title="${H.t('like')}">♥</button>`;
  H.suggested = t => {
    const s = H.data.scores;
    return H.data.tags.map(g => g.name).filter(g => s[g] && s[g][t.i] > 0.6 && !t.confirmed.includes(g) && !t.rejected.includes(g)).sort((a, b) => s[b][t.i] - s[a][t.i]);
  };

  // ---- rekordbox: its collection export, for its BPMs and track fields (rekordbox.py) ----
  H.rekordboxImport = async path => {
    const r = await api('/api/rekordbox/import', 'POST', { path: path || null });
    const d = await api('/api/library');  // BPMs and rekordbox status change
    H.data.rekordbox = d.rekordbox;
    H.data.rbPlaylists = d.rbPlaylists || [];
    H.emit('playlists');
    d.tracks.forEach(t => { const j = H.data.byId[t.id]; if (j != null) H.data.tracks[j].bpm = t.bpm; });
    renderPlayer();
    return r;
  };

  // ---- formatting ----
  H.fmtDur = s => { s = Math.max(0, Math.round(s || 0)); const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), r = String(s % 60).padStart(2, '0'); return h ? `${h}:${String(m).padStart(2, '0')}:${r}` : `${m}:${r}`; };
  H.esc = s => String(s ?? '').replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);

  // ---- player: queue follows whatever list a track was started from ----
  const audio = new Audio();
  audio.preload = 'auto';
  const player = {
    queue: [], pos: -1, label: '', current: null,
    play(i, { queue, label, at } = {}) {
      if (queue) { this.queue = queue; this.label = label || ''; }
      this.pos = this.queue.indexOf(i);
      if (this.pos < 0) { this.queue = [i]; this.pos = 0; this.label = label || ''; }
      this.current = i;
      audio.src = `/${H.remote ? 'stream' : 'audio'}/${H.data.tracks[i].id}`;
      if (at) audio.addEventListener('loadedmetadata', () => (audio.currentTime = at), { once: true });
      audio.play().catch(() => {});
      if (H.remote) api('/api/prefetch', 'POST', { ids: this.queue.slice(this.pos + 1, this.pos + 4).map(j => H.data.tracks[j].id) }).catch(() => {});  // transcode ahead, like the phone
      renderPlayer(); H.emit('player', i);
    },
    audition(i) { if (this.current !== i) this.play(i, { queue: [i], label: H.t('audition'), at: H.data.tracks[i].audition }); },
    toggle() { if (this.current == null) return; audio.paused ? audio.play().catch(() => {}) : audio.pause(); },
    next() { if (this.pos < this.queue.length - 1) this.play(this.queue[this.pos + 1]); },
    prev() { if (audio.currentTime > 3 || this.pos <= 0) { audio.currentTime = 0; return; } this.play(this.queue[this.pos - 1]); },
    seek(f) { if (audio.duration) audio.currentTime = audio.duration * f; },
    get playing() { return !audio.paused; },
  };
  H.player = player;
  audio.addEventListener('ended', () => player.next());
  audio.addEventListener('play', () => { renderPlayer(true); H.emit('playstate', true); });
  audio.addEventListener('pause', () => { renderPlayer(true); H.emit('playstate', false); });
  const tick = () => {
    const el = document.getElementById('player'), dur = audio.duration || 0;
    const p = el.querySelector('.prog'), tm = el.querySelector('.ptime');
    if (p) p.style.width = (dur ? (audio.currentTime / dur) * 100 : 0) + '%';
    if (tm && dur) tm.textContent = `${H.fmtDur(audio.currentTime)} / ${H.fmtDur(dur)}`;
  };
  audio.addEventListener('timeupdate', tick);
  // Listening history (Discover): a play counts once 30 s have been heard (half of a shorter track); seeking doesn't add up.
  const heard = { i: null, secs: 0, last: 0, sent: false };
  H.on('player', i => Object.assign(heard, { i, secs: 0, last: audio.currentTime || 0, sent: false }));
  audio.addEventListener('timeupdate', () => {
    const t = audio.currentTime, d = t - heard.last;
    heard.last = t;
    if (audio.paused || heard.i == null || heard.sent || d <= 0 || d > 1.5) return;
    heard.secs += d;
    if (heard.secs >= Math.min(30, (audio.duration || 60) / 2)) {
      heard.sent = true;
      api('/api/plays', 'POST', { id: H.data.tracks[heard.i].id, client: H.client, secs: heard.secs }).catch(() => {});
    }
  });
  if ('mediaSession' in navigator) {
    try {
      for (const [a, f] of [['play', 'toggle'], ['pause', 'toggle'], ['nexttrack', 'next'], ['previoustrack', 'prev']]) navigator.mediaSession.setActionHandler(a, () => player[f]());
    } catch (e) {}
  }

  function renderPlayer(stateOnly) {
    const el = document.getElementById('player');
    el.classList.toggle('is-playing', !audio.paused);
    const btn = el.querySelector('[data-p="toggle"]');
    if (stateOnly && btn) { btn.textContent = audio.paused ? '▶' : '❚❚'; return; }
    const i = player.current;
    if (i == null) {
      el.innerHTML = `<div class="ptransport"><button disabled>⏮</button><button disabled class="pplay">▶</button><button disabled>⏭</button></div><span class="hint">${H.t('clickToPlay')}</span>`;
      return;
    }
    const t = H.data.tracks[i], col = H.leafColor(t.cluster);
    el.innerHTML = `<div class="ptransport">
        <button data-p="prev" title="${H.t('prev')}">⏮</button>
        <button data-p="toggle" class="pplay" title="${H.t('playPause')}">${audio.paused ? '▶' : '❚❚'}</button>
        <button data-p="next" title="${H.t('next')}" ${player.pos >= player.queue.length - 1 ? 'disabled' : ''}>⏭</button></div>
      <span class="eq"><i></i><i></i><i></i><i></i></span>
      ${H.heart(i)}<button class="addpl" data-p="addpl" title="${H.t('addToPl')}">＋</button>
      <span class="part" style="--c:${col};background-image:url(/art/${t.id}?s=${LOOKS[H.look].pixel ? 21 : 96})"></span>
      <div class="pmeta" data-track="${i}" title="${H.t('goToTip')}"><b>${H.esc(t.title)}</b><span>${H.esc(t.artist)}</span></div>
      <span class="pfacts">${t.bpm ?? '—'} <small>BPM</small> · ${t.key ?? '—'} · ${H.esc((t.ext || '').toUpperCase())}</span>
      <div class="wave" data-p="seek" title="${H.t('seek')}"><div class="prog"></div></div>
      <span class="ptime">0:00 / ${H.fmtDur(t.dur)}</span>
      <span class="pqueue">${H.esc(player.label || H.t('queue'))}<br><span class="n">${player.pos + 1} / ${player.queue.length}</span></span>`;
    tick();  // a redraw keeps the position while paused
  }
  H.renderPlayer = renderPlayer;
  // Hearts anywhere (host or frames call this in the capture phase so row click handlers don't also fire).
  H.likeClick = e => {
    const b = e.target.closest('[data-like]'); if (!b) return false;
    e.stopPropagation(); e.preventDefault(); H.toggleLike(+b.dataset.like); return true;
  };
  document.addEventListener('click', e => H.likeClick(e), true);
  H.on('likes', i => document.querySelectorAll(`[data-like="${i}"]`).forEach(b => b.classList.toggle('on', H.data.tracks[i].liked)));
  document.addEventListener('click', e => {
    const b = e.target.closest('#player [data-p]'); if (!b || b.disabled) return;
    if (b.dataset.p === 'seek') { const r = b.getBoundingClientRect(); player.seek((e.clientX - r.left) / r.width); }
    else if (b.dataset.p === 'addpl') H.playlistMenu(b, [player.current]);
    else player[b.dataset.p]();
  });
  document.addEventListener('dblclick', e => { if (e.target.closest('#player .pmeta')) H.dblGoTo(e, player.current); });

  // ---- track menu: ctrl-click (or right-click) any song anywhere: similar songs, add to playlist, … ----
  // A song is anything carrying its index in data-i (list rows, cards) or data-track, or the dot under the cursor on a
  // map (map.js keeps it as the map element's _hover). On a map only ctrl-click counts: right-drag rotates in 3D.
  H.trackAt = e => {
    const el = e.target.closest && e.target.closest('[data-track], [data-i]');
    if (el) {
      const v = el.dataset.track ?? el.dataset.i, i = Number(v);
      if (v !== '' && Number.isInteger(i) && H.data.tracks[i]) return i;
    }
    for (let n = e.target; n; n = n.parentNode) if (n._g) return e.ctrlKey ? n._hover ?? null : null;
    return null;
  };
  H.trackMenu = e => {
    if (!H.data) return;
    const i = H.trackAt(e); if (i == null) return;
    e.preventDefault();
    const doc = e.target.ownerDocument, w = doc.defaultView, t = H.data.tracks[i], x = e.clientX, y = e.clientY;
    const old = doc.getElementById('trackmenu'); if (old) old.close();
    const m = doc.createElement('div');
    m.id = 'trackmenu'; m.className = 'menu';
    m.innerHTML = `<div class="mhead"><b style="color:var(--text);font-weight:600">${H.esc(t.title)}</b> · ${H.esc(t.artist)}</div>`
      + [['info', 'ctx.info'], ['similar', 'ctx.similar'], ['addpl', 'ctx.addpl'], ['play', 'ctx.play'], ['map', 'ctx.map'], ['tree', 'ctx.tree']]
        .map(([a, k]) => `<button data-ctx="${a}"><span class="grow">${H.t(k)}</span></button>`).join('');
    doc.body.appendChild(m);
    m.style.left = Math.max(8, Math.min(x, w.innerWidth - m.offsetWidth - 8)) + 'px';
    m.style.top = (y + m.offsetHeight + 8 < w.innerHeight ? y : Math.max(8, y - m.offsetHeight)) + 'px';
    const outside = ev => { if (!m.contains(ev.target)) m.close(); };
    const esc = ev => { if (ev.key === 'Escape') { ev.stopPropagation(); m.close(); } };
    const elsewhere = d => { if (d !== doc) m.close(); };
    m.close = () => { m.remove(); doc.removeEventListener('mousedown', outside, true); doc.removeEventListener('keydown', esc, true); H.off('mousedown', elsewhere); };
    doc.addEventListener('mousedown', outside, true); doc.addEventListener('keydown', esc, true); H.on('mousedown', elsewhere);
    m.onclick = ev => {
      const b = ev.target.closest('[data-ctx]'); if (!b) return;
      m.close();
      const a = b.dataset.ctx;
      if (a === 'info') H.trackInfo(i);
      if (a === 'similar') H.open('search', 'similar', i);
      if (a === 'addpl') {
        const s = doc._summitSel, group = s && s.has(i) && s.size() > 1 ? s.picked() : [i];
        H.playlistMenu({ ownerDocument: doc, getBoundingClientRect: () => ({ left: x, right: x, top: y, bottom: y }), contains: () => false }, group);
      }
      if (a === 'play') player.play(i);
      if (a === 'map') H.goTo(i);
      if (a === 'tree') H.explore(i);
    };
  };
  document.addEventListener('contextmenu', e => H.trackMenu(e));

  // ---- Track info: where a track's tags came from (file / MusicBrainz / Discogs / Last.fm / audio), its other versions, how they add up, what goes to
  // rekordbox, and its loudness. A dialog in the host window: Esc, a click outside, or × closes it.
  H.trackInfo = async i => {
    const t = H.data.tracks[i]; if (!t) return;
    let dlg = document.getElementById('trackInfo');
    if (!dlg) {
      dlg = document.createElement('dialog'); dlg.id = 'trackInfo';
      document.body.appendChild(dlg);
      dlg.addEventListener('click', e => { if (e.target === dlg) dlg.close(); });  // the backdrop
    }
    dlg.dataset.i = i;
    dlg.innerHTML = `<div class="ti-head"><div><h2>${H.esc(t.title)}</h2><div class="muted">${H.esc(t.artist)}</div></div>
      <button class="ghost ti-x" title="${H.esc(H.t('close'))}">×</button></div><div class="ti-body"><p class="hint">…</p></div>`;
    dlg.querySelector('.ti-x').onclick = () => dlg.close();
    if (!dlg.open) dlg.showModal();
    try { renderInfo(dlg, i, await api(`/api/tags/why?i=${i}`)); }
    catch (e) { dlg.querySelector('.ti-body').innerHTML = `<p class="hint errmsg">${H.esc(e.message)}</p>`; }
  };
  const SRC_NAME = { file: 'File tags', musicbrainz: 'MusicBrainz', discogs: 'Discogs', lastfm: 'Last.fm', audio: 'Audio model', rule: 'Rules' };
  const db1 = x => (x > 0 ? '+' : x < 0 ? '−' : '±') + Math.abs(x).toFixed(1);
  function renderInfo(dlg, i, d) {
    const E = H.esc, tk = d.track || {}, body = dlg.querySelector('.ti-body');
    const meta = [tk.album, tk.year, (tk.format || '').toUpperCase()].filter(Boolean).map(E).join(' · ');
    // Tags, by axis, with who decided each
    const byCat = {};
    for (const m of d.marks) (byCat[m.cat] = byCat[m.cat] || []).push(m);
    const who = m => m.status === 'rejected' ? H.t('ti.rejected') : H.t('src.' + m.source);
    const tags = Object.keys(byCat).length ? Object.entries(byCat).map(([c, ms]) => `<div class="ti-row"><span class="ti-k">${E(H.t('cat.' + c))}</span><span>${
      ms.map(m => `<span class="chip${m.status === 'rejected' ? ' sugg' : ''}" title="${E(who(m))}"><i style="--c:${m.status === 'rejected' ? 'var(--faint)' : m.source === 'user' ? 'var(--yellow)' : 'var(--green)'}"></i>${E(m.tag)}<span class="score">${E(who(m))}</span></span>`).join('')}</span></div>`).join('')
      : `<p class="hint">${H.t('ti.noTags')}</p>`;
    // Sources
    const reject = (src, data) => data && (data.results || data.tags || data.recording || data.original) ? `<button class="small ${data.rejected ? '' : 'ghost'}" data-reject="${src}" data-on="${data.rejected ? 0 : 1}">${H.t(data.rejected ? 'ti.unreject' : 'ti.reject')}</button>` : '';
    const matchTag = data => !data ? `<span class="pill">${H.t('ti.notLooked')}</span>` : data.rejected ? `<span class="pill errmsg">${H.t('ti.wrong')}</span>`
      : `<span class="pill">${H.t('match.' + (data.match || 'none'))}</span>`;
    const q = d.query, asked = data => data && data.query ? `<div class="small muted">${H.t('ti.searched', { q: E(data.query.filter(Boolean).join(' · ')) })}</div>` : '';
    const fileSrc = `<div class="ti-src"><div class="ti-sh"><b>${SRC_NAME.file}</b></div>
      <div class="small">${d.file.genre ? `${H.t('ti.genreTag')} “${E(d.file.genre)}” → ${d.file.maps === 'unmapped' ? `<span class="muted">${H.t('ti.unmapped')}</span>` : d.file.maps == null ? `<span class="muted">${H.t('ti.ignored')}</span>` : E(typeof d.file.maps === 'object' ? Object.keys(d.file.maps).join(', ') : d.file.maps)}` : `<span class="muted">${H.t('ti.noGenreTag')}</span>`}
      ${tk.year ? ` · ${H.t('ti.year')} ${E(tk.year)}` : ''}</div><div class="small muted">${E(tk.file || '')}</div></div>`;
    // MusicBrainz: the recording, what it was made from, its credits
    const mb = d.musicbrainz, mbOn = (kind, id, text) => `<a class="small" href="https://musicbrainz.org/${kind}/${encodeURIComponent(id)}" target="_blank" rel="noopener">${text}</a>`;
    const mbRec = (r, key) => `<div class="ti-rel"><div class="grow"><div><span class="muted small">${H.t(key)}</span> ${E(r.title || '')} <span class="muted">· ${E(r.artist || '')}</span></div>
        <div class="small muted">${[r.first ? H.t('mb.first', { d: E(key !== 'mb.version' && mb.first && mb.first < r.first ? mb.first : r.first) }) : '', E(r.note || '')].filter(Boolean).join(' · ')}</div>
        ${r.genres && r.genres.length ? `<div class="small">${r.genres.map(g => E(g[0])).join(' · ')}</div>` : ''}${mbOn('recording', r.id, H.t('mb.open'))}</div></div>`;
    const mbCred = mb && mb.recording ? mb.recording.people.filter(x => ['vocal', 'instrument', 'remixer', 'producer'].includes(x.type)).slice(0, 10)
      .map(x => `<span class="chip sugg">${E(x.name)}<span class="score">${E([...x.attrs].join(', ') || x.type)}</span></span>`).join('') : '';
    const mbArt = mb && mb.match === 'exact' && mb.recording && !mb.recording.genres.length && !mb.recording.groups.length ? (mb.recording.artists[0] || {}).genres : null;
    const mbSrc = `<div class="ti-src${mb && mb.rejected ? ' off' : ''}"><div class="ti-sh"><b>MusicBrainz</b> ${matchTag(mb)}${mb && mb.how === 'isrc' ? `<span class="pill">ISRC ${E(mb.isrc)}</span>` : ''}<span class="grow"></span>${reject('musicbrainz', mb)}</div>${asked(mb)}
      ${mb && mb.recording ? mbRec(mb.recording, mb.kind === 'original' ? 'mb.rec' : 'mb.version') : ''}
      ${mb && mb.songs && mb.songs.length ? mb.songs.map(s => mbRec(s, 'mb.song')).join('') : mb && mb.original ? mbRec(mb.original, 'mb.orig') : ''}
      ${mbCred ? `<div>${mbCred}</div>` : ''}${mbArt && mbArt.length ? `<p class="hint">${H.t('mb.artistGenres', { g: E(mbArt.slice(0, 5).map(g => g[0]).join(', ')) })}</p>` : ''}
      ${mb && !mb.recording && !mb.original ? `<p class="hint">${H.t(mb.skipped ? 'mb.skipped' : 'ti.nothing')}</p>` : ''}</div>`;
    // Versions: in your library, then on MusicBrainz
    const mine = (d.versions || []).map(v => [v, H.data.byId[v.id]]).filter(([, k]) => k != null);
    const vMine = mine.length ? `<div class="tlist">${mine.map(([v, k]) => `<div class="trow" data-ver="${k}" data-track="${k}"><button class="small ghost" data-vplay="${k}" title="${E(H.t('play'))}">▶</button><span class="grow">${E(v.title)} <span class="muted">· ${E(v.artist)}</span></span><span class="muted small">${E(H.t('ver.' + v.kind))}</span></div>`).join('')}</div>` : '';
    const vOther = mb && !mb.rejected && mb.others && mb.others.length ? `<details><summary>${H.t('ver.onMb', { n: mb.others.length })}</summary><div class="tlist">${mb.others.map(v => `<div class="trow static">${E(v.title)} <span class="muted">· ${E(v.artist)}${v.first ? ' · ' + E(v.first.slice(0, 4)) : ''}</span> ${mbOn('recording', v.id, '↗')}</div>`).join('')}</div></details>` : '';
    const verHTML = vMine || vOther || (mb && mb.kind !== 'original') ? `<h4>${H.t('ver.head')}</h4>${vMine || `<p class="hint">${H.t('ver.noneMine')}</p>`}${vOther}` : '';
    const dg = d.discogs, rel = r => {
      const bits = [r.year, (r.label || []).join(', ') + (r.catno && r.catno !== 'none' ? ` · ${r.catno}` : ''), (r.format || []).join(', '), r.country].filter(Boolean).map(E).join(' · ');
      return `<div class="ti-rel">${r.thumb ? `<img src="${E(r.thumb)}" alt="" loading="lazy" referrerpolicy="no-referrer">` : '<span class="ti-noimg"></span>'}<div class="grow">
        <div>${E(r.title || '')}</div><div class="small muted">${bits}</div>
        <div class="small">${[...(r.style || [])].map(E).join(' · ') || E((r.genre || []).join(' · '))}</div>
        ${r.id ? `<a class="small" href="https://www.discogs.com/release/${encodeURIComponent(r.id)}" target="_blank" rel="noopener">${H.t('ti.onDiscogs', { id: E(r.id) })}</a>` : ''}</div></div>`;
    };
    const dgSrc = `<div class="ti-src${dg && dg.rejected ? ' off' : ''}"><div class="ti-sh"><b>Discogs</b> ${matchTag(dg)}<span class="grow"></span>${reject('discogs', dg)}</div>${asked(dg)}
      ${dg && dg.results && dg.results.length && !dg.results.some(r => r.id) ? `<p class="hint">${H.t('ti.noId')}</p>` : ''}
      ${dg && dg.results && dg.results.length ? dg.results.slice(0, 3).map(rel).join('') + (dg.results.length > 3 ? `<div class="small muted">${H.t('ti.more', { n: dg.results.length - 3 })}</div>` : '') : dg ? `<p class="hint">${H.t('ti.nothing')}</p>` : ''}</div>`;
    const lf = d.lastfm;
    const lfSrc = `<div class="ti-src${lf && lf.rejected ? ' off' : ''}"><div class="ti-sh"><b>Last.fm</b> ${matchTag(lf)}<span class="grow"></span>${reject('lastfm', lf)}</div>${asked(lf)}
      ${lf && lf.tags && lf.tags.length ? `<div>${lf.tags.slice(0, 14).map(x => `<span class="chip sugg">${E(x.name)}<span class="score">${x.count}</span></span>`).join('')}</div>
        ${lf.match === 'artist' ? `<p class="hint">${H.t('ti.artistOnly')}</p>` : ''}` : lf ? `<p class="hint">${H.t('ti.nothing')}</p>` : ''}</div>`;
    const auSrc = d.audio && d.audio.length ? `<div class="ti-src"><div class="ti-sh"><b>${SRC_NAME.audio}</b> <span class="pill">${H.t('ti.tiebreak')}</span></div>
      <div>${d.audio.map(([n, v]) => `<span class="chip sugg">${E(n)}<span class="score">${Math.round(v * 100)}%</span></span>`).join('')}</div></div>` : '';
    // How the evidence adds up
    const cols = ['file', 'musicbrainz', 'discogs', 'lastfm', 'audio', 'rule'];
    const ev = Object.entries(d.evidence).map(([g, e]) => [g, e, cols.reduce((a, c) => a + (e[c] || 0), 0)]).sort((a, b) => b[2] - a[2]);
    const used = cols.filter(c => ev.some(([, e]) => e[c]));
    const evTable = ev.length ? `<div class="ti-scroll"><table class="ti-ev"><thead><tr><th></th>${used.map(c => `<th>${SRC_NAME[c]}</th>`).join('')}</tr></thead><tbody>${
      ev.slice(0, 12).map(([g, e]) => `<tr><td>${E(g)} <span class="muted small">${E(H.t('cat.' + e.cat))}</span></td>${used.map(c => `<td>${e[c] ? `<span class="ti-bar" style="--w:${Math.min(100, e[c] * 100)}%"></span>${e[c].toFixed(2)}` : ''}</td>`).join('')}</tr>`).join('')
    }</tbody></table></div><p class="hint">${H.t('ti.evHint')}</p>` : `<p class="hint">${H.t('ti.noEv')}</p>`;
    // rekordbox and loudness
    const rb = Object.entries(d.rekordbox || {});
    const rbHTML = rb.length ? rb.map(([c, got]) => `<div class="ti-row"><span class="ti-k">${E(c)}</span><span>${got.map(([g, how]) => `<span class="chip"><i style="--c:var(--cyan)"></i>${E(g)}<span class="score">${E(how === 'likely' ? H.t('rbt.likely') : H.t('set.confirmed'))}</span></span>`).join('')}</span></div>`).join('')
      : `<p class="hint">${H.t('ti.noRb')}</p>`;
    const L = d.loudness;
    const loudHTML = !L ? `<p class="hint">${H.t('ti.notMeasured')}</p>` : L.lufs == null ? `<p class="hint errmsg">${E(L.error || '')}</p>`
      : `<div class="ti-row"><span class="ti-k">${H.t('ld.integrated')}</span><b>${L.lufs.toFixed(1)} LUFS</b></div>
         <div class="ti-row"><span class="ti-k">${H.t('ld.peak')}</span><span>${L.peak == null ? '—' : L.peak.toFixed(1) + ' dBTP'}</span></div>
         <div class="ti-row"><span class="ti-k">${H.t('ld.lra')}</span><span>${L.lra == null ? '—' : L.lra.toFixed(1) + ' LU'}</span></div>
         ${L.trim != null ? `<p class="hint${Math.abs(L.trim) >= 3 ? ' errmsg' : ''}">${H.t('ld.trimLine', { t: db1(L.trim), m: L.median.toFixed(1) })}${L.trim > 0 && L.peak != null && L.peak + L.trim > 0 ? ' ' + H.t('ld.clipNote') : ''}</p>` : ''}`;
    body.innerHTML = `${meta ? `<div class="small muted ti-meta">${meta}</div>` : ''}
      <h4>${H.t('ti.tags')}</h4>${tags}
      ${verHTML}<h4>${H.t('ti.sources')}</h4>${mbSrc}${dgSrc}${lfSrc}${fileSrc}${auSrc}
      <details><summary>${H.t('ti.howAdd')}</summary>${evTable}</details>
      <h4>${H.t('ti.rb')}</h4>${rbHTML}
      <h4>${H.t('ti.loud')}</h4>${loudHTML}`;
    body.onclick = async e => {
      const vp = e.target.closest('[data-vplay]'); if (vp) { player.play(+vp.dataset.vplay); return; }
      const vr = e.target.closest('[data-ver]'); if (vr) { H.trackInfo(+vr.dataset.ver); return; }
      const b = e.target.closest('[data-reject]'); if (!b) return;
      if (b.dataset.on === '1' && !confirm(H.t('ti.rejectQ', { s: SRC_NAME[b.dataset.reject] }))) return;
      b.disabled = true; b.textContent = '…';
      try {
        const nd = await api('/api/tags/source', 'POST', { i, source: b.dataset.reject, rejected: b.dataset.on === '1' });
        renderInfo(dlg, i, nd); H.toast(H.t('ti.retagged'));
      } catch (err) { H.toast(err.message); b.disabled = false; }
    };
  }

  // ---- Remixes & edits (musicbrainz.versions): each version in the library, its original, and whether you have it ----
  H.versionsList = async () => {
    let dlg = document.getElementById('versionsDlg');
    if (!dlg) {
      dlg = document.createElement('dialog'); dlg.id = 'versionsDlg'; dlg.className = 'tidlg';
      document.body.appendChild(dlg);
      dlg.addEventListener('click', e => { if (e.target === dlg) dlg.close(); });
    }
    dlg.innerHTML = `<div class="ti-head"><div><h2>${H.t('ver.title')}</h2><div class="muted small" id="verSum">…</div></div><button class="ghost ti-x" title="${H.esc(H.t('close'))}">×</button></div>
      <div class="ver-filter" id="verF"></div><div class="ti-body" id="verRows"></div>`;
    dlg.querySelector('.ti-x').onclick = () => dlg.close();
    if (!dlg.open) dlg.showModal();
    let d; try { d = await api('/api/tags/versions'); } catch (e) { dlg.querySelector('#verRows').innerHTML = `<p class="hint errmsg">${H.esc(e.message)}</p>`; return; }
    const rows = d.rows.filter(r => H.data.byId[r.id] != null);
    const F = { all: () => true, have: r => r.have, found: r => r.original && !r.have, missing: r => r.looked && !r.original && !r.have, todo: r => !r.looked };
    let f = 'all';
    const draw = () => {
      dlg.querySelector('#verSum').textContent = H.t('ver.sum', { n: d.total.toLocaleString(), l: d.looked.toLocaleString(), f: d.found.toLocaleString(), h: d.in_library.toLocaleString() });
      dlg.querySelector('#verF').innerHTML = Object.keys(F).map(k => `<button class="small ${k === f ? 'primary' : 'ghost'}" data-f="${k}">${H.t('ver.f.' + k)} ${rows.filter(F[k]).length.toLocaleString()}</button>`).join('');
      const show = rows.filter(F[f]);
      dlg.querySelector('#verRows').innerHTML = show.map(r => {
        const i = H.data.byId[r.id], t = H.data.tracks[i], h = r.have != null ? H.data.byId[r.have] : null, o = r.original;
        return `<div class="ver-row" data-ver="${i}"><div><button class="small ghost" data-vplay="${i}" title="${H.esc(H.t('play'))}">▶</button><span>${H.esc(t.title)} <span class="muted">· ${H.esc(t.artist)}</span></span></div>
          <div class="small">${h != null ? `<button class="small ghost" data-vplay="${h}" title="${H.esc(H.t('play'))}">▶</button><span><span class="okmsg">${H.t('ver.mine')}</span> ${H.esc(H.data.tracks[h].title)} <span class="muted">· ${H.esc(H.data.tracks[h].artist)}</span></span>`
            : o ? `<span>${H.t('ver.orig')} ${H.esc(o.title)} <span class="muted">· ${H.esc(o.artist)}${o.first ? ' · ' + H.esc(o.first.slice(0, 4)) : ''}</span> <a href="https://musicbrainz.org/recording/${encodeURIComponent(o.id)}" target="_blank" rel="noopener">↗</a></span>`
            : `<span class="muted">${H.t(r.looked ? 'ver.notFound' : 'ti.notLooked')}</span>`}</div></div>`;
      }).join('') || `<p class="hint">${H.t('ver.empty')}</p>`;
    };
    dlg.onclick = e => {
      const b = e.target.closest('[data-f]'); if (b) { f = b.dataset.f; draw(); dlg.querySelector('#verRows').scrollTop = 0; return; }
      if (e.target.closest('a')) return;
      const vp = e.target.closest('[data-vplay]'); if (vp) { player.play(+vp.dataset.vplay); return; }
      const vr = e.target.closest('[data-ver]'); if (vr) H.trackInfo(+vr.dataset.ver);
    };
    draw();
  };

  // ---- help layer + global keys (frames forward their keydowns here) ----
  // Help hints float over the UI, so each gets a × that turns the help layer off (back on: Settings or ctrl+alt+shift+D).
  H.applyHelp = doc => {
    if (!doc || !doc.body) return;
    doc.body.classList.toggle('show-help', H.help);
    doc.querySelectorAll('.help').forEach(el => {
      if (!el.querySelector(':scope > .helpx')) el.insertAdjacentHTML('beforeend', `<button class="helpx" title="${H.esc(H.t('helpHide'))}">×</button>`);
    });
    if (!doc.__helpx) {
      doc.__helpx = true;
      doc.addEventListener('click', e => { if (e.target.closest('.helpx')) { e.preventDefault(); e.stopPropagation(); H.setHelp(false); H.toast(H.t('helpOff')); } }, true);
    }
  };
  H.setHelp = on => {
    H.help = on;
    try { localStorage.setItem('summit.help', on ? '1' : ''); } catch (e) {}
    H.applyHelp(document);
    document.querySelectorAll('iframe').forEach(f => { try { H.applyHelp(f.contentDocument); } catch (e) {} });
  };
  H.key = e => {
    if (e.ctrlKey && e.altKey && e.shiftKey && e.code === 'KeyD') { e.preventDefault(); H.setHelp(!H.help); H.toast(H.t(H.help ? 'helpOn' : 'helpOff')); return true; }
    if (e.metaKey && (e.key === '[' || e.key === ']')) { e.preventDefault(); e.key === '[' ? H.back() : H.forward(); return true; }
    if (e.target.closest && e.target.closest('input, select, textarea, [contenteditable]')) return false;
    if (e.altKey && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) { e.preventDefault(); e.key === 'ArrowLeft' ? H.back() : H.forward(); return true; }
    if (e.code === 'Space') { e.preventDefault(); player.toggle(); return true; }
    if (e.shiftKey && e.key === 'ArrowRight') { player.next(); return true; }
    if (e.shiftKey && e.key === 'ArrowLeft') { player.prev(); return true; }
    return false;
  };
  document.addEventListener('keydown', e => H.key(e));
  // Mouse side buttons (frames forward theirs too).
  H.mouse = e => { if (e.button === 3) { e.preventDefault(); H.back(); } if (e.button === 4) { e.preventDefault(); H.forward(); } };
  document.addEventListener('mouseup', e => H.mouse(e));
  // Every document (host and frames) reports its mousedowns, so popups can close on a click in another frame.
  document.addEventListener('mousedown', () => H.emit('mousedown', document), true);

  H.toast = msg => {
    let el = document.getElementById('toast');
    if (!el) { el = document.createElement('div'); el.id = 'toast'; document.body.appendChild(el); }
    el.textContent = msg; el.classList.add('on');
    clearTimeout(el._t); el._t = setTimeout(() => el.classList.remove('on'), 2600);
  };

  window.Summit = H;
})();
