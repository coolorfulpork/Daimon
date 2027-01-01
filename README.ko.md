<div align="center">

<img src="docs/media/logo.png" width="112" alt="Daimon IME Logo" />

# Daimon IME

**순수 Rust · 초경량 · 리퀴드 글래스 UI · 게임 호환 Windows 입력기**

[简体中文](README.md) · [English](README.en.md) · [繁體中文](README.zh-TW.md) · [日本語](README.ja.md) · **한국어**

[![Release](https://img.shields.io/github/v/release/coolorfulpork/Daimon?label=Release&color=c92a3e&style=flat-square)](https://github.com/coolorfulpork/Daimon/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/coolorfulpork/Daimon/ci.yml?branch=main&label=CI&style=flat-square)](https://github.com/coolorfulpork/Daimon/actions)
[![License](https://img.shields.io/badge/License-Apache%202.0-blue?style=flat-square)](LICENSE)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011%20(x64%20%2B%20x86)-0078D4?style=flat-square)](#다운로드-및-설치-v130)
[![RAM](https://img.shields.io/badge/상주%20메모리-~9.9%20MB-2ea44f?style=flat-square)](#아키텍처-및-프로세스-점유율)
[![CPU](https://img.shields.io/badge/유휴%20CPU-0%25-2ea44f?style=flat-square)](#아키텍처-및-프로세스-점유율)

<p>
  <a href="#모션-및-기능-시연">시연</a> ·
  <a href="#다운로드-및-설치-v130">다운로드</a> ·
  <a href="#주요-기능">주요 기능</a> ·
  <a href="#단축키">단축키</a> ·
  <a href="#아키텍처-및-프로세스-점유율">아키텍처</a> ·
  <a href="#빌드-및-패키징">빌드</a> ·
  <a href="#참고-자료-및-크레딧">참고 자료</a> ·
  <a href="CHANGELOG.md">변경 기록</a>
</p>

</div>

---

> **Daimon IME**는 순수 Rust(`windows-rs` 0.58)와 네이티브 Windows API(TSF / Direct2D / DirectWrite / D3D11 / DirectComposition / DWM)만으로 제작되었습니다. 정적 CRT(`+crt-static`)를 사용하여 **WebView2, Electron, VC++ 런타임 의존성이 전혀 없으며**, 상주 메모리 약 **`9.9 MB`**, 유휴 CPU **`0%`**로 동작합니다.

## 모션 및 기능 시연

> 아래 애니메이션은 모두 Windows 실제 구동 화면에서 녹화되었습니다.

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/media/splash-awakening.gif" alt="Daimon 시작 스플래시" /><br />
      <sub><b>각성 스플래시 모션</b> — DirectComposition 프리멀티플라이드 알파 둥근 모서리 클리핑</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/media/telemetry-eclipse.gif" alt="실시간 메모리 계기판" /><br />
      <sub><b>이클립스 펄스 메모리 계기판</b> — 270° 글래스 다이얼 + 48샘플 파형(탭 이동 시 즉시 절전)</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/media/themes-showcase.gif" alt="3종 리퀴드 글래스 테마" /><br />
      <sub><b>3종 리퀴드 글래스 테마</b> — CrimsonObsidian(기본) / AmethystNight / IvoryGold</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/media/tilt-3d.gif" alt="3D 커서 반응 기울기" /><br />
      <sub><b>3D 커서 반응 기울기</b> — 실시간 원근 투영과 모서리 굴절 하이라이트</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/media/ai-translate.gif" alt="AI 실시간 번역 슬롯" /><br />
      <sub><b>AI 실시간 번역 슬롯</b> — <code>Tab</code>으로 번역 호출, 한 번 더 눌러 즉시 입력</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/media/candidate-motion.gif" alt="후보 바 스프링 모션" /><br />
      <sub><b>후보 캡슐 스프링 & 부드러운 캐럿</b> — 임계 감쇠 슬라이드 + 2px 상시 발광 커서</sub>
    </td>
  </tr>
</table>

---

## 다운로드 및 설치 (v1.3.0)

[GitHub Releases](https://github.com/coolorfulpork/Daimon/releases/latest)에서 최신 버전을 다운로드하세요:

| 파일 | 설명 |
| :--- | :--- |
| **`DaimonIME-Setup-v1.3.0-x64.exe`** | **권장 설치 프로그램**: 더블클릭으로 설치/재시작 없는 핫 업그레이드(강제 종료 창 없음), x64 + x86 TSF DLL 등록 및 `HKCU` 자동 실행 설정 |
| `daimon-ime-windows-x64.zip` | 포터블 패키지: 압축 해제 후 관리자 PowerShell에서 `scripts/install.ps1` 실행 |
| `SHA256SUMS.txt` | SHA-256 무결성 검증 파일 |

- **입력기 전환**: **`Win + Space`**에서 **Daimon IME** 선택.
- **제거**: **Windows 설정 → 앱**, 시작 메뉴, 또는 `scripts/uninstall.ps1`(`-PurgeData` 옵션 시 학습 데이터까지 삭제).
- **코드 서명**: 현재 배포 파일은 **미서명** 상태이며 GitHub Actions에서 공개 소스로 자동 빌드됩니다. `SHA256SUMS.txt`로 무결성을 검증해 주세요. 추후 [SignPath Foundation](https://signpath.org/) 오픈소스 서명 재신청을 계획하고 있습니다. ([코드 서명 정책](docs/CODE_SIGNING_POLICY.md) · [개인정보 처리방침](PRIVACY.md))

---

## 주요 기능

- **초경량 & 네트워크 격리**: 모든 네트워크 로직(`winhttp.dll` / `crypt32.dll`)은 일회성 `daimon-sync.exe`에만 격리되어 있으며, `daimon-daemon.exe`·`daimon-settings.exe`·TSF DLL은 **네트워크 DLL 0개**를 유지합니다.
- **7가지 입력 방식 + 한/중/영 혼용**: 전병(全拼), 소학쌍병, 자연마, MS 쌍병, 오필 86, 일본어 로마자, 한국어 두벌식을 단일 디코더에서 지원합니다.
- **기호 팔레트 & 10종 특수 글꼴**: `/` 기호 패널, `/f<텍스트>`로 10종 Unicode 특수 폰트 변환, `Ctrl + .` 전각/반각 문장부호 전환.
- **리퀴드 글래스 제어판 & 3D 혼천 성궤 의기**: DWM 블러, 3종 테마(시스템 다크/라이트 자동 전환), 중/영 이중 언어 UI, 커서 반응 3D 기울기, 제어판 전용 **3D 투영 혼천 성궤 의기**(전후 반구 가림, 48눈금 역회전 베젤, 동적 별자리 선, 클릭 공진 파동; 굴절 없음·종료 시 백그라운드 점유 0).
- **미니 플로팅 배지 & 무지연 입력**: 비활성 `34×34 DIP` 모드 배지(트레이 아이콘과 상호 배타, `Shift` 단타 전환·포커스 동기화 수정 및 `550ms` 길게 누르기 가드), 비동기 학습 저장 및 `D2D1_PRESENT_OPTIONS_IMMEDIATELY`.
- **편의 도구 & `.scel` 사전 가져오기**: 영단어 1회 입력 접두사 기억, 2~8자 신조어 즉시 승격, `=` 실시간 계산기, `rq`/`sj` 날짜·시간, 선택형 중영 자동 띄어쓰기, 순수 Rust `.scel` 사전 가져오기.
- **장문 자동 확장 후보 창**: 현재 모니터 작업 영역의 최대 `84%`(최대 `1480 DIP`)까지 확장되며 자동 줄바꿈으로 겹침 및 잘림을 방지합니다.
- **게임 쉴드 & 런처 호환**:
  - 데스크톱 매치메이킹 런처(**5E Arena, Perfect World Arena, FACEIT**)에서는 기본 입력을 방해하지 않아 로비/채팅 입력이 자연스럽게 작동합니다.
  - 실제 3D 게임 프로세스(`games.toml` 설정)에서는 영문 패스스루 및 필요 시 **시스템 중국어 IME 우선 폴백**을 수행하며 DLL 인젝션·후킹이 전혀 없습니다.
- **오프라인 우선 사전 동기화 & BYOK AI 번역**: `daimon-sync.exe`가 온디맨드 동기화 후 `mmap` 원자적 교체로 반영하고 종료됩니다. AI 번역은 OpenAI 호환 API, 256개 LRU 캐시, DPAPI 암호화 키를 지원합니다.

---

## 단축키

| 단축키 | 기능 |
| :--- | :--- |
| `Win + Space` | 시스템 입력기 ↔ Daimon IME 전환 |
| `Shift` (단타) | 한/중/영 모드 전환 (게임 중 좌측 Shift 기본 차단) |
| `Ctrl + .` | 전각 / 반각 문장부호 전환 |
| `/` + 코드 | 기호 팔레트 열기 |
| `/f` + 텍스트 | 10종 특수 Unicode 폰트 변환 |
| `Tab` / `Shift + Tab` | AI 번역 / 이어쓰기 슬롯 호출 (재입력 시 확정) |
| `=` + 수식 | 인라인 사칙연산 계산기 |
| `rq` / `sj` | 현재 날짜 / 시간 즉시 입력 |
| `Ctrl + Del` | 선택된 학습 후보 삭제/억제 |

---

## 아키텍처 및 프로세스 점유율

| 파일 | 아키텍처 | 역할 | 상시 점유율 |
| :--- | :---: | :--- | :--- |
| `daimon_tsf_x64.dll` / `daimon_tsf_x86.dll` | `x64` / `x86` | 무상태 TSF COM 셸 (UILess, fail-open IPC, 4개 표준 내보내기, 네트워크 DLL 0) | 바이너리 `< 330 KB` |
| `daimon-daemon.exe` | `x64` | 유일한 상주 엔진, Direct2D UI, 트레이, 게임 쉴드, IPC 서버 | 약 `9.9 MB` RAM / 유휴 CPU `0%` |
| `daimon-sync.exe` | `x64` | 사전 동기화, 멀티 채널 업데이트 확인, AI 브리지 (`--aux-stdin`) | `0 MB` (실행 후 종료) |
| `daimon-settings.exe` | `x64` | 네이티브 Win32 제어판 및 메모리 계기판 (네트워크 DLL 0) | `0 MB` (닫으면 종료) |

---

## 빌드 및 패키징

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-all.ps1
powershell -ExecutionPolicy Bypass -File scripts/package-installer.ps1
```

---

## 참고 자료 및 크레딧

아키텍처, 리퀴드 글래스 셰이더, 모션 물리 및 사전 동기화 설계에 참고한 오픈소스 프로젝트와 크리에이터분들께 감사드립니다(전체 고지는 [NOTICE](NOTICE) 참고):

### 오픈소스 및 기술 참고
| 프로젝트 / 리소스 | 작성자 / 메인테이너 | 참고 내용 |
| :--- | :--- | :--- |
| **Panel UI** (MIT License) | 원 UI 디자인: **万宸舟** · C++ 최적화: **LNate** (`LNate.cn`) | 글래스 제어판 구조, HLSL 3D 틸트/리빌/블러 셰이더, 벡터 아이콘, 스프링 수식 (순수 Rust 이식, [NOTICE](NOTICE)) |
| [MetasequoiaIME / 水杉输入法](https://github.com/metasequoiaime/msime-windows) | **苏小凡Channel** ([BV1jbpA6hEHo](https://www.bilibili.com/video/BV1jbpA6hEHo/)) | Windows TSF IME 아키텍처 및 UX 시행착오 참고 |
| [qyin-liquid-glass](https://github.com/Qyin24/qyin-liquid-glass) | **Qyin24** | 리퀴드 글래스 굴절 및 반투명 질감 참고 |
| [LeiBox](https://leibox.pantoria.cn/) | **LeiBox** | 마이크로 인터랙션 커브 (`liquid-glass-button`, `liquid-glass-slider`, `glass-badge-upgrade`) |
| [Rime Ice / 雾凇拼音](https://github.com/iDvel/rime-ice) | **iDvel** | 런타임 온디맨드 동기화 오픈소스 사전 소스 (기본 미포함) |

### UI·모션 영감 영상 (Bilibili)
- **吴哲轩chris** — [一个页面布局 skill，让 AI 做出高级感后台](https://www.bilibili.com/video/BV1xn2jzdEgV/)
- **元神别宋了** — [我把 300 种 UI 效果做成了能交互的提示词百科｜UI Atlas](https://www.bilibili.com/video/BV1CL1fzKE16/)
- **长耳朵的猫君** — [本地大模型让整句盲打，首选一次打对，不卡顿｜Nova 星语输入法](https://www.bilibili.com/video/BV1A61tzUEzs/)
- **夕风寒** — [Gemini！猫神降临！氖猫设计的 UI 审美实在是太强大了](https://www.bilibili.com/video/BV14qyGzrEmP/)
- **学会ae就改名-Arvin** — [“我梦见一片焦土，一株破土而生的新蕊”](https://www.bilibili.com/video/BV126bS6FEDe/)

---

## 변경 기록

전체 버전 변경 내역은 [CHANGELOG.md](CHANGELOG.md)에서 확인할 수 있습니다.

**최신 `v1.3.0` (2027-01-01)**: 3D 투영 혼천 성궤 의기, 재시작 없는 핫 업그레이드 설치 프로그램, `34×34` 플로팅 배지 및 `Shift` 전환 수정, 영단어 접두사 기억, 비동기 학습 저장, `=` 계산기, `rq`/`sj` 날짜·시간, `.scel` 사전 가져오기, 시스템 테마 자동 전환.

---

## 문서 및 라이선스

- **라이선스**: [Apache-2.0](LICENSE) ([NOTICE](NOTICE))
- **아키텍처**: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- **모션 사양**: [docs/MOTION_SPEC.md](docs/MOTION_SPEC.md)
- **개인정보 처리방침**: [PRIVACY.md](PRIVACY.md)
- **코드 서명 정책**: [docs/CODE_SIGNING_POLICY.md](docs/CODE_SIGNING_POLICY.md)
- **기여 안내**: [CONTRIBUTING.md](CONTRIBUTING.md)
