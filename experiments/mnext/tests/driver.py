#!/usr/bin/env python3
"""tests/driver.py <dir with ANGLE's libraries> [--print]   (Linux)
What mnext asks of its own build of ANGLE and SwiftShader (gl-driver/), without mnext:
  - the process has one thread after the context is made, after shaders are compiled and after pictures are drawn, so that
    it can be copied with fork();
  - a copy of the process goes on drawing, and draws what the first one would have;
  - the pictures are the same bytes on every processor: PICTURES is their hash, and --print prints the one of this run.
MNEXT_GL_THREADS=<n> in the environment gives the driver its threads back: then only the pictures are looked at."""
import ctypes, hashlib, os, sys
from ctypes import byref, c_char_p, c_int, c_uint, c_void_p

PICTURES = "8c4203b5591b631363435385ad43c8a984906431e7e3b538623007662cfda71b"
W, H = 320, 200

lib = os.path.abspath(sys.argv[1])
os.environ["VK_ICD_FILENAMES"] = os.path.join(lib, "vk_swiftshader_icd.json")
os.environ.pop("VK_DRIVER_FILES", None)
inline = int(os.environ.get("MNEXT_GL_THREADS") or 0) == 0
egl = ctypes.CDLL(os.path.join(lib, "libEGL.so"))
gl = ctypes.CDLL(os.path.join(lib, "libGLESv2.so"))
for name in ("eglGetPlatformDisplay", "eglCreatePbufferSurface", "eglCreateContext"): getattr(egl, name).restype = c_void_p
failed = []


def check(what, ok):
    print(("ok      " if ok else "FAILED  ") + what, flush=True)
    if not ok: failed.append(what)


def threads(when):
    n = len(os.listdir("/proc/self/task"))
    if inline: check(f"{when}: {n} thread(s)", n == 1)
    else: print(f"        {when}: {n} thread(s)", flush=True)


def ints(*v): return (c_int * len(v))(*v)


# as src/gl.rs: Vulkan, device type SwiftShader
how = (ctypes.c_ssize_t * 5)(0x3203, 0x3450, 0x3209, 0x3487, 0x3038)
dpy = c_void_p(egl.eglGetPlatformDisplay(0x3202, None, how))
if not dpy or not egl.eglInitialize(dpy, None, None): sys.exit("FAILED  ANGLE does not start")
cfg, n = c_void_p(), c_int()
egl.eglChooseConfig(dpy, ints(0x3033, 1, 0x3024, 8, 0x3023, 8, 0x3022, 8, 0x3021, 8, 0x3025, 24, 0x3040, 0x40, 0x3032, 1, 0x3031, 4, 0x3038), byref(cfg), 1, byref(n))
egl.eglBindAPI(0x30A0)
ctx = c_void_p(egl.eglCreateContext(dpy, cfg, None, ints(0x3098, 3, 0x30FB, 0, 0x33AC, 1, 0x3453, 1, 0x3038)))
surf = c_void_p(egl.eglCreatePbufferSurface(dpy, cfg, ints(0x3057, W, 0x3056, H, 0x3038)))
if not egl.eglMakeCurrent(dpy, surf, surf, ctx): sys.exit("FAILED  no context")
gl.glGetString.restype = c_char_p
print("        " + gl.glGetString(0x1F01).decode(), flush=True)
threads("after the context is made")

VERTEX = b"""#version 300 es
uniform mat4 turn; uniform float t; in vec2 at; out vec3 n; out vec2 uv;
void main() {
  float a = at.x * 6.2831853, b = (at.y - 0.5) * 3.1415927;
  vec3 p = vec3(cos(a) * cos(b), sin(b), sin(a) * cos(b)) * (1.0 + 0.08 * sin(9.0 * a + t) * exp(-b * b));
  n = mat3(turn) * p; uv = at * vec2(8.0, 4.0); gl_Position = turn * vec4(p * 0.8, 1.0);
}"""
FRAGMENT = b"""#version 300 es
precision highp float; uniform sampler2D tex; uniform mediump float shine; in vec3 n; in vec2 uv; out vec4 color;
void main() {
  vec3 m = normalize(n), l = normalize(vec3(0.4, 0.7, -0.6));
  mediump float d = max(dot(m, l), 0.0), q = inversesqrt(1.0 + d * d) / (0.3 + d);
  float s = pow(max(reflect(-l, m).z, 0.0), shine), g = log2(1.0 + abs(m.x)) + atan(m.y, m.z) * 0.1;
  color = vec4(texture(tex, uv).rgb * (0.15 + d) + vec3(s, s * q, g * 0.2), 1.0) * smoothstep(-1.2, 0.2, m.y + 1.0);
}"""


def shader(kind, text):
    s = gl.glCreateShader(kind)
    gl.glShaderSource(s, 1, byref(c_char_p(text)), None)
    gl.glCompileShader(s)
    return s


