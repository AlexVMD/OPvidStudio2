<p align="right"><b>English</b> · <a href="README.ru.md">Русский</a></p>

[![OPvid Studio 2 • From video to translated subtitles](docs/media/poster.png)](https://github.com/AlexVMD/OPvidStudio2/releases/download/v2.0.6/OPvid-Studio-2-preview.mp4)

# OPvid Studio 2

**Turn an interview into subtitles in another language.** Start with a link, a recording from your camera, or a single audio track. OPvid can download, transcribe and translate in one run. Already have subtitles? Drop straight into translation and keep the timing.

[**Download for Windows x64**](https://github.com/AlexVMD/OPvidStudio2/releases/download/v2.0.6/OPvid-Studio-2.0.6-Setup.exe) · [18-second preview](https://github.com/AlexVMD/OPvidStudio2/releases/download/v2.0.6/OPvid-Studio-2-preview.mp4) · [Latest release](https://github.com/AlexVMD/OPvidStudio2/releases/latest) · [SHA-256](https://github.com/AlexVMD/OPvidStudio2/releases/download/v2.0.6/OPvid-Studio-2.0.6-Setup.exe.sha256)

Windows 10/11 x64 · English and Russian · Rust + Iced · MIT

## Start where you are

![The Windows app with Paste link, Open file, Text and Translation controls](docs/media/studio-en.png)

| You have | Start with | What to do |
| --- | --- | --- |
| A video link | **Paste link** · Ctrl+V | Choose a resolution and audio tracks. Switch on **Text** and **Translation** for a single queue. |
| A local video or audio recording | **Open file** · Ctrl+O | Enable **Text**. Select the spoken language and a model. Save plain text or subtitles with timestamps. |
| TXT, SRT or VTT | **Open file** · Ctrl+O | Choose a target language and translator. Reuse your own saved instructions. |

### A subtitle, before and after

| Time | [English original](opvid2/fixtures/Прогулка.en.srt) | [Russian translation](opvid2/fixtures/Прогулка.ru.srt) |
| --- | --- | --- |
| 00:00:00,914 → 00:00:03,717 | This morning we opened the window and heard the birds singing. | Утром мы открыли окно и услышали пение птиц. |

## First run

1. Get **OPvid-Studio-2.0.6-Setup.exe** from [Releases](https://github.com/AlexVMD/OPvidStudio2/releases/latest). The installer is **unsigned**. Windows may show an unknown publisher. [Check the download](SECURITY.md) before opening it.
2. Choose a writable folder with room for models. Setup needs internet access to fetch tools. Large models download separately. You do not need to install Python.
3. For a quick test, save the [sample SRT](https://github.com/AlexVMD/OPvidStudio2/raw/main/opvid2/fixtures/Прогулка.en.srt), click **Open file**, choose the saved file, select English → Russian and try local Argos. Allow the first model download, then compare the result with the example above. Wording can vary.

## Pick the engine for each step

- **Speech** — run Whisper locally on CPU or with compatible NVIDIA hardware, or try TinyASR.
- **Translation** — use Argos for English ↔ Russian or a supported local Gemma model. Online options include Codex, OpenAI and Qwen. Provider accounts, extra tools or fees may be required.
- **Automation** — connect a trusted client to the optional [MCP server](docs/MCP.md). Access starts disabled. Grant only the operations you want to automate.

Local processing keeps media on your PC. Online translation sends text to your provider. Review [data and privacy](docs/PRIVACY.md) before working with sensitive recordings. Download only content you have permission to use. Availability depends on the source and your access.

## Project

[Build from source](docs/BUILD.md) · [Updates](docs/UPDATES.md) · [Changelog](CHANGELOG.md) · [Get help](SUPPORT.md) · [Contribute](CONTRIBUTING.md) · [Security](SECURITY.md)

OPvid Studio is a free, community project. Original code is available under the [MIT license](LICENSE). [Third-party software and models](THIRD_PARTY.md) have separate terms.
