(preferred, intendedMute) => {
  if (window !== window.top || location.origin !== 'https://music.youtube.com') return;
  // Above any rounding the audio sink adds on the way back, far below anything audible.
  // PulseAudio/PipeWire quantizes stream volume to an integer, so exact equality loops on Linux.
  const TOLERANCE = 0.001;
  const prime = (level, mute) => {
    try {
      const now = Date.now();
      const data = JSON.stringify({ volume: Math.round(level * 100), muted: Boolean(mute) });
      localStorage.setItem(
        'yt-player-volume',
        JSON.stringify({ data, expiration: now + 2592000000, creation: now })
      );
      sessionStorage.setItem('yt-player-volume', JSON.stringify({ data, creation: now }));
    } catch (_) { /* Storage can be unavailable; the guards below still hold the level. */ }
  };
  prime(preferred, intendedMute);
  const proto = HTMLMediaElement.prototype;
  const volume = Object.getOwnPropertyDescriptor(proto, 'volume');
  const muted = Object.getOwnPropertyDescriptor(proto, 'muted');
  const originalPlay = proto.play;
  let applying = false;
  function apply(media) {
    if (applying) return;
    applying = true;
    try {
      const isMuted = muted.get.call(media);
      if (intendedMute && !isMuted) muted.set.call(media, true);
      const currentVolume = volume.get.call(media);
      const needsVolume = preferred === 0
        ? currentVolume !== 0
        : Math.abs(currentVolume - preferred) > TOLERANCE;
      if (needsVolume) volume.set.call(media, preferred);
      if (!intendedMute && isMuted) muted.set.call(media, false);
    } finally {
      applying = false;
    }
  }
  Object.defineProperty(proto, 'volume', {
    ...volume,
    set(value) { apply(this); }
  });
  Object.defineProperty(proto, 'muted', {
    ...muted,
    set(value) { apply(this); }
  });
  proto.play = function(...args) { apply(this); return originalPlay.apply(this, args); };
  const videos = document.getElementsByTagName('video');
  const audios = document.getElementsByTagName('audio');
  const applyAll = () => {
    for (let index = 0; index < videos.length; index++) apply(videos[index]);
    for (let index = 0; index < audios.length; index++) apply(audios[index]);
  };
  window.goosicSetVolumePreference = (value, mute) => {
    if (Number.isFinite(value)) preferred = Math.min(1, Math.max(0, value));
    if (typeof mute === 'boolean') intendedMute = mute;
    prime(preferred, intendedMute);
    applyAll();
    const player = document.getElementById?.('movie_player');
    if (player && typeof player.setVolume === 'function') {
      try {
        player.setVolume(Math.round(preferred * 100));
        if (intendedMute) player.mute?.(); else player.unMute?.();
      } catch (_) { /* The element guards above already hold the level. */ }
    }
  };
  for (const name of ['loadstart', 'loadedmetadata', 'play', 'volumechange']) {
    document.addEventListener(name, event => {
      if (event.target instanceof HTMLMediaElement) apply(event.target);
    }, true);
  }
  new MutationObserver(applyAll).observe(document, {
    subtree: true, childList: true, attributes: true, attributeFilter: ['src']
  });
  applyAll();
}
