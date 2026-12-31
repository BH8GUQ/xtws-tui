# XTWS-TUI

English | [中文](README.zh.md)

An FT8/FT4 terminal transceiver: rig control over rigctld, audio through PulseAudio or ALSA, automatic reply with Lua scoring, LoTW upload, ADIF logs and a keyboard-driven TUI.

![XTWS-TUI dashboard showing an FT8 QSO](images/screenshot.jpg)

## Why it exists

WSJT-X needs a graphical desktop. XTWS-TUI decodes, transmits, edits config and browses logs in a terminal, including over SSH.

## Install

Requirements:

- Rust >= 1.85 (2024 edition)
- `pkg-config`, ALSA and PulseAudio development libraries
- Hamlib `rigctld`
- Optional: Lua 5.4 in `PATH` for reply scripts, `tqsl` + `curl` for LoTW

```bash
$ sudo apt install build-essential pkg-config libasound2-dev libpulse-dev hamlib lua5.4
$ cargo build --release
```

## Quick start

```bash
$ cp config/config.toml.example config/config.toml
$ $EDITOR config/config.toml    # set station.callsign and station.grid
$ rigctld -m 3073 -r /dev/ttyUSB0 -t 4532 &
$ ./target/release/xtws-tui
```

Keys:

- `F1` dashboard · `F2` settings · `F3` logs (`u` upload LoTW, `d` download, `e` export, `t` follow, `p` pause)
- `Tab` focus RX → TX → Radio → QSO · arrows move/select
- `Enter` reply to selected RX row, or send selected TX slot
- `c` CQ · `a` auto operator · `k` AutoCQ · `o` TX parity
- `+` / `-` tune step · `f` frequency in MHz · `m` rig mode
- `t` TX enable · `PgUp` / `PgDn` power · `q` quit
- F2 changes save immediately to `config/config.toml`; radio/audio startup fields apply after restart
- `Esc` clears input · `Ctrl+C` restores the terminal and exits

## Configuration

All keys and comments are in [`config/config.toml.example`](config/config.toml.example). Common keys (defaults / template values):

| Name | Default | Description |
|---|---|---|
| `station.callsign` / `station.grid` | `N0CALL` / `FN31` | Station identity for TX, scoring and logs |
| `radio.network_host` / `radio.network_port` | `127.0.0.1` / `4532` | rigctld address |
| `radio.ptt_method` | `CAT` | `CAT` keys PTT via rigctld, `VOX` leaves PTT alone |
| `radio.mode` | `Data/Pkt` | Rig mode used for data (`Data/Pkt` / `USB` / `LSB` / `None`) |
| `radio.poll_interval_ms` | `1000` | Rig status poll interval |
| `frequency.protocol` | `FT8` | `FT8` or `FT4` |
| `frequency.dial_mhz` | `14.074` | Dial frequency in MHz |
| `audio.backend` | `auto` | `auto` / `pulse` / `alsa` |
| `audio.soundcard_input` / `_output` | unset | Device name; system default when empty |
| `tx.sample_rate` | `12000` | TX sample rate; decoding always uses 12 kHz |
| `tx.tx_offset_hz` | `1500.0` | TX audio offset in Hz |
| `tx.power_percent` | `66` | Default TX power percentage (0–100) |
| `tx.ft8_start_delay_seconds` / `ft4_...` | `0.5` | Silence before the frame starts |
| `behavior.auto_operator` | `false` | Automatically pick and reply to the best CQ |
| `behavior.cq_slot` | `0` | CQ parity (0 even, 1 odd) |
| `behavior.max_retries` | `5` | Retries per QSO step |
| `auto_reply.min_score` | `1.0` | Minimum score before replying |
| `auto_reply.script_enabled` / `script_path` | `false` / `""` | Lua scoring hook |
| `behavior.auto_cq` | `false` | Automatic CQ when idle |
| `logging.run_log_dir` / `adif_log_dir` | `logs/run` / `logs/qso` | Log directories |
| `ui.left_percent` | `66` | RX pane width percentage (52–80) |
| `ui.color_new_grid` / `color_new_dxcc` | `purple` / `red` | Tag colors (names or `#RRGGBB`) |
| `lotw.enabled` | `false` | Enable LoTW signing and upload |

## Operating flow

- Press `Enter` on an RX row to reply; TX slots fill in WSJT-X TX1–TX6 order and can also be sent manually with `Enter`.
- Manual reply, TX or CQ turns the automatic operator off; completed QSOs are written to ADIF and optionally trigger LoTW.

## LoTW

Set `lotw.enabled = true` with `username`, `password`, `station_location` and `tqsl_path`; TQSL must have a certificate and station location configured. In F3, `u` uploads the day file and `d` downloads confirmations.

## Lua reply script

The optional script defines `score(candidate, context)` and returns a number added to the built-in score:

```toml
[auto_reply]
script_enabled = true
script_path = "config/auto_reply.lua"
```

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

`candidate`: `call`, `grid`, `snr`.

`context`: `my_call`, `my_grid`, `protocol`, `snr`, `distance_km` (nil if grid invalid), `dxcc` (nil if unknown), `is_new_call`, `is_new_grid`, `is_new_dxcc`, `worked_before`.

The script runs with the system `lua`; errors or timeouts fall back to the built-in score. Comments can be written in UTF-8, including Chinese. See [`config/auto_reply.lua.example`](config/auto_reply.lua.example).

## Terminal UI

- `./xtws-tui` opens the TUI; `--no-tui` prints decoded messages to stdout; `--wav <file>` decodes a 12 kHz 16-bit WAV offline.
- Minimum 60x24 with responsive layout; supports `NO_COLOR` and 16/256-color fallback.

## Performance

- FT8 decoding (i5-13500H, release build, synthetic 12 kHz audio): accuracy mode ~101 ms for one signal and ~424 ms for five signals; speed mode ~23 ms and ~41 ms; peak memory ~27 MiB.
- FT8 50% decode sensitivity is -21 dB (2500 Hz noise bandwidth) and FT4 is -18 dB; WSJT-X official no-AP AWGN thresholds are -20.8 dB and -17.5 dB, i.e. the same class.
- Versus WSJT-X jt9 (~1.182 s on a real busy recording): XTWS-TUI is ~11.7x faster for one signal and ~2.8x for five signals.

## FAQ

- **`RIG --` in the header**: rigctld is not running or the address is wrong; the worker reconnects automatically.
- **No audio / device fails to open**: set `audio.backend = "alsa"` and put `aplay -l` / `arecord -l` names into `audio.soundcard_input` / `_output`.
- **Decode rate is poor on a noisy input**: lower the input gain or select a cleaner device.
- **Lua disabled at startup**: install Lua 5.4 (`lua` in `PATH`) and verify `script_path` points to an existing file.

## License

GPL-3.0, full text in [LICENSE](LICENSE).
