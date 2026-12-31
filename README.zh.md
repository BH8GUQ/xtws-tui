# XTWS-TUI

[English](README.md) | 中文

FT8/FT4 终端收发工具：通过 rigctld 控制电台，使用 PulseAudio 或 ALSA 收发音频，支持 Lua 自动应答、LoTW、ADIF 日志和全键盘 TUI。

![XTWS-TUI 仪表盘与 FT8 通联界面](images/screenshot.jpg)

## 安装

需要 Rust ≥ 1.85、`pkg-config`、ALSA/PulseAudio 开发库和 Hamlib `rigctld`。Lua 5.4 与 `tqsl`、`curl` 为可选项，分别用于应答脚本和 LoTW。

```bash
sudo apt install build-essential pkg-config libasound2-dev libpulse-dev hamlib lua5.4
cargo build --release
```

## 快速开始

```bash
cp config/config.toml.example config/config.toml
$EDITOR config/config.toml    # 填写 station.callsign 和 station.grid
rigctld -m 3073 -r /dev/ttyUSB0 -t 4532 &
./target/release/xtws-tui
```

## 按键

| 按键 | 功能 |
|---|---|
| `F1` / `F2` / `F3` | 仪表盘 / 设置 / 日志 |
| `Tab` | 切换收信、发信、电台、通联面板；方向键移动选择 |
| `Enter` | 回复选中的收信行，或发送选中的发送槽 |
| `c` / `a` / `k` / `o` | CQ / 自动操作员 / 自动 CQ / 发射时隙奇偶 |
| `+` `-` / `s` | 调谐 / 调整步进 |
| `f` / `m` / `t` | 输入频率（MHz） / 切换电台模式 / 允许发射 |
| `PgUp` / `PgDn` | 调整发射功率 |
| `q` | 退出 |
| `Esc` / `Ctrl+C` | 清空输入 / 恢复终端并退出 |

设置页的修改会立即写入 `config/config.toml`，电台和音频设置重启后生效。

## 配置

完整配置和注释见 [`config/config.toml.example`](config/config.toml.example)。常用项：

| 配置项 | 默认值 | 说明 |
|---|---|---|
| `station.callsign` / `station.grid` | `N0CALL` / `FN31` | 呼号和网格 |
| `radio.network_host` / `network_port` | `127.0.0.1` / `4532` | rigctld 地址 |
| `radio.ptt_method` | `CAT` | PTT 方式：`CAT` 或 `VOX` |
| `radio.mode` | `Data/Pkt` | 电台数据模式 |
| `frequency.protocol` | `FT8` | `FT8` 或 `FT4` |
| `frequency.dial_mhz` | `14.074` | 频率（MHz） |
| `audio.backend` | `auto` | `auto`、`pulse` 或 `alsa` |
| `audio.soundcard_input` / `_output` | 未设置 | 声卡设备名，留空使用系统默认 |
| `tx.sample_rate` | `12000` | 发射采样率 |
| `tx.tx_offset_hz` | `1500.0` | 发射音频偏移（Hz） |
| `tx.power_percent` | `66` | 默认发射功率（0–100） |
| `behavior.auto_operator` | `false` | 自动选择 CQ 并回复 |
| `auto_reply.min_score` / `script_enabled` | `1.0` / `false` | 自动回复分数阈值 / Lua 脚本开关 |
| `decode.priority` | `accuracy` | 解码优先级：`speed`、`balanced`、`accuracy` |
| `logging.run_log_dir` / `adif_log_dir` | `logs/run` / `logs/qso` | 日志目录 |
| `ui.language` / `ui.left_percent` | `en` / `66` | 界面语言 / 收信面板宽度百分比 |
| `ui.color_new_call` 等颜色项 | 见示例 | 支持颜色名或 `#RRGGBB` |
| `lotw.enabled` | `false` | 启用 LoTW |

## 使用说明

- 在收信区按 `Enter` 回复；发送槽按 WSJT-X 的 TX1–TX6 顺序自动填入，也可选中后手动发送。
- 手动回复、手动发射或手动 CQ 会关闭自动操作员。
- QSO 完成后写入 ADIF，并按配置触发 LoTW。

## LoTW

设置 `lotw.enabled = true`，填写 `username`、`password`、`station_location` 和 `tqsl_path`，并在 TQSL 中配置证书和台站位置。F3 中按 `u` 上传当天日志，按 `d` 下载确认记录。

## Lua 应答脚本

配置 `script_enabled = true` 和 `script_path` 后，脚本中的 `score(candidate, context)` 返回叠加到内置分数上的数值：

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

- `candidate`：`call`、`grid`、`snr`
- `context`：`my_call`、`my_grid`、`protocol`、`snr`、`distance_km`、`dxcc`、`is_new_call`、`is_new_grid`、`is_new_dxcc`、`worked_before`

脚本由系统 `lua` 执行，出错或超时回退内置分数；注释可使用 UTF-8 中文。示例见 [`config/auto_reply.lua.example`](config/auto_reply.lua.example)。

## 终端与离线模式

- `./xtws-tui`：打开 TUI。
- `./xtws-tui --no-tui`：将解码结果输出到 stdout。
- `./xtws-tui --wav <file>`：离线解码 12 kHz 16-bit WAV。
- TUI 最小支持 60×24，随终端宽度调整布局；支持 `NO_COLOR` 及 16/256 色降级。

## 性能

- FT8 解码（i5-13500H，release 构建，合成 12 kHz 信号）：accuracy 档单信号约 101 ms、5 信号约 424 ms；speed 档单信号约 23 ms、5 信号约 41 ms；峰值内存约 27 MiB。
- FT8 50% 解码灵敏度 -21 dB（2500 Hz 噪声带宽），FT4 -18 dB；WSJT-X 官方 AWGN 无 AP 阈值分别为 -20.8 dB 和 -17.5 dB，处于同一水平。
- 对比 WSJT-X jt9（真实忙频文件约 1.182 s）：XTWS-TUI 单信号约快 11.7 倍，5 信号约快 2.8 倍。

## 常见问题

- **顶栏显示 `RIG --`**：rigctld 未启动或地址错误；程序会自动重连。
- **无声或设备打不开**：将 `audio.backend` 设为 `"alsa"`，并填入 `aplay -l` / `arecord -l` 的设备名。
- **带噪输入解不出码**：降低输入增益或更换更干净的设备。
- **Lua 未生效**：确认已安装 Lua 5.4、`lua` 在 `PATH` 中，且 `script_path` 文件存在。

## License

GPL-3.0，全文见 [LICENSE](LICENSE)。
