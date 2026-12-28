# HandyPort

<img src="assets/icon.png" width="96" alt="HandyPort icon">

[English](README.en.md) | [简体中文](README.md)

**HandyPort** is a handy, approachable Windows / macOS desktop debugging tool for **COM serial ports, USB HID devices, and network sockets**, written in Rust with [cpui](https://github.com/DEEIX-AI/cpui) 0.4.3 (a CPU-rendered immediate-mode GUI). Its features and interface are inspired by ComAssistant (纸飞机), SuperCom, and Winc. It includes custom protocol parsing, Modbus master/slave, data visualization, Lua scripting, log export, and one-click upload.

## Features

### Connections

- **COM serial ports**: preset and custom baud rates, data bits, parity, stop bits, flow control, live DTR/RTS control, and CTS/DSR/CD/RI signal status.
- **USB HID**: device enumeration and VID/PID filtering, show-all-HID toggle, descriptor parsing (input/output/feature report lengths), report ID (default `1`), output length padding/truncation, input report ID stripping, and Feature report read/write.
- **Network serial**: TCP client, TCP server, and UDP.
- Auto-reconnect, hot-plug refresh, multiple sessions (rename / duplicate / close), and always-on-top window.

### Send & Receive

- Display: ASCII / HEX / HEX+ASCII, UTF-8 / GBK, timestamps (configurable format, immediately re-applied to existing logs).
- Send: text / HEX, line endings, multi-line batch sending (per-line delay), and looping send (independent toggle, usable together with batch mode).
- Global persistent send history shared across sessions (up to 200 entries; search / use / delete / clear).
- Send local files, quick commands (with groups and ordering), and send tools: HEX↔Text, insert timestamp, format JSON, merge lines, CRC16 / CRC32 / Sum8.
- Auto-reply rules (keyword or `re:` regex, text / HEX reply, delay, and cooldown).

### Custom Parsing & Protocols

- **Framing**: delimiter (supports `\n`, `\xNN`, and other escapes), header/footer, length field (1/2/4 bytes, endianness, adjust value), and fixed length.
- **Frame checksum**: CRC16 / CRC32 / Sum8 with selectable endianness; invalid frames can be dropped or kept with highlight.
- **Field extraction**: regex fields (applied to payload only); field names feed curve channels and value display.
- **Filtering & highlighting**: keyword filter/highlight, color highlight rules dialog, keyword alerts (beep + taskbar flash).
- **Lua hooks**: `_after_receive` can replace received data and call `log(...)` / `send(...)`; `_before_send` can rewrite outgoing data.

### Modbus RTU

- Master framing: 01 / 02 / 03 / 04 / 05 / 06 / 08 / 0F / 10 / 11, response parsing, CRC validation, exception descriptions, and periodic polling.
- Slave simulator: in-memory coils and registers, auto-responds to the function codes above, supports broadcast writes and exception codes.
- Batch poll table: one request per line as `slave function start quantity` (e.g. `1 3 0 10`), polled periodically with results shown.

### Data Visualization

Switched via main-area tabs, each occupying the full content area:

- **Curve plotter**: multi-channel curves, wheel zoom, drag pan, hover readout, reset view, CSV / SVG export.
- **Value display**: latest, min, max, sample count, and live per-channel values.
- **Spectrum**: sample rate, window functions (Hann / Hamming, etc.), log magnitude, peak marker, CSV / SVG export.
- **Image debug**: Gray8 / RGB565 (little/big endian) / RGB888 / BGR888 / PNG / JPEG auto-decode, multi-frame counter and stats, zoom / pan / double-click reset, BMP / PNG export, and saving the original compressed frame.

### Logs

- Custom-painted log area (inspired by Winc): fixed row height, only visible rows drawn, self-managed scrollbar and hit testing.
- Cross-line character-level selection, double-click word selection, `Shift+click` to extend, right-click menu (Copy / Select All / Clear), and `PageUp` / `PageDown` / `Home` / `End`.
- Search highlight, match-only filter, pause capture, auto-scroll, clear, and copy selection.
- Export as text / HTML / CSV, export by time range, import logs for offline replay, auto-save, and browse saved log history.
- One-click upload: POSTs to the HTTP endpoint configured in Settings (`multipart/form-data`, field name `file`); when unset, generates a LAN HTTP share link with embedded content.

### Templates

- **Config templates**: save / apply session connection settings, display options, custom parsing, Lua scripts, and quick commands.
- **Send templates**: built from multiple "command / Lua script" rows; each row has enable, delay (ms), and repeat count; queue sending shows remaining count and a stop button in the send bar.
  - Text variables: `{{date}}` `{{time}}` `{{datetime}}` `{{timestamp}}` `{{ms}}` `{{count}}`
  - Lua globals: `count` `date` `time` `datetime` `timestamp` `ms`; call `send(...)` multiple times, or `return` a string / number / table of strings.

### Interface

- Dark / light / follow-system themes, 7 accent presets, and custom color picking.
- Custom-painted borderless title bar, left session sidebar, single-row connection bar (advanced parameters in a popover), protocol settings merged into the view tab row, single-row log toolbar, and compact send area.
- Chinese / English UI switch (some log, status, and error messages remain in Chinese).
- `Ctrl+K` command palette, customizable shortcuts, Settings dialog (Appearance / Upload / Data / Shortcuts), JSON config backup import/export, and a shortcut to open the data directory.

## Quick Start

### Requirements

- Windows 10 / 11 (x64) or macOS 11+
- Rust 1.89 or newer (`edition = "2024"`; minimum required by cpui)
- Windows: MSVC build tools (Visual Studio Build Tools); no CMake / C compiler needed (`hidapi` uses the pure-Rust `windows-native` backend)
- macOS: Xcode Command Line Tools (to compile the C code in `hidapi` and Lua)

### Build & Run

```bash
# Run in debug mode
cargo run

# Build release (size-optimized)
cargo build --release

# Run unit tests
cargo test
```

The release binary is at `target/release/handyport.exe` (`target/release/handyport` on macOS). The release profile in `Cargo.toml` enables `opt-level = "z"`, LTO, `codegen-units = 1`, `panic = "abort"`, and `strip = true` to reduce size.

Pushing a `v*` tag runs GitHub Actions to test, build and publish: a Windows x64 portable zip and a macOS universal (arm64 + x64) `.app` zip, each with a SHA256 checksum file.

### Basic Usage

1. In the connection bar, choose **COM / USB HID / Network** and fill in the parameters; adjust advanced options under "Advanced" if needed.
2. Click **Open** to connect; the log area shows received data and sent echo.
3. Type in the bottom input box and press Enter or click **Send**; use "Templates" and quick commands for frequently used payloads.
4. Choose **Custom Parse** or **Modbus RTU** in the protocol dropdown, then click "Settings" on the right to configure framing, checksum, field rules, etc.
5. Use the log toolbar or the "Tools" menu in the send bar for parsing, checksums, auto-reply, scripts, auto-save, upload, and more.

> **HID notes**: Output reports are prefixed with the report ID (default `1`) and padded/truncated to the descriptor's output length; on receive, the leading report ID byte is stripped by default. If your device protocol differs, adjust report ID, output length, and stripping options under "Advanced".

## Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+Q` | Open / close connection |
| `Ctrl+K` | Command palette |
| `Ctrl+T` | Collapse / expand send panel |
| `Alt+Q` | Toggle fullscreen |
| `Alt+T` | Always on top |
| `Alt+W` | Auto-scroll |
| `Alt+E` | HEX ↔ Text |
| `Alt+D` | Timestamp ↔ Time |
| `F2` | Format JSON |
| `F3` | Merge into one line |
| `Ctrl+A` / `Ctrl+C` | Select all log / copy log selection (fixed, not rebindable) |

When the log area is hovered, `PageUp` / `PageDown` page through logs, `Home` jumps to the top, and `End` jumps to the bottom and re-enables auto-scroll. All shortcuts except the fixed ones can be re-captured under **Settings → Shortcuts** and are saved in `shortcuts.json`.

## Custom Parsing

| Framing mode | Description |
| --- | --- |
| Delimiter | Split frames by delimiter text; supports `\n` `\r` `\t` `\0` `\\` `\xNN` escapes; empty means each receive chunk is one frame |
| Header/Footer | Header and footer are HEX text (e.g. `AA 55`); extracts the payload between them |
| Length field | Reads a 1/2/4-byte length at the configured offset (optional endianness and adjust); total frame length = length value + adjust |
| Fixed length | Fixed number of bytes per frame |

The checksum bytes sit at the end of the frame (2 / 4 bytes for CRC16 / CRC32, 1 byte for Sum8). Regex field rules apply only to the frame payload. The field selected as "Plot Field" feeds the curve, values, and spectrum views; if unset, the first field that parses as a number is used.

### Session Script Example

Edit and enable under **Tools → Script** in the send bar:

```lua
-- Called when data is received: return a string to replace the received data, or nil to keep it
function _after_receive(data)
    -- log("received " .. #data .. " bytes")
    return data
end

-- Called before sending: return a string to replace the outgoing data, or nil to keep it
function _before_send(data)
    return data
end
```

### Send Template Lua Example

```lua
-- Available globals: count date time datetime timestamp ms
send("AT+PING")
return "count=" .. count
```

## Data Directory & Files

All persistent data is stored in the user data directory:

- Windows: `%APPDATA%\handyport\`
- macOS: `~/Library/Application Support/handyport/`

| File / Directory | Contents |
| --- | --- |
| `config.txt` | Global settings: appearance, language, timestamp format, accent color, always-on-top, upload endpoint |
| `state.json` | All session configs (connection, display, parsing, scripts, auto-reply, visualization, etc.) |
| `history.txt` | Global send history (up to 200 entries) |
| `commands.txt` | Quick commands, format `group<TAB>name<TAB>payload` (compatible with old two-column format) |
| `config_templates.json` | Config templates |
| `send_templates.json` | Send templates |
| `shortcuts.json` | Custom shortcut bindings |
| `logs/` | Auto-saved historical log files |

The **Data** tab in Settings can export / import a JSON backup containing global settings, all sessions, and quick commands, and can open the data directory directly.

## Project Structure

```text
src/
├── main.rs             Entry point and window options
├── app.rs              App state, layout, title bar, sidebar, shortcuts and dialog dispatch
├── session.rs          Session state and config state machine
├── session/            Log, send/receive, viz data and import/export, send and template queues
├── session_types.rs    Core types: session/protocol/parsing/viz/templates
├── transport.rs        COM / HID / network enumeration, worker threads and HID report handling
├── storage.rs          config.txt / state.json / history / commands / templates persistence
├── text_utils.rs       Timestamps, HEX, checksums, CSV/HTML escaping, template variable expansion
├── modbus.rs           Modbus RTU framing, parsing, CRC and slave storage
├── script.rs           Session Lua hook engine
├── template_script.rs  Send template Lua execution
├── waveform.rs         Waveform sample buffer
├── spectrum.rs         Spectrum computation
├── upload.rs           HTTP multipart file upload
├── share.rs            LAN HTTP log sharing server
├── shortcuts.rs        Shortcut actions, bindings and persistence
├── notify.rs           Windows beep and taskbar flash
├── i18n.rs             Chinese / English UI strings
└── ui/                 cpui UI: connection bar, log canvas, send area, visualization,
                        templates/settings/history/Modbus/command palette dialogs, etc.
```

## Tests

`cargo test` covers the main logic of the protocol and storage layers, including HEX encoding/decoding, HID report wrapping and descriptor parsing, Modbus framing/parsing/slave, custom framing and checksums, templates and scripts, TCP/UDP round trips, config persistence, and headless UI render tests.

## Known Limitations & Roadmap

- Supports Windows 10 / 11 and macOS 11+; no prebuilt Linux packages.
- The macOS build is ad-hoc signed and not notarized by Apple, so the first launch may require right-click → Open in Finder.
- Keyword alerts on macOS only play a sound; the Dock icon does not bounce.
- Logs are single-line; very long lines are clipped on the right instead of wrapping.
- UI strings support Chinese and English, but some log, status, and error messages remain in Chinese.
- Not yet implemented: system tray, online update, plugin system; binary protocol templates are deferred.
- Windows installer creation and code signing are currently out of scope (CI provides portable zips).

## Acknowledgements

UI and interaction design are inspired by **ComAssistant (纸飞机)**, **SuperCom**, and **Winc**. Built on these open-source projects:

- [cpui](https://github.com/DEEIX-AI/cpui) — immediate-mode GUI framework
- [serialport](https://crates.io/crates/serialport) / [hidapi](https://crates.io/crates/hidapi) — serial and HID access
- [mlua](https://crates.io/crates/mlua) — Lua scripting
- [encoding_rs](https://crates.io/crates/encoding_rs), [chrono](https://crates.io/crates/chrono), [regex](https://crates.io/crates/regex), [serde](https://crates.io/crates/serde), [ureq](https://crates.io/crates/ureq), [image](https://crates.io/crates/image)

## License

This project is open source under the [MIT License](LICENSE).
