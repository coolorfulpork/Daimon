# 更新日志（CHANGELOG）

所有重要变更均按版本记录于本文件，格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/) 与语义化版本号。

---

## [v1.3.0] - 2027-01-01

### 新增
- **3D 投影浑天星轨仪（Celestial Armillary）与控制台专属动效**：在控制中心「总览」页引入纯栈内存、零每帧堆分配的三轴倾斜 3D 透视星轨仪（前/后半球遮挡穿插、10 段羽化彗尾、黄道刻度珠、迷你弯月与四芒星卫星）、48 刻反向旋转游标表圈、4 枚基点菱形指针、月蚀日冕、机械十字准星丝与动态星座连线；支持进场展开、切回总览重燃、双环交会（Syzygy）自动脉冲、点击星轨共振冲击波与 12 颗切向火花、光标磁吸 3D 云台倾斜。全部复杂动效严格隔离在 `daimon-settings.exe` 内，关闭控制中心后后台零额外占用、零光学色散折射。
- **输入效率与词库增强**：支持英文单词单次上屏前缀记忆（例如输入 `antigravity` 后再打 `antigr` 即可第一时间召回）及 2–8 字新梗/专词即时提权；新增 `=` 实时四则计算器、`rq`/`sj` 首屏日期时间快捷上屏、可选中英文自动加空格（`auto_cn_en_space`）、纯 Rust 搜狗 `.scel` 细胞词库解析导入，以及跟随系统深浅色自动切换（`follow_system_theme`）。
- **极简悬浮状态微标**：新增 `34×34 DIP` 非激活液态玻璃「中/英」悬浮微标（点击不抢焦点，与系统托盘图标严格互斥）。

### 修复
- **浮窗开启时 Shift 切换与焦点同步**：通过 TSF `OnTestKey*` 只读观察通道恢复闲置单按 `Shift` 切换中/英文模式，补齐跨窗口焦点切换状态同步并增加 `550ms` 长按保护，防止 `Shift + 点击/拖拽` 误切换。
- **候选栏打字微卡顿**：引入后台独立 `daimon-habit-save` 线程异步落盘习惯库、移除打字中途工作集清理，并启用 `D2D1_PRESENT_OPTIONS_IMMEDIATELY` 即时呈现。
- **覆盖重装强关应用弹窗与旧版残留**：Inno Setup 改为 `CloseApplications=no` 去除 Restart Manager 强关应用列表弹窗，按 SHA-256 跳过未变更的 TSF DLL，变更文件采用冲突安全热改名并配合 `MoveFileExW` 重启后延迟清理；开机自启迁至 `HKCU` 并自动清理遗留 `HKLM64`/`HKLM32` `Run`、`StartupApproved` 与旧目录残余。

### 优化
- 移除 Win11 原生 `WindowBlur` 生效时的冗余逐帧 HLSL 高斯模糊通道，降低控制台 GPU 负载。
- 同步更新 `version.json` 与 `installer/DaimonIME.iss` 至 `v1.3.0`。

### 安全与兼容性
- 零新增第三方 crate 依赖；`daimon_tsf_x64.dll`（`322.5 KB`）与 `daimon_tsf_x86.dll`（`279.5 KB`）均 `< 500 KB` 且保持精确 4 项 COM 导出、0 网络 DLL；`daimon-daemon.exe` 保持零 `winhttp.dll` 与零 `crypt32.dll`，面板关闭时常驻内存约 `9.9 MB`、空闲 CPU `0%`。

---

## [v1.2.1] - 2026-12-31

### 修复
- **5E 对战平台等桌面大厅无法打字**：从 `installer/games.toml` 移除桌面 Electron 启动器条目（`5eclient.exe`、`perfectworldarena.exe`、`faceitclient.exe`）。此前这些启动器被当作全屏游戏处理，触发 `strict_anticheat_fallback = true` 与无聊天触发键的 `GamePassThrough`，导致大厅与好友聊天无法输入中文；移除后桌面大厅直接原生输入中文，仅在进入对局后的 3D 游戏进程（如 `cs2.exe`）内启用游戏护盾。
- **游戏护盾回退优先级修正**：重构 `crates/daimon-daemon/src/game_shield.rs` 的 `select_fallback_profile` 选择逻辑，触发回退时优先切至已启用的系统中文输入法（`LANGID_ZH_CN`，如微软拼音），其次为其他已启用 TSF 输入法，最后才回退至纯键盘布局，避免误切纯英文键盘导致无法打字。
- **GitHub Actions CI 集成测试顺序**：在 `scripts/build-all.ps1` 与 `.github/workflows/ci.yml` 的 `cargo test --workspace --locked` 之前显式执行 `cargo build --bin daimon-sync --locked`，修复全新环境/CI 上缺少 `target/debug/daimon-sync.exe` 导致翻译桥接集成测试失败的问题。

### 新增
- **中文 README 与实机细节动效**：全面重写 [README.md](README.md) 为简体中文并补充居中 Hero 徽章、排版表格、快捷键速查与架构清单；新增 `docs/media/` 实机录制动效与高清细节截图（开屏唤醒、蚀月脉冲遥测、三皮肤切换、候选栏弹簧与 AI 翻译展槽、亚克力右键菜单、超长候选扩容、镜像升级弹窗）。
- **Release 自动同步更新记录**：`.github/workflows/ci.yml` 在发布 `v*` 标签时自动从 `CHANGELOG.md` 提取对应版本正文写入 GitHub Release 说明。

