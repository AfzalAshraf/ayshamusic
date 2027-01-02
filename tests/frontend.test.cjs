const assert = require('node:assert/strict');
const { test } = require('node:test');
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');
const script = fs.readFileSync(path.join(__dirname, '../src/index.html'), 'utf8').split('<script>')[1].split('</script>')[0];

function harness(connected = false, storage = new Map(), quoteStorage = new Map()) {
  const calls = [];
  const elements = new Map();
  const element = id => {
    if (!elements.has(id)) elements.set(id, {
      style: {}, value: 80, textContent: '', innerHTML: '', src: '', volume: 0.8,
      listeners: {}, attributes: {},
      classList: {
        values: new Set(),
        contains(name) { return this.values.has(name); },
        add(name) { this.values.add(name); },
        remove(name) { this.values.delete(name); },
        toggle(name, force) { if (force === undefined) force = !this.values.has(name); if (force) this.values.add(name); else this.values.delete(name); return force; },
      },
      currentTime: 0, paused: true, playCount: 0,
      pause() { this.paused = true; },
      load() { this.currentTime = 0; },
      removeAttribute(name) { if (name === 'src') this.src = ''; delete this.attributes[name]; },
      setAttribute(name, value) { this.attributes[name] = value; },
      addEventListener(name, callback) { this.listeners[name] = callback; },
      play() { this.played = true; this.paused = false; this.playCount++; return Promise.resolve(); },
    });
    return elements.get(id);
  };
  const context = vm.createContext({
    console, URLSearchParams, encodeURIComponent, navigator: {},
    document: { getElementById: element, querySelectorAll: () => [] },
    sessionStorage: {
      getItem(key) { return storage.get(key) || null; },
      setItem(key, value) { storage.set(key, value); },
    },
    localStorage: {
      getItem(key) { return quoteStorage.get(key) || null; },
      setItem(key, value) { quoteStorage.set(key, value); },
      removeItem(key) { quoteStorage.delete(key); },
    },
    setInterval() {}, setTimeout() {},
    fetch: async (url, opts) => {
      calls.push({ url, opts });
      return { ok: true, json: async () => url === '/api/bt/status' ? { connected } : { status: 'playing' } };
    },
  });
  // Disable only the page's initial network load; keep all production functions intact.
  vm.runInContext(script.replace("initializeNavigation();", ''), context);
  return { context, calls, element, storage, quoteStorage };
}

const track = { id: 'abc', title: 'Song & title', artist: 'Artist', url: 'https://www.youtube.com/watch?v=abc' };

test('audio source is a proxy URL without JSON fetching', async () => {
  const h = harness();
  assert.equal(await h.context.getStreamUrl(track), '/api/stream?url=' + encodeURIComponent(track.url));
  assert.equal(h.calls.length, 0);
});

test('browser playback uses query parameters and browser mode', async () => {
  const h = harness();
  await h.context.playSong(track);
  const play = h.calls.find(call => call.url.startsWith('/api/play?'));
  assert.ok(play);
  const params = new URLSearchParams(play.url.split('?')[1]);
  assert.equal(params.get('mode'), 'browser');
  assert.equal(params.get('title'), track.title);
  assert.equal(play.opts.body, undefined);
  assert.equal(h.calls.some(call => call.url.startsWith('/api/stream')), false);
  assert.equal(h.element('audio-player').src, '/api/stream?url=' + encodeURIComponent(track.url));
  assert.equal(h.element('audio-player').played, true);
});

test('connected server Bluetooth does not steal browser playback', async () => {
  const h = harness(true);
  await h.context.playSong(track);
  const play = h.calls.find(call => call.url.startsWith('/api/play?'));
  assert.equal(new URLSearchParams(play.url.split('?')[1]).get('mode'), 'browser');
  assert.equal(h.calls.some(call => call.url === '/api/bt/status'), false);
  assert.equal(h.element('audio-player').played, true);
});

test('speaker playback still requires an explicit output request', async () => {
  const h = harness(true);
  await h.context.playSong(track, { mode: 'bt' });
  assert.equal(new URLSearchParams(h.calls[0].url.split('?')[1]).get('mode'), 'bt');
  assert.notEqual(h.element('audio-player').played, true);
});

test('disconnect uses the disconnect endpoint', async () => {
  const h = harness();
  await h.context.disconnectBT();
  assert.equal(h.calls[0].url, '/api/bt/disconnect');
});

test('HTTP failures are not silently converted to empty JSON', async () => {
  const h = harness();
  h.context.fetch = async () => ({ ok: false, status: 400, text: async () => 'invalid request' });
  await assert.rejects(h.context.api('POST', '/api/play', track), /Request failed \(HTTP 400\)/);
});

test('Bluetooth script errors appear in the interface', async () => {
  const h = harness();
  h.context.fetch = async () => ({ ok: true, json: async () => ({ error: 'script missing' }) });
  await h.context.scanBluetooth();
  assert.equal(h.element('bt-device-text').textContent, 'script missing');
});


test('Next consumes returned track without posting play a second time', async () => {
  const h = harness();
  h.context.fetch = async (url, opts) => {
    h.calls.push({ url, opts });
    return { ok: true, json: async () => ({ status: 'playing', mode: 'browser', track }) };
  };
  await h.context.nextTrack();
  assert.deepEqual(h.calls.map(call => call.url), ['/api/next']);
  assert.equal(h.element('audio-player').played, true);
});

test('Previous uses the same single navigation transaction', async () => {
  const h = harness();
  h.context.fetch = async (url, opts) => {
    h.calls.push({ url, opts });
    return { ok: true, json: async () => ({ status: 'playing', mode: 'browser', track }) };
  };
  await h.context.prevTrack();
  assert.deepEqual(h.calls.map(call => call.url), ['/api/prev']);
});

test('missing previous track shows an error without replacing audio', async () => {
  const h = harness();
  h.element('audio-player').src = 'current';
  h.context.fetch = async () => ({ ok: true, json: async () => ({ status: 'failed', error: 'No previous track' }) });
  await h.context.prevTrack();
  assert.equal(h.element('audio-player').src, 'current');
  assert.equal(h.element('time-display').textContent, 'No previous track');
});

test('navigation is single flight while a request is pending', async () => {
  const h = harness();
  let finish;
  h.context.fetch = (url, opts) => {
    h.calls.push({ url, opts });
    return new Promise(resolve => { finish = () => resolve({ ok: true, json: async () => ({ mode: 'browser', track }) }); });
  };
  const first = h.context.nextTrack();
  await h.context.nextTrack();
  assert.equal(h.calls.length, 1);
  finish();
  await first;
});

