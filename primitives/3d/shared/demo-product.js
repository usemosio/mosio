// A small procedural product for the kit's example scenes (fictional "Orbit" desk speaker, ~0.82 units tall, built from
// primitives, so the examples need no model file). Every part is named and gets a semantic id `product/<name>`.
// buildProduct(K, ctx, { style: "plastic" | "clay", tokens }) -> THREE.Group (origin on the floor, centred on x/z).
export function buildProduct(K, ctx, o = {}) {
  const T = K.THREE, M = K.materials(o.tokens), g = new T.Group();
  g.name = "product";
  const body = (c) => (o.style === "clay" ? M.clay(c) : M.plastic(c));
  const cyl = (rt, rb, h, seg = 64) => new T.CylinderGeometry(rt, rb, h, seg);
  const parts = [
    ["base_plate", cyl(0.46, 0.48, 0.06), M.metal("text-dim"), 0.03],
    ["battery", cyl(0.34, 0.34, 0.22), body("surface"), 0.2],
    ["pcb", cyl(0.38, 0.38, 0.025, 6), o.style === "clay" ? M.clay("main") : M.plastic("main", { roughness: 0.4 }), 0.34],
    ["driver", new T.CylinderGeometry(0.1, 0.3, 0.12, 48, 1, true), M.metal("text", { angle: 90 }), 0.5],
    ["shell", new T.LatheGeometry([new T.Vector2(0.44, 0), new T.Vector2(0.45, 0.3), new T.Vector2(0.43, 0.62), new T.Vector2(0.405, 0.62), new T.Vector2(0.425, 0.3), new T.Vector2(0.42, 0)], 72), body("main"), 0.06],
    ["led_ring", new T.TorusGeometry(0.45, 0.018, 12, 96), M.emissive("accent"), 0.1],
    ["cap", cyl(0.44, 0.43, 0.08), M.metal("text-dim"), 0.72],
    ["knob", cyl(0.09, 0.1, 0.05, 40), body("accent"), 0.795],
    ["button_a", new T.BoxGeometry(0.07, 0.05, 0.04), body("text"), 0.45, [0.46, 0, 0]],
    ["button_b", new T.BoxGeometry(0.07, 0.05, 0.04), body("text"), 0.36, [0.46, 0, 0]],
  ];
  for (const [name, geo, mat, y, off] of parts) {
    const m = new T.Mesh(geo, mat);
    m.position.set(off ? off[0] : 0, y, off ? off[2] : 0);
    if (name === "led_ring") m.rotation.x = Math.PI / 2;
    if (name === "button_a" || name === "button_b") m.rotation.y = Math.PI / 2;
    m.castShadow = true; m.receiveShadow = true;
    if (name === "driver" || name === "shell") mat.side = T.DoubleSide;
    g.add(ctx.id(m, `product/${name}`));
  }
  return g;
}
