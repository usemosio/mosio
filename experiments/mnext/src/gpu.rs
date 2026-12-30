//! WebGPU for pages. `navigator.gpu` in webgpu.js keeps the JavaScript objects and sends each call here as an
//! operation name, a JSON description with objects named by number, and bytes where there are any; wgpu runs it.
//! Passes are recorded by the page's script and replayed here when their commands are submitted.
//! Whatever wgpu rejects goes to `errors`, and from there to the list that stops the render.
use serde_json::{json, Value};
use std::collections::HashMap;
use std::num::NonZeroU64;
use std::path::Path;
use std::sync::{Arc, Mutex};

enum Obj { Buffer(wgpu::Buffer), Texture(wgpu::Texture), View(wgpu::TextureView), Sampler(wgpu::Sampler), Module(wgpu::ShaderModule), Bgl(wgpu::BindGroupLayout),
    Layout(wgpu::PipelineLayout), Group(wgpu::BindGroup), Render(wgpu::RenderPipeline), Compute(wgpu::ComputePipeline) }

/// A canvas the page configured: the texture it draws to, shown in the page at the end of each frame it was asked for.
pub struct Canvas { pub node: u64, texture: u32, pub w: u32, pub h: u32, bgra: bool, opaque: bool, pub dirty: bool, staging: Option<wgpu::Buffer> }

pub struct Gpu { device: wgpu::Device, queue: wgpu::Queue, objs: HashMap<u32, Obj>, errors: Arc<Mutex<Vec<String>>>, pub canvases: HashMap<u32, Canvas>, pub info: String, pub ms: f64 }
pub enum Ret { None, Str(String), Bytes(Vec<u8>) }

/// A WebGPU enum value by its name in the specification.
fn name<T: for<'de> serde::Deserialize<'de>>(v: &Value) -> Option<T> { if v.is_null() { None } else { serde_json::from_value(v.clone()).ok() } }
fn n(v: &Value, d: u64) -> u64 { v.as_u64().or(v.as_f64().map(|x| x as u64)).unwrap_or(d) }
fn opt32(v: &Value) -> Option<u32> { v.as_u64().map(|x| x as u32) }
fn extent(v: &Value) -> wgpu::Extent3d { wgpu::Extent3d { width: n(&v[0], 1) as u32, height: n(&v[1], 1) as u32, depth_or_array_layers: n(&v[2], 1) as u32 } }
fn origin(v: &Value) -> wgpu::Origin3d { wgpu::Origin3d { x: n(&v[0], 0) as u32, y: n(&v[1], 0) as u32, z: n(&v[2], 0) as u32 } }
fn color(v: &Value) -> wgpu::Color { let c = |i: usize| v[i].as_f64().unwrap_or(0.0); wgpu::Color { r: c(0), g: c(1), b: c(2), a: c(3) } }

const FEATURES: &[(wgpu::Features, &str)] = &[(wgpu::Features::DEPTH_CLIP_CONTROL, "depth-clip-control"), (wgpu::Features::DEPTH32FLOAT_STENCIL8, "depth32float-stencil8"),
    (wgpu::Features::TEXTURE_COMPRESSION_BC, "texture-compression-bc"), (wgpu::Features::TEXTURE_COMPRESSION_ETC2, "texture-compression-etc2"), (wgpu::Features::TEXTURE_COMPRESSION_ASTC, "texture-compression-astc"),
    (wgpu::Features::INDIRECT_FIRST_INSTANCE, "indirect-first-instance"), (wgpu::Features::SHADER_F16, "shader-f16"), (wgpu::Features::RG11B10UFLOAT_RENDERABLE, "rg11b10ufloat-renderable"),
    (wgpu::Features::BGRA8UNORM_STORAGE, "bgra8unorm-storage"), (wgpu::Features::FLOAT32_FILTERABLE, "float32-filterable"), (wgpu::Features::FLOAT32_BLENDABLE, "float32-blendable"),
    (wgpu::Features::DUAL_SOURCE_BLENDING, "dual-source-blending"), (wgpu::Features::CLIP_DISTANCES, "clip-distances")];

