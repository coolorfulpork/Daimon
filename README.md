<div align="center">

<img src="docs/media/logo.png" width="112" alt="Daimon IME Logo" />

# Daimon IME

**纯 Rust 打造 · 超低占用 · 液态玻璃质感 · 游戏兼容的 Windows 输入法**

[![Release](https://img.shields.io/github/v/release/coolorfulpork/Daimon?label=Release&color=c92a3e&style=flat-square)](https://github.com/coolorfulpork/Daimon/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/coolorfulpork/Daimon/ci.yml?branch=main&label=CI&style=flat-square)](https://github.com/coolorfulpork/Daimon/actions)
[![License](https://img.shields.io/badge/License-Apache%202.0-blue?style=flat-square)](LICENSE)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011%20(x64%20%2B%20x86)-0078D4?style=flat-square)](#下载与安装-v121)
[![RAM](https://img.shields.io/badge/常驻内存-~10.5%20MB-2ea44f?style=flat-square)](#架构与零膨胀进程清单)
[![CPU](https://img.shields.io/badge/空闲%20CPU-0%25-2ea44f?style=flat-square)](#架构与零膨胀进程清单)

<p>
  <a href="#视觉与细节动效展示">动效展示</a> ·
  <a href="#下载与安装-v121">下载安装</a> ·
  <a href="#核心特性">核心特性</a> ·
  <a href="#常用快捷键速查">快捷键</a> ·
  <a href="#架构与零膨胀进程清单">架构清单</a> ·
  <a href="#从源码构建与打包">源码构建</a> ·
  <a href="CHANGELOG.md">更新日志</a>
</p>

</div>

---

> **Daimon IME** 基于纯 Rust（`windows-rs` 0.58）与原生 Windows 技术栈（TSF / Direct2D / DirectWrite / D3D11 / DirectComposition / DWM）从零构建。静态链接 CRT（`+crt-static`），**零 WebView2、零 Electron、零 VC++ 运行库依赖**，后台常驻仅约 **`10.5 MB` 内存**、空闲 **`0%` CPU**。

## 视觉与细节动效展示

> 以下全部为 Windows 实机录制画面与截图，非概念渲染图。

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/media/splash-awakening.gif" alt="Daimon 开屏唤醒动效" /><br />
      <sub><b>蚀月唤醒开屏动效</b> — DirectComposition 预乘 Alpha 圆角剪裁，零灰边</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/media/telemetry-eclipse.gif" alt="蚀月脉冲常驻内存仪表盘" /><br />
      <sub><b>蚀月脉冲遥测仪（高帧率）</b> — 270° 玻璃圆弧盘 + 48 采样实时波形，切页即休眠</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/media/themes-showcase.gif" alt="三套液态玻璃皮肤切换" /><br />
      <sub><b>三套精调液态玻璃主题</b> — 绯黑血月（默认）/ 幽紫暗夜 / 象牙圣月</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/media/candidate-motion.gif" alt="候选栏弹簧与 AI 翻译展槽" /><br />
      <sub><b>候选栏物理弹簧 & AI 翻译展槽</b> — 胶囊顺滑滑动 + 流光渐展译文栏</sub>
    </td>
  </tr>
</table>

<p align="center"><b>细节工艺展示</b></p>

<table>
  <tr>
    <td align="center" width="46%">
      <img src="docs/media/tray-glass.png" alt="Windows 11 亚克力右键菜单" /><br />
      <sub><b>Windows 11 亚克力托盘菜单</b> — 羽化顶部雾光，暗色 / 浅色皮肤即时切换</sub>
    </td>
    <td align="center" width="54%">
      <img src="docs/media/upgrade-mirror.png" alt="多源镜像升级弹窗" /><br />
      <sub><b>多渠道镜像升级弹窗</b> — 自动显示来源徽章与国内镜像加速下载入口</sub>
    </td>
  </tr>
  <tr>
    <td align="center" colspan="2">
      <img src="docs/media/candidate-long.png" alt="超长输入候选栏自适应扩容" /><br />
      <sub><b>超长输入自适应扩容排版</b> — 依据当前屏幕工作区动态扩宽（最高 84% 屏宽），多行折排零重叠零截断</sub>
    </td>
  </tr>
</table>

---

## 下载与安装（v1.2.1）

前往 [GitHub Releases](https://github.com/coolorfulpork/Daimon/releases/latest) 获取最新版本：

| 下载文件 | 说明 |
| :--- | :--- |
| **`DaimonIME-Setup-v1.2.1-x64.exe`** | **推荐的一键安装包**：双击即可安装或覆盖升级，自动注册 x64 + x86 双架构 TSF DLL、配置开机自启并启动控制中心 |
| `daimon-ime-windows-x64.zip` | 便携归档包：解压后在管理员 PowerShell 中运行 `scripts/install.ps1` |
| `SHA256SUMS.txt` | 各发布产物的 SHA-256 校验值 |

> **国内下载提示**：若访问 GitHub 较慢，可直接在控制中心「总览 → 检查更新」触发多源自动降级（`GitHub API → jsDelivr CDN → Fastly jsDelivr → GitHub Raw`），升级弹窗内置镜像加速下载按钮（`ghfast.top` / `gh-proxy.com`）。

- **切换输入法**：随时按下 **`Win + Space`** 选择 **Daimon IME**。
- **卸载方式**：通过 **Windows 设置 → 应用**、开始菜单「**卸载 Daimon IME**」，或在管理员 PowerShell 运行 `scripts/uninstall.ps1`（默认保留个人词库与习惯，附加 `-PurgeData` 可彻底清除）。

---

## 核心特性

- **极致轻量与安全隔离**：纯原生 Win32 / Direct2D 实现，静态 CRT 零外置运行库；所有网络请求与 `winhttp.dll` / `crypt32.dll` 严格隔离在一次性进程 `daimon-sync.exe` 中，常驻进程 `daimon-daemon.exe`、控制中心 `daimon-settings.exe` 与双架构 TSF DLL 均保持 **0 网络 DLL**。
- **7 种输入方案 + 中英混输**：统一解码器支持 **全拼、小鹤双拼、自然码、微软双拼、五笔 86、日语罗马音、韩语二套**，内置轻量拼写纠错与中英混输。
- **快捷标点面板 & 10 种特殊字体**：键入 `/` 呼出分类符号面板（`/bd`、`/fh`、`/jt`、`/sx`、`/xh`、`/xl`、`/dw`、`/bq`）；键入 `/f<文本>` 即时输出哥特体、花体、双线体、等宽体、圆圈字等 10 种 Unicode 特殊字体；`Ctrl + .` 一键切换中英文标点。
- **液态玻璃控制中心 & 蚀月遥测仪**：支持「绯黑血月」「幽紫暗夜」「象牙圣月」三套皮肤与中英双语界面、DWM 真实毛玻璃模糊、折射透镜滑块与高帧率 270° 蚀月常驻内存仪表盘（切页或最小化立即休眠归零占用）。
- **超长候选栏自适应扩容**：依据当前显示器工作区动态调整候选窗宽度（最高 `84%` 屏宽，上限 `1480 DIP`），配合超长拼音强制折行、2D 丝滑光标/胶囊弹簧与横向候选自动换行，输入长句清晰不裁切。
- **Windows 11 亚克力右键菜单**：无边框 `DWMSBT_TRANSIENTWINDOW` 毛玻璃弹窗（Win10 自动降级 Acrylic），支持右键快速切换皮肤、横竖排布、输入方案、中英标点、特殊字体、离线模式与词库同步。
- **本地输入习惯学习**：指数半衰期词频衰减、二元搭配提权、自动造词、`Ctrl + Del` 误词抑制及退格回撤降权，数据完全保存在本地。
- **游戏护盾与原生大厅兼容**：
  - 桌面端对战平台大厅（如 **5E 对战平台、完美世界竞技平台、FACEIT**）保持**原生中文输入**，聊天与搜房不受影响；
  - 实际 3D 游戏进程（如 `cs2.exe`、`dota2.exe` 等，通过外置 `games.toml` 配置）默认直通英文以免误触，并在遇到严格反作弊、独占全屏或 300ms 握手超时时安全回退；
  - 回退时**优先切换至已启用的系统中文输入法**（如微软拼音），避免落入纯英文键盘导致无法打字。全程 **零 DLL 注入、零渲染挂钩**。
- **离线优先词库同步**：`daimon-sync.exe` 按需拉取开源词库，通过 OS `mmap` 原子替换 `active.ddict` 并热重载，完成后立即退出（空闲 `0 MB`）；开启离线模式时严格拦截所有外网请求。
- **BYOK AI 翻译与续写槽位**：兼容 OpenAI 接口预设，内置 256 条 LRU 缓存与 DPAPI 加密存储 API Key；`Tab` / `Shift + Tab` 触发翻译或续写，独立展槽显示、绝不抢占前排本地候选。

---

## 常用快捷键速查

| 快捷键 | 功能 |
| :--- | :--- |
| `Win + Space` | 在系统输入法与 Daimon IME 之间切换 |
| `Shift`（单击） | 中 / 英文模式快速切换（游戏中默认屏蔽左 Shift 防误触） |
| `Ctrl + .` | 切换中文全角标点 / 英文半角标点 |
| `/` + 缩写 | 打开快捷标点符号面板（如 `/bd` `/fh` `/jt` `/sx` `/bq`） |
| `/f` + 文本 | 即时将文本转换为特殊 Unicode 字体 |
| `Tab` / `Shift + Tab` | 输入拼音时触发 AI 翻译 / 续写展槽（再次按下直接上屏） |
| `Ctrl + Del` | 抑制/删除当前选中的误记候选词 |

---

## 架构与零膨胀进程清单

| 产物 | 架构 | 职责 | 稳态占用 |
| :--- | :---: | :--- | :--- |
| `daimon_tsf_x64.dll` / `daimon_tsf_x86.dll` | `x64` / `x86` | 无状态 TSF COM 外壳（UILess、fail-open IPC、仅 4 个标准导出、0 网络 DLL） | 二进制 `< 330 KB` |
| `daimon-daemon.exe` | `x64` | 唯一常驻引擎、Direct2D 候选 UI、亚克力托盘、游戏护盾与 Named Pipe 服务端（0 `winhttp.dll` / `crypt32.dll`） | 约 `10.5 MB` 内存，空闲 `0%` CPU |
| `daimon-sync.exe` | `x64` | 网络隔离执行器：词库差量同步、多渠道更新检查与 AI 翻译桥接（`--aux-stdin`） | `0 MB`（执行完即退） |
| `daimon-settings.exe` | `x64` | 原生 Win32 液态玻璃控制中心与蚀月遥测仪表盘（0 网络 DLL） | `0 MB`（关闭即退） |

---

## 从源码构建与打包

```powershell
# 构建全部二进制（含 x64 + x86 双架构 TSF DLL）并运行工作区全部测试
powershell -ExecutionPolicy Bypass -File scripts/build-all.ps1

# 生成 Inno Setup 安装包、便携 zip 与 SHA256SUMS.txt（输出至 release/）
powershell -ExecutionPolicy Bypass -File scripts/package-installer.ps1
```

管理员 PowerShell 脚本化安装 / 卸载：

```powershell
# 安装并注册双架构 TSF DLL
powershell -ExecutionPolicy Bypass -File scripts/install.ps1

# 自定义非 C 盘数据目录
powershell -ExecutionPolicy Bypass -File scripts/install.ps1 -DataDir D:\DaimonData

# 卸载（默认保留用户数据；加 -PurgeData 一并清除）
powershell -ExecutionPolicy Bypass -File scripts/uninstall.ps1
```

---

## 更新记录

完整版本演进详见 [CHANGELOG.md](CHANGELOG.md)。

**最新 `v1.2.1`（2026-12-31）**：
- 修复 5E 对战平台等桌面大厅无法打字的问题，移除误拦截的桌面启动器条目。
- 修正游戏护盾回退策略，优先切回已启用的系统中文输入法（`LANGID_ZH_CN`）。
- 修复 GitHub Actions CI 集成测试构建顺序，并实现打标签发布时自动同步 `CHANGELOG.md` 到 GitHub Release。
- 全新中文 README 与实机细节动效上线。

---

## 文档与开源协议

- **开源协议**：[Apache-2.0](LICENSE)（附 [NOTICE](NOTICE)）
- **架构与安全加固规范**：[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- **动效规范**：[docs/MOTION_SPEC.md](docs/MOTION_SPEC.md)
- **隐私政策**：[PRIVACY.md](PRIVACY.md)
- **代码签名策略**：[docs/CODE_SIGNING_POLICY.md](docs/CODE_SIGNING_POLICY.md)
- **参与贡献**：[CONTRIBUTING.md](CONTRIBUTING.md)
