# XTWS-TUI

English | [中文](README.zh.md)

An FT8 / FT4 transceiver for the terminal: rig control through rigctld, audio through PulseAudio or ALSA, a full keyboard-driven TUI, Lua auto-reply, LoTW and ADIF logging, plus a complete unattended daemon mode without the TUI.

![XTWS-TUI dashboard showing an FT8 QSO](images/screenshot.jpg)

## Features

- FT8 / FT4 encode and decode with `speed`, `balanced` and `accuracy` decode priority
- Active QSOs feed the station and partner callsign/grid to the decoder as an AP hint
- Portable/mobile callsigns such as `/P`, `/QRP`, `/M` and `KH0/JA1ABC` are parsed and logged
- Rig control (frequency, mode, PTT) through rigctld with automatic reconnect
- PulseAudio / ALSA audio input and output with automatic capture reconnect
- Keyboard-driven TUI: RX feed, TX slots, radio and QSO panels and log viewer
- Auto operator / Auto CQ; the Lua script alone decides whether and whom to reply to
- ADIF logging, worked calls / grids tracking and optional LoTW upload / download
- `--headless` full unattended daemon: QSO state machine, Lua replies and logs without the TUI
- Diagnostics: `--check`, `--debug-script`, `--test-script`, `--wav`

## Install

Requirements:

- Rust ≥ 1.85 (2024 edition)
- `pkg-config`, ALSA / PulseAudio development libraries
- Hamlib `rigctld`
- Optional: `lua` 5.4 (reply scripts), `tqsl` + `curl` (LoTW)

```bash
sudo apt install build-essential pkg-config libasound2-dev libpulse-dev hamlib lua5.4
cargo build --release
```

## Quick start

```bash
cp config/config.toml.example config/config.toml
$EDITOR config/config.toml          # set station.callsign and station.grid
./target/release/xtws-tui --check   # optional: check config, rig, audio and Lua
rigctld -m 3073 -r /dev/ttyUSB0 -t 4532 &
./target/release/xtws-tui
```

The config file is resolved in this order: the `XTWS_CONFIG` environment variable, `config/config.toml` in the current directory, then `config/config.toml` next to the executable.

## Command-line options

| Option | Description |
|---|---|
| no arguments | Open the TUI |
| `--no-tui` | Print only decodes to stdout; status and warnings go to stderr |
| `--headless` | Full unattended QSO daemon without the TUI |
| `--wav <file>` | Decode a 12 kHz 16-bit PCM WAV offline and print results |
| `--check` | Check config, rigctld, audio devices, log directories and Lua syntax without transmitting |
| `--debug-script` | Include the failing Lua line and full stack trace on errors |
| `--test-script <candidate.json>` | Evaluate the script offline and print `script_score` without radio or transmit |

Only one instance may run per host (lock file `/tmp/xtws-tui.lock`; stale locks are cleaned automatically).

## Keys

| Key | Action |
|---|---|
| `F1` / `F2` / `F3` | Dashboard / Settings / Logs |
| `Tab` | Cycle RX, TX, Radio and QSO panels |
| Arrow keys | Move the selection; RX list skips time separator rows |
| `Enter` | Reply to the selected RX row or send the selected TX slot |
| `c` / `a` / `k` / `o` | CQ / toggle auto operator / toggle AutoCQ / toggle TX slot parity |
| `+` / `-` / `s` | Tune / adjust step |
| `f` / `m` / `t` | Enter frequency (MHz) / rig mode / toggle TX enabled |
| `PgUp` / `PgDn` | Adjust TX power |
| `q` | Quit |
| `Esc` / `Ctrl+C` | Clear input / restore the terminal and exit |

Settings changes are saved immediately to `config/config.toml`; radio and audio settings apply after a restart.

## Configuration

Full keys and comments are in [`config/config.toml.example`](config/config.toml.example).

### station / radio

| Key | Description |
|---|---|
| `station.callsign` / `station.grid` | Station callsign and Maidenhead grid |
| `station.iaru_region` | IARU region (1–3) |
| `radio.rig` | Rig name or Hamlib number |
| `radio.network_host` / `radio.network_port` | rigctld address, default `127.0.0.1:4532` |
| `radio.ptt_method` | PTT method: `CAT` or `VOX` |
| `radio.mode` | Rig data mode, default `Data/Pkt` |
| `radio.split_operation` | Split operation mode |
| `radio.poll_interval_ms` / `radio.reconnect_delay_ms` | Rig polling interval / reconnect delay in milliseconds |
| `radio.duplex` | Enable duplex mode |

