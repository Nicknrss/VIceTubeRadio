// Runs in YouTube Music's page (main.rs adds it to every page of the window): reports the player, takes commands.
(() => {
  if (location.hostname !== 'music.youtube.com' || window.top !== window || window.__vtr) return;
  const send = (kind, data) => window.ipc.postMessage(JSON.stringify({ kind, data }));
  // "Leave this page?" would hold up a song change in a hidden window
  const add = window.addEventListener;
  window.addEventListener = function (type, ...rest) { if (type !== 'beforeunload') add.call(this, type, ...rest); };
  add.call(window, 'beforeunload', e => { e.stopImmediatePropagation(); }, true);

  const player = () => document.querySelector('#movie_player');
  const click = s => document.querySelector(`ytmusic-player-bar ${s}`)?.click();
  const read = () => {
    const v = document.querySelector('video'), m = navigator.mediaSession?.metadata, p = player();
    const loaded = !!(v && v.currentSrc && m);
    const id = p?.getVideoData?.()?.video_id || '';
    const list = new URLSearchParams(location.search).get('list') || '';
    return {
      title: loaded ? m.title : '', artist: loaded ? m.artist : '', album: loaded ? m.album : '',
      art: loaded ? (m.artwork?.at(-1)?.src || '').replace(/=w\d+-h\d+/, '=w544-h544') : '',
      playing: loaded && !v.paused && !v.ended, loaded, ad: !!p?.classList.contains('ad-showing'),
      logged_in: !!window.ytcfg?.get?.('LOGGED_IN'),
      at: v?.currentTime || 0, length: Number.isFinite(v?.duration) ? v.duration : 0, volume: p?.getVolume?.() ?? 100,
      url: id ? `https://music.youtube.com/watch?v=${id}${list ? `&list=${list}` : ''}` : '',
    };
  };
  const report = () => { if (window.ytcfg?.get?.('INNERTUBE_CONTEXT')) send('state', read()); };
  setInterval(report, 500);
  for (const e of ['play', 'pause', 'loadedmetadata']) document.addEventListener(e, report, true);

  const search = async (n, query) => {
    let songs = [];
    try {
      const r = await fetch('/youtubei/v1/search?prettyPrint=false', {
        method: 'POST', headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ context: ytcfg.get('INNERTUBE_CONTEXT'), query, params: 'EgWKAQIIAWoKEAkQBRAKEAMQBA==' }), // songs only
      });
      const walk = o => {
        if (!o || typeof o !== 'object') return;
        const i = o.musicResponsiveListItemRenderer;
        if (!i) { Object.values(o).forEach(walk); return; }
        const text = c => (c?.musicResponsiveListItemFlexColumnRenderer?.text?.runs || []).map(r => r.text).join('');
        const id = i.playlistItemData?.videoId;
        if (id) songs.push({ id, title: text(i.flexColumns?.[0]), by: text(i.flexColumns?.[1]),
          art: i.thumbnail?.musicThumbnailRenderer?.thumbnail?.thumbnails?.at(-1)?.url || '' });
      };
      walk(await r.json());
    } catch (e) { /* an empty list says it */ }
    send('found', { n, songs: songs.slice(0, 20) });
  };

  // the phone's QR code, over the page
  const phone = d => {
    document.querySelector('#vtr-phone')?.remove();
    if (!d) return;
    const el = (tag, css, text) => { const e = document.createElement(tag); e.style.cssText = css; if (text) e.textContent = text; return e; };
    const pt = navigator.language.startsWith('pt');
    const back = el('div', 'position:fixed;inset:0;z-index:99999;background:#000b;display:grid;place-items:center;font:16px/1.5 Roboto,sans-serif;color:#fff');
    back.id = 'vtr-phone';
    const box = el('div', 'background:#1d1a26;border-radius:16px;padding:28px;max-width:340px;text-align:center');
    const px = 6, quiet = 4, c = el('canvas', 'border-radius:8px;max-width:100%');
    c.width = c.height = (d.size + quiet * 2) * px;
    const g = c.getContext('2d'); g.fillStyle = '#fff'; g.fillRect(0, 0, c.width, c.height); g.fillStyle = '#000';
    [...d.bits].forEach((b, i) => { if (b === '1') g.fillRect((i % d.size + quiet) * px, (Math.floor(i / d.size) + quiet) * px, px, px); });
    const button = (text, f) => { const b = el('button', 'margin:14px 6px 0;padding:10px 16px;border:0;border-radius:20px;background:#ff4f9a;color:#1b0a13;font:inherit;font-weight:600;cursor:pointer', text); b.onclick = f; return b; };
    box.append(
      el('div', 'font-size:20px;font-weight:600;margin-bottom:6px', pt ? 'Controlar pelo telefone' : 'Control from your phone'),
      el('div', 'margin-bottom:16px;color:#cfc8dc', pt ? 'Aponte a câmera para o código. O telefone precisa estar na mesma rede Wi-Fi.' : 'Point your camera at the code. The phone must be on the same Wi-Fi network.'), c,
      el('div', 'margin-top:12px;font-size:13px;color:#cfc8dc', pt ? 'O código dá acesso ao player: não o compartilhe.' : 'The code gives access to the player: do not share it.'),
      button(pt ? 'Fechar' : 'Close', () => back.remove()), button(pt ? 'Desconectar telefones' : 'Disconnect phones', () => send('phone_reset')));
    back.onclick = e => { if (e.target === back) back.remove(); };
    back.append(box); document.body.append(back);
  };
  const addButton = () => {
    if (!document.body || document.querySelector('#vtr-button')) return;
    const b = document.createElement('button');
    b.id = 'vtr-button';
    b.textContent = navigator.language.startsWith('pt') ? 'Telefone' : 'Phone';
    b.style.cssText = 'position:fixed;right:18px;bottom:90px;z-index:9999;padding:9px 16px;border:0;border-radius:20px;background:#ff4f9a;color:#1b0a13;font:600 14px Roboto,sans-serif;cursor:pointer';
    b.onclick = () => send('phone');
    document.body.append(b);
  };
  setInterval(addButton, 1000);

  window.__vtr = {
    search, phone,
    play() {
      const v = document.querySelector('video');
      if (v?.currentSrc) { player()?.playVideo ? player().playVideo() : v.play(); return; }
      const first = document.querySelector('a[href*="watch?v="]'); // nothing chosen yet: the first song of the page
      if (first) location.href = first.href;
    },
    pause() { player()?.pauseVideo ? player().pauseVideo() : document.querySelector('video')?.pause(); },
    next() { click('.next-button'); },
    previous() { click('.previous-button'); },
    volume(v) { player()?.setVolume?.(v); },
  };
})();
