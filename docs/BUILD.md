# Building OPvid Studio 2

Use 64-bit Windows 10 or 11, Rust 1.94.0 (the compiler and Clippy version used for releases 2.0.6 through 2.0.10) with the `x86_64-pc-windows-msvc` toolchain, Visual Studio C++ build tools with a Windows SDK, and PowerShell 7.2 or later. The build compiles SQLite and embeds Windows resources. Keep `Cargo.lock` and the local crates in `vendor/`.

## Build and test

Start in the repository root. Close any programs running from the target directory before rebuilding.

```powershell
Set-Location opvid2
rustup toolchain install 1.94.0-x86_64-pc-windows-msvc --profile minimal --component rustfmt,clippy
$env:RUSTUP_TOOLCHAIN = '1.94.0-x86_64-pc-windows-msvc'
cargo test --locked
cargo build --locked --release --bin opvid2
cargo build --locked --release --no-default-features --bin opvid2-mcp
```

The two executables are in `target\release`. Building the MCP server separately leaves out Iced. Both programs normally use your installed profile. To try a separate desktop profile in the current shell, run

```powershell
$env:OPVID2_PROFILE_DIR = Join-Path $PWD 'target\test-profile'
& .\target\release\opvid2.exe
```

Use the same absolute directory for an [MCP client](MCP.md) that should share this profile. The override changes the profile location only. Models and runtime tools normally live beside the executable.

## Optional live translation benchmark

This uses the signed-in ChatGPT account and consumes its allowance. Use only public English test data you intend to send to Codex. Choose an available model that supports low effort. Run from `opvid2` with the same model and files in both checkouts, giving each run a fresh output path.

```powershell
cargo run --locked --no-default-features --example translation_bench -- --send-public-text MODEL sample.txt result.txt
cargo run --locked --no-default-features --example translation_bench -- --send-public-text MODEL sample.srt result.srt
```

The example translates into Russian in accurate mode, with no custom prompt or title request. Timing covers the translation engine including CLI calls, checkpoint writes and document assembly. It excludes compilation, input loading and output export. Use matching references and inspect subtitle meaning and timing at block boundaries. Report run-to-run variation when comparing speed.

The desktop and MCP worker use the same planner. The maximum is 12,000 Unicode characters and 150 parts for recent full-size GPT models, 8,000 and 100 for the intermediate tier, and 3,000 and 40 for local or unrecognized models. These counts cover translatable text. Context, instructions and JSON are extra. Checkpoints from the old two-fragment context format are kept separate. Finish pending translations in the prior build before switching if you want to reuse that work.

## Media tools for development

A Cargo build does not fetch the media tools. Choose only the steps you need. The following scripts download pinned Windows builds and verify SHA-256.

```powershell
.\scripts\setup-download.ps1 -Build release
.\scripts\setup-speech.ps1 -Build release -Model small
```

The first installs yt-dlp and Deno. The second fetches whisper.cpp, a Whisper model and Silero VAD. Add `-Cuda` to the speech command for the optional NVIDIA runtime. For conversion and audio processing, place `ffmpeg.exe` and `ffprobe.exe` in `target\release\ffmpeg` or set `OPVID2_FFMPEG_DIR` to their absolute directory. Local Argos translation also needs the native bridge described below.

## Build the Windows installer

Use Inno Setup 6.7.1 and keep the repository's `LICENSE` one level above `opvid2`. Packaging requires an independently prepared, trusted runtime directory. The repository contains the checksums in `installer/runtime.sha256`. A source checkout alone cannot produce the pinned installer.

If you have a verified release installed, collect the pinned inputs from its installation folder. Adjust the first line for a custom install location. Use a fresh output directory.

```powershell
$installed = Join-Path $env:LOCALAPPDATA 'Programs\OPvid Studio 2'
.\scripts\collect-runtime.ps1 -Installed $installed -Output "$PWD\target\runtime"
```

The staging script reads exactly 11 runtime files. Paths below are relative to that runtime directory.

| Directory | Files |
| --- | --- |
| Root | `concrt140.dll`, `msvcp140.dll`, `msvcp140_1.dll`, `msvcp140_2.dll`, `msvcp140_atomic_wait.dll`, `vcruntime140.dll`, `vcruntime140_1.dll` |
| Root | `TinyASR-LICENSE.txt` and `TinyASR-NOTICE.txt` from `vendor/tinyasr/LICENSE` and `vendor/tinyasr/NOTICE.txt` |
| `speech/cpu` | `vcomp140.dll` |
| `tools/argos` | `ct2-bridge.exe` |

Use authorized Microsoft x64 redistributables. The bridge source is `scripts/ct2-bridge.cpp` and targets CTranslate2 4.8.1 with MSVC C++17. To rebuild it, run `scripts/build-ct2-bridge.ps1` with the MSVC tools available. The script can download the CTranslate2 wheel for its native libraries. It prints the path to the compiled bridge on success. Review the resulting bridge, put it under `tools/argos` in the runtime directory and record its own SHA-256 in your fork's runtime manifest. Do not disable verification.

From `opvid2`, with those inputs in `target\runtime` and the two Rust executables built above, run

```powershell
.\scripts\stage-release.ps1 -Runtime .\target\runtime -Binaries .\target\release -Destination .\target\stage
.\scripts\build-installer.ps1 -Source .\target\stage -Output .\target\installer
```

Use a fresh staging path and output filename. The build generates notices using the local Cargo cache and writes the installer and a SHA-256 sidecar. Setup downloads and verifies the media tools during installation. Model weights and optional local translation engines are separate downloads.

The default installer has no Windows Authenticode signature. OPvid's signed update manifest is separate from Windows code signing. Check the actual installer, including upgrade and uninstall, on a clean Windows system. Forks should configure their own `OPVID2_UPDATE_URL` and public `OPVID2_UPDATE_KEY` at compile time before distributing builds.