### frequency / audio / decode / tx

| Key | Description |
|---|---|
| `frequency.protocol` | `FT8` or `FT4` |
| `frequency.dial_mhz` | Dial frequency in MHz, default `14.074` |
| `frequency.working` | Preset working frequencies (frequency, mode, label) |
| `audio.backend` | `auto`, `pulse` or `alsa` |
| `audio.soundcard_input` / `audio.soundcard_output` | Device names; system default when empty; `--check` reports available counts |
| `decode.low_freq_hz` / `decode.high_freq_hz` | Decode audio range in Hz |
| `decode.priority` | Decode priority: `speed`, `balanced`, `accuracy` (default) |
| `tx.sample_rate` | TX sample rate, default `12000` |
| `tx.tx_offset_hz` | TX audio offset in Hz, default `1500.0` |
| `tx.amplitude` / `tx.power_percent` | TX amplitude / default power percentage (0–100) |
| `tx.ft8_start_delay_seconds` / `tx.ft4_start_delay_seconds` | TX delay after slot start in seconds |

### behavior / auto_reply

| Key | Description |
|---|---|
| `behavior.auto_operator` | Enable the auto operator at startup |
| `behavior.auto_cq` | Start CQ automatically while idle |
| `behavior.cq_slot` | CQ slot parity: `0` even, `1` odd |
| `behavior.max_retries` | Maximum retries inside one QSO |
| `behavior.idle_slots_before_cq` | Idle slots before AutoCQ starts; `0` disables it |
| `behavior.auto_cq_attempts` | Maximum repetitions per CQ burst |
| `auto_reply.script_enabled` | Enable Lua auto-reply |
| `auto_reply.script_path` | Lua script path, e.g. `config/auto_reply.lua` |

### reporting / logging / ui / lotw / test

| Key | Description |
|---|---|
| `reporting.worked_calls_path` / `reporting.worked_grids_path` | Worked calls / grids files |
| `logging.run_log_dir` / `logging.run_keep_days` / `logging.run_memory_lines` | Run log directory, retention days, in-memory lines (also holds `daemon.jsonl` / `daemon.status` in headless mode) |
| `logging.adif_log_dir` / `logging.adif_keep_days` | ADIF directory and retention days |
| `ui.refresh_ms` | UI refresh interval in milliseconds |
| `ui.left_percent` | RX pane width percentage (52–80) |
| `ui.show_rx` / `show_tx` / `show_evt` / `hide_worked` | Panel visibility, events panel and hide-worked toggle |
| `ui.color_new_call` / `color_new_grid` / `color_new_dxcc` / `color_working` / `color_worked` / `color_rx_to_me` | Semantic colors; accepts color names or `#RRGGBB` |
| `ui.language` | `en` or `zh` |
| `lotw.enabled` / `username` / `password` / `station_location` / `tqsl_path` | LoTW switch and TQSL settings |
| `lotw.auto_upload` / `lotw.auto_download` | Auto-upload after each QSO / download confirmations at startup |
| `test.manual_tx` | Test transmit text (callsign grid text) |

## Lua auto-reply script

Auto-reply is decided entirely by the Lua script; there is no config score threshold or built-in scoring rule:

- `score(candidate, context)` returning a finite positive number accepts the candidate; the highest score wins
- Returning `0` or a negative number rejects it
- Without an enabled script, no automatic reply is made
- Script errors or timeouts are logged and that candidate is skipped

```lua
function score(candidate, context)
    if context.worked_before and not context.is_new_grid then return 0 end
    local score = 1
    if candidate.call:sub(1, 2) == "JA" then score = score + 10 end
    if context.distance_km and context.distance_km < 500 then score = score + 30 end
    if context.snr >= 0 then score = score + 5 end
    if context.is_new_dxcc then score = score + 20 end
    return score
end
```

Available fields:

- `candidate`: `call`, `grid`, `snr`
- `context`: `my_call`, `my_grid`, `protocol`, `snr`, `distance_km`, `dxcc`, `is_new_call`, `is_new_grid`, `is_new_dxcc`, `worked_before`

See [`config/auto_reply.lua.example`](config/auto_reply.lua.example). Debugging:

