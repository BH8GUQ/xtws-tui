# XTWS-TUI

[English](README.md) | 中文

终端里的 FT8 / FT4 收发工具：通过 rigctld 控制电台，使用 PulseAudio 或 ALSA 收发音频，内置全键盘 TUI、Lua 自动应答、LoTW 与 ADIF 日志，并支持无 TUI 的完整挂机模式。

![XTWS-TUI 仪表盘与 FT8 通联界面](images/screenshot.jpg)

## 功能

- FT8 / FT4 编解码，支持 `speed`、`balanced`、`accuracy` 三档解码优先级
- 活动 QSO 自动把本台与对方呼号/网格作为 AP 提示交给解码器
- 支持 `/P`、`/QRP`、`/M`、`KH0/JA1ABC` 等便携/移动呼号解析与日志
- rigctld 控制频率、模式和 PTT，断线自动重连
- PulseAudio / ALSA 音频输入输出，采集设备断开后自动重连
- 全键盘 TUI：收信、发送槽、电台、通联状态与日志浏览
- 自动操作员 / 自动 CQ；是否回复、回复谁由 Lua 脚本决定
- 自动写入 ADIF、已通联呼号 / 网格，按配置上传 / 下载 LoTW
- `--headless` 完整挂机守护模式：无 TUI 运行 QSO 状态机、Lua 应答与日志
- 诊断工具：`--check`、`--debug-script`、`--test-script`、`--wav`

## 安装

需要：

- Rust ≥ 1.85（2024 edition）
- `pkg-config`、ALSA / PulseAudio 开发库
- Hamlib 的 `rigctld`
- 可选：`lua` 5.4（自动应答脚本）、`tqsl` + `curl`（LoTW）

```bash
sudo apt install build-essential pkg-config libasound2-dev libpulse-dev hamlib lua5.4
cargo build --release
```

## 快速开始

```bash
cp config/config.toml.example config/config.toml
$EDITOR config/config.toml          # 填写 station.callsign 和 station.grid
./target/release/xtws-tui --check   # 可选：检查配置、电台、音频与 Lua
rigctld -m 3073 -r /dev/ttyUSB0 -t 4532 &
./target/release/xtws-tui
```

配置文件按以下顺序查找：环境变量 `XTWS_CONFIG` 指定的路径、当前目录的 `config/config.toml`、可执行文件旁的 `config/config.toml`。

## 命令行选项

| 选项 | 说明 |
|---|---|
| 无参数 | 启动 TUI |
| `--no-tui` | 仅将解码结果输出到 stdout，状态与告警输出到 stderr |
| `--headless` | 完整自动通联挂机模式，无 TUI |
| `--wav <file>` | 离线解码 12 kHz 16-bit PCM WAV 并输出结果 |
| `--check` | 自检配置、rigctld、音频设备、日志目录与 Lua 语法，不发射 |
| `--debug-script` | Lua 脚本报错时输出错误行与完整堆栈 |
| `--test-script <candidate.json>` | 离线调用脚本并打印 `script_score`，不连接电台或发射 |

同一主机只允许一个实例运行（锁文件 `/tmp/xtws-tui.lock`，异常退出后会自动清理失效锁）。

## 按键

| 按键 | 功能 |
|---|---|
| `F1` / `F2` / `F3` | 仪表盘 / 设置 / 日志 |
| `Tab` | 切换收信、发信、电台、通联面板 |
| 方向键 | 移动选择；收信区自动跳过时间分隔行 |
| `Enter` | 回复选中的收信行，或发送选中的发送槽 |
| `c` / `a` / `k` / `o` | CQ / 开关自动操作员 / 开关自动 CQ / 切换发射时隙奇偶 |
| `+` / `-` / `s` | 调谐 / 调整步进 |
| `f` / `m` / `t` | 输入频率（MHz） / 切换电台模式 / 切换允许发射 |
| `PgUp` / `PgDn` | 调整发射功率 |
| `q` | 退出 |
| `Esc` / `Ctrl+C` | 清空输入 / 恢复终端并退出 |

设置页的修改立即写入 `config/config.toml`；电台与音频设置重启后生效。

## 配置

完整配置与注释见 [`config/config.toml.example`](config/config.toml.example)。

### station / radio

