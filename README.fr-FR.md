<p align="center">
  <img src="https://github.com/user-attachments/assets/a82ceda2-9b7b-41e4-96dc-cd250c9bd3ff" width="120" />
</p>

<h1 align="center"> DzsSpeedy </h1>

<p align="center">
  Le meilleur accélérateur open-source pour DZS (Dou Zhan Shen) · Contrôleur de vitesse de jeu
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
    <img src="https://img.shields.io/github/commit-activity/m/wangneal369/DzsSpeedy?style=for-the-badge" alt="Activité des commits">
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


# 🚀 Fonctionnalités
- Réglage rapide de la vitesse
- Interface native Slint (Rust pur, sans WebView2)
- Architecture monoprocessus 32 bits sans processus bridge résident
- Dédié aux processus de jeux Windows 32 bits (x86)
- Pas d'intrusion noyau — hooking Ring 3


# 💾 Installation
📦 **Méthode 1 : Winget**

``` powershell
# Commande d'installation
winget install dzsspeedy

# Ouvrez un nouveau terminal et lancez dzsspeedy
dzsspeedy
```

📥 **Méthode 2 : Téléchargement manuel**

Visitez la [page des versions](https://github.com/wangneal369/DzsSpeedy/releases) pour télécharger la dernière version.


# 💻 Configuration requise
- OS : Windows 10 ou ultérieur
- Application : x86 32 bits natif (`i686-pc-windows-msvc`)
- Processus cibles : uniquement 32 bits (x86) ; pas d'injection 64 bits


# 📝 Utilisation
1. Lancez DzsSpeedy
2. Lancez le jeu cible（DZS · Dou Zhan Shen） que vous souhaitez accélérer
<img src="assets/dzs-bg.png" width="50%">

3. Sélectionnez le processus du jeu et ajustez le multiplicateur de vitesse dans l'interface DzsSpeedy
<img src="https://github.com/user-attachments/assets/9cd56353-1906-44c5-ba29-b5b4d2db2b80" width="50%"/>

4. Effet immédiat — voir la comparaison ci-dessous

<video src="https://github.com/user-attachments/assets/7c75e37d-bc7a-4639-89a0-a34a21676cba" width="70%"></video>

# 🔧 Principe technique & compilation

Architecture : monoprocessus 32 bits Rust + GUI [Slint](https://slint.dev/) + `speedpatch32.dll` (C++/MinHook), sans Node.js, WebView2 ni bridge résident.

Prérequis :
- [Rust](https://www.rust-lang.org/) (`rustup target add i686-pc-windows-msvc`)
- [CMake](https://cmake.org/)
- [Visual Studio 2022](https://visualstudio.microsoft.com/) (développement C++)

Compilation, tests et signature locale :

```powershell
cargo test -j 4 --target i686-pc-windows-msvc --workspace -- --test-threads=1
cargo build --release -j 4 --target i686-pc-windows-msvc
pwsh -File _tools/codesign/sign-speedpatch.ps1 -Dll target/i686-pc-windows-msvc/release/speedpatch32.dll
```

La CI (`.github/workflows/build.yml`) produit une archive portable (`DzsSpeedy.exe` + `speedpatch32.dll` signée) et un MSI WiX (`DzsSpeedy.exe`, `speedpatch32.dll` signée et `dzsspeedy-root.cer` avec installation du certificat racine).

DzsSpeedy ajuste la vitesse du jeu en interceptant les fonctions de temps système Windows suivantes :

| Fonction | Bibliothèque | Rôle |
|----------|-------------|------|
| Sleep | kernel32.dll | Mise en veille du thread |
| SetTimer | user32.dll | Crée des minuteurs basés sur les messages |
| timeGetTime | winmm.dll | Récupère le temps de fonctionnement du système en ms |
| GetTickCount | kernel32.dll | Récupère le temps de fonctionnement du système en ms |
| GetTickCount64 | kernel32.dll | Récupère le temps de fonctionnement du système en ms (64 bits) |
| QueryPerformanceCounter | kernel32.dll | Compteur de performance haute résolution |
| GetSystemTimeAsFileTime | kernel32.dll | Récupère l'heure système |
| GetSystemTimePreciseAsFileTime | kernel32.dll | Récupère l'heure système de haute précision |
| SetWaitableTimer | kernel32.dll | Définit un minuteur attendable |
| SetWaitableTimerEx | kernel32.dll | Définit un minuteur attendable (étendu) |

# ⚠️ Avertissements
- Cet outil est destiné à des fins éducatives et de recherche uniquement
- Certains jeux en ligne disposent de systèmes anti-triche — l'utilisation de cet outil peut entraîner le bannissement du compte
- Une vitesse excessive peut provoquer des dysfonctionnements du moteur physique ou des plantages
- Utilisation déconseillée dans les jeux en ligne compétitifs
- Les logiciels open-source sans signature numérique peuvent déclencher des faux positifs des antivirus

# 🔄 Retour d'information
Si vous rencontrez des problèmes, veuillez nous contacter via :
- [FAQ](https://github.com/wangneal369/DzsSpeedy/wiki#faq) — Consultez d'abord le wiki pour les problèmes courants
- [GitHub Issues](https://github.com/wangneal369/DzsSpeedy/issues) — Soumettez des rapports de bugs. Veuillez ne pas soumettre de problèmes liés au stockage cloud, merci de votre coopération~ 🙏


# 📜 Licence
DzsSpeedy est sous licence GPL v3.

# 🙏 Remerciements
- [minhook](https://github.com/TsudaKageyu/minhook) : Hooking d’API
- [Slint](https://slint.dev/) : Interface graphique

Avertissement : DzsSpeedy est destiné uniquement à des fins éducatives et de recherche. Les utilisateurs assument tous les risques et responsabilités liés à l'utilisation de ce logiciel. L'auteur n'est pas responsable des pertes ou de la responsabilité juridique découlant de l'utilisation de ce logiciel.

<a href="https://openomy.com/wangneal369/dzsspeedy" target="_blank" style="display: block; width: 100%;" align="center">
  <img src="https://openomy.com/svg?repo=wangneal369/dzsspeedy&chart=bubble&latestMonth=6" target="_blank" alt="Contribution Leaderboard" style="display: block; width: 100%;" />
</a>


<p align="center">
  <img src="https://api.star-history.com/svg?repos=wangneal369/dzsspeedy&type=Date" Alt="Star History Chart">
</p>
