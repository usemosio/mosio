// WebGLRenderingContext and WebGL2RenderingContext for mnext: every call goes to the host, which makes it on ANGLE.
(function (g) {
  const host = g.__gl; delete g.__gl;
  const C = g.__glconsts; delete g.__glconsts;
  const unsup = (w) => host('unsup', 0, w);
  class Obj { constructor(id) { this.__id = id; } }
  const K = {}; for (const n of ['WebGLBuffer', 'WebGLFramebuffer', 'WebGLRenderbuffer', 'WebGLTexture', 'WebGLVertexArrayObject', 'WebGLSampler', 'WebGLProgram', 'WebGLShader', 'WebGLUniformLocation', 'WebGLActiveInfo', 'WebGLShaderPrecisionFormat', 'WebGLQuery', 'WebGLSync', 'WebGLTransformFeedback'])
    g[n] = K[n] = { [n]: class extends Obj {} }[n];
  class Base {}
  class WebGLRenderingContext extends Base {}
  class WebGL2RenderingContext extends Base {}
  const P = Base.prototype;
  for (const k of Object.keys(C)) if (/^[A-Z]/.test(k)) for (const o of [P, WebGLRenderingContext, WebGL2RenderingContext]) Object.defineProperty(o, k, { value: C[k], enumerable: true });

  const PLAIN = `activeTexture attachShader bindBuffer bindFramebuffer bindRenderbuffer bindTexture blendColor blendEquation blendEquationSeparate blendFunc blendFuncSeparate clear clearColor clearDepth
    clearStencil colorMask compileShader copyTexImage2D copyTexSubImage2D cullFace deleteProgram deleteShader depthFunc depthMask depthRange detachShader disable disableVertexAttribArray drawArrays drawElements
    enable enableVertexAttribArray finish flush framebufferRenderbuffer framebufferTexture2D frontFace generateMipmap hint lineWidth linkProgram polygonOffset renderbufferStorage sampleCoverage scissor
    stencilFunc stencilFuncSeparate stencilMask stencilMaskSeparate stencilOp stencilOpSeparate texParameterf texParameteri useProgram validateProgram vertexAttrib1f vertexAttrib2f vertexAttrib3f vertexAttrib4f
    vertexAttribPointer viewport readPixels getError checkFramebufferStatus
    bindVertexArray drawArraysInstanced drawElementsInstanced vertexAttribDivisor vertexAttribIPointer readBuffer blitFramebuffer renderbufferStorageMultisample texStorage2D texStorage3D texImage3D texSubImage3D
    framebufferTextureLayer bindTransformFeedback beginTransformFeedback endTransformFeedback pauseTransformFeedback resumeTransformFeedback bindBufferBase bindBufferRange uniformBlockBinding clearBufferfi bindSampler samplerParameteri samplerParameterf copyBufferSubData drawRangeElements`.split(/\s+/);
  for (const name of PLAIN) P[name] = function (...a) {
    for (let i = 0; i < a.length; i++) { const v = a[i]; if (v == null) a[i] = 0; else if (v instanceof Obj) a[i] = v.__id; }
    return host(name, this.__cid, ...a);
  };
  P.isEnabled = function (c) { return !!host('isEnabled', this.__cid, c); };
  const T = { f: Float32Array, i: Int32Array, ui: Uint32Array };
  for (const t of ['f', 'i', 'ui']) for (const n of [1, 2, 3, 4]) {
    const s = 'uniform' + n + t, v = s + 'v';
    P[s] = function (loc, ...a) { if (loc) host(s, this.__cid, loc.__id, ...a); };
    P[v] = function (loc, d, off, len) { if (!loc) return; if (!(d instanceof T[t])) d = new T[t](d); if (off || len) d = d.subarray(off || 0, len ? (off || 0) + len : undefined); host(v, this.__cid, loc.__id, d.length / n, d); };
  }
  for (const n of [2, 3, 4]) { const s = 'uniformMatrix' + n + 'fv';
    P[s] = function (loc, tr, d, off, len) { if (!loc) return; if (!(d instanceof Float32Array)) d = new Float32Array(d); if (off || len) d = d.subarray(off || 0, len ? (off || 0) + len : undefined); host(s, this.__cid, loc.__id, d.length / (n * n), tr ? 1 : 0, d); }; }
  for (const [t, Ty] of [['fv', Float32Array], ['iv', Int32Array], ['uiv', Uint32Array]]) P['clearBuffer' + t] = function (b, i, d) { host('clearBuffer' + t, this.__cid, b, i, d instanceof Ty ? d : new Ty(d)); };

  const KINDS = [['Buffer', 'WebGLBuffer', 'b'], ['Framebuffer', 'WebGLFramebuffer', 'f'], ['Renderbuffer', 'WebGLRenderbuffer', 'r'], ['Texture', 'WebGLTexture', 't'], ['VertexArray', 'WebGLVertexArrayObject', 'v'], ['Sampler', 'WebGLSampler', 's'], ['TransformFeedback', 'WebGLTransformFeedback', 'x']];
  KINDS.forEach(([n, cls, tag], kind) => {
    P['create' + n] = function () { const o = new K[cls](host('create', this.__cid, kind)); this.__objs.set(tag + o.__id, o); return o; };
    P['delete' + n] = function (o) { if (o) { host('delete', this.__cid, kind, o.__id); this.__objs.delete(tag + o.__id); } };
    P['is' + n] = function (o) { return o instanceof K[cls] && this.__objs.has(tag + o.__id); };
  });
  P.createProgram = function () { const o = new K.WebGLProgram(host('createProgram', this.__cid)); this.__objs.set('p' + o.__id, o); return o; };
  P.createShader = function (t) { return new K.WebGLShader(host('createShader', this.__cid, t)); };
  P.isProgram = (o) => o instanceof K.WebGLProgram; P.isShader = (o) => o instanceof K.WebGLShader;
  P.shaderSource = function (s, src) { s.__src = String(src); host('shaderSource', this.__cid, s.__id, s.__src); }; P.getShaderSource = (s) => s.__src || '';
  P.bindAttribLocation = function (p, i, n) { host('bindAttribLocation', this.__cid, p.__id, i, String(n)); };
  P.getAttribLocation = function (p, n) { return host('getAttribLocation', this.__cid, p.__id, String(n)); };
  P.getFragDataLocation = function (p, n) { return host('getFragDataLocation', this.__cid, p.__id, String(n)); };
  P.getUniformLocation = function (p, n) { const i = host('getUniformLocation', this.__cid, p.__id, String(n)); return i < 0 ? null : new K.WebGLUniformLocation(i); };
  P.getProgramParameter = function (p, n) { const v = host('getProgramParameter', this.__cid, p.__id, n); return n === 0x8B82 || n === 0x8B80 || n === 0x8B83 ? !!v : v; };
  P.getShaderParameter = function (s, n) { const v = host('getShaderParameter', this.__cid, s.__id, n); return n === 0x8B81 || n === 0x8B80 ? !!v : v; };
  P.getProgramInfoLog = function (p) { return host('getProgramInfoLog', this.__cid, p.__id); }; P.getShaderInfoLog = function (s) { return host('getShaderInfoLog', this.__cid, s.__id); };
  const info = (s) => { const [size, type, ...n] = s.split(','); const o = new K.WebGLActiveInfo(0); o.size = +size; o.type = +type; o.name = n.join(','); return o; };
  P.getActiveUniform = function (p, i) { return info(host('getActiveUniform', this.__cid, p.__id, i)); }; P.getActiveAttrib = function (p, i) { return info(host('getActiveAttrib', this.__cid, p.__id, i)); };
  P.transformFeedbackVaryings = function (p, names, mode) { host('transformFeedbackVaryings', this.__cid, p.__id, mode, ...Array.from(names, String)); };
  P.getTransformFeedbackVarying = function (p, i) { return info(host('getTransformFeedbackVarying', this.__cid, p.__id, i)); };
  for (const n of [1, 2, 3, 4]) P['vertexAttrib' + n + 'fv'] = function (i, d) { this['vertexAttrib' + n + 'f'](i, ...Array.from(d).slice(0, n)); };
  P.getShaderPrecisionFormat = function (s, t) { const [a, b, c] = host('getShaderPrecisionFormat', this.__cid, s, t).split(',').map(Number); const o = new K.WebGLShaderPrecisionFormat(0); o.rangeMin = a; o.rangeMax = b; o.precision = c; return o; };
  const part = (d, off, len) => { if (ArrayBuffer.isView(d) && (off || len)) { const n = d.BYTES_PER_ELEMENT || 1; return new Uint8Array(d.buffer, d.byteOffset + (off || 0) * n, (len ? len : d.length - (off || 0)) * n); } return d; };
  P.bufferData = function (t, d, u, off, len) { if (d == null) d = 0; host('bufferData', this.__cid, t, typeof d === 'number' ? d : part(d, off, len), u); };
  P.bufferSubData = function (t, o, d, off, len) { host('bufferSubData', this.__cid, t, o, part(d, off, len)); };
  P.pixelStorei = function (p, v) { this.__store[p] = v; host('pixelStorei', this.__cid, p, +v); };
  const tex = (sub) => function (target, level, a2, ...r) {
    const op = sub ? 'texSubImage2D' : 'texImage2D'; let y = 0, w = 0, h = 0, border = 0, fmt, type, px, src = 0;
    if (sub) y = r.shift();
    if (r.length === 3) [fmt, type, px] = r; else if (sub) { [w, h, fmt, type, px] = r; if (r[5]) px = px.subarray(r[5]); } else { [w, h, border, fmt, type, px] = r; if (r[6]) px = px.subarray(r[6]); }
    if (px && !ArrayBuffer.isView(px)) {
      if (px.__ctx2d) { px.__ctx2d.__flush(); src = px.__ctx2d.__cid; px = 'c'; }
      else if (g.__mediaSource && g.__mediaSource(px, true)) { src = g.__mediaSource(px, true)[0]; px = 'c'; }
      else if (px.data && px.width) { w = px.width; h = px.height; px = px.data; }
      else return unsup(op + ' from ' + (g.__mediaSource && g.__mediaSource.empty(px) ? 'a video that was not sought yet' : px.localName || px.constructor.name));
    }
    const e = host(op, this.__cid, target, level, a2, w, h, sub ? y : border, fmt, type, px || 0, src); if (e) unsup(op + ': ' + e);
  };
  P.texImage2D = tex(false); P.texSubImage2D = tex(true);
  P.drawBuffers = function (a) { host('drawBuffers', this.__cid, a.length, new Uint32Array(a)); }; P.invalidateFramebuffer = function (t, a) { host('invalidateFramebuffer', this.__cid, t, a.length, new Uint32Array(a)); };
  P.getUniformBlockIndex = function (p, n) { return host('getUniformBlockIndex', this.__cid, p.__id, String(n)); };
  P.getActiveUniformBlockName = function (p, i) { return host('getActiveUniformBlockName', this.__cid, p.__id, i); };
  P.getActiveUniformBlockParameter = function (p, i, n) {
    if (n === 0x8A43) { const k = +host('getActiveUniformBlockParameter', this.__cid, p.__id, i, 0x8A42, 1); return new Uint32Array(k ? host('getActiveUniformBlockParameter', this.__cid, p.__id, i, n, k).split(',').map(Number) : []); }
    const v = +host('getActiveUniformBlockParameter', this.__cid, p.__id, i, n, 1); return n === 0x8A44 || n === 0x8A46 ? !!v : v; };
  P.getUniformIndices = function (p, names) { return host('getUniformIndices', this.__cid, p.__id, ...names.map(String)).split(',').map(Number); };
  P.getActiveUniforms = function (p, idx, n) { return idx.length ? host('getActiveUniforms', this.__cid, p.__id, n, ...idx).split(',').map(Number) : []; };
  P.getInternalformatParameter = function (t, f) { const s = host('getInternalformatSamples', this.__cid, t, f); return new Int32Array(s ? s.split(',').map(Number) : []); };
  P.getFramebufferAttachmentParameter = function (t, a, n) { return host('getFramebufferAttachmentParameter', this.__cid, t, a, n); };

  const BIND = { ARRAY_BUFFER_BINDING: 'b', ELEMENT_ARRAY_BUFFER_BINDING: 'b', UNIFORM_BUFFER_BINDING: 'b', PIXEL_PACK_BUFFER_BINDING: 'b', PIXEL_UNPACK_BUFFER_BINDING: 'b', COPY_READ_BUFFER_BINDING: 'b', COPY_WRITE_BUFFER_BINDING: 'b',
    TRANSFORM_FEEDBACK_BUFFER_BINDING: 'b', CURRENT_PROGRAM: 'p', FRAMEBUFFER_BINDING: 'f', READ_FRAMEBUFFER_BINDING: 'f', RENDERBUFFER_BINDING: 'r', TEXTURE_BINDING_2D: 't', TEXTURE_BINDING_CUBE_MAP: 't', TEXTURE_BINDING_3D: 't',
    TEXTURE_BINDING_2D_ARRAY: 't', VERTEX_ARRAY_BINDING: 'v', SAMPLER_BINDING: 's' };
  const KIND = {}; const set = (names, v) => { for (const n of names.split(' ')) if (C[n] !== undefined) KIND[C[n]] = v; };
  for (const n in BIND) set(n, BIND[n]);
  set('VIEWPORT SCISSOR_BOX', 'i4'); set('MAX_VIEWPORT_DIMS', 'i2'); set('COLOR_CLEAR_VALUE BLEND_COLOR', 'f4'); set('DEPTH_RANGE ALIASED_LINE_WIDTH_RANGE ALIASED_POINT_SIZE_RANGE', 'f2');
  set('DEPTH_CLEAR_VALUE LINE_WIDTH POLYGON_OFFSET_FACTOR POLYGON_OFFSET_UNITS SAMPLE_COVERAGE_VALUE', 'f1'); KIND[0x84FF] = 'f1';
  set('BLEND CULL_FACE DEPTH_TEST DEPTH_WRITEMASK DITHER POLYGON_OFFSET_FILL SAMPLE_COVERAGE_INVERT SCISSOR_TEST STENCIL_TEST RASTERIZER_DISCARD SAMPLE_ALPHA_TO_COVERAGE SAMPLE_COVERAGE', 'bool'); set('COLOR_WRITEMASK', 'b4');
  P.getParameter = function (p) {
    const two = this.__version === 2;
    switch (p) {
      case 0x1F02: return two ? 'WebGL 2.0 (OpenGL ES 3.0 Chromium)' : 'WebGL 1.0 (OpenGL ES 2.0 Chromium)';
      case 0x8B8C: return two ? 'WebGL GLSL ES 3.00 (OpenGL ES GLSL ES 3.0 Chromium)' : 'WebGL GLSL ES 1.0 (OpenGL ES GLSL ES 1.0 Chromium)';
      case 0x1F00: return 'WebKit'; case 0x1F01: return 'WebKit WebGL'; case 0x9245: return host('getString', this.__cid, 0x1F00); case 0x9246: return host('getString', this.__cid, 0x1F01);
      case 0x9240: case 0x9241: return !!this.__store[p]; case 0x9243: return this.__store[p] === undefined ? 0x9244 : this.__store[p]; case 0x86A3: return new Uint32Array(0);
    }
    const k = KIND[p], ints = (n) => host('getInts', this.__cid, p, n).split(',').map(Number), floats = (n) => host('getFloats', this.__cid, p, n).split(',').map(Number);
    switch (k) {
      case undefined: return ints(1)[0];
      case 'i4': case 'i2': return new Int32Array(ints(+k[1])); case 'f4': case 'f2': return new Float32Array(floats(+k[1])); case 'f1': return floats(1)[0];
      case 'bool': return !!ints(1)[0]; case 'b4': return ints(4).map(Boolean);
      default: { const v = ints(1)[0]; return v ? this.__objs.get(k + v) || null : null; }
    }
  };
  const FLAGS = { OES_texture_float: {}, OES_texture_float_linear: {}, OES_texture_half_float: { HALF_FLOAT_OES: 0x8D61 }, OES_texture_half_float_linear: {}, OES_standard_derivatives: { FRAGMENT_SHADER_DERIVATIVE_HINT_OES: 0x8B8B },
    OES_element_index_uint: {}, EXT_frag_depth: {}, EXT_shader_texture_lod: {}, EXT_blend_minmax: { MIN_EXT: 0x8007, MAX_EXT: 0x8008 }, EXT_color_buffer_float: {}, EXT_color_buffer_half_float: {}, EXT_float_blend: {},
    EXT_sRGB: { SRGB_EXT: 0x8C40, SRGB_ALPHA_EXT: 0x8C42, SRGB8_ALPHA8_EXT: 0x8C43, FRAMEBUFFER_ATTACHMENT_COLOR_ENCODING_EXT: 0x8210 },
    EXT_texture_filter_anisotropic: { TEXTURE_MAX_ANISOTROPY_EXT: 0x84FE, MAX_TEXTURE_MAX_ANISOTROPY_EXT: 0x84FF }, WEBGL_depth_texture: { UNSIGNED_INT_24_8_WEBGL: 0x84FA }, OES_fbo_render_mipmap: {} };
  const GLNAME = { WEBGL_depth_texture: 'GL_ANGLE_depth_texture' }, ONLY1 = ['OES_texture_float', 'OES_texture_half_float', 'OES_texture_half_float_linear', 'OES_standard_derivatives', 'OES_element_index_uint', 'EXT_frag_depth',
    'EXT_shader_texture_lod', 'EXT_blend_minmax', 'EXT_sRGB', 'WEBGL_depth_texture', 'OES_fbo_render_mipmap', 'EXT_color_buffer_half_float'], ONLY2 = ['EXT_color_buffer_float'];
  P.getExtension = function (name) {
    if (name in this.__ext) return this.__ext[name];
    let e = null;
    if (name === 'WEBGL_debug_renderer_info') e = { UNMASKED_VENDOR_WEBGL: 0x9245, UNMASKED_RENDERER_WEBGL: 0x9246 };
    else if (name === 'WEBGL_multi_draw' && host('getExtension', this.__cid, 'GL_ANGLE_multi_draw')) e = multiDraw(this);
    else if (name === 'WEBGL_lose_context') e = { loseContext() {}, restoreContext() {} };
    else if (FLAGS[name] && !(this.__version === 2 ? ONLY1 : ONLY2).includes(name) && host('getExtension', this.__cid, GLNAME[name] || 'GL_' + name)) e = { ...FLAGS[name] };
    return (this.__ext[name] = e);
  };
  // WEBGL_multi_draw: ANGLE's own calls, so that gl_DrawID counts in the shader
  const multiDraw = (gl) => {
    const i32 = (a, off, n) => { const v = a instanceof Int32Array ? a : new Int32Array(a); if (off < 0 || n < 0 || off + n > v.length) { unsup('webgl: a multi draw list shorter than its count'); return new Int32Array(Math.max(n, 0)); } return v.subarray(off, off + n); };
    const id = gl.__cid;
    return {
      multiDrawArraysWEBGL(mode, firsts, fo, counts, co, n) { host('multiDrawArrays', id, mode, i32(firsts, fo, n), i32(counts, co, n), n); },
      multiDrawElementsWEBGL(mode, counts, co, type, offsets, oo, n) { host('multiDrawElements', id, mode, i32(counts, co, n), type, i32(offsets, oo, n), n); },
      multiDrawArraysInstancedWEBGL(mode, firsts, fo, counts, co, inst, io, n) { host('multiDrawArraysInstanced', id, mode, i32(firsts, fo, n), i32(counts, co, n), i32(inst, io, n), n); },
      multiDrawElementsInstancedWEBGL(mode, counts, co, type, offsets, oo, inst, io, n) { host('multiDrawElementsInstanced', id, mode, i32(counts, co, n), type, i32(offsets, oo, n), i32(inst, io, n), n); },
    };
  };
  P.getSupportedExtensions = function () { return Object.keys(FLAGS).filter((n) => !(this.__version === 2 ? ONLY1 : ONLY2).includes(n)).concat('WEBGL_debug_renderer_info', 'WEBGL_lose_context', 'WEBGL_multi_draw'); };
  P.getContextAttributes = function () { return { ...this.__attrs }; }; P.isContextLost = () => false;
  P.fenceSync = () => new K.WebGLSync(0); P.clientWaitSync = () => 0x911A; P.deleteSync = () => {}; P.getSyncParameter = () => 0x9119; P.isSync = () => true;
  for (const n of ['getUniform', 'getVertexAttrib', 'getVertexAttribOffset', 'getTexParameter', 'getRenderbufferParameter', 'getBufferParameter', 'getAttachedShaders', 'getBufferSubData', 'getIndexedParameter', 'compressedTexImage2D',
    'compressedTexSubImage2D', 'compressedTexImage3D', 'compressedTexSubImage3D', 'createQuery', 'deleteQuery', 'beginQuery', 'endQuery', 'getQuery', 'getQueryParameter',
    'vertexAttribI4i', 'vertexAttribI4ui', 'copyTexSubImage3D',
    'getSamplerParameter', 'makeXRCompatible']) P[n] = function () { unsup('webgl.' + n); return null; };
  for (const n of ['drawingBufferWidth', 'drawingBufferHeight']) Object.defineProperty(P, n, { get() { return this.canvas[n === 'drawingBufferWidth' ? 'width' : 'height']; } });
  P.drawingBufferColorSpace = 'srgb'; P.unpackColorSpace = 'srgb';

  let next = 1; const contexts = [];
  // a canvas the page made itself has no place in the document until the page puts it there
  g.__hooks.push(() => { for (const c of contexts) if (c.canvas.__id !== c.__node) host('node', c.__cid, (c.__node = c.canvas.__id)); });
  g.__webgl = function (canvas, type, attrs) {
    if (type === 'experimental-webgl') type = 'webgl';
    if (type === 'webgpu' && g.__webgpu) return g.__webgpu(canvas);
    if (type !== 'webgl' && type !== 'webgl2') { unsup('canvas.getContext(' + type + ')'); return null; }
    if (canvas.__ctxKind) return canvas.__ctxKind === type ? canvas.__glctx : null;
    const a = Object.assign({ alpha: true, depth: true, stencil: false, antialias: true, premultipliedAlpha: true, preserveDrawingBuffer: false, powerPreference: 'default', failIfMajorPerformanceCaveat: false, desynchronized: false }, attrs || {});
    const cid = next++, version = type === 'webgl2' ? 2 : 1;
    const e = host('new', cid, version, canvas.__id, canvas.width, canvas.height, a.alpha, a.depth, a.stencil, a.antialias, a.premultipliedAlpha);
    if (e) { unsup('webgl: ' + e); return null; }
    const gl = new (version === 2 ? WebGL2RenderingContext : WebGLRenderingContext)();
    Object.assign(gl, { canvas, __cid: cid, __version: version, __attrs: a, __objs: new Map(), __store: {}, __ext: {} });
    gl.__node = canvas.__id; contexts.push(gl);
    canvas.__ctxKind = type; canvas.__glctx = gl; canvas.__onresize = () => host('resize', cid, canvas.width, canvas.height);
    return gl;
  };
  g.WebGLRenderingContext = WebGLRenderingContext; g.WebGL2RenderingContext = WebGL2RenderingContext;
})(globalThis);
