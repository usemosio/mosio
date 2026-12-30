// <img> and <video> for mnext: what the page reads from them (sizes, events) and, every frame, the place each video is
// at. A video's time follows the frame being rendered, by the rule of Mosio's runtime: a clip (`data-start`) shows
// media time data-media-start + (t - data-start) * data-playback-rate inside its window, any other video shows t.
(function (g) {
  const host = g.__media; delete g.__media;
  const E = g.Element.prototype, isMedia = (el) => el.__tag === 'img' || el.__tag === 'video';
  const emit = (el, type) => { const e = { type, target: el, currentTarget: el, preventDefault() {}, stopPropagation() {} };
    const on = el['on' + type]; if (typeof on === 'function') on.call(el, e);
    for (const l of ((el.__ev && el.__ev[type]) || []).slice()) { if (l.once) el.removeEventListener(type, l.fn); if (l.fn.handleEvent) l.fn.handleEvent(e); else l.fn.call(el, e); } };
  const later = (el, ...types) => Promise.resolve().then(() => { for (const t of types) emit(el, t); });
  E.addEventListener = function (t, fn, o) { if (fn) ((this.__ev || (this.__ev = {}))[t] || (this.__ev[t] = [])).push({ fn, once: !!(o && o.once) }); };
  E.removeEventListener = function (t, fn) { const l = this.__ev && this.__ev[t]; if (l) { const i = l.findIndex((x) => x.fn === fn); if (i >= 0) l.splice(i, 1); } };
  E.dispatchEvent = function (e) { emit(this, e.type); return true; };
  // [width, height, image index] of an image, [width, height, duration] of a video; null when it cannot be read
  // the file of an <img> with `srcset` or in a <picture> is chosen in the engine: [URL, density]
  const source = (el) => { if (el.__tag === 'img' && ('srcset' in el.__attrs || (el.parentNode && el.parentNode.__tag === 'picture'))) {
      const r = g.__imgsrc(el); if (r) { const i = r.indexOf('\n'); return [r.slice(i + 1), +r.slice(0, i)]; }
      if (el.__id < 0) host('unsup', 'the file a srcset picks, asked of an image that is not in the page'); }
    return [el.__attrs.src, 1]; };
  const info = (el) => { const [src, density] = source(el); if (!src) return null;
    if (el.__msrc !== src) { el.__msrc = src; const r = host(el.__tag, src); el.__m = r ? r.split(',').map(Number) : null; // A library asks whether AVIF can be read by loading a tiny one into an image that is not in the page (Pixi's
      // Assets). The answer here is no, where Chromium's is yes: said in the result. An AVIF file the page then
      // uses is still a missing file.
      if (!r && el.__tag === 'img' && /^data:image\/avif/.test(src) && !el.parentNode) host('note', 'the page asked whether AVIF pictures can be read: not here, so it may take another file than in Chromium');
      else if (!r) host('unsup', 'missing file: ' + el.__tag + ' ' + (src.length > 80 ? src.slice(0, 80) + '...' : src) + ' cannot be read');
      // The sound of a video is not in the output, here or in Mosio's Chromium renderer: sound is the project's list of
      // files (--audio). Said in the result, so that nobody waits for it.
      if (r && el.__tag === 'video' && el.__m[3] && !el.hasAttribute('muted')) host('note', 'the sound of video ' + src + ' is not in the output: pass it with --audio'); }
    el.__d = density; return el.__m && density !== 1 ? [el.__m[0] / density, el.__m[1] / density, el.__m[2]] : el.__m; };
  const videos = new Set(); let nextVid = 1;
  const loaded = (el) => { const m = info(el); if (el.__tag === 'video') { videos.add(el); if (m) later(el, 'loadedmetadata', 'loadeddata', 'canplay', 'canplaythrough'); else later(el, 'error'); } else later(el, m ? 'load' : 'error'); };
  // What Mosio's Chromium answers (it has H.264 and AAC; no HEVC, no Theora).
  E.canPlayType = function (type) {
    const [mime, rest = ''] = String(type).toLowerCase().split(';'), codecs = (/codecs\s*=\s*"?([^"]*)/.exec(rest) || [])[1];
    const known = { 'video/mp4': /^(avc1|av01|mp4a|vp09|opus|flac)/, 'video/webm': /^(vp8|vp9|vp09|av01|vorbis|opus)/, 'audio/mp4': /^(mp4a|opus|flac)/, 'audio/webm': /^(vorbis|opus)/, 'audio/ogg': /^(vorbis|opus|flac)/, 'video/ogg': /^(vorbis|opus|flac)$/, 'video/x-matroska': /^(avc1|vp8|vp9|av01|opus|vorbis)/, 'audio/wav': /^1$/, 'audio/x-m4a': /^(mp4a)/ }[mime.trim()];
    if (['audio/mpeg', 'audio/mp3', 'audio/aac', 'audio/flac'].includes(mime.trim())) return 'probably';
    if (!known) return '';
    if (codecs === undefined) return 'maybe';
    return codecs.split(',').every((c) => known.test(c.trim())) ? 'probably' : '';
  };
  const setAttribute = E.setAttribute;
  E.setAttribute = function (k, v) { setAttribute.call(this, k, v); if ((k === 'src' || (k === 'srcset' && this.__tag === 'img')) && isMedia(this)) loaded(this); };
  const def = (k, get, set) => { const old = Object.getOwnPropertyDescriptor(E, k);
    Object.defineProperty(E, k, { configurable: true, get() { return isMedia(this) ? get(this) : old && old.get ? old.get.call(this) : undefined; },
      set(v) { if (isMedia(this)) { if (set) set(this, v); } else if (old && old.set) old.set.call(this, v); } }); };
  def('src', (e) => e.__attrs.src || '', (e, v) => e.setAttribute('src', v)); def('currentSrc', (e) => source(e)[0] || '');
  for (const k of ['srcset', 'sizes', 'poster']) def(k, (e) => e.__attrs[k] || '', (e, v) => e.setAttribute(k, v));
  def('naturalWidth', (e) => (info(e) || [0])[0]); def('naturalHeight', (e) => (info(e) || [0, 0])[1]);
  def('videoWidth', (e) => (info(e) || [0])[0]); def('videoHeight', (e) => (info(e) || [0, 0])[1]);
  def('width', (e) => ('width' in e.__attrs ? parseInt(e.__attrs.width) || 0 : e.__tag === 'img' ? (info(e) || [0])[0] : 0), (e, v) => e.setAttribute('width', String(v | 0)));
  def('height', (e) => ('height' in e.__attrs ? parseInt(e.__attrs.height) || 0 : e.__tag === 'img' ? (info(e) || [0, 0])[1] : 0), (e, v) => e.setAttribute('height', String(v | 0)));
  def('complete', (e) => true); def('duration', (e) => (info(e) || [0, 0, NaN])[2]);
  def('currentTime', (e) => e.__t || 0, (e, v) => { e.__t = +v || 0; later(e, 'seeking', 'timeupdate', 'seeked'); });
  def('readyState', (e) => (info(e) ? 4 : 0)); def('paused', () => true); def('ended', () => false); def('seeking', () => false);
  for (const [k, d] of [['muted', false], ['volume', 1], ['loop', false], ['playbackRate', 1], ['crossOrigin', null], ['preload', ''], ['playsInline', false], ['autoplay', false], ['alt', ''], ['decoding', ''], ['loading', '']]) def(k, (e) => (('__p_' + k) in e ? e['__p_' + k] : d), (e, v) => { e['__p_' + k] = v; });
  E.decode = function () { return info(this) ? Promise.resolve() : Promise.reject(new Error('The source image cannot be decoded.')); };
  E.play = function () { return Promise.resolve(); }; E.pause = function () {}; E.load = function () { if (isMedia(this) && this.__attrs.src) loaded(this); };
  E.requestVideoFrameCallback = function () { return 0; }; E.cancelVideoFrameCallback = function () {};
  const kind = (tag) => { const K = function () { throw new TypeError('Illegal constructor'); }; Object.defineProperty(K, Symbol.hasInstance, { value: (o) => !!o && o.__tag === tag }); K.prototype = E; return K; };
  g.HTMLImageElement = kind('img'); g.HTMLVideoElement = kind('video'); g.HTMLCanvasElement = kind('canvas');
  g.Image = function Image(w, h) { const e = document.createElement('img'); if (w != null) e.setAttribute('width', String(w)); if (h != null) e.setAttribute('height', String(h)); return e; };
  g.Image.prototype = E;

  // fetch of a file of the project, and the image a page makes from what it fetched
  const MIME = { png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', webp: 'image/webp', gif: 'image/gif', svg: 'image/svg+xml', json: 'application/json', js: 'text/javascript', css: 'text/css', html: 'text/html', txt: 'text/plain',
    glb: 'model/gltf-binary', gltf: 'model/gltf+json', bin: 'application/octet-stream', wasm: 'application/wasm', mp4: 'video/mp4', webm: 'video/webm', mp3: 'audio/mpeg', wav: 'audio/wav', woff2: 'font/woff2', ttf: 'font/ttf', otf: 'font/otf' };
  const text = (buf) => new TextDecoder().decode(buf);
  class Blob { constructor(parts, o) { this.__parts = parts || []; this.type = (o && o.type) || ''; this.__url = (o && o.__url) || null; this.size = this.__parts.reduce((n, p) => n + (p.byteLength ?? p.size ?? String(p).length), 0); }
    async arrayBuffer() { const out = new Uint8Array(this.size); let at = 0; for (const p of this.__parts) { const b = typeof p === 'string' ? new TextEncoder().encode(p) : p instanceof Blob ? new Uint8Array(await p.arrayBuffer()) : new Uint8Array(p.buffer || p, p.byteOffset || 0, p.byteLength); out.set(b, at); at += b.length; } return out.buffer; }
    async text() { return text(await this.arrayBuffer()); }
    slice() { host('unsup', 'Blob.slice'); return this; } }
  if (!g.Blob) g.Blob = Blob;
  class Response { constructor(buf, url, ok) { this.__b = buf; this.url = url; this.ok = ok; this.status = ok ? 200 : 404; this.statusText = ok ? 'OK' : 'Not Found'; this.bodyUsed = false; this.redirected = false; this.type = 'basic';
      const type = MIME[(url.split(/[?#]/)[0].split('.').pop() || '').toLowerCase()] || 'application/octet-stream', len = String(buf ? buf.byteLength : 0);
      this.headers = { get: (k) => ({ 'content-type': type, 'content-length': len })[String(k).toLowerCase()] ?? null, has: (k) => ['content-type', 'content-length'].includes(String(k).toLowerCase()), forEach() {} }; this.__type = type; }
    async arrayBuffer() { return this.__b ? this.__b.slice(0) : new ArrayBuffer(0); } async text() { return this.__b ? text(this.__b) : ''; } async json() { return JSON.parse(await this.text()); }
    async blob() { return new Blob(this.__b ? [this.__b] : [], { type: this.__type, __url: this.url }); } clone() { return new Response(this.__b, this.url, this.ok); }
    get body() { host('unsup', 'fetch: reading a response as a stream'); return null; } }
  g.Response = Response;
  g.fetch = (input, o) => { const url = String(input && input.url ? input.url : input);
    if (o && o.method && String(o.method).toUpperCase() !== 'GET') { host('unsup', 'network: fetch with ' + o.method); return Promise.reject(new TypeError('Failed to fetch')); }
    if (/^data:/.test(url)) { host('unsup', 'fetch of a data: URL'); return Promise.reject(new TypeError('Failed to fetch')); }
    const buf = host('bytes', url); return Promise.resolve(new Response(buf || null, url, !!buf)); };
  // Without a crop, a flip or a new size the image is the file's, decoded when it is first drawn. With one it is a
  // canvas of the size it comes to, with the picture drawn into it that way.
  g.createImageBitmap = (src, a, b, c, d, e) => { const cut = typeof a === 'number', o = (cut ? e : a) || {}, turn = o.imageOrientation === 'flipY', sized = o.resizeWidth != null || o.resizeHeight != null;
    if (cut || turn || sized) return g.createImageBitmap(src).then((from) => {
      if (cut && (!c || !d)) throw new RangeError(`Failed to execute 'createImageBitmap': The crop rect ${c ? 'height' : 'width'} is 0.`);
      const m = isMedia(from) ? info(from) : [from.width, from.height];
      const x = cut ? Math.min(a | 0, (a | 0) + (c | 0)) : 0, y = cut ? Math.min(b | 0, (b | 0) + (d | 0)) : 0, w = cut ? Math.abs(c | 0) : m[0], h = cut ? Math.abs(d | 0) : m[1];
      const W = o.resizeWidth ?? (o.resizeHeight != null ? Math.ceil(w * o.resizeHeight / h) : w), H = o.resizeHeight ?? (o.resizeWidth != null ? Math.ceil(h * o.resizeWidth / w) : h);
      if (!(W > 0 && H > 0)) throw new DOMException('The resize dimension is 0.', 'InvalidStateError');
      const q = o.resizeQuality || 'low'; if ((W !== w || H !== h) && q !== 'pixelated') host('unsup', 'createImageBitmap with a new size');
      const to = document.createElement('canvas'); to.width = W; to.height = H; const g2 = to.getContext('2d'); g2.imageSmoothingEnabled = q !== 'pixelated';
      if (turn) { g2.translate(0, H); g2.scale(1, -1); } g2.scale(W / w, H / h); g2.drawImage(from, -x, -y); return g.__bitmapOf(to, W, H); });
    if (src && (src.__ctx2d || src.__offscreen || src.__bitmap)) return Promise.resolve(g.__bitmapOf(src, src.width, src.height));
    if (src && src instanceof g.ImageData) { const c = document.createElement('canvas'); c.width = src.width; c.height = src.height; c.getContext('2d').putImageData(src, 0, 0); return Promise.resolve(g.__bitmapOf(c, c.width, c.height)); }
    if (src && src.__url) { const img = document.createElement('img'); img.setAttribute('src', src.__url); return info(img) ? Promise.resolve(img) : Promise.reject(new DOMException('The source image could not be decoded.', 'InvalidStateError')); }
    if (src && isMedia(src) && info(src)) return Promise.resolve(src);
    host('unsup', 'createImageBitmap of ' + (src && src.__tag ? 'a ' + src.__tag : src && src.constructor ? src.constructor.name : typeof src)); return Promise.reject(new TypeError('createImageBitmap: unsupported source')); };
  E.close = function () {};

  const clipOf = (v, s) => { if (!v.hasAttribute('data-start')) return { on: true, at: s };
    const st = +v.getAttribute('data-start') || 0, du = v.hasAttribute('data-duration') ? +v.getAttribute('data-duration') : Infinity;
    const rate = +v.getAttribute('data-playback-rate') > 0 ? +v.getAttribute('data-playback-rate') : 1;
    return { on: s >= st && s < st + du, at: (+v.getAttribute('data-media-start') || 0) + (s - st) * rate }; };
  let last = [0, 30];
  const heard = (v) => ['onseeked', 'ontimeupdate', 'onloadeddata', 'onloadedmetadata', 'oncanplay', 'oncanplaythrough'].some((k) => typeof v[k] === 'function') || (v.__ev && Object.keys(v.__ev).some((k) => v.__ev[k].length));
  const seek = (v) => { const m = info(v); if (!m) return false; const [t, fps] = last, clip = clipOf(v, t);
    if (!clip.on) {
      // Before its clip starts a video is not sought. Chromium shows its first picture, or its `poster`, if it is
      // not hidden (only a clip with a duration is).
      if (v.__vid || +v.getAttribute('data-start') <= t) return !!v.__vid;
      if (v.hasAttribute('data-duration')) return false;
      if (v.hasAttribute('poster')) { if (v.__poster !== v.__id) { v.__poster = v.__id; host('poster', v.__id, v.getAttribute('poster')); } return false; }
    }
    const at = !clip.on ? 0 : Math.min(clip.at + 0.5 / fps, Math.max(0, m[2] - 0.5 / fps)), moved = v.__t !== undefined && Math.abs(at - v.__t) > 1e-6;
    const st = +v.getAttribute('data-start') || 0;
    // A video with a `poster` still shows that (nothing, if the clip kept it hidden) at the first frame of its clip.
    if (v.hasAttribute('poster') && st > 0 && t >= st && t - 1 / fps < st - 1e-9) return false;
    // A clip that was hidden until it began (only one with a duration is) still shows its first picture at its second
    // frame in Chromium: the picture of that seek is not there yet when the frame is drawn.
    const late = v.__vid && st > 0 && v.hasAttribute('data-duration') && t - 1.5 / fps < st && t - 0.5 / fps >= st;
    v.__t = at; v.__vid = v.__vid || nextVid++; if (!late) host('seek', v.__vid, v.__id, v.__attrs.src, at);
    if (moved) later(v, 'seeking', 'timeupdate', 'seeked');
    return true; };
  // before the page's own code runs for the frame: clips outside their window are hidden
  g.__before.push((_, fps) => {
    // the time as Mosio's runtime has it, to the last bit (a frame's time in milliseconds, then in seconds)
    const at = (f) => f * 1000 / fps / 1000, t = at(g.__f);
    // the videos are where the frame before left them (nothing to do, except in a render that begins in the middle)
    if (g.__f > 0) { last = [at(g.__f - 1), fps]; for (const v of document.querySelectorAll('video')) { videos.add(v); seek(v); } }
    last = [t, fps];
    for (const el of document.querySelectorAll('[data-start][data-duration]')) { if (el.hasAttribute('data-composition-id')) continue;
      const st = +el.getAttribute('data-start'), du = +el.getAttribute('data-duration'); el.style.visibility = t >= st && t < st + du ? '' : 'hidden'; } });
  // after it: every video is brought to its frame (first among the hooks: a page that draws on `seeked` draws after)
  g.__hooks.unshift(() => { if (g.__loading) return; for (const v of document.querySelectorAll('video')) videos.add(v); for (const v of videos) seek(v); });
  // a video put in the document after its frame was read still has to be shown there
  g.__hooks.push(() => { for (const v of videos) if (v.__vid && v.__id !== v.__node) { v.__node = v.__id; host('show', v.__vid, v.__id); } });
  // what drawImage and texImage2D take from an image or a video: [source id, width, height]
  g.__mediaSource = (el, upload) => { if (!el || !isMedia(el)) return null; const m = info(el); if (!m) return null;
    if (el.__tag === 'img') { if (el.__d !== 1) host('unsup', 'drawing a srcset picture of another density into a canvas or a texture'); return [1e6 + m[2], m[0], m[1]]; }
    if (!el.__vid) {
      // A video that was not sought yet. Chromium has no picture of it for a page that did not wait for one; a
      // texture does get the picture it loaded with.
      videos.add(el); if (!upload && !heard(el)) return null; if (!seek(el)) return null; }
    return [2e6 + el.__vid, m[0], m[1]]; };
  // a video with no picture yet: drawing it draws nothing
  g.__mediaSource.empty = (el) => !!el && el.__tag === 'video' && !!info(el);
})(globalThis);
