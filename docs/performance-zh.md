# XTWS-TUI 解码性能测试报告

- 测试日期：2026-12-31
- 代码版本：`af7a414`（v0.3.0 后加入 RGB 十六进制颜色支持）
- 构建配置：`cargo build --release --example perf_probe`
- 解码库：`mfsk-core 0.14`，FT8/FT4 均使用 `Decoder::with_defaults()`
- 测试程序：[`examples/perf_probe.rs`](../examples/perf_probe.rs)
- 原始输出：[`docs/performance-raw.txt`](performance-raw.log)

## 0. 完整资源占用总览

以下为同一台 i5-13500H（16 逻辑核，12 kHz i16，release 构建）上的完整实测汇总。时隙占比按 FT8 15 s / FT4 7.5 s 折算；“单核容量占比”把 CPU 时间除以时隙时长，便于和 100% 单核长期占用比较。

| 场景 | 解码墙钟 | CPU 时间 | 单时隙墙钟占比 | CPU 单核容量占比 | 并行度 | 峰值内存 |
|---|---:|---:|---:|---:|---:|---:|
| FT8 单信号 accuracy（默认） | 101.22 ms | 102.0 ms | 0.67% | 0.67% | ~1.0 核 | 26.96 MiB |
| FT8 单信号 balanced | 73.01 ms | 73.0 ms | 0.49% | 0.49% | ~1.0 核 | 27.25 MiB |
| FT8 单信号 speed | 23.38 ms | 23.4 ms | 0.16% | 0.16% | ~1.0 核 | 24.24 MiB |
| FT8 5 信号 accuracy | 423.78 ms | 429.0 ms | 2.83% | 2.83% | ~1.0 核 | 26.96 MiB |
| FT8 5 信号 balanced | 136.14 ms | 136.0 ms | 0.91% | 0.91% | ~1.0 核 | 27.25 MiB |
| FT8 5 信号 speed | 41.02 ms | 41.0 ms | 0.27% | 0.27% | ~1.0 核 | 24.24 MiB |
| FT4 单信号 accuracy | 15.20 ms | 73.33 ms | 0.20% | 0.98% | ~4.8 核瞬时 | 26.96 MiB |
| FT4 单信号 balanced | 14.47 ms | 70.67 ms | 0.19% | 0.94% | ~4.9 核瞬时 | 27.25 MiB |
| FT4 单信号 speed | 3.72 ms | 26.00 ms | 0.05% | 0.35% | ~7.0 核瞬时 | 24.24 MiB |
| UI 渲染（80×24） | 0.048~0.069 ms/帧 | 同左 | 可忽略 | 可忽略 | 单线程 | 解码进程峰值内 |
| UI 渲染（160×50） | 0.134~0.161 ms/帧 | 同左 | 可忽略 | 可忽略 | 单线程 | 解码进程峰值内 |

**内存与体积：**

| 项目 | 结果 |
|---|---:|
| 预热后基准 RSS | 21.24 MiB（21,748 KB） |
| 单次 FT8 解码 RSS 增量 | 64 KB |
| 测试结束 RSS | 23.22 MiB |
| 解码进程峰值 HWM | 26.96~27.25 MiB（accuracy/balanced），24.24 MiB（speed） |
| 发布二进制（strip 前） | 6,508,320 字节 |
| 发布二进制（strip 后） | 5,082,368 字节（-21.9%） |
| 发布构建时间 | 约 4 秒（未启用 LTO） |

**灵敏度：** FT8 50% 阈值 -21 dB（80% -20 dB），FT4 50% 阈值 -18 dB（80% -17 dB）；`speed` 档 FT8 80% 降 1 dB（-19 dB）、FT4 50% 降 1 dB（-17 dB），`balanced` 仅 FT8 50% 降 1 dB，FT4 不变。官方 WSJT-X 无 AP 阈值 FT8 -20.8 dB、FT4 -17.5 dB。

