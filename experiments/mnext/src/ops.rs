//! The functions the page's scripts call (`__host`, `__media`, `__c2d`, `__gl`, `__gpu`): from V8's values to the page.
use crate::page::{State, st};
use crate::report::note;
use crate::{canvas2d, gl, gpu};
use blitz_dom::NodeId;
use serde_json::Value;
use std::time::Instant;

pub(crate) fn host(scope: &mut v8::HandleScope, args: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue) {
    let mut s = |i| args.get(i).to_rust_string_lossy(scope);
    let (cmd, a, b, ops) = (s(0), s(1), s(2), s(3));
    let st = st();
    st.calls += 1;
    st.apply(&ops);
    let out = st.host(&cmd, &a, &b);
    let v = v8::String::new(scope, &out).unwrap();
    rv.set(v.into());
}

/// What media.js asks: an image's or a video's size, and to bring a video to its frame.
pub(crate) fn mediacall(scope: &mut v8::HandleScope, args: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue) {
    let st = st();
    let t = Instant::now();
    let cmd = args.get(0).to_rust_string_lossy(scope);
    let s = |i, scope: &mut v8::HandleScope| args.get(i).to_rust_string_lossy(scope);
    let n = |i, scope: &mut v8::HandleScope| args.get(i).number_value(scope).unwrap_or(-1.0);
    if cmd == "bytes" {
        // a file of the project, for fetch(); what is missing or outside the project is recorded by Files
        let p = st.file(&s(1, scope));
        if let Ok(b) = std::fs::read(&p) { let store = v8::ArrayBuffer::new_backing_store_from_vec(b).make_shared(); rv.set(v8::ArrayBuffer::with_backing_store(scope, &store).into()); }
        return;
    }
    let out = match cmd.as_str() {
        "img" => {
            let src = s(1, scope);
            let p = st.image_file(&src);
            st.media.pic(&p).map(|i| format!("{},{},{}", st.media.pics[i].w, st.media.pics[i].h, i)).unwrap_or_default() }
        "video" => { let p = st.file(&s(1, scope)); st.media.probe(&p).map(|(w, h, d, sound)| format!("{w},{h},{d},{}", sound as u8)).unwrap_or_default() }
        "seek" => {
            let (vid, node, p, at) = (n(1, scope) as u32, n(2, scope) as i64, st.file(&s(3, scope)), n(4, scope));
            if st.media.video(vid, &p, at).is_none() { st.unsup.push(format!("video {} cannot be decoded", p.display())); }
            st.show_video(vid, node);
            String::new()
        }
        "show" => { st.show_video(n(1, scope) as u32, n(2, scope) as i64); String::new() }
        "poster" => {
            let (node, src) = (NodeId::from_u64(n(1, scope) as u64), s(2, scope));
            st.show_picture(node, &src, 1.0);
            if let Some(node) = st.doc.get_node_mut(node) { node.relayout(); }
            String::new()
        }
        "unsup" => { st.unsup.push(s(1, scope)); String::new() }
        "note" => { note(s(1, scope)); String::new() }
        c => panic!("media: {c}"),
    };
    st.media_ms += t.elapsed().as_secs_f64() * 1e3;
    let v = v8::String::new(scope, &out).unwrap();
    rv.set(v.into());
}

pub(crate) fn c2d(scope: &mut v8::HandleScope, args: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue) {
    let cmd = args.get(0).to_rust_string_lossy(scope);
    let st = st();
    let out = match cmd.as_str() {
        "unsup" => { st.unsup.push(args.get(1).to_rust_string_lossy(scope)); String::new() }
        "get" | "put" => {
            let num = |i, scope: &mut v8::HandleScope| args.get(i).number_value(scope).unwrap_or(0.0) as i32;
            let (cid, x, y, w, h) = (num(1, scope) as u32, num(2, scope), num(3, scope), num(4, scope), num(5, scope));
            let arr = v8::Local::<v8::ArrayBufferView>::try_from(args.get(6)).unwrap();
            let mut data = vec![0u8; (w * h * 4) as usize];
            if cmd == "put" { arr.copy_contents(&mut data); }
            st.use_skia();
            if let Some(c) = st.canvases.get_mut(&cid) { c.rect_pixels(x, y, w, h, &mut data, cmd == "put"); }
            if cmd == "get" {
                let store = arr.buffer(scope).unwrap().get_backing_store();
                // SAFETY: the view is w*h*4 bytes of this store, made by the caller for this read
                unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), (store.data().unwrap().as_ptr() as *mut u8).add(arr.byte_offset()), data.len().min(arr.byte_length())) };
            }
            String::new()
        }
