# macOS Terminal.app — Reverse-Engineered Mechanics & Constants

Target: `/System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal`
Bundle ID: `com.apple.Terminal` — Version `2.14` (build `455.1`), universal Mach-O (`x86_64` + `arm64e`), SHA-256 `b9e5a24215bdaf4919c3e4eec7c978484d9b798fa4d3f7d88c880a77bdaf05cc`.

> Note on analysis method: Hopper Disassembler (`provider_unavailable` — launcher relies on Spotlight indexing, which reports `unknown indexing state` on `/System/Volumes/Data`) and Ghidra (`not_configured` — `GHIDRA_INSTALL_DIR` unset and no Java runtime installed) could not produce C pseudocode in this environment (tracked in open unknown `unk_881846f000d354c5ecbc1dc8fa25cf91ff8d024f2551a0a64f1c3770e3f8fcd3`). All binary constants below were verified directly from the Mach-O disassembly (REA `inspect_with_objdump` evidence `ev_957082714bed9cbc99247fde35b53081018cc5eab47388b37a8b2c56833f2434` and x86_64 `otool -tV` / `-ov`), `Info.plist` (`ev_b33aa7a6f9bb22839bf7403264fa94caab10dc9bb4e65426b65a08b5be2f41b0`), `keyMappings.plist` (`ev_25e9fb0498b5610f14f0503fe98ecb6ca71e560e103d6309e1e73780cb496c22`), `Terminal.sdef`, and `Initial Settings/*.terminal` keyed archives.

---

## 1. Screen Geometry & Validation Limits

- **Default rows**: `24` (`0x18`) — `[TTBuiltinProfile init]` @ `0x1000039a4` (`movl $0x18, %edx`)
- **Default columns**: `80` (`0x50`) — `[TTBuiltinProfile init]` @ `0x1000039d0` (`movl $0x50, %edx`)
- **Min / Max rows**: `1` (`0x1`) to `2048` (`0x800`) — `[TTProfile validateRowCount:error:]` @ `0x10004bd26..0x10004bd3a`
- **Min / Max columns**: `20` (`0x14`) to `2048` (`0x800`) — `[TTProfile validateColumnCount:error:]` @ `0x10004bde0..0x10004bdf4`
- **Default scrollback lines**: `10000` (`0x2710`) — `[TTBuiltinProfile init]` @ `0x100003a2c` (`movl $0x2710, %edx`)
- **Default tab stop interval**: `8` columns — `[TTVT100Emulator resetTabStops]` @ `0x10000dfc2` (`movl $0x8, %r13d`)
- **Man Page profile rows override**: `48` — `Initial Settings/Man Page.terminal`

---

## 2. Typography & Cursor Mechanics

- **Default font**: `SFMono-Regular` at `11.0 pt` (`0x100002f95..0x100002f9c`), fallback `Menlo-Regular` at `11.0 pt` (`0x100002fbd..0x100002fc4`)
- **Profile format version**: `2.07` — `[TTBuiltinProfile init]` @ `0x100002def`
- **Default profile name**: `Basic` — `Initial Settings/settings.plist`
- **Cursor types** (`CursorType` integer enum):
  - `0` = Block (used in `Homebrew.terminal`, `Grass.terminal`, default)
  - `1` = Underline (used in `Red Sands.terminal`)
  - `2` = Vertical Bar (observed in `TTAppPreferences.loctable` cursor radio group)
- **Cursor blink interval**: `0.5 s` (500 ms half-period) — `[TTBlinker updateTimer]` (`0x10003e834`) @ `0x10003e88b` (`movsd 0x64f25(%rip), %xmm0` = `0.5` passed to `NSTimer`)
- **Visual bell animation duration**: `0.3 s` (300 ms) — `[TTViewVisualBellAnimation initWithView:]` (`0x10000f1b1`) @ `0x10000f1da` (`movsd 0x949b6(%rip), %xmm0` = `0.3`)
- **Default terminal emulation type**: `xterm-256color` (supported list in binary strings: `xterm-256color`, `xterm-16color`, `xterm`, `vt102`, `vt100`, `ansi`)
- **Shell exit actions** (`shellExitAction`): `0` = close always, `1` = close if clean exit, `2` = don't close (`Pro.terminal` uses `2`)

---

## 3. Built-in 16-Color ANSI Palette & 256-Color Formula

Extracted directly from `[TTBuiltinProfile init]` (`0x10000319a..0x100003501`) and `[TTLogicalScreen colorAtIndex:]` (`0x10005e2bd..0x10005e560`):

| Index | Name | Normalized RGB (Terminal.app) | sRGB Hex |
|---|---|---|---|
| 0 | ANSIBlack | `(0.00, 0.00, 0.00)` | `#000000` |
| 1 | ANSIRed | `(0.60, 0.00, 0.00)` | `#990000` |
| 2 | ANSIGreen | `(0.00, 0.65, 0.00)` | `#00A600` |
| 3 | ANSIYellow | `(0.60, 0.60, 0.00)` | `#999900` |
| 4 | ANSIBlue | `(0.00, 0.00, 0.70)` | `#0000B2` |
| 5 | ANSIMagenta | `(0.70, 0.00, 0.70)` | `#B200B2` |
| 6 | ANSICyan | `(0.00, 0.65, 0.70)` | `#00A6B2` |
| 7 | ANSIWhite | `(0.75, 0.75, 0.75)` | `#BFBFBF` |
| 8 | ANSIBrightBlack | `(0.40, 0.40, 0.40)` | `#666666` |
| 9 | ANSIBrightRed | `(0.90, 0.00, 0.00)` | `#E50000` |
| 10 | ANSIBrightGreen | `(0.00, 0.85, 0.00)` | `#00D900` |
| 11 | ANSIBrightYellow | `(0.90, 0.90, 0.00)` | `#E5E500` |
| 12 | ANSIBrightBlue | `(0.00, 0.00, 1.00)` | `#0000FF` |
| 13 | ANSIBrightMagenta | `(0.90, 0.00, 0.90)` | `#E500E5` |
| 14 | ANSIBrightCyan | `(0.00, 0.90, 0.90)` | `#00E5E5` |
| 15 | ANSIBrightWhite | `(0.90, 0.90, 0.90)` | `#E5E5E5` |