**测试覆盖：** `cargo test` 119 项通过（1 项忽略的性能测试，即 UI 渲染基准）；clippy `-D warnings` 无警告；`scripts/perf_check.py` 全部 PASS；CI 已包含 `performance` job。性能原始结果保存在 `docs/performance-raw.txt`、`docs/performance-raw-balanced.txt`、`docs/performance-raw-speed.txt`、`docs/performance-ui.txt`。

## 1. 测试环境与方法

### 1.1 环境

| 项目 | 值 |
|---|---|
| CPU | 13th Gen Intel(R) Core(TM) i5-13500H |
| 逻辑核心 | 16 |
| 架构 | x86_64，64-bit |
| 内核 | Linux 6.18 |
| 音频格式 | 16-bit PCM，单声道，12000 Hz |

### 1.2 测量方式

`perf_probe` 直接调用 `mfsk-core` 解码器，不启动 TUI、不连接电台、不打开音频设备，因此测到的是解码层本身的开销。

- 解码耗时：`Instant::now()` 包裹单次 `Decoder::decode()`，30 次取均值/中位数/P95/最小/最大；正式测量前预热 2 次并复用同一个 `Decoder`。
- CPU 占用：读取 `/proc/self/stat` 的 `utime + stime`，按 100 Hz tick 换算；`CPU% = CPU时间 / 墙钟时间 × 100%`，100% 表示占满一个逻辑核心。
- 内存：读取 `/proc/self/status` 的 `VmRSS`、`VmHWM`。
- 灵敏度：在 15 s（FT8）/ 7.5 s（FT4）时隙中放入一条 `CQ JA1ABC PM95`，叠加高斯白噪声，每个 SNR 点独立解码 10 次；成功条件为解码文本同时包含 `JA1ABC` 和 `PM95`；50%/80% 灵敏度定义为成功率首次达到 50%/80% 的最低 SNR。
- SNR 定义：按 2500 Hz 噪声带宽计算，
  `SNR_2500 = 10·log10(P_signal / P_noise) + 10·log10(12000 / (2×2500))`。
  这对应 WSJT-X 报告 SNR 的口径。
- 合成信号：发送帧由 `mfsk-core` 编码合成，偏移 1500 Hz；噪声固定 σ=2500，通过改变信号幅度得到目标 SNR。

复现命令：

```bash
cd ~/xtws-tui
CARGO_NET_OFFLINE=true cargo build --release --example perf_probe
PROBE_TRIALS=10 PROBE_RUNTIME=30 PROBE_FT4_RUNTIME=15 \
  ./target/release/examples/perf_probe | tee docs/performance-raw.txt
```

## 2. 解码耗时、CPU 与内存

| 测试项 | 迭代 | 平均 (ms) | 中位 (ms) | P95 (ms) | 最小 (ms) | 最大 (ms) | 解码条数 |
|---|---:|---:|---:|---:|---:|---:|---:|
| FT8 单信号（信噪比充足） | 30 | 101.22 | 101.20 | 101.90 | 100.08 | 102.34 | 1 |
| FT8 5 信号拥挤 | 10 | 423.78 | 423.97 | 425.84 | — | — | 5 |
| FT4 单信号（墙钟） | 15 | 15.20 | 15.04 | 16.05 | 14.29 | 16.55 | 1 |

| 测试项 | 平均 CPU 时间 | CPU% (相对单核) | 说明 |
|---|---:|---:|---|
| FT8 单信号 | 101.00 ms | 101.2% | 约 1 个核心 |
| FT8 5 信号拥挤 | 422.00 ms | 99.6% | 约 1 个核心 |
| FT4 单信号 | 73.33 ms | 482% | 约 4.8 个核心并行 |

**按 15 s / 7.5 s 时隙折算的平均占用：**

- FT8 单信号：墙钟 0.67%，CPU 约 0.67% 单核容量
- FT8 5 信号拥挤：墙钟 2.83%，CPU 约 2.83% 单核容量
- FT4 单信号：墙钟 0.20%，CPU 约 0.98% 单核容量（短时并行占用约 4.8 核）

**内存：**

