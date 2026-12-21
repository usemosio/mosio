// Shared studio + model helpers for the Speaker QRIS showcase scenes (ES module, imported as /shared/studio.js).
export async function studio(ctx, THREE, o = {}) {
  await ctx.roomEnvironment(o.env ?? 0.5);
  const floor = new THREE.Mesh(new THREE.CircleGeometry(2, 160), new THREE.MeshStandardMaterial({ color: o.floor ?? "#11151d", roughness: 0.92 }));
  floor.rotation.x = -Math.PI / 2; floor.receiveShadow = true; ctx.scene.add(ctx.id(floor, "stage/floor"));
  const key = new THREE.DirectionalLight("#fff1e0", 2.4);
  key.position.set(-0.35, 0.55, 0.45); key.castShadow = true; key.shadow.mapSize.set(2048, 2048);
  key.shadow.bias = -0.0004; key.shadow.normalBias = 0.002;
  Object.assign(key.shadow.camera, { left: -0.3, right: 0.3, top: 0.3, bottom: -0.3, near: 0.05, far: 2 });
  ctx.scene.add(ctx.id(key, "light/key"));
  const rim = new THREE.DirectionalLight("#bcd7ff", 1.6); rim.position.set(0.3, 0.35, -0.5); ctx.scene.add(ctx.id(rim, "light/rim"));
  const amb = new THREE.HemisphereLight("#dfe8ff", "#1a1410", 0.35); ctx.scene.add(ctx.id(amb, "light/ambient"));
  const gltf = await ctx.load.gltf("/assets/speaker.glb", { prefix: "speaker" });
  ctx.scene.add(gltf.scene);
  return { gltf, model: gltf.scene, key, rim, amb, floor };
}

/** Exploded offsets in glTF space (Y up, +Z towards the front of the speaker), metres. */
export const EXPLODE = {
  "speaker/case_front": [0, 0, 0.08], "speaker/brand_stripe": [0, 0, 0.08], "speaker/display": [0, 0, 0.08], "speaker/status_led": [0, 0, 0.08],
  "speaker/grille": [0, 0, 0.125], "speaker/driver_cone": [0, 0.0, 0.05], "speaker/battery": [0, -0.012, -0.05],
  "speaker/case_back": [0, 0, -0.1], "speaker/qr_stand": [0, 0.02, -0.17],
  "speaker/button_power": [0, 0.05, 0], "speaker/button_vol_down": [0, 0.05, 0], "speaker/button_vol_up": [0, 0.05, 0],
  "speaker/screw_0": [0, 0, -0.14], "speaker/screw_1": [0, 0, -0.14], "speaker/screw_2": [0, 0, -0.14], "speaker/screw_3": [0, 0, -0.14],
};

export function exploder(ctx, THREE) {
  const base = Object.fromEntries(Object.keys(EXPLODE).map((id) => [id, ctx.get(id).position.clone()]));
  const v = new THREE.Vector3();
  return (k, only) => {
    for (const [id, off] of Object.entries(EXPLODE)) {
      const kk = only && !only.includes(id) ? 0 : k;
      ctx.get(id).position.copy(base[id]).add(v.set(off[0], off[1], off[2]).multiplyScalar(kk));
    }
  };
}

export function orbit(camera, { radius, height, angle, target = [0, 0.075, 0] }) {
  camera.position.set(Math.sin(angle) * radius, height, Math.cos(angle) * radius);
  camera.lookAt(target[0], target[1], target[2]);
}