test('play/pause changes SVG symbol and accessible label together', () => {
  const h = harness();
  h.context.setPlayingState(true);
  assert.match(h.element('play-svg').innerHTML, /#pause/);
  assert.equal(h.element('play-toggle').attributes['aria-label'], 'Pause');
  h.context.setPlayingState(false);
  assert.match(h.element('play-svg').innerHTML, /#play/);
  assert.equal(h.element('play-toggle').attributes['aria-label'], 'Play');
});

test('volume states reference distinct local SVG symbols', () => {
  const h = harness();
  for (const [value, name] of [[0, 'volume-off'], [30, 'volume-low'], [80, 'volume-high']]) {
    h.context.updateVolumeIcon(value);
    assert.match(h.element('volume-svg').innerHTML, new RegExp('#' + name));
  }
});


test('Stop then Play restarts the selected browser track from the soundtrack card', async () => {
  const h = harness();
  await h.context.playSong(track);
  await h.context.stopPlay();
  assert.equal(h.element('audio-player').paused, true);
  assert.equal(h.element('audio-player').src, '');
  await h.context.togglePlay();
  assert.equal(h.element('audio-player').playCount, 2);
  assert.equal(h.element('audio-player').src, '/api/stream?url=' + encodeURIComponent(track.url));
  assert.equal(h.calls.filter(call => call.url.startsWith('/api/play?')).length, 2);
  assert.equal(h.calls.some(call => call.url === '/api/resume'), false);
});

test('repeated Stop remains restartable without losing the selected song', async () => {
  const h = harness();
  await h.context.playSong(track);
  await h.context.stopPlay();
  await h.context.stopPlay();
  await h.context.togglePlay();
  assert.equal(h.element('audio-player').playCount, 2);
  assert.equal(h.element('hero-title').textContent, track.title);
});

test('Pause then Play resumes without creating another track registration', async () => {
  const h = harness();
  await h.context.playSong(track);
  await h.context.togglePlay();
  assert.equal(h.element('audio-player').paused, true);
  await h.context.togglePlay();
  assert.equal(h.element('audio-player').paused, false);
  assert.equal(h.calls.filter(call => call.url.startsWith('/api/play?')).length, 1);
  assert.equal(h.calls.filter(call => call.url === '/api/resume').length, 1);
});

test('Bluetooth Stop then Play starts mpv again rather than resuming a dead process', async () => {
  const h = harness(true);
  await h.context.playSong(track, { mode: 'bt' });
  await h.context.stopPlay();
  await h.context.togglePlay();
  assert.equal(h.calls.filter(call => call.url.startsWith('/api/play?')).length, 2);
  assert.equal(h.calls.some(call => call.url === '/api/resume'), false);
  assert.equal(h.element('audio-player').playCount, 0);
});

test('Play with no selected song still asks the listener to choose one', async () => {
  const h = harness();
  await h.context.togglePlay();
  assert.equal(h.element('time-display').textContent, 'Select a song first');
  assert.equal(h.calls.length, 0);
});

test('failed restart keeps Play available instead of pretending audio started', async () => {
  const h = harness();
  await h.context.playSong(track);
  await h.context.stopPlay();
  h.context.fetch = async () => ({ ok: true, json: async () => ({ status: 'failed', error: 'Downloader unavailable' }) });
  await h.context.togglePlay();
  assert.equal(h.element('play-toggle').attributes['aria-label'], 'Play');
  assert.equal(h.element('audio-player').playCount, 2, 'Tap starts media immediately, but failed registration cancels it');
  assert.equal(h.element('audio-player').paused, true);
  assert.equal(h.element('audio-player').src, '');
  assert.equal(h.element('time-display').textContent, 'Downloader unavailable');
});

test('browser Stop remains locally stopped if its server notification fails', async () => {
  const h = harness();
  await h.context.playSong(track);
  h.context.fetch = async () => { throw new Error('Network unavailable'); };
  await h.context.stopPlay();
  assert.equal(h.element('audio-player').paused, true);
  assert.equal(h.element('audio-player').src, '');
  assert.equal(h.element('play-toggle').attributes['aria-label'], 'Play');
  assert.match(h.element('time-display').textContent, /Stopped on this device; server update failed/);
});


test('Stop then refresh restores the selected song without autoplay and Play restarts it', async () => {
  const original = harness();
  await original.context.playSong(track);
  await original.context.stopPlay();
  const refreshed = harness(false, original.storage);
  assert.equal(refreshed.element('hero-title').textContent, track.title);
  assert.equal(refreshed.element('full-artist').textContent, track.artist);
  assert.equal(refreshed.element('audio-player').playCount, 0);
  assert.equal(refreshed.element('play-toggle').attributes['aria-label'], 'Play');
  await refreshed.context.togglePlay();
  assert.equal(refreshed.element('audio-player').playCount, 1);
  assert.equal(refreshed.calls.filter(call => call.url.startsWith('/api/play?')).length, 1);
  assert.equal(refreshed.calls.some(call => call.url === '/api/resume'), false);
});

test('refresh during browser playback is restartable, not falsely playing from global status', async () => {
  const original = harness();
  await original.context.playSong(track);
  const refreshed = harness(false, original.storage);
  refreshed.context.fetch = async () => ({ ok: true, json: async () => ({ current_track: track, is_playing: true, volume: 0.8 }) });
  await refreshed.context.pollStatus();
  assert.equal(refreshed.element('play-toggle').attributes['aria-label'], 'Play');
  assert.equal(refreshed.element('audio-player').src, '');
  await refreshed.context.togglePlay();
  assert.equal(refreshed.element('audio-player').playCount, 1);
});

test('polling does not replace this tabs selected song with another devices song', async () => {
  const h = harness();
  await h.context.playSong(track);
  await h.context.stopPlay();
  h.context.fetch = async () => ({ ok: true, json: async () => ({ current_track: { ...track, id: 'other', title: 'Other device' }, is_playing: true }) });
  await h.context.pollStatus();
  assert.equal(h.element('hero-title').textContent, track.title);
  assert.equal(h.element('full-title').textContent, track.title);
  assert.equal(h.element('play-toggle').attributes['aria-label'], 'Play');
});

test('corrupt and unavailable tab storage do not prevent playback', async () => {
  for (const storage of [new Map([['aysha.selection.v1', '{broken']]), {
    get() { throw new Error('Storage denied'); }, set() { throw new Error('Storage full'); },
  }]) {
    const h = harness(false, storage);
    await h.context.playSong(track);
    await h.context.stopPlay();
    await h.context.togglePlay();
    assert.equal(h.element('audio-player').playCount, 2);
  }
});


test('restored selection supplies valid artwork to Chromium MediaSession', async () => {
  const original = harness();
  await original.context.playSong(track);
  const refreshed = harness(false, original.storage);
  refreshed.context.navigator.mediaSession = { setActionHandler() {}, setPositionState() {} };
  refreshed.context.MediaMetadata = function(data) {
    assert.equal(typeof data.artwork[0].src, 'string');
    Object.assign(this, data);
  };
  refreshed.context.restoreSelection();
  await refreshed.context.togglePlay();
  assert.equal(refreshed.element('audio-player').playCount, 1);
  assert.equal(refreshed.context.navigator.mediaSession.metadata.title, track.title);
  assert.equal(new URLSearchParams(refreshed.calls.find(call => call.url.startsWith('/api/play?')).url.split('?')[1]).get('thumbnail'), 'https://img.youtube.com/vi/abc/hqdefault.jpg');
});

test('refresh restores a prior speaker song for browser playback without autoplay', async () => {
  const original = harness(true);
  await original.context.playSong(track, { mode: 'bt' });
  await original.context.stopPlay();
  const refreshed = harness(true, original.storage);
  assert.notEqual(refreshed.element('full-output').textContent, 'Home Bluetooth speaker');
  assert.equal(refreshed.element('audio-player').playCount, 0);
  await refreshed.context.togglePlay();
  assert.equal(new URLSearchParams(refreshed.calls[0].url.split('?')[1]).get('mode'), 'browser');
  assert.equal(refreshed.calls.some(call => call.url === '/api/resume'), false);
  assert.equal(refreshed.element('audio-player').playCount, 1);
});

test('invalid saved selection schema is ignored without breaking the empty player', () => {
  for (const saved of [null, {}, { mode: 'bt', track: {} }, { mode: 'browser', track: { ...track, url: 'javascript:alert(1)' } }, { mode: 'browser', track: { ...track, title: 'x'.repeat(501) } }]) {
    const h = harness(false, new Map([['aysha.selection.v1', JSON.stringify(saved)]]));
    h.context.syncNowPlaying();
    assert.equal(h.element('full-artist').textContent, 'Choose a song from Home or Explore.');
    assert.equal(h.element('audio-player').playCount, 0);
  }
});


test('Quotes browsing is local, untailored by default, and writes no viewing data', () => {
  const h = harness();
  h.context.initializeQuotes();
  assert.equal(h.element('quote-personalize').checked, false);
  assert.equal(h.element('quote-more').disabled, true);
  assert.match(h.element('quote-text').textContent, /earn tenderness/);
  const first = h.element('quote-text').textContent;
  h.context.nextQuote(() => 0);
  assert.notEqual(h.element('quote-text').textContent, first);
  h.context.filterQuotes('rest');
  assert.equal(h.element('quote-category-label').textContent, 'Rest');
  assert.equal(h.quoteStorage.size, 0);
  assert.equal(h.calls.length, 0);
});

test('saved quotes survive reload, can be unsaved, and have an honest empty state', () => {
  const h = harness();
  h.context.initializeQuotes();
  h.context.toggleQuoteSave();
  assert.equal(h.element('quote-save').attributes['aria-pressed'], 'true');
  const refreshed = harness(false, new Map(), h.quoteStorage);
  refreshed.context.initializeQuotes();
  assert.equal(refreshed.element('quote-saved-count').textContent, 1);
  refreshed.context.filterQuotes('saved');
  assert.equal(refreshed.element('quote-save-label').textContent, 'Saved');
  refreshed.context.toggleQuoteSave();
  assert.equal(refreshed.element('quote-saved-count').textContent, 0);
  assert.equal(refreshed.element('quote-next').disabled, true);
  assert.match(refreshed.element('quote-text').textContent, /Save a message/);
});

test('explicit opt-in alone enables preference weighting and turning it off stops it', () => {
  const h = harness();
  h.context.initializeQuotes();
  h.context.toggleQuoteSave();
  const weight = () => vm.runInContext('quoteWeight(comfortQuotes[0])', h.context);
  assert.equal(weight(), 1);
  h.context.moreQuotesLikeThis();
  assert.equal(weight(), 1);
  h.context.setQuotePersonalization(true);
  assert.equal(weight(), 3);
  h.context.moreQuotesLikeThis();
  assert.equal(weight(), 4);
  h.context.setQuotePersonalization(false);
  assert.equal(weight(), 1);
  assert.equal(h.element('quote-more').disabled, true);
  const saved = JSON.parse(h.quoteStorage.get('aysha.comfort.v1'));
  assert.deepEqual(Object.keys(saved).sort(), ['more', 'personalize', 'saved', 'version']);
});

test('weighted selection responds to explicit choices while retaining variety', () => {
  const h = harness();
  h.context.initializeQuotes();
  h.context.toggleQuoteSave();
  const countLove = enabled => {
    h.context.setQuotePersonalization(enabled);
    let count = 0;
    for (let n = 0; n < 200; n++) {
      vm.runInContext("quoteState.currentId = 'rest-1'; quoteState.category = 'all'", h.context);
      h.context.nextQuote(() => (n + 0.5) / 200);
      if (h.element('quote-category-label').textContent === 'Love') count++;
    }
    return count;
  };
  const baseline = countLove(false);
  const tailored = countLove(true);
  assert.ok(tailored > baseline, `${tailored} must exceed ${baseline}`);
  assert.ok(tailored < 200, 'Other categories remain in the mix');
});

test('quote reset deletes the dedicated record without touching music selection', async () => {
  const h = harness();
  await h.context.playSong(track);
  const music = h.storage.get('aysha.selection.v1');
  const playCalls = h.calls.length;
  h.context.initializeQuotes();
  h.context.toggleQuoteSave();
  h.context.setQuotePersonalization(true);
  h.context.resetQuotePreferences();
  assert.equal(h.quoteStorage.has('aysha.comfort.v1'), false);
  assert.equal(h.element('quote-personalize').checked, false);
  assert.equal(h.element('quote-saved-count').textContent, 0);
  assert.equal(h.storage.get('aysha.selection.v1'), music);
  assert.equal(h.calls.length, playCalls);
  assert.equal(h.element('audio-player').paused, false);
});

test('malformed or unavailable quote storage never breaks navigation or in-memory choices', () => {
  for (const quoteStorage of [new Map([['aysha.comfort.v1', '{bad']]), {
    get() { throw Error('Denied'); }, set() { throw Error('Full'); }, delete() { throw Error('Denied'); },
  }]) {
    const h = harness(false, new Map(), quoteStorage);
    h.context.initializeQuotes();
    h.context.filterQuotes('courage');
    h.context.toggleQuoteSave();
    h.context.setQuotePersonalization(true);
    h.context.moreQuotesLikeThis();
    assert.equal(h.element('quote-category-label').textContent, 'Courage');
    h.context.resetQuotePreferences();
    assert.equal(h.element('quote-saved-count').textContent, 0);
    assert.equal(h.element('quote-personalize').checked, false);
  }
});

test('quote storage filters unknown IDs and unbounded preference values', () => {
  const data = { version: 1, saved: ['love-1', 'love-1', '<script>'], personalize: 'true', more: { love: 999, rest: 3, unknown: 4 } };
  const h = harness(false, new Map(), new Map([['aysha.comfort.v1', JSON.stringify(data)]]));
  h.context.initializeQuotes();
  assert.equal(h.element('quote-saved-count').textContent, 1);
  assert.equal(h.element('quote-personalize').checked, false);
  assert.equal(vm.runInContext('quoteState.more.love || 0', h.context), 0);
  assert.equal(vm.runInContext('quoteState.more.rest', h.context), 3);
});

test('full-player favorite is disabled without a selection and makes no request', async () => {
  const h = harness();
  h.context.syncNowPlaying();
  assert.equal(h.element('full-favorite').disabled, true);
  await h.context.toggleCurrentFavorite();
  assert.equal(h.calls.length, 0);
});

test('full-player heart uses existing favorites endpoints, updates state and preserves audio', async () => {
  const h = harness();
  h.context.renderGrid = () => {};
  await h.context.playSong(track);
  h.context.fetch = async (url, opts) => {
    h.calls.push({ url, opts });
    return { ok: true, json: async () => url === '/api/liked' ? [] : { status: 'ok' } };
  };
  const source = h.element('audio-player').src;
  const playCount = h.element('audio-player').playCount;
  await h.context.toggleCurrentFavorite();
  const like = h.calls.find(c => c.url === '/api/like');
  assert.equal(JSON.parse(like.opts.body).id, track.id);
  assert.equal(typeof JSON.parse(like.opts.body).thumbnail, 'string');
  assert.equal(h.element('full-favorite').attributes['aria-pressed'], 'true');
  assert.equal(h.element('full-favorite').attributes['aria-label'], 'Remove from favorites');
  assert.ok(h.element('full-favorite').classList.contains('liked'));
  await h.context.toggleCurrentFavorite();
  assert.ok(h.calls.some(c => c.url === '/api/unlike'));
  assert.equal(h.element('full-favorite').attributes['aria-pressed'], 'false');
  assert.equal(h.element('audio-player').src, source);
  assert.equal(h.element('audio-player').playCount, playCount);
});

test('favorite failures stay unselected and report an error instead of false success', async () => {
  const h = harness();
  h.context.renderGrid = () => {};
  await h.context.playSong(track);
  h.context.fetch = async url => ({ ok: true, json: async () => url === '/api/liked' ? [] : { status: 'failed', error: 'Offline' } });
  await h.context.toggleCurrentFavorite();
  assert.equal(h.element('full-favorite').attributes['aria-pressed'], 'false');
  assert.equal(h.element('full-favorite').disabled, false);
  assert.match(h.element('full-action-status').textContent, /Offline/);
});

test('favorite requests are single flight and pending changes do not like the next track', async () => {
  const h = harness();
  h.context.renderGrid = () => {};
  await h.context.playSong(track);
  h.context.fetch = async () => ({ ok: true, json: async () => [] });
  await h.context.refreshFavorites();
  let finish;
  let writes = 0;
  h.context.fetch = () => { writes++; return new Promise(resolve => { finish = () => resolve({ ok: true, json: async () => ({ status: 'liked' }) }); }); };
  const first = h.context.toggleCurrentFavorite();
  assert.equal(h.element('full-favorite').disabled, true);
  await h.context.toggleCurrentFavorite();
  assert.equal(writes, 1);
  vm.runInContext("state.current_track = { id: 'next', title: 'Next track' };", h.context);
  h.context.syncNowPlaying();
  finish();
  await first;
  assert.equal(h.element('full-favorite').attributes['aria-pressed'], 'false');
  assert.equal(vm.runInContext("state.liked[0].id", h.context), track.id);
});

test('favorites loaded from server update the full-player heart', async () => {
  const h = harness();
  await h.context.playSong(track);
  h.context.fetch = async () => ({ ok: true, json: async () => [track] });
  await h.context.refreshFavorites();
  assert.equal(h.element('full-favorite').attributes['aria-pressed'], 'true');
});

test('natural end asks about the completed song and continues autoplay without waiting', async () => {
  const h = harness();
  await h.context.playSong(track);
  let advances = 0;
  h.context.nextTrack = () => { advances++; vm.runInContext("state.current_track = {id:'next', title:'Next song'}", h.context); };
  h.element('audio-player').listeners.ended();
  assert.equal(advances, 1);
  assert.equal(h.element('song-rating').hidden, false);
  assert.equal(h.element('song-rating-title').textContent, track.title);
  h.context.rateCompletedSong(4);
  const stored = JSON.parse(h.quoteStorage.get('aysha.song-ratings.v1'));
  assert.deepEqual(stored.entries, [{ id: track.id, title: track.title, rating: 4 }]);
  assert.equal(h.element('song-rating').hidden, true);
  assert.match(h.element('song-ratings-list').innerHTML, /4\/5/);
});

test('rated songs skip prompts after reload; dismissing alone does not rate a song', () => {
  const h = harness();
  assert.equal(h.context.askForSongRating(track), true);
  h.context.dismissSongRating();
  assert.equal(h.quoteStorage.size, 0);
  assert.equal(h.context.askForSongRating(track), true);
  h.context.rateCompletedSong(5);
  const refreshed = harness(false, new Map(), h.quoteStorage);
  assert.equal(refreshed.context.askForSongRating(track), false);
  assert.equal(vm.runInContext('songRatings.pending', refreshed.context), null);
});

test('stop, skip and invalid ratings do not save ratings or prompt', async () => {
  const h = harness();
  await h.context.playSong(track);
  await h.context.stopPlay();
  h.element('audio-player').listeners.ended();
  assert.equal(vm.runInContext('songRatings.pending', h.context), null);
  await h.context.nextTrack();
  assert.equal(h.quoteStorage.has('aysha.song-ratings.v1'), false);
  h.context.askForSongRating(track);
  for (const rating of [0, 6, 2.5, '5', NaN]) h.context.rateCompletedSong(rating);
  assert.equal(h.quoteStorage.has('aysha.song-ratings.v1'), false);
});

test('rating prompt remains accessible inside the modal and returns outside when closed', () => {
  const h = harness();
  h.context.askForSongRating(track);
  h.element('now-playing').open = true;
  h.context.renderRatingPrompt();
  assert.equal(h.element('song-rating').hidden, true);
  assert.equal(h.element('full-song-rating').hidden, false);
  h.element('now-playing').open = false;
  h.element('now-playing').listeners.close();
  assert.equal(h.element('song-rating').hidden, false);
});

test('unavailable rating storage works for this page and reports failed persistence honestly', () => {
  const store = { get() { throw Error('Denied'); }, set() { throw Error('Full'); }, delete() { throw Error('Denied'); } };
  const h = harness(false, new Map(), store);
  h.context.askForSongRating(track);
  h.context.rateCompletedSong(3);
  assert.equal(h.context.askForSongRating(track), false);
  assert.match(h.element('full-action-status').textContent, /page only/);
  h.context.clearSongRatings();
  assert.match(h.element('full-action-status').textContent, /may return/);
});

test('malformed rating data is bounded, sanitized and rendered as text', () => {
  const data = { version: 1, entries: [
    { id: 'abc', title: '<script>bad</script>', rating: 4 },
    { id: 'abc', title: 'duplicate', rating: 5 },
    { id: 'bad', title: 'Bad score', rating: 99 },
  ] };
  const h = harness(false, new Map(), new Map([['aysha.song-ratings.v1', JSON.stringify(data)]]));
  h.context.renderSongRatings();
  assert.equal(h.element('song-ratings-count').textContent, 1);
  assert.ok(h.element('song-ratings-list').innerHTML.includes('&lt;script&gt;'));
  assert.ok(!h.element('song-ratings-list').innerHTML.includes('<script>'));
});

test('rating capacity keeps existing ratings instead of evicting them and asking again', () => {
  const h = harness();
  h.context.initializeSongRatings();
  vm.runInContext("songRatings.entries = Array.from({length:1000}, (_,i) => ({id:'song-'+i,title:'Song '+i,rating:4}));", h.context);
  h.context.askForSongRating(track);
  h.context.rateCompletedSong(5);
  assert.equal(vm.runInContext('songRatings.entries.length', h.context), 1000);
  assert.equal(h.context.askForSongRating({ id: 'song-0', title: 'Song 0' }), false);
  assert.match(h.element('full-action-status').textContent, /1,000 ratings/);
});

test('deleting ratings leaves quote preferences and music selection alone', async () => {
  const h = harness();
  await h.context.playSong(track);
  h.context.initializeQuotes();
  h.context.toggleQuoteSave();
  const quoteChoices = h.quoteStorage.get('aysha.comfort.v1');
  const music = h.storage.get('aysha.selection.v1');
  h.context.askForSongRating(track);
  h.context.rateCompletedSong(2);
  h.context.clearSongRatings();
  assert.equal(h.quoteStorage.has('aysha.song-ratings.v1'), false);
  assert.equal(h.quoteStorage.get('aysha.comfort.v1'), quoteChoices);
  assert.equal(h.storage.get('aysha.selection.v1'), music);
  assert.equal(h.context.askForSongRating(track), true);
});

function introHarness() {
  const h = harness();
  let now = 1000;
  let tick;
  let cleared = 0;
  let focused = 0;
  h.context.Date = { now: () => now };
  h.context.setInterval = fn => { tick = fn; return 123; };
  h.context.clearInterval = id => { assert.equal(id, 123); cleared++; };
  h.context.document.activeElement = { focus() { focused++; } };
  const dialog = h.element('love-intro');
  dialog.showModal = () => { dialog.open = true; };
  dialog.close = () => { dialog.open = false; };
  return { ...h, advance(ms) { now += ms; tick(); }, cleared: () => cleared, focused: () => focused };
}

test('love-letter opening presents three two-line verses for five seconds each and reveals at 15s', () => {
  const h = introHarness();
  h.context.startLoveIntro();
  assert.equal(h.element('love-intro').open, true);
  assert.match(h.element('love-intro-lines').innerHTML, /In the quiet/);
  assert.equal((h.element('love-intro-lines').innerHTML.match(/<p>/g) || []).length, 2);
  assert.equal(h.element('love-intro-progress').style.width, '0%');
  h.advance(4999);
  assert.match(h.element('love-intro-lines').innerHTML, /In the quiet/);
  h.advance(1);
  assert.match(h.element('love-intro-lines').innerHTML, /A little world/);
  h.advance(5000);
  assert.match(h.element('love-intro-lines').innerHTML, /Every note/);
  h.advance(4999);
  assert.equal(h.element('love-intro').open, true);
  h.advance(1);
  assert.equal(h.element('love-intro').open, false);
  assert.equal(h.cleared(), 1);
  assert.equal(h.focused(), 1);
  assert.equal(h.calls.length, 0);
  assert.equal(h.element('audio-player').playCount, 0);
  assert.equal(h.quoteStorage.size, 0);
  assert.equal(h.storage.size, 0);
});

test('Skip/Escape clean up letter timers and never resume the intro from a stale tick', () => {
  const h = introHarness();
  h.context.startLoveIntro();
  h.element('love-intro').listeners.cancel();
  assert.equal(h.element('love-intro').open, false);
  assert.equal(h.cleared(), 1);
  h.context.finishLoveIntro();
  assert.equal(h.cleared(), 1);
  assert.equal(h.focused(), 1);
});

test('throttled background opening closes on return instead of delaying all verses', () => {
  const h = introHarness();
  h.context.startLoveIntro();
  h.advance(60000);
  assert.equal(h.element('love-intro').open, false);
  assert.equal(h.cleared(), 1);
});

test('unsupported native dialog leaves the normal player usable without a timer', () => {
  const h = harness();
  let timers = 0;
  h.context.setInterval = () => timers++;
  h.context.startLoveIntro();
  assert.equal(timers, 0);
  assert.notEqual(h.element('love-intro').open, true);
});

function heartEffectsHarness() {
  const h = harness();
  const timers = new Map();
  let timerId = 0;
  const nodes = [];
  const listeners = {};
  const preference = { matches: false };
  h.context.clearTimeout = id => timers.delete(id);
  h.context.setTimeout = fn => { const id = ++timerId; timers.set(id, fn); return id; };
  h.context.document.addEventListener = (name, fn, options) => { listeners[name] = { fn, options }; };
  h.context.matchMedia = () => preference;
  h.context.document.createElement = () => {
    const p = { style: { setProperty(name, value) { this[name] = value; } }, listeners: {},
      classList: { values: new Set(), add(name) { this.values.add(name); }, remove(name) { this.values.delete(name); }, contains(name) { return this.values.has(name); } },
      getBoundingClientRect() { return { left: 20, top: 30, width: 300, height: 300 }; },
      addEventListener(name, fn) { this.listeners[name] = fn; },
      remove() { this.removed = true; },
    };
    nodes.push(p);
    return p;
  };
  for (const id of ['heart-effects-page', 'heart-effects-intro', 'heart-effects-player']) {
    h.element(id).appendChild = particle => { particle.host = id; };
  }
  h.context.initializeHeartEffects();
  return { ...h, get particles() { return nodes.filter(p => p.className.startsWith('heart-particle')); }, get fields() { return nodes.filter(p => p.className === 'heart-reveal'); }, timers, listeners, preference, event: (extra = {}) => ({ clientX: 90, clientY: 100, detail: 1, button: 0, pointerType: 'mouse', buttons: 0, target: { closest: () => null }, ...extra }) };
}

test('click/tap launches twelve small red butterflies from revealed tiles without network/storage/audio', () => {
  const h = heartEffectsHarness();
  h.context.heartPointerClick(h.event());
  assert.equal(h.particles.length, 17);
  assert.equal(h.timers.size, 18);
  assert.ok(h.particles.every(p => p.host === 'heart-effects-page' && p.innerHTML.includes('/icons.svg#heart')));
  for (const p of h.particles.filter(p => p.className.includes('is-butterfly'))) {
    assert.equal(Number.parseFloat(p.style.left) % 20, 10);
    assert.equal(Number.parseFloat(p.style.top) % 20, 10);
    assert.ok(Math.abs(Number.parseFloat(p.style.left) - 90) <= 30);
    assert.ok(Math.abs(Number.parseFloat(p.style.top) - 100) <= 30);
    assert.ok(p.className.includes('is-butterfly'));
    assert.equal(p.style['--heart-color'], '#ed304b');
    assert.ok(parseFloat(p.style['--heart-lift']) <= -180);
    assert.ok(parseFloat(p.style['--heart-life']) >= 2200 && parseFloat(p.style['--heart-life']) <= 2800);
    assert.ok(parseFloat(p.style['--heart-flap']) >= 150);
    assert.ok(parseFloat(p.style['--heart-size']) >= 12 && parseFloat(p.style['--heart-size']) < 16);
  }
  assert.equal(h.fields.length, 1);
  assert.equal(new Set(h.particles.filter(p => p.className.includes('is-butterfly')).map(p => p.style.left + ',' + p.style.top)).size, 6, 'Butterflies lift from several revealed tiles');
  assert.equal(h.calls.length, 0);
  assert.equal(h.quoteStorage.size + h.storage.size, 0);
  assert.equal(h.element('audio-player').playCount, 0);
  assert.equal(h.listeners.click.options.passive, true);
});

test('butterfly hearts use native-dialog layers and survive closing the intro or player', () => {
  const h = heartEffectsHarness();
  h.element('love-intro').open = true;
  h.context.heartPointerClick(h.event());
  assert.ok(h.particles.every(p => p.host === 'heart-effects-intro'));
  h.element('love-intro').open = false;
  h.element('love-intro').listeners.close();
  assert.ok(h.particles.every(p => p.host === 'heart-effects-page'));
  h.element('now-playing').open = true;
  h.context.relocateHeartEffects();
  assert.ok(h.particles.every(p => p.host === 'heart-effects-player'));
  h.element('now-playing').open = false;
  h.element('now-playing').listeners.close();
  assert.ok(h.particles.every(p => p.host === 'heart-effects-page'));
  assert.equal(h.timers.size, 17);
});

test('keyboard, secondary clicks and form editing do not launch butterflies', () => {
  const h = heartEffectsHarness();
  h.context.heartPointerClick(h.event({ detail: 0, clientX: 0, clientY: 0 }));
  h.context.heartPointerClick(h.event({ button: 2 }));
  h.context.heartPointerClick(h.event({ target: { closest: () => ({}) } }));
  assert.equal(h.particles.length, 0);
  assert.equal(typeof h.listeners.pointermove.fn, 'function', 'Hover adds reveal, but clicks do not depend on it');
});

test('butterfly flights are capped and removed on animationend or fallback', () => {
  const h = heartEffectsHarness();
  for (let i = 0; i < 100; i++) h.context.spawnHeartParticle(12, 25);
  assert.equal(h.particles.filter(p => !p.removed).length, 32);
  assert.equal(h.timers.size, 32);
  h.particles.at(-1).listeners.animationend({target: h.particles.at(-1)});
  assert.equal(h.timers.size, 31);
  for (const callback of [...h.timers.values()]) callback();
  assert.equal(h.timers.size, 0);
  assert.ok(h.particles.every(p => p.removed));
});

test('explicit always-on hearts ignore reduced motion but hidden pages still stop work', () => {
  const h = heartEffectsHarness();
  h.preference.matches = true;
  h.context.heartPointerClick(h.event());
  assert.equal(h.particles.length, 17);
  assert.equal(h.timers.size, 18);
  h.preference.matches = false;
  h.context.heartPointerClick(h.event());
  assert.equal(h.particles.length, 34);
  h.context.document.hidden = true;
  h.listeners.visibilitychange.fn();
  assert.equal(h.timers.size, 0);
  h.context.heartPointerClick(h.event());
  assert.equal(h.particles.length, 34);
});

test('butterfly initialization is idempotent and invalid coordinates never create nodes', () => {
  const h = heartEffectsHarness();
  h.context.document.addEventListener = () => { throw new Error('Duplicate listener'); };
  h.context.initializeHeartEffects();
  h.context.spawnHeartParticle(NaN, 10);
  h.context.spawnHeartParticle(10, Infinity);
  assert.equal(h.particles.length, 0);
});

test('touch pointerout never cancels newly launched flights', () => {
  const h = heartEffectsHarness();
  h.context.heartPointerClick(h.event({ pointerType: 'touch' }));
  h.listeners.pointerout.fn({ pointerType: 'touch', relatedTarget: null });
  assert.equal(h.particles.filter(p => !p.removed).length, 17);
  assert.equal(h.timers.size, 18);
});

test('butterfly flight and red spotlight CSS coexist', () => {
  const source = fs.readFileSync(path.join(__dirname, '../src/index.html'), 'utf8');
  assert.ok(source.includes('@keyframes heart-flight'));
  assert.ok(source.includes('@keyframes heart-flutter'));
  assert.ok(source.includes('rotateY('));
  assert.ok(!source.includes('heart-constellation'));
  assert.ok(source.includes('revealHeartField'));
  assert.ok(source.includes('color:#ed304b'));
});


test('embedded-preview coordinate clicks with detail zero still launch butterfly hearts', () => {
  const h = heartEffectsHarness();
  h.context.heartPointerClick(h.event({ detail: 0, clientX: 130, clientY: 220 }));
  assert.equal(h.particles.length, 17);
  assert.ok(h.particles.filter(p => p.className.includes('is-butterfly')).every(p => Number.parseFloat(p.style.left) % 20 === 10 && Number.parseFloat(p.style.top) % 20 === 10));
});

test('hover reveals a stationary tile pattern with bounded butterflies and no growing field nodes', () => {
  const h = heartEffectsHarness();
  let now = 1000;
  h.context.Date = { now: () => now };
  h.context.heartPointerMove(h.event());
  assert.equal(h.fields.length, 1);
  assert.equal(h.particles.length, 2);
  assert.ok(h.particles.every(p => p.className.includes('hover-butterfly')));
  const field = h.fields[0];
  assert.ok(field.innerHTML.includes('<pattern'));
  assert.ok(field.innerHTML.includes('width="100%" height="100%"'));
  assert.equal((field.innerHTML.match(/<use /g) || []).length, 1, 'Pattern reuses one local icon, no viewport-sized DOM grid');
  assert.equal(field.style['--reveal-x'], '70px');
  const original = field.innerHTML;
  h.context.heartPointerMove(h.event({clientX: 140}));
  assert.equal(field.style['--reveal-x'], '70px');
  now += 32;
  h.context.heartPointerMove(h.event({clientX: 140}));
  assert.equal(field.style['--reveal-x'], '120px');
  for (let i = 0; i < 100; i++) h.context.revealHeartField(i, i);
  assert.equal(field.innerHTML, original);
  assert.equal(h.fields.length, 1);
  assert.equal(h.timers.size, 3);
  for (const callback of [...h.timers.values()]) callback();
  assert.equal(field.classList.contains('is-revealed'), false);
});

test('mouse exit fades reveal only; touch exit does not cancel flying hearts', () => {
  const h = heartEffectsHarness();
  h.context.heartPointerClick(h.event());
  h.listeners.pointerout.fn({ pointerType: 'touch', relatedTarget: null });
  assert.equal(h.timers.size, 18);
  h.listeners.pointerout.fn({ pointerType: 'mouse', relatedTarget: null });
  assert.equal(h.timers.size, 17);
  assert.equal(h.fields[0].classList.contains('is-revealed'), false);
  assert.ok(h.particles.every(p => !p.removed));
});

test('reveal fields are bounded to page/intro/player and ignore touch scrolling, dragging and edits', () => {
  const h = heartEffectsHarness();
  for (const extra of [{pointerType:'touch'}, {buttons:1}, {isPrimary:false}, {target:{closest:()=>({})}}]) h.context.heartPointerMove(h.event(extra));
  assert.equal(h.fields.length, 0);
  h.context.revealHeartField(80, 90);
  h.element('now-playing').open = true;
  h.context.revealHeartField(80, 90);
  h.element('love-intro').open = true;
  h.context.revealHeartField(80, 90);
  assert.equal(h.fields.length, 3);
  assert.equal(h.timers.size, 3);
  h.context.document.hidden = true;
  h.listeners.visibilitychange.fn();
  assert.equal(h.timers.size, 0);
  assert.ok(h.fields.every(f => !f.classList.contains('is-revealed')));
});

test('revealed tile hearts morph into small red butterflies with a bounded hover launch rate', () => {
  const h = heartEffectsHarness();
  let now = 1000;
  h.context.Date = { now: () => now };
  h.context.heartPointerMove(h.event());
  assert.equal(h.particles.length, 2);
  for (const p of h.particles) {
    assert.ok(p.innerHTML.includes('heart-morph') && p.innerHTML.includes('/icons.svg#butterfly'));
    assert.equal(p.style['--heart-color'], '#ed304b');
    assert.ok(parseFloat(p.style['--heart-size']) >= 12 && parseFloat(p.style['--heart-size']) < 16);
    assert.equal(Number.parseFloat(p.style.left) % 20, 10, 'Lift-off aligns to the revealed tile centres');
  }
  now += 239;
  h.context.heartPointerMove(h.event());
  assert.equal(h.particles.length, 2);
  now += 33;
  h.context.heartPointerMove(h.event());
  assert.equal(h.particles.length, 4);
  h.context.heartPointerClick(h.event());
  assert.ok(h.particles.filter(p => p.className.includes('hover-butterfly')).every(p => p.removed));
  const alive = h.particles.filter(p => !p.removed);
  assert.equal(alive.length, 17);
  assert.equal(alive.filter(p => p.className.includes('is-butterfly')).length, 12, 'Touch/click also includes red butterfly morphs');
});

test('child morph animation completion never prematurely removes a butterfly flight', () => {
  const h = heartEffectsHarness();
  h.context.spawnHeartParticle(30, 40, 'butterfly');
  const p = h.particles[0];
  p.listeners.animationend({target:{}});
  assert.equal(p.removed, undefined);
  assert.equal(h.timers.size, 1);
  p.listeners.animationend({target:p});
  assert.equal(p.removed, true);
  assert.equal(h.timers.size, 0);
});

test('reveal uses a compact heart silhouette and denser little-heart tiles, not a circle', () => {
  const h = heartEffectsHarness();
  h.context.revealHeartField(50, 50);
  assert.ok(h.fields[0].innerHTML.includes('width="20" height="20" patternUnits'));
  assert.ok(h.fields[0].innerHTML.includes('width="8" height="8"'));
  const source = fs.readFileSync(path.join(__dirname, '../src/index.html'), 'utf8');
  assert.ok(source.includes('mask-size:112px 104px'));
  assert.ok(source.includes("d='M12 21 3 12C-3 4 7-1 12 6c5-7 15-2 9 6Z'"));
  assert.ok(!source.includes('radial-gradient(circle var(--reveal-radius)'));
});


test('rapid fuller butterfly clicks retain the particle cap and do not accumulate reveal timers', () => {
  const h = heartEffectsHarness();
  for (let i = 0; i < 10; i++) h.context.heartPointerClick(h.event());
  const alive = h.particles.filter(p => !p.removed);
  assert.equal(alive.length, 32);
  assert.ok(alive.every(p => p.className.includes('is-butterfly') || p.className.includes('love-letter-particle')));
  assert.equal(alive.filter(p => p.className.includes('love-letter-particle')).length, 10);
  assert.equal(h.fields.length, 1);
  assert.equal(h.timers.size, 33);
  h.context.clearHeartEffects();
  assert.equal(h.timers.size, 0);
});

test('every click adds exactly A Y S H A in white with little local hearts alongside twelve butterflies', () => {
  const h = heartEffectsHarness();
  h.context.heartPointerClick(h.event());
  const letters = h.particles.filter(p => p.className.includes('love-letter-particle'));
  assert.equal(letters.length, 5);
  assert.equal(letters.reduce((sum, p) => sum + Number.parseFloat(p.style.left), 0) / letters.length, 90, 'Five letters stay centred on the click');
  assert.deepEqual(letters.map(p => p.innerHTML.match(/love-letter-glyph">([A-Z])</)[1]), ['A', 'Y', 'S', 'H', 'A']);
  assert.ok(letters.every(p => p.style['--heart-color'] === '#fff' && p.innerHTML.includes('/icons.svg#heart')));
  assert.equal(h.particles.filter(p => p.className.includes('is-butterfly')).length, 12);
  h.context.clearHeartEffects();
  assert.equal(h.timers.size, 0);
  h.context.heartPointerMove(h.event());
  assert.ok(h.particles.filter(p => !p.removed).every(p => !p.className.includes('love-letter-particle')), 'Letters belong to click/tap, not hover');
});

test('cute lettering font is embedded WOFF2 with its license, not a remote font dependency', () => {
  const source = fs.readFileSync(path.join(__dirname, '../src/index.html'), 'utf8');
  const data = source.match(/data:font\/woff2;base64,([A-Za-z0-9+/=]+)/);
  assert.ok(data);
  assert.equal(Buffer.from(data[1], 'base64').subarray(0,4).toString(), 'wOF2');
  assert.ok(source.includes("font-family:'Delius',cursive"));
  assert.ok(source.includes('font-size:18px;line-height:1;text-shadow'));
  assert.ok(source.includes('width:7px;height:7px;margin-top:2px'));
  const license = fs.readFileSync(path.join(__dirname, '../docs/licenses/delius-OFL.txt'), 'utf8');
  assert.ok(license.includes('SIL OPEN FONT LICENSE') && license.includes('Natalia Raices'));
});


test('decorative heart effects have no visible discovery instructions', () => {
  const source = fs.readFileSync(path.join(__dirname, '../src/index.html'), 'utf8');
  assert.ok(!source.includes('Reveal a tiny heart'));
  assert.ok(!source.includes('heart-discovery'));
  assert.ok(source.includes('function heartPointerMove') && source.includes('function heartPointerClick'));
});


test('browser play is invoked before the server registration resolves', async () => {
  const h = harness(true);
  let finish;
  h.context.fetch = (url, opts) => {
    h.calls.push({url, opts});
    return new Promise(resolve => { finish = () => resolve({ok:true,json:async()=>({status:'playing'})}); });
  };
  const pending = h.context.playSong(track);
  assert.equal(h.element('audio-player').playCount, 1);
  assert.equal(h.element('audio-player').paused, false);
  finish();
  await pending;
});

test('a late successful start cannot overwrite Stop on this device', async () => {
  const h = harness();
  let finish;
  h.context.fetch = (url) => url.startsWith('/api/play?')
    ? new Promise(resolve => { finish=()=>resolve({ok:true,json:async()=>({status:'playing'})}); })
    : Promise.resolve({ok:true,json:async()=>({status:'stopped'})});
  const pending = h.context.playSong(track);
  await h.context.stopPlay();
  finish();await pending;
  assert.equal(h.element('audio-player').src, '');
  assert.equal(h.element('audio-player').paused, true);
  assert.match(h.element('time-display').textContent, /Stopped/);
});

test('a rejected mobile play leaves a retryable selection and no fake playing state', async () => {
  const h = harness();
  h.element('audio-player').play = () => Promise.reject(Object.assign(new Error('blocked'),{name:'NotAllowedError'}));
  await h.context.playSong(track);
  assert.match(h.element('time-display').textContent, /Tap.*Play.*this device/);
  assert.equal(h.element('audio-player').paused, true);
  assert.equal(h.element('audio-player').src, '');
  assert.equal(h.element('hero-play-label').textContent, 'Play');
});

test('Android play uses native JSON including track metadata, not missing stream route', async () => {
  const h = harness();
  vm.runInContext('state.nativePlayback = true', h.context);
  await h.context.playSong(track);
  assert.equal(h.calls.length, 1);
  assert.equal(h.calls[0].url, '/api/play');
  const body = JSON.parse(h.calls[0].opts.body);
  assert.equal(body.video_id, track.id);
  assert.equal(body.track.title, track.title);
  assert.notEqual(h.element('audio-player').played, true);
});

test('Android navigation already starts playback and never creates a second play request', async () => {
  const h = harness();
  vm.runInContext('state.nativePlayback = true', h.context);
  h.context.fetch = async (url, opts) => {
    h.calls.push({url, opts});
    return { ok: true, json: async () => ({ status:'playing', track, mode:'native', already_started:true }) };
  };
  await h.context.nextTrack();
  assert.deepEqual(h.calls.map(c => c.url), ['/api/next']);
  assert.equal(h.element('hero-play-label').textContent, 'Pause');
  assert.notEqual(h.element('audio-player').played, true);
});

test('native API logical errors cannot masquerade as successful playback', async () => {
  const h = harness();
  h.context.fetch = async () => ({ok: true, json: async () => ({ status:'error', detail:'device unavailable' })});
  await assert.rejects(h.context.nativeJson('/api/resume'), /device unavailable/);
});

test('failed Explore search invalidates loaded state so tapping the tab retries', async () => {
  const h = harness();
  vm.runInContext("loadedTabs.add('explore')", h.context);
  h.context.fetch = async () => ({ ok:false, status:502, text: async () => 'provider unavailable' });
  await h.context.searchTracks('music', 'Music');
  assert.equal(vm.runInContext("loadedTabs.has('explore')", h.context), false);
  assert.match(h.element('explore-cards').innerHTML, /tap Explore to retry/);
});

test('native full player uses Rust position/duration, not the unused HTML audio element', () => {
  const h = harness();
  vm.runInContext("state.nativePlayback=true; state.nativeStage='playing'; state.pos=65; state.nativeDuration=120", h.context);
  h.element('audio-player').currentTime = 0;
  h.context.syncNowPlaying();
  assert.equal(h.element('full-elapsed').textContent, '1:05');
  assert.equal(h.element('full-duration').textContent, '2:00');
  assert.ok(parseFloat(h.element('full-progress').style.width) > 50);
});

test('native full player shows buffering and decoder errors rather than perpetual Streaming audio', () => {
  const h = harness();
  vm.runInContext("state.nativePlayback=true; state.nativeStage='buffering'", h.context);
  h.context.syncNowPlaying();
  assert.match(h.element('full-duration').textContent, /Buffering/);
  vm.runInContext("state.nativeStage='error'; state.nativeError='media_range_http_403'", h.context);
  h.context.syncNowPlaying();
  assert.equal(h.element('full-duration').textContent, 'Playback could not start');
  assert.equal(h.element('full-error').textContent, 'media_range_http_403');
});

test('resolver rejection persists through idle polls and is separated from the clock', async () => {
  const h = harness();
  vm.runInContext("state.nativePlayback=true; state.nativeStage='error'; state.nativeError='YouTube rejected this playback request (HTTP 400: failedPrecondition). Audio has not started.'", h.context);
  h.context.fetch = async url => ({ ok: true, json: async () => url === '/api/status' ? { native_playback:true } : { state:'idle',error:null,position_secs:0 } });
  await h.context.pollStatus();
  assert.match(h.element('full-error').textContent, /HTTP 400/);
  assert.equal(h.element('full-error').hidden, false);
  assert.equal(h.element('full-elapsed').textContent, '0:00');
  assert.doesNotMatch(h.element('full-duration').textContent, /ANDROID|failedPrecondition/);
});

test('player contains no learning controls or explanatory clutter', () => {
  const html = fs.readFileSync(path.join(__dirname, '../src/index.html'), 'utf8');
  assert.doesNotMatch(html, /automatic-recommendations|resetListeningPreferences|Reset learning|Next learns from|id="next-mood"|setRecommendationMood/);
  const catalog = fs.readFileSync(path.join(__dirname, '../src/android_catalog.rs'), 'utf8');
  assert.match(catalog, /youtube::mix/);
  assert.doesNotMatch(catalog, /fetch_search\(http,.*preferences/);
});

test('Telegram credentials go only to the in-app API and secrets are cleared', async () => {
  const h = harness();
  h.context.fetch = async (url, opts) => {
    h.calls.push({url,opts});
    return {ok:true,json:async () => ({status:'ok',saved:true,api_id:12345,configured:true})};
  };
  h.element('tg-api-id').value = '12345';
  h.element('tg-api-hash').value = 'a'.repeat(32);
  h.element('tg-code').value = '12345';
  h.element('tg-password').value = 'private-password';
  await h.context.configureTelegram();
  const request = h.calls.find(call => call.url === '/api/tg/configure');
  assert.deepEqual(JSON.parse(request.opts.body), { api_id:12345, api_hash:'a'.repeat(32) });
  assert.ok(h.calls.every(call => call.url.startsWith('/api/')));
  for (const id of ['tg-api-hash','tg-code','tg-password']) assert.equal(h.element(id).value, '');
  assert.equal(h.storage.size, 0); assert.equal(h.quoteStorage.size, 0);
});

test('Telegram login clears code and password even when its API fails', async () => {
  const h = harness();
  h.element('tg-code').value = '12345'; h.element('tg-password').value = 'private-password';
  h.context.fetch = async () => { throw new Error('Network unavailable'); };
  await h.context.telegramLogin('code');
  assert.equal(h.element('tg-code').value, ''); assert.equal(h.element('tg-password').value, '');
  assert.equal(h.element('telegram-feedback').textContent, 'Network unavailable');
});


test('native source fallback does not leave an intermediate403 error over successful playback or break Pause', async () => {
  const h = harness();
  vm.runInContext('state.nativePlayback=true',h.context);
  let release;
  h.context.fetch = async (url,opts) => {
    h.calls.push({url,opts});
    if (url === '/api/play') return new Promise(resolve => {release = resolve;});
    const data = url === '/api/status' ? {native_playback:true} : url === '/api/player'
      ? {state:'error',video_id:track.id,error:'media_range_http_403'} : {status:'paused'};
    return {ok:true,json:async () => data};
  };
  const starting = h.context.playSong(track);
  await h.context.pollStatus();
  assert.equal(vm.runInContext('state.nativeError',h.context),'');
  release({ok:true,json:async () => ({status:'playing'})});
  await starting;
  assert.equal(vm.runInContext('state.nativeError',h.context),'');
  await h.context.togglePlay();
  assert.equal(h.calls.at(-1).url,'/api/pause');
  assert.equal(h.element('play-toggle').attributes['aria-label'],'Play');
});

test('tapping during native preparation cancels and a late successful response cannot restart playback', async () => {
  const h = harness();vm.runInContext('state.nativePlayback=true',h.context);
  let release;
  h.context.fetch = async (url,opts) => {
    h.calls.push({url,opts});
    if (url === '/api/play') return new Promise(resolve => {release=resolve;});
    return {ok:true,json:async () => ({status:'stopped'})};
  };
  const starting=h.context.playSong(track);
  await h.context.togglePlay();
  assert.deepEqual(h.calls.map(c=>c.url),['/api/play','/api/stop']);
  release({ok:true,json:async () => ({status:'playing'})});await starting;
  assert.equal(vm.runInContext('state.stopped',h.context),true);
  assert.equal(h.element('play-toggle').attributes['aria-label'],'Play');
});


test('Telegram setup retains the entered hash on save failure, with visible feedback beside Save', async () => {
  const h=harness();h.element('tg-api-id').value='12345';h.element('tg-api-hash').value='a'.repeat(32);
  h.context.fetch=async () => ({ok:false,status:400,json:async () => ({status:'error',detail:'Could not save credentials'})});
  await h.context.configureTelegram();
  assert.equal(h.element('tg-api-hash').value,'a'.repeat(32));
  assert.match(h.element('telegram-api-save-status').textContent,/Could not save credentials.*retained/);
  assert.equal(h.element('tg-api-save').disabled,false);
  h.context.clearTelegramSecrets();assert.equal(h.element('tg-api-hash').value,'');
});

test('Telegram setup does not clear the hash or claim success without a matching local read-back receipt', async () => {
  const h=harness();h.element('tg-api-id').value='12345';h.element('tg-api-hash').value='b'.repeat(32);
  h.context.fetch=async url => ({ok:true,json:async () => ({status:'ok',saved:true,api_id:url==='/api/tg/configure'?12345:99999})});
  await h.context.configureTelegram();
  assert.equal(h.element('tg-api-hash').value,'b'.repeat(32));
  assert.match(h.element('telegram-api-save-status').textContent,/could not be verified/);
});

test('Telegram saved API receipt restores visible status after reopening without requesting or returning the hash', async () => {
  const h=harness();h.element('tg-api-id').value='';h.element('tg-api-hash').value='';
  h.context.fetch=async (url,opts) => {h.calls.push({url,opts});return {ok:true,json:async () => ({saved:true,api_id:12345,configured:true})};};
  await h.context.refreshTelegramConfiguration();
  assert.equal(h.element('tg-api-id').value,'12345');assert.equal(h.element('tg-api-hash').required,false);
  assert.match(h.element('telegram-api-save-status').textContent,/saved on this device.*12345.*hidden/);
  assert.deepEqual(h.calls.map(c=>c.url),['/api/tg/configuration']);
  await h.context.configureTelegram();
  assert.ok(h.calls.every(c=>c.url==='/api/tg/configuration'));
});

test('Telegram settings distinguishes API-only setup from authorized account and actual indexed saves', () => {
  const h=harness();
  h.context.renderTelegramStatus({configured:true,authorized:false,saved_tracks:0,quota:{queued_tracks:2},failed_tracks:1});
  assert.match(h.element('telegram-settings-status').textContent,/Not signed in yet/);
  assert.equal(h.element('telegram-account-button').attributes['aria-label'],'Add Telegram account');
  h.context.renderTelegramStatus({configured:true,authorized:true,saved_tracks:3,quota:{queued_tracks:2,cooldown_seconds_left:60},failed_tracks:1});
  const text=h.element('telegram-status').textContent;
  assert.match(text,/Signed in/); assert.match(text,/indexed here\): 3/);
  assert.match(text,/Pending: 2/);assert.match(text,/Failed: 1/);
  assert.match(text,/60 seconds/);assert.match(text,/No channel needed/);
  assert.match(h.element('telegram-settings-status').textContent,/Connected · Saved Messages/);
  assert.equal(h.element('tg-saved').textContent,'3');
});

test('polls never overlap slow status requests and always release guard after failure', async () => {
  const h=harness();let release;let calls=0;
  h.context.fetch=()=>{calls++;return new Promise(resolve=>{release=resolve;});};
  const first=h.context.pollStatus();await h.context.pollStatus();assert.equal(calls,1);
  release({ok:false,status:503,text:async()=>''});await first;
  h.context.fetch=async()=>{calls++;throw new Error('offline');};
  await h.context.pollStatus();assert.equal(calls,2);
});

test('player has no diagnostic build receipts, and normal polling is once per second', () => {
  const html=fs.readFileSync(path.join(__dirname,'../src/index.html'),'utf8');
  assert.doesNotMatch(html,/native-build-receipt|settings-build-receipt|Android Audio · Media3/);
  assert.match(html,/if \(!document.hidden\) pollStatus\(\); }, 1000/);
});

test('API errors show the useful message rather than raw JSON', async () => {
  const h=harness();h.context.fetch=async()=>({ok:false,status:503,text:async()=>JSON.stringify({error:'Please try again shortly'})});
  await assert.rejects(h.context.api('GET','/api/search?q=romance'),/^Error: Please try again shortly$/);
});

test('native seeking posts a bounded position and current song identity without starting a new source', async () => {
  const h=harness();vm.runInContext('state.nativePlayback=true;state.nativeDuration=200;state.nativeStage="paused";state.current_track={id:"abcdefghijk"};state.pos=10',h.context);
  await h.context.commitSeek(750);
  const request=h.calls.find(c=>c.url==='/api/seek');
  assert.deepEqual(JSON.parse(request.opts.body),{position:150,video_id:'abcdefghijk'});
  assert.equal(vm.runInContext('state.pos',h.context),150);
  assert.ok(!h.calls.some(c=>c.url==='/api/play'));
  assert.equal(h.element('audio-player').playCount,0);
});

test('seek drag is not overwritten by poll rendering and cannot jump a newly selected song', async () => {
  const h=harness();vm.runInContext('state.nativePlayback=true;state.nativeDuration=100;state.nativeStage="playing";state.current_track={id:"abcdefghijk"};state.pos=10',h.context);
  h.context.beginSeek();h.context.previewSeek(800);h.context.syncNowPlaying();
  assert.equal(h.element('full-seek').value,800);
  assert.equal(h.element('full-elapsed').textContent,'1:20');
  vm.runInContext('state.current_track={id:"different01"}',h.context);
  await h.context.commitSeek(800);assert.equal(h.calls.length,0);
});

test('browser seeking uses the shared audio element and unavailable duration is disabled', async () => {
  const h=harness();h.element('audio-player').duration=80;
  await h.context.commitSeek(500);assert.equal(h.element('audio-player').currentTime,40);assert.equal(h.calls.length,0);
  h.element('audio-player').duration=NaN;h.context.syncNowPlaying();assert.equal(h.element('full-seek').disabled,true);
});

test('sync queue renders real stages, escapes metadata and only shows measured progress', () => {
  const h=harness();h.context.renderSyncQueue([{id:1,video_id:'abcdefghijk',title:'<img onerror=bad>',artist:'Artist',status:'uploading'},{id:2,title:'Waiting',status:'pending'}],{id:1,stage:'uploading',bytes:25,total:100});
  const html=h.element('tg-sync-list').innerHTML;
  assert.match(html,/Uploading · 25% read/);assert.match(html,/--progress:90deg/);
  assert.match(html,/&lt;img onerror=bad&gt;/);assert.doesNotMatch(html,/<img onerror/);
  assert.match(html,/cancelTelegramSave\(1\)/);assert.match(html,/>Waiting</);
  h.context.renderSyncQueue([{id:1,title:'Done soon',status:'uploading'}],{id:1,stage:'finalizing',bytes:100,total:100});
  assert.match(h.element('tg-sync-list').innerHTML,/disabled title="Already committing/);
  h.context.renderSyncQueue([],null);assert.match(h.element('tg-sync-list').innerHTML,/All caught up/);
});

test('theme is an allowlisted local preference and restoration alone writes nothing', () => {
  const h=harness();assert.equal(h.quoteStorage.size,0);
  h.context.setColorTheme('charcoal');assert.equal(h.quoteStorage.get('aysha.color-theme.v1'),'charcoal');
  assert.equal(h.element('theme-charcoal').attributes['aria-pressed'],'true');
  h.context.setColorTheme('untrusted');assert.equal(h.quoteStorage.get('aysha.color-theme.v1'),'crimson');
});

test('Android palette selections are serialized to Rust without affecting web preferences', async () => {
  const h=harness();
  vm.runInContext('state.nativePlayback=true',h.context);
  h.context.setColorTheme('aurora');h.context.setColorTheme('charcoal');
  await vm.runInContext('themeWrites',h.context);
  const writes=h.calls.filter(c=>c.url==='/api/color_theme');
  assert.deepEqual(writes.map(c=>JSON.parse(c.opts.body).theme),['aurora','charcoal']);
  assert.equal(h.quoteStorage.get('aysha.color-theme.v1'),'charcoal');
});

test('Android migrates existing quote choices to Rust and preserves the local mirror', async () => {
  const quotes=new Map([['aysha.comfort.v1',JSON.stringify({version:1,saved:['love-1'],more:{love:2},personalize:true})]]);
  const h=harness(false,new Map(),quotes);
  vm.runInContext('state.nativePlayback=true',h.context);
  h.context.fetch=async(url,opts)=>{h.calls.push({url,opts});return {ok:true,json:async()=>url==='/api/quote_preferences' && opts.method==='GET'?{preferences:null}:{status:'ok'}};};
  h.context.initializeQuotes();
  await vm.runInContext('quoteRustRead',h.context);await vm.runInContext('quoteRustWrites',h.context);
  const sent=h.calls.find(c=>c.url==='/api/quote_preferences' && c.opts.method==='POST');
  assert.deepEqual(JSON.parse(sent.opts.body),{version:1,saved:['love-1'],more:{love:2},personalize:true});
  assert.ok(quotes.has('aysha.comfort.v1'));assert.equal(quotes.has('aysha.comfort.rust-pending.v1'),false);
});

test('a new quote choice wins over a delayed Rust read', async () => {
  const h=harness();vm.runInContext('state.nativePlayback=true',h.context);
  let resolve;const waiting=new Promise(r=>resolve=r);
  h.context.fetch=async(url,opts)=>{h.calls.push({url,opts});if(url==='/api/quote_preferences' && opts.method==='GET'){await waiting;return {ok:true,json:async()=>({preferences:{version:1,saved:['rest-1'],more:{},personalize:false}})};}return {ok:true,json:async()=>({status:'ok'})};};
  h.context.initializeQuotes();h.context.toggleQuoteSave();resolve();
  await vm.runInContext('quoteRustRead',h.context);await vm.runInContext('quoteRustWrites',h.context);
  const post=h.calls.filter(c=>c.url==='/api/quote_preferences' && c.opts.method==='POST').at(-1);
  assert.deepEqual(JSON.parse(post.opts.body).saved,['love-1']);
  assert.equal(JSON.parse(h.quoteStorage.get('aysha.comfort.v1')).saved[0],'love-1');
});

test('failed Rust quote sync retains dirty local preference for retry', async () => {
  const h=harness();vm.runInContext('state.nativePlayback=true',h.context);
  h.context.fetch=async()=>{throw new Error('backend unavailable');};
  h.context.initializeQuotes();h.context.toggleQuoteSave();
  await vm.runInContext('quoteRustRead',h.context);await vm.runInContext('quoteRustWrites',h.context);
  assert.equal(h.quoteStorage.get('aysha.comfort.rust-pending.v1'),'1');
  assert.equal(JSON.parse(h.quoteStorage.get('aysha.comfort.v1')).saved[0],'love-1');
});

test('home contains no playback Test button', () => {
  assert.doesNotMatch(fs.readFileSync(path.join(__dirname,'../src/index.html'),'utf8'),/id="hero-selftest"|>Test<\/button>/);
});

test('YouTube share validates ID and does not start audio before explicit confirmation', () => {
  const h=harness();h.element('shared-video-dialog').showModal=function(){this.open=true;};
  h.context.receiveSharedVideo('https://evil.test');assert.equal(h.element('shared-video-dialog').open,undefined);
  h.context.receiveSharedVideo('abcdefghijk');assert.equal(h.element('shared-video-dialog').open,true);
  assert.equal(h.calls.length,0);assert.equal(h.element('audio-player').playCount,0);
});

test('confirmed native share omits untrusted placeholder metadata and uses the actual resolved title', async () => {
  const h=harness();
  h.element('shared-video-dialog').showModal=function(){this.open=true;};h.element('shared-video-dialog').close=function(){this.open=false;};
  // Overlay routing is covered in Chromium; isolate the real playback transaction.
  h.context.openNowPlaying=()=>{};
  h.context.fetch=async(url,opts)=>{h.calls.push({url,opts});return {ok:true,json:async()=>({status:'playing',title:'Actual provider title'})};};
  vm.runInContext('state.nativePlayback=true',h.context);
  h.context.receiveSharedVideo('abcdefghijk');await h.context.confirmSharedVideo();
  const body=JSON.parse(h.calls.find(c=>c.url==='/api/play').opts.body);
  assert.deepEqual(body,{video_id:'abcdefghijk'});assert.equal(vm.runInContext('state.current_track.title',h.context),'Actual provider title');
});


test('native buffering after resume keeps Pause available', async () => {
  const h=harness();
  vm.runInContext('state.nativePlayback=true;state.current_track={id:"abcdefghijk"};state.playMode="native";state.is_playing=false;state.stopped=false',h.context);
  h.context.fetch=async (url,opts)=>{
    h.calls.push({url,opts});
    const data=url==='/api/status'?{native_playback:true}:url==='/api/player'?{state:'buffering',video_id:'abcdefghijk',position_secs:0}: {status:'paused'};
    return {ok:true,json:async()=>data};
  };
  await h.context.pollStatus();
  assert.equal(vm.runInContext('state.is_playing',h.context),true);
  await h.context.togglePlay();
  assert.equal(h.calls.at(-1).url,'/api/pause');
});


test('Android library renders indexed Telegram songs and clears stale rows when signed out', async () => {
  const h=harness();vm.runInContext('nativeAppSettingsReady=true;state.nativePlayback=true',h.context);
  let data={authorized:true,items:[{id:'abcdefghijk',title:'Saved song',artist:'Artist'}]};
  h.context.fetch=async (url,opts)=>{h.calls.push({url,opts});return {ok:true,json:async()=>data};};
  vm.runInContext('renderGrid=(items,id)=>{globalThis.renderedSaved=items}',h.context);
  await h.context.loadTelegramSaved();
  assert.equal(h.calls.at(-1).url,'/api/tg/saved');
  assert.equal(h.context.renderedSaved[0].id,'abcdefghijk');
  assert.equal(h.element('telegram-saved-count').textContent,'1');
  assert.match(h.element('telegram-saved-status').textContent,/not a full Telegram history/);
  data={authorized:false,items:[]};await h.context.loadTelegramSaved();
  assert.equal(h.element('telegram-saved-count').textContent,'0');
  assert.equal(h.element('telegram-saved-songs').innerHTML,'');
  assert.match(h.element('telegram-saved-status').textContent,/Connect your Telegram/);
});

test('saved songs list error does not claim an empty account', async () => {
  const h=harness();vm.runInContext('nativeAppSettingsReady=true',h.context);
  h.context.fetch=async()=>{throw new Error('unavailable')};
  await h.context.loadTelegramSaved();
  assert.equal(h.element('telegram-saved-count').textContent,'—');
  assert.match(h.element('telegram-saved-status').textContent,/Could not load/);
});


test('newest Telegram library refresh wins over stale responses', async () => {
  const h=harness();vm.runInContext('nativeAppSettingsReady=true',h.context);
  let finish;let calls=0;h.context.fetch=async()=>{
    if (++calls===1) return new Promise(resolve=>{finish=resolve});
    return {ok:true,json:async()=>({authorized:false,items:[]})};
  };
  vm.runInContext('renderGrid=(items)=>{globalThis.renderedSaved=items}',h.context);
  const older=h.context.loadTelegramSaved();await h.context.loadTelegramSaved();
  finish({ok:true,json:async()=>({authorized:true,items:[{id:'abcdefghijk',title:'stale',artist:''}]})});await older;
  assert.equal(h.element('telegram-saved-count').textContent,'0');
  assert.match(h.element('telegram-saved-status').textContent,/Connect your Telegram/);
  assert.equal(h.context.renderedSaved,undefined);
});

test('newest downloaded song refresh wins over a stale failure', async () => {
  const h=harness();vm.runInContext('nativeAppSettingsReady=true',h.context);
  let reject;let calls=0;h.context.fetch=async()=>{
    if (++calls===1) return new Promise((resolve,fail)=>{reject=fail});
    return {ok:true,json:async()=>({items:[],permission_required:false})};
  };
  vm.runInContext('renderGrid=()=>{}',h.context);
  const older=h.context.loadDownloadedSongs();await h.context.loadDownloadedSongs();reject(new Error('old failure'));await older;
  assert.match(h.element('downloaded-status').textContent,/No saved songs found/);
});

test('downloaded selection passes its bounded collection to native playback', async () => {
  const h=harness();
  vm.runInContext('state.nativePlayback=true',h.context);
  const song={id:'abcdefghijk',title:'First',artist:'Singer'};
  await h.context.playSong(song,{downloadedCollection:[song]});
  const request=h.calls.find(call=>call.url==='/api/play');
  const body=JSON.parse(request.opts.body);
  assert.equal(body.downloaded_collection.length,1);
  assert.equal(body.downloaded_collection[0].id,song.id);
});

test('download connection setting sends only the selected numeric mode', async () => {
  const h=harness();
  h.context.fetch=async (url,opts)=>{h.calls.push({url,opts});return {ok:true,json:async()=>({connections:4})};};
  await h.context.setDownloadConnections('4');
  const req=h.calls.find(x=>x.url==='/api/download_connections');
  assert.deepEqual(JSON.parse(req.opts.body),{connections:4});
  assert.equal(h.element('download-connections').value,'4');
  assert.match(h.element('download-connections-status').textContent,/Saved on this device/);
  assert.match(h.element('download-connections-status').textContent,/do not resolve sign-in or bot checks/);
});

test('download failure stages are understandable and do not echo untrusted errors', () => {
  const h=harness();
  assert.match(h.context.downloadFailureMessage('source_challenge'),/Source:.*bot check/);
  assert.match(h.context.downloadFailureMessage('parallel_failed'),/Transfer or staging/);
  assert.match(h.context.downloadFailureMessage('publish_failed'),/Save:/);
  assert.doesNotMatch(h.context.downloadFailureMessage('PRIVATE_FIXTURE'),/PRIVATE_FIXTURE/);
  assert.doesNotMatch(h.context.downloadFailureMessage('__proto__'),/\[object/);
});

test('download list displays a safe failure stage', async () => {
  const h=harness();
  vm.runInContext('state.nativePlayback=true',h.context);
  h.context.fetch=async()=>({ok:true,json:async()=>({items:[{title:'Song',status:'failed',error:'source_challenge'}]})});
  await h.context.refreshLocalDownloads();
  assert.match(h.element('local-downloads-list').innerHTML,/Source:.*bot check/);
});

test('provider challenge is understandable and retains only fixed diagnostic clues', () => {
  const h=harness();
  const msg=h.context.playbackMessage('all clients failed: provider_sign_in_or_bot_challenge, provider_status_login_required, provider_clue_bot PRIVATE_URL');
  assert.match(msg,/provider requested sign-in or a bot check/);
  assert.match(msg,/Downloaded songs can still play/);
  assert.match(msg,/provider_status_login_required/);
  assert.match(msg,/provider_clue_bot/);
  assert.doesNotMatch(msg,/PRIVATE_URL|all clients failed/);
  assert.equal(h.context.playbackMessage('media_range_http_403'),'media_range_http_403');
});

test('ended player shows the downloaded collection end notice', async () => {
  const h=harness();
  vm.runInContext("state.nativePlayback=true; state.playMode='native'",h.context);
  h.context.fetch=async()=>({ok:true,json:async()=>({state:'ended',position_secs:0,autoplay_error:'End of downloaded songs.'})});
  await h.context.pollStatus();
  assert.equal(h.element('time-display').textContent,'End of downloaded songs.');
});