program = gl.glCreateProgram()
for kind, text in ((0x8B31, VERTEX), (0x8B30, FRAGMENT)): gl.glAttachShader(program, shader(kind, text))
gl.glLinkProgram(program)
linked = c_int()
gl.glGetProgramiv(program, 0x8B82, byref(linked))
if not linked.value:
    log = ctypes.create_string_buffer(4000)
    gl.glGetProgramInfoLog(program, 4000, None, log)
    sys.exit("FAILED  " + log.value.decode())
gl.glUseProgram(program)
threads("after shaders are compiled")

# a ball of 48 x 24 squares, in several batches of triangles, with a texture that has mipmaps and is seen at an angle
at, order = [], []
for y in range(25): at += [v for x in range(49) for v in (x / 48, y / 24)]
for y in range(24):
    for x in range(48):
        i = y * 49 + x
        order += [i, i + 1, i + 49, i + 1, i + 50, i + 49]
made = c_uint()
gl.glGenBuffers(1, byref(made)); gl.glBindBuffer(0x8892, made)
gl.glBufferData(0x8892, ctypes.c_ssize_t(4 * len(at)), (ctypes.c_float * len(at))(*at), 0x88E4)
gl.glGenBuffers(1, byref(made)); gl.glBindBuffer(0x8893, made)
gl.glBufferData(0x8893, ctypes.c_ssize_t(2 * len(order)), (ctypes.c_ushort * len(order))(*order), 0x88E4)
where = gl.glGetAttribLocation(program, b"at")
gl.glEnableVertexAttribArray(where); gl.glVertexAttribPointer(where, 2, 0x1406, 0, 0, None)
texels = bytes(v for y in range(64) for x in range(64) for v in ((x * 4) ^ (y * 2), y * 4, 255 - x * 2, 255))
gl.glGenTextures(1, byref(made)); gl.glBindTexture(0x0DE1, made)
gl.glTexImage2D(0x0DE1, 0, 0x8058, 64, 64, 0, 0x1908, 0x1401, texels)
gl.glGenerateMipmap(0x0DE1); gl.glRequestExtensionANGLE(b"GL_EXT_texture_filter_anisotropic"); gl.glTexParameteri(0x0DE1, 0x2801, 0x2703)
gl.glTexParameterf(0x0DE1, 0x84FE, ctypes.c_float(4.0))
place = lambda name: gl.glGetUniformLocation(program, name)


def frame(i):
    """The bytes of picture i."""
    # (the sines are written out, so that they are not the C library's)
    c, s = (0.96, 0.28) if i % 2 else (0.8, 0.6)
    gl.glViewport(0, 0, W, H); gl.glEnable(0x0B71); gl.glEnable(0x0BE2); gl.glBlendFunc(1, 0x0303)
    gl.glClearColor(ctypes.c_float(0.1), ctypes.c_float(0.2), ctypes.c_float(0.3), ctypes.c_float(1)); gl.glClear(0x4100)
    gl.glUniform1f(place(b"t"), ctypes.c_float(i * 0.37)); gl.glUniform1f(place(b"shine"), ctypes.c_float(12.5))
    gl.glUniformMatrix4fv(place(b"turn"), 1, 0, (ctypes.c_float * 16)(c, 0, s, 0, 0, 1, 0, 0, -s, 0, c, 0, 0.02 * i, 0, 0, 1))
    gl.glDrawElements(4, len(order), 0x1403, None)
    got = ctypes.create_string_buffer(W * H * 4)
    gl.glReadPixels(0, 0, W, H, 0x1908, 0x1401, got)
    egl.eglSwapBuffers(dpy, surf)
    return got.raw


first = [frame(i) for i in range(4)]
threads("after pictures are drawn")
check("no GL error", gl.glGetError() == 0)
check("there is something in the pictures", len({bytes(p[i:i + 4]) for p in first for i in range(0, len(p), 4)}) > 1000)
copy = inline and not failed
if copy:
    r, w = os.pipe()
    pid = os.fork()
    if pid == 0:
        h = hashlib.sha256(b"".join(frame(i) for i in range(4, 8))).digest()
        os.write(w, h + bytes([len(os.listdir("/proc/self/task"))]))
        os._exit(0)
    os.close(w)
    ends = os.waitpid(pid, 0)[1]
    said = os.read(r, 33)
second = [frame(i) for i in range(4, 8)]
if copy:
    check("a copy of the process draws the same", ends == 0 and said[:32] == hashlib.sha256(b"".join(second)).digest())
    check("with one thread", said[32:] == b"\1")
got = hashlib.sha256(b"".join(first + second)).hexdigest()
if "--print" in sys.argv: print(f"        {got}")
else: check("the pictures have the bytes they have on every processor", got == PICTURES)
sys.exit(1 if failed else 0)
