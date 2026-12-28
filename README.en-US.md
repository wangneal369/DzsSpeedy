<p align="center">
  <img src="https://github.com/user-attachments/assets/a82ceda2-9b7b-41e4-96dc-cd250c9bd3ff" width="120" />
</p>

<h1 align="center"> DzsSpeedy </h1>

<p align="center">
  The Best Open-Source Speed Accelerator for DZS (Dou Zhan Shen) · Game Speed Controller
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
    <img src="https://img.shields.io/github/commit-activity/m/wangneal369/DzsSpeedy?style=for-the-badge" alt="Commit Activity">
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


# 🚀 Features
- Quick speed adjustment
- Native Slint dark-gold UI (pure Rust, no WebView2)
- 32-bit single-process architecture: direct in-process injection with no resident bridge processes
- Focused on accelerating 32-bit (x86) Windows game processes
- No kernel intrusion — Ring-3 level hooking, does not tamper with the system kernel


# 💾 Installation
📦 **Method 1: Winget**

``` powershell
# Install command
winget install dzsspeedy

# Open a new terminal and run dzsspeedy
dzsspeedy
```

📥 **Method 2: Manual Download**

Visit the [Releases page](https://github.com/wangneal369/DzsSpeedy/releases) to download the latest version.


# 💻 System Requirements
- OS: Windows 10 or later (64-bit Windows runs the 32-bit app)
- App binary: native 32-bit x86 (`i686-pc-windows-msvc`)
- Supported target processes: 32-bit (x86) processes only; 64-bit target injection is not supported


# 📝 Usage
1. Launch DzsSpeedy
2. Run the target game (DZS · Dou Zhan Shen) you want to speed up
<img src="assets/dzs-bg.png" width="50%">

3. Select the game process and adjust the speed multiplier in the DzsSpeedy interface
<img src="https://github.com/user-attachments/assets/9cd56353-1906-44c5-ba29-b5b4d2db2b80" width="50%"/>

4. Takes effect immediately — see the comparison below

<video src="https://github.com/user-attachments/assets/7c75e37d-bc7a-4639-89a0-a34a21676cba" width="70%"></video>

# 🔧 How It Works & Building

Architecture: 32-bit single-process Rust + [Slint](https://slint.dev/) GUI + C++/MinHook `speedpatch32.dll`. The main process injects directly in-process via `LoadLibraryW` and `SetWindowsHookExW(WH_GETMESSAGE)` and controls the speed multiplier through shared memory — no Node.js, no WebView2, and no resident bridge processes.

Prerequisites:
- [Rust](https://www.rust-lang.org/) (with target `i686-pc-windows-msvc`: `rustup target add i686-pc-windows-msvc`)
- [CMake](https://cmake.org/)
- [Visual Studio 2022](https://visualstudio.microsoft.com/) (with C++ desktop development workload)

Build and test commands:

```powershell
# Run workspace unit tests and 32-bit fixture32.exe end-to-end tests
cargo test -j 4 --target i686-pc-windows-msvc --workspace -- --test-threads=1

# Build Release binaries (DzsSpeedy.exe and speedpatch32.dll in target/i686-pc-windows-msvc/release/)
cargo build --release -j 4 --target i686-pc-windows-msvc

# Run (installer/app.manifest requires Administrator elevation)
.\target\i686-pc-windows-msvc\release\DzsSpeedy.exe
```

Local DLL signing (requires Administrator and `osslsigncode`):

```powershell
pwsh -File _tools/codesign/sign-speedpatch.ps1 -Dll target/i686-pc-windows-msvc/release/speedpatch32.dll
```

CI/release pipeline (`.github/workflows/build.yml`): on a `v*.*.*` tag push or `workflow_dispatch`, builds the 32-bit release, signs and verifies `speedpatch32.dll` with `osslsigncode` (`DZSSPEED_SIGN_PFX` / `DZSSPEED_SIGN_PASS`), and packages:
- Portable zip `DzsSpeedy-<version>-portable.zip` containing only `DzsSpeedy.exe` and the signed `speedpatch32.dll`
- WiX MSI `DzsSpeedy-<version>-x86.msi` bundling `DzsSpeedy.exe`, the signed `speedpatch32.dll`, and `dzsspeedy-root.cer` (installs the root cert into the trusted root store on install and removes it on uninstall)

DzsSpeedy adjusts game speed by hooking the following Windows system time functions:

| Function | Library | Purpose |
|----------|---------|---------|
| Sleep | kernel32.dll | Thread sleep |
| SetTimer | user32.dll | Creates message-based timers |
| timeGetTime | winmm.dll | Retrieves system uptime in milliseconds |
| GetTickCount | kernel32.dll | Retrieves system uptime in milliseconds |
| GetTickCount64 | kernel32.dll | Retrieves system uptime in milliseconds (64-bit) |
| QueryPerformanceCounter | kernel32.dll | High-resolution performance counter |
| GetSystemTimeAsFileTime | kernel32.dll | Retrieves system time |
| GetSystemTimePreciseAsFileTime | kernel32.dll | Retrieves high-precision system time |
| SetWaitableTimer | kernel32.dll | Sets a waitable timer |
| SetWaitableTimerEx | kernel32.dll | Sets a waitable timer (extended) |

# ⚠️ Warnings
- This tool is for educational and research purposes only
- Some online games have anti-cheat systems — using this tool may result in account bans
- Excessive speed may cause game physics engine glitches or crashes
- Not recommended for use in competitive online games
- Open-source software without digital signatures may trigger false positives from antivirus software

# 🔄 Feedback
If you encounter any issues, please reach out via:
- [FAQ](https://github.com/wangneal369/DzsSpeedy/wiki#faq) — Check the wiki first for common issues
- [GitHub Issues](https://github.com/wangneal369/DzsSpeedy/issues) — Submit bug reports. Please do not submit cloud storage related issues, thank you for your cooperation~ 🙏


# 📜 License
DzsSpeedy is licensed under the GPL v3 license.

# 🙏 Acknowledgments
- [minhook](https://github.com/TsudaKageyu/minhook): For API hooking
- [Slint](https://slint.dev/): Native Rust GUI framework

Disclaimer: DzsSpeedy is intended for educational and research purposes only. Users assume all risks and liabilities associated with the use of this software. The author is not responsible for any loss or legal liability arising from the use of this software.

<a href="https://openomy.com/wangneal369/dzsspeedy" target="_blank" style="display: block; width: 100%;" align="center">
  <img src="https://openomy.com/svg?repo=wangneal369/dzsspeedy&chart=bubble&latestMonth=6" target="_blank" alt="Contribution Leaderboard" style="display: block; width: 100%;" />
</a>


<p align="center">
  <img src="https://api.star-history.com/svg?repos=wangneal369/dzsspeedy&type=Date" Alt="Star History Chart">
</p>
