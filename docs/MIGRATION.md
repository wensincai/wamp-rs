# wamp-rs 迁移方案

> 将 [wamp](https://github.com/wishval/wamp)（Swift 5 / AppKit / macOS 专有，约 10 万行 / 152 个 Swift 文件）
> 改写为 Rust 跨平台项目（Windows + macOS）的完整方案、架构与执行计划。
>
> 原则：**业务逻辑逐文件对译，音频与 UI 按平台特性重建，测试先行移植。**

---

## 1. 现状分析（源项目解剖）

wamp 的代码可以清晰地切成四层，每层的跨平台难度截然不同：

| 层 | Swift 目录 | 内容 | 跨平台难度 |
|---|---|---|---|
| 纯逻辑层 | `Skinning/*.swift`（解析部分）、`CueSheet/`、`Models/`（M3U/JumpFilter/Track） | 文本解析、数据模型、搜索算法 | ★ 平移即可 |
| 音频层 | `Audio/AudioEngine.swift`（561 行） | AVAudioEngine + AVAudioUnitEQ + vDSP FFT + gapless 分段调度 | ★★★ 全部重建 |
| UI 层 | `UI/`（约 17 个视图文件，PlaylistView 44K 最大） | AppKit 视图、位图 sprite 绘制、自定义控件 | ★★★ 全部重建（但绘制本质是软件 blit，适合自绘） |
| 平台集成 | `Utils/HotKeyManager`、MediaPlayer、iTunesLibrary、托盘、文件对话框 | 媒体键、Now Playing、热键、Music 库导入 | ★★ 每平台薄后端 |

**关键判断：**
- wamp 的 UI 虽然写在 AppKit 上，但视觉输出是 275×116 的位图 sprite 直拼（`SpriteCatalog.swift`
  的坐标表逐像素移植自 Webamp）。它天然适合"自绘位图 UI"，与 AppKit/WGDI 的耦合是表面性的。
- AVAudioEngine 的 `scheduleSegment` 链式调度是 gapless CUE 播放的核心，Rust 侧需要在 cpal
  回调上自行实现预调度 —— 这是整个迁移最需要打磨的模块。
- `SpriteCatalog.swift` 的 238 行坐标表是**数据，不是代码**，可以近乎机械地翻译成 Rust 常量表。

---

## 2. 技术选型

| 领域 | 选型 | 理由 | 备选 |
|---|---|---|---|
| 语言/构建 | Rust 2021 + Cargo workspace | 目标本身 | — |
| ZIP 解包（.wsz） | `zip` crate | 成熟、支持 deflate、可逐 entry 读 | `flate2` 手写 |
| BMP 解码 | `image` crate | 支持 8 位调色板 BMP（Winamp 皮肤全部是这种），也顺带支持皮肤里的 PNG | 手写 BMP 解析器（更薄，备选） |
| 文本编码 | `encoding_rs` + `chardetng` | WHATWG 编码集（CP1251/1252/Shift-JIS/UTF-16 BOM 全覆盖）；chardetng 是 Firefox 的统计检测器，替代 Swift 侧 NSString 启发式 | `chardetng` 不可用时退化为候选链严格解码 |
| 音频解码 | `symphonia` + `ape-decoder` | MP3/FLAC/AAC(M4A)/WAV/AIFF/OGG 由 symphonia 解码，APE 由纯 Rust `ape-decoder` 解码；无系统依赖 | FFmpeg 绑定（重、依赖 C） |
| 音频输出 | `cpal` | Windows WASAPI + macOS CoreAudio，事实标准 | `rodio`（太高层，无法做分段调度） |
| FFT | `rustfft` | 纯 Rust，32-bin 频谱绰绰有余 | `realfft` |
| EQ | 手写 biquad（RBJ cookbook） | AVAudioUnitEQ 的 10 段 peaking 滤波器逐段对齐，便于对拍 | `biquad` crate |
| 窗口/事件 | `winit` | 跨平台无边框小窗、DPI、事件循环 | tao |
| 渲染 | `softbuffer`（软件帧缓冲） | 275×116 位图 UI 用 GPU 是浪费；softbuffer 直写窗口位图，像素级可控、HiDPI 缩放简单 | `wgpu`（M7 之后如需 HD 皮肤再引入；全屏示波器已用 softbuffer 实现） |
| 媒体键/系统媒体控制 | `souvlaki` | 一套 API 覆盖 macOS MPNowPlayingInfoCenter + Windows SMTC | 各平台手写（各 ~150 行） |
| 托盘 | `tray-icon` | winit 系生态配套 | — |
| 文件对话框 | `rfd` | 跨平台原生对话框 | — |
| 持久化 | `serde` + `serde_json` | 对应 StateManager 的 JSON 状态恢复 | — |
| 错误处理 | `thiserror`（库）+ `anyhow`（bin） | — | — |
| 日志 | `log` + `env_logger` | 对应 Utils/Logging.swift | `tracing` |
| 全局热键 | macOS: CGEvent tap / Windows: `RegisterHotKey` | 原项目 Carbon 热键各写一份平台代码 | `global-hotkey` crate |
| iTunes/Music 库导入 | `#[cfg(target_os = "macos")]` feature | 平台专属，Windows 侧不做（对应原项目非目标） | — |

**刻意不选：**
- Electron/Tauri/webview —— 原项目的卖点就是"no web views"。
- Flutter/Qt —— 皮肤是像素级位图拼贴，任何控件库都是负担。
- `rodio`/`libmpv`/GStreamer —— 拿不到样本级调度权，gapless CUE 与 FFT tap 都做不干净。

---

## 3. 目标架构

### 3.1 Workspace 布局

```
wamp-rs/
├── Cargo.toml                 # workspace 根
├── crates/
│   ├── wamp-cue/              # M1：CUE 解析、编码检测、虚拟轨道解析（纯逻辑，无 IO 框架依赖）
│   ├── wamp-skin/             # M2：.wsz 解包、BMP sprite、皮肤模型（依赖 zip/image/encoding_rs）
│   ├── wamp-playlist/         # M3：Track/PlaylistManager/M3U/JumpFilter/StateManager
│   ├── wamp-audio/            # M4：cpal+symphonia 引擎、EQ、FFT、gapless 调度
│   ├── wamp-ui/               # M5：winit 窗口 + softbuffer 渲染 + 皮肤驱动控件
│   └── wamp-app/              # M6：bin，装配各 crate + 平台集成（媒体键/托盘/热键/对话框）
└── .github/workflows/ci.yml   # windows-latest + macos-latest 双矩阵
```

依赖方向（自下而上，禁止反向）：

```
wamp-app → wamp-ui → wamp-playlist → wamp-cue
    │          └────→ wamp-audio ──→ wamp-playlist
    └──→ wamp-skin
```

### 3.2 线程模型

原项目：主线程 AppKit + Combine @Published + AVAudioEngine 内部线程 + 后台皮肤加载。

Rust 侧对等结构：

- **主线程**：winit 事件循环（所有窗口/输入/绘制）。
- **音频线程**：cpal 回调线程。绝不做 IO/锁，只从预填充的环形缓冲读样本；
  解码器在专用**解码线程**上向环形缓冲写入，播放到 segment 尾部前 0.5s 由解码线程
  预装下一段（对应 `chainNextSegment`/`pendingChain`）。
- **加载线程**：皮肤/M3U/CUE 的文件解析全部在 `std::thread` 池（等价原项目
  `Task.detached`），完成后经 channel 送回主线程。
- 状态广播：`wamp-playlist::PlaylistManager` 持有状态 + 版本号，UI 每帧比对版本号
  重绘（比 Combine 简单且足够——本应用重绘面积极小）。

### 3.3 Gapless CUE 播放设计（核心风险点）

原实现：`AVAudioPlayerNode.scheduleSegment` 链式排队，`pendingChain` 记录已排队的下一段。

Rust 实现要点：
1. 解码线程维护 `Vec<Segment { file, start_frame, end_frame }>` 队列（当前 + 预备段）。
2. 环形缓冲（`rtrb` 或手写 SPSC）水位低于 `sample_rate * 0.5` 时解码下一段并
   无缝拼接（symphonia 顺序 seek 到边界帧，FLAC 天然 sample-accurate）。
3. 段切换瞬间发一个原子标志，主线程据此推进播放列表索引但不重启引擎
   ——对应原项目 `trackDidFinish` 通知的 `gaplessChained == true` 语义。

### 3.4 编码检测策略（对应 CueDecoder）

```
BOM(UTF-8/UTF-16LE/BE) → 严格 UTF-8 → chardetng 统计检测
→ 命中 {Shift-JIS, CP1251, CP1252, Latin-1} 之一直接用
→ 否则按 [Shift-JIS, CP1251, CP1252] 顺序严格试解码
→ 最后兜底 CP1252 有损解码
```

测试用例与断言全部从 `WampTests/CueSheet/` 移植（fixture 原样拷贝，字节级不动的
cp1251/shift-jis/cp1252 样本保证检测器行为对拍）。

---

## 4. 模块映射表（Swift → Rust）

| Swift 文件 | 行为要点 | Rust 目标 | 里程碑 |
|---|---|---|---|
| `CueSheet.swift` | 数据模型 | `wamp-cue::model` | M1 ✅ |
| `CueDecoder.swift` | 编码检测链 | `wamp-cue::decoder` | M1 ✅ |
| `CueSheetParser.swift` | 逐行状态机、行号诊断、CRLF | `wamp-cue::parser` | M1 ✅ |
| `CueResolver.swift` | 虚拟轨道展开、basename 重试 | `wamp-cue::resolver`（时长探测抽象为 trait） | M1 ✅ |
| `FlacCueExtractor.swift` | FLAC 内嵌 CUESHEET | `wamp-cue::flac`（手写 Vorbis comment 读取） | M1.5 |
| `SkinParserUtils.swift` | zip 防炸弹解包、BMP 加载、nums_ex 级联 | `wamp-skin::archive` | M2 |
| `SpriteCatalog.swift` | 坐标表（Webamp 移植） | `wamp-skin::sprites`（常量表，机械翻译） | M2 |
| `IniParser/PlaylistStyleParser/ViscolorsParser/RegionParser/EqGraphColorsParser` | 皮肤 INI 族解析 | `wamp-skin::*` | M2 |
| `SkinParser/SkinModel/SkinManager` | 皮肤装配 | `wamp-skin::skin` | M2 |
| `Track.swift / M3UParser.swift / JumpFilter.swift` | 模型/M3U/增量搜索 | `wamp-playlist::*` | M3 |
| `PlaylistManager.swift`（21K） | 播放列表状态机 | `wamp-playlist::manager` | M3 |
| `StateManager.swift` | JSON 持久化 | `wamp-playlist::state`（serde） | M3 |
| `AudioEngine.swift`（561 行） | 引擎/EQ/FFT/gapless | `wamp-audio::engine` + `dsp` | M4 |
| `MainPlayerView/EqualizerView/PlaylistView/...` | AppKit 视图 | `wamp-ui::views`（winit+softbuffer 重写，布局几何平移） | M5 |
| `HotKeyManager.swift`、媒体键、托盘 | 平台集成 | `wamp-app::platform::{macos,windows}` | M6 |
| `AppleMusicLibrarySource/ITunesLibraryXML` | Music 库导入 | `wamp-app::platform::macos::music`（cfg 门控） | M6（仅 macOS） |

---

## 5. 里程碑计划

每个里程碑独立可验证、可合并，CI（Windows+macOS 双矩阵）全绿才进入下一个。

### M0 — 仓库与骨架（本轮完成）
- [x] GitHub 仓库 `wensincai/wamp-rs`，SSH 推送
- [x] Cargo workspace + `.gitignore` + CI 矩阵
- [x] 本迁移文档

### M1 — wamp-cue：CUE 解析（本轮完成）
- [x] `model`：CueSheet/CueFile/CueTrack + CueParseError
- [x] `decoder`：BOM → UTF-8 → chardetng → 候选链 → CP1252 兜底
- [x] `parser`：逐行状态机，含 CRLF 行号、行号诊断语义（对齐 Swift 的
      `lastTrackLine/lastFileLine` 指针逻辑）、timecode 边界（<1e6 分钟、<60 秒、<75 帧）
- [x] `resolver`：`DurationSource` trait 抽象时长探测（M4 由 symphonia 实现），
      绝对路径/Windows 路径 basename 回退
- [x] 测试：`WampTests/CueSheet/CueSheetParserTests.swift` 23 个用例全部移植 + fixture 拷贝
- [x] M1.5：`flac` 模块（内嵌 CUESHEET 提取，手写 metadata block 扫描）+ FlacCueExtractorTests 移植

验收：`cargo test -p wamp-cue` 全绿，且与 Swift 测试断言逐条对拍。

### M2 — wamp-skin：皮肤引擎（本轮完成）
- [x] zip 防炸弹解包（单 entry 32MB / 总量 96MB 上限，损坏 entry 跳过）
- [x] BMP/PNG 解码 → RGBA 缓冲（`image` crate，不再依赖 CGImage；行序统一为
      Winamp 顶向下，因此全链路无需 Y 翻转）
- [x] `SpriteCatalog` 常量表移植（60+ sprite，坐标含 clamp 边界）
- [x] pledit.txt/viscolor.txt/region.txt/eqmain 取色解析
- [x] nums_ex 级联覆盖 "numbers"
- [x] 用 `skins/base-2.91.wsz` 等 4 个真实皮肤做集成测试
  （注意：真实皮肤存在尺寸偏差，如 Blue Plasma 的 volume.bmp 为 428 高而非标准 433，
  渲染时需裁剪 —— 测试容差 ≤16px）
- 验收：解析 4 个捆绑皮肤无错误，sprite 切片尺寸与 Swift 侧一致（快照测试）

### M3 — wamp-playlist：播放列表（✅ 完成）
- [x] Track 模型、M3U/M3U8/PLS 解析（含绝对/相对路径、UTF-8/系统编码）
- [x] PlaylistManager：shuffle/repeat/auto-advance、CUE 虚拟轨道并入、gapless 链推进
- [x] JumpFilter（前缀→词边界→子串三级排序）
- [x] StateManager：JSON 持久化（serde camelCase 对齐原格式字段）
- [x] 移植对应全部 Xcode 测试
- 验收：`cargo test -p wamp-playlist` 全绿；10k 轨道 Jump 搜索 <16ms（对齐原指标）

### M4 — wamp-audio：音频引擎（✅ 完成）
- [x] cpal 输出流（WASAPI/CoreAudio），f32/i16/u16 交错样本，无设备时 headless 降级
- [x] symphonia 解码 MP3/FLAC/AAC/WAV/AIFF，实现 `DurationSource` + `MediaSource`
- [x] DSP 图：preamp → 10× peaking/shelf biquad（RBJ cookbook，对齐 Swift 频率表）→ volume/balance
- [x] rustfft 频谱（对齐 Swift：32Hz–16kHz 对数分带、Hann 窗、0.5 压缩、+4.5dB 增益、clamp 1）
- [x] **gapless 分段调度**（§3.3）：预取 + 无静音段边界 + `gaplessChained` 事件；seek/repeat-one 语义
- [x] 线性重采样（文件采样率 ≠ 设备采样率时）、单/双声道映射
- 验收：headless 渲染段边界采样连续（离线比对）、M3↔M4 trait 集成测试全绿

### M5 — wamp-ui：皮肤驱动 UI（✅ 完成）
- [x] 设备无关软渲染器 `Framebuffer`：sprite blit（透明键跳过）、整数缩放、矩形填充
- [x] 七段数字时间、位图字体 LCD、频谱条（viscolor 调色板）
- [x] 76×16 可视化区默认小波形（时域示波器），单击切换波形/频谱；双击打开全屏示波器窗口
- [x] `viewport` 组合器：main 275×116 / EQ 275×116 / Playlist 275×232 三窗，全部 sprite 坐标对齐 Webamp/Swift
- [x] winit 0.30 + softbuffer 0.4 三窗壳（desktop cfg 门控），`PanelRenderer` 抽象
- [x] 高保真 HTML 交互原型（`_prototype/`，base-2.91 真实贴图切片）
- 验收：base-2.91 皮肤渲染回归 8 项（透明键不泄漏、Double Size 2× 最近邻、三窗尺寸/滑块/选中行、逐像素 sprite 完整性）；真机窗口观感需手动确认

### M6 — wamp-app：平台壳（✅ 完成）
- [x] `AppState` 状态机：媒体键 / 托盘菜单 / 热键 → `ShellAction` → playlist + engine（设备无关、可测试）
- [x] souvlaki 0.7 媒体控制 / Now Playing 通道（SMTC / MPRIS），attach 失败时优雅降级
- [x] tray-icon 托盘图标 + rfd 文件对话框（音频/CUE/M3U/皮肤过滤器、拖放路径分类）
- [x] 全局热键绑定表（媒体键 + Ctrl+Alt 自定义键）
- [x] `wamp` 二进制入口：连接真实 cpal 设备，无设备时 headless 降级；内嵌 base-2.91 皮肤开箱即用
- [x] 音频引擎 1024 样本 PCM 环形缓冲（`waveform_data()`），供小波形与全屏示波器实时取用；Esc / 点击 / 双击退出全屏，`V` 键切换
- 验收：20 项单元测试 + 5 项端到端测试（媒体键→状态、托盘→状态、音量/位置通知、拖放路由）；两平台真机手动验收清单（媒体键、托盘、对话框、状态恢复）待执行
- 注：macOS Music 库导入延至 M7（cfg 门控）

### M7 — 打磨
- 换肤原子性、窗口状态恢复、性能剖析（目标：暂停 ≈0% CPU）
- 发布流水线：Windows MSI/zip + macOS DMG（GitHub Actions 双矩阵产物）

### 之后（可选，对应 macamp 的增量并入）
- projectM/GOOM 可视化（`cc` crate 编译 C++ + FFI）
- Media Library / Subsonic / 在线电台
- HD (.msz) 皮肤

---

## 6. 风险与对策

| 风险 | 等级 | 对策 |
|---|---|---|
| gapless 段边界爆音 | 高 | M4 先做离线渲染回归测试再接 UI；FLAC sample-accurate seek 是关键路径，MP3 侧允许首版少量妥协（Winamp 当年也妥协） |
| cpal 设备切换/采样率协商 | 中 | 引擎内部固定 44.1/48kHz 混合缓冲，重采样用 `rubato`；跟随默认设备热切换延到 M7 |
| chardetng 短文本误判 | 中 | 候选链严格解码兜底；保留与 Swift fixture 的对拍测试，误判即改链 |
| BMP 特殊位深（皮肤里偶见 24/32 位） | 低 | `image` crate 全覆盖；快照测试用真实皮肤 |
| Windows 全局热键与 IME 冲突 | 低 | 原项目无此问题（macOS），Windows 侧热键表可配置 |
| AppKit 停靠/阴影手感差异 | 低 | 几何逻辑平移，视觉细节逐项验收 |

---

## 7. 测试与 CI 策略

- **对拍测试**：所有从 `WampTests/` 移植的用例保留原始断言值（含行号、错误 reason 文本）。
- **fixture 不改动**：编码样本按字节拷贝进 `testdata/`。
- **CI 矩阵**：`windows-latest` + `macos-latest`，`cargo fmt --check`、`cargo clippy -D warnings`、`cargo test`。
- **快照测试**（M2 起）：sprite 切片 hash 与皮肤解析输出存 golden 文件。
- 音频回归（M4）：离线渲染 CUE 专辑到 wav，与预期做逐帧 RMS 对比。

---

## 8. 开发节奏

单人按里程碑推进，每个 M 结束打 tag（`m1-cue`、`m2-skin` …），main 始终可构建。
本机 Windows 开发 + CI 提供 macOS 验证；涉及音频/UI 手感的项在 mac 侧人工验收
（SSH 到 mac 机器跑 `cargo test --workspace` + 运行 app）。
