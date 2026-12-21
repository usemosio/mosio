// Shared bench scene: 1080x1920, 10 s. Every visible value is a pure function of t (seconds).
// The page calls window.SCENE_SEEK(t) once per frame.
(function () {
  const clamp = (x, a, b) => Math.min(b, Math.max(a, x));
  const p3out = (x) => 1 - Math.pow(1 - clamp(x, 0, 1), 3);
  const io = (x) => { x = clamp(x, 0, 1); return x < 0.5 ? 2 * x * x : 1 - Math.pow(-2 * x + 2, 2) / 2; };
  const $ = (id) => document.getElementById(id);

  const words = ['w0', 'w1', 'w2'].map($);
  const circle = $('circle'), square = $('square'), tri = $('tri'), img = $('photo');
  let gl = null; // set by setupCube()

  function seek(t) {
    // Kinetic type: words enter staggered (0.3 s apart), pulse, then swap colour at 5 s and exit at 9.2 s.
    words.forEach((w, i) => {
      const k = p3out((t - 0.3 - i * 0.3) / 0.6);
      const out = clamp((t - 9.2 - i * 0.1) / 0.4, 0, 1);
      const pulse = 1 + 0.06 * Math.sin((t - i * 0.4) * Math.PI * 2 * 0.5) * k;
      const y = (1 - k) * 140 - out * 160;
      w.style.opacity = String(k * (1 - out));
      w.style.transform = `translateY(${y.toFixed(2)}px) scale(${pulse.toFixed(4)}) rotate(${((1 - k) * -8).toFixed(2)}deg)`;
      w.style.color = t > 5 + i * 0.2 ? '#ffcc33' : '#f5f5f7';
      w.style.letterSpacing = `${(-4 + 10 * (1 - k)).toFixed(2)}px`;
    });
    // Shapes: orbiting circle, square crossing + rotating, bouncing triangle.
    const a = t * Math.PI * 2 * 0.25;
    circle.style.transform = `translate(${(540 + 330 * Math.cos(a) - 70).toFixed(2)}px, ${(1060 + 120 * Math.sin(a) - 70).toFixed(2)}px)`;
    const sx = -200 + 1480 * io((t % 5) / 5);
    square.style.transform = `translate(${sx.toFixed(2)}px, 860px) rotate(${(t * 90).toFixed(2)}deg)`;
    const by = 1240 - Math.abs(Math.sin(t * Math.PI * 0.9)) * 260;
    tri.style.transform = `translate(820px, ${by.toFixed(2)}px) rotate(${(t * -40).toFixed(2)}deg)`;
    // Image: Ken Burns push 1.0 -> 1.12 plus slow pan.
    const z = 1 + 0.12 * io(t / 10);
    img.style.transform = `translate(${(-30 * io(t / 10)).toFixed(2)}px, 0) scale(${z.toFixed(4)})`;
    if (gl) gl(t);
  }

  window.SCENE_SETUP_CUBE = function (THREE) {
    const canvas = $('gl');
    const r = new THREE.WebGLRenderer({ canvas, antialias: true, preserveDrawingBuffer: true, alpha: true });
    r.setPixelRatio(1);
    r.setSize(560, 560, false);
    const scene = new THREE.Scene();
    const cam = new THREE.PerspectiveCamera(45, 1, 0.1, 100);
    cam.position.set(0, 0, 5);
    const cube = new THREE.Mesh(new THREE.BoxGeometry(1.8, 1.8, 1.8), new THREE.MeshStandardMaterial({ color: 0x4f7cff, roughness: 0.4, metalness: 0.1 }));
    scene.add(cube);
    scene.add(new THREE.AmbientLight(0xffffff, 0.5));
    const dl = new THREE.DirectionalLight(0xffffff, 2.2); dl.position.set(3, 4, 5); scene.add(dl);
    gl = (t) => { cube.rotation.set(t * 0.7, t * 1.1, 0); r.render(scene, cam); };
  };
  window.SCENE_SEEK = seek;
})();