```bash
./target/release/xtws-tui --test-script candidate.json
./target/release/xtws-tui --debug-script --test-script candidate.json
```

Example `candidate.json`:

```json
{"candidate":{"call":"JA1ABC","grid":"PM95","snr":-5},
 "context":{"my_call":"BH8GUQ","my_grid":"OM89","protocol":"FT8","is_new_grid":true}}
```

## Headless mode and robustness

- `--headless` runs the full QSO state machine, Lua replies, ADIF and LoTW without the TUI; decodes go to stdout, status to stderr; `SIGINT` / `SIGTERM` shut down cleanly.
- Daemon events are written to `logging.run_log_dir/daemon.jsonl`; `daemon.status` is updated as a per-slot heartbeat (`ts`, `slot`, `decodes`, `qso`, `pid`).
- Audio capture reconnects automatically after a device error, up to 5 attempts with increasing delay, logging status to stderr.
- DT monitoring in `--no-tui` and `--headless`: a stderr warning after 3 consecutive slots with mean `|DT| > 0.5s`; `--headless` disables TX if decoded DT exceeds ±1s.
- A single-instance lock prevents two processes from controlling the same radio and audio devices.
- rigctld reconnects automatically and resynchronizes state after disconnects.

## systemd service

The repository ships [`contrib/xtws-tui.service`](contrib/xtws-tui.service), which runs the daemon with `--headless`. Example installation:

```bash
sudo useradd --system --no-create-home --shell /usr/sbin/nologin xtws
sudo usermod -aG audio,dialout xtws
sudo install -Dm755 target/release/xtws-tui /usr/local/bin/xtws-tui
sudo install -Dm644 config/config.toml /etc/xtws-tui/config.toml
# edit /etc/xtws-tui/config.toml: set audio.backend = "alsa", audio device names,
# and absolute log/worked paths under /var/lib/xtws-tui/logs/...
sudo install -Dm644 contrib/xtws-tui.service /etc/systemd/system/xtws-tui.service
sudo systemctl daemon-reload
sudo systemctl enable --now xtws-tui
journalctl -u xtws-tui -f
```

The service runs as user `xtws` with `XTWS_CONFIG=/etc/xtws-tui/config.toml`, working directory and writable state under `/var/lib/xtws-tui`. Run rigctld as its own service; stop with `sudo systemctl stop xtws-tui`.

## LoTW

Set `lotw.enabled = true` with `username`, `password`, `station_location` and `tqsl_path`, and configure a certificate and station location in TQSL. In F3, `u` uploads the day's log and `d` downloads confirmations; `auto_upload` / `auto_download` can run these automatically.

## Performance

- FT8 decoding (i5-13500H, release build, synthetic 12 kHz audio): accuracy mode ~101 ms for one signal and ~424 ms for five; speed mode ~23 ms and ~41 ms; peak memory ~27 MiB.
- FT8 50% decode sensitivity is -21 dB (2500 Hz noise bandwidth) and FT4 is -18 dB; WSJT-X official no-AP AWGN thresholds are -20.8 dB and -17.5 dB, the same class.
- Versus WSJT-X jt9 (~1.182 s on a real busy recording): XTWS-TUI is ~11.7x faster for one signal and ~2.8x for five signals.
- The CI performance job builds the full release binary and runs `perf/e2e.py` as a black box through `--wav`, measuring wall time, CPU, memory and decoded message count.

## Development and testing

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo build --release
```

## FAQ

- **`RIG --` in the header**: rigctld is not running or the address is wrong; the program reconnects automatically.
- **No audio or device fails to open**: set `audio.backend = "alsa"` and fill in device names from `aplay -l` / `arecord -l`, then verify with `--check`.
- **Poor decoding on a noisy input**: lower the input gain or use a cleaner device.
- **Auto-reply does not trigger**: confirm `auto_reply.script_enabled = true`, `script_path` exists and Lua 5.4 is installed; use `--test-script` to check the returned score and `--debug-script` for the failing line and stack trace.
- **Startup says another instance is running**: check for a running `xtws-tui`; the lock file is `/tmp/xtws-tui.lock`.
- **Headless mode has no heartbeat**: ensure `logging.run_log_dir` is writable and at least one full slot has elapsed; `--check` verifies the directories.

## License

GPL-3.0, full text in [LICENSE](LICENSE).