"color" => canvas2d::canonical(&args.get(1).to_rust_string_lossy(scope)),
        "matrix" | "url" | "inpath" => {
            let num = |i, scope: &mut v8::HandleScope| args.get(i).number_value(scope).unwrap_or(0.0);
            let cid = num(1, scope) as u32;
            st.use_skia();
            let kind = args.get(2).to_rust_string_lossy(scope);
            let (x, y, evenodd, stroke) = (num(2, scope) as f32, num(3, scope) as f32, args.get(4).boolean_value(scope), args.get(5).boolean_value(scope));
            let quality = num(3, scope);
            st.canvases.get_mut(&cid).map(|c| match cmd.as_str() {
                "matrix" => c.transform(),
                "url" => c.file(&kind, quality),
                _ => (c.hit(x, y, evenodd, stroke) as u8).to_string(),
            }).unwrap_or_default()
        }
        "measure" => { let (cid, text) = (args.get(1).number_value(scope).unwrap() as u32, args.get(2).to_rust_string_lossy(scope)); st.c2d("measure", cid, -1.0, 0, 0, &[], &text) }
        _ => {
            let num = |i, scope: &mut v8::HandleScope| args.get(i).number_value(scope).unwrap_or(-1.0);
            let (cid, node, w, h, n) = (num(1, scope) as u32, num(2, scope), num(3, scope) as i32, num(4, scope) as i32, num(6, scope) as usize);
            let arr = v8::Local::<v8::ArrayBufferView>::try_from(args.get(5)).unwrap();
            let mut buf = vec![0f64; n];
            // SAFETY: a Vec<f64> of n numbers is n * 8 initialized bytes
            arr.copy_contents(unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, n * 8) });
            let strs = args.get(7).to_rust_string_lossy(scope);
            st.c2d("run", cid, node, w, h, &buf, &strs)
        }
    };
    let v = v8::String::new(scope, &out).unwrap();
    rv.set(v.into());
}

/// `__gl(op, context, ...arguments)`: one WebGL call.
pub(crate) fn glcall(scope: &mut v8::HandleScope, args: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue) {
    let op = args.get(0).to_rust_string_lossy(scope);
    let cid = args.get(1).number_value(scope).unwrap_or(0.0) as u32;
    let t = Instant::now();
    let mut a = Vec::with_capacity(args.length() as usize);
    for i in 2..args.length() {
        let v = args.get(i);
        a.push(if v.is_number() { gl::Arg::Num(v.number_value(scope).unwrap()) } else if v.is_boolean() { gl::Arg::Num(v.is_true() as u8 as f64) } else if v.is_string() { gl::Arg::Str(v.to_rust_string_lossy(scope)) }
            else if let Ok(view) = v8::Local::<v8::ArrayBufferView>::try_from(v) {
                let (len, off) = (view.byte_length(), view.byte_offset());
                let store = view.buffer(scope).map(|b| b.get_backing_store());
                // the pointer stays good for the call: the page's array holds the store
                match store.as_ref().and_then(|s| s.data()) { Some(p) if len > 0 => gl::Arg::Bytes(unsafe { (p.as_ptr() as *mut u8).add(off) }, len), _ => gl::Arg::Null }
            } else if let Ok(b) = v8::Local::<v8::ArrayBuffer>::try_from(v) {
                let store = b.get_backing_store();
                match store.data() { Some(p) if b.byte_length() > 0 => gl::Arg::Bytes(p.as_ptr() as *mut u8, b.byte_length()), _ => gl::Arg::Null }
            } else { gl::Arg::Null });
    }
    if std::env::var_os("MNEXT_GL_TRACE").is_some() {
        eprintln!("gl {op} {}", a.iter().map(|x| match x { gl::Arg::Num(n) => n.to_string(), gl::Arg::Str(s) => format!("{:?}", &s[..s.len().min(40)]), gl::Arg::Bytes(_, l) => format!("<{l} bytes>"), gl::Arg::Null => "null".into() }).collect::<Vec<_>>().join(" "));
    }
    let num = |i: usize| match a.get(i) { Some(gl::Arg::Num(n)) => *n, _ => 0.0 };
    let State { gl_dir, driver, gls, gl_nodes, canvases, unsup, canvas_ms, webgl_ms, gr, skia_with_webgl, media, .. } = st();
    let ret = match op.as_str() {
        "unsup" => { if let Some(gl::Arg::Str(s)) = a.first() { unsup.push(s.clone()); } gl::Ret::None }
        "new" => {
            if driver.is_none() { match gl::Driver::load(gl_dir) { Ok(d) => *driver = Some(d), Err(e) => { rv.set(v8::String::new(scope, &e).unwrap().into()); return; } } }
            // the page draws on the card: Skia joins it there, the device being open already
            if *skia_with_webgl && gr.is_none() && driver.as_ref().unwrap().gpu {
                // (one worker whose page the processor draws, among others on the card, would show)
                *gr = driver.as_mut().unwrap().skia().map_err(|e| if gl::several() { unsup.push(format!("webgl: {e}")) }).ok();
            }
            match gl::Gl::new(driver.as_mut().unwrap(), cid, num(0) as u32, num(2) as i32, num(3) as i32, num(4) != 0.0, num(5) != 0.0, num(6) != 0.0, num(7) != 0.0, num(8) != 0.0) {
                Ok(g) => { gls.insert(cid, g); if num(1) >= 0.0 { gl_nodes.insert(cid, num(1) as u64); } gl::Ret::Str(String::new()) }
                Err(e) => gl::Ret::Str(e),
            }
        }
        _ => match (gls.get_mut(&cid), driver.as_mut()) {
            (Some(g), _) if op == "node" => { if num(0) >= 0.0 { gl_nodes.insert(cid, num(0) as u64); g.dirty = true; } gl::Ret::None }
            (Some(g), Some(d)) if op == "resize" => { g.resize(d, num(0) as i32, num(1) as i32); g.dirty = true; gl::Ret::None }
            (Some(g), Some(d)) => match {
                // a 2D canvas as a texture: with Skia on the card its pixels are read under Skia's context, before this one takes over
                let mut pre = None;
                if let (Some(gr), Some(gl::Arg::Str(_)), Some(gl::Arg::Num(c))) = (gr.as_ref(), a.get(8), a.get(9).filter(|c| matches!(c, gl::Arg::Num(c) if *c < 1e6))) { d.use_skia(gr); pre = canvases.get_mut(&(*c as u32)).map(|c| (c.w, c.h, c.page_pixels())); }
                g.call(d, &op, &a, &mut |c| if pre.is_some() { pre.take() } else if c >= 1_000_000 { media.source(c).map(|p| (p.w as i32, p.h as i32, p.rgba.to_vec())) } else { canvases.get_mut(&c).map(|c| (c.w, c.h, c.page_pixels())) })
            } {
                gl::Ret::Str(s) if s.starts_with('\u{1}') => { unsup.push(format!("webgl.{op}")); gl::Ret::None }
                r => r,
            },
            _ => gl::Ret::None,
        },
    };
    let ms = t.elapsed().as_secs_f64() * 1e3;
    *canvas_ms += ms; webgl_ms.0 += ms;
    match ret {
        gl::Ret::None => {}
        gl::Ret::Num(n) => rv.set(v8::Number::new(scope, n).into()),
        gl::Ret::Str(s) => rv.set(v8::String::new(scope, &s).unwrap().into()),
    }
}