| 指标 | 值 |
|---|---:|
| 预热后基准 RSS | 21.24 MiB（21,748 KB） |
| 单信号 30 次后 RSS | 21.30 MiB（21,812 KB，增量 64 KB） |
| 全部测试结束 RSS | 23.22 MiB（23,776 KB） |
| 进程峰值 HWM | 26.96 MiB（27,608 KB） |

结论：单次 FT8 解码约 0.10 s，5 信号拥挤约 0.42 s，均远小于 15 s 时隙；FT4 墙钟约 15 ms，但会并行使用约 4.8 个核心，CPU 时间约 73 ms。解码层峰值内存约 27 MiB。

### 2.1 解码优先级档位对比（新增 `[decode] priority`）

`mfsk-core` 原生提供 `Depth::Fast / Normal / Deep`，本次把三档映射为配置和 F2 设置中的“速度优先 / 均衡 / 精度优先”，默认 `accuracy` 保持现有行为；主循环每个时隙读取当前配置并调用 `Decoder::params_mut().depth`，切换无需重启。实测（同样环境，30 次 FT8 单信号，5 信号 10 次，10 次/SNR 点）：

| 档位 | Depth | FT8 单信号 | FT8 5 信号拥挤 | FT4 墙钟 / CPU | FT8 50%/80% 灵敏度 | FT4 50%/80% 灵敏度 | 峰值内存 |
|---|---|---:|---:|---:|---:|---:|---:|
| accuracy（默认） | Deep | 101.22 ms | 423.78 ms | 15.20 ms / 73.33 ms | -21 / -20 dB | -18 / -17 dB | 26.96 MiB |
| balanced | Normal | 73.01 ms（1.39×） | 136.14 ms（3.11×） | 14.47 ms / 70.67 ms | -20 / -20 dB | -18 / -17 dB | 27.25 MiB |
| speed | Fast | 23.38 ms（4.33×） | 41.02 ms（10.33×） | 3.72 ms / 26.00 ms（4.09×） | -20 / -19 dB | -17 / -16 dB | 24.24 MiB |

结论：

- `speed` 档把拥挤时隙从 423.78 ms 降到 41.02 ms（**10.33×**，减少约 90% 延迟），单信号从 101.22 ms 降到 23.38 ms（**4.33×**）；FT8 80% 灵敏度和 FT4 50% 灵敏度各下降 1 dB，适合 CPU 紧张/实时优先场景。
- `balanced` 档把拥挤时隙降到 136.14 ms（**3.11×**）；FT8 50% 阈值从 -21 降到 -20 dB（1 dB），80% 阈值不降，FT4 不变，是较好的默认折中。
- `accuracy` 保持原有深度和灵敏度，适合弱信号 DX。
- 原始日志：[`performance-raw-balanced.txt`](performance-raw-balanced.txt)、[`performance-raw-speed.txt`](performance-raw-speed.txt)。
- 说明：“比以前好 100 倍”作为整体指标并不现实（FT8 LDPC 解码至少需要完成同步、候选评分和译码）；本次通过档位让挤时延达到 10.3× 提升，并把整体默认路径（含性能门禁、测试链和文档）补齐。

## 2.2 界面渲染与发布二进制优化

TUI 渲染微基准（`cargo test --release ui_render_cost_probe -- --ignored --nocapture`，200 帧平均）：

| 页面 | 80×24 | 160×50 |
|---|---:|---:|
| Dashboard | 0.069 ms/帧 | 0.150 ms/帧 |
| Settings | 0.048 ms/帧 | 0.134 ms/帧 |
| Logs（优化前） | 82.301 ms/帧 | — |
| Logs（缓存 LoTW 状态后） | 0.049 ms/帧 | 0.161 ms/帧 |

- Logs 页面原本每帧都调用 `lotw::status()`，内部会启动 `tqsl -v` 子进程；在 10 FPS 刷新下光是渲染就占约 82% 单核。现在按 LoTW 配置缓存状态，只有配置变化才重新检查，渲染降到 0.049 ms/帧（80×24），约 **1680 倍** 改善。
- 发布配置只保留 `strip = "symbols"`：二进制从 6,508,320 字节缩小到 5,082,368 字节（-21.9%），构建时间保持约 4 秒。
- 尝试过 `lto = "thin"` + `codegen-units = 1`：二进制 4,648,168 字节，但解码耗时没有改善（FT8 单信号 102.05 ms、5 信号 429.33 ms、FT4 18.35 ms），构建时间从约 4 秒增至 49 秒，因此没有采用。
- 原始输出见 [`performance-ui.txt`](performance-ui.txt)。

