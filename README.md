FactForge — world-fact TikToks, built automatically
====================================================

What it does
  1. Claude Code (on your PC, using your Claude Max plan) finds a surprising world fact,
     checks it against at least two reliable sources and writes the script.
  2. A voiceover is recorded: the free Piper voice (offline) or the Higgsfield voice.
  3. The animation (maps, pins, counters, bar charts, size comparisons, captions) is drawn
     frame by frame — you watch it being built in the live preview — and encoded to MP4.
  4. Review & Post sends it to TikTok through TikTok's official API after your one click.

Start
  Double-click FactForge.exe. Windows may show "Windows protected your PC" because the
  app is not code-signed: click "More info" -> "Run anyway".

Setup (once)
  1. Settings -> "Download tools" (ffmpeg + free voice, ~250 MB).
  2. Claude Code:
       - Install it from https://claude.com/claude-code
       - Open a terminal, run:  claude   and log in with your Claude account.
       - Make sure no ANTHROPIC_API_KEY environment variable is set (otherwise it bills the API).
       - Settings -> "Test Claude Code" should answer "FactForge OK".
       - If the test says Claude Code can't be found, put the full path to claude.exe in
         Settings -> "Claude Code command".
  3. Higgsfield voice (optional, ~1.4 credits per video):
       claude mcp add --transport http --scope user higgsfield https://mcp.higgsfield.ai/mcp
     then run  claude , type  /mcp  and sign in to Higgsfield.
  4. TikTok posting:
       - Create an app at https://developers.tiktok.com
       - Add "Login Kit" (Desktop) and "Content Posting API" with Direct Post enabled;
         scopes: user.info.basic, video.publish
       - Redirect URI:  http://localhost:3455/callback/
       - Paste the Client key and Client secret into Settings, then Review & Post ->
         "Connect TikTok account".
       - Until TikTok audits your app, posts can only be "Only me" and your account must be
         private while posting. Apply for the audit in the developer portal to post publicly.
       - TikTok requires you to review every post (choose who can view it, press Post).
         Limit: about 15 posts per day per account.

Daily automation
  Create tab -> tick "Make one video every day at HH:MM". FactForge must be running.
  New videos wait in the Library for Review & Post.

Files
  Each video gets its own folder (default: Videos\FactForge) with video.mp4, cover.png,
  plan.json (the fact, sources and script) and meta.json.
  Settings, history and the TikTok login live in %APPDATA%\FactForge.

Updates
  FactForge checks GitHub Releases when it starts and offers "Update and restart" when a
  newer version is out. Updates are signature-checked before they are installed.

Development
  Build: cargo build --release   (Rust, MSVC toolchain on Windows)
  Tests: cargo test --release, then  powershell -File tests\render-check.ps1
  Release: see RELEASING.md

Status (last updated 2026-11-29)
  Current version   v0.2.1: glass title bar, signed self-updater (tested from v0.1.0)
  Done              native Windows build, icon font, Liquid Glass redesign, updater, title bar
  Open              renderer glitches (overlay background seam, map overlapping the title),
                    Windows 11 snap layouts flyout on the maximize button
