# Data and privacy

## What stays on the computer

The desktop and MCP server share a per-user profile in `%LOCALAPPDATA%\OPvid Studio 2`. If this folder is absent, OPvid can move the previous `OPvid2Beta` profile into it on first use. An absolute `OPVID2_PROFILE_DIR` overrides that location and skips the automatic move.

- SQLite databases hold preferences, source and destination paths, job history and MCP jobs. Translation checkpoints can contain translated text and original terms paired with their translations. They are scoped to a single document and its settings. The profile also contains authorization settings, model catalogs and update metadata.
- Saved API keys, the Qwen session and the custom translation instruction use Windows DPAPI under your Windows account. The profile as a whole is **not encrypted**. Treat database files, checkpoints and separate Codex sign-in files as sensitive.
- OPvid uses local FFmpeg to create a small first-frame preview of each local video. The preview is stored in the history database and can remain there after the original video is moved or deleted.
- Media, transcripts and translations go to your selected folders. Downloaded models, runtime components and staged updates normally live under the application directory.

A profile override does not make credentials portable across Windows accounts. Keep profiles out of shared folders and public bug reports. A separate profile does not isolate processes running as the same Windows user.

## When data leaves the computer

| Action | Data flow |
| --- | --- |
| Install, check for updates or download a model | Setup and the app contact component, release or model hosts. The default update channel uses GitHub releases. Hosts receive normal connection metadata such as your IP address. |
| Check a video link or download media | The downloader contacts the video service and media hosts. Depending on your YouTube access setting, yt-dlp may use a browser profile or a Netscape cookies file. Protect cookie files like sign-in credentials. |
| Transcribe locally, convert or translate locally | The selected local tools process the content on your computer. Obtaining missing tools or models can still require internet access. |
| Use an online translator or refresh a provider's catalog | The selected provider or its client receives the relevant request and authentication. Translation requests can include source text, titles, instructions, part of the previous translation, a preview of the next passage and relevant terms from the same document. This context can repeat across requests. Provider policies and usage charges apply. |
| Connect an MCP client | Granted tools can expose file metadata, job information and permitted result excerpts. The client may forward them to another service. Review [MCP permissions](MCP.md) before connecting an agent. |

For sensitive material, prepare the local tools and models first, use local processing, disable automatic update checks if desired and leave external access off. Inspect any diagnostic export before sharing it. The event log uses structured categories and numbers, but screenshots, installer logs and client logs may reveal paths or content.

## Removing OPvid

Interactive removal lets you separately delete downloaded models, profile settings and history, and OPvid's own credentials and sessions. Selected data bypasses the Recycle Bin. Silent uninstall preserves these optional categories. The uninstaller targets the standard profile and known application files. Review custom profile locations and user-created files separately.

Your media and documents, the browser profile and a shared Codex sign-in remain. Uninstalling the app does not revoke credentials at a provider or erase copies already supplied to external services or clients.