- **Indices `16..231` (216 colors = `0xd8` @ `0x10005e4c4`)**: 6×6×6 xterm RGB cube with channel levels `[0, 95, 135, 175, 215, 255]`.
- **Indices `232..255` (24 grayscale steps)**: linear ramp starting at `8` (`0x10005e4dc: movl $0x8, %r14d`) stepping by `10` (`v = 8 + 10 * (idx - 232)`).

---

## 4. Built-in Color Profiles (`Initial Settings/*.terminal`)

| Profile | Background | Text | Bold Text | Cursor | Selection | Font |
|---|---|---|---|---|---|---|
| **Basic** | `#FFFFFF` | `#000000` | `#000000` | `#7F7F7F` | `#B2D7FF` | SFMono-Regular 11pt |
| **Pro** | `#000000` (85% alpha) | `#F2F2F2` | `#FFFFFF` | `#4D4D4D` | `#414141` | Monaco 10pt |
| **Homebrew** | `#000000` (90% alpha) | `#28FE14` | `#00FF00` | `#38FE27` (blink) | `#0900E9` (65% alpha) | AndaleMono 12pt |
| **Ocean** | `#224FBC` | `#FFFFFF` | `#FFFFFF` | `#7F7F7F` | `#216DFF` | SFMono-Regular 11pt |
| **Grass** | `#13773D` | `#FFF0A5` | `#FFB03B` | `#8E2800` | `#B64926` | Courier 12pt |
| **Novel** | `#DFDBC3` | `#3B2222` | `#802A19` | `#3A2322` | `#747350` | Courier 12pt |
| **Red Sands** | `#7A251E` (85% alpha) | `#D7C9A7` | `#DFBD22` | `#FFFFFF` (underline) | `#3D1916` | SFMono-Regular 11pt |
| **Man Page** | `#FEF49C` | `#000000` | `#000000` | `#7F7F7F` | `#BFB875` | SFMono-Regular 11pt |

---

## 5. Remote Connections (`ServiceBrowser reloadServices` @ `0x10003d746`)

Built-in remote connection services registered by macOS Terminal:
1. **Secure Shell (ssh)** — Bonjour `_ssh._tcp.`, commands: `ssh` (Automatic), `ssh -2` (SSH Protocol 2), `ssh -1` (SSH Protocol 1), port flag mode: `dashport` (`-p <port>`), uses username (`user@host`).
2. **Secure File Transfer (sftp)** — Bonjour `_sftp-ssh._tcp.`, commands: `sftp` (Automatic), `sftp -1` (SFTP Protocol 1), port flag mode: `oport` (`-oPort=<port>`), uses username.
3. **File Transfer (ftp)** — Bonjour `_ftp._tcp.`, command: `ftp`, port flag mode: `appendport`.
4. **Remote Login (telnet)** — Bonjour `_telnet._tcp.`, command: `telnet`, port flag mode: `appendport`.
5. **URL Schemes** (`Info.plist`): `ssh://`, `telnet://`, `x-man-page://`.

---

## 6. Key Mappings (`keyMappings.plist`)

- Function keys `F1..F4`: `\x1bOP`, `\x1bOQ`, `\x1bOR`, `\x1bOS`
- `F5..F12`: `\x1b[15~`, `\x1b[17~`, `\x1b[18~`, `\x1b[19~`, `\x1b[20~`, `\x1b[21~`, `\x1b[23~`, `\x1b[24~`
- `Delete` (forward): `\x1b[3~` (`Shift`: `\x1b[3;2~`, `Ctrl`: `\x1b[3;5~`)
- `Option+Left` / `Option+Right`: `\x1bb` / `\x1bf` (word jump backward/forward)
- `Shift+Left` / `Shift+Right`: `\x1b[1;2D` / `\x1b[1;2C`
- `Ctrl+Left` / `Ctrl+Right`: `\x1b[1;5D` / `\x1b[1;5C`
- Bracketed Paste Mode: `\x1b[200~` ... `\x1b[201~` (sanitizes embedded `\x1b[201~` end sequence to prevent paste injection, observed in `Localizable.loctable`).

---

## 7. Extensions Requested by the User

In addition to macOS Terminal's core emulator, profiles, tabs, and SSH/SFTP remote connection manager, this rebuild adds:
- **Zero-Mistake Autocomplete & Typo Guard**: live command/flag/path/SSH-host autocomplete, automatic typo correction (Damerau-Levenshtein), and destructive command confirmation guard.
- **Mobile-First App Architecture & Mode**: decoupled platform-independent Rust core (`core/`) ready for Android (JNI/UniFFI) and iOS (C-ABI/UniFFI), plus a one-click Mobile App Mode (phone viewport + touch accessory bar + thumb-reachable autocomplete suggestion bar).
