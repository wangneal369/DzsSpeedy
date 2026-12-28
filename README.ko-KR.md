<p align="center">
  <img src="https://github.com/user-attachments/assets/a82ceda2-9b7b-41e4-96dc-cd250c9bd3ff" width="120" />
</p>

<h1 align="center"> DzsSpeedy </h1>

<p align="center">
  최고의 오픈소스 두전신(DZS) 가속기 · 게임 속도 컨트롤러
</p>

<p align="center">
  <img src="https://api.visitorbadge.io/api/visitors?path=wangneal369.dzsspeedy&countColor=%234ecdc4">
  <br/>
    
  <a href="https://github.com/wangneal369/DzsSpeedy/stargazers">
    <img src="https://img.shields.io/github/stars/wangneal369/DzsSpeedy?style=for-the-badge&color=yellow" alt="GitHub Stars">
  </a>

  <img src="https://img.shields.io/github/forks/wangneal369/DzsSpeedy?style=for-the-badge&color=8a2be2" alt="GitHub Forks">

  <a href="https://github.com/wangneal369/DzsSpeedy/issues">
    <img src="https://img.shields.io/github/issues-raw/wangneal369/DzsSpeedy?style=for-the-badge&label=Issues&color=orange" alt="Github Issues">
  </a>
  <br/>  
  
  <a href="https://github.com/wangneal369/DzsSpeedy/releases">
    <img src="https://img.shields.io/github/downloads/wangneal369/DzsSpeedy/total?style=for-the-badge" alt="Downloads">
  </a>
  <a href="https://github.com/wangneal369/DzsSpeedy/releases">
    <img src="https://img.shields.io/github/v/release/wangneal369/DzsSpeedy?style=for-the-badge&color=brightgreen" alt="Version">
  </a>
  <a href="https://github.com/wangneal369/DzsSpeedy/actions">
      <img src="https://img.shields.io/github/actions/workflow/status/wangneal369/DzsSpeedy/build.yml?style=for-the-badge" alt="Github Action">
  </a>
  <a href="https://github.com/wangneal369/DzsSpeedy">
    <img src="https://img.shields.io/badge/Platform-Windows-lightblue?style=for-the-badge" alt="Platform">
  </a>
  <br/>
  
  <a href="https://github.com/wangneal369/DzsSpeedy/commits">
    <img src="https://img.shields.io/github/commit-activity/m/wangneal369/DzsSpeedy?style=for-the-badge" alt="커밋 활동">
  </a>
  <img src="https://img.shields.io/badge/language-Rust%20%2F%20C%2B%2B-blue?style=for-the-badge">
  <img src="https://img.shields.io/badge/License-GPLv3-green.svg?style=for-the-badge">
  <br/>
</p>

<p align="center">
  🌐 <a href="https://github.com/wangneal369/DzsSpeedy/blob/master/README.en-US.md">English</a> |
  <a href="https://github.com/wangneal369/DzsSpeedy/blob/master/README.de-DE.md">Deutsch</a> |
  <a href="https://github.com/wangneal369/DzsSpeedy/blob/master/README.fr-FR.md">Français</a> |
  <a href="https://github.com/wangneal369/DzsSpeedy/blob/master/README.ja-JP.md">日本語</a> |
  <a href="https://github.com/wangneal369/DzsSpeedy/blob/master/README.ko-KR.md">한국어</a> |
  <a href="https://github.com/wangneal369/DzsSpeedy/blob/master/README.md">中文</a>
</p>


# 🚀 기능
- 빠른 속도 조절
- Slint 네이티브 UI(순수 Rust, WebView2 없음)
- 상주 브리지 프로세스가 없는 32비트 단일 프로세스 구조
- 32비트(x86) Windows 게임 프로세스 전용 가속
- 커널 침입 없이 Ring 3 후킹 사용


# 💾 설치
📦 **방법 1: Winget**

``` powershell
# 설치 명령어
winget install dzsspeedy

# 새 터미널을 열고 dzsspeedy 실행
dzsspeedy
```

📥 **방법 2: 수동 다운로드**

