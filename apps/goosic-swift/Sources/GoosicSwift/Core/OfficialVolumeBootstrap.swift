import Foundation

/// Installed at document start, before the official application can start a media element.
/// Native setters are retained so enforcing the preference cannot recursively trigger itself.
enum OfficialVolumeBootstrap {
    static func script(volume: Double, muted: Bool) -> String {
        let safeVolume = volume.isFinite ? min(max(volume, 0), 1) : 0
        return """
        (() => {
          let preferred = \(safeVolume), intendedMute = \(muted);
          // Above any rounding the audio sink adds on the way back, far below anything audible.
          const TOLERANCE = 0.001;
          const proto = HTMLMediaElement.prototype;
          const volume = Object.getOwnPropertyDescriptor(proto, 'volume');
          const muted = Object.getOwnPropertyDescriptor(proto, 'muted');
          const originalPlay = proto.play;
          // Changes only what differs, and never mutes on the way. Muting, setting the level and
          // unmuting cut a playing song to silence and back on every step of the volume slider,
          // which was heard as crackling. Muting goes first and unmuting last, so the old level
          // is never heard at the new state.
          function apply(media) {
            const isMuted = muted.get.call(media);
            if (intendedMute && !isMuted) muted.set.call(media, true);
            const currentVolume = volume.get.call(media);
            if (preferred === 0 ? currentVolume !== 0 : Math.abs(currentVolume - preferred) > TOLERANCE) {
              volume.set.call(media, preferred);
            }
            if (!intendedMute && isMuted) muted.set.call(media, false);
          }
          Object.defineProperty(proto, 'volume', {
            ...volume,
            set(value) {
              apply(this);
            }
          });
          Object.defineProperty(proto, 'muted', {
            ...muted,
            set(value) {
              apply(this);
            }
          });
          proto.play = function(...args) { apply(this); return originalPlay.apply(this, args); };
          // Live lists the engine keeps current, so applying the preference to every element
          // searches nothing and allocates nothing, however often the page changes.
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
          for (const event of ['loadstart', 'loadedmetadata', 'play', 'volumechange']) {
            document.addEventListener(event, event => {
              if (event.target instanceof HTMLMediaElement) apply(event.target);
            }, true);
          }
          // A new element or a new source gets the preference before it can be heard. Class
          // changes are not watched: they mattered only while advertisements were exempt from
          // the preference, and the page changes classes all the time.
          new MutationObserver(applyAll).observe(document, {
            subtree: true, childList: true, attributes: true, attributeFilter: ['src']
          });
          applyAll();
        })();
        """
    }
}
