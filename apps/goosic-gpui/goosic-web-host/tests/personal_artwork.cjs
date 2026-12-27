'use strict';
// Execute the actual account-reader program against synthetic responses, never a network or account.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const crypto = require('node:crypto').webcrypto;
const source = fs.readFileSync(path.resolve(__dirname, '../../../goosic-swift/Sources/GoosicSwift/Resources/PersonalCatalog.js'), 'utf8');
const music = 'https://lh3.googleusercontent.com/synthetic-music';
const albumCover = 'https://lh3.googleusercontent.com/synthetic-album';
const video = 'https://i.ytimg.com/vi/abcdefghijk/hqdefault.jpg';
const playlistCover = 'https://lh3.googleusercontent.com/synthetic-playlist';
const t = (url, width, height) => ({url, width, height});
const flex = runs => ({musicResponsiveListItemFlexColumnRenderer: {text: {runs}}});
const albumLink = id => ({text: 'Album', navigationEndpoint: {browseEndpoint: {
  browseId: id, browseEndpointContextSupportedConfigs: {browseEndpointContextMusicConfig: {pageType: 'MUSIC_PAGE_TYPE_ALBUM'}}
}}});
const row = ({thumbnails, type, associatedAlbum, entryId='entry1'} = {}) => ({
  musicResponsiveListItemRenderer: {
    flexColumns: [flex([{text: 'Synthetic track', navigationEndpoint: {watchEndpoint: {
      videoId: 'abcdefghijk',
      ...(type ? {watchEndpointMusicSupportedConfigs: {watchEndpointMusicConfig: {musicVideoType: type}}} : {})
    }}}]), ...(associatedAlbum ? [flex([albumLink(associatedAlbum)])] : [])],
    playlistItemData: {videoId: 'abcdefghijk', playlistSetVideoId: entryId},
    ...(thumbnails ? {thumbnail: {musicThumbnailRenderer: {thumbnail: {thumbnails}}}} : {})
  }
});
const page = (cover, rows) => ({
  header: {musicResponsiveHeaderRenderer: {title: {runs: [{text: 'Synthetic collection'}]},
    thumbnail: {musicThumbnailRenderer: {thumbnail: {thumbnails: [t(cover, 544, 544)]}}}}},
  contents: {musicPlaylistShelfRenderer: {contents: rows}}
});
async function browse(id, response, legacy = false, continuation = null, optIn = true) {
  let requests = 0;
  const ctx = vm.createContext({
    URL, crypto, TextEncoder, window: {ytcfg: {get(key) {
      return {INNERTUBE_CONTEXT: {client: {}}, INNERTUBE_API_KEY: 'synthetic', LOGGED_IN: true}[key];
    }}},
    document: {cookie: 'SAPISID=synthetic-fixture-only'},
    fetch: async () => { requests++; return {ok: true, json: async () => response}; }
  });
  vm.runInContext(source + '\nthis.catalog = GoosicPersonalCatalog;', ctx);
  // Preserve the old public API, including the exact source-level Swift contract check.
  assert.ok(source.includes('async function mutate(operation, args)'));
  assert.ok(source.includes('return { browse, mutate, radio, parseRadio, membership };'));
  assert.deepEqual(Object.keys(ctx.catalog), ['browse', 'mutate', 'radio', 'parseRadio', 'membership']);
  assert.equal(ctx.catalog.browse.length, 4);
  const args = [id, '', continuation, 'tracks'];
  if (!legacy) args.push(optIn);
  assert.equal(typeof ctx.catalog.browse, 'function');
  const result = JSON.parse(await ctx.catalog.browse(...args));
  assert.equal(requests, 1, 'only stubbed browse, never a second lookup');
  return result;
}
(async () => {
  // An album's rows name neither their artist nor their album; its header speaks for them.
  const byArtist = page(albumCover, [row()]);
  Object.assign(byArtist.header.musicResponsiveHeaderRenderer, {
    subtitle: {runs: [{text: 'Album'}, {text: ' • '}, {text: '1997'}]},
    straplineTextOne: {runs: [{text: 'Synthetic artist', navigationEndpoint: {browseEndpoint: {
      browseId: 'UCsynthetic', browseEndpointContextSupportedConfigs: {browseEndpointContextMusicConfig: {pageType: 'MUSIC_PAGE_TYPE_ARTIST'}}
    }}}]}
  });
  const album = await browse('MPREalbum', byArtist);
  assert.equal(album.subtitle, 'Album • 1997 • Synthetic artist');
  assert.deepEqual(
    ['artist', 'artistId', 'album', 'albumId'].map(key => album.tracks[0][key]),
    ['Synthetic artist', 'UCsynthetic', 'Synthetic collection', 'MPREalbum']);
  const playlist = await browse('VLsynthetic', byArtist);
  assert.equal(playlist.tracks[0].artist, null, 'a playlist owner is not the artist of its songs');
  assert.equal(playlist.tracks[0].albumId, null);

  let result = await browse('MPREalbum', page(albumCover, [row()]));
  assert.equal(result.tracks[0].thumbnail, albumCover, 'album header supplies authoritative missing track artwork');
  assert.equal(result.tracks[0].videoId, 'abcdefghijk');
  assert.equal(result.tracks[0].entryId, 'entry1');
  assert.equal(result.tracks[0].artist, null, 'artwork-only changes');
  const legacyAlbum = await browse('MPREalbum', page(albumCover, [row()]), true);
  assert.equal(legacyAlbum.tracks[0].thumbnail, video, 'legacy album projection is unchanged');
  const explicitLegacy = await browse('MPREalbum', page(albumCover, [row()]), false, null, false);
  assert.deepEqual(explicitLegacy, legacyAlbum, 'omitting the fifth flag is identical to explicit false');
  const accidentalOptIn = await browse('MPREalbum', page(albumCover, [row()]), false, null, 'true');
  assert.deepEqual(accidentalOptIn, legacyAlbum, 'only boolean true opts into GPUI artwork');
  result = await browse('MPREalbum', page(albumCover, [row({thumbnails:[t(video,480,360)],type:'MUSIC_VIDEO_TYPE_ATV',associatedAlbum:'MPREalbum'})]));
  assert.equal(result.tracks[0].thumbnail, albumCover, 'same-album audio track may use its actual album cover instead of video still');

  result = await browse('VLPLplaylist', page(playlistCover, [row({thumbnails:[t(video, 480, 360), t(music, 120, 120)]})]));
  assert.equal(result.tracks[0].thumbnail, music, 'prefer actual row-provided square music art to larger video still');
  const legacy = await browse('VLPLplaylist', page(playlistCover, [row({thumbnails:[t(video,480,360),t(music,120,120)]})]), true);
  assert.equal(legacy.tracks[0].thumbnail, video, 'discontinued shells keep unchanged behavior');
  result = await browse('VLPLplaylist', page(playlistCover, [row()]));
  assert.equal(result.tracks[0].thumbnail, video, 'unknown artwork remains fallback, never collection cover');
  result = await browse('VLPLplaylist', page(playlistCover, [row({associatedAlbum:'MPREalbum',thumbnails:[t(video,480,360)]})]));
  assert.equal(result.tracks[0].thumbnail, video, 'album ID alone is not an artwork URL');
  result = await browse('VLPLplaylist', page(playlistCover, [row({thumbnails:[t(video,480,360), t('https://fakegoogleusercontent.com/spoof',120,120)]})]));
  assert.equal(result.tracks[0].thumbnail, video, 'host suffix spoof is not Music artwork');

  result = await browse('MPREalbum', page(albumCover, [row({associatedAlbum:'MPREother'})]));
  assert.equal(result.tracks[0].thumbnail, video, 'unrelated row cannot inherit this album cover');
  result = await browse('MPREalbum', page(albumCover, [row({type:'MUSIC_VIDEO_TYPE_OMV',thumbnails:[t(video,480,360),t(music,120,120)]})]));
  assert.equal(result.tracks[0].thumbnail, video, 'intentional video remains its own thumbnail');
  result = await browse('MPREalbum', page(albumCover, [row({thumbnails:[t(music,120,120)]})]));
  assert.equal(result.tracks[0].thumbnail, music, 'track-specific music art wins over album header');
  result = await browse('MPREalbum', page(albumCover, [row()]), false, 'cursor');
  assert.equal(result.tracks[0].thumbnail, video, 'no header inheritance across continuation');
  console.log('GPUI personal artwork fixtures passed');
})().catch(error => { console.error(error); process.exitCode=1; });