| 配置项 | 说明 |
|---|---|
| `station.callsign` / `station.grid` | 本台呼号与 Maidenhead 网格 |
| `station.iaru_region` | IARU 分区（1–3） |
| `radio.rig` | 电台名称或 Hamlib 编号 |
| `radio.network_host` / `radio.network_port` | rigctld 地址，默认 `127.0.0.1:4532` |
| `radio.ptt_method` | PTT 方式：`CAT` 或 `VOX` |
| `radio.mode` | 电台数据模式，默认 `Data/Pkt` |
| `radio.split_operation` | Split 操作方式 |
| `radio.poll_interval_ms` / `radio.reconnect_delay_ms` | 电台轮询间隔 / 重连延迟（毫秒） |
| `radio.duplex` | 是否使用双工模式 |

### frequency / audio / decode / tx

| 配置项 | 说明 |
|---|---|
| `frequency.protocol` | `FT8` 或 `FT4` |
| `frequency.dial_mhz` | 拨盘频率（MHz），默认 `14.074` |
| `frequency.working` | 常用工作频率列表（频率、模式、说明） |
| `audio.backend` | `auto`、`pulse` 或 `alsa` |
| `audio.soundcard_input` / `audio.soundcard_output` | 声卡设备名，留空使用系统默认；`--check` 中显示可用数量 |
| `decode.low_freq_hz` / `decode.high_freq_hz` | 解码音频范围（Hz） |
| `decode.priority` | 解码优先级：`speed`、`balanced`、`accuracy`（默认） |
| `tx.sample_rate` | 发射采样率，默认 `12000` |
| `tx.tx_offset_hz` | 发射音频偏移（Hz），默认 `1500.0` |
| `tx.amplitude` / `tx.power_percent` | 发射幅度 / 默认功率百分比（0–100） |
| `tx.ft8_start_delay_seconds` / `tx.ft4_start_delay_seconds` | 时隙开始后的发射延迟（秒） |

### behavior / auto_reply

| 配置项 | 说明 |
|---|---|
| `behavior.auto_operator` | 启动时开启自动操作员 |
| `behavior.auto_cq` | 空闲时自动发起 CQ |
| `behavior.cq_slot` | CQ 发射时隙奇偶：`0` 偶数、`1` 奇数 |
| `behavior.max_retries` | 单个 QSO 最大重试次数 |
| `behavior.idle_slots_before_cq` | 空闲多少个时隙后开始自动 CQ，`0` 关闭 |
| `behavior.auto_cq_attempts` | 每轮 CQ 的最大重复次数 |
| `auto_reply.script_enabled` | 启用 Lua 自动应答 |
| `auto_reply.script_path` | Lua 脚本路径，例如 `config/auto_reply.lua` |

### reporting / logging / ui / lotw / test

| 配置项 | 说明 |
|---|---|
| `reporting.worked_calls_path` / `reporting.worked_grids_path` | 已通联呼号 / 网格记录文件 |
| `logging.run_log_dir` / `logging.run_keep_days` / `logging.run_memory_lines` | 运行日志目录、保留天数、内存行数（挂机模式下还包括 `daemon.jsonl` / `daemon.status`） |
| `logging.adif_log_dir` / `logging.adif_keep_days` | ADIF 日志目录与保留天数 |
| `ui.refresh_ms` | 界面刷新间隔（毫秒） |
| `ui.left_percent` | 收信面板宽度百分比（52–80） |
| `ui.show_rx` / `show_tx` / `show_evt` / `hide_worked` | 面板显示、事件区与已通联呼叫隐藏开关 |
| `ui.color_new_call` / `color_new_grid` / `color_new_dxcc` / `color_working` / `color_worked` / `color_rx_to_me` | 语义配色，支持颜色名或 `#RRGGBB` |
| `ui.language` | `en` 或 `zh` |
| `lotw.enabled` / `username` / `password` / `station_location` / `tqsl_path` | LoTW 开关与 TQSL 配置 |
| `lotw.auto_upload` / `lotw.auto_download` | 每个 QSO 后自动上传 / 启动时下载确认记录 |
| `test.manual_tx` | 测试用自动发送文本（呼号 网格 文本） |

## 自动应答 Lua 脚本

自动应答完全由 Lua 脚本决定，不再使用配置文件里的分数阈值或内置评分规则：

- `score(candidate, context)` 返回有限正数：接受该候选，分数最高者胜出
- 返回 `0` 或负数：拒绝该候选
- 没有启用脚本时不会自动回复
- 脚本出错或超时会记录错误并跳过该候选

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

可用字段：

- `candidate`：`call`、`grid`、`snr`
- `context`：`my_call`、`my_grid`、`protocol`、`snr`、`distance_km`、`dxcc`、`is_new_call`、`is_new_grid`、`is_new_dxcc`、`worked_before`

示例见 [`config/auto_reply.lua.example`](config/auto_reply.lua.example)。调试脚本：

```bash
./target/release/xtws-tui --test-script candidate.json
./target/release/xtws-tui --debug-script --test-script candidate.json
```

