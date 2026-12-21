# Matching what is drawn

Plan each layer from `BEATS.md`: for every element in a beat, open the strip where it first appears and the one where it
leaves, and note its states in between. Then match it with the sections below.

## Text

| Property | Evidence | How to match |
|---|---|---|
| typeface | caption crops and shot frames | pick the closest face you have as a file; record the substitute in `REPLICATE.md` |
| size | a still of your scene at the same frame (`mosio stills`) next to the reference frame | adjust until the line's width and height agree to a few pixels |
| spacing | the same pair of stills | letter-spacing last, after size |
| weight, outline, shadow | zoomed crops | set them explicitly; a missing outline is the most common miss |
| caption timing and states | the caption table and `captions.jpg` | groups switch on the measured frames; each word state (not yet spoken, spoken now, spoken) gets its own colour from the crops; rebuild a pop-in from the group's first few frames |

## Position and colour

- `facts.json` and the strips are in the reference's pixels, and the Mosio canvas uses the same size: measured
  positions become CSS px as they are.
- Each shot's `palette` lists colours by share. Give them roles (ground, ink, accent, mid-tone). Compare the shot's
  first, middle and last frames (`frames/`) and its `luma`: a ground that brightens or shifts hue across the shot needs
  a tween too.

## Light and shading

Flat fills are the most common reason a rebuild looks "same show, different animator". Before calling the look
done, compare light:

- the direction of the key light and where shadows fall (cast shadows on walls and floors, contact shadows);
- rim or back light around characters (often a coloured glow from a fire, a screen or a sky);
- soft gradients across large planes, ambient occlusion in corners, vignetting;
- light that changes over time (flicker, a colour shift when the story turns) and what it spills onto.

Layer it: base fill, a gradient per plane, soft shadows (blurred shapes with multiply), rim light (an offset stroke
or blurred copy with screen/add), then a light overlay that moves. A soft 3D look in 2D needs every layer.

## Fire, water, particles

A fire is a white-hot core blown out to near white, with yellow then orange then red falling off, and a glow that
lights everything near it; flames are tall soft shapes that boil at 8–12 drawings per second, not thin spikes.
Water carries texture (streaks, ripples) and reflects the light around it. Match the boil rate and density from a
strip, not from one frame.

## Characters and objects

- Measure proportions from a frame: head height ÷ body height, limb thickness, outline width, eye size and spacing.
- Note the acting: blinks, mouth flaps on speech, idle sway, how a walk is drawn (bob only, or real steps).
- Characters and objects are original unless the person brings their own designs. Rebuild the *drawing system*
  (shapes, proportions, outline, shading), not the reference's character.

## Motion

- For each move write four things: the frame it starts, the frame it settles, the distance, and the named ease whose
  curve bends the same way in a strip. Build the tween from those numbers.
- Speed smear: Mosio's HTML renderer draws each frame sharp. If the reference shows streaks on a fast element, add them
  yourself for those frames only (a `filter: blur()` stretched along the direction of travel, or two or three
  translucent copies trailing it). Blender shots in `mosio-3d` can render true motion blur instead.

## Seams

Look at each boundary strip for what happens on the cut itself: a white frame, a smear, a wipe edge, a zoom. Build it
as part of the seam, split across the last frames of the outgoing scene and the first frames of the incoming one, or
as a transition primitive (`whip-pan`, `blur-swap`, `dip-to-color`, `iris`) of the same length.
