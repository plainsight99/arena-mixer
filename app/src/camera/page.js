// Runs in the page of a link clip. The app calls arenaMixer(playing, volume).
(() => {
  const youtube = /(^|\.)youtube\.com$/.test(location.hostname);
  const at = new URLSearchParams(location.search).get('t') || '0';
  const start = /^\d+s?$/.test(at) ? parseInt(at) : ((/(\d+)h/.exec(at) || [0, 0])[1] * 3600 + (/(\d+)m/.exec(at) || [0, 0])[1] * 60 + +(/(\d+)s/.exec(at) || [0, 0])[1]);
  let live = false, volume = 1, begin = false, over = false, broken = 0;
  // not a moment of sound before the clip is started
  document.addEventListener('play', e => { e.target.muted = !live || !volume; }, true);
  // only the picture, as large as the page
  const look = `html,body{overflow:hidden!important;background:#000!important}
#masthead-container,#secondary,#below,#comments,tp-yt-app-drawer,ytd-mini-guide-renderer,.ytp-chrome-top,.ytp-chrome-bottom,.ytp-gradient-top,.ytp-gradient-bottom,.ytp-ce-element,.ytp-pause-overlay,.ytp-spinner,.ytp-bezel,.ytp-bezel-text-wrapper,.ytp-unmute,.iv-branding{display:none!important}
#movie_player{position:fixed!important;inset:0!important;width:100vw!important;height:100vh!important;z-index:2147483647!important;background:#000!important;border-radius:0!important}
#movie_player .html5-video-container{width:100%!important;height:100%!important}
#movie_player video{position:absolute!important;left:0!important;top:0!important;width:100%!important;height:100%!important;object-fit:contain!important;border-radius:0!important}`;
  const tick = () => {
    if (!youtube) return document.querySelectorAll('video,audio').forEach(v => { v.muted = !live || !volume; v.volume = volume; });
    const player = document.getElementById('movie_player'), v = player && player.querySelector('video');
    let style = document.getElementById('arena-fill');
    if (!v) return style && style.remove();
    if (!style) {
      style = document.createElement('style');
      style.id = 'arena-fill';
      style.textContent = look;
      document.head.appendChild(style);
    }
    v.muted = !live || !volume;
    if (Math.abs(v.volume - volume) > 0.01) v.volume = volume;
    // an advertisement runs its course, also before the clip is started
    if (player.classList.contains('ad-showing')) { if (v.paused) v.play().catch(() => {}); return; }
    // a stream that broke off is tried again
    const error = player.querySelector('.ytp-error');
    broken = error && error.offsetParent !== null ? broken + 1 : 0;
    if (broken > 100) { broken = 0; location.reload(); return; }
    if (v.readyState < 1) return;
    const stream = !isFinite(v.duration) || !!(player.getVideoData && player.getVideoData().isLive);
    if (begin) {
      begin = over = false;
      if (stream && player.seekToLiveHead) player.seekToLiveHead();
      if (!stream && Math.abs(v.currentTime - start) > 0.3) v.currentTime = start;
    }
    // it stops on its last picture, before YouTube goes on to another video
    if (!stream) over = v.duration - v.currentTime < (over ? 1 : 0.3);
    // a live stream runs on while it waits: paused it would fall behind
    if ((live || stream) && !over) { if (v.paused) v.play().catch(() => {}); } else if (!v.paused) v.pause();
  };
  window.arenaMixer = (on, loud) => { begin = begin || (on && !live); live = on; volume = loud; tick(); };
  setInterval(tick, 100);
})();
