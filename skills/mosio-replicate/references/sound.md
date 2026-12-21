# Sound in a replica

`replicate-video analyze` extracts the soundtrack (`audio.wav`) and measures it: loudness, `audio.silences`, onsets and a
tempo when there is a clear beat. How the sound is used depends on the request.

| Request | Sound plan |
|---|---|
| exact replica of the person's own video | `audio.wav` as a single clip on an audio track, frame 0 to the end; nothing added or changed |
| replica with a new length | the soundtrack split and refitted (below) |
| adapted video for another brand | their own voice-over or music if they have it; otherwise match the measured design (loudness, onset density, whether cuts sit on beats or on words) with sound they may use |
| new sound requested (their track, a voice-over, silence) | follow the request; the reference soundtrack is not used |

Tracks, clips and the mix are covered by the `mosio-media` skill.

## Refitting the soundtrack to new scene lengths

1. **Split points.** Split the soundtrack where the scenes change, then move each split to the nearest entry in
   `audio.silences` from `facts.json`, so every split falls in a pause.
2. **One clip per piece.** Put each piece on the same audio track at its new scene's start frame.
3. **Fit by speed.** Set each clip's `speed` (pitch is kept) so its length matches the scene:

   | Content of the piece | `speed` range that still sounds natural |
   |---|---|
   | music, no voice | 0.8 to 1.25 |
   | any voice | 0.95 to 1.05 |

   Outside that range, leave `speed: 1`: shorten the clip with `trim`, or lengthen it with a second clip of the
   same file's tail placed after it with `fade_out` over about 30 frames.
4. **Joins.** Overlap neighbouring clips by one or two frames (Mosio crossfades an overlap with equal power), give the
   first clip `fade_in` of about 5 frames and the last `fade_out` of about one second.
5. **Check.** `mosio media mix P -o mix.wav`, then list in the report every scene where the refitted sound no longer
   lines up with the picture.

A kept soundtrack can contradict new on-screen copy (a spoken product name, a price). Record each scene where that
happens on the `voice/copy mismatch` line of `REPLICATE.md`.