[릴리스 페이지](https://github.com/wangneal369/DzsSpeedy/releases)에서 최신 버전을 다운로드하세요.


# 💻 시스템 요구 사항
- OS: Windows 10 이상
- 본체: 네이티브 32비트 x86(`i686-pc-windows-msvc`)
- 대상 프로세스: 32비트(x86)만 지원(64비트 프로세스 주입 미지원)


# 📝 사용 방법
1. DzsSpeedy 실행
2. 속도를 조절할 대상 게임（두전신/DZS） 실행
<img src="assets/dzs-bg.png" width="50%">

3. 게임 프로세스를 선택하고 DzsSpeedy 인터페이스에서 속도 배율 조정
<img src="https://github.com/user-attachments/assets/9cd56353-1906-44c5-ba29-b5b4d2db2b80" width="50%"/>

4. 즉시 적용됨 — 아래 비교 결과를 확인하세요

<video src="https://github.com/user-attachments/assets/7c75e37d-bc7a-4639-89a0-a34a21676cba" width="70%"></video>

# 🔧 동작 원리 및 빌드

구조: 32비트 단일 프로세스 Rust + [Slint](https://slint.dev/) GUI + C++/MinHook `speedpatch32.dll`. Node.js, WebView2, 상주 브리지를 사용하지 않습니다.

필수 구성 요소:
- [Rust](https://www.rust-lang.org/) (`rustup target add i686-pc-windows-msvc`)
- [CMake](https://cmake.org/)
- [Visual Studio 2022](https://visualstudio.microsoft.com/) (C++ 데스크톱 개발)

빌드, 테스트, 로컬 서명:

```powershell
cargo test -j 4 --target i686-pc-windows-msvc --workspace -- --test-threads=1
cargo build --release -j 4 --target i686-pc-windows-msvc
pwsh -File _tools/codesign/sign-speedpatch.ps1 -Dll target/i686-pc-windows-msvc/release/speedpatch32.dll
```

CI(`.github/workflows/build.yml`)는 포터블 ZIP(`DzsSpeedy.exe`와 서명된 `speedpatch32.dll`만 포함)과 루트 인증서 `dzsspeedy-root.cer`를 포함하는 WiX MSI(`DzsSpeedy.exe`, 서명된 `speedpatch32.dll`, `dzsspeedy-root.cer`)를 생성합니다.

DzsSpeedy는 다음 Windows 시스템 시간 함수를 후킹하여 게임 속도를 조절합니다:

| 함수 | 라이브러리 | 기능 |
|----------|---------|---------|
| Sleep | kernel32.dll | 스레드 슬립 |
| SetTimer | user32.dll | 메시지 기반 타이머 생성 |
| timeGetTime | winmm.dll | 시스템 가동 후 경과 밀리초 반환 |
| GetTickCount | kernel32.dll | 시스템 가동 후 경과 밀리초 반환 |
| GetTickCount64 | kernel32.dll | 시스템 가동 후 경과 밀리초 반환 (64비트) |
| QueryPerformanceCounter | kernel32.dll | 고정밀 성능 카운터 |
| GetSystemTimeAsFileTime | kernel32.dll | 시스템 시간 반환 |
| GetSystemTimePreciseAsFileTime | kernel32.dll | 고정밀 시스템 시간 반환 |
| SetWaitableTimer | kernel32.dll | 대기 가능 타이머 설정 |
| SetWaitableTimerEx | kernel32.dll | 대기 가능 타이머 설정 (확장) |

# ⚠️ 주의사항
- 본 도구는 학습 및 연구 목적으로만 사용해야 합니다
- 일부 온라인 게임에는 안티치트 시스템이 있어, 본 도구 사용 시 계정이 차단될 수 있습니다
- 과도한 가속은 게임 물리 엔진의 오류나 충돌을 초래할 수 있습니다
- 경쟁 온라인 게임에서는 사용을 권장하지 않습니다
- 디지털 서명이 없는 오픈소스 소프트웨어는 바이러스 백신의 오탐지를 유발할 수 있습니다

# 🔄 피드백
문제가 발생하면 다음 방법으로 문의해 주세요:
- [FAQ](https://github.com/wangneal369/DzsSpeedy/wiki#faq) — 먼저 Wiki에서 자주 묻는 문제를 확인하세요
- [GitHub Issues](https://github.com/wangneal369/DzsSpeedy/issues) — 버그 리포트를 제출해 주세요. 클라우드 스토리지 관련 문제는 제출하지 말아 주세요. 협조해 주셔서 감사합니다~ 🙏


# 📜 라이선스
DzsSpeedy는 GPL v3 라이선스를 따릅니다.

# 🙏 감사의 말
- [minhook](https://github.com/TsudaKageyu/minhook): API 후킹용
- [Slint](https://slint.dev/): GUI 프레임워크

면책 조항: DzsSpeedy는 교육 및 연구 목적으로만 제공됩니다. 사용자는 본 소프트웨어 사용과 관련된 모든 위험과 책임을 부담합니다. 저자는 본 소프트웨어 사용으로 인해 발생하는 어떠한 손실이나 법적 책임에 대해서도 책임을 지지 않습니다.

<a href="https://openomy.com/wangneal369/dzsspeedy" target="_blank" style="display: block; width: 100%;" align="center">
  <img src="https://openomy.com/svg?repo=wangneal369/dzsspeedy&chart=bubble&latestMonth=6" target="_blank" alt="Contribution Leaderboard" style="display: block; width: 100%;" />
</a>


<p align="center">
  <img src="https://api.star-history.com/svg?repos=wangneal369/dzsspeedy&type=Date" Alt="Star History Chart">
</p>
