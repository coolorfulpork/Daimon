<div align="center">

<img src="docs/media/logo.png" width="112" alt="Daimon IME Logo" />

# Daimon IME

**純 Rust 製・超軽量・リキッドグラス UI・ゲーム互換の Windows 日本語/中国語対応 IME**

[简体中文](README.md) · [English](README.en.md) · [繁體中文](README.zh-TW.md) · **日本語** · [한국어](README.ko.md)

[![Release](https://img.shields.io/github/v/release/coolorfulpork/Daimon?label=Release&color=c92a3e&style=flat-square)](https://github.com/coolorfulpork/Daimon/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/coolorfulpork/Daimon/ci.yml?branch=main&label=CI&style=flat-square)](https://github.com/coolorfulpork/Daimon/actions)
[![License](https://img.shields.io/badge/License-Apache%202.0-blue?style=flat-square)](LICENSE)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011%20(x64%20%2B%20x86)-0078D4?style=flat-square)](#ダウンロードとインストール-v130)
[![RAM](https://img.shields.io/badge/常駐メモリ-~9.9%20MB-2ea44f?style=flat-square)](#アーキテクチャと常駐フットプリント)
[![CPU](https://img.shields.io/badge/待機%20CPU-0%25-2ea44f?style=flat-square)](#アーキテクチャと常駐フットプリント)

<p>
  <a href="#モーション機能デモ">デモ</a> ·
  <a href="#ダウンロードとインストール-v130">ダウンロード</a> ·
  <a href="#主な機能">主な機能</a> ·
  <a href="#ショートカット">ショートカット</a> ·
  <a href="#アーキテクチャと常駐フットプリント">アーキテクチャ</a> ·
  <a href="#ビルドとパッケージ化">ビルド</a> ·
  <a href="#参考文献謝辞">参考文献</a> ·
  <a href="CHANGELOG.md">更新履歴</a>
</p>

</div>

---

> **Daimon IME** は、純 Rust（`windows-rs` 0.58）とネイティブ Windows API（TSF / Direct2D / DirectWrite / D3D11 / DirectComposition / DWM）のみで構築された入力メソッドです。静的 CRT（`+crt-static`）を採用し、**WebView2・Electron・VC++ 再頒布可能パッケージを一切必要とせず**、常駐メモリ約 **`9.9 MB`**・待機時 CPU **`0%`** で動作します。

## モーション・機能デモ

> 以下はすべて Windows 実機で録画したアニメーションです。

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/media/splash-awakening.gif" alt="スプラッシュアニメーション" /><br />
      <sub><b>蝕月アウェイクニング・スプラッシュ</b> — DirectComposition 乗算済み Alpha 角丸クリップ</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/media/telemetry-eclipse.gif" alt="メモリテレメトリメーター" /><br />
      <sub><b>高フレームレート・メモリ計器</b> — 270° ガラスダイヤル + 48 サンプル波形（タブ切替で即休止）</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/media/themes-showcase.gif" alt="3種のリキッドグラステーマ" /><br />
      <sub><b>3 種のガラステーマ</b> — CrimsonObsidian（既定）/ AmethystNight / IvoryGold</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/media/tilt-3d.gif" alt="3D マウス追従チルト" /><br />
      <sub><b>3D マウス追従チルト</b> — 透視投影・エッジ屈折ハイライトと滑らかな復元</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/media/ai-translate.gif" alt="AI リアルタイム翻訳スロット" /><br />
      <sub><b>AI リアルタイム翻訳スロット</b> — <code>Tab</code> で非同期翻訳・再押下でそのまま確定</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/media/candidate-motion.gif" alt="候補バーのスプリング動作" /><br />
      <sub><b>候補カプセル・スプリング & 滑らかキャレット</b> — 臨界減衰スライド + 2px 常時点灯カーソル</sub>
    </td>
  </tr>
</table>

---

## ダウンロードとインストール（v1.3.0）

[GitHub Releases](https://github.com/coolorfulpork/Daimon/releases/latest) から最新版を入手できます：

| ファイル | 説明 |
| :--- | :--- |
| **`DaimonIME-Setup-v1.3.0-x64.exe`** | **推奨インストーラ**：ダブルクリックで導入・再起動なしのホット更新（アプリ強制終了ダイアログなし）。x64 + x86 TSF DLL 登録と `HKCU` 自動起動を設定 |
| `daimon-ime-windows-x64.zip` | ポータブル版：展開後、管理者 PowerShell で `scripts/install.ps1` を実行 |
| `SHA256SUMS.txt` | SHA-256 検証用チェックサム |

- **IME 切替**：**`Win + Space`** で **Daimon IME** を選択。
- **アンインストール**：**Windows 設定 → アプリ**、スタートメニュー、または `scripts/uninstall.ps1`（`-PurgeData` 付与で学習データも削除）。
- **コード署名**：現在、配布バイナリは**未署名**です（GitHub Actions の公開ソースから自動ビルド）。整合性は `SHA256SUMS.txt` でご確認ください。将来的に [SignPath Foundation](https://signpath.org/) への再申請を予定しています（[コード署名方針](docs/CODE_SIGNING_POLICY.md)・[プライバシーポリシー](PRIVACY.md)）。

---

## 主な機能

- **超軽量 & ネットワーク分離**：すべての通信処理（`winhttp.dll` / `crypt32.dll`）をワンショットの `daimon-sync.exe` に隔離。`daimon-daemon.exe`・`daimon-settings.exe`・TSF DLL は **ネットワーク DLL ゼロ**。
- **7 種類の入力方式 + 中英混在入力**：全拼・小鶴双拼・自然碼・Microsoft 双拼・五筆 86・日本語ローマ字・韓国語 2-Set を単一デコーダで統合。
- **記号パレット & 10 種の特殊フォント**：`/` で記号パネル、`/f<テキスト>` で 10 種の Unicode 装飾フォント、`Ctrl + .` で全角/半角句読点切替。
- **リキッドグラス UI & 3D 渾天アストロラーベ**：DWM リアルブラー、3 テーマ（システム明暗追従対応）、中英バイリンガル UI、マウス追従 3D チルト、コントロールセンター専用の **3D 投影アストロラーベ**（前後遮蔽・48 目盛逆回転ベゼル・動的星座ライン・クリック共鳴パルス。屈折ゼロ・閉じた際の負荷ゼロ）。
- **極小フローティングバッジ & 快適入力**：非アクティブ `34×34 DIP` モードバッジ（トレイアイコンと排他、`Shift` 単押し切替＆フォーカス同期修復、`550ms` 長押しガード）、非同期学習保存と `D2D1_PRESENT_OPTIONS_IMMEDIATELY`。
- **便利ツール & `.scel` 辞書インポート**：英単語 1 回確定プレフィックス記憶、2〜8 文字新語の即時昇格、`=` 四則計算機、`rq`/`sj` 日付・時刻、任意の中英自動スペース、純 Rust 搜狗 `.scel` セル辞書インポート。
- **長文対応の自動拡張候補ウィンドウ**：モニタ作業領域の最大 `84%`（上限 `1480 DIP`）まで自動拡大し、複数行折り返しで重なり・切れを防止。
- **ゲームシールド & ランチャー互換**：
  - デスクトップ型ランチャー（**5E Arena / Perfect World Arena / FACEIT**）では通常の入力を妨げず、ロビーやチャットでそのまま日本語/中国語を入力可能；
  - 3D ゲーム本体（`games.toml` で管理）では誤爆防止のため英語パススルー＆必要時に**システム側の中国語 IME を優先フォールバック**。DLL インジェクション・フックはゼロ。
- **オフライン優先辞書同期 & BYOK AI 翻訳**：`daimon-sync.exe` がオンデマンドで辞書を同期し `mmap` で原子入替。AI 翻訳は OpenAI 互換 API・256 件 LRU キャッシュ・DPAPI 暗号化キーに対応。

---

## ショートカット

| キー | 機能 |
| :--- | :--- |
| `Win + Space` | IME 切替 |
| `Shift`（単押し） | 中国語 / 英語モード切替（ゲーム中は左 Shift を既定で無効化） |
| `Ctrl + .` | 全角 / 半角句読点切替 |
| `/` + コード | 記号パレットを開く |
| `/f` + テキスト | 10 種の特殊 Unicode フォントへ変換 |
| `Tab` / `Shift + Tab` | AI 翻訳 / 続き生成スロット表示（再押下で確定） |
| `=` + 数式 | インライン四則計算機 |
| `rq` / `sj` | 現在の日付 / 時刻を即座に入力 |
| `Ctrl + Del` | 選択中の学習候補を削除・抑制 |

---

## アーキテクチャと常駐フットプリント

| 成果物 | アーキテクチャ | 役割 | 定常使用量 |
| :--- | :---: | :--- | :--- |
| `daimon_tsf_x64.dll` / `daimon_tsf_x86.dll` | `x64` / `x86` | ステートレス TSF COM シェル（UILess・4 エクスポート・通信 DLL 0） | バイナリ `< 330 KB` |
| `daimon-daemon.exe` | `x64` | 唯一の常駐エンジン、Direct2D UI、トレイ、ゲームシールド、IPC サーバ | 約 `9.9 MB` RAM / 待機 CPU `0%` |
| `daimon-sync.exe` | `x64` | 辞書同期・マルチソース更新確認・AI 翻訳ブリッジ（`--aux-stdin`） | `0 MB`（終了後解放） |
| `daimon-settings.exe` | `x64` | ネイティブ Win32 コントロールセンター（通信 DLL 0） | `0 MB`（閉じた後解放） |

---

## ビルドとパッケージ化

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-all.ps1
powershell -ExecutionPolicy Bypass -File scripts/package-installer.ps1
```

---

## 参考文献・謝辞

設計・ガラス描画・モーション物理・辞書パイプラインにおいて、以下のオープンソースプロジェクトとクリエイターの皆様を参考にしました（詳細は [NOTICE](NOTICE) を参照）：

### オープンソース・技術リファレンス
| プロジェクト / リソース | 作者 / メンテナ | 参考範囲 |
| :--- | :--- | :--- |
| **Panel UI**（MIT License） | 原案 UI デザイン：**万宸舟** · C++ 最適化：**LNate**（`LNate.cn`） | ガラス UI 設計、HLSL 3D チルト/リビール/ブラーシェーダ、アイコンパス、スプリング物理（純 Rust 移植、[NOTICE](NOTICE)） |
| [MetasequoiaIME / 水杉输入法](https://github.com/metasequoiaime/msime-windows) | **苏小凡Channel**（[BV1jbpA6hEHo](https://www.bilibili.com/video/BV1jbpA6hEHo/)） | Windows TSF IME 設計と UX 課題の参照 |
| [qyin-liquid-glass](https://github.com/Qyin24/qyin-liquid-glass) | **Qyin24** | リキッドグラス屈折・すりガラス質感の参照 |
| [LeiBox](https://leibox.pantoria.cn/) | **LeiBox** | マイクロインタラクション曲線（`liquid-glass-button`、`liquid-glass-slider`、`glass-badge-upgrade`） |
| [Rime Ice / 雾凇拼音](https://github.com/iDvel/rime-ice) | **iDvel** | 実行時オンデマンド同期のオープンソース辞書ソース（同梱なし） |

### UI・モーション着想元動画（Bilibili）
- **吴哲轩chris** — [一个页面布局 skill，让 AI 做出高级感后台](https://www.bilibili.com/video/BV1xn2jzdEgV/)
- **元神别宋了** — [我把 300 种 UI 效果做成了能交互的提示词百科｜UI Atlas](https://www.bilibili.com/video/BV1CL1fzKE16/)
- **长耳朵的猫君** — [本地大模型让整句盲打，首选一次打对，不卡顿｜Nova 星语输入法](https://www.bilibili.com/video/BV1A61tzUEzs/)
- **夕风寒** — [Gemini！猫神降临！氖猫设计的 UI 审美实在是太强大了](https://www.bilibili.com/video/BV14qyGzrEmP/)
- **学会ae就改名-Arvin** — [“我梦见一片焦土，一株破土而生的新蕊”](https://www.bilibili.com/video/BV126bS6FEDe/)

---

## 更新履歴

全バージョンの変更内容は [CHANGELOG.md](CHANGELOG.md) をご覧ください。

**最新 `v1.3.0`（2027-01-01）**：3D 投影アストロラーベ、再起動不要ホット更新インストーラ、`34×34` フローティングバッジ＆`Shift` 切替修復、英単語プレフィックス記憶、非同期学習保存、`=` 計算機、`rq`/`sj` 日時、`.scel` 辞書インポート、システム明暗追従。

---

## ドキュメントとライセンス

- **ライセンス**：[Apache-2.0](LICENSE)（[NOTICE](NOTICE)）
- **アーキテクチャ**：[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- **モーション仕様**：[docs/MOTION_SPEC.md](docs/MOTION_SPEC.md)
- **プライバシーポリシー**：[PRIVACY.md](PRIVACY.md)
- **コード署名方針**：[docs/CODE_SIGNING_POLICY.md](docs/CODE_SIGNING_POLICY.md)
- **コントリビュート**：[CONTRIBUTING.md](CONTRIBUTING.md)