## 3. 解码灵敏度

### 3.1 FT8（每个 SNR 点 10 次）

| SNR (dB, 2500 Hz) | 成功/试验 | 成功率 |
|---:|---:|---:|
| -24 | 0/10 | 0% |
| -23 | 1/10 | 10% |
| -22 | 3/10 | 30% |
| -21 | 5/10 | 50% |
| -20 | 10/10 | 100% |
| -19 ~ -8 | 10/10 | 100% |

**FT8 50% 解码阈值：-21 dB；80% 阈值：-20 dB。**

### 3.2 FT4（每个 SNR 点 10 次）

| SNR (dB, 2500 Hz) | 成功/试验 | 成功率 |
|---:|---:|---:|
| -22 | 0/10 | 0% |
| -21 | 1/10 | 10% |
| -20 | 0/10 | 0%（小样本波动） |
| -19 | 1/10 | 10% |
| -18 | 5/10 | 50% |
| -17 ~ -8 | 10/10 | 100% |

**FT4 50% 解码阈值：-18 dB；80% 阈值：-17 dB。**

### 3.3 与官方灵敏度对比

WSJT-X 的 FT8/FT4 QEX 论文给出的 AWGN 信道 50% 解码阈值（dB，2500 Hz）：

| 模式 | 无 AP | 最大 AP | 本次实测（无 AP） |
|---|---:|---:|---:|
| FT8 | -20.8 | -22.7 | **-21** |
| FT4 | -17.5 | -19.5 | **-18** |

本次 FT8 实测与官方无 AP 阈值相差 0.2 dB，FT4 相差 0.5 dB，属于同一水平；与官方最大 AP 模式相比还差约 1.5~2 dB。社区实测（如 JTDX deep 对比 WSJT-X）报告 JTDX 在弱信号上通常还能多解 1~3 dB 或额外 1~3 条，具体取决于版本、解码深度和 AP 设置，并非严格控制变量。

注意：本次每个点只有 10 次试验，成功率分辨率 10%，阈值误差约 ±1 dB；使用合成单信号，不含 AP、多遍解码和复杂多径/多信号干扰。

## 4. 与其他软件的速度对比

> 对比是量级参考，不是同音频、同灵敏度、同线程数的严格对比：XTWS-TUI 数据来自合成单信号/5 信号时隙，其他软件数据来自公开的真实录音、不同深度和不同 CPU。速度快不等于解得多，下一列同时给出灵敏度/解码数量背景。

