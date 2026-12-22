(preferred, intendedMute) => {
  if (window !== window.top || location.origin !== 'https://music.youtube.com') return;
  const proto = HTMLMediaElement.prototype;
  const volume = Object.getOwnPropertyDescriptor(proto, 'volume');
  const muted = Object.getOwnPropertyDescriptor(proto, 'muted');
  const originalPlay = proto.play;
  function apply(media) {
    const isMuted = muted.get.call(media);
    if (intendedMute && !isMuted) muted.set.call(media, true);
    if (volume.get.call(media) !== preferred) volume.set.call(media, preferred);
    if (!intendedMute && isMuted) muted.set.call(media, false);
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
    applyAll();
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
