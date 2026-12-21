# Content storyboard

The content storyboard is what the person approves: what each beat says and shows, never how it moves. The shot
storyboard (seconds, motion, hand-overs) is written afterwards by the engine (`mosio-engine` `references/plan.md`
section 2) from these beats.

## Concept first, when it is not obvious

A quick sale whose facts decide it (one product, one price, one contact) needs no separate concept. A story, a lesson,
a launch, or a person who is unsure gets 2 or 3 concepts in one message, each: the world or metaphor, the main subject,
the 3-second hook (`copy.md`), and voice or text only. They differ in idea, not only in colour (for "kenapa laut asin":
a journey of one grain of salt from mountain to sea / a kitchen experiment with a pan of seawater / one big counter of
grams per litre). Recommend one in a line. The pick is locked before the beats are written: beats written for one world
break in another.

## Beats

- 3 to 6 beats, one idea each. Fewer, longer beats beat many rushed ones.
- **Role**, one of: `hook` (stop the scroll), `problem` (the pain), `fact` (one statement), `step` (one step of a
  how-to), `compare` (before and after, myth and fact, old and new price), `number` (one real figure), `proof` (a review,
  a detail, a result), `offer` (what is sold and the deal), `cta` (the one action and contact), `payoff` (the closing
  answer or lesson). Start with `hook`; over about 15 s a second `hook` in the middle is the re-hook; end with `cta`
  when selling, `cta` with the date or `payoff` when launching, `payoff` when teaching or telling.
- **On-screen text** exactly as it will show, at most 7 words, in quotes.
- **Key word**: the word in that text where the beat lands.
- **Data**: the facts or numbers from the brief that the beat uses, with their origin. Missing: `[belum ada]`, and the
  beat goes without it.
- **Subject**: what is shown, an object or idea ("the bread torn open"), not how it moves.
- **Weight**: `short`, `medium` or `long` (hook usually short, ending long). The engine turns weights into seconds; a
  narrated video takes them from the voice.
- No motion or transition words ("slams in", "zoom", "counts up") and no seconds: those are the engine's.
- With a narration script, add the beat's spoken line (`narration.md`) as a column.

Promo (illustrative; prices and contacts come from the person):

| # | Role | On-screen text | Key word | Data | Subject | Weight |
|---|---|---|---|---|---|---|
| 1 | hook | "Sarapan anak masih bingung?" | bingung | | a rushed morning table | short |
| 2 | offer | "Roti Sobek Pandan" | Pandan | | the bread torn open, steam rising | medium |
| 3 | proof | "Dipanggang tiap subuh" | subuh | baked daily before 5 (kamu) | the oven at dawn | medium |
| 4 | number | "Cuma Rp25.000" | Rp25.000 | Rp25.000 (kamu) | the price | medium |
| 5 | cta | "Pesan via WA" | WA | WA number (brand) | the order button and contact | long |

Tips ("3 cara sepatu putih tetap putih"): `hook` "Sepatu putihmu mulai kuning?", three `step` beats with the person's
own instruction in Data, the shoe as the subject, then `payoff` "Simpan, coba minggu ini".

Story ("Kenapa laut asin?"): `hook` "Hujan tawar, laut asin?", `fact` "Garamnya dari batu", two `step` beats
(washed down by rivers; left behind by evaporation), `number` "±3,5% garam" with its source, `payoff` "Asin karena
jutaan tahun penguapan". No `offer`, no `cta`, no contact.

## Story tests before showing it

- **Each row is an action, not a fact.** It says what moves and what it becomes, and what it carries in from the row
  before (an object, a shape). Two rows in a row that carry nothing are two slides.
- **One line to remember.** Write next to the beats the sentence the viewer should leave repeating. A video that only
  informs plays like a brochure.
- **The brand arrives as the answer.** After the problem, the product shows up as what solves it, ideally built from the
  thing that just acted (the chat bubble becomes the order button). Ask: why does the logo appear now?
- **Say each fact once**, and **land once**: the last thing on screen is the ending; no extra joke, no second ending.
- **A story states its change in two words with an arrow** (kuning → putih, sepi → antre). A list of looks is not a
  story yet.
- **Sound off:** picture plus on-screen words carry the point.

## Show it

Show the beats as a table and ask in one line: "Isinya sudah pas?". Approval covers text, data and order; the look
and the motion come next, in the engine.

## A reference video

A video the person wants theirs to look like ("kayak gini") is studied, never placed in the project.

- **Get it in** as a file (or 3 to 6 screenshots of key moments). With the `mosio-replicate` tools,
  `replicate-video analyze` measures cuts, shot lengths, captions and sound; otherwise use `mosio media probe` and stills.
- **Reference or footage?** When it is unclear whether the file should be on screen (their own footage, the
  `mosio-media` skill) or only its look, ask once.
- **Break it down in 4 to 6 lines** before any concept: length and number of scenes, seconds per scene, where the hook
  lands, how text appears (size, words at once, entrance), camera and transitions, colour logic, the ending, voice or
  music. Say what stills cannot show (the motion between them) instead of guessing.
- **Concepts start from it:** one close to it, one with its structure in another look, one different idea.
- **The beats inherit its rhythm:** the same number of beats where the content allows, weights matched to its scene
  lengths, the hook at the same moment.
- **May be taken:** structure, rhythm, kinds of motion, camera grammar, layout ideas. **Never:** its logo, words or
  slogans, characters, footage, music or voice, a distinctive illustration, or a frame of it. Colours come from the
  brand or typed hex values, never sampled from the reference. Rights: `mosio-replicate` `references/rights.md`.

## Revisions

- **A vague note** ("kurang greget", "kok kayak murahan", "terlalu rame") changes nothing yet. Ask three things in one
  line: where (which beat or second), which axis (pace, colour, type, size, sound or message), and compared to what (a
  moment in this video or a reference that already feels right). Then change only that.
- **Content edit** (text, data, order, a beat added or removed, a weight): change only those beats, show the table
  again, ask again.
- **After the build**, a content change goes through the engine as an edit by ID (`mosio edit P text ID "..."`) so
  only that scene re-renders; restate the approved beat it changes.
- **Another look for the same beats:** keep every fact and approved line exactly; only subjects and weights change if
  the new look has another kind of subject. Show which beats changed and ask once.
- **Several sizes:** same beats, layout rebuilt per size (`mosio-engine` `references/delivery.md`).
