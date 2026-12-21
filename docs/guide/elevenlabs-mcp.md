# Use Mosio with the ElevenLabs MCP

The local `mosio` CLI places, cuts and mixes audio, but it does not make a
voice itself. ElevenLabs has its own MCP server. If your agent has both, it
can write the script, make the voice-over in ElevenLabs, and put the file
into your Mosio project in one conversation.

You need:

- Mosio installed and connected to your agent ([install](install.md)).
- An ElevenLabs account. ElevenLabs bills the voice to that account, not to
  Mosio.

If you use Mosio Cloud, you do not need this page: its own
`create_voiceover` and `create_sound` tools make voices with Mosio voice
credits ([voice-overs](voice.md)).

## 1. Add the ElevenLabs MCP to your agent

The server address is `https://api.elevenlabs.io/v1/mcp`. You sign in with
your ElevenLabs account the first time (OAuth). You never paste an API key
into the agent.

**Claude Code**

```sh
claude mcp add --transport http elevenlabs https://api.elevenlabs.io/v1/mcp
```

Then type `/mcp` in Claude Code, pick `elevenlabs` and choose
**Authenticate**.

**Codex**

```sh
codex mcp add elevenlabs --url https://api.elevenlabs.io/v1/mcp
codex mcp login elevenlabs
```

**Claude.ai and the Claude desktop app**

Open **Settings**, then **Connectors**, then **Add custom connector**. Give it
a name, paste `https://api.elevenlabs.io/v1/mcp`, click **Add** and sign in.

The ElevenLabs connector listed in Claude's connector directory is a
restricted version with speech only. The custom connector at the address
above also makes music and sound effects.

Claude.ai runs in the browser and cannot reach the files on your computer.
There, make the voice-over, download it from the link it gives you, and ask
your local agent (Claude Code or Codex) to do step 3 with the file.

If your ElevenLabs data lives in another region, use that region's address
instead (for example `https://api.eu.residency.elevenlabs.io/v1/mcp`).

## 2. Make the voice-over

Ask the agent in plain words, for example:

> Write a 20-second voice-over for my coffee video, make it with ElevenLabs
> in a warm female voice, and add it to the project.

What the agent does:

1. Picks a voice with `creative_list_voices`.
2. Makes the speech with `creative_generate_speech`. It returns right away.
3. Checks `creative_get_flow_run_status` every few seconds until it says
   the run is finished.

Models: `eleven_v4` is ElevenLabs' newest speech model and the default.
`eleven_flash_v2_5` is fast and costs less. `eleven_multilingual_v2` and
`eleven_v3` still work. `eleven_turbo_v2_5` is deprecated; use
`eleven_flash_v2_5` instead.

Each generation costs ElevenLabs credits. If the agent wants a better take,
it should change the script or the voice. It should never repeat the same
call to retry, because every call is charged again.

## 3. Put the file into the project

The finished run gives a download link for each take (`download_url`). It
is a signed link: anyone with it can download the file, and it stops
working after a while (about two days when we tested). Download it right
away.

```sh
curl -fL -o vo.mp3 "<download_url>"
mosio media probe vo.mp3
mosio media import my-video vo.mp3 --as assets/audio/vo.mp3
```

`mosio media import` copies the file into the project and adds it to
`"assets"` in `mosio.json`. It works on Linux. On macOS and Windows, copy the
file to `my-video/assets/audio/vo.mp3` yourself and add that path to
`"assets"`.

Then add the voice to the project's audio, or the render will not play it:

```json
"audio": [ { "id": "vo", "src": "assets/audio/vo.mp3", "start_frame": 0, "gain_db": 0 } ]
```

Run `mosio check my-video` afterwards. It should report no errors.

## 4. Captions that follow the voice

The run status also lists every word with its start and end time in
seconds (`words`). The agent can save them as `assets/audio/vo.words.json`
in the form `{"words": [{"text", "start", "end"}]}` and use the file for
word-by-word captions. With no word list (an older take, or a file from
somewhere else), `mosio media transcribe vo.mp3 --json` makes one on your
computer.

Make the video long enough that the last word is not cut off: the take's
length is in the run status (`duration_secs`) and in `mosio media probe`.

## Music and sound effects

With the full connector, the agent can also make background music
(`music_v2_5`) or a sound effect (`eleven_text_to_sound_v3`) the same way,
then download and import the file as in step 3. Before it makes a new effect,
ask it to try Mosio's free built-in effects (`mosio media sfx`).
