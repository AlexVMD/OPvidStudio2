# Third-party software and model terms

The [MIT license](LICENSE) covers original OPvid code. Bundled dependencies, downloaded programs, model weights and online services each retain their own terms. OPvid is provided free of charge. Its MIT license permits commercial use of that code. This does not grant rights to third-party content.

| Part | Where to check |
| --- | --- |
| Rust dependencies and vendored changes | [Locked packages](opvid2/Cargo.lock), [Iced](opvid2/installer/licenses/iced.txt), [Fira Sans](opvid2/vendor/iced_graphics/fonts/OFL.txt), [TinyASR](opvid2/vendor/tinyasr/LICENSE) and its [notices](opvid2/vendor/tinyasr/NOTICE.txt) |
| Installer and supporting tools | [Component list and source links](opvid2/installer/THIRD-PARTY.txt), [license texts](opvid2/installer/licenses), [FFmpeg license](opvid2/installer/FFMPEG-LICENSE.txt), [Microsoft runtime redistribution](https://learn.microsoft.com/en-us/cpp/windows/redistributing-visual-cpp-files?view=msvc-170) |
| Optional speech and translation downloads | [Pinned components](opvid2/installer/components.json), [model and runtime sources](opvid2/installer/THIRD-PARTY.txt) |

Setup includes generated notices in `THIRD-PARTY-LICENSES.txt`. Review them together with the upstream terms before redistributing a build or model. Access to a video or service does not automatically grant permission to copy or republish its content.
