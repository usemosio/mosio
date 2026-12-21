# Voice-over

The local `mosio` places and mixes a voice; it does not record or synthesise one. A voice comes from the person (a
recording), from a text-to-speech provider they use, or from Mosio Cloud: its MCP tools `list_voices`,
`create_voiceover` and `create_sound` make a voice-over, a dialogue, music or a sound effect, paid by the workspace's
Mosio voice credits (ElevenLabs, no key needed) or by its own Gemini or ElevenLabs key, and give back each word's times
(section 4). This page covers writing for the ear, directing a
generated voice, making one with Mosio Cloud, checking a take, and using its word timings.

## 1. Write for listening

A script that reads well on paper often sounds stiff.

- One idea per sentence, about 15 words or fewer. Subject first, then what happens.
- Write numbers, units and abbreviations the way they are said ("dua puluh persen", "tiga kilometer"), so the voice
  cannot guess.
- No brackets, no stacked clauses, no lists of more than three items in one breath.
- Say the thing the picture shows at the moment it shows it; do not describe the screen ("as you can see").
- Read it aloud once at speaking speed. Where you stumble, the voice will too.

## 2. Pace and pauses

- Use the speaking rate in `mosio-engine` `references/timing.md` (section 5), at the slow end for teaching and dense
  ideas.
- A pause of 0.3 to 0.6 s between ideas, longer (about 1 s) before a key point or a question to the viewer.
- The closing image outlasts the voice (`timing.md`, section 1): end the script early enough for that.
- Scene lengths come from the recorded voice, not from the plan: read each sentence's start and end from the word
  timings and set every scene with `mosio edit P --base-rev R scene-retime S --duration D`. If the voice is too long for
  the picture, shorten the script.

## 3. Direct a generated voice

- Choose one voice per role and keep it for the whole film; a lesson usually wants one calm, warm narrator in the
  audience's language.
- Annotate each script line with how it should sound, for example:
  `Cahaya biru paling mudah tersebar. — pelan, heran; tekan "biru"; jeda sesudah "tersebar"`. Many providers accept
  inline direction tags (a pause marker, an emotion in brackets); use only the tags the chosen model reads, and keep
  them out of any text you later match against captions.
- Several speakers (a dialogue between two characters): one voice per character, sent as separate lines in order, and
  keep each character's voice the same across scenes.
- Generate a sentence or two first, check them (section 5), then the whole script with the same settings.

## 4. Make it with Mosio Cloud

Script, voice, word times, captions, in that order. The tools come from the `mosio-cloud` MCP server, which
`mosio mcp install` adds next to `mosio`; the person signs in once (Claude Code: `/mcp`, then Authenticate on
`mosio-cloud`; Codex: `codex mcp login mosio-cloud`). With no such tools, use the person's recording or provider
(sections 3, 5).

1. **Script.** Write it for the ear (section 1), one line per sentence, with the direction kept apart from the words.
   Numbers written as they are said. A script of a few sentences first; the whole one once the first take is right.
2. **Voice.** `list_voices` lists, per provider the workspace can use, its models and voices (id, name, language) and
   whether it takes a delivery `style` (Gemini) or makes sounds (ElevenLabs). ElevenLabs is there with no key saved:
   it runs on Mosio's voice account and spends the workspace's voice credits (stock voices, Voice Library voices and
   voices the workspace made). A saved key of the workspace's own is used instead and bills that account. Gemini needs
   a saved key. No provider listed, or `voice_key_missing`, means neither credits nor a key: an owner or admin adds
   credits or saves a key at the `settings_url` it returns, in the dashboard, never in the chat (the page is the
   dashboard's `/settings`). Pick one voice per role in the
   audience's language and keep it, and a model it lists (for example ElevenLabs `eleven_flash_v2_5`).
3. **Make the take.** `create_voiceover` with `text` (one narrator) or `lines` (a dialogue: `[{speaker, voice, text,
   style}]`, in order), and `provider`, `model`, `voice`; `style` (Gemini only) carries the direction ("pelan, hangat,
   tekan angka"). `project_id` puts it into a Cloud video; `replaces: <media_id>` redoes a take and deletes the old one
   once the new one exists. Each call is paid, by the voice credits or by the saved key: change the script or the
   direction between calls, do not retry the same one.
4. **Word times.** The answer gives the speech length and its phrases with start and end, and says how long the video
   must be so the last word is not cut. Every word with its time and confidence is in `inspect_media` with the
   `media_id` (`words: {from, to}` for a range): at once with ElevenLabs, a few minutes after the take with Gemini
   (a transcript).
5. **Into the project.** Download the take at once from `audio_url` in the answer's structured content (a signed URL,
   valid for about an hour; `inspect_media` gives no URL, so a lost one means `create_voiceover` again) to
   `assets/audio/vo.mp3`. Declare it twice in `mosio.json`, in `"assets"` and as an audio entry, or the render stops with
   `E_UNDECLARED_ASSET`:

   ```json
   "assets": ["assets/audio/vo.mp3"],
   "audio": [ { "id": "vo", "src": "assets/audio/vo.mp3", "start_frame": 0, "gain_db": 0 } ]
   ```

   (or a track, `audio.md`). Write the words as `{"words": [{"text", "start", "end"}]}` (seconds) and use it as the caption source
   (`captions.md`, the `word-highlight` preset). Time each scene to its phrase with `scene-retime` (section 2), then
   check the take (section 5).

`create_sound` makes music (`kind: "music"`, `instrumental`) or a sound effect (`kind: "sound_effect"`) from a `prompt`,
with `seconds` and `loop`, on ElevenLabs (voice credits or the saved key). Describe the sound in plain words (what, how, where: "a soft wooden
click, close, dry"), one effect per call, and place it in a quiet space between words (`audio.md`). Music is a bed under
the voice: ask for instrumental.

## 5. Check a take

You cannot hear it, so measure what can be measured and name the rest for a person.

| Check | How |
|---|---|
| speaking rate | words ÷ speech duration; compare with the plan |
| leading and trailing silence, long pauses (over 1 s) | `mosio media waveform FILE` |
| loudness and peaks | `ffmpeg -i voice.wav -af ebur128=peak=true -f null -`: true peak at or below -1 dBTP, no clipping |
| names, numbers and terms spoken right | a transcript of the take compared with the script, word by word |
| what no tool hears | mispronounced words, a direction tag read aloud, skipped or repeated words, a flat or robotic delivery: list the timestamps for the person to listen to |

## 6. Word timings

Word timings (start and end of each word) come from the provider when it returns them (`inspect_media` for a Mosio
Cloud take), or from a transcript of the take (`mosio media transcribe`).
One list serves everything:

- captions, including the word-by-word preset (`captions.md`);
- the mouth shapes of a talking character, in 2D or 3D;
- on-screen names and labels appearing when they are spoken;
- the quiet spaces between words where sound effects may go (`audio.md`).

Check the list against the take once: a transcript's times can sit 30 to 500 ms off; move a caption or a mouth shape to
the moment the word is heard, not the moment the text says.
