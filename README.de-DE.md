<p align="center">
  <img src="https://github.com/user-attachments/assets/a82ceda2-9b7b-41e4-96dc-cd250c9bd3ff" width="120" />
</p>

<h1 align="center"> DzsSpeedy </h1>

<p align="center">
  Der beste Open-Source-Beschleuniger für DZS (Dou Zhan Shen) · Game-Speed-Controller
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
    <img src="https://img.shields.io/github/commit-activity/m/wangneal369/DzsSpeedy?style=for-the-badge" alt="Commit-Aktivität">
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


# 🚀 Funktionen
- Schnelle Geschwindigkeitsanpassung
- Native Slint-Oberfläche (reines Rust, ohne WebView2)
- 32-Bit-Einzelprozess-Architektur ohne dauerhafte Bridge-Prozesse
- Optimiert für 32-Bit- (x86-) Windows-Spielprozesse
- Kein Kernel-Eingriff — Ring-3-Hooking, verändert den Systemkernel nicht


# 💾 Installation
📦 **Methode 1: Winget**

``` powershell
# Installationsbefehl
winget install dzsspeedy

# Öffne ein neues Terminal und führe dzsspeedy aus
dzsspeedy
```

📥 **Methode 2: Manueller Download**

Besuchen Sie die [Releases-Seite](https://github.com/wangneal369/DzsSpeedy/releases), um die neueste Version herunterzuladen.


# 💻 Systemanforderungen
- OS: Windows 10 oder höher
- Programm: natives 32-Bit-x86 (`i686-pc-windows-msvc`)
- Zielprozesse: nur 32-Bit- (x86-) Prozesse; keine 64-Bit-Injektion


# 📝 Verwendung
1. Starten Sie DzsSpeedy
2. Führen Sie das Zielspiel（DZS · Dou Zhan Shen） aus, das beschleunigt werden soll
<img src="assets/dzs-bg.png" width="50%">

3. Wählen Sie den Spielprozess aus und passen Sie die Geschwindigkeit in der DzsSpeedy-Oberfläche an
<img src="https://github.com/user-attachments/assets/9cd56353-1906-44c5-ba29-b5b4d2db2b80" width="50%"/>

4. Sofort wirksam — siehe Vergleich unten

<video src="https://github.com/user-attachments/assets/7c75e37d-bc7a-4639-89a0-a34a21676cba" width="70%"></video>

# 🔧 Technische Details & Build

Architektur: 32-Bit-Einzelprozess mit Rust, [Slint](https://slint.dev/) GUI und C++/MinHook `speedpatch32.dll` – ohne Node.js, WebView2 oder Hintergrund-Bridges.

Voraussetzungen:
- [Rust](https://www.rust-lang.org/) (`rustup target add i686-pc-windows-msvc`)
- [CMake](https://cmake.org/)
- [Visual Studio 2022](https://visualstudio.microsoft.com/) (C++-Desktopentwicklung)

Build, Tests und lokale Signierung:

```powershell
cargo test -j 4 --target i686-pc-windows-msvc --workspace -- --test-threads=1
cargo build --release -j 4 --target i686-pc-windows-msvc
pwsh -File _tools/codesign/sign-speedpatch.ps1 -Dll target/i686-pc-windows-msvc/release/speedpatch32.dll
```

Die CI (`.github/workflows/build.yml`) erzeugt eine portable ZIP (`DzsSpeedy.exe` + signierte `speedpatch32.dll`) und ein WiX-MSI (`DzsSpeedy.exe`, signierte `speedpatch32.dll`, `dzsspeedy-root.cer` inkl. Root-Zertifikat-Installation).

DzsSpeedy passt die Spielgeschwindigkeit durch Hooking der folgenden Windows-Zeitfunktionen an:

| Funktion | Bibliothek | Zweck |
|----------|-----------|-------|
| Sleep | kernel32.dll | Thread-Sleep |
| SetTimer | user32.dll | Erstellt nachrichtengestützte Timer |
| timeGetTime | winmm.dll | Ruft die Systemlaufzeit in Millisekunden ab |
| GetTickCount | kernel32.dll | Ruft die Systemlaufzeit in Millisekunden ab |
| GetTickCount64 | kernel32.dll | Ruft die Systemlaufzeit in Millisekunden ab (64-Bit) |
| QueryPerformanceCounter | kernel32.dll | Hochauflösender Leistungszähler |
| GetSystemTimeAsFileTime | kernel32.dll | Ruft die Systemzeit ab |
| GetSystemTimePreciseAsFileTime | kernel32.dll | Ruft die hochpräzise Systemzeit ab |
| SetWaitableTimer | kernel32.dll | Setzt einen wartbaren Timer |
| SetWaitableTimerEx | kernel32.dll | Setzt einen wartbaren Timer (erweitert) |

# ⚠️ Warnhinweise
- Dieses Tool ist ausschließlich für Bildungs- und Forschungszwecke bestimmt
- Einige Online-Spiele verfügen über Anti-Cheat-Systeme — die Nutzung kann zur Kontosperrung führen
- Übermäßige Beschleunigung kann zu Physik-Engine-Fehlern oder Abstürzen führen
- Nicht für den Einsatz in kompetitiven Online-Spielen empfohlen
- Open-Source-Software ohne digitale Signatur kann von Antivirenprogrammen fälschlicherweise erkannt werden

# 🔄 Feedback
Bei Problemen oder Fragen können Sie uns wie folgt erreichen:
- [FAQ](https://github.com/wangneal369/DzsSpeedy/wiki#faq) — Überprüfen Sie zuerst das Wiki für häufige Probleme
- [GitHub Issues](https://github.com/wangneal369/DzsSpeedy/issues) — Reichen Sie Fehlerberichte ein. Bitte keine Cloud-Speicher-bezogenen Issues, vielen Dank für Ihre Mitarbeit~ 🙏


# 📜 Lizenz
DzsSpeedy ist unter der GPL v3 Lizenz lizenziert.

# 🙏 Danksagungen
- [minhook](https://github.com/TsudaKageyu/minhook): Für API-Hooking
- [Slint](https://slint.dev/): GUI-Framework

Haftungsausschluss: DzsSpeedy ist ausschließlich für Bildungs- und Forschungszwecke bestimmt. Die Nutzer übernehmen alle Risiken und Haftungen im Zusammenhang mit der Nutzung dieser Software. Der Autor ist nicht verantwortlich für Verluste oder rechtliche Haftung, die sich aus der Nutzung dieser Software ergeben.

<a href="https://openomy.com/wangneal369/dzsspeedy" target="_blank" style="display: block; width: 100%;" align="center">
  <img src="https://openomy.com/svg?repo=wangneal369/dzsspeedy&chart=bubble&latestMonth=6" target="_blank" alt="Contribution Leaderboard" style="display: block; width: 100%;" />
</a>


<p align="center">
  <img src="https://api.star-history.com/svg?repos=wangneal369/dzsspeedy&type=Date" Alt="Star History Chart">
</p>
