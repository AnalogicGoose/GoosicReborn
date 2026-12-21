const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const source = fs.readFileSync(path.join(__dirname, '../src/volume_bootstrap.js'), 'utf8');

function setup(origin) {
  const videos = [];
  const audios = [];
  const listeners = {};
  let observer;
  class Media {
    constructor() { this._volume = 1; this._muted = false; this.playedAt = null; }
    get volume() { return this._volume; }
    set volume(value) { this._volume = value; }
    get muted() { return this._muted; }
    set muted(value) { this._muted = value; }
    play() { this.playedAt = [this._volume, this._muted]; }
  }
  const window = {};
  window.top = window;
  const document = {
    getElementsByTagName: tag => tag === 'video' ? videos : audios,
    addEventListener: (name, handler) => { listeners[name] = handler; },
  };
  class MutationObserver {
    constructor(callback) { observer = callback; }
    observe() {}
  }
  const context = vm.createContext({ window, location: { origin }, document, HTMLMediaElement: Media, MutationObserver });
  vm.runInContext(`(${source})(0.25, false)`, context);
  return { window, videos, Media, listeners, notify: () => observer() };
}

const env = setup('https://music.youtube.com');
const first = new env.Media();
env.videos.push(first);
first.play();
assert.deepEqual(first.playedAt, [0.25, false]);
first.volume = 0.9;
first.muted = true;
assert.equal(first.volume, 0.25);
assert.equal(first.muted, false);
env.window.goosicSetVolumePreference(0.6, true);
assert.equal(first.volume, 0.6);
assert.equal(first.muted, true);
const second = new env.Media();
env.videos.push(second);
env.notify();
assert.equal(second.volume, 0.6);
assert.equal(second.muted, true);
second.play();
assert.deepEqual(second.playedAt, [0.6, true]);
env.window.goosicSetVolumePreference(0.4, false);
assert.equal(first.volume, 0.4);
assert.equal(first.muted, false);
assert.equal(second.volume, 0.4);
assert.equal(second.muted, false);

const wrong = setup('https://www.youtube.com');
assert.equal(wrong.window.goosicSetVolumePreference, undefined);
const untouched = new wrong.Media();
untouched.volume = 0.8;
untouched.play();
assert.deepEqual(untouched.playedAt, [0.8, false]);
console.log('volume bootstrap tests passed');
