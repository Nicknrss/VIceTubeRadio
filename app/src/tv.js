// Runs in YouTube's own page for televisions (main.rs opens it hidden): its sign-in gives a QR code for the phone, and
// what is signed in that way plays here, because YouTube Music's site does not know a television's sign-in.
(() => {
  if (location.hostname !== 'www.youtube.com' || window.top !== window || window.__vtr) return;
  const send = (kind, data) => window.ipc.postMessage(JSON.stringify({ kind, data }));
  const add = window.addEventListener;
  window.addEventListener = function (type, ...rest) { if (type !== 'beforeunload') add.call(this, type, ...rest); };

  // The headers of the page's own calls, for the calls below: they are what is signed in. They never leave this page.
  let mine = {};
  const open = XMLHttpRequest.prototype.open, header = XMLHttpRequest.prototype.setRequestHeader, go = XMLHttpRequest.prototype.send;
  const calls = new WeakMap();
  XMLHttpRequest.prototype.open = function (method, url, ...rest) {
    let u; try { u = new URL(url, location.href); } catch { }
    calls.set(this, u?.origin === location.origin && u.pathname.startsWith('/youtubei/v1/') ? {} : null);
    return open.call(this, method, url, ...rest);
  };
  XMLHttpRequest.prototype.setRequestHeader = function (k, v) { const c = calls.get(this); if (c) c[k.toLowerCase()] = v; return header.call(this, k, v); };
  XMLHttpRequest.prototype.send = function (...a) { const c = calls.get(this); if (c?.authorization) mine = c; return go.apply(this, a); };

  const api = async (path, body) => {
    const keep = Object.fromEntries(Object.entries(mine).filter(([k]) => /^(authorization|x-goog-(visitor-id|pageid|authuser))$/.test(k)));
    const r = await fetch(`/youtubei/v1/${path}?prettyPrint=false`, { method: 'POST', headers: { ...keep, 'content-type': 'application/json' }, body: JSON.stringify({ context: ytcfg.get('INNERTUBE_CONTEXT'), ...body }) });
    if (!r.ok) throw r.status;
    return r.json();
  };

  // ---- the sign-in: YouTube's own code, shown again by panel.html
  let shown = '', last = '', since = Date.now(), presses = 0;
  const code = () => {
    const text = document.body?.innerText.match(/\b[A-Z0-9]{3,4}(-[A-Z0-9]{3,4}){2}\b/)?.[0];
    if (!text) return;
    for (const e of document.querySelectorAll('[style*="data:image/png"]')) {
      const art = e.style.backgroundImage.match(/data:image\/png;base64,[A-Za-z0-9+/=]+/)?.[0];
      if (art && e.getBoundingClientRect().height > 60) return { text, art };
    }
  };
  const press = (key, keyCode) => { for (const t of ['keydown', 'keyup']) (document.activeElement || document.body).dispatchEvent(new KeyboardEvent(t, { key, code: key, keyCode, which: keyCode, bubbles: true, cancelable: true })); };

  // with the page's controls away, a first press only brings them: then the progress bar has the focus
  const awake = () => document.activeElement?.tagName === 'YTLR-PROGRESS-BAR';
  let skipping = false;
  const skip = async (key, keyCode) => {
    if (skipping || !chosen()) return;
    skipping = true;
    if (!awake()) { press(key, keyCode); for (let k = 0; k < 20 && !awake(); k++) await new Promise(r => setTimeout(r, 50)); }
    if (awake()) press(key, keyCode);
    skipping = false;
  };

  // ---- the player
  const player = () => document.querySelector('.html5-video-player');
  const chosen = () => location.hash.startsWith('#/watch'); // otherwise what moves is a preview of the front page
  const quiet = () => { const v = document.querySelector('video'); if (v && !chosen() && !v.paused) { v.muted = true; v.pause(); v.dataset.quiet = '1'; } else if (v?.dataset.quiet && chosen()) { v.muted = false; delete v.dataset.quiet; } };
  let volume = 100;
  const read = () => {
    const v = document.querySelector('video'), p = player(), d = p?.getPlayerResponse?.()?.videoDetails, m = navigator.mediaSession?.metadata;
    const loaded = !!(chosen() && v?.currentSrc && m && d), length = Number.isFinite(v?.duration) ? v.duration : 0, id = d?.videoId || '';
    const list = new URLSearchParams(location.hash.split('?')[1]).get('list') || '';
    return {
      title: loaded ? m.title : '', artist: loaded ? m.artist.replace(/ - Topic$/, '') : '', album: loaded ? m.album : '',
      art: loaded ? (m.artwork?.at(-1)?.src || `https://i.ytimg.com/vi/${id}/hqdefault.jpg`) : '',
      playing: loaded && !v.paused && !v.ended, loaded, ad: loaded && (p.classList.contains('ad-showing') || Math.abs(length - Number(d.lengthSeconds)) > 3),
      logged_in: true, at: v?.currentTime || 0, length, volume,
      url: loaded ? `https://music.youtube.com/watch?v=${id}${list ? `&list=${list}` : ''}` : '',
    };
  };
  const report = () => {
    quiet();
    const c = code();
    if (c) { mine = {}; since = Date.now(); if (c.text !== shown && c.text === last) { shown = c.text; send('code', c); } last = c.text; return; } // the page writes it letter by letter
    if (mine.authorization) { shown = ''; send('state', read()); return; }
    // the front page of a new visitor may want one press before the code
    if (Date.now() - since > 9000 && presses < 3 && document.querySelector('ytlr-app')) { since = Date.now(); presses++; press('Enter', 13); }
  };
  setInterval(report, 500);
  for (const e of ['play', 'pause', 'loadedmetadata']) document.addEventListener(e, report, true);

  // ---- the library
  const words = t => t?.simpleText ?? (t?.runs || []).map(r => r.text).join('');
  const every = (o, key, out = []) => { if (o && typeof o === 'object') for (const [k, v] of Object.entries(o)) { if (k === key) out.push(v); else every(v, key, out); } return out; };
  const tile = t => {
    const d = t.metadata?.tileMetadataRenderer, w = t.onSelectCommand?.watchEndpoint, b = t.onSelectCommand?.browseEndpoint?.browseId || '';
    const by = (d?.lines || []).map(l => (l.lineRenderer?.items || []).map(i => words(i.lineItemRenderer?.text).trim()).find(Boolean)).filter(Boolean); // the first of each: who made it, not views and dates
    return { title: words(d?.title), by: by[0] || '', art: t.header?.tileHeaderRenderer?.thumbnail?.thumbnails?.at(-1)?.url || '',
      length: words(every(t.header, 'thumbnailOverlayTimeStatusRenderer')[0]?.text), video: w?.videoId || '', list: w?.playlistId || '', browse: /^VL/.test(b) ? b : '' };
  };
  // what is YouTube Music's in the account, as cards: a list opens, a song plays
  const cards = o => {
    const seen = new Set();
    return every(o, 'tileRenderer').map(tile).map(t => {
      const list = t.browse ? t.browse.slice(2) : t.list, opens = !t.video || /^(PL|LM|OLAK5uy_|VL)/.test(list);
      return { ...t, list, video: opens ? '' : t.video, browse: opens && list ? `VL${list}` : '', tv: true };
    }).filter(t => { const k = t.video || t.list; return t.title && k && !seen.has(k) && seen.add(k); });
  };
  const library = async what => {
    if (what !== 'home') {
      const items = cards(await api('browse', { browseId: what === 'albums' ? 'FEmusic_liked_albums' : 'FEmusic_liked_playlists' }));
      return items.length ? [{ title: '', items }] : [];
    }
    const [last, music] = await Promise.all([api('browse', { browseId: 'FEmusic_last_played' }).catch(() => null), api('browse', { browseId: 'FEtopics_music' })]);
    // the topic comes a few shelves at a time
    const pages = [music];
    for (let k = 0; k < 2; k++) {
      const p = pages.at(-1), s = every(p, 'sectionListRenderer')[0] || every(p, 'sectionListContinuation')[0];
      const next = s?.continuations?.[0]?.nextContinuationData?.continuation, more = next && await api('browse', { continuation: next }).catch(() => null);
      if (!more) break;
      pages.push(more);
    }
    const rows = every(pages, 'shelfRenderer').map(s => ({ title: words(every(s.header || s.headerRenderer, 'title')[0]) || words(s.title), items: cards(s) }));
    return [{ title: '', items: cards(last) }, ...rows].filter(s => s.items.length);
  };
  const browse = async (n, what) => {
    try {
      if (!/^VL/.test(what)) { send('shelves', { n, what, shelves: await library(what) }); return; }
      const first = await api('browse', { browseId: what });
      const songs = []; let page = first;
      for (let k = 0; page && k < 8; k++) {
        const l = every(page, 'playlistVideoListRenderer')[0] || every(page, 'playlistVideoListContinuation')[0];
        songs.push(...every(l?.contents, 'tileRenderer').map(tile).filter(s => s.video && s.title));
        const next = l?.continuations?.[0]?.nextContinuationData?.continuation;
        page = next && songs.length < 100 ? await api('browse', { continuation: next }) : null;
      }
      const h = every(first, 'entityMetadataRenderer')[0];
      send('shelves', { n, what, songs, kind: 'Playlist', title: words(h?.title), by: '', art: songs[0]?.art || '', list: what.slice(2) });
    } catch { } // not ready yet: the panel asks again
  };

  window.__vtr = {
    browse,
    open(video, list) { const a = []; if (video) a.push(`v=${video}`); if (list) a.push(`list=${list}`); location.hash = `/watch?${a.join('&')}`; },
    play() { player()?.playVideo?.(); },
    pause() { player()?.pauseVideo?.(); },
    next() { skip('MediaTrackNext', 176); },
    previous() { skip('MediaTrackPrevious', 177); },
    volume(v) { volume = v; player()?.setVolume?.(v); },
  };
})();
