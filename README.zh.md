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

## 自动应答 Lua 脚本

高级评分可以用 Lua 编写，低级的硬过滤和内置规则照常生效，脚本返回的分数会叠加到内置分数上。

配置（`config/config.toml`）：

```toml
[auto_reply]
script_enabled = true
script_path = "config/auto_reply.lua"
```

脚本定义 `score(candidate, context)`，每个解码到的 CQ 候选调用一次，返回一个数字（正数加分、负数扣分）：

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

`candidate` 字段：

| 字段 | 类型 | 说明 |
|---|---|---|
| `call` | string | 对方呼号 |
| `grid` | string | 对方网格（可能为空） |
| `snr` | number | 信噪比 dB |

`context` 字段：

| 字段 | 类型 | 说明 |
|---|---|---|
| `my_call` | string | 本方呼号 |
| `my_grid` | string | 本方网格 |
| `protocol` | string | `FT8` / `FT4` |
| `snr` | number | 信噪比 dB（同 `candidate.snr`） |
| `distance_km` | number 或 nil | 双方网格的大圆距离，网格无效时为 nil |
| `dxcc` | string 或 nil | 对方 DXCC 实体名 |
| `is_new_call` | boolean | 呼号未通联过 |
| `is_new_grid` | boolean | 网格未通过 |
| `is_new_dxcc` | boolean | DXCC 未通联过 |
| `worked_before` | boolean | 呼号已通联过 |

运行方式与安全限制：

- 需要系统里有 `lua` 命令（Lua 5.4）：NixOS 用 `nix profile install nixpkgs#lua`，Debian/Ubuntu 用 `sudo apt install lua5.4`
- 脚本在启动时加载一次，只有开启自动应答且本时隙有 CQ 候选时才调用，不影响收信和发信流程
- 每个候选有 Lua 指令预算（约 10 万条虚拟机指令），每时隙整批脚本调用限时 800ms，超时或报错会中止进程并写日志，该候选按内置分数继续处理，不会卡住通联
- 脚本文件缺失或语法错误时禁用脚本并打印错误，内置规则照常工作
- `script_enabled = false` 时完全不加载脚本

示例文件见 [`config/auto_reply.lua.example`](config/auto_reply.lua.example)。

## 终端界面

- `./xtws-tui` 启动 TUI；`./xtws-tui --no-tui`（或 stdout 不是终端时）把每条解码结果按行输出到 stdout，诊断信息输出到 stderr。
- 最小支持 60x24；宽度小于 80 列时仪表盘退化为单栏，80–99 列为精简双栏，100 列以上显示完整的 RX/TX/QSO/Radio 布局。
- `NO_COLOR=1` 禁用颜色但保留布局、加粗和反显选中；终端不支持真彩色时自动映射到 16/256 色。
- 选中项使用 `❯` 指针，当前生效的 TX 槽标记 `← current`，开关显示 `enabled`/`disabled`，空列表显示简短提示而不是空白。
- 文本输入聚焦时全局 `q` 不触发；Ctrl+C 会恢复终端并退出。

## 常见问题

- **顶部显示 `RIG --`**：rigctld 没启动，或 `radio.network_host` / `radio.network_port` 不对。确认 `rigctld -t 4532` 在跑；配置改完后后台会自动重连。
- **改了频率又跳回去**：程序启动和每次重连都会把 `frequency.dial_mhz` 和 `radio.mode` 写进电台。要在运行时调频，用仪表盘的 `+` / `-` 或 `f`。
- **没有声音 / 打不开音频设备**：没有 PulseAudio 的环境把 `audio.backend` 改成 `alsa`，并用 `aplay -l` / `arecord -l` 查到设备名后填到 `audio.soundcard_input` / `audio.soundcard_output`。
- **FT4 能用吗**：不能，当前只实现 FT8 的编解码。

## License

GPL-3.0，全文见 [LICENSE](LICENSE)。