### 优化
- 同步 `installer/DaimonIME.iss` 兜底版本号 `#define MyAppVersion "1.2.1"`。
- 更新 `version.json` 镜像更新清单至 `v1.2.1`。

---

## [v1.2.0] - 2026-12-31

### 新增
- **高帧率蚀月脉冲常驻内存仪表盘（Eclipse Telemetry）**：重做控制中心「总览」页内存展示组件为 270° 液态玻璃圆弧刻度盘（25 刻度、`35M` 金色红线标针、发光进度弧与伴星光标），搭配 48 采样实时流动波形槽与脉冲雷达信标；仅停留在「总览」页且未开启减少动效时启用 VSync 刷新，切页或最小化立即休眠归零占用。
- **多渠道「检查更新」与国内镜像降级**：新增独立模块 `crates/daimon-sync/src/updater.rs` 与仓库级 `version.json`，按 `GitHub API → jsDelivr CDN → Fastly jsDelivr → GitHub Raw` 顺序 4 秒超时自动降级；升级弹窗展示来源徽章并提供「镜像加速下载」（`ghfast.top` / `gh-proxy.com`）；离线模式严格拦截、零网络请求。

### 优化
- **超长输入候选栏自适应扩容**：移除 `820 DIP` 写死上限，改为依据当前屏幕工作区动态扩容（最高 `84%` 屏宽、上限 `1480 DIP`），支持超长拼音强制折行、2D 丝滑光标/胶囊弹簧及横向候选自动换行，消除重叠与截断。

### 修复
- **右键亚克力玻璃菜单高光**：移除左上角生硬的斜切白色三角多边形，改为圆角裁剪下的羽化顶部雾光，三套皮肤视觉过渡更柔和自然。
- **UTF-8 BOM 兼容**：`UpdateNotice::parse_ini` 自动剥离文件头 `\u{FEFF}`，避免外部脚本写入 `update_notice.ini` 时首行字段解析失败。

### 安全与兼容性
- 网络逻辑严格隔离在一次性进程 `daimon-sync.exe` 中；`daimon-daemon.exe`、`daimon-settings.exe` 与双架构 TSF DLL 保持 **0 网络 DLL**（零 `winhttp.dll` / `crypt32.dll`）。

---

## [v1.1.0] - 2026-12-31

### 修复
- **退游戏/切副屏按键双打（`nniihhaaoo`）**：重构 `daimon-tsf` UI 线程级去重状态机，引入单调 `ACTIVE_TIP_GEN` 实例代数与 `THREAD_LAST_DOWN` 同时间戳去重，避免重复 TIP 实例或 CEF 窗口双发键码；修正 `TestKey` 保持纯只读不推进引擎状态。
- **候选页不全与分页异常**：重做词库与引擎分页策略，修复 `/f` 特殊字体模式数字键误拦截与 `www.rust.org` 域名点号误翻页问题。
- **升级弹窗多行排版**：修复多行更新说明在居中布局下被重复偏移的问题。

### 优化
- **高清应用图标与统一资源嵌入**：为全部可执行文件与 x64/x86 TSF DLL 嵌入高清 Daimon 蚀月镰刀图标（`RT_ICON` / `RT_GROUP_ICON`）。
- **三皮肤升级弹窗**：按液态玻璃规范统一更新提示框视觉层次。

### 安全与兼容性
- **误报治理与进程解耦**：将 `winhttp.dll` / `crypt32.dll` 从 `daimon-daemon.exe` 彻底剥离至 `daimon-sync.exe`；外置 `games.toml`（避免硬编码游戏进程名）；移除安装包中的强杀进程、PowerShell Bypass、`schtasks` 与 `regsvr32` 调用，改用原生 Inno Setup 注册流程。

---

## [v1.0.0] - 2026-12-30

### 新增
- **纯 Rust 零膨胀架构**：`+crt-static` 静态 CRT，零 VC++ 运行库依赖、零 WebView2/Electron，常驻 `daimon-daemon.exe` 约 `10.5 MB` 内存、空闲 CPU `0%`。
- **7 种输入方案**：全拼、小鹤双拼、自然码、微软双拼、五笔 86、日语罗马音、韩语二套，支持中英混输与轻量纠错。
- **标点面板与 10 种特殊字体**：`/` 快捷符号（`/bd`、`/fh`、`/jt`、`/sx`、`/xh`、`/xl`、`/dw`、`/bq`），`/f<文本>` 即时生成特殊 Unicode 字体，`Ctrl + .` 切换中英文标点。
- **液态玻璃控制中心与亚克力右键菜单**：内置「绯黑血月」「幽紫暗夜」「象牙圣月」三套皮肤、中英双语界面、DWM 真实毛玻璃模糊、Windows 11 亚克力托盘菜单与本地习惯学习。
- **游戏护盾与离线词库同步**：支持独占全屏与 300ms 握手超时安全回退、零 DLL 注入；`daimon-sync.exe` 后台按需同步词库并原子切换 `active.ddict`。
- **BYOK AI 翻译槽位**：兼容 OpenAI 协议预设、256 条 LRU 缓存与 DPAPI 加密存储 API Key（`Tab` / `Shift+Tab` 触发，不抢占前排本地候选）。
- **Inno Setup 一键安装包**：自动注册 x64 + x86 双架构 TSF DLL，提供便携包与 `SHA256SUMS.txt` 校验文件。
