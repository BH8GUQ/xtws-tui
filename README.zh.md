# XTWS-TUI

[English](README.md) | 中文

终端里的 FT8/FT4 收发工具：通过 rigctld 控制电台，使用 PulseAudio 或 ALSA 音频，支持 Lua 自动应答评分、LoTW 上传、ADIF 日志和全键盘 TUI。

![XTWS-TUI 仪表盘与 FT8 通联界面](images/screenshot.jpg)

## 为什么需要它

WSJT-X 依赖图形桌面。XTWS-TUI 在终端里完成解码、发射、配置修改和日志浏览，SSH 下也能用。

## 安装

依赖：

- Rust >= 1.85（2024 edition）
- `pkg-config`、ALSA 与 PulseAudio 开发库
- Hamlib 的 `rigctld`
- 可选：`PATH` 中有 Lua 5.4 时启用应答脚本；`tqsl` + `curl` 用于 LoTW

```bash
$ sudo apt install build-essential pkg-config libasound2-dev libpulse-dev hamlib lua5.4
$ cargo build --release
```

## 快速开始

```bash
$ cp config/config.toml.example config/config.toml
$ $EDITOR config/config.toml    # 至少填写 station.callsign 和 station.grid
$ rigctld -m 3073 -r /dev/ttyUSB0 -t 4532 &
$ ./target/release/xtws-tui
```

按键：

- `F1` 仪表盘 · `F2` 设置 · `F3` 日志（`u` 上传 LoTW、`d` 下载、`e` 导出、`t` 跟随、`p` 暂停）
- `Tab` 切换焦点 收信 → 发信 → 电台 → 通联 · 方向键移动/选择
- `Enter` 回复选中的收信行，或发射选中的发送槽
- `c` CQ · `a` 自动操作员 · `k` 自动 CQ · `o` 发射时隙奇偶
- `+` / `-` 调谐步进 · `f` 以 MHz 输入频率 · `m` 切换电台模式
- `t` 允许/暂停发射 · `PgUp` / `PgDn` 调功率 · `q` 退出
- F2 修改立即写入 `config/config.toml`，电台/音频等启动期字段重启后生效
- `Esc` 清空输入 · `Ctrl+C` 恢复终端并退出

## 配置项

完整键值与注释见 [`config/config.toml.example`](config/config.toml.example)。常用项（默认值/模板示例）：

| 名称 | 默认值 | 说明 |
|---|---|---|
| `station.callsign` / `station.grid` | `N0CALL` / `FN31` | 本台呼号与网格 |
| `radio.network_host` / `network_port` | `127.0.0.1` / `4532` | rigctld 地址 |
| `radio.ptt_method` | `CAT` | `CAT` 通过 rigctld 控制 PTT，`VOX` 不控制 |
| `radio.mode` | `Data/Pkt` | 数据模式（`Data/Pkt` / `USB` / `LSB` / `None`） |
| `radio.poll_interval_ms` | `1000` | 电台状态轮询间隔 |
| `frequency.protocol` | `FT8` | `FT8` 或 `FT4` |
| `frequency.dial_mhz` | `14.074` | 频率（MHz） |
| `audio.backend` | `auto` | `auto` / `pulse` / `alsa` |
| `audio.soundcard_input` / `_output` | 未设置 | 设备名，留空用系统默认 |
| `tx.sample_rate` | `12000` | 发射采样率；解码固定按 12 kHz 处理 |
| `tx.tx_offset_hz` | `1500.0` | 发射音频偏移（Hz） |
| `tx.power_percent` | `66` | 默认发射功率百分比（0–100） |
| `tx.ft8_start_delay_seconds` / `ft4_...` | `0.5` | 帧前静音时长 |
| `behavior.auto_operator` | `false` | 自动选择最佳 CQ 并回复 |
| `behavior.cq_slot` | `0` | CQ 时隙奇偶（0 偶数，1 奇数） |
| `behavior.max_retries` | `5` | 每个 QSO 步骤重试次数 |
| `auto_reply.min_score` | `1.0` | 自动回复最低分数 |
| `auto_reply.script_enabled` / `script_path` | `false` / `""` | Lua 评分脚本 |
| `behavior.auto_cq` | `false` | 空闲时自动发送 CQ |
| `logging.run_log_dir` / `adif_log_dir` | `logs/run` / `logs/qso` | 日志目录 |
| `ui.left_percent` | `66` | 收信面板宽度百分比（52–80） |
| `ui.color_new_grid` / `color_new_dxcc` | `purple` / `red` | 标签颜色（颜色名或 `#RRGGBB`） |
| `lotw.enabled` | `false` | 启用 LoTW 签名上传与确认下载 |

## 操作流程

- 收信区选中一行按 `Enter` 回复；发送区按 WSJT-X 的 TX1–TX6 顺序自动填入内容，也可选中后按 `Enter` 发送。
- 手动回复、手动发射或手动 CQ 会关闭自动操作员；QSO 完成后写入 ADIF 并按配置触发 LoTW。

## LoTW

设置 `lotw.enabled = true` 并填写 `username`、`password`、`station_location`、`tqsl_path`；TQSL 中需已配置证书与台站位置。在 F3 按 `u` 上传当天日志，按 `d` 下载确认记录。

## Lua 评分脚本

脚本定义 `score(candidate, context)`，返回一个数字叠加到内置分数上：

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

`candidate` 字段：`call`、`grid`、`snr`。

`context` 字段：`my_call`、`my_grid`、`protocol`、`snr`、`distance_km`（网格无效为 nil）、`dxcc`（未知为 nil）、`is_new_call`、`is_new_grid`、`is_new_dxcc`、`worked_before`。

脚本由系统 `lua` 执行，出错或超时回退内置分数；注释可直接使用 UTF-8 中文。示例见 [`config/auto_reply.lua.example`](config/auto_reply.lua.example)。

## 终端界面

- `./xtws-tui` 启动 TUI；`--no-tui` 把解码结果写到 stdout；`--wav <file>` 可离线解码 12 kHz 16-bit WAV。
- 最小 60x24，界面随宽度自适应；支持 `NO_COLOR` 与 16/256 色降级。

## 性能

- FT8 解码（i5-13500H，release 构建，合成 12 kHz 信号）：accuracy 档单信号约 101 ms、5 信号约 424 ms；speed 档单信号约 23 ms、5 信号约 41 ms；峰值内存约 27 MiB。
- FT8 50% 解码灵敏度 -21 dB（2500 Hz 噪声带宽），FT4 -18 dB；WSJT-X 官方 AWGN 无 AP 阈值分别为 -20.8 dB 和 -17.5 dB，处于同一水平。
- 对比 WSJT-X jt9（真实忙频文件约 1.182 s）：XTWS-TUI 单信号约快 11.7 倍，5 信号约快 2.8 倍。

## 常见问题

- **顶栏显示 `RIG --`**：rigctld 未启动或地址错误，后台线程会自动重连。
- **没有声音 / 设备打不开**：将 `audio.backend` 改为 `"alsa"`，把 `aplay -l` / `arecord -l` 的设备名填入 `audio.soundcard_input` / `_output`。
- **带噪输入解不出码**：降低输入增益或换更干净的设备。
- **启动时 Lua 被禁用**：安装 Lua 5.4 并确保 `lua` 在 `PATH` 中，同时检查 `script_path` 文件存在。

## License

GPL-3.0，全文见 [LICENSE](LICENSE)。
