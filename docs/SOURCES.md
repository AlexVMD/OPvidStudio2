# Tested video sources · Проверенные площадки

[English guide](../README.md) · [Русская инструкция](../README.ru.md) · [MCP](MCP.md)

**OPvid Studio 2.0.7 · Windows x64 · yt-dlp 2026.12.12**

For each row we opened one public clip without cookies, listed streams, downloaded it as MP4 through the standalone MCP server, checked the audio and video streams with ffprobe and decoded the whole file with FFmpeg. The desktop app uses the same download engine. The table shows the test files, not a maximum resolution or a guarantee for every post.

Для каждой площадки проверили один публичный ролик без cookies. Через отдельный MCP-сервер получили форматы, скачали MP4, сверили дорожки и полностью декодировали файл. Настольная версия использует тот же движок. Кодеки в таблице относятся к контрольным файлам. Примеры адресов содержат условные идентификаторы.

| Platform · Площадка | Direct link pattern · Вид ссылки | Video + audio · Видео и звук |
| --- | --- | --- |
| YouTube | `youtube.com/watch?v=VIDEO_ID` or `youtu.be/VIDEO_ID` | AV1 + AAC |
| VK Видео | `vkvideo.ru/video-123_456`, `vk.com/video123_456` | H.264 + AAC |
| Rutube | `rutube.ru/video/32_HEX_DIGITS/` | H.264 + AAC |
| TikTok | `tiktok.com/@user/video/123456` | H.264 + AAC |
| Instagram | `instagram.com/p/POST_ID/`, `instagram.com/reel/REEL_ID/` | H.264 + AAC |
| X / Twitter | `x.com/user/status/123456` | H.264 + AAC |
| ОК | `ok.ru/video/123456` | VP9 + AAC |
| Facebook | `facebook.com/user/videos/123456/` | VP9 + AAC |
| Twitch Clips | `clips.twitch.tv/CLIP_ID` | H.264 + AAC |
| Dailymotion | `dailymotion.com/video/x123abc` | H.264 + AAC |

## Limits · Ограничения

Use a direct HTTPS link to one finished video you have permission to download. For MCP, remove sharing parameters and fragments from non-YouTube links. Short redirect links, profiles, playlists and carousels are outside this test. The desktop can try other sites supported by yt-dlp. MCP accepts only the direct link patterns in its [validator](../opvid2/src/mcp/media/remote.rs) and [YouTube validator](../opvid2/src/mcp/media/youtube.rs).

Используйте прямую HTTPS-ссылку на один завершённый ролик, который вам разрешено скачивать. Для MCP уберите дополнительные параметры и фрагменты из ссылок других площадок. Сокращённые ссылки с переадресацией, профили, плейлисты и карусели в проверку не входят. Ссылки VK Клипов вида `vk.com/clip123_456` также поддерживаются. Доступ к аккаунту YouTube применяется только на YouTube.

- **Instagram** — the test post included audio. Some Reels exposed only silent video. В контрольном посте был звук. Для части Reels площадка вернула только видеопоток.
- **X / ОК** — deleted broadcasts and posts with external players can behave differently. On OK one earlier attempt failed before a successful retry. Удалённые трансляции и внешние плееры могут быть недоступны. В одном из ранних прогонов для ОК потребовалась повторная попытка.
- **Vimeo, Reddit, TMZ** — unverified. Vimeo and Reddit required sign-in or denied access in this environment. The TMZ example yielded no usable streams. В этой среде Vimeo и Reddit запросили вход или отказали в доступе. Для примера TMZ доступных потоков не получили. Эти три источника в список MCP не входят.
