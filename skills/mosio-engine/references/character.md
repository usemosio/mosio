# Characters: stickmen and simple figures that act

A character scene is judged on one thing: does the body tell the story without words. Stiff poses that slide from key
to key read as a slideshow; weight, timing and a clear silhouette read as acting. This page gives the numbers. The rig is
the `stick-figure` primitive (`node scripts/prim.mjs install P stick-figure,impact-burst`): never hand-write joint
maths, IK or a pose interpolator in a scene.

## 1. Use the rig, act in time

```html
<div class="stage" data-mosio-id="fight/hero"></div>   <!-- empty, position:absolute; inset:0 -->
<div class="stage" data-mosio-id="fight/fx"></div>
<script>
  const tl = gsap.timeline({ paused: true });
  const hero = MosioPrims.stickFigure(tl, '[data-mosio-id="fight/hero"]', { x: 200, ground: 1450, face: "determined", acts: [
    { at: 0.2, run: { to: 620, until: 1.1 } },          // arrives on 1.1
    { at: 1.5, jump: { to: 760, until: 2.1 } },         // take-off 1.5, lands 2.1 (crouch before, squash after: built in)
    { at: 2.8, strike: "punch", lunge: 40 },            // 2.8 is the CONTACT frame; the wind-up runs before it
    { at: 3.6, pose: "cheer", dur: 0.4, face: "grin" },
  ] });
  MosioPrims.impactBurst(tl, '[data-mosio-id="fight/fx"]', { at: hero.times[2].contact, point: [62, 60] });
  __mosio.timeline(tl);
</script>
```

- Every act's time is the moment that matters: a strike's `at` is contact, a jump's `until` is the landing, a run's
  `until` is the arrival. Put the sound effect, the camera `shake` or `bump`, and the `impact-burst` on exactly that
  time (`hero.times` lists them). Plan those times on the music grid first (`mosio media beats`), then write the acts.
- Poses: `idle stand guard punch kick uppercut block dodge hurt crouch stretch tuck land cheer point wave think shock sad
  stumble carry give sit sit_floor slump bow lie` (and the `_wind` wind-ups). A custom pose is an object of joint angles in degrees
  (`lean head a1s a1e a2s a2e l1h l1k l2h l2k`; 0 = hanging down, positive = toward the facing side; `1` = near limb).
- Faces: `calm happy grin angry shock hurt sad determined smug panic dizzy blink`. Change the face on the beat *before*
  the action (the thought comes first), and blink once in any hold over 2 s.
- Props follow a joint: `props: [{ el: '#parcel', joint: 'hand1', dx: 10 }]`, through rolls and falls. A hat, hair or
  hands drawn as props: add `rotate: true, mirror: true` so they tilt with the head and flip with `facing`.
- `hero.rig.jointAt('hand1', t)` gives `[x, y]` of a joint at time `t` (design px): start a throw from the hand, aim a
  kick's `impact-burst` at the foot's contact. Call it after the acts are built.
- `roll` and `jump` settle back in the pose they started from; `end: 'crouch'` (any pose) settles there instead. On a
  9:16 frame use `fall: { dir: 'down' }`: a fall back or forward lands the head a body length away, off a narrow frame.
  `sit_floor` sits on the ground (`sit` is on a chair) and `slump` is a collapse.
- A run looks right at about `900 x scale` px/s (one stride is `430 x scale` px); slower runs slide their feet. A walk's
  stride is `290 x scale` px.
- Several figures: one empty stage element each, all on one timeline. Keep under about six rigs in a scene.

## 2. Timing of an action (30 fps)

| Phase | Frames | Why |
|---|---|---|
| anticipation (wind-up, crouch) | 4 to 8 | tells the eye where the move goes; shorter = snappier, never 0 for a big move |
| action (strike, take-off) | 1 to 3 | fast is what reads as force; a 10-frame punch looks like a push |
| contact + hit-stop | 2 to 4 held | the frame the viewer feels; flash, burst, sound and shake all land here |
| follow-through / recovery | 8 to 15 | arms and head overshoot and settle (the rig's `overlap`) |
| hold before the next action | 6 to 20 | a reaction needs a beat to be seen |

- A fight is call and answer: one action per beat, the reaction on the next beat. Two characters moving big at once read
  as noise. Alternate strike, reaction, pause.
- Vary rhythm: two quick blows then a slow big one. Equal spacing reads as a machine.
- Weight: heavy things take longer to start and stop. A landing squashes (built into `jump`) and a fall bounces once.
- Arcs: a jump is a parabola (built in); a swing goes on a curve, never a straight line between two far poses: add a
  mid pose.

## 3. Staging and silhouette

- Profile and three-quarter poses read; front-on stick figures with arms over the body do not. Keep limbs clear of the
  torso in the key frame of an action (a punch is fully extended, a kick horizontal).
- The figure fills 25 to 45 % of the frame height for action, 15 to 25 % when the place matters; a close-up of the face
  for a reaction (scale the rig up, or push the camera in with `zoom-to`).
- Leave the empty space in front of the facing direction (lead room). Characters face each other across the third lines.
- One light ground line or floor; the contact shadow (on by default) keeps feet on it.
- Camera: a `shake` on a big contact (once per scene, 0.3 to 0.5 s), a `bump` or punch-in on the decisive one, a wide
  shot to show where everyone is before a chase. Never move the camera during a fast exchange: the action already moves.

## 4. Story without words

1. **Setup** (who, where, what they want) in the first 3 s: one clear pose and a prop or a clock.
2. **Obstacle** that the viewer sees before the hero does (dramatic irony makes a reaction shot land).
3. **Escalation**: each beat costs more than the one before.
4. **Turn**: the hero wins by an idea, shown as a `think` pose or a look at a prop, then the action that uses it.
5. **Payoff and button**: the goal met, a held reaction, then a small last gag or look to camera (2 s hold).

Show the thought, then the act: a look (head turn, face change) 6 to 12 frames before a move tells the viewer why.

## 5. Check it

- `mosio stills P --at` the contact frames and the frame before each: the wind-up must be visible, the contact pose
  extended, the burst present.
- `mosio frames` + `spans.mjs`: no static span over 20 frames while a character is "doing" something.
- Sound effects within one frame of their contact time (`mosio media mix`, then look at the waveform peaks).
