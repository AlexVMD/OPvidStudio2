# Changelog

## [2.0.10](https://github.com/AlexVMD/OPvidStudio2/releases/tag/v2.0.10) · Timely update notifications

- With automatic checks on, OPvid checks GitHub at every launch and hourly while open. A recent component check no longer hides new app releases for up to four hours.
- Full component scans run every four hours, when the list changes, or on a manual check. Offline results are clearly marked and require a valid signed catalog.
- Choose **Later** to dismiss the same version until you restart or check manually. **Skip this version** remembers your choice across restarts.
- If you are upgrading from 2.0.9 or earlier, use **Settings → Updates → Check now** to bypass the old cache. The update keeps your profile.

## [2.0.9](https://github.com/AlexVMD/OPvidStudio2/releases/tag/v2.0.9) · Previews and faster access to results

- Use the broom beside the project menu to return to the start screen. Files, history and queued work are preserved.
- Reveal the video, transcript or translation directly in Explorer. The file panel has compact open and folder icons, a clearer format selector and one-click thumbnail downloads.
- Local videos show their first frame in the project and history. OPvid creates missing previews in the background.
- Drag the bottom-right corner to resize the translation instruction in the project or settings. Scrolling no longer leaves overlapping lines at the edges.
- The settings menu now names the MCP server explicitly. Its permissions are unchanged.

## [2.0.8](https://github.com/AlexVMD/OPvidStudio2/releases/tag/v2.0.8) · Translation in context

- Desktop and MCP now use the same model-aware planner. It prefers paragraphs, pauses and complete sentences, with up to 12,000 characters and 150 fragments per request on supported models.
- Generative translators receive the preceding translation, upcoming source text and relevant terms from the same document. Subtitle instructions keep meaning aligned with each cue.
- Resuming a new translation restores its glossary. **Finish translations started in earlier versions before updating.** Older checkpoints cannot be resumed in 2.0.8. Completed files and profile settings are preserved.
- Added an opt-in benchmark for public English texts through Codex.

## [2.0.7](https://github.com/AlexVMD/OPvidStudio2/releases/tag/v2.0.7) · Video sources and MCP

- Added VK Video and Rutube to the start screen. [Ten sources](docs/SOURCES.md) were tested with the standalone MCP server.
- Extended MCP inspection, download and pipelines to nine more sources. YouTube access remains limited to YouTube.
- Fixed TikTok audio selection and resolution verification for vertical renditions. Other platforms no longer direct a login problem to YouTube settings.
- Updated the zip dependency to 9.10.1 for component and model archives. No profile reset is required.

## [2.0.6](https://github.com/AlexVMD/OPvidStudio2/releases/tag/v2.0.6) · First public release

- Download video and selected audio tracks, or start from local video, audio, text and subtitles.
- Chain downloads, transcription and translation, or run each step separately.
- Use local speech and translation models, connect online translators and manage model downloads.
- Switch between Russian and English. Automate jobs with the optional local MCP server.
- Check GitHub for signed update metadata. Setup is unsigned on Windows.

**From 2.0.5** — the first public package includes updated distribution notices, a standalone build workflow and the public source tree. It requests no profile reset. Keep the existing installation directory during an upgrade.
