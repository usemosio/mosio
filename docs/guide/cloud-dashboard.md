# The Mosio Cloud dashboard

Mosio Cloud is the online part of Mosio. You use it in your browser at
[app.mosio.me](https://app.mosio.me). It keeps your videos, voices, brands and
media in one place. It can render a video online and give you the MP4. You
don't need it to make a video on your own computer. See
[what Mosio is](what-is-mosio.md).

The dashboard text is in Indonesian today. This page shows each menu name as
it appears on screen, with an English explanation.

## Sign in

1. Open [app.mosio.me](https://app.mosio.me). You land on the sign-in page.
2. New here? Choose **Daftar** (sign up). Enter your email and a password of at
   least 8 characters. Or choose **Lanjut dengan Google** to use your Google
   account.
3. Already have an account? Choose **Masuk** (sign in).
4. Forgot your password? Use the reset link on the sign-in page. Mosio emails
   you a link to choose a new one.

An account has a workspace. A workspace is the shared space that holds your
videos, brands, media, credits and plan. You can invite people into it (see
[plans and storage](plans-and-storage.md#workspace-and-account-settings)). If
you belong to more than one workspace, Mosio asks you to pick one after you
sign in.

Mosio sends a verification email. You can use the dashboard before you verify,
but a banner reminds you.

## The menu

The menu is on the left. The big **Buat video** (make a video) button at the
top opens the video builder. Some menu items only appear when that feature is
switched on for your workspace.

| Menu | What it is for |
|---|---|
| **Beranda** (Home) | A summary: your credits, videos this month, renders running now, and your latest videos. It also shows which AI assistants are connected. |
| **Voice** | Turn a script into a voice-over, and pick the voice. The result can go straight into a video. |
| **Video** | All your videos, from drafts to finished renders. |
| **Hub** | Online renders made with the Mosio command, with their review links and comments. See [share a review link](#share-a-review-link). |
| **Media sosial** (Social media) | Connect social accounts, schedule posts and watch how they publish. |
| **Performa** (Performance) | View numbers for posts on your connected accounts, including posts made outside Mosio. |
| **Registry** | Looks (recipes), skills, scenes and guides for your AI agent, from Mosio and the community. See the [registry guide](registry.md). |
| **Catatan** (Notes) | A board of ideas, research, data, references and brief drafts. Your AI agent can add notes here too. |
| **Discover** | Posts that the Mosio browser extension saw on social platforms, ranked by how far they beat their account's usual numbers. |
| **Brand** | Your brands: name, colours, fonts, logo and voice. Your agent asks which brand to use before it makes a video. |
| **Media** | Your own photos, footage and sound for videos. |
| **Kelas** (Classes) | Courses on AI and motion video. Which levels you can open depends on your plan. |
| **Paket** (Plan) | Your plan, credits and payments. See [plans and storage](plans-and-storage.md). |
| **Pengaturan** (Settings) | Workspace settings, team, account, connected apps and API keys. |

A recipe is a ready-made look for a video. A credit is one second of video.

## Projects

A project is one video. It holds the video's source, its versions and its
renders.

1. Open **Video** in the menu. You see every project. You can search by title
   and sort the list.
2. Open a project. You see a player, and buttons to download, render, edit,
   change by chat, and open the **Media** it uses.
3. The three-dot menu on the project lets you rename or delete it.

To start a new one, choose **Buat video**. Mosio helps you write the request.
Your AI assistant (Claude or ChatGPT) then makes the video. You can also make a
video by chatting with your agent directly. See [connect Mosio Cloud to your
AI](cloud-mcp.md).

**Ubah lewat chat** (change by chat) gives you a ready request to paste into
your assistant. Use it when you want the agent to change this video.

## Open a project in Studio on the web

Studio is the editor for one project. On the web, open a project and choose
**Edit**. Studio opens inside the dashboard. The first open can take a few
seconds while it starts.

Studio opens on **Review**. On the left is the list of scenes. In the middle
is the video with play, back and forward. Below it is the timeline: the strip
that shows what plays and when, with rows for notes (**Catatan**), visuals and
audio. Notes are listed on the right.

What you can do:

- **Preview.** Play the video right in the page. Preview is free. It doesn't
  spend credits.
- **Select a part.** Click text or a shape in the video. A small label shows
  which part you picked.
- **Edit text in place.** Select a text and choose **Edit text** (or
  double-click it). Type the new words and press Enter to save. Esc cancels.
  Shift+Enter starts a new line.
- **Leave a note.** Move to the moment you mean, type in **Tulis catatan…**
  and send. A note is a comment pinned to a time in the video. To point at
  something, draw on the frame first with the pen, box or arrow tool above the
  video, in the colour you pick. The drawing shows while the video is at that
  note's time.
- **Hand notes to your agent.** **Salin untuk agent** copies the open notes so
  you can paste them into your agent's chat. Tick a note when it's done.
- **Storyboard.** The **Storyboard** tab shows the video as a row of scenes.
- **Versions.** Every saved change makes a new version. The version menu at
  the top shows which one you see and who made it. If you edit in Studio while
  your agent works from an older version, the agent is asked to fetch the
  latest one first, so your edits aren't overwritten.
- **Export.** **Export** renders the MP4. See below.

For the same Studio on your own computer, see the [Studio guide](../STUDIO.md).

## Export: render online

Rendering turns the project into an MP4. Online, Mosio does it for you. It uses
credits.

1. Open the project.
2. Choose **Render**. The button shows the cost, for example "Render · 15
   detik". The line under it says how many seconds of credit this uses.
3. The video joins the queue. The status updates by itself: waiting, rendering,
   then done.
4. If a render fails or you cancel it (**Batalkan render**), the credits come
   back.

Good to know:

- One credit is one second of video, so a 15-second video costs 15 credits.
- Your agent can also render online with the `render_composition` tool.
  Rendering locally with the `mosio` command is free. See
  [your first video](first-video.md).
- On the Free plan, online renders carry a watermark (a mark over the video).
  See [plans and storage](plans-and-storage.md).
- A render has a quality: **draft** is encoded faster at lower quality. It costs
  the same credits. Use it to check timing, then render the final.
- If a stretch of the video flashes more than three times a second, the page
  warns you. Fast flashing can trigger seizures in some viewers.
- **Riwayat** (history) lists every render of the project, newest first.

## Download the MP4

When a render is done, choose the download button. The file is an MP4 you can
post anywhere. A download link from the chat card works for one hour. Open the
project again for a fresh link.

Mosio keeps your finished renders for a limited time. See
[how long renders are kept](plans-and-storage.md#how-long-renders-are-kept).

## Share a review link

A review link lets someone watch your video and comment on a frame, without an
account. This is how you collect feedback from a client or a teammate.

1. Render the video to the Hub with the `mosio` command. See step 6 of the
   [Cloud quickstart](../QUICKSTART-CLOUD.md).
2. Open **Hub** in the dashboard. Each render shows its status and, when it is
   done, a review link.
3. Choose the copy button to copy the link. Send it to your reviewer.
4. The reviewer watches the video and leaves comments on a moment. A comment
   can carry a mark on the picture. The Hub lists the comment count for each
   render.
5. Bring the comments back to your project as notes with `mosio notes pull-review`.
   See [review notes](../REVIEW-NOTES.md).

If a Hub render fails, the Hub page gives you a **copy** button for the error.
Paste it into your AI assistant so it can fix the cause.

The Hub page is empty until you sign the `mosio` command in to your workspace
with `mosio login`.

## Other places worth knowing

- **Pengaturan > Aplikasi terhubung** shows how to connect your AI assistant
  and lists what is already connected. See [cloud-mcp.md](cloud-mcp.md).
- **Pengaturan > API key** makes keys for tools that can't sign in with the
  browser.
- **Pengaturan > Umum** holds the voice and render connections for the
  workspace.
- **Riwayat kredit** (credit history) shows where credits came from and went.

Next: [connect Mosio Cloud to your AI](cloud-mcp.md) or read about [plans and
storage](plans-and-storage.md).
