<p align="center">
  <img src="https://github.com/user-attachments/assets/a82ceda2-9b7b-41e4-96dc-cd250c9bd3ff" width="120" />
</p>

<h1 align="center"> DzsSpeedy </h1>

<p align="center">
  最好用的开源斗战神加速器 · 游戏变速器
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
    <img src="https://img.shields.io/github/commit-activity/m/wangneal369/DzsSpeedy?style=for-the-badge" alt="提交活跃度">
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


# 🚀 特性
- 快捷变速
- Slint 原生暗金主题 UI（纯 Rust，无 WebView2）
- 32 位纯单进程架构：主程序直接注入，无常驻桥接进程
- 专注加速 32 位（x86）Windows 游戏进程
- 无内核侵入性，Ring3层Hook，不破坏系统内核


# 💾 安装
📦 **方式1: Winget**

``` powershell
# 安装命令如下
winget install dzsspeedy

# 打开一个新的终端，运行dzsspeedy
dzsspeedy
```

📥 **方式2: 手动下载**

访问 [安装页面](https://github.com/wangneal369/DzsSpeedy/releases) 下载最新版本


# 💻 操作系统要求
- OS: Windows 10 及以上（64 位 Windows 运行 32 位应用）
- 主程序：32 位原生 x86（`i686-pc-windows-msvc`）
- 支持的目标游戏进程：仅 32 位（x86）进程；不支持 64 位目标注入


# 📝 使用说明
1. 启动 DzsSpeedy
2. 运行需要变速的目标游戏（斗战神）
<img src="assets/dzs-bg.png" width="50%">

3. 勾选游戏进程，在 DzsSpeedy 界面中调整速度倍率
<img src="https://github.com/user-attachments/assets/9cd56353-1906-44c5-ba29-b5b4d2db2b80" width="50%"/>


4. 即刻生效，对比效果如下

<video src="https://github.com/user-attachments/assets/7c75e37d-bc7a-4639-89a0-a34a21676cba" width="70%"></video>

# 🔧 技术原理与构建

架构：32 位纯单进程 Rust + [Slint](https://slint.dev/) GUI + C++/MinHook `speedpatch32.dll`。主程序通过 `LoadLibraryW` 与 `SetWindowsHookExW(WH_GETMESSAGE)` 在进程内直接完成注入，并通过共享内存控制倍速；不依赖 Node.js、WebView2 或任何常驻桥接进程。

编译环境要求：
- [Rust](https://www.rust-lang.org/)（含 `i686-pc-windows-msvc` 目标：`rustup target add i686-pc-windows-msvc`）
- [CMake](https://cmake.org/)
- [Visual Studio 2022](https://visualstudio.microsoft.com/)（含 C++ 桌面开发工作负载）

本地构建与测试：

```powershell
# 运行工作区单元测试与 32 位 fixture32.exe 端到端测试
cargo test -j 4 --target i686-pc-windows-msvc --workspace -- --test-threads=1

# 构建 Release 产物（DzsSpeedy.exe 与 speedpatch32.dll 位于 target/i686-pc-windows-msvc/release/）
cargo build --release -j 4 --target i686-pc-windows-msvc

# 运行（installer/app.manifest 要求以管理员权限运行）
.\target\i686-pc-windows-msvc\release\DzsSpeedy.exe
```

本地签名 `speedpatch32.dll`（需管理员权限与 `osslsigncode`）：

```powershell
pwsh -File _tools/codesign/sign-speedpatch.ps1 -Dll target/i686-pc-windows-msvc/release/speedpatch32.dll
```

发布流水线（`.github/workflows/build.yml`）在 `v*.*.*` Tag 推送或手动触发时，自动构建 32 位 Release、使用 `DZSSPEED_SIGN_PFX` / `DZSSPEED_SIGN_PASS` 签名并校验 `speedpatch32.dll`，再产出仅包含 `DzsSpeedy.exe` 与已签名 `speedpatch32.dll` 的便携 ZIP（`DzsSpeedy-<version>-portable.zip`）以及安装 `dzsspeedy-root.cer` 根证书信任链的 WiX MSI 安装包（`DzsSpeedy-<version>-x86.msi`，打包 `DzsSpeedy.exe`、已签名 `speedpatch32.dll` 与 `dzsspeedy-root.cer`）。

DzsSpeedy 通过 Hook 以下 Windows 系统时间函数来实现游戏速度调整：

|函数名	| 所属库 |	功能 |
|--------|----------|------------------|
|Sleep|kernel32.dll|线程休眠|
|SetTimer|user32.dll|创建基于消息的计时器|
|timeGetTime | winmm.dll	| 获取系统启动后经过的毫秒数 |
|GetTickCount | kernel32.dll	| 获取系统启动后经过的毫秒数 |
|GetTickCount64	| kernel32.dll	| 获取系统启动后经过的毫秒数(64位) |
|QueryPerformanceCounter |	kernel32.dll	| 高精度性能计数器 |
|GetSystemTimeAsFileTime |	kernel32.dll	| 获取系统时间 |
|GetSystemTimePreciseAsFileTime |	kernel32.dll	| 获取高精度系统时间 |
|SetWaitableTimer |	kernel32.dll	| 设置可等待定时器 |
|SetWaitableTimerEx |	kernel32.dll	| 设置可等待定时器(扩展) |

# ⚠️ 注意事项
- 本工具仅供学习和研究使用
- 部分在线游戏可能有反作弊系统，使用本工具可能导致账号被封禁
- 过度加速可能导致游戏物理引擎异常或崩溃
- 不建议在竞技类在线游戏中使用
- 开源产品不带数字签名，可能被杀毒软件误报

# 🔄 反馈
如果在使用过程中遇到任何问题，欢迎通过以下方式反馈：
- [FAQ](https://github.com/wangneal369/DzsSpeedy/wiki#faq) - 先查看wiki定位常见问题
- [GitHub Issues](https://github.com/wangneal369/DzsSpeedy/issues) - 提交问题报告, 网盘类问题请勿提issue, 我不支持, 谢谢合作～🙏


# 📜 开源协议
DzsSpeedy 遵循 GPL v3 许可证。

# 🙏 鸣谢
- [minhook](https://github.com/TsudaKageyu/minhook): 用于API Hook
- [Slint](https://slint.dev/): 原生 Rust GUI 框架

免责声明: DzsSpeedy 仅用于教育和研究目的。用户应自行承担使用本软件的所有风险和责任。作者不对因使用本软件导致的任何损失或法律责任负责。

<a href="https://openomy.com/wangneal369/dzsspeedy" target="_blank" style="display: block; width: 100%;" align="center">
  <img src="https://openomy.com/svg?repo=wangneal369/dzsspeedy&chart=bubble&latestMonth=6" target="_blank" alt="Contribution Leaderboard" style="display: block; width: 100%;" />
</a>


<p align="center">
  <img src="https://api.star-history.com/svg?repos=wangneal369/dzsspeedy&type=Date" Alt="Star History Chart">
</p>
