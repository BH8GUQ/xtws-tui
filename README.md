# XTWS-TUI

English | [中文](README.zh.md)

An FT8 operating tool for the terminal: rig control through rigctld, audio through ALSA or PulseAudio.

## Why it exists

WSJT-X needs a graphical desktop. Running FT8 over SSH, on a server, or on a headless box otherwise means setting up VNC or X forwarding. XTWS-TUI decodes, transmits, edits config, and browses logs directly in the terminal.

## Install

Requirements:

- Rust >= 1.85 (2024 edition)
- `pkg-config`
- ALSA and PulseAudio development libraries
- Hamlib's `rigctld`

Debian / Ubuntu:

```bash
$ sudo apt install build-essential pkg-config libasound2-dev libpulse-dev hamlib
$ cargo build --release
```

## Quick start

```bash
$ cp config/config.toml.example config/config.toml
$ $EDITOR config/config.toml    # at least set station.callsign and station.grid
$ rigctld -m 3073 -r /dev/ttyUSB0 -t 4532 &
$ ./target/release/xtws-tui
```

`F1` opens the dashboard, `F2` edits and saves config, `F3` browses logs. On the dashboard: `Tab` switches focus, `Enter` replies to the selected station, `c` toggles CQ, `a` toggles automatic mode, `+` / `-` tunes, `f` enters a frequency in kHz, `m` cycles mode, `q` quits.

The runtime configuration file is `config/config.toml`; for development you can also use `cargo run --release`.

## Configuration

All keys and comments are in [`config/config.toml.example`](config/config.toml.example). Common keys (defaults from that template):

| Name | Default | Description |
|---|---|---|
| `station.callsign` | `N0CALL` | Callsign used for TX and logging |
| `station.grid` | `FN31` | Maidenhead grid |
| `station.iaru_region` | `3` | IARU region (1 Europe/Africa, 2 Americas, 3 Asia-Pacific) |
| `radio.network_host` | `127.0.0.1` | rigctld host |
| `radio.network_port` | `4532` | rigctld port |
| `radio.ptt_method` | `CAT` | `CAT` keys PTT through rigctld, `VOX` leaves it alone |
| `radio.mode` | `Data/Pkt` | Radio mode for data (`Data/Pkt` / `USB` / `LSB` / `None`) |
| `radio.reconnect_delay_ms` | `2000` | rigctld reconnect delay in milliseconds |
| `frequency.protocol` | `FT8` | Digital mode; FT8 is the implemented one |
| `frequency.dial_mhz` | `21.074` | Dial frequency in MHz, written on startup and reconnect |
| `audio.backend` | `auto` | `auto` / `pulse` / `alsa` |
| `audio.soundcard_input` | unset | Input device name, system default when empty |
| `audio.soundcard_output` | unset | Output device name, system default when empty |
| `decode.low_freq_hz` / `decode.high_freq_hz` | `100.0` / `3000.0` | Decode passband edges in Hz |
| `tx.tx_offset_hz` | `1500.0` | TX audio offset inside the passband in Hz |
| `behavior.auto_operator` | `false` | Pick the best CQ candidate and reply automatically |
| `behavior.cq_slot` | `0` | CQ slot parity (0 even, 1 odd) |
| `auto_reply.min_score` | `1.0` | Minimum score before replying |
| `auto_reply.rules[].id` | — | Scoring rules: `new_dxcc`, `new_grid`, `new_call`, `worked_before`, `positive_snr`, each with `enabled` and `weight` |
| `logging.run_log_dir` | `logs/run` | Runtime log directory |
| `logging.adif_log_dir` | `logs/qso` | ADIF log directory |
| `ui.left_percent` | `55` | Dashboard RX pane width percent (30–75) |

Automatic reply scores CQ candidates by rule weights; candidate scores and matched rules are written to the runtime log, filterable in `F3`.

## Lua reply script

Advanced scoring can be written in Lua. Hard filters and built-in rules still apply; the number returned by the script is added to the built-in score.

Configuration (`config/config.toml`):

```toml
[auto_reply]
script_enabled = true
script_path = "config/auto_reply.lua"
```

The script defines `score(candidate, context)`, called once for each decoded CQ candidate, and returns a number (positive adds weight, negative subtracts):

```lua
function score(candidate, context)
    local delta = 0
    if candidate.call:sub(1, 2) == "JA" then delta = delta + 10 end
    if context.distance_km and context.distance_km < 500 then delta = delta + 30 end
    if context.snr >= 0 then delta = delta + 5 end
    if context.worked_before then delta = delta - 1000 end
    return delta
end
```

`candidate` fields:

| Field | Type | Description |
|---|---|---|
| `call` | string | Received callsign |
| `grid` | string | Received grid locator (may be empty) |
| `snr` | number | Signal report in dB |

`context` fields:

| Field | Type | Description |
|---|---|---|
| `my_call` | string | Your callsign |
| `my_grid` | string | Your grid locator |
| `protocol` | string | `FT8` or `FT4` |
| `snr` | number | Signal report in dB (same as `candidate.snr`) |
| `distance_km` | number or nil | Great-circle distance between grids; nil when a grid is invalid |
| `dxcc` | string or nil | DXCC entity name |
| `is_new_call` | boolean | Callsign not worked yet |
| `is_new_grid` | boolean | Grid not worked yet |
| `is_new_dxcc` | boolean | DXCC entity not worked yet |
| `worked_before` | boolean | Callsign already worked |

Runtime and safety limits:

- Requires a `lua` command (Lua 5.4) in PATH: `nix profile install nixpkgs#lua` on NixOS, `sudo apt install lua5.4` on Debian/Ubuntu
- The script is loaded once at startup and only called when automatic reply is on and the slot has CQ candidates; it does not block RX or TX
- Each candidate has a Lua instruction budget (about 100k VM instructions) and the per-slot batch run is capped at 800ms. Timeouts or runtime errors are killed and logged; that candidate keeps its built-in score so the QSO flow is not stalled
- Missing or syntactically invalid script disables the script and logs the error; built-in rules keep working
- With `script_enabled = false` the script is never loaded

See [`config/auto_reply.lua.example`](config/auto_reply.lua.example).

## Terminal UI

- `./xtws-tui` starts the TUI; `./xtws-tui --no-tui` (or piping stdout) prints one decoded line per message to stdout and diagnostics to stderr.
- Minimum supported size is 60x24; below 80 columns the dashboard falls back to a single column, 80-99 shows a compact split, and 100+ shows the full RX/TX/QSO/Radio layout.
- `NO_COLOR=1` disables color while keeping layout, bold and reverse-video selection. RGB colors are mapped to 16/256-color palettes when the terminal does not advertise truecolor.
- Selection uses the `❯` pointer, the currently active TX slot is marked `← current`, switches show `enabled`/`disabled`, and empty lists show a short hint instead of a blank pane.
- `q` is ignored while a text field is focused; Ctrl+C restores the terminal and exits.

## FAQ

- **Header shows `RIG --`**: rigctld is not running, or `radio.network_host` / `radio.network_port` is wrong. Check `rigctld -t 4532`; the background worker reconnects automatically.
- **Frequency keeps jumping back**: startup and every reconnect write `frequency.dial_mhz` and `radio.mode` to the radio. To tune at runtime use `+` / `-` or `f` on the dashboard.
- **No audio / device fails to open**: without PulseAudio set `audio.backend` to `alsa` and put device names from `aplay -l` / `arecord -l` into `audio.soundcard_input` / `audio.soundcard_output`.
- **Does FT4 work?**: No, only FT8 encode/decode is implemented.

## License

GPL-3.0, full text in [LICENSE](LICENSE).