/// `__gpu(op, description, bytes)`: one WebGPU call.
pub(crate) fn gpucall(scope: &mut v8::HandleScope, args: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue) {
    let op = args.get(0).to_rust_string_lossy(scope);
    let v: Value = serde_json::from_str(&args.get(1).to_rust_string_lossy(scope)).unwrap_or(Value::Null);
    let st = st();
    if op == "unsup" { st.unsup.push(v["m"].as_str().unwrap_or("webgpu").to_string()); return; }
    if op == "init" {
        if st.gpu.is_none() { match gpu::Gpu::new(&st.gl_dir, st.real_gpu) { Ok(g) => st.gpu = Some(g), Err(e) => { rv.set(v8::String::new(scope, &e).unwrap().into()); return; } } }
        rv.set(v8::String::new(scope, &st.gpu.as_ref().unwrap().info).unwrap().into());
        return;
    }
    let Some(g) = st.gpu.as_mut() else { return };
    let a = args.get(2);
    // the pointer stays good for the call: the page's array holds the store
    let store = if let Ok(view) = v8::Local::<v8::ArrayBufferView>::try_from(a) { view.buffer(scope).map(|b| (b.get_backing_store(), view.byte_offset(), view.byte_length())) }
        else if let Ok(b) = v8::Local::<v8::ArrayBuffer>::try_from(a) { Some((b.get_backing_store(), 0, b.byte_length())) } else { None };
    // SAFETY: the range is inside the backing store, which `store` keeps alive
    let bytes: Option<&[u8]> = store.as_ref().and_then(|(s, off, len)| s.data().filter(|_| *len > 0).map(|p| unsafe { std::slice::from_raw_parts((p.as_ptr() as *const u8).add(*off), *len) }));
    if std::env::var_os("MNEXT_GPU_TRACE").is_some() { eprintln!("gpu {op} {} {}", v.to_string().chars().take(300).collect::<String>(), bytes.map(|b| if b.len() <= 16 { format!("{b:?}") } else { format!("<{} bytes>", b.len()) }).unwrap_or_default()); }
    let r = if op == "externalImage" {
        match st.media.source(v["source"].as_u64().unwrap_or(0) as u32) { Some(p) => { let (w, h, px) = (p.w, p.h, p.rgba.clone()); g.external_image(&v, w, h, &px) } None => st.unsup.push("webgpu: copyExternalImageToTexture from an image that is not loaded".into()) }
        gpu::Ret::None
    } else { g.call(&op, &v, bytes) };
    st.unsup.append(&mut g.take_errors());
    match r {
        gpu::Ret::None => {}
        gpu::Ret::Str(s) => rv.set(v8::String::new(scope, &s).unwrap().into()),
        gpu::Ret::Bytes(b) => { let store = v8::ArrayBuffer::new_backing_store_from_vec(b).make_shared(); rv.set(v8::ArrayBuffer::with_backing_store(scope, &store).into()); }
    }
}
