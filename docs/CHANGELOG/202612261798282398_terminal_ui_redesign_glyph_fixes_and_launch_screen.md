# Terminal UI redesign, glyph alignment, launch screen, and release notes

- Fixed `⏺` (`U+23FA`) and similar text-presentation symbols rendering as oversized color emojis on Android and iOS, and fixed their column width in `segoro-core` so following text aligns cleanly.
- Fixed UTF-8 mojibake (such as `â³`) in OSC window and tab titles by decoding raw OSC bytes as UTF-8.
- Aligned wide characters (CJK and emoji) accurately across columns on the Android terminal canvas.
- Redesigned Android and iOS chrome with larger touch targets, press feedback, a top-bar menu button on Android, separated danger styling for Disconnect, active tab bottom indicators with live status dots, an inline scrollback bar that never covers terminal lines, and dark-styled SSH/SFTP dialogs with loading, empty, and inline error states.
- Added a branded true-black Segoro launch screen on cold start (after closing or stopping the app) on Android and iOS, and fixed welcome-screen keyboard focus.
- Updated the GitHub release workflow to always resolve the latest `dimassantoso/rakit` release automatically and generate release notes from `docs/CHANGELOG/` for every tagged release.
