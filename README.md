<p align="right"><b>English</b> · <a href="README.ru.md">Русский</a></p>

[![OPvid Studio 2 • Video downloader, speech transcription and translation](docs/media/poster.png)](https://github.com/AlexVMD/OPvidStudio2/releases/download/v2.0.10/OPvid-Studio-2-preview.mp4)

# OPvid Studio 2

**Download a video, transcribe the audio and translate the transcript in one run.** Paste a link from YouTube, VK Video, Rutube, TikTok, Instagram or X. Pick the steps you need. Already have the recording? Drop it straight into OPvid.

Looking for one quote in an hour-long interview in another language? Search the translated text, find the line and use its timestamp to cut the original footage. OPvid works from the audio even when the video has no captions.

[**Download for Windows x64**](https://github.com/AlexVMD/OPvidStudio2/releases/download/v2.0.10/OPvid-Studio-2.0.10-Setup.exe) · [18-second preview](https://github.com/AlexVMD/OPvidStudio2/releases/download/v2.0.10/OPvid-Studio-2-preview.mp4) · [Latest release](https://github.com/AlexVMD/OPvidStudio2/releases/latest) · [SHA-256](https://github.com/AlexVMD/OPvidStudio2/releases/download/v2.0.10/OPvid-Studio-2.0.10-Setup.exe.sha256)

Windows 10/11 x64 · English and Russian · Rust + Iced · MIT

## What are you working with?

| Start with | What you can do |
| --- | --- |
| An online video | **Paste link** (Ctrl+V). Pick a resolution and audio tracks. Save the video with or without sound, just the audio, a thumbnail or available captions. |
| An interview, lecture or camera recording | **Open file** (Ctrl+O). Select the audio track and enable **Text**. Get a plain transcript for an article or timestamps for an edit. |
| A podcast, voice note or field recording | Open MP3, M4A, WAV, FLAC, OGG, AAC or Opus directly. Choose the spoken language or let OPvid detect it. |
| An existing text or subtitle file | Open TXT, SRT or VTT and start with **Translation**. Save a custom instruction such as “Keep product names in the original language.” Subtitle timings stay in place. |

For a foreign-language talk, turn on **Text** and **Translation** together. OPvid downloads the recording, recognizes speech and passes the transcript to the translator. For a podcast, start with the audio. To save only the original video, leave both switches off.

![OPvid Studio for Windows with video, transcription and translation controls](docs/media/studio-en.png)

[Tested sites and link formats](docs/SOURCES.md) · [Sample transcript](opvid2/fixtures/Прогулка.en.srt) · [Translated example](opvid2/fixtures/Прогулка.ru.srt)

## Run OPvid from an AI agent with MCP

**Once configured, OPvid works with the desktop window closed.** Your MCP client starts a separate local server that calls the same processing engine as the desktop app. Give your agent a task like this.

> Process these three interview links one at a time. Save each video, transcribe the English audio, translate it into Russian and list the output files. If a clip is unavailable, tell me why and continue with the next one.

The agent can inspect available formats, select streams, download and convert video, transcribe speech, translate text and export files. One `run_pipeline` call chains stages for one source. Your agent handles the list of links and any further analysis.

- **For journalists** — transcribe a series of interviews, then ask your agent to find quotes with timestamps.
- **For editors** — prepare an MP4 and a translated SRT for import into a project.
- **For automation** — monitor progress, cancel work, recover results after reconnecting and resume eligible jobs.

Install the optional MCP component, open **Settings → MCP** and choose folders and operations. Reading results, network access, cloud translation and model management have separate permissions. External access starts disabled.

[**Connect your agent and try a sample file →**](docs/MCP.md)

## First run

1. Get **OPvid-Studio-2.0.10-Setup.exe** from [Releases](https://github.com/AlexVMD/OPvidStudio2/releases/latest). The installer is **unsigned**. Windows may show an unknown publisher. [Check the download](SECURITY.md) before opening it.
2. Choose a writable folder with room for models. Setup needs internet access to fetch tools. Large models download separately. You do not need to install Python.
3. For a quick test, save the [sample SRT](https://github.com/AlexVMD/OPvidStudio2/raw/main/opvid2/fixtures/Прогулка.en.srt), click **Open file**, choose the saved file, select English → Russian and try local Argos. Allow the first model download, then compare the result with the translated sample. Wording can vary.

## Pick the engine for each step

- **Speech** — run Whisper locally on CPU or with compatible NVIDIA hardware, or try TinyASR.
- **Translation** — use Argos for English ↔ Russian or a supported local Gemma model. Online options include Codex, OpenAI and Qwen. Provider accounts, extra tools or fees may be required.

Local processing keeps media on your PC. Online translation sends text to your provider. Review [data and privacy](docs/PRIVACY.md) before working with sensitive recordings. Download only content you have permission to use. Availability depends on the source and your access.

## Project

[Build from source](docs/BUILD.md) · [Updates](docs/UPDATES.md) · [Changelog](CHANGELOG.md) · [Get help](SUPPORT.md) · [Contribute](CONTRIBUTING.md) · [Security](SECURITY.md)

OPvid Studio is a free, community project. Original code is available under the [MIT license](LICENSE). [Third-party software and models](THIRD_PARTY.md) have separate terms.