`candidate.json` 示例：

```json
{"candidate":{"call":"JA1ABC","grid":"PM95","snr":-5},
 "context":{"my_call":"BH8GUQ","my_grid":"OM89","protocol":"FT8","is_new_grid":true}}
```

## 挂机与健壮性

- `--headless` 运行完整 QSO 状态机、Lua 应答、ADIF 与 LoTW，无 TUI；stdout 输出解码行，stderr 输出状态；收到 `SIGINT` / `SIGTERM` 正常关闭。
- 挂机事件写入 `logging.run_log_dir/daemon.jsonl`，每个时隙更新 `daemon.status` 心跳文件（`ts`、`slot`、`decodes`、`qso`、`pid`）。
- 音频设备断开后自动重连，最多重试 5 次并逐步延长间隔，状态写入 stderr。
- `--no-tui` 与 `--headless` 下监控 DT：连续 3 个时隙平均 `|DT| > 0.5s` 输出 stderr 告警；`--headless` 下解码 DT 超过 ±1s 会禁止发射。
- 同一主机单实例锁，避免两个进程同时控制电台和音频。
- rigctld 断开后自动重连并重新同步状态。

## systemd 服务

仓库提供 [`contrib/xtws-tui.service`](contrib/xtws-tui.service)，以 `--headless` 运行挂机守护进程。示例安装步骤：

```bash
sudo useradd --system --no-create-home --shell /usr/sbin/nologin xtws
sudo usermod -aG audio,dialout xtws
sudo install -Dm755 target/release/xtws-tui /usr/local/bin/xtws-tui
sudo install -Dm644 config/config.toml /etc/xtws-tui/config.toml
# 编辑 /etc/xtws-tui/config.toml：audio.backend = "alsa"、填写声卡设备名，
# 日志与已通联文件建议使用绝对路径 /var/lib/xtws-tui/logs/...
sudo install -Dm644 contrib/xtws-tui.service /etc/systemd/system/xtws-tui.service
sudo systemctl daemon-reload
sudo systemctl enable --now xtws-tui
journalctl -u xtws-tui -f
```

服务以 `xtws` 用户运行，`XTWS_CONFIG=/etc/xtws-tui/config.toml`，工作目录与可写目录为 `/var/lib/xtws-tui`。rigctld 需作为独立服务另行启动；停止服务使用 `sudo systemctl stop xtws-tui`。

## LoTW

设置 `lotw.enabled = true`，填写 `username`、`password`、`station_location` 和 `tqsl_path`，并在 TQSL 中配置证书和台站位置。F3 中按 `u` 上传当天日志，按 `d` 下载确认记录；也可配置 `auto_upload` / `auto_download` 自动执行。

## 性能

- FT8 解码（i5-13500H，release 构建，合成 12 kHz 信号）：accuracy 档单信号约 101 ms、5 信号约 424 ms；speed 档单信号约 23 ms、5 信号约 41 ms；峰值内存约 27 MiB。
- FT8 50% 解码灵敏度 -21 dB（2500 Hz 噪声带宽），FT4 -18 dB；WSJT-X 官方 AWGN 无 AP 阈值分别为 -20.8 dB 和 -17.5 dB，处于同一水平。
- 对比 WSJT-X jt9（真实忙频文件约 1.182 s）：XTWS-TUI 单信号约快 11.7 倍，5 信号约快 2.8 倍。
- CI 的 performance job 构建完整 release 二进制，通过 `perf/e2e.py` 黑盒运行 `--wav` 测试实际耗时、CPU、内存与解码条数。

## 开发与测试

```bash
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo build --release
```

## 常见问题

- **顶栏显示 `RIG --`**：rigctld 未启动或地址错误；程序会自动重连。
- **无声或设备打不开**：将 `audio.backend` 设为 `"alsa"`，并填入 `aplay -l` / `arecord -l` 的设备名；再用 `--check` 验证。
- **带噪输入解不出码**：降低输入增益或更换更干净的设备。
- **自动应答不生效**：确认 `auto_reply.script_enabled = true`、`script_path` 存在且系统已安装 Lua 5.4；用 `--test-script` 检查脚本返回值，用 `--debug-script` 查看报错行和堆栈。
- **启动提示已有实例**：检查是否有另一个 `xtws-tui` 正在运行；锁文件位于 `/tmp/xtws-tui.lock`。
- **挂机没有心跳**：确认 `logging.run_log_dir` 可写，且至少经过一个完整时隙；可用 `--check` 检查目录。

## License

GPL-3.0，全文见 [LICENSE](LICENSE)。
