const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');
const source = fs.readFileSync(path.join(__dirname, '../src/official_seek.js'), 'utf8');
const id = 'abcdefghijk';
const window = {};
window.top = window;
const location = { origin: 'https://music.youtube.com', search: '?v=' + id };
const calls = [];
let ad = null;
const player = {
  getVideoData: () => ({ video_id: id }),
  getDuration: () => 60,
  seekTo: (...args) => calls.push(args),
};
const document = {
  getElementById: key => key === 'movie_player' ? player : null,
  querySelector: selector => ad && selector.split(', ').includes(ad) ? {} : null,
};
const seek = vm.runInNewContext(source, { window, document, location, URLSearchParams });
for (ad of ['.ad-showing', '.ad-interrupting']) assert.equal(seek(id, 30), false);
ad = null;
for (const target of [-1, NaN, Infinity]) assert.equal(seek(id, target), false);
assert.equal(seek('other', 30), false);
window.top = {};
assert.equal(seek(id, 30), false);
window.top = window;
player.getVideoData = () => ({ video_id: 'other' });
assert.equal(seek(id, 30), false);
player.getVideoData = () => ({ video_id: id });
assert.deepEqual(calls, []);
assert.equal(seek(id, 90), true);
assert.deepEqual(calls, [[60, true]]);
