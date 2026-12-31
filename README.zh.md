# XTWS-TUI

[English](README.md) | 中文

用 Rust 编写的 FT8 终端界面工具，通过 rigctld 控制电台，使用 ALSA 或 PulseAudio 收发音频。

## 功能

- FT8 编解码，ALSA / PulseAudio 音频收发
- rigctld 控制：频率、模式、PTT，断线自动重连并恢复状态
- 通联状态机：手动回复、手动 CQ、自动 CQ
- 自动应答：对 CQ 候选按规则权重打分，超过阈值后选择最佳候选
- 记录已通联呼号、网格和 DXCC
- 三个界面：仪表盘（F1）、配置（F2）、日志（F3）
- 运行日志、ADIF 通联日志、日志过滤与导出
- 可配置配色、面板宽度和刷新间隔

## 构建

依赖：Rust（2024 edition）、`pkg-config`、ALSA 与 PulseAudio 开发库。

```bash
cargo build --release
```

## 运行

1. 启动 `rigctld`（例如 `rigctld -m <电台型号> -r <设备> -t 4532`）。
2. 复制配置模板并修改台站 / 电台设置：

```bash
cp config/config.toml.example config/config.toml
```

3. 启动程序：

```bash
cargo run --release
```

运行时读取的配置文件是 `config/config.toml`。

## 配置分组

`station`、`radio`、`frequency`、`audio`、`decode`、`tx`、`behavior`、`auto_reply`、`reporting`、`logging`、`ui`。

所有键与默认值见 `config/config.toml.example`。

## 按键

### 仪表盘（F1）

| 按键 | 作用 |
|---|---|
| Up / Down, Tab | 选择 RX 行 |
| Enter | 回复选中的台站 |
| c | 开关 CQ |
| a | 开关自动模式 |
| + / - | 按步进调谐电台 |
| s | 切换调谐步进（100 / 1000 / 5000 Hz） |
| f | 输入 kHz 频率，Enter 生效 |
| m | 切换电台模式 |
| q | 退出 |

### 配置（F2）

| 按键 | 作用 |
|---|---|
| Up / Down | 移动字段 |
| PageUp / PageDown | 切换分组 |
| Left / Right | 切换布尔值、循环选项、调整数值 |
| Enter | 编辑数值 |
| s | 校验并保存到 `config/config.toml` |
| Esc | 返回（有未保存修改时再按一次丢弃） |

### 日志（F3）

| 按键 | 作用 |
|-----|------|
| Up / Down, PageUp / PageDown | 滚动 |
| Left / Right | 切换日志文件 |
| / | 按关键字过滤 |
| t | 开关跟随 |
| p | 暂停 / 恢复刷新 |
| e | 导出过滤后的行 |
| Esc | 返回 |
