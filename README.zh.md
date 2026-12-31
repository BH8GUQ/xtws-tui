# XTWS-TUI

[English](README.md) | 中文

终端里的 FT8 通联工具：用 rigctld 控制电台，用 ALSA 或 PulseAudio 收发音频。

## 为什么需要它

WSJT-X 需要图形桌面。要在 SSH、服务器或无桌面机器上跑 FT8，原来的做法是额外架 VNC/X 转发。XTWS-TUI 直接在终端里解码、发信、改配置和查日志。

## 安装

前置依赖：

- Rust >= 1.85（2024 edition）
- `pkg-config`
- ALSA 开发库、PulseAudio 开发库
- Hamlib 的 `rigctld`

Debian / Ubuntu：

```bash
$ sudo apt install build-essential pkg-config libasound2-dev libpulse-dev hamlib
$ cargo build --release
```

## 最小可用示例

```bash
$ cp config/config.toml.example config/config.toml
$ $EDITOR config/config.toml    # 至少改 station.callsign、station.grid
$ rigctld -m 3073 -r /dev/ttyUSB0 -t 4532 &
$ ./target/release/xtws-tui
```

启动后按 `F1` 在仪表盘，`F2` 改配置并保存，`F3` 查日志。仪表盘里 `Tab` 切焦点，`Enter` 回复选中的台站，`c` 开关 CQ，`a` 开关自动模式，`+` / `-` 调谐，`f` 输入 kHz 频率，`m` 切模式，`q` 退出。

运行时会自动读取 `config/config.toml`；调试也可用 `cargo run --release`。

## 配置项

完整键和注释见 [`config/config.toml.example`](config/config.toml.example)。常用项（默认值取自模板）：

| 名称 | 默认值 | 说明 |
|---|---|---|
| `station.callsign` | `N0CALL` | 发信和日志用的呼号 |
| `station.grid` | `FN31` | Maidenhead 网格 |
| `station.iaru_region` | `3` | IARU 区域（1 欧洲/非洲，2 美洲，3 亚太） |
| `radio.network_host` | `127.0.0.1` | rigctld 地址 |
| `radio.network_port` | `4532` | rigctld 端口 |
| `radio.ptt_method` | `CAT` | `CAT` 通过 rigctld 控制 PTT，`VOX` 不控制 |
| `radio.mode` | `Data/Pkt` | 数据模式时的电台模式（`Data/Pkt` / `USB` / `LSB` / `None`） |
| `radio.reconnect_delay_ms` | `2000` | rigctld 断线重连间隔（毫秒） |
| `frequency.protocol` | `FT8` | 数字模式，当前实现为 FT8 |
| `frequency.dial_mhz` | `21.074` | 表盘频率（MHz），启动与重连时写入电台 |
| `audio.backend` | `auto` | `auto` / `pulse` / `alsa` |
| `audio.soundcard_input` | 未设置 | 输入设备名，留空用系统默认 |
| `audio.soundcard_output` | 未设置 | 输出设备名，留空用系统默认 |
| `decode.low_freq_hz` / `decode.high_freq_hz` | `100.0` / `3000.0` | 解码通带范围（Hz） |
| `tx.tx_offset_hz` | `1500.0` | 发射音频在通带内的偏移（Hz） |
| `behavior.auto_operator` | `false` | 开启后自动选最佳 CQ 候选并回复 |
| `behavior.cq_slot` | `0` | 发 CQ 的时隙奇偶（0 偶数，1 奇数） |
| `auto_reply.min_score` | `1.0` | 候选得分达到该值才会回复 |
| `auto_reply.rules[].id` | — | 评分规则：`new_dxcc` / `new_grid` / `new_call` / `worked_before` / `positive_snr`，每项有 `enabled` 和 `weight` |
| `logging.run_log_dir` | `logs/run` | 运行日志目录 |
| `logging.adif_log_dir` | `logs/qso` | ADIF 通联日志目录 |
| `ui.left_percent` | `55` | 仪表盘左侧 RX 面板宽度百分比（30–75） |

自动应答按规则加权重打分，候选得分和命中规则会写进运行日志，F3 里能按关键词过滤。

## 常见问题

- **顶部显示 `RIG --`**：rigctld 没启动，或 `radio.network_host` / `radio.network_port` 不对。确认 `rigctld -t 4532` 在跑；配置改完后后台会自动重连。
- **改了频率又跳回去**：程序启动和每次重连都会把 `frequency.dial_mhz` 和 `radio.mode` 写进电台。要在运行时调频，用仪表盘的 `+` / `-` 或 `f`。
- **没有声音 / 打不开音频设备**：没有 PulseAudio 的环境把 `audio.backend` 改成 `alsa`，并用 `aplay -l` / `arecord -l` 查到设备名后填到 `audio.soundcard_input` / `audio.soundcard_output`。
- **FT4 能用吗**：不能，当前只实现 FT8 的编解码。

## License

GPL-3.0，全文见 [LICENSE](LICENSE)。
