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

- 解码结果按时间分隔显示在频段活动区；分隔行不可选中，左侧为时隙信息，UTC 时间靠右。
- 发射槽按 WSJT-X 顺序排列：TX1 回复+网格、TX2 信号报告、TX3 R 报告、TX4 RR73、TX5 73、TX6 CQ，并随当前 QSO 自动填入，当前生效槽标记 `← current`。
- 对方在奇数时隙发来则在偶数时隙回复，反之亦然。
- 手动选中的 TX 槽只是临时选择：到下一个时隙边界或发送后会回到 QSO 当前生效槽。时隙前段仍有足够时间完整发一帧时手动发射立即执行，否则提示过晚并放弃。
- 手动回复、手动发射或手动 CQ 会关闭自动操作员；自动回复只在自动操作员开启且 QSO 空闲时运行。
- FT4 使用 7.5 秒时隙，界面时间、ADIF 记录和分隔行都跟随当前协议。
- QSO 完成后写入 ADIF、更新已通联呼号/网格，并按配置触发 LoTW。

## LoTW

设置 `lotw.enabled = true`，并填写 `username`、`password`、`station_location` 和 `tqsl_path`；TQSL 中需已配置证书与台站位置。F3 中 `u` 签名并上传所选日期日志，`d` 下载确认记录；`auto_upload` / `auto_download` 在每个 QSO 后后台串行执行，避免并发写文件。上传结果必须包含 `.UPL. accepted`，下载内容必须是有效 ADIF 而非 HTML 页面。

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

脚本每个时隙批量启动一次独立的 `lua` 进程：每个候选有指令预算，整批限时 800ms，出错或超时只记录日志，该候选仍按内置分数处理。注释可直接使用 UTF-8 中文。示例见 [`config/auto_reply.lua.example`](config/auto_reply.lua.example)。

## 终端界面

- `./xtws-tui` 启动 TUI；`./xtws-tui --no-tui`（或 stdout 不是终端时）把每条解码结果按行写到 stdout，诊断信息写到 stderr。
- 最小支持 60x24；宽度小于 80 列时仪表盘退化为单栏，80–99 列为精简双栏，100 列以上显示完整的 收信/发信/通联/电台 布局。
- `NO_COLOR=1` 禁用颜色但保留布局、加粗与反显选中；不支持真彩色的终端自动降到 16/256 色。
- 选中行使用 `❯` 指针，当前发射槽标记 `← current`，布尔开关显示 `enabled`/`disabled`，空列表显示简短提示。
- 文本框输入聚焦时全局 `q` 不触发。

## 性能与基准

解码性能、灵敏度与对比报告见 [`docs/performance-zh.md`](docs/performance-zh.md)。发布前运行完整检查：

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release --example perf_probe
PROBE_TRIALS=10 PROBE_RUNTIME=10 PROBE_FT4_RUNTIME=5 ./target/release/examples/perf_probe > /tmp/perf.log
python3 scripts/perf_check.py --log /tmp/perf.log
```

CI 的 `performance` job 会自动执行相同的性能回归检查。

## 常见问题

- **顶栏显示 `RIG --`**：rigctld 未启动或地址错误，后台线程会自动重连。
- **没有声音 / 设备打不开**：将 `audio.backend` 改为 `"alsa"`，把 `aplay -l` / `arecord -l` 的设备名填入 `audio.soundcard_input` / `_output`。
- **带噪输入解不出码**：降低输入增益或换更干净的设备；程序会做轻度高通与峰值归一化，但无法恢复已经削波的音频。
- **FT4 不解码**：确认 `frequency.protocol = "FT4"`，FT4 与 FT8 解码器各自独立。
- **启动时 Lua 被禁用**：安装 Lua 5.4 并确保 `lua` 在 `PATH` 中，同时检查 `script_path` 文件存在。

## License

GPL-3.0，全文见 [LICENSE](LICENSE)。