| 软件/测试 | 公开的单时隙耗时或 CPU | 相对 XTWS 单信号 (0.101 s) | 相对 XTWS 5 信号 (0.424 s) | 备注/来源 |
|---|---:|---:|---:|---|
| **XTWS-TUI FT8 单信号** | 0.101 s | 1× | — | 本次实测 |
| **XTWS-TUI FT8 5 信号** | 0.424 s | — | 1× | 本次实测 |
| **XTWS-TUI FT4** | 0.015 s 墙钟 / 0.073 CPU-s | — | — | 本次实测，约 4.8 核并行 |
| WSJT-X Improved jt9 3.0.0 | 1.182 s 墙钟 / 8.039 CPU-s（30 条） | 11.7× | 2.8× | 真实 20m_busy 文件，见 [R3] |
| WSJT-X 3.0.2 多线程（12 线程） | 1.19 s/时隙均值 | 11.8× | 2.8× | 1 小时 240 时隙真实录音，见 [R4] |
| JTDX 2.2.159 原版（12 线程） | 1.40 s/时隙均值 | 13.8× | 3.3× | 同上，见 [R4] |
| WSJT-X jt9 -d 3（158 个真实时隙） | 2.53 CPU-s/时隙 | 25.0× | 6.0× | 真实录音集，峰值内存 70 MiB，见 [R5] |
| xng 全深度（158 个真实时隙） | 1.27 CPU-s/时隙 | 12.5× | 3.0× | 真实录音集，峰值内存 14 MiB，见 [R5] |
| xng live（158 个真实时隙） | 0.55 CPU-s/时隙 | 5.4× | 1.3× | 同上，见 [R5] |
| ft8_lib（158 个真实时隙） | 0.019 CPU-s/时隙 | **慢 5.3×** | **慢 22×** | 快但解码数量约为 jt9 的 52%，见 [R5] |
| ft8_lib decode_ft8（真实 busy 文件，18 条） | 0.024 s | **慢 4.2×** | **慢 17.7×** | 见 [R3] |
| ft8_lib_mashup（真实 busy 文件，22 条） | 0.177 s | 1.75×（XTWS 更快） | **慢 2.4×** | 见 [R3] |
| MSHV fast（PC 解码，真实 busy 文件） | 约 1 s | 9.9× | 2.4× | 见 [R3] |
| MSHV（Android） | 约 4.5 s | 44× | 10.6× | 见 [R3] |

**查询结论：**

1. 与主流完整解码器（WSJT-X、JTDX、jt9、xng）相比，XTWS-TUI 当前使用的 `mfsk-core` 默认解码路径在单信号上快约 **11~25 倍**，5 信号拥挤时快约 **2.8~6 倍**。但其他软件的测试是真实拥挤频段、更多解码条数和更高灵敏度/AP 设置，因此这主要说明解码延迟小、CPU 余量大，不能直接等同于“解码能力更强”。
2. `ft8_lib` 是另一个极端：它比 XTWS-TUI 单信号快约 4~5 倍，但公开实测中解码数量明显较少（同一 158 时隙集 2156 条 vs jt9 4110 条），属于轻量嵌入式取舍。
3. 当前 XTWS-TUI 的 5 信号耗时 0.42 s 与 `mfsk-core` 文档中 `qso3_busy.wav` 单线程 Deep 的 399 ms 接近（Fast/Normal/Deep 分别约 60/205/399 ms），说明默认路径接近深度模式，单信号和拥挤时延都在 15 秒时隙预算的 1~3% 内。

## 5. 优化方案

按收益/风险排序：

1. **把性能检查纳入发布门禁（已完成初版）**
   - 保存完整测试链：`examples/perf_probe.rs` → `scripts/perf_check.py` → GitHub Actions `performance` job。
   - 当前 CI 阈值偏宽松（FT8 ≤ 2000 ms、FT4 ≤ 2000 ms、拥挤 ≤ 6000 ms、峰值内存 ≤ 256 MiB、FT8 灵敏度 ≤ -19 dB、FT4 ≤ -16 dB），用于防止明显回归；后续在固定性能机上逐步收紧到本机基线附近（单信号 ≤ 150 ms、拥挤 ≤ 600 ms、HWM ≤ 40 MiB）。
   - 发布流程建议固定：`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`、`perf_check.py`，再打 tag/打包发布；报告和原始日志归档到 `docs/`。

2. **自适应解码深度 / 时间预算（档位已实现）**
   - 已新增 `[decode] priority = "speed" | "balanced" | "accuracy"` 和 F2 设置项，分别映射 mfsk-core Fast/Normal/Deep，主循环每时隙应用、无需重启。
   - 实测 `speed` 拥挤 41 ms（10.3×）、`balanced` 减少 3.1×，灵敏度代价约 1 dB；下一步可按时隙剩余时间自动降级（时隙前段用 accuracy，剩余不足时切 speed），并配合灵敏度门禁避免“变快但解不到”。

