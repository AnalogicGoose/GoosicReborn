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
  // Apply every new preference exactly once per element. Use the tolerance only
  // for sink feedback at the same preference, not for changes to the slider.
  const applied = new WeakMap();
  const applying = new WeakSet();
  function apply(media) {
    if (applying.has(media)) return;
    applying.add(media);
    try {
      // Some sinks report a tiny offset even at zero. Mute before setting zero
      // so that tolerating the offset cannot leak sound; unmute after setting gain.
      const shouldMute = intendedMute || preferred === 0;
      const isMuted = muted.get.call(media);
      if (shouldMute && !isMuted) muted.set.call(media, true);
      const current = volume.get.call(media);
      const previous = applied.get(media);
      const changed = previous?.requested !== preferred;
      if (current !== preferred && (changed ||
          (current !== previous.reflected && Math.abs(current - preferred) > TOLERANCE))) {
        volume.set.call(media, preferred);
        applied.set(media, { requested: preferred, reflected: volume.get.call(media) });
      } else if (changed) {
        applied.set(media, { requested: preferred, reflected: current });
      }
      if (!shouldMute && isMuted) muted.set.call(media, false);
    } finally {
      applying.delete(media);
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
        if (intendedMute || preferred === 0) player.mute?.(); else player.unMute?.();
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
