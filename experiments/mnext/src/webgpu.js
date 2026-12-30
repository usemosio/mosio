// navigator.gpu. The objects here hold what a script can read back; everything that reaches the graphics card is
// sent to gpu.rs as an operation name, a JSON description in which objects are numbers, and bytes where there are any.
// A pass is a list of commands until the encoder that holds it is submitted.
(function (g) {
  const host = g.__gpu; delete g.__gpu;
  const call = (op, d, bytes) => host(op, JSON.stringify(d), bytes);
  const unsup = (m) => host('unsup', JSON.stringify({ m: 'webgpu: ' + m }));
  let next = 1, info = null;
  const id = (o) => (o ? o.__id : 0);
  const list = (v, keys) => (v == null ? [] : typeof v[Symbol.iterator] === 'function' ? [...v] : keys.map((k) => v[k]));
  const size3 = (v) => { const a = list(v, ['width', 'height', 'depthOrArrayLayers']); return [a[0], a[1] ?? 1, a[2] ?? 1]; };
  const origin3 = (v) => { const a = list(v, ['x', 'y', 'z']); return [a[0] ?? 0, a[1] ?? 0, a[2] ?? 0]; };
  const rgba = (v) => list(v ?? [0, 0, 0, 0], ['r', 'g', 'b', 'a']);
  // the bytes of `data` from `offset` for `size`, both counted in elements of a typed array and in bytes otherwise
  const bytes = (data, offset, size) => {
    const per = ArrayBuffer.isView(data) && !(data instanceof DataView) ? data.BYTES_PER_ELEMENT : 1;
    const buf = ArrayBuffer.isView(data) ? data.buffer : data, base = ArrayBuffer.isView(data) ? data.byteOffset : 0, total = ArrayBuffer.isView(data) ? data.byteLength : data.byteLength;
    const off = (offset || 0) * per, len = size == null ? total - off : size * per;
    return new Uint8Array(buf, base + off, len);
  };
  class Obj { constructor(d) { this.__id = next++; this.label = (d && d.label) || ''; } }

  class GPUBuffer extends Obj {
    constructor(d) {
      super(d); this.size = d.size; this.usage = d.usage; this.mapState = 'unmapped';
      call('buffer', { id: this.__id, size: d.size, usage: d.usage });
      if (d.mappedAtCreation) { this.__map = { offset: 0, data: new Uint8Array(d.size), write: true, ranges: [] }; this.mapState = 'mapped'; }
    }
    mapAsync(mode, offset = 0, size = this.size - offset) {
      this.__map = { offset, data: new Uint8Array(call('read', { buffer: this.__id, offset, size })), write: !!(mode & 2), ranges: [] }; this.mapState = 'mapped';
      return Promise.resolve();
    }
    getMappedRange(offset = 0, size) {
      const m = this.__map; if (!m) throw new DOMException('the buffer is not mapped', 'OperationError');
      if (size == null) size = m.offset + m.data.byteLength - offset;
      const r = m.data.slice(offset - m.offset, offset - m.offset + size).buffer; m.ranges.push([offset, r]); return r;
    }
    unmap() {
      const m = this.__map; if (!m) return;
      for (const [offset, r] of m.ranges) { if (m.write && r.byteLength) call('write', { buffer: this.__id, offset }, r); if (r.transfer) r.transfer(); }
      this.__map = null; this.mapState = 'unmapped';
    }
    destroy() { this.unmap(); call('destroy', { id: this.__id }); }
  }
  class GPUTextureView extends Obj {}
  class GPUTexture extends Obj {
    constructor(d, made) {
      super(d); const s = size3(d.size);
      Object.assign(this, { width: s[0], height: s[1], depthOrArrayLayers: s[2], mipLevelCount: d.mipLevelCount ?? 1, sampleCount: d.sampleCount ?? 1, dimension: d.dimension ?? '2d', format: d.format, usage: d.usage });
      if (!made) call('texture', { id: this.__id, size: s, mipLevelCount: this.mipLevelCount, sampleCount: this.sampleCount, dimension: this.dimension, format: d.format, usage: d.usage, viewFormats: list(d.viewFormats) });
    }
    createView(d = {}) {
      const v = new GPUTextureView(d); v.__texture = this;
      call('view', { id: v.__id, texture: this.__id, format: d.format, dimension: d.dimension, aspect: d.aspect, baseMipLevel: d.baseMipLevel, mipLevelCount: d.mipLevelCount, baseArrayLayer: d.baseArrayLayer, arrayLayerCount: d.arrayLayerCount });
      return v;
    }
    destroy() { call('destroy', { id: this.__id }); }
  }
  // a texture where a view is expected stands for its default view
  const view = (v) => (v instanceof GPUTexture ? id(v.__default || (v.__default = v.createView())) : id(v));
  class GPUSampler extends Obj { constructor(d = {}) { super(d); call('sampler', { ...d, id: this.__id }); } }
  class GPUShaderModule extends Obj {
    constructor(d) { super(d); call('module', { id: this.__id, code: d.code }); }
    getCompilationInfo() { return Promise.resolve({ messages: [] }); }
  }
  class GPUBindGroupLayout extends Obj { constructor(d, made) { super(d); if (!made) call('bgl', { id: this.__id, entries: list(d.entries) }); } }
  class GPUPipelineLayout extends Obj { constructor(d) { super(d); call('layout', { id: this.__id, bgls: list(d.bindGroupLayouts).map(id) }); } }
  class GPUBindGroup extends Obj {
    constructor(d) {
      super(d);
      call('group', { id: this.__id, layout: id(d.layout), entries: list(d.entries).map((e) => {
        const r = e.resource;
        if (r instanceof GPUBuffer) return { binding: e.binding, resource: r.__id };
        if (r instanceof GPUSampler || r instanceof GPUTextureView) return { binding: e.binding, resource: r.__id };
        if (r instanceof GPUTexture) return { binding: e.binding, resource: view(r) };
        if (r && r.buffer instanceof GPUBuffer) return { binding: e.binding, resource: r.buffer.__id, offset: r.offset, size: r.size };
        unsup('a bind group entry that is not a buffer, sampler or texture view'); return { binding: e.binding, resource: 0 };
      }) });
    }
  }
  const stage = (s) => s && { module: id(s.module), entryPoint: s.entryPoint, constants: s.constants };
  class Pipeline extends Obj {
    getBindGroupLayout(index) { const l = new GPUBindGroupLayout({}, true); call('pipelineBgl', { id: l.__id, pipeline: this.__id, index }); return l; }
  }
  class GPURenderPipeline extends Pipeline {
    constructor(d) {
      super(d);
      call('renderPipeline', { id: this.__id, layout: d.layout === 'auto' ? 0 : id(d.layout),
        vertex: { ...stage(d.vertex), buffers: list(d.vertex.buffers).map((b) => b && { arrayStride: b.arrayStride, stepMode: b.stepMode, attributes: list(b.attributes) }) },
        fragment: d.fragment && { ...stage(d.fragment), targets: list(d.fragment.targets).map((t) => t && { format: t.format, blend: t.blend, writeMask: t.writeMask }) },
        primitive: d.primitive || {}, depthStencil: d.depthStencil, multisample: d.multisample || {} });
    }
  }
  class GPUComputePipeline extends Pipeline {
    constructor(d) { super(d); call('computePipeline', { id: this.__id, layout: d.layout === 'auto' ? 0 : id(d.layout), compute: stage(d.compute) }); }
  }

  class Pass {
    constructor(cmds) { this.__c = cmds; this.label = ''; }
    setPipeline(p) { this.__c.push(['pipeline', id(p)]); }
    setBindGroup(index, group, offsets, start, length) { this.__c.push(['group', index, id(group), offsets ? (start != null ? [...offsets].slice(start, start + length) : [...offsets]) : []]); }
    end() {} pushDebugGroup() {} popDebugGroup() {} insertDebugMarker() {}
  }
  class GPURenderPassEncoder extends Pass {
    setVertexBuffer(slot, buffer, offset = 0, size) { if (buffer) this.__c.push(['vertexBuffer', slot, id(buffer), offset, size ?? null]); }
    setIndexBuffer(buffer, format, offset = 0, size) { this.__c.push(['indexBuffer', id(buffer), format, offset, size ?? null]); }
    draw(vertices, instances = 1, firstVertex = 0, firstInstance = 0) { this.__c.push(['draw', vertices, instances, firstVertex, firstInstance]); }
    drawIndexed(indices, instances = 1, firstIndex = 0, baseVertex = 0, firstInstance = 0) { this.__c.push(['drawIndexed', indices, instances, firstIndex, baseVertex, firstInstance]); }
    drawIndirect(buffer, offset) { this.__c.push(['drawIndirect', id(buffer), offset]); }
    drawIndexedIndirect(buffer, offset) { this.__c.push(['drawIndexedIndirect', id(buffer), offset]); }
    setViewport(x, y, w, h, minDepth, maxDepth) { this.__c.push(['viewport', x, y, w, h, minDepth, maxDepth]); }
    setScissorRect(x, y, w, h) { this.__c.push(['scissor', x, y, w, h]); }
    setBlendConstant(c) { this.__c.push(['blendConstant', rgba(c)]); }
    setStencilReference(r) { this.__c.push(['stencilReference', r]); }
    beginOcclusionQuery() { unsup('occlusion queries'); } endOcclusionQuery() {}
    executeBundles() { unsup('render bundles'); }
  }
  class GPUComputePassEncoder extends Pass {
    dispatchWorkgroups(x, y = 1, z = 1) { this.__c.push(['dispatch', x, y, z]); }
    dispatchWorkgroupsIndirect(buffer, offset) { this.__c.push(['dispatchIndirect', id(buffer), offset]); }
  }
  const texCopy = (t) => ({ texture: id(t.texture), mipLevel: t.mipLevel, origin: origin3(t.origin), aspect: t.aspect });
  const bufCopy = (b) => ({ buffer: id(b.buffer), offset: b.offset, bytesPerRow: b.bytesPerRow, rowsPerImage: b.rowsPerImage });
  class GPUCommandBuffer { constructor(c) { this.__c = c; this.label = ''; } }
  class GPUCommandEncoder {
    constructor(d) { this.__c = []; this.label = (d && d.label) || ''; }
    beginRenderPass(d) {
      const cmds = [], ds = d.depthStencilAttachment;
      if (d.occlusionQuerySet || d.timestampWrites) unsup('queries');
      this.__c.push(['renderPass', { colorAttachments: list(d.colorAttachments).map((a) => a && { view: view(a.view), resolveTarget: a.resolveTarget ? view(a.resolveTarget) : null, clearValue: rgba(a.clearValue), loadOp: a.loadOp, storeOp: a.storeOp, depthSlice: a.depthSlice }),
        depthStencilAttachment: ds && { view: view(ds.view), depthClearValue: ds.depthClearValue, depthLoadOp: ds.depthLoadOp, depthStoreOp: ds.depthStoreOp, stencilClearValue: ds.stencilClearValue, stencilLoadOp: ds.stencilLoadOp, stencilStoreOp: ds.stencilStoreOp } }, cmds]);
      return new GPURenderPassEncoder(cmds);
    }
    beginComputePass() { const cmds = []; this.__c.push(['computePass', {}, cmds]); return new GPUComputePassEncoder(cmds); }
    copyBufferToBuffer(src, a, b, c, d) { if (b instanceof GPUBuffer) this.__c.push(['bufferToBuffer', id(src), a, id(b), c, d ?? src.size - a]); else this.__c.push(['bufferToBuffer', id(src), 0, id(a), 0, b ?? src.size]); }
    copyBufferToTexture(src, dst, size) { this.__c.push(['bufferToTexture', bufCopy(src), texCopy(dst), size3(size)]); }
    copyTextureToBuffer(src, dst, size) { this.__c.push(['textureToBuffer', texCopy(src), bufCopy(dst), size3(size)]); }
    copyTextureToTexture(src, dst, size) { this.__c.push(['textureToTexture', texCopy(src), texCopy(dst), size3(size)]); }
    clearBuffer(buffer, offset = 0, size) { this.__c.push(['clearBuffer', id(buffer), offset, size ?? null]); }
    resolveQuerySet() { unsup('queries'); } pushDebugGroup() {} popDebugGroup() {} insertDebugMarker() {}
    finish() { return new GPUCommandBuffer(this.__c); }
  }
  class GPUQueue {
    constructor() { this.label = ''; }
    submit(buffers) { call('submit', { encoders: [...buffers].map((b) => b.__c) }); }
    writeBuffer(buffer, offset, data, dataOffset, size) { const b = bytes(data, dataOffset, size); if (b.byteLength) call('write', { buffer: id(buffer), offset }, b); }
    writeTexture(destination, data, layout, size) { call('writeTexture', { destination: texCopy(destination), layout: { ...layout, offset: 0 }, size: size3(size) }, bytes(data, 0).subarray((layout && layout.offset) || 0)); }
    copyExternalImageToTexture(source, destination, size) {
      const m = g.__mediaSource && g.__mediaSource(source.source);
      if (!m) { unsup('copyExternalImageToTexture from something that is not an image or a video'); return; }
      call('externalImage', { source: m[0], origin: origin3(source.origin), flipY: !!source.flipY, premultiplied: !!destination.premultipliedAlpha, destination: texCopy(destination), size: size3(size) });
    }
    onSubmittedWorkDone() { return Promise.resolve(); }
  }
  const setLike = (names) => { const s = new Set(names); return s; };
  class GPUDevice extends Obj {
    constructor(d) {
      super(d); this.features = setLike(info.features); this.limits = { ...info.limits }; this.queue = new GPUQueue(); this.lost = new Promise(() => {});
      this.adapterInfo = adapterInfo(); this.onuncapturederror = null;
    }
    createBuffer(d) { return new GPUBuffer(d); } createTexture(d) { return new GPUTexture(d); } createSampler(d) { return new GPUSampler(d); }
    createShaderModule(d) { return new GPUShaderModule(d); } createBindGroupLayout(d) { return new GPUBindGroupLayout(d); } createPipelineLayout(d) { return new GPUPipelineLayout(d); }
    createBindGroup(d) { return new GPUBindGroup(d); } createRenderPipeline(d) { return new GPURenderPipeline(d); } createComputePipeline(d) { return new GPUComputePipeline(d); }
    createRenderPipelineAsync(d) { return Promise.resolve(new GPURenderPipeline(d)); } createComputePipelineAsync(d) { return Promise.resolve(new GPUComputePipeline(d)); }
    createCommandEncoder(d) { return new GPUCommandEncoder(d); }
    createQuerySet() { unsup('queries'); return null; } createRenderBundleEncoder() { unsup('render bundles'); return null; } importExternalTexture() { unsup('external textures'); return null; }
    // an error is not handed to the page: it ends the render, with the message
    pushErrorScope() {} popErrorScope() { return Promise.resolve(null); }
    addEventListener() {} removeEventListener() {} dispatchEvent() { return true; } destroy() {}
  }
  const adapterInfo = () => ({ vendor: info.software ? 'google' : info.vendor, architecture: info.software ? 'swiftshader' : '', device: '', description: info.device, isFallbackAdapter: false });
  class GPUAdapter {
    constructor() { this.features = setLike(info.features); this.limits = { ...info.limits }; this.info = adapterInfo(); this.isFallbackAdapter = false; }
    requestDevice(d) { return Promise.resolve(new GPUDevice(d)); }
    requestAdapterInfo() { return Promise.resolve(this.info); }
  }
  let contexts = 1;
  class GPUCanvasContext {
    constructor(canvas) { this.canvas = canvas; this.__ctx = contexts++; }
    configure(c) {
      this.__config = { device: c.device, format: c.format, usage: c.usage ?? 0x10, viewFormats: list(c.viewFormats), colorSpace: c.colorSpace ?? 'srgb', toneMapping: c.toneMapping ?? { mode: 'standard' }, alphaMode: c.alphaMode ?? 'opaque' };
      if (this.__config.colorSpace !== 'srgb') unsup('canvas colorSpace ' + this.__config.colorSpace);
      this.__make();
    }
    __make() {
      const c = this.__config, w = this.canvas.width, h = this.canvas.height;
      const t = this.__texture = new GPUTexture({ size: [w, h], format: c.format, usage: c.usage }, true);
      call('canvas', { id: t.__id, ctx: this.__ctx, node: this.canvas.__id, w, h, format: c.format, usage: c.usage, alphaMode: c.alphaMode, viewFormats: c.viewFormats });
    }
    unconfigure() { this.__config = null; this.__texture = null; call('unconfigure', { ctx: this.__ctx }); }
    getConfiguration() { return this.__config && { ...this.__config }; }
    getCurrentTexture() { if (!this.__texture) throw new DOMException('the canvas is not configured', 'InvalidStateError'); call('touch', { ctx: this.__ctx }); return this.__texture; }
  }
  g.__webgpu = (canvas) => {
    if (canvas.__ctxKind) return canvas.__ctxKind === 'webgpu' ? canvas.__gpuctx : null;
    const c = new GPUCanvasContext(canvas);
    canvas.__ctxKind = 'webgpu'; canvas.__gpuctx = c; canvas.__onresize = () => { if (c.__config) c.__make(); };
    return c;
  };
  g.navigator.gpu = {
    requestAdapter() {
      if (!info) { const r = host('init', '{}'); if (r[0] !== '{') { unsup(r); return Promise.resolve(null); } info = JSON.parse(r); }
      return Promise.resolve(new GPUAdapter());
    },
    // what Chromium answers on Linux
    getPreferredCanvasFormat: () => 'rgba8unorm',
    wgslLanguageFeatures: new Set(),
  };
  Object.assign(g, { GPUBuffer, GPUTexture, GPUTextureView, GPUSampler, GPUShaderModule, GPUBindGroupLayout, GPUPipelineLayout, GPUBindGroup, GPURenderPipeline, GPUComputePipeline, GPUCommandEncoder, GPUCommandBuffer,
    GPURenderPassEncoder, GPUComputePassEncoder, GPUQueue, GPUDevice, GPUAdapter, GPUCanvasContext,
    GPUBufferUsage: { MAP_READ: 1, MAP_WRITE: 2, COPY_SRC: 4, COPY_DST: 8, INDEX: 16, VERTEX: 32, UNIFORM: 64, STORAGE: 128, INDIRECT: 256, QUERY_RESOLVE: 512 },
    GPUTextureUsage: { COPY_SRC: 1, COPY_DST: 2, TEXTURE_BINDING: 4, STORAGE_BINDING: 8, RENDER_ATTACHMENT: 16 },
    GPUShaderStage: { VERTEX: 1, FRAGMENT: 2, COMPUTE: 4 }, GPUMapMode: { READ: 1, WRITE: 2 }, GPUColorWrite: { RED: 1, GREEN: 2, BLUE: 4, ALPHA: 8, ALL: 15 } });
})(globalThis);
