# Voice-overs, music and sound effects

Mosio Cloud can speak your script out loud and add the audio to a video.
A **voice-over** is a recording of someone reading your script. You can
make one in the dashboard at app.mosio.me, or ask your agent to do it.

The dashboard may be shown in Indonesian. This page gives the English
meaning next to the name you will see, for example **Voice**.

Using the local `mosio` CLI without Mosio Cloud? See
[Use Mosio with the ElevenLabs MCP](elevenlabs-mcp.md).

Voice might not be turned on for every workspace yet. If the **Voice** item
is missing from the left menu, your workspace does not have it.

## Where the voices come from

Mosio does not record voices itself. It asks a voice provider to read your
script. Two providers are supported.

- **Gemini** has built-in voices. You can also tell it how to speak, for
  example "warm, upbeat, a little fast". It makes speech only.
- **ElevenLabs** uses the voices in your ElevenLabs account, including voices
  you made yourself. It also makes music and sound effects.

You can pay for the provider in one of two ways.

- **Your own key.** A key is a private password that lets Mosio use your
  account at the provider. Save it in **Settings** (the connections list,
  shown as **Koneksi**). The provider bills your account, not your Mosio
  credits. Mosio stores the key encrypted and never shows it again.
- **Mosio voice credits.** With no key saved, a workspace can use Mosio's
  ElevenLabs account and spend voice credits. See
  [Voice credits](#voice-credits) below. Credits cover ElevenLabs only.

If you save your own key, Mosio uses it and your voice credits do not go down.
A saved key that stops working is skipped, and Mosio falls back to your
credits until you replace the key.

## Make a voice-over in the dashboard

1. Open **Voice** in the left menu. The first tab is **Voice from script**
   (shown as **Suara dari naskah**).
2. Click the voice picker (**Pilih suara**, "choose a voice"). Press play
   on a voice to hear a short sample. Making a sample costs nothing.
3. Choose a model if you want to. A model is the provider's speech engine.
4. Write your script in the box. Write it the way it should be spoken, in the
   language it will be spoken in. The limit is 3,000 characters, which is
   about 3 minutes.
5. Add delivery cues if you like.
   - Gemini: `<laugh>`, `<sigh>`, `<short pause>`, `<long pause>`.
     CAPITAL LETTERS add stress.
   - ElevenLabs `eleven_v3`: `[excited]`, `[whispers]`, `[laughs]`.
   - Gemini also has a **style** field (**Cara bicara**) for the whole read.
6. Click **Create voice** (shown as **Buat suara**). It can take up to a
   minute. Then press play.

Not happy with it? Pick another voice and make it again. Delete the take you
do not want.

**Dialogue.** You can write a conversation with several speakers, one turn
per line. Gemini takes 2 speakers. ElevenLabs takes up to 10. A dialogue is
limited to 2,000 characters in all, on ElevenLabs `eleven_v3`.

**Pronunciation.** The **Pronunciation dictionary** field (**Kamus ucapan**)
is optional. It helps with names and words the voice says wrongly.

Other tabs on the same page, when your providers allow them:

| Tab (as shown) | What it does |
| --- | --- |
| Voice from script (Suara dari naskah) | Turns a script into speech |
| Music & effects (Musik & efek) | Makes music and sound effects (ElevenLabs) |
| Design a voice (Desain suara) | Describes a voice and creates it |
| Clone a voice (Clone suara) | Makes a voice from a recording; needs consent |
| Audio tools (Alat audio) | Audio clean-up such as voice isolation (ElevenLabs) |
| Dubbing | Translates and re-voices a video (ElevenLabs) |
| Results (Hasil) | Everything you made, searchable |

## Ask your agent to do it

Connect your agent first. See [Install Mosio and connect your
agent](install.md). Then ask in plain words.

> Show me the voices I can use, in Indonesian.

> Read this script in a warm female voice and add it to my video "Coffee promo".
> Script: "Coffee is ready. Open at 7 am."

The agent lists voices in a card where you play each sample and pick one.
Then it makes the voice-over. It takes up to a minute, and the card plays the
result. You can keep it or ask for another voice. A new take can replace the
old one, which Mosio then deletes. Only two voice-overs run at a time in one
workspace.

Good to know:

- Each word's timing comes with ElevenLabs audio. Your agent can use that
  for captions that match the voice.
- You can search the shared ElevenLabs Voice Library for a voice. The first
  time a voice from there is used, it is added to your ElevenLabs account.
  It takes one of your plan's voice slots. In Mosio's account, one workspace
  can keep up to 5 voices, clones and dictionaries.

## Music and sound effects

ElevenLabs can make two kinds of sound.

- **Music.** A background bed or a jingle, 3 to 180 seconds. Describe it in
  English: genre, mood, instruments, tempo. For example "upbeat lo-fi hip hop,
  warm keys, 90 bpm". It is instrumental (no singing) unless you ask.
- **Sound effect.** One sound, 0.5 to 30 seconds, for example "soft cartoon
  pop". It can be a seamless loop.

Ask your agent: "Make 30 seconds of calm piano music for my video."
In the dashboard, use **Music & effects**. Match the music length to your
video, and keep it quiet under speech (about -18 dB).

Mosio also has a free built-in set of common whooshes, pops and clicks. Ask
the agent to use those before it makes a new effect.

Gemini does not make music or sound effects.

## Add the audio to a video

Anything you make is saved in **Media**. There are three ways to use it.

- Ask the agent. When it makes the audio, it can add it to a video at the same
  time. Give it the video, or say "add it to my coffee video".
- In the dashboard, open the video, click **Media**, then **Add to video**
  (shown as **Tambah ke video**).
- Keep the file. It plays in any `<audio>` tag and is listed in **Media**.

## Voice credits

A voice credit pays for speech when you use Mosio's voice account instead of
your own key. One credit is about one character of script on ElevenLabs
`eleven_v3` and multilingual models. The faster `flash` and `turbo` models
cost about half. A request that fails costs nothing. Mosio charges what the
provider reports after it finishes.

Credits come from four places. Each one has its own rule for when it ends.

| Source (as shown) | Where it comes from | When it ends |
| --- | --- | --- |
| Monthly allowance (Jatah bulanan) | Your plan | Fills up again on the 1st of each month (UTC). Unused credit does not carry over. |
| Challenge credit (Kredit challenge) | A Mosio challenge you claimed | Has its own expiry date, or never expires. May be for voice-overs only. |
| Voucher | A voucher code you redeemed | Has its own expiry date, or never expires. |
| Extra from Mosio (Tambahan dari Mosio) | A Mosio admin gave it to you | Has its own expiry date, or never expires. |

Some credit can only be spent on voice-overs. This is common for challenge
credit. It cannot pay for music, sound effects or designing a voice. The
dashboard says so when it applies. To make those, connect your own ElevenLabs
key.

**Which credit is used first?** The monthly allowance goes first. After that
Mosio uses credit that has not expired, the one that ends soonest first.
Credit that never expires is used last.

**Where to see your balance.**

1. Open **Settings**, then the connections list (**Koneksi**), and find
   ElevenLabs. It says how many credits remain, with a bar.
2. Under it, each source shows what is left, what it can be used for and when
   it ends or refills.
3. Click **Credit history** (**Riwayat kredit**) and open the **Voice** tab
   (**Kredit suara**). It lists every credit you received and every use.
   Each use names the kind: voice-over, music, sound effect, voice design,
   dubbing or audio isolation.

If credit runs out you see an "out of voice credit" message with a button to
see your plans. You can also save your own key and keep going.

Voice credits are separate from video render credits.
