# Comments from people


People rarely name a parameter. Translate the comment into the change before editing, and change one thing per comment.

| Comment | Likely cause | First change |
|---|---|---|
| "too slow", "drags" | holds past the reading time, or one idea spread over several shots | trim holds toward the floor in `mosio-engine` `references/timing.md` section 5; merge shots; leave entrance speed alone |
| "too fast", "can't follow" | lines leave before they are read, shots change before they are understood | raise holds; fewer words; fewer shot changes, not slower tweens |
| "busy", "too much" | several things moving at once, more than one accent | one mover at a time; cut the ambient layer; stagger |
| "flat", "boring" | same entrance, same size and same ground everywhere | vary entrance by role, one dominant size per shot, change the ground at a turn |
| "cheap", "templated" | defaults left in: sample palette, stock fonts, a fade on everything | your own tokens, a type pair chosen for the subject, eases by role |
| "jumpy", "glitchy" | `W_POSITION_JUMP`, `W_ONE_FRAME_POP`, a cut that lands mid-move | run `inspect --motion`; let moves settle before a cut |
| "hard to read" | type below the floor, low contrast, text moving while read | `mosio-engine` `references/layout.md` floors; `W_LOW_CONTRAST`; land, then hold still |

If a comment cannot be traced to a frame, ask for the moment (or a `mosio notes` entry) rather than guessing.


## Review notes

People leave notes on a frame or a range, with a region, in Studio or through `mosio notes add`. Each note records the
element under the region and its source `file:line`, and a capture of the frame with the region drawn on it.

1. `mosio notes list P` (open notes first). Read each with `mosio notes show P ID`: the capture, the element, its line
   now, and whether the video changed since the note was written.
2. Translate the note with the table above; fix the batch; render or take stills of the changed frames.
3. Close each note against the revision that fixed it: `mosio notes resolve P ID --revision REV`. If you will not act on
   it, reply first (`mosio notes reply P ID --text "why"`) and resolve with `--status wont-fix`; a revision is still
   required.
4. Never resolve a note you did not check in a frame.

Through MCP the same steps are `list_review_notes`, `get_review_note`, `reply_review_note`, `resolve_review_note`.
