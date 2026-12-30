/* The hard case's motion, shared by both projects: a large element moves, turns and changes its blur; a glass panel crosses it. */
window.buildHard = function (root, tl) {
  const $ = (s) => root.querySelector(s);
  tl.fromTo($(".cloud"), { x: -180, y: -60, rotation: -8, filter: "blur(24px)" }, { x: 180, y: 60, rotation: 14, filter: "blur(80px)", duration: 5, ease: "none" }, 0);
  tl.fromTo($(".panel"), { x: -160, y: 30 }, { x: 160, y: -30, duration: 5, ease: "none" }, 0);
};
