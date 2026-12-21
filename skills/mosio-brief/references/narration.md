# Narration script

Write the script before anything is recorded or generated, and get a yes on it: a generated take is paid for by the
person, and a recorded one costs them a session. Writing for the ear, pace and directing a voice are covered in depth in
`mosio-media` `references/voice.md`; this page is the script itself.

## Size it to the length

- Plan 2.5 to 3 words a second (`mosio-engine` `references/timing.md` section 5); Indonesian, with longer words, sits
  nearer 2.2 to 2.5, about 12 to 15 characters a second. A 20 s video holds about 45 to 55 words.
- Leave the ending silent or nearly so: the last beat is held 2 s or more after the last word.
- Too long for a fixed length: cut a point, not the pauses. The recorded voice sets the scene lengths afterwards.

## Structure

| Part | Share | What it does |
|---|---|---|
| hook | first sentence, spoken by 0.3 s | the question, the surprise or the result; no greeting, no name |
| setup | 10 to 20 % | the problem or the situation the viewer recognises |
| body | 50 to 65 % | the points, one per sentence, each with its picture; a re-hook near the middle over 15 s |
| payoff | at 70 to 85 % | the answer that closes the hook's loop |
| close | last line | the action (selling) or the line to remember (story, lesson) |

## Write it for listening

- One idea per sentence, about 15 words or fewer, subject first.
- Numbers, units and abbreviations written as they are said: "dua puluh lima ribu", "tiga setengah persen", "BPOM" as
  "be-pe-o-em" when the voice might misread it.
- Say what the picture shows at the moment it shows it; never "seperti yang kamu lihat".
- No brackets, no stacked clauses, at most three items in one breath.
- Read it aloud at speaking speed; where you stumble, the voice will too.

## Script format

One line per beat, the beat number from the storyboard, the words exactly as spoken, and the delivery note apart:

```
Naskah (≈48 kata, ±20 detik)
b1 hook   | Kenapa air laut asin, padahal hujan itu tawar?          | heran, naik di "tawar"
b2 fact   | Jawabannya ada di batu-batuan di darat.                 | tenang
b3 step   | Hujan mengikis garam dari batuan, sungai membawanya ke laut. | pelan, jeda sesudah "laut"
b4 step   | Lalu air laut menguap, tapi garamnya tertinggal.        | tekan "tertinggal"
b5 payoff | Jadi laut itu asin karena jutaan tahun penguapan.        | yakin, turun di akhir
b6 close  | Coba cicipi air hujan. Tawar, kan?                      | ringan, senyum
```

Keep delivery notes and any provider tags out of the words you will later match against captions. A dialogue gives one
line per turn with its speaker, and each character keeps one voice for the whole video.

## Check before the yes

- Word count against the length (above); every number in it has a source in the brief.
- Each beat's spoken line and its on-screen line agree: the screen shows the key word or the number, not the sentence.
- The hook is the first words; the brand's name is not before the ending.
- Read once for words that are hard to say together or easy to mishear.

## After the yes

The voice comes from the person (recorded on a phone from this script), from their own provider, or from the Mosio
Cloud voice tools when connected: `mosio-media` `references/voice.md` covers choosing the voice, `create_voiceover`,
checking the take and its word times. The word times then set each scene's length and the captions.
