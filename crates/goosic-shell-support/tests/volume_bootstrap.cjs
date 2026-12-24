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

// PulseAudio/PipeWire quantization simulation: writing volume returns a slightly shifted float
// and fires `volumechange`. The tolerance check must prevent a feedback loop.
const quantized = (() => {
  const videos = [];
  const audios = [];
  const listeners = {};
  let writes = 0;
  class QuantizedMedia {
    constructor() { this._volume = 1; this._muted = false; }
    get volume() { return this._volume; }
    set volume(value) {
      writes += 1;
      if (writes > 10) throw new Error('volumechange feedback loop detected');
      this._volume = Math.min(1, value + 0.00000035);
      listeners.volumechange?.({ target: this });
    }
    get muted() { return this._muted; }
    set muted(value) { this._muted = value; }
    play() {}
  }
  const window = {};
  window.top = window;
  const document = {
    getElementsByTagName: tag => tag === 'video' ? videos : audios,
    getElementById: () => null,
    addEventListener: (name, handler) => { listeners[name] = handler; },
  };
  class MutationObserver {
    observe() {}
  }
  const context = vm.createContext({
    window,
    location: { origin: 'https://music.youtube.com' },
    document,
    HTMLMediaElement: QuantizedMedia,
    MutationObserver,
  });
  vm.runInContext(`(${source})(0.25, false)`, context);
  const media = new QuantizedMedia();
  videos.push(media);
  return {
    window,
    media,
    listeners,
    getWrites: () => writes,
    resetWrites: () => { writes = 0; },
  };
})();

quantized.resetWrites();
quantized.window.goosicSetVolumePreference(0.2441860465116279, false);
assert.equal(quantized.getWrites(), 1);

// Intercepted page write to a different level never reaches the native setter while already matched.
quantized.resetWrites();
quantized.media.volume = 0.9;
assert.equal(quantized.getWrites(), 0);
assert.ok(Math.abs(quantized.media.volume - 0.2441860465116279) < 0.001);

// Native drift (e.g. engine resetting volume directly) corrects once and stops within tolerance.
quantized.resetWrites();
quantized.media._volume = 0.9;
quantized.listeners.volumechange({ target: quantized.media });
assert.equal(quantized.getWrites(), 1);
assert.ok(Math.abs(quantized.media.volume - 0.2441860465116279) < 0.001);

// True zero is muted even when the sink reflects a small residual.
quantized.resetWrites();
quantized.window.goosicSetVolumePreference(0, false);
assert.equal(quantized.getWrites(), 1);
quantized.resetWrites();
quantized.media._volume = 0.0005;
quantized.listeners.volumechange({ target: quantized.media });
assert.equal(quantized.getWrites(), 0);
assert.equal(quantized.media.muted, true);

// Exercise the same behavior in the scripts shipped by all three shells.
const root = path.resolve(__dirname, '../../..');
const read = file => fs.readFileSync(path.join(root, file), 'utf8');
const swift = read('apps/goosic-swift/Sources/GoosicSwift/Core/OfficialVolumeBootstrap.swift')
  .split('"""')[1].replaceAll('\\(safeVolume)', '0').replaceAll('\\(muted)', 'false');
const host = read('apps/goosic-windows/Goosic.Windows/Service/OfficialPlaybackHost.cs');
const winStart = host.indexOf('(() => {', host.indexOf('private async Task PrimeVolumeAsync'));
const win = host.slice(winStart, host.indexOf('"""', winStart))
  .replaceAll('{{level}}', '0').replaceAll('{{muted}}', 'false');

function delayed(script, offset) {
  const tasks = [], writes = [], listeners = {};
  class Media {
    constructor() { this.v = 1; this.m = false; }
    get volume() { return this.v; }
    set volume(value) {
      writes.push(['volume', value]);
      this.v = value;
      tasks.push(() => {
        this.v = Math.min(1, value + offset);
        listeners.volumechange?.({ target: this });
      });
    }
    get muted() { return this.m; }
    set muted(value) {
      writes.push(['muted', value]);
      this.m = value;
      tasks.push(() => listeners.volumechange?.({ target: this }));
    }
    play() {}
  }
  const media = new Media(), window = {};
  window.top = window;
  const document = {
    getElementsByTagName: tag => tag === 'video' ? [media] : [],
    addEventListener: (name, handler) => { listeners[name] = handler; },
  };
  class MutationObserver { observe() {} }
  vm.runInNewContext(script, {
    window, document, HTMLMediaElement: Media, MutationObserver,
    location: { hostname: 'music.youtube.com', origin: 'https://music.youtube.com' },
  });
  const flush = () => {
    for (let count = 0; tasks.length; count++) {
      assert.ok(count < 32, 'queued native events did not settle');
      tasks.shift()();
    }
  };
  flush();
  writes.length = 0;
  return { set: window.goosicSetVolumePreference, media, writes, flush };
}
const cases = [['GPUI', '(' + source + ')(0, false)'], ['Swift', swift], ['WinUI', win]];
for (const [name, script] of cases) {
  for (const offset of [0, 0.00000035]) {
    const run = delayed(script, offset);
    assert.equal(run.media.muted, true, name);
    assert.equal(run.media.volume, offset, name);
    for (const slider of [0.05, 0.1, 0.05, 0.01]) {
      const gain = slider ** 3;
      run.set(gain, false);
      run.flush();
      assert.equal(run.media.volume, gain + offset, name);
      assert.equal(run.media.muted, false, name);
    }
    assert.deepEqual(run.writes.slice(0, 2), [['volume', 0.05 ** 3], ['muted', false]], name);
    run.writes.length = 0;
    run.set(0, false);
    run.flush();
    assert.deepEqual(run.writes, [['muted', true], ['volume', 0]], name);
    run.writes.length = 0;
    run.set(0, false);
    run.media.muted = false;
    run.flush();
    assert.equal(run.media.muted, true, name);
    assert.deepEqual(run.writes, [], name);
  }
}
console.log('volume bootstrap tests passed (GPUI, Swift, WinUI)');
