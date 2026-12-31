# XTWS-TUI

English | [中文](README.zh.md)

An FT8/FT4 terminal transceiver: rig control over rigctld, audio through PulseAudio or ALSA, Lua auto-reply, LoTW, ADIF logs and a keyboard-driven TUI.

![XTWS-TUI dashboard showing an FT8 QSO](images/screenshot.jpg)

## Install

Requires Rust ≥ 1.85, `pkg-config`, ALSA/PulseAudio development libraries and Hamlib `rigctld`. Lua 5.4, `tqsl` and `curl` are optional and used for reply scripts and LoTW.

```bash
sudo apt install build-essential pkg-config libasound2-dev libpulse-dev hamlib lua5.4
cargo build --release
```

## Quick start

```bash
cp config/config.toml.example config/config.toml
$EDITOR config/config.toml    # set station.callsign and station.grid
rigctld -m 3073 -r /dev/ttyUSB0 -t 4532 &
./target/release/xtws-tui
```

## Keys

| Key | Action |
|---|---|
| `F1` / `F2` / `F3` | Dashboard / Settings / Logs |
| `Tab` | Cycle RX, TX, Radio and QSO panels; arrows move the selection |
| `Enter` | Reply to the selected RX row or send the selected TX slot |
| `c` / `a` / `k` / `o` | CQ / auto operator / AutoCQ / TX parity |
| `+` `-` / `s` | Tune / adjust step |
| `f` / `m` / `t` | Enter frequency (MHz) / rig mode / toggle TX |
| `PgUp` / `PgDn` | Adjust TX power |
| `q` | Quit |
| `Esc` / `Ctrl+C` | Clear input / restore the terminal and exit |

Settings changes are saved immediately to `config/config.toml`; radio and audio settings apply after a restart.

## Configuration

Full keys and comments are in [`config/config.toml.example`](config/config.toml.example). Common keys:

| Key | Default | Description |
|---|---|---|
| `station.callsign` / `station.grid` | `N0CALL` / `FN31` | Callsign and grid |
| `radio.network_host` / `network_port` | `127.0.0.1` / `4532` | rigctld address |
| `radio.ptt_method` | `CAT` | PTT method: `CAT` or `VOX` |
| `radio.mode` | `Data/Pkt` | Rig data mode |
| `frequency.protocol` | `FT8` | `FT8` or `FT4` |
| `frequency.dial_mhz` | `14.074` | Dial frequency in MHz |
| `audio.backend` | `auto` | `auto`, `pulse` or `alsa` |
| `audio.soundcard_input` / `_output` | unset | Audio device names; system default when empty |
| `tx.sample_rate` | `12000` | TX sample rate |
| `tx.tx_offset_hz` | `1500.0` | TX audio offset in Hz |
| `tx.power_percent` | `66` | Default TX power (0–100) |
| `behavior.auto_operator` | `false` | Pick and reply to CQs automatically |
| `auto_reply.min_score` / `script_enabled` | `1.0` / `false` | Auto-reply score threshold / Lua script switch |
| `decode.priority` | `accuracy` | Decode priority: `speed`, `balanced` or `accuracy` |
| `logging.run_log_dir` / `adif_log_dir` | `logs/run` / `logs/qso` | Log directories |
| `ui.language` / `ui.left_percent` | `en` / `66` | Language / RX pane width percentage |
| `ui.color_new_call` and other colors | see example | Color name or `#RRGGBB` |
| `lotw.enabled` | `false` | Enable LoTW |

## Usage

- Press `Enter` on an RX row to reply; TX slots fill automatically in WSJT-X TX1–TX6 order and can also be sent manually.
- Manual reply, TX or CQ turns the automatic operator off.
- Completed QSOs are written to ADIF and optionally trigger LoTW.

## LoTW

Set `lotw.enabled = true` with `username`, `password`, `station_location` and `tqsl_path`, and configure a certificate and station location in TQSL. In F3, `u` uploads the day file and `d` downloads confirmations.

## Lua reply script

With `script_enabled = true` and `script_path` set, `score(candidate, context)` returns a value added to the built-in score:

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

- `candidate`: `call`, `grid`, `snr`
- `context`: `my_call`, `my_grid`, `protocol`, `snr`, `distance_km`, `dxcc`, `is_new_call`, `is_new_grid`, `is_new_dxcc`, `worked_before`

The script runs with the system `lua`; errors or timeouts fall back to the built-in score. Comments may be UTF-8, including Chinese. Example: [`config/auto_reply.lua.example`](config/auto_reply.lua.example).

## Terminal and offline modes

- `./xtws-tui`: open the TUI.
- `./xtws-tui --no-tui`: print decoded messages to stdout.
- `./xtws-tui --wav <file>`: decode a 12 kHz 16-bit WAV offline.
- The TUI supports 60×24 and larger, adapts its layout to the width, and supports `NO_COLOR` plus 16/256-color fallback.

## Performance

- FT8 decoding (i5-13500H, release build, synthetic 12 kHz audio): accuracy mode ~101 ms for one signal and ~424 ms for five; speed mode ~23 ms and ~41 ms; peak memory ~27 MiB.
- FT8 50% decode sensitivity is -21 dB (2500 Hz noise bandwidth) and FT4 is -18 dB; WSJT-X official no-AP AWGN thresholds are -20.8 dB and -17.5 dB, the same class.
- Versus WSJT-X jt9 (~1.182 s on a real busy recording): XTWS-TUI is ~11.7x faster for one signal and ~2.8x for five signals.

## FAQ

- **`RIG --` in the header**: rigctld is not running or the address is wrong; the program reconnects automatically.
- **No audio or device fails to open**: set `audio.backend = "alsa"` and fill in device names from `aplay -l` / `arecord -l`.
- **Poor decoding on a noisy input**: lower the input gain or use a cleaner device.
- **Lua has no effect**: verify Lua 5.4 is installed, `lua` is in `PATH`, and `script_path` exists.

## License

GPL-3.0, full text in [LICENSE](LICENSE).
