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

- RX decoded rows appear in Band Activity. Time separators are not selectable and show slot info on the left with UTC right-aligned.
- TX slots follow WSJT-X order: TX1 reply with grid, TX2 report, TX3 R-report, TX4 RR73, TX5 73, TX6 CQ. Slots fill from the active QSO and the current slot is marked `← current`.
- Replying to a station heard on an odd slot transmits on an even slot, and vice versa.
- Selecting a TX slot is temporary: it returns to the QSO's active slot at the next slot boundary or after sending. A manual TX requested early in a slot runs immediately if a full frame still fits, otherwise it is dropped with a "too late" status.
- Manual reply, manual TX or manual CQ turns the automatic operator off. Auto reply only runs when the auto operator is on and the QSO is idle.
- FT4 uses 7.5-second slots; times, ADIF and UI separators all follow the active protocol.
- QSO completion writes ADIF, `worked_calls` / `worked_grids` and optionally triggers LoTW.

## LoTW

Set `lotw.enabled = true` with `username`, `password`, `station_location` and `tqsl_path`. TQSL must have a certificate and station location configured. In F3, `u` signs and uploads the selected day file and `d` downloads confirmations; `auto_upload` / `auto_download` run in the background after each QSO, serialized to avoid concurrent writes. Upload responses must contain `.UPL. accepted`, and downloads must be valid ADIF rather than an HTML page.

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

The script runs in a separate `lua` process once per slot batch. Each candidate has an instruction budget and the batch has an 800 ms timeout; errors or timeouts are logged and that candidate keeps its built-in score. Comments can be written in UTF-8, including Chinese. See [`config/auto_reply.lua.example`](config/auto_reply.lua.example).

## Terminal UI

- `./xtws-tui` opens the TUI; `./xtws-tui --no-tui` (or piped stdout) prints one decoded line per message to stdout and diagnostics to stderr.
- Minimum size is 60x24; below 80 columns the dashboard is single-column, 80–99 is a compact split, 100+ shows the full RX/TX/QSO/Radio layout.
- `NO_COLOR=1` removes color while keeping layout, bold and reverse-video selection; RGB colors fall back to 16/256-color palettes.
- Selected rows use `❯`, the active TX slot uses `← current`, boolean settings show `enabled`/`disabled`, and empty views show a short hint.
- `q` is ignored while typing in an input field.

## Performance and benchmark

See [`docs/performance-zh.md`](docs/performance-zh.md) for the decode timing, sensitivity and comparison report. Run the full release check before publishing:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release --example perf_probe
PROBE_TRIALS=10 PROBE_RUNTIME=10 PROBE_FT4_RUNTIME=5 ./target/release/examples/perf_probe > /tmp/perf.log
python3 scripts/perf_check.py --log /tmp/perf.log
```

The CI `performance` job runs the same regression check automatically.

## FAQ

- **`RIG --` in the header**: rigctld is not running or the address is wrong; the worker reconnects automatically.
- **No audio / device fails to open**: set `audio.backend = "alsa"` and put `aplay -l` / `arecord -l` names into `audio.soundcard_input` / `_output`.
- **Decode rate is poor on a noisy input**: lower the input gain or select a cleaner device; the program applies a light high-pass and peak normalization but cannot restore clipped audio.
- **FT4 does not decode**: check `frequency.protocol = "FT4"`; FT4 and FT8 decoders are separate.
- **Lua disabled at startup**: install Lua 5.4 (`lua` in `PATH`) and verify `script_path` points to an existing file.

## License

GPL-3.0, full text in [LICENSE](LICENSE).
