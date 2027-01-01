<div align="center">

<img src="docs/media/logo.png" width="112" alt="Daimon IME Logo" />

# Daimon IME

**純 Rust 打造 · 超低佔用 · 液態玻璃質感 · 遊戲相容的 Windows 輸入法**

[简体中文](README.md) · [English](README.en.md) · **繁體中文** · [日本語](README.ja.md) · [한국어](README.ko.md)

[![Release](https://img.shields.io/github/v/release/coolorfulpork/Daimon?label=Release&color=c92a3e&style=flat-square)](https://github.com/coolorfulpork/Daimon/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/coolorfulpork/Daimon/ci.yml?branch=main&label=CI&style=flat-square)](https://github.com/coolorfulpork/Daimon/actions)
[![License](https://img.shields.io/badge/License-Apache%202.0-blue?style=flat-square)](LICENSE)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011%20(x64%20%2B%20x86)-0078D4?style=flat-square)](#下載與安裝-v130)
[![RAM](https://img.shields.io/badge/常駐記憶體-~9.9%20MB-2ea44f?style=flat-square)](#架構與零膨脹程序清單)
[![CPU](https://img.shields.io/badge/閒置%20CPU-0%25-2ea44f?style=flat-square)](#架構與零膨脹程序清單)

<p>
  <a href="#動效與功能展示">動效展示</a> ·
  <a href="#下載與安裝-v130">下載安裝</a> ·
  <a href="#核心特色">核心特色</a> ·
  <a href="#常用快捷鍵">快捷鍵</a> ·
  <a href="#架構與零膨脹程序清單">架構清單</a> ·
  <a href="#從原始碼建置與打包">原始碼建置</a> ·
  <a href="#參考資料與致謝">參考致謝</a> ·
  <a href="CHANGELOG.md">更新日誌</a>
</p>

</div>

---

> **Daimon IME** 基於純 Rust（`windows-rs` 0.58）與原生 Windows 技術（TSF / Direct2D / DirectWrite / D3D11 / DirectComposition / DWM）從零打造。靜態連結 CRT（`+crt-static`），**零 WebView2、零 Electron、零 VC++ 執行階段相依**，背景常駐僅約 **`9.9 MB` 記憶體**、閒置 **`0%` CPU**。

## 動效與功能展示

> 以下皆為 Windows 實機錄製畫面，非概念算圖。

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/media/splash-awakening.gif" alt="Daimon 開場喚醒動效" /><br />
      <sub><b>蝕月喚醒開場動效</b> — DirectComposition 預乘 Alpha 圓角裁切，零灰邊</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/media/telemetry-eclipse.gif" alt="蝕月脈衝常駐記憶體儀表板" /><br />
      <sub><b>蝕月脈衝遙測儀（高幀率）</b> — 270° 玻璃圓弧錶盤 + 48 取樣即時波形，切頁即休眠</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/media/themes-showcase.gif" alt="三套精調液態玻璃主題" /><br />
      <sub><b>三套精調液態玻璃主題</b> — 緋黑血月（預設）/ 幽紫暗夜 / 象牙聖月</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/media/tilt-3d.gif" alt="3D 滑鼠跟隨傾斜感應" /><br />
      <sub><b>3D 滑鼠跟隨傾斜感應</b> — 即時透視投影與邊緣高光折射，滑順回正</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/media/ai-translate.gif" alt="AI 即時翻譯展槽" /><br />
      <sub><b>AI 即時翻譯展槽</b> — <code>Tab</code> 觸發流光載入與獨立譯文列，再按直接上字</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/media/candidate-motion.gif" alt="候選列物理彈簧與滑順游標" /><br />
      <sub><b>候選列物理彈簧 & 滑順游標</b> — 膠囊阻尼滑動 + 2px 常亮漸層游標</sub>
    </td>
  </tr>
</table>

---

## 下載與安裝（v1.3.0）

前往 [GitHub Releases](https://github.com/coolorfulpork/Daimon/releases/latest) 取得最新版本：

| 下載檔案 | 說明 |
| :--- | :--- |
| **`DaimonIME-Setup-v1.3.0-x64.exe`** | **推薦的一鍵安裝程式**：雙擊即可安裝或零重啟熱升級（不跳出強關應用程式視窗），自動註冊 x64 + x86 雙架構 TSF DLL、設定 `HKCU` 開機自啟並開啟控制中心 |
| `daimon-ime-windows-x64.zip` | 可攜式封存檔：解壓後於系統管理員 PowerShell 執行 `scripts/install.ps1` |
| `SHA256SUMS.txt` | 各發行產物的 SHA-256 校驗值 |

> **鏡像備援**：若連線 GitHub 較慢，可在控制中心「總覽 → 檢查更新」自動依序降級（`GitHub API → jsDelivr CDN → Fastly jsDelivr → GitHub Raw`），並提供鏡像加速下載按鈕（`ghfast.top` / `gh-proxy.com`）。

- **切換輸入法**：隨時按下 **`Win + Space`** 選擇 **Daimon IME**。
- **解除安裝**：透過 **Windows 設定 → 應用程式**、開始功能表「**卸载 Daimon IME**」，或執行 `scripts/uninstall.ps1`（預設保留個人詞庫與習慣，附加 `-PurgeData` 可徹底清除）。
- **程式碼簽章**：目前發行產物**暫未程式碼簽章**，皆由 GitHub Actions 公開原始碼自動建置，請透過 `SHA256SUMS.txt` 校驗完整性；後續計畫再次申請 [SignPath Foundation](https://signpath.org/) 開源簽章（詳見 [程式碼簽章政策](docs/CODE_SIGNING_POLICY.md) 與 [隱私權政策](PRIVACY.md)）。

---

## 核心特色

- **極致輕量與網路隔離**：純原生 Win32 / Direct2D 實作，靜態 CRT 零外部執行庫；所有網路請求與 `winhttp.dll` / `crypt32.dll` 嚴格隔離於一次性程序 `daimon-sync.exe`，其餘常駐與介面執行檔皆保持 **0 網路 DLL**。
- **7 種輸入方案 + 中英混輸**：支援全拼、小鶴雙拼、自然碼、微軟雙拼、五筆 86、日語羅馬音、韓語二套，內建輕量拼寫糾錯與中英混輸。
- **快捷標點面板 & 10 種特殊字體**：鍵入 `/` 呼出符號面板（`/bd`、`/fh`、`/jt`、`/sx`、`/xh`、`/xl`、`/dw`、`/bq`）；`/f<文字>` 即時轉換 10 種 Unicode 特殊字體；`Ctrl + .` 切換中英文標點。
- **液態玻璃控制中心 & 3D 渾天星軌儀**：三套主題與跟隨系統深淺色切換、中英雙語介面、DWM 毛玻璃模糊、3D 滑鼠傾斜感應與控制台專屬 **3D 投影渾天星軌儀**（前/後半球遮擋穿插、48 刻反向游標錶圈、動態星座連線、點擊共振脈衝，關閉後零背景佔用、零折射）。
- **極簡懸浮微標 & 零卡頓輸入**：`34×34 DIP` 非啟動懸浮微標（與系統匣圖示互斥，修復單擊 `Shift` 切換與焦點同步，含 `550ms` 長按防誤觸）；背景非同步寫入習慣庫與 `D2D1_PRESENT_OPTIONS_IMMEDIATELY` 消除微卡頓。
- **效率工具 & 搜狗 `.scel` 匯入**：英文單次上字前綴記憶、2–8 字新詞即時提權、`=` 四則計算機、`rq`/`sj` 日期時間、可選中英自動空格與純 Rust `.scel` 細胞詞庫匯入。
- **超長候選列自適應擴容**：依螢幕工作區動態擴寬（最高 `84%`，上限 `1480 DIP`），支援超長拼音自動折行與橫向候選多列換行。
- **Windows 11 壓克力右鍵選單**：無邊框毛玻璃選單，快速切換皮膚、排布、輸入方案、標點、字體、離線模式與詞庫同步。
- **本地輸入習慣學習**：指數半衰期詞頻衰減、二元搭配加權、自動造詞、`Ctrl + Del` 誤詞抑制與退格降權，資料全數留存本機。
- **遊戲護盾與原生大廳相容**：
  - 桌面端對戰平台大廳（**5E 對戰平台、完美世界競技平台、FACEIT**）維持原生中文輸入，聊天與搜房零干擾；
  - 實際 3D 遊戲程序（由外置 `games.toml` 設定）預設直通英文防誤觸，嚴格反作弊 / 獨佔全螢幕 / 300ms 逾時自動安全回退，並**優先切回已啟用的系統中文輸入法**。全程零 DLL 注入、零渲染掛鉤。
- **離線優先詞庫同步 & BYOK AI 翻譯槽**：`daimon-sync.exe` 按需同步並透過 OS `mmap` 原子熱重載後即退出；AI 翻譯支援 OpenAI 相容介面、256 筆 LRU 快取與 DPAPI 加密金鑰（`Tab` / `Shift + Tab` 觸發）。

---

## 常用快捷鍵

| 快捷鍵 | 功能 |
| :--- | :--- |
| `Win + Space` | 在系統輸入法與 Daimon IME 之間切換 |
| `Shift`（單擊） | 中 / 英文模式切換（遊戲中預設屏蔽左 Shift） |
| `Ctrl + .` | 切換中文全形 / 英文半形標點 |
| `/` + 縮寫 | 開啟快捷標點符號面板 |
| `/f` + 文字 | 轉換為 10 種特殊 Unicode 字體 |
| `Tab` / `Shift + Tab` | 觸發 AI 翻譯 / 續寫展槽（再按一次直接上字） |
| `=` + 算式 | 即時四則計算並上字 |
| `rq` / `sj` | 首屏快捷輸入日期 / 時間 |
| `Ctrl + Del` | 抑制/刪除目前選取的誤記候選詞 |

---

## 架構與零膨脹程序清單

| 產物 | 架構 | 職責 | 穩態佔用 |
| :--- | :---: | :--- | :--- |
| `daimon_tsf_x64.dll` / `daimon_tsf_x86.dll` | `x64` / `x86` | 無狀態 TSF COM 外殼（UILess、fail-open IPC、4 個標準匯出、0 網路 DLL） | 二進位 `< 330 KB` |
| `daimon-daemon.exe` | `x64` | 唯一常駐引擎、Direct2D UI、壓克力匣選單、遊戲護盾與 IPC 伺服器 | 約 `9.9 MB` RAM，閒置 `0%` CPU |
| `daimon-sync.exe` | `x64` | 網路隔離執行器：詞庫同步、多渠道更新檢查與 AI 橋接（`--aux-stdin`） | `0 MB`（執行後退出） |
| `daimon-settings.exe` | `x64` | 原生 Win32 液態玻璃控制中心與蝕月遙測儀表盤（0 網路 DLL） | `0 MB`（關閉即退出） |

---

## 從原始碼建置與打包

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-all.ps1
powershell -ExecutionPolicy Bypass -File scripts/package-installer.ps1
```

---

## 參考資料與致謝

感謝以下開源專案、技術實作與創作者分享（完整聲明見 [NOTICE](NOTICE)）：

### 開源專案與工程參考
| 專案 / 資源 | 作者 / 維護者 | 參考內容 |
| :--- | :--- | :--- |
| **Panel UI**（MIT License） | 原 UI 設計：**万宸舟** · C++ 優化參考：**LNate**（`LNate.cn`） | 控制中心玻璃架構、HLSL 3D 傾斜/揭幕/毛玻璃著色器、向量圖示與彈簧數學（純 Rust 改寫，見 [NOTICE](NOTICE)） |
| [MetasequoiaIME / 水杉輸入法](https://github.com/metasequoiaime/msime-windows) | **苏小凡Channel**（[BV1jbpA6hEHo](https://www.bilibili.com/video/BV1jbpA6hEHo/)） | Windows TSF 輸入法架構與使用者痛點避坑參考 |
| [qyin-liquid-glass](https://github.com/Qyin24/qyin-liquid-glass) | **Qyin24** | 液態玻璃折射與霧面質感參考 |
| [LeiBox](https://leibox.pantoria.cn/) | **LeiBox** | 微互動動效曲線（`liquid-glass-button`、`liquid-glass-slider`、`glass-badge-upgrade`） |
| [Rime Ice / 霧淞拼音](https://github.com/iDvel/rime-ice) | **iDvel** | 執行期按需同步之開源中文詞庫來源（不隨安裝包內建） |

### 視覺與動效靈感來源（Bilibili）
- **吴哲轩chris** — [一个页面布局 skill，让 AI 做出高级感后台](https://www.bilibili.com/video/BV1xn2jzdEgV/)
- **元神别宋了** — [我把 300 种 UI 效果做成了能交互的提示词百科｜UI Atlas](https://www.bilibili.com/video/BV1CL1fzKE16/)
- **长耳朵的猫君** — [本地大模型让整句盲打，首选一次打对，不卡顿｜Nova 星语输入法](https://www.bilibili.com/video/BV1A61tzUEzs/)
- **夕风寒** — [Gemini！猫神降临！氖猫设计的 UI 审美实在是太强大了](https://www.bilibili.com/video/BV14qyGzrEmP/)
- **学会ae就改名-Arvin** — [“我梦见一片焦土，一株破土而生的新蕊”](https://www.bilibili.com/video/BV126bS6FEDe/)

---

## 更新日誌

完整版本演進請見 [CHANGELOG.md](CHANGELOG.md)。

**最新 `v1.3.0`（2027-01-01）**：3D 投影渾天星軌儀、零重啟熱升級安裝包、`34×34` 懸浮微標與 `Shift` 修復、英文單次前綴記憶、非同步習慣落盤、`=` 計算機、`rq`/`sj` 日期時間、搜狗 `.scel` 匯入與跟隨系統深淺色。

---

## 文件與授權

- **授權條款**：[Apache-2.0](LICENSE)（附 [NOTICE](NOTICE)）
- **架構與安全加固**：[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- **動效規範**：[docs/MOTION_SPEC.md](docs/MOTION_SPEC.md)
- **隱私權政策**：[PRIVACY.md](PRIVACY.md)
- **程式碼簽章政策**：[docs/CODE_SIGNING_POLICY.md](docs/CODE_SIGNING_POLICY.md)
- **參與貢獻**：[CONTRIBUTING.md](CONTRIBUTING.md)
