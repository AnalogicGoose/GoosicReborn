(videoId, seconds) => {
  // Recheck at execution time. An ad or a page swap may have started in transit.
  try {
    if (window !== window.top || location.origin !== 'https://music.youtube.com') return false;
    if (new URLSearchParams(location.search).get('v') !== videoId) return false;
    const player = document.getElementById('movie_player');
    if (!player || typeof player.seekTo !== 'function') return false;
    if (player.getVideoData?.()?.video_id !== videoId) return false;
    const duration = player.getDuration?.();
    if (!Number.isFinite(duration) || duration <= 0 || !Number.isFinite(seconds) || seconds < 0) return false;
    if (document.querySelector('.ad-showing, .ad-interrupting')) return false;
    player.seekTo(Math.min(seconds, duration), true);
    return true;
  } catch (_) {
    return false;
  }
}