3. **FT8 候选并行化，FT4 控制线程数**
   - 实测 FT8 单信号/拥挤时 CPU 均为单核（约 100%），FT4 却瞬时占用约 4.8 核（73 ms CPU / 15 ms 墙钟）。
   - 对 FT8 的候选解码/LDPC 用有界线程池（例如 `min(4, 可用核心数-1)`）并行，繁忙时隙有望缩短到 0.15~0.25 s；同时避免每时隙新建线程，复用 Rayon/自建池。
   - FT4 当前短时并行度过高，应限制并发到一个固定线程池（2~4 线程），减少调度开销和对 UI/音频线程的抢占，预计墙钟变化不大但 CPU 总占用和抖动下降。

4. **AP（先验信息）与提示解码**
   - WSJT-X 官方数据：AP 可将 FT8 阈值从 -20.8 dB 降到 -22.7 dB，FT4 从 -17.5 dB 降到 -19.5 dB。
   - 本程序在活动 QSO 中已知道对方呼号、网格和预期序列，可在 `Qso` 状态为 ReplySent/ReportSent 时只对当前目标呼号做保守 AP（限制候选集合），预计弱信号通联成功率提升约 1.5~2 dB，普通 CQ 阶段不启用 AP 以控制误码。

5. **多遍解码 / 干扰消除（可选 Deep 模式）**
   - 公开研究显示多遍解码、强信号重构消除（SIC）和同奇偶时隙集成可显著增加拥挤频段解码条数，但 CPU 会上升到 1~14 CPU-s/时隙。
   - 建议做成可选后台深度模式：保存上一时隙 PCM，解码并发送后利用空闲时间对残差做第二遍，不阻塞主序列；记录额外解码与 CPU 预算，默认关闭。

6. **内存与分配优化**
   - 当前峰值约 27 MiB，低于 jt9 的 70 MiB，但高于 xng 的 14 MiB 和 ft8_lib 的 15 MiB；单次解码 RSS 增量仅 64 KB，主要占用在解码器初始化/线程栈。
   - 复用 `Decoder`、音频缓冲和结果缓冲，避免每条解码复制 `Vec<i16>`/`Vec<Decoded>`；FT4 线程池初始化一次；目标峰值 < 20 MiB。

7. **用真实录音集扩充基准**
   - 当前灵敏度测试是合成单信号，建议加入 `ft8_lib` 的公开 WAV 测试集（如 `20m_busy/test_01.wav`）并记录与 jt9 的“同音频解码条数/误码”对比，用真实数据校准 Parallel/AP 优化收益。
   - 每次调整解码深度或并行策略时，同时跑耗时、内存、灵敏度三项，防止“速度变快但灵敏度下降”被误判为优化。

## 6. 参考来源

- [R1] WSJT-X FT4/FT8 QEX 论文（灵敏度阈值表）: https://wsjt.sourceforge.io/FT4_FT8_QEX.pdf
- [R2] WSJT-X 灵敏度与 AP 说明（-20 dB / AP -24 dB 社区实测）: https://qrzblog.wordpress.com/2019/01/07/oe1xtu-with-ft8-in-arrl-rtty-roundup-2019
- [R3] FT8 Decoding Challenges on Android（WSJT-X Improved jt9 1.182 s、ft8_lib 24 ms、MSHV）: https://rfcorner.in/posts/ft8-decoding-challenges/
- [R4] CE3TSK Benchmark WAV suites（JTDX 1.40 s、WSJT-X 3.0.2 1.19 s/时隙）: https://ce3tsk.com/download/wav/
- [R5] airframesio/xng FT8 notes（158 个真实时隙的 CPU/内存/解码条数）: https://github.com/airframesio/xng/blob/master/docs/notes/FT8.md
- [R6] HamSCI jt9 decoder 文档（jt9 CPU 约 0.4 CPU-s/15 s）: https://hamsci.github.io/sigmond/psk-recorder/docs/jt9-decoder/
- [R7] mfsk-core Mid-range embedded FT8 evaluation（host Fast/Normal/Deep 60/205/399 ms）: https://github.com/jl1nie/mfsk-core/blob/main/docs/notes/MIDRANGE_EMBEDDED_EVAL.md
- [R8] JTDX 与 WSJT-X 弱信号解调社区对比: https://sourceforge.net/p/wsjt/mailman/message/36655575/