impl Gpu {
    /// Opens the graphics card through Vulkan: the machine's with `real`, otherwise SwiftShader from the directory of ANGLE's libraries.
    pub fn new(gl_dir: &Path, real: bool) -> Result<Gpu, String> {
        // wgpu is built with its Vulkan backend alone, which it does not have on macOS (and panics without any)
        #[cfg(target_os = "macos")]
        if true { return Err("WebGPU is not available on macOS yet".into()); }
        if !real {
            let icd = gl_dir.join("vk_swiftshader_icd.json");
            if !icd.exists() { return Err(format!("no vk_swiftshader_icd.json in {}", gl_dir.display())); }
            std::env::set_var("VK_ICD_FILENAMES", &icd);
            // a Vulkan loader kept beside it is used in place of the machine's, which may have none
            // SAFETY: loads a shared library by path; it stays loaded for the life of the process
            if let Ok(l) = unsafe { libloading::Library::new(gl_dir.join(if cfg!(windows) { "vulkan-1.dll" } else { "libvulkan.so.1" })) } { std::mem::forget(l); }
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends: wgpu::Backends::VULKAN, ..wgpu::InstanceDescriptor::new_without_display_handle() });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).map_err(|e| format!("no Vulkan adapter: {e}"))?;
        let features = adapter.features() & FEATURES.iter().fold(wgpu::Features::empty(), |a, f| a | f.0);
        let limits = adapter.limits();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_features: features, required_limits: limits.clone(), ..Default::default() })).map_err(|e| format!("no device: {e}"))?;
        let errors: Arc<Mutex<Vec<String>>> = Default::default();
        let sink = errors.clone();
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| sink.lock().unwrap().push(e.to_string())));
        let l = &limits;
        let a = adapter.get_info();
        let info = json!({ "features": FEATURES.iter().filter(|f| features.contains(f.0)).map(|f| f.1).collect::<Vec<_>>(), "vendor": a.vendor.to_string(), "device": a.name, "software": a.device_type == wgpu::DeviceType::Cpu,
            "limits": { "maxTextureDimension1D": l.max_texture_dimension_1d, "maxTextureDimension2D": l.max_texture_dimension_2d, "maxTextureDimension3D": l.max_texture_dimension_3d, "maxTextureArrayLayers": l.max_texture_array_layers,
                "maxBindGroups": l.max_bind_groups, "maxBindingsPerBindGroup": l.max_bindings_per_bind_group, "maxDynamicUniformBuffersPerPipelineLayout": l.max_dynamic_uniform_buffers_per_pipeline_layout,
                "maxDynamicStorageBuffersPerPipelineLayout": l.max_dynamic_storage_buffers_per_pipeline_layout, "maxSampledTexturesPerShaderStage": l.max_sampled_textures_per_shader_stage, "maxSamplersPerShaderStage": l.max_samplers_per_shader_stage,
                "maxStorageBuffersPerShaderStage": l.max_storage_buffers_per_shader_stage, "maxStorageTexturesPerShaderStage": l.max_storage_textures_per_shader_stage, "maxUniformBuffersPerShaderStage": l.max_uniform_buffers_per_shader_stage,
                "maxUniformBufferBindingSize": l.max_uniform_buffer_binding_size, "maxStorageBufferBindingSize": l.max_storage_buffer_binding_size, "minUniformBufferOffsetAlignment": l.min_uniform_buffer_offset_alignment,
                "minStorageBufferOffsetAlignment": l.min_storage_buffer_offset_alignment, "maxVertexBuffers": l.max_vertex_buffers, "maxBufferSize": l.max_buffer_size, "maxVertexAttributes": l.max_vertex_attributes,
                "maxVertexBufferArrayStride": l.max_vertex_buffer_array_stride, "maxInterStageShaderVariables": l.max_inter_stage_shader_variables, "maxColorAttachments": l.max_color_attachments,
                "maxColorAttachmentBytesPerSample": l.max_color_attachment_bytes_per_sample, "maxComputeWorkgroupStorageSize": l.max_compute_workgroup_storage_size, "maxComputeInvocationsPerWorkgroup": l.max_compute_invocations_per_workgroup,
                "maxComputeWorkgroupSizeX": l.max_compute_workgroup_size_x, "maxComputeWorkgroupSizeY": l.max_compute_workgroup_size_y, "maxComputeWorkgroupSizeZ": l.max_compute_workgroup_size_z,
                "maxComputeWorkgroupsPerDimension": l.max_compute_workgroups_per_dimension } }).to_string();
        Ok(Gpu { device, queue, objs: HashMap::new(), errors, canvases: HashMap::new(), info, ms: 0.0 })
    }

    fn err(&self, m: String) { self.errors.lock().unwrap().push(m); }
    /// What wgpu refused since the last call, one line each.
    pub fn take_errors(&mut self) -> Vec<String> { self.errors.lock().unwrap().drain(..).map(|e| format!("webgpu: {}", e.lines().map(str::trim).filter(|l| !l.is_empty() && *l != "Caused by:" && *l != "Validation Error").collect::<Vec<_>>().join(": ").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(360).collect::<String>())).collect() }
    /// An enum value: missing gives the default, a name wgpu does not know is an error.
    fn en<T: for<'de> serde::Deserialize<'de>>(&self, v: &Value, d: T) -> T { if v.is_null() { return d; } name(v).unwrap_or_else(|| { self.err(format!("value {v} is not known")); d }) }
    fn buffer(&self, v: &Value) -> Option<&wgpu::Buffer> { match self.objs.get(&(n(v, 0) as u32)) { Some(Obj::Buffer(b)) => Some(b), _ => { self.err(format!("no buffer {v}")); None } } }
    fn texture(&self, v: &Value) -> Option<&wgpu::Texture> { match self.objs.get(&(n(v, 0) as u32)) { Some(Obj::Texture(b)) => Some(b), _ => { self.err(format!("no texture {v}")); None } } }
    fn view(&self, v: &Value) -> Option<&wgpu::TextureView> { match self.objs.get(&(n(v, 0) as u32)) { Some(Obj::View(b)) => Some(b), _ => { self.err(format!("no texture view {v}")); None } } }
    fn copy_texture<'a>(&'a self, v: &Value) -> Option<wgpu::TexelCopyTextureInfo<'a>> {
        Some(wgpu::TexelCopyTextureInfo { texture: self.texture(&v["texture"])?, mip_level: n(&v["mipLevel"], 0) as u32, origin: origin(&v["origin"]), aspect: self.en(&v["aspect"], wgpu::TextureAspect::All) })
    }
    fn copy_layout(v: &Value) -> wgpu::TexelCopyBufferLayout { wgpu::TexelCopyBufferLayout { offset: n(&v["offset"], 0), bytes_per_row: opt32(&v["bytesPerRow"]), rows_per_image: opt32(&v["rowsPerImage"]) } }
    fn stencil_face(&self, v: &Value) -> wgpu::StencilFaceState {
        wgpu::StencilFaceState { compare: self.en(&v["compare"], wgpu::CompareFunction::Always), fail_op: self.en(&v["failOp"], wgpu::StencilOperation::Keep), depth_fail_op: self.en(&v["depthFailOp"], wgpu::StencilOperation::Keep), pass_op: self.en(&v["passOp"], wgpu::StencilOperation::Keep) }
    }
    fn blend(&self, v: &Value) -> wgpu::BlendComponent {
        wgpu::BlendComponent { src_factor: self.en(&v["srcFactor"], wgpu::BlendFactor::One), dst_factor: self.en(&v["dstFactor"], wgpu::BlendFactor::Zero), operation: self.en(&v["operation"], wgpu::BlendOperation::Add) }
    }

    /// One call from the page. `id` in the description is the number the page gave the object it makes.
    pub fn call(&mut self, op: &str, v: &Value, bytes: Option<&[u8]>) -> Ret {
        let id = n(&v["id"], 0) as u32;
        let made = match op {
            "buffer" => {
                // mapping is done on the page's side of the bridge: a write is sent as bytes, a read is copied out
                let usage = (wgpu::BufferUsages::from_bits_truncate(wgpu::wgt::BufferUsagesBits([n(&v["usage"], 0) as u32, 0])) - wgpu::BufferUsages::MAP_READ - wgpu::BufferUsages::MAP_WRITE) | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC;
                Some(Obj::Buffer(self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: n(&v["size"], 0).next_multiple_of(4), usage, mapped_at_creation: false })))
            }
            "write" => { if let (Some(b), Some(d)) = (self.buffer(&v["buffer"]), bytes) { if d.len() % 4 == 0 { self.queue.write_buffer(b, n(&v["offset"], 0), d); } else { let mut p = d.to_vec(); p.resize(d.len().next_multiple_of(4), 0); self.queue.write_buffer(b, n(&v["offset"], 0), &p); } } None }
            "read" => {
                let (offset, size) = (n(&v["offset"], 0), n(&v["size"], 0).next_multiple_of(4));
                let Some(src) = self.buffer(&v["buffer"]) else { return Ret::None };
                let staging = self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
                let mut enc = self.device.create_command_encoder(&Default::default());
                enc.copy_buffer_to_buffer(src, offset, &staging, 0, size);
                self.queue.submit([enc.finish()]);
                return Ret::Bytes(self.mapped(&staging).unwrap_or_default());
            }
            "texture" => {
                let formats: Vec<wgpu::TextureFormat> = v["viewFormats"].as_array().into_iter().flatten().filter_map(name).collect();
                let Some(format) = name::<wgpu::TextureFormat>(&v["format"]) else { self.err(format!("texture format {} is not known", v["format"])); return Ret::None };
                Some(Obj::Texture(self.device.create_texture(&wgpu::TextureDescriptor { label: None, size: extent(&v["size"]), mip_level_count: n(&v["mipLevelCount"], 1) as u32, sample_count: n(&v["sampleCount"], 1) as u32,
                    dimension: self.en(&v["dimension"], wgpu::TextureDimension::D2), format, usage: wgpu::TextureUsages::from_bits_truncate(n(&v["usage"], 0) as u32), view_formats: &formats, texture_binding_view_dimension: None })))
            }
            "canvas" => {
                let Some(format) = name::<wgpu::TextureFormat>(&v["format"]).filter(|f| matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm)) else { self.err(format!("canvas format {}", v["format"])); return Ret::None };
                let formats: Vec<wgpu::TextureFormat> = v["viewFormats"].as_array().into_iter().flatten().filter_map(name).collect();
                let (w, h) = (n(&v["w"], 1).max(1) as u32, n(&v["h"], 1).max(1) as u32);
                let usage = wgpu::TextureUsages::from_bits_truncate(n(&v["usage"], 16) as u32) | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT;
                let old = self.canvases.insert(n(&v["ctx"], 0) as u32, Canvas { node: n(&v["node"], 0), texture: id, w, h, bgra: format == wgpu::TextureFormat::Bgra8Unorm, opaque: v["alphaMode"] != "premultiplied", dirty: false, staging: None });
                if let Some(old) = old { self.objs.remove(&old.texture); }
                Some(Obj::Texture(self.device.create_texture(&wgpu::TextureDescriptor { label: None, size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1,
                    dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &formats, texture_binding_view_dimension: None })))
            }
            "node" => { if let Some(c) = self.canvases.get_mut(&(n(&v["ctx"], 0) as u32)) { c.node = n(&v["node"], 0); c.dirty = true; } None }
            "touch" => { if let Some(c) = self.canvases.get_mut(&(n(&v["ctx"], 0) as u32)) { c.dirty = true; } None }
            "unconfigure" => { if let Some(c) = self.canvases.remove(&(n(&v["ctx"], 0) as u32)) { self.objs.remove(&c.texture); } None }
            "view" => {
                let Some(t) = self.texture(&v["texture"]) else { return Ret::None };
                Some(Obj::View(t.create_view(&wgpu::TextureViewDescriptor { label: None, format: name(&v["format"]), dimension: name(&v["dimension"]), usage: None, swizzle: Default::default(), aspect: self.en(&v["aspect"], wgpu::TextureAspect::All),
                    base_mip_level: n(&v["baseMipLevel"], 0) as u32, mip_level_count: opt32(&v["mipLevelCount"]), base_array_layer: n(&v["baseArrayLayer"], 0) as u32, array_layer_count: opt32(&v["arrayLayerCount"]) })))
            }
            "sampler" => {
                let a = |k: &str| self.en(&v[k], wgpu::AddressMode::ClampToEdge);
                let f = |k: &str| self.en(&v[k], wgpu::FilterMode::Nearest);
                Some(Obj::Sampler(self.device.create_sampler(&wgpu::SamplerDescriptor { label: None, address_mode_u: a("addressModeU"), address_mode_v: a("addressModeV"), address_mode_w: a("addressModeW"), mag_filter: f("magFilter"), min_filter: f("minFilter"),
                    mipmap_filter: self.en(&v["mipmapFilter"], wgpu::MipmapFilterMode::Nearest), lod_min_clamp: v["lodMinClamp"].as_f64().unwrap_or(0.0) as f32, lod_max_clamp: v["lodMaxClamp"].as_f64().unwrap_or(32.0) as f32,
                    compare: name(&v["compare"]), anisotropy_clamp: n(&v["maxAnisotropy"], 1).clamp(1, 16) as u16, border_color: None })))
            }
            "module" => {
                let before = self.errors.lock().unwrap().len();
                let m = self.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(v["code"].as_str().unwrap_or("").into()) });
                // the compiler's own words in place of "it did not compile"
                if self.errors.lock().unwrap().len() > before {
                    let said: Vec<String> = pollster::block_on(m.get_compilation_info()).messages.iter().map(|x| match x.location { Some(l) => format!("line {}: {}", l.line_number, x.message), None => x.message.clone() }).collect();
                    if !said.is_empty() { let mut e = self.errors.lock().unwrap(); e.truncate(before); e.push(format!("the shader does not compile: {}", said.join("; "))); }
                }
                Some(Obj::Module(m))
            }
            "bgl" => {
                let entries: Vec<wgpu::BindGroupLayoutEntry> = v["entries"].as_array().into_iter().flatten().filter_map(|e| {
                    let ty = if e["buffer"].is_object() {
                        let b = &e["buffer"];
                        let ty = match b["type"].as_str().unwrap_or("uniform") { "uniform" => wgpu::BufferBindingType::Uniform, "storage" => wgpu::BufferBindingType::Storage { read_only: false }, "read-only-storage" => wgpu::BufferBindingType::Storage { read_only: true }, o => { self.err(format!("buffer binding type {o}")); return None } };
                        wgpu::BindingType::Buffer { ty, has_dynamic_offset: b["hasDynamicOffset"] == true, min_binding_size: NonZeroU64::new(n(&b["minBindingSize"], 0)) }
                    } else if e["sampler"].is_object() {
                        wgpu::BindingType::Sampler(match e["sampler"]["type"].as_str().unwrap_or("filtering") { "filtering" => wgpu::SamplerBindingType::Filtering, "non-filtering" => wgpu::SamplerBindingType::NonFiltering, "comparison" => wgpu::SamplerBindingType::Comparison, o => { self.err(format!("sampler binding type {o}")); return None } })
                    } else if e["texture"].is_object() {
                        let t = &e["texture"];
                        let sample_type = match t["sampleType"].as_str().unwrap_or("float") { "float" => wgpu::TextureSampleType::Float { filterable: true }, "unfilterable-float" => wgpu::TextureSampleType::Float { filterable: false }, "depth" => wgpu::TextureSampleType::Depth,
                            "sint" => wgpu::TextureSampleType::Sint, "uint" => wgpu::TextureSampleType::Uint, o => { self.err(format!("texture sample type {o}")); return None } };
                        wgpu::BindingType::Texture { sample_type, view_dimension: self.en(&t["viewDimension"], wgpu::TextureViewDimension::D2), multisampled: t["multisampled"] == true }
                    } else if e["storageTexture"].is_object() {
                        let t = &e["storageTexture"];
                        let access = match t["access"].as_str().unwrap_or("write-only") { "write-only" => wgpu::StorageTextureAccess::WriteOnly, "read-only" => wgpu::StorageTextureAccess::ReadOnly, "read-write" => wgpu::StorageTextureAccess::ReadWrite, o => { self.err(format!("storage texture access {o}")); return None } };
                        wgpu::BindingType::StorageTexture { access, format: name(&t["format"])?, view_dimension: self.en(&t["viewDimension"], wgpu::TextureViewDimension::D2) }
                    } else { self.err("a bind group layout entry that is not a buffer, sampler, texture or storage texture".into()); return None };
                    Some(wgpu::BindGroupLayoutEntry { binding: n(&e["binding"], 0) as u32, visibility: wgpu::ShaderStages::from_bits_truncate(wgpu::wgt::ShaderStagesBits([n(&e["visibility"], 0) as u32, 0])), ty, count: None })
                }).collect();
                Some(Obj::Bgl(self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &entries })))
            }
            "layout" => {
                let bgls: Vec<Option<&wgpu::BindGroupLayout>> = v["bgls"].as_array().into_iter().flatten().map(|b| match self.objs.get(&(n(b, 0) as u32)) { Some(Obj::Bgl(l)) => Some(l), _ => None }).collect();
                Some(Obj::Layout(self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &bgls, immediate_size: 0 })))
            }
            "pipelineBgl" => match self.objs.get(&(n(&v["pipeline"], 0) as u32)) {
                Some(Obj::Render(p)) => Some(Obj::Bgl(p.get_bind_group_layout(n(&v["index"], 0) as u32))),
                Some(Obj::Compute(p)) => Some(Obj::Bgl(p.get_bind_group_layout(n(&v["index"], 0) as u32))),
                _ => None,
            },
            "group" => {
                let Some(Obj::Bgl(layout)) = self.objs.get(&(n(&v["layout"], 0) as u32)) else { self.err("no bind group layout".into()); return Ret::None };
                let entries: Vec<wgpu::BindGroupEntry> = v["entries"].as_array().into_iter().flatten().filter_map(|e| {
                    let resource = match self.objs.get(&(n(&e["resource"], 0) as u32))? {
                        Obj::Buffer(b) => wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: b, offset: n(&e["offset"], 0), size: NonZeroU64::new(n(&e["size"], 0)) }),
                        Obj::Sampler(s) => wgpu::BindingResource::Sampler(s),
                        Obj::View(t) => wgpu::BindingResource::TextureView(t),
                        _ => { self.err("a bind group entry that is not a buffer, sampler or texture view".into()); return None }
                    };
                    Some(wgpu::BindGroupEntry { binding: n(&e["binding"], 0) as u32, resource })
                }).collect();
                Some(Obj::Group(self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &entries })))
            }
            "renderPipeline" => self.render_pipeline(v).map(Obj::Render),
            "computePipeline" => {
                let c = &v["compute"];
                let Some(Obj::Module(module)) = self.objs.get(&(n(&c["module"], 0) as u32)) else { self.err("no shader module".into()); return Ret::None };
                let layout = match self.objs.get(&(n(&v["layout"], 0) as u32)) { Some(Obj::Layout(l)) => Some(l), _ => None };
                let constants: Vec<(&str, f64)> = c["constants"].as_object().into_iter().flatten().map(|(k, x)| (k.as_str(), x.as_f64().unwrap_or(0.0))).collect();
                Some(Obj::Compute(self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: None, layout, module, entry_point: c["entryPoint"].as_str(),
                    compilation_options: wgpu::PipelineCompilationOptions { constants: &constants, ..Default::default() }, cache: None })))
            }
            "writeTexture" => {
                if let (Some(dst), Some(d)) = (self.copy_texture(&v["destination"]), bytes) { self.queue.write_texture(dst, d, Self::copy_layout(&v["layout"]), extent(&v["size"])); }
                None
            }
            "submit" => { self.submit(v); None }
            "destroy" => { match self.objs.remove(&id) { Some(Obj::Buffer(b)) => b.destroy(), Some(Obj::Texture(t)) => t.destroy(), _ => {} } None }
            "drop" => { self.objs.remove(&id); None }
            _ => { self.err(format!("operation {op}")); None }
        };
        if let Some(o) = made { self.objs.insert(id, o); }
        Ret::None
    }

    fn render_pipeline(&self, v: &Value) -> Option<wgpu::RenderPipeline> {
        let module = |v: &Value| match self.objs.get(&(n(&v["module"], 0) as u32)) { Some(Obj::Module(m)) => Some(m), _ => { self.err("no shader module".into()); None } };
        let layout = match self.objs.get(&(n(&v["layout"], 0) as u32)) { Some(Obj::Layout(l)) => Some(l), _ => None };
        let vx = &v["vertex"];
        let attributes: Vec<Vec<wgpu::VertexAttribute>> = vx["buffers"].as_array().into_iter().flatten().map(|b| b["attributes"].as_array().into_iter().flatten().filter_map(|a|
            Some(wgpu::VertexAttribute { format: name(&a["format"]).or_else(|| { self.err(format!("vertex format {}", a["format"])); None })?, offset: n(&a["offset"], 0), shader_location: n(&a["shaderLocation"], 0) as u32 })).collect()).collect();
        let buffers: Vec<Option<wgpu::VertexBufferLayout>> = vx["buffers"].as_array().into_iter().flatten().zip(&attributes).map(|(b, a)| if b.is_null() { None } else {
            Some(wgpu::VertexBufferLayout { array_stride: n(&b["arrayStride"], 0), step_mode: self.en(&b["stepMode"], wgpu::VertexStepMode::Vertex), attributes: a }) }).collect();
        let consts = |v: &Value| -> Vec<(String, f64)> { v["constants"].as_object().into_iter().flatten().map(|(k, x)| (k.clone(), x.as_f64().unwrap_or(0.0))).collect() };
        let (vc, fc) = (consts(vx), consts(&v["fragment"]));
        let (vc, fc): (Vec<(&str, f64)>, Vec<(&str, f64)>) = (vc.iter().map(|c| (c.0.as_str(), c.1)).collect(), fc.iter().map(|c| (c.0.as_str(), c.1)).collect());
        let targets: Vec<Option<wgpu::ColorTargetState>> = v["fragment"]["targets"].as_array().into_iter().flatten().map(|t| if t.is_null() { None } else {
            Some(wgpu::ColorTargetState { format: name(&t["format"])?, blend: t["blend"].is_object().then(|| wgpu::BlendState { color: self.blend(&t["blend"]["color"]), alpha: self.blend(&t["blend"]["alpha"]) }),
                write_mask: wgpu::ColorWrites::from_bits_truncate(n(&t["writeMask"], 15) as u32) }) }).collect();
        let fragment = if v["fragment"].is_object() { Some(wgpu::FragmentState { module: module(&v["fragment"])?, entry_point: v["fragment"]["entryPoint"].as_str(), targets: &targets, compilation_options: wgpu::PipelineCompilationOptions { constants: &fc, ..Default::default() } }) } else { None };
        let p = &v["primitive"];
        let d = &v["depthStencil"];
        let depth_stencil = if d.is_object() { Some(wgpu::DepthStencilState { format: name(&d["format"])?, depth_write_enabled: d["depthWriteEnabled"].as_bool(), depth_compare: name(&d["depthCompare"]),
            stencil: wgpu::StencilState { front: self.stencil_face(&d["stencilFront"]), back: self.stencil_face(&d["stencilBack"]), read_mask: n(&d["stencilReadMask"], 0xFFFF_FFFF) as u32, write_mask: n(&d["stencilWriteMask"], 0xFFFF_FFFF) as u32 },
            bias: wgpu::DepthBiasState { constant: d["depthBias"].as_i64().unwrap_or(0) as i32, slope_scale: d["depthBiasSlopeScale"].as_f64().unwrap_or(0.0) as f32, clamp: d["depthBiasClamp"].as_f64().unwrap_or(0.0) as f32 } }) } else { None };
        let m = &v["multisample"];
        Some(self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor { label: None, layout,
            vertex: wgpu::VertexState { module: module(vx)?, entry_point: vx["entryPoint"].as_str(), buffers: &buffers, compilation_options: wgpu::PipelineCompilationOptions { constants: &vc, ..Default::default() } },
            fragment,
            primitive: wgpu::PrimitiveState { topology: self.en(&p["topology"], wgpu::PrimitiveTopology::TriangleList), strip_index_format: name(&p["stripIndexFormat"]), front_face: self.en(&p["frontFace"], wgpu::FrontFace::Ccw),
                cull_mode: match p["cullMode"].as_str() { Some("front") => Some(wgpu::Face::Front), Some("back") => Some(wgpu::Face::Back), _ => None }, unclipped_depth: p["unclippedDepth"] == true, ..Default::default() },
            depth_stencil, multisample: wgpu::MultisampleState { count: n(&m["count"], 1) as u32, mask: n(&m["mask"], 0xFFFF_FFFF), alpha_to_coverage_enabled: m["alphaToCoverageEnabled"] == true },
            multiview_mask: None, cache: None }))
    }

    /// Replays the commands of the encoders the page submitted, in order.
    fn submit(&mut self, v: &Value) {
        let t = std::time::Instant::now();
        let mut done = vec![];
        for cmds in v["encoders"].as_array().into_iter().flatten() {
            let mut enc = self.device.create_command_encoder(&Default::default());
            for c in cmds.as_array().into_iter().flatten() {
                match c[0].as_str().unwrap_or("") {
                    "renderPass" => {
                        let d = &c[1];
                        let targets: Vec<Option<wgpu::RenderPassColorAttachment>> = d["colorAttachments"].as_array().into_iter().flatten().map(|a| if a.is_null() { None } else {
                            Some(wgpu::RenderPassColorAttachment { view: self.view(&a["view"])?, depth_slice: opt32(&a["depthSlice"]), resolve_target: if a["resolveTarget"].is_null() { None } else { self.view(&a["resolveTarget"]) },
                                ops: wgpu::Operations { load: if a["loadOp"] == "clear" { wgpu::LoadOp::Clear(color(&a["clearValue"])) } else { wgpu::LoadOp::Load }, store: if a["storeOp"] == "discard" { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } } }) }).collect();
                        let ds = &d["depthStencilAttachment"];
                        let store = |v: &Value| if v == "discard" { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store };
                        let depth = if ds.is_object() { self.view(&ds["view"]).map(|view| wgpu::RenderPassDepthStencilAttachment { view,
                            depth_ops: ds["depthLoadOp"].is_string().then(|| wgpu::Operations { load: if ds["depthLoadOp"] == "clear" { wgpu::LoadOp::Clear(ds["depthClearValue"].as_f64().unwrap_or(1.0) as f32) } else { wgpu::LoadOp::Load }, store: store(&ds["depthStoreOp"]) }),
                            stencil_ops: ds["stencilLoadOp"].is_string().then(|| wgpu::Operations { load: if ds["stencilLoadOp"] == "clear" { wgpu::LoadOp::Clear(n(&ds["stencilClearValue"], 0) as u32) } else { wgpu::LoadOp::Load }, store: store(&ds["stencilStoreOp"]) }) }) } else { None };
                        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: None, color_attachments: &targets, depth_stencil_attachment: depth, timestamp_writes: None, occlusion_query_set: None, multiview_mask: None });
                        for p in c[2].as_array().into_iter().flatten() {
                            let a = |i: usize| n(&p[i], 0);
                            match p[0].as_str().unwrap_or("") {
                                "pipeline" => if let Some(Obj::Render(x)) = self.objs.get(&(a(1) as u32)) { pass.set_pipeline(x); },
                                "group" => { let off: Vec<u32> = p[3].as_array().into_iter().flatten().map(|o| n(o, 0) as u32).collect(); match self.objs.get(&(a(2) as u32)) { Some(Obj::Group(g)) => pass.set_bind_group(a(1) as u32, g, &off), _ => pass.set_bind_group(a(1) as u32, None, &off) } }
                                "vertexBuffer" => if let Some(b) = self.buffer(&p[2]) { pass.set_vertex_buffer(a(1) as u32, if p[4].is_null() { b.slice(a(3)..) } else { b.slice(a(3)..a(3) + a(4)) }); },
                                "indexBuffer" => if let Some(b) = self.buffer(&p[1]) { pass.set_index_buffer(if p[4].is_null() { b.slice(a(3)..) } else { b.slice(a(3)..a(3) + a(4)) }, self.en(&p[2], wgpu::IndexFormat::Uint16)); },
                                "draw" => pass.draw(a(3) as u32..(a(3) + a(1)) as u32, a(4) as u32..(a(4) + a(2)) as u32),
                                "drawIndexed" => pass.draw_indexed(a(3) as u32..(a(3) + a(1)) as u32, p[4].as_i64().unwrap_or(0) as i32, a(5) as u32..(a(5) + a(2)) as u32),
                                "drawIndirect" => if let Some(b) = self.buffer(&p[1]) { pass.draw_indirect(b, a(2)); },
                                "drawIndexedIndirect" => if let Some(b) = self.buffer(&p[1]) { pass.draw_indexed_indirect(b, a(2)); },
                                "viewport" => { let f = |i: usize| p[i].as_f64().unwrap_or(0.0) as f32; pass.set_viewport(f(1), f(2), f(3), f(4), f(5), f(6)); }
                                "scissor" => pass.set_scissor_rect(a(1) as u32, a(2) as u32, a(3) as u32, a(4) as u32),
                                "blendConstant" => pass.set_blend_constant(color(&p[1])),
                                "stencilReference" => pass.set_stencil_reference(a(1) as u32),
                                o => self.err(format!("render pass command {o}")),
                            }
                        }
                    }
                    "computePass" => {
                        let mut pass = enc.begin_compute_pass(&Default::default());
                        for p in c[2].as_array().into_iter().flatten() {
                            let a = |i: usize| n(&p[i], 0);
                            match p[0].as_str().unwrap_or("") {
                                "pipeline" => if let Some(Obj::Compute(x)) = self.objs.get(&(a(1) as u32)) { pass.set_pipeline(x); },
                                "group" => { let off: Vec<u32> = p[3].as_array().into_iter().flatten().map(|o| n(o, 0) as u32).collect(); match self.objs.get(&(a(2) as u32)) { Some(Obj::Group(g)) => pass.set_bind_group(a(1) as u32, g, &off), _ => pass.set_bind_group(a(1) as u32, None, &off) } }
                                "dispatch" => pass.dispatch_workgroups(a(1) as u32, n(&p[2], 1) as u32, n(&p[3], 1) as u32),
                                "dispatchIndirect" => if let Some(b) = self.buffer(&p[1]) { pass.dispatch_workgroups_indirect(b, a(2)); },
                                o => self.err(format!("compute pass command {o}")),
                            }
                        }
                    }
                    "bufferToBuffer" => if let (Some(s), Some(d)) = (self.buffer(&c[1]), self.buffer(&c[3])) { enc.copy_buffer_to_buffer(s, n(&c[2], 0), d, n(&c[4], 0), n(&c[5], 0)); },
                    "bufferToTexture" => if let (Some(s), Some(d)) = (self.buffer(&c[1]["buffer"]), self.copy_texture(&c[2])) { enc.copy_buffer_to_texture(wgpu::TexelCopyBufferInfo { buffer: s, layout: Self::copy_layout(&c[1]) }, d, extent(&c[3])); },
                    "textureToBuffer" => if let (Some(s), Some(d)) = (self.copy_texture(&c[1]), self.buffer(&c[2]["buffer"])) { enc.copy_texture_to_buffer(s, wgpu::TexelCopyBufferInfo { buffer: d, layout: Self::copy_layout(&c[2]) }, extent(&c[3])); },
                    "textureToTexture" => if let (Some(s), Some(d)) = (self.copy_texture(&c[1]), self.copy_texture(&c[2])) { enc.copy_texture_to_texture(s, d, extent(&c[3])); },
                    "clearBuffer" => if let Some(b) = self.buffer(&c[1]) { enc.clear_buffer(b, n(&c[2], 0), c[3].as_u64()); },
                    o => self.err(format!("command {o}")),
                }
            }
            done.push(enc.finish());
        }
        self.queue.submit(done);
        self.ms += t.elapsed().as_secs_f64() * 1e3;
    }

    /// Copies an image or a video frame (straight RGBA rows from the top) into a texture: `copyExternalImageToTexture`.
    pub fn external_image(&mut self, v: &Value, w: u32, h: u32, rgba: &[u8]) {
        let (o, size) = (origin(&v["origin"]), extent(&v["size"]));
        if o.x + size.width > w || o.y + size.height > h { return self.err("copyExternalImageToTexture outside the image".into()); }
        let mut px = Vec::with_capacity((size.width * size.height * 4) as usize);
        for y in 0..size.height {
            let y = if v["flipY"] == true { size.height - 1 - y } else { y } + o.y;
            px.extend_from_slice(&rgba[((y * w + o.x) * 4) as usize..][..(size.width * 4) as usize]);
        }
        if v["premultiplied"] == true { for p in px.chunks_exact_mut(4) { let a = p[3] as u32; for c in &mut p[..3] { *c = ((*c as u32 * a + 127) / 255) as u8; } } }
        let Some(dst) = self.copy_texture(&v["destination"]) else { return };
        if dst.texture.format() == wgpu::TextureFormat::Bgra8Unorm { for p in px.chunks_exact_mut(4) { p.swap(0, 2); } }
        else if !matches!(dst.texture.format(), wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb) { return self.err(format!("copyExternalImageToTexture to a {:?} texture", dst.texture.format())); }
        self.queue.write_texture(dst, &px, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.width * 4), rows_per_image: Some(size.height) }, size);
    }

    /// The bytes of a buffer made to be read, once the graphics card has caught up.
    fn mapped(&self, b: &wgpu::Buffer) -> Option<Vec<u8>> {
        b.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        let out = b.slice(..).get_mapped_range().ok()?.to_vec();
        b.unmap();
        Some(out)
    }

    /// What a canvas shows after this frame: RGBA rows from the top, alpha not multiplied in. The canvas starts the next frame empty, as in a browser.
    pub fn pixels(&mut self, ctx: u32) -> Option<Vec<u8>> {
        let t = std::time::Instant::now();
        let c = self.canvases.get_mut(&ctx)?;
        c.dirty = false;
        let (w, h, bgra, opaque) = (c.w, c.h, c.bgra, c.opaque);
        let row = (w * 4).next_multiple_of(256);
        let staging = c.staging.get_or_insert_with(|| self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (row * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false })).clone();
        let Some(Obj::Texture(tex)) = self.objs.get(&c.texture) else { return None };
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(tex.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &staging, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } }, wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
        let view = tex.create_view(&Default::default());
        enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: None, color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store } })], depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None, multiview_mask: None });
        self.queue.submit([enc.finish()]);
        let data = self.mapped(&staging)?;
        let mut out = vec![0u8; (w * h * 4) as usize];
        for y in 0..h as usize {
            let (src, dst) = (&data[y * row as usize..][..w as usize * 4], &mut out[y * w as usize * 4..][..w as usize * 4]);
            dst.copy_from_slice(src);
            if bgra { for p in dst.chunks_exact_mut(4) { p.swap(0, 2); } }
            if opaque { for p in dst.chunks_exact_mut(4) { p[3] = 255; } }
            // the page's picture of a canvas is kept with alpha not multiplied in
            else { for p in dst.chunks_exact_mut(4) { let a = p[3] as u32; if a != 0 && a != 255 { for c in &mut p[..3] { *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8; } } } }
        }
        self.ms += t.elapsed().as_secs_f64() * 1e3;
        Some(out)
    }
}
