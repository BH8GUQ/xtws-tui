# XTWS-TUI

English | [中文](README.zh.md)

A Rust terminal UI for FT8 operating with rigctld radio control and ALSA / PulseAudio audio.

## Features

- FT8 encoding and decoding, RX/TX audio via ALSA or PulseAudio
- rigctld control: frequency, mode, PTT; automatic reconnect and state restore
- QSO state machine: manual reply, manual CQ, automatic CQ
- Automatic reply: CQ candidate scoring with configurable rule weights and threshold
- Worked callsigns, grids and DXCC tracking
- Three TUI screens: Dashboard (F1), Settings (F2), Logs (F3)
- Runtime log, ADIF QSO log, log filtering and export
- Configurable colors, pane widths and refresh interval

## Build

Dependencies: Rust (2024 edition), `pkg-config`, ALSA and PulseAudio development libraries.

```bash
cargo build --release
```

## Run

1. Start `rigctld` (for example `rigctld -m <rig-model> -r <device> -t 4532`).
2. Copy the configuration template and edit station / radio settings:

```bash
cp config/config.toml.example config/config.toml
```

3. Start the application:

```bash
cargo run --release
```

The configuration file used at runtime is `config/config.toml`.

## Configuration Sections

`station`, `radio`, `frequency`, `audio`, `decode`, `tx`, `behavior`, `auto_reply`, `reporting`, `logging`, `ui`.

See `config/config.toml.example` for all keys and defaults.

## Keys

### Dashboard (F1)

| Key | Action |
|---|---|
| Up / Down, Tab | Select RX line |
| Enter | Reply to selected station |
| c | Toggle CQ |
| a | Toggle automatic mode |
| + / - | Tune rig by step |
| s | Cycle tuning step (100 / 1000 / 5000 Hz) |
| f | Type frequency in kHz, Enter applies |
| m | Cycle rig mode |
| q | Quit |

### Settings (F2)

| Key | Action |
|---|---|
| Up / Down | Move field |
| PageUp / PageDown | Change section |
| Left / Right | Toggle boolean, cycle option, step number |
| Enter | Edit value |
| s | Validate and save to `config/config.toml` |
| Esc | Back (second press discards unsaved changes) |

### Logs (F3)

| Key | Action |
|---|---|
| Up / Down, PageUp / PageDown | Scroll |
| Left / Right | Switch log file |
| / | Filter by keyword |
| t | Toggle follow |
| p | Pause / resume refresh |
| e | Export filtered lines |
| Esc | Back |
