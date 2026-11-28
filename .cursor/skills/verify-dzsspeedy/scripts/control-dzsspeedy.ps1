[CmdletBinding()]
param(
    [Parameter(Mandatory = $true, Position = 0)]
    [ValidateSet("build", "launch", "doctor", "fixture-start", "fixture-modules", "pipe", "evidence", "cleanup")]
    [string]$Action,

    [string]$RunId = "",
    [ValidateSet("bridge", "gui")]
    [string]$Mode = "bridge",
    [ValidateSet("x64", "x86", "both")]
    [string]$Arch = "both",
    [string]$Cmd = "",
    [int]$TargetPid = 0,
    [string]$Name = "default",
    [int]$CdpPort = 9222
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = (Resolve-Path (Join-Path $ScriptDir "..\..\..\..")).Path
$DebugBinDir = Join-Path $RepoRoot "src-tauri\target\debug"
$HookTestDir = Join-Path $RepoRoot "_tools\hooktest"
$VerifyBaseDir = Join-Path $RepoRoot "debug\verify-dzsspeedy"

function Test-IsAdministrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Require-RunId {
    if ([string]::IsNullOrWhiteSpace($RunId)) {
        throw "Parameter -RunId is required for action '$Action'."
    }
    if ($RunId -notmatch '^[A-Za-z0-9._-]+$') {
        throw "Invalid -RunId '$RunId'. Use only letters, digits, '.', '_', '-'."
    }
}

function Get-RunPaths([string]$Id) {
    $runDir = Join-Path $VerifyBaseDir $Id
    $scratchDir = Join-Path $runDir "scratch"
    $evidenceDir = Join-Path $runDir "evidence"
    return @{
        RunDir         = $runDir
        ScratchDir     = $scratchDir
        EvidenceDir    = $evidenceDir
        StateFile      = Join-Path $scratchDir "state.json"
        WebViewDataDir = Join-Path $scratchDir "webview2-profile"
        TranscriptFile = Join-Path $evidenceDir "pipe-transcript.jsonl"
    }
}

function Read-RunState([string]$StateFile) {
    if (-not (Test-Path $StateFile)) {
        throw "Run state file not found: $StateFile. Did you run 'launch -RunId $RunId'?"
    }
    return (Get-Content -Path $StateFile -Raw -Encoding utf8 | ConvertFrom-Json)
}

function Write-RunState([string]$StateFile, [object]$StateObj) {
    $parent = Split-Path -Parent $StateFile
    if (-not (Test-Path $parent)) {
        New-Item -ItemType Directory -Path $parent -Force | Out-Null
    }
    $StateObj | ConvertTo-Json -Depth 8 | Set-Content -Path $StateFile -Encoding utf8
}

function Get-PipeName([string]$PipeArch) {
    if ($PipeArch -eq "x86") { return "DzsSpeedyBridge32" }
    return "DzsSpeedyBridge64"
}

function Test-BridgePipeExists([string]$PipeArch) {
    $pipeName = Get-PipeName $PipeArch
    return (Test-Path "\\.\pipe\$pipeName")
}

function Invoke-BridgePipe {
    param(
        [Parameter(Mandatory = $true)][ValidateSet("x64", "x86")][string]$PipeArch,
        [Parameter(Mandatory = $true)][string]$CommandText,
        [int]$ConnectTimeoutMs = 5000
    )

    $pipeName = Get-PipeName $PipeArch
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $pipe = New-Object System.IO.Pipes.NamedPipeClientStream(".", $pipeName, [System.IO.Pipes.PipeDirection]::InOut)
    try {
        $pipe.Connect($ConnectTimeoutMs)
        $pipe.ReadMode = [System.IO.Pipes.PipeTransmissionMode]::Message

        $bytes = [System.Text.Encoding]::UTF8.GetBytes("$CommandText`n")
        $pipe.Write($bytes, 0, $bytes.Length)
        $pipe.Flush()

        $ms = New-Object System.IO.MemoryStream
        $buf = New-Object byte[] 4096
        do {
            $n = $pipe.Read($buf, 0, $buf.Length)
            if ($n -gt 0) {
                $ms.Write($buf, 0, $n)
            }
        } while (-not $pipe.IsMessageComplete -and $n -gt 0)

        $resp = [System.Text.Encoding]::UTF8.GetString($ms.ToArray()).Trim()
        $sw.Stop()
        return [ordered]@{
            arch       = $PipeArch
            pipe       = "\\.\pipe\$pipeName"
            command    = $CommandText
            response   = $resp
            elapsed_ms = $sw.ElapsedMilliseconds
            timestamp  = (Get-Date -Format "o")
        }
    }
    finally {
        $pipe.Dispose()
    }
}

function Get-ProcessModulesWin32([int]$ProcessId) {
    if (-not ("DzsVerify.ModuleHelper" -as [type])) {
        Add-Type -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

namespace DzsVerify {
    public class ModuleRecord {
        public string Name { get; set; }
        public string Path { get; set; }
        public string BaseAddress { get; set; }
        public uint Size { get; set; }
    }

    public static class ModuleHelper {
        private const uint TH32CS_SNAPMODULE = 0x00000008;
        private const uint TH32CS_SNAPMODULE32 = 0x00000010;
        private static readonly IntPtr INVALID_HANDLE_VALUE = new IntPtr(-1);

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        private struct MODULEENTRY32W {
            public uint dwSize;
            public uint th32ModuleID;
            public uint th32ProcessID;
            public uint GlblcntUsage;
            public uint ProccntUsage;
            public IntPtr modBaseAddr;
            public uint modBaseSize;
            public IntPtr hModule;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)]
            public string szModule;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)]
            public string szExePath;
        }

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern IntPtr CreateToolhelp32Snapshot(uint dwFlags, uint th32ProcessID);

        [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
        private static extern bool Module32FirstW(IntPtr hSnapshot, ref MODULEENTRY32W lpme);

        [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
        private static extern bool Module32NextW(IntPtr hSnapshot, ref MODULEENTRY32W lpme);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool CloseHandle(IntPtr hObject);

        public static List<ModuleRecord> Enumerate(int pid) {
            var list = new List<ModuleRecord>();
            IntPtr snap = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, (uint)pid);
            if (snap == INVALID_HANDLE_VALUE) {
                throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error(), "CreateToolhelp32Snapshot failed for pid " + pid);
            }
            try {
                var me = new MODULEENTRY32W();
                me.dwSize = (uint)Marshal.SizeOf(typeof(MODULEENTRY32W));
                if (Module32FirstW(snap, ref me)) {
                    do {
                        list.Add(new ModuleRecord {
                            Name = me.szModule,
                            Path = me.szExePath,
                            BaseAddress = "0x" + me.modBaseAddr.ToInt64().ToString("X"),
                            Size = me.modBaseSize
                        });
                    } while (Module32NextW(snap, ref me));
                }
            } finally {
                CloseHandle(snap);
            }
            return list;
        }
    }
}
"@
    }
    return [DzsVerify.ModuleHelper]::Enumerate($ProcessId)
}

function Get-RunningDzsProcesses {
    $names = @("DzsSpeedy", "bridge64", "bridge32")
    $found = @()
    foreach ($n in $names) {
        $procs = @(Get-Process -Name $n -ErrorAction SilentlyContinue)
        foreach ($p in $procs) {
            $exePath = $null
            try { $exePath = $p.Path } catch {}
            $found += [ordered]@{
                name = $p.ProcessName
                pid  = $p.Id
                path = $exePath
            }
        }
    }
    return $found
}

function Test-ProcessAlive([int]$ProcessId) {
    if ($ProcessId -le 0) { return $false }
    return [bool](Get-Process -Id $ProcessId -ErrorAction SilentlyContinue)
}

function Wait-BridgeReady([string]$PipeArch, [int]$TimeoutSec = 15) {
    $deadline = (Get-Date).AddSeconds($TimeoutSec)
    $lastErr = "not probed"
    while ((Get-Date) -lt $deadline) {
        try {
            $ping = Invoke-BridgePipe -PipeArch $PipeArch -CommandText "PING" -ConnectTimeoutMs 1000
            if ($ping.response -eq "OK bridge-filemap-v3") {
                $speed = Invoke-BridgePipe -PipeArch $PipeArch -CommandText "GETSPEED" -ConnectTimeoutMs 1000
                if ($speed.response -like "OK *") {
                    return @{ ping = $ping; speed = $speed }
                }
                $lastErr = "GETSPEED returned: $($speed.response)"
            } else {
                $lastErr = "PING returned: $($ping.response)"
            }
        } catch {
            $lastErr = $_.Exception.Message
        }
        Start-Sleep -Milliseconds 200
    }
    throw "Bridge ($PipeArch) did not become ready within ${TimeoutSec}s. Last error: $lastErr"
}

switch ($Action) {
    "build" {
        Push-Location $RepoRoot
        try {
            Write-Host "[verify-dzsspeedy] 1/4 Frontend build (npm run build)..."
            & npm run build
            if ($LASTEXITCODE -ne 0) { throw "npm run build failed (exit $LASTEXITCODE)" }

            Write-Host "[verify-dzsspeedy] 2/4 Bridge unit tests (src-bridge)..."
            & cargo test --manifest-path src-bridge/Cargo.toml
            if ($LASTEXITCODE -ne 0) { throw "src-bridge cargo test failed (exit $LASTEXITCODE)" }

            Write-Host "[verify-dzsspeedy] 3/4 Tauri lib unit tests (src-tauri --lib)..."
            & cargo test --manifest-path src-tauri/Cargo.toml --lib
            if ($LASTEXITCODE -ne 0) { throw "src-tauri --lib cargo test failed (exit $LASTEXITCODE)" }

            Write-Host "[verify-dzsspeedy] 4/4 Build DzsSpeedy + bridges + speedpatch DLLs..."
            & cargo build --manifest-path src-tauri/Cargo.toml
            if ($LASTEXITCODE -ne 0) { throw "src-tauri cargo build failed (exit $LASTEXITCODE)" }

            $expected = @("DzsSpeedy.exe", "bridge64.exe", "bridge32.exe", "speedpatch64.dll", "speedpatch32.dll")
            $artifacts = @()
            foreach ($f in $expected) {
                $full = Join-Path $DebugBinDir $f
                if (-not (Test-Path $full)) { throw "Expected build output missing: $full" }
                $item = Get-Item $full
                $artifacts += [ordered]@{ name = $f; path = $full; bytes = $item.Length; mtime = $item.LastWriteTime.ToString("o") }
            }
            [ordered]@{ status = "ok"; isAdmin = (Test-IsAdministrator); artifacts = $artifacts } | ConvertTo-Json -Depth 5
        } finally {
            Pop-Location
        }
    }

    "launch" {
        Require-RunId
        $paths = Get-RunPaths $RunId
        if (Test-Path $paths.StateFile) {
            throw "Run '$RunId' already has an active state file at $($paths.StateFile). Run 'cleanup -RunId $RunId' first or pick a new -RunId."
        }

        $foreign = @(Get-RunningDzsProcesses)
        if ($foreign.Count -gt 0) {
            $desc = ($foreign | ForEach-Object { "$($_.name)(pid=$($_.pid))" }) -join ", "
            throw "Refusing to launch: unowned DzsSpeedy/bridge process already running ($desc). Stop the user session or avoid double-driving machine-wide singletons."
        }
        if ((Test-BridgePipeExists "x64") -or (Test-BridgePipeExists "x86")) {
            throw "Refusing to launch: named pipe DzsSpeedyBridge64 or DzsSpeedyBridge32 already exists."
        }

        New-Item -ItemType Directory -Path $paths.ScratchDir -Force | Out-Null
        New-Item -ItemType Directory -Path $paths.EvidenceDir -Force | Out-Null

        $state = [ordered]@{
            runId       = $RunId
            mode        = $Mode
            arch        = $Arch
            startedAt   = (Get-Date -Format "o")
            isAdmin     = (Test-IsAdministrator)
            repoRoot    = $RepoRoot
            debugBinDir = $DebugBinDir
            cdpPort     = if ($Mode -eq "gui") { $CdpPort } else { $null }
            appPid      = $null
            bridges     = [ordered]@{}
            fixtures    = @()
        }

        try {
            if ($Mode -eq "gui") {
                if (-not (Test-IsAdministrator)) {
                    throw "BLOCKED_NEEDS_ADMIN: DzsSpeedy.exe embeds requireAdministrator in src-tauri/windows/app.manifest (Win32 os error 740). Launch from an elevated Administrator shell to run '-Mode gui', or use '-Mode bridge' for the native bridge/speedpatch control plane."
                }
                $appExe = Join-Path $DebugBinDir "DzsSpeedy.exe"
                if (-not (Test-Path $appExe)) {
                    throw "Missing $appExe. Run 'build' first."
                }
                New-Item -ItemType Directory -Path $paths.WebViewDataDir -Force | Out-Null
                $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$CdpPort"
                $env:WEBVIEW2_USER_DATA_FOLDER = $paths.WebViewDataDir
                $appProc = Start-Process -FilePath $appExe -WorkingDirectory $DebugBinDir -PassThru
                $state.appPid = $appProc.Id

                # Wait for both bridges (spawned by DzsSpeedy setup) and CDP endpoint
                $ready64 = Wait-BridgeReady -PipeArch "x64" -TimeoutSec 20
                $ready32 = Wait-BridgeReady -PipeArch "x86" -TimeoutSec 20
                foreach ($bName in @("bridge64", "bridge32")) {
                    $bp = Get-Process -Name $bName -ErrorAction SilentlyContinue | Select-Object -First 1
                    if ($bp) {
                        $archKey = if ($bName -eq "bridge64") { "x64" } else { "x86" }
                        $state.bridges[$archKey] = [ordered]@{ pid = $bp.Id; exe = (Join-Path $DebugBinDir "$bName.exe") }
                    }
                }

                $cdpDeadline = (Get-Date).AddSeconds(20)
                $cdpTarget = $null
                while ((Get-Date) -lt $cdpDeadline) {
                    try {
                        $targets = Invoke-RestMethod -Uri "http://127.0.0.1:$CdpPort/json/list" -TimeoutSec 2
                        $cdpTarget = $targets | Where-Object { $_.type -eq "page" } | Select-Object -First 1
                        if ($cdpTarget) { break }
                    } catch {}
                    Start-Sleep -Milliseconds 300
                }
                if (-not $cdpTarget) {
                    throw "DzsSpeedy.exe started (pid=$($appProc.Id)) but WebView2 CDP port $CdpPort did not expose a page target within 20s."
                }
                $state.cdpUrl = $cdpTarget.url
                $state.cdpTitle = $cdpTarget.title
                Write-RunState $paths.StateFile $state

                [ordered]@{
                    status      = "ready"
                    runId       = $RunId
                    mode        = "gui"
                    appPid      = $appProc.Id
                    cdpPort     = $CdpPort
                    cdpTitle    = $cdpTarget.title
                    bridge64    = $ready64.ping.response
                    bridge32    = $ready32.ping.response
                    evidenceDir = $paths.EvidenceDir
                } | ConvertTo-Json -Depth 6
            } else {
                $arches = if ($Arch -eq "both") { @("x64", "x86") } else { @($Arch) }
                $readyInfo = [ordered]@{}
                foreach ($a in $arches) {
                    $exeName = if ($a -eq "x86") { "bridge32.exe" } else { "bridge64.exe" }
                    $dllName = if ($a -eq "x86") { "speedpatch32.dll" } else { "speedpatch64.dll" }
                    $exePath = Join-Path $DebugBinDir $exeName
                    $dllPath = Join-Path $DebugBinDir $dllName
                    if (-not (Test-Path $exePath)) { throw "Missing $exePath. Run 'build' first." }
                    if (-not (Test-Path $dllPath)) { throw "Missing $dllPath. Run 'build' first." }

                    $p = Start-Process -FilePath $exePath -WorkingDirectory $DebugBinDir -PassThru
                    $state.bridges[$a] = [ordered]@{
                        pid      = $p.Id
                        exe      = $exePath
                        dll      = $dllPath
                        exeMtime = (Get-Item $exePath).LastWriteTime.ToString("o")
                        dllMtime = (Get-Item $dllPath).LastWriteTime.ToString("o")
                    }
                    $ready = Wait-BridgeReady -PipeArch $a -TimeoutSec 15
                    $readyInfo[$a] = [ordered]@{
                        pid   = $p.Id
                        ping  = $ready.ping.response
                        speed = $ready.speed.response
                    }
                }
                Write-RunState $paths.StateFile $state
                [ordered]@{
                    status      = "ready"
                    runId       = $RunId
                    mode        = "bridge"
                    isAdmin     = $state.isAdmin
                    bridges     = $readyInfo
                    evidenceDir = $paths.EvidenceDir
                } | ConvertTo-Json -Depth 6
            }
        } catch {
            # Tear down anything started during a failed launch so nothing is stranded
            foreach ($k in $state.bridges.Keys) {
                $bpid = [int]$state.bridges[$k].pid
                if (Test-ProcessAlive $bpid) {
                    try { Invoke-BridgePipe -PipeArch $k -CommandText "SHUTDOWN" -ConnectTimeoutMs 1000 | Out-Null } catch {}
                    Start-Sleep -Milliseconds 300
                    if (Test-ProcessAlive $bpid) { Stop-Process -Id $bpid -Force -ErrorAction SilentlyContinue }
                }
            }
            if ($state.appPid -and (Test-ProcessAlive ([int]$state.appPid))) {
                Stop-Process -Id ([int]$state.appPid) -Force -ErrorAction SilentlyContinue
            }
            throw
        }
    }

    "doctor" {
        Require-RunId
        $paths = Get-RunPaths $RunId
        $state = Read-RunState $paths.StateFile
        $issues = @()
        $ownedPids = New-Object System.Collections.Generic.HashSet[int]

        if ($state.appPid) { [void]$ownedPids.Add([int]$state.appPid) }

        $bridgeChecks = [ordered]@{}
        foreach ($prop in $state.bridges.PSObject.Properties) {
            $a = $prop.Name
            $b = $prop.Value
            $bpid = [int]$b.pid
            [void]$ownedPids.Add($bpid)

            $alive = Test-ProcessAlive $bpid
            $pingResp = $null
            $speedResp = $null
            $actualPath = $null
            if ($alive) {
                try { $actualPath = (Get-Process -Id $bpid).Path } catch {}
                try { $pingResp = (Invoke-BridgePipe -PipeArch $a -CommandText "PING" -ConnectTimeoutMs 2000).response } catch { $pingResp = "ERROR: $($_.Exception.Message)" }
                try { $speedResp = (Invoke-BridgePipe -PipeArch $a -CommandText "GETSPEED" -ConnectTimeoutMs 2000).response } catch { $speedResp = "ERROR: $($_.Exception.Message)" }
            }
            if (-not $alive) { $issues += "Owned bridge ($a, pid=$bpid) is not running." }
            if ($pingResp -ne "OK bridge-filemap-v3") { $issues += "Bridge ($a) PING failed: $pingResp" }
            if ($speedResp -notlike "OK *") { $issues += "Bridge ($a) GETSPEED failed: $speedResp" }
            if ($actualPath -and $b.exe -and ($actualPath.ToLowerInvariant() -ne $b.exe.ToLowerInvariant())) {
                $issues += "Bridge ($a, pid=$bpid) executable path mismatch: actual=$actualPath expected=$($b.exe)"
            }
            $bridgeChecks[$a] = [ordered]@{
                pid        = $bpid
                alive      = $alive
                exe        = $actualPath
                ping       = $pingResp
                speed      = $speedResp
            }
        }

        $foreign = @(Get-RunningDzsProcesses | Where-Object { -not $ownedPids.Contains([int]$_.pid) })
        if ($foreign.Count -gt 0) {
            $issues += "Unowned DzsSpeedy/bridge process detected: " + (($foreign | ForEach-Object { "$($_.name)(pid=$($_.pid))" }) -join ", ")
        }

        $fixturesAvailable = [ordered]@{
            fixture64 = Test-Path (Join-Path $HookTestDir "fixture64.exe")
            fixture32 = Test-Path (Join-Path $HookTestDir "fixture32.exe")
        }
        if (-not $fixturesAvailable.fixture64) { $issues += "Missing fixture64.exe in $HookTestDir" }
        if (-not $fixturesAvailable.fixture32) { $issues += "Missing fixture32.exe in $HookTestDir" }

        $cdpCheck = $null
        if ($state.mode -eq "gui") {
            if (-not (Test-ProcessAlive ([int]$state.appPid))) {
                $issues += "Owned DzsSpeedy.exe (pid=$($state.appPid)) is not running."
            }
            try {
                $targets = Invoke-RestMethod -Uri "http://127.0.0.1:$($state.cdpPort)/json/list" -TimeoutSec 2
                $page = $targets | Where-Object { $_.type -eq "page" } | Select-Object -First 1
                if ($page) {
                    $cdpCheck = [ordered]@{ reachable = $true; title = $page.title; url = $page.url }
                } else {
                    $cdpCheck = [ordered]@{ reachable = $true; title = $null; url = $null }
                    $issues += "CDP reachable on port $($state.cdpPort), but no page target found."
                }
            } catch {
                $cdpCheck = [ordered]@{ reachable = $false; error = $_.Exception.Message }
                $issues += "CDP port $($state.cdpPort) not reachable: $($_.Exception.Message)"
            }
        }

        $report = [ordered]@{
            healthy           = ($issues.Count -eq 0)
            runId             = $RunId
            mode              = $state.mode
            isAdmin           = (Test-IsAdministrator)
            guiCapableInShell = (Test-IsAdministrator)
            bridges           = $bridgeChecks
            cdp               = $cdpCheck
            fixturesAvailable = $fixturesAvailable
            foreignProcesses  = $foreign
            evidenceDir       = $paths.EvidenceDir
            issues            = $issues
        }
        $report | ConvertTo-Json -Depth 6
        if ($issues.Count -gt 0) { exit 1 }
    }

    "fixture-start" {
        Require-RunId
        if ($Arch -eq "both") { throw "Specify -Arch x64 or -Arch x86 for fixture-start." }
        $paths = Get-RunPaths $RunId
        $state = Read-RunState $paths.StateFile

        $fixExe = Join-Path $HookTestDir ($(if ($Arch -eq "x86") { "fixture32.exe" } else { "fixture64.exe" }))
        if (-not (Test-Path $fixExe)) {
            throw "Fixture binary not found: $fixExe"
        }
        $p = Start-Process -FilePath $fixExe -PassThru
        $deadline = (Get-Date).AddSeconds(10)
        $winTitle = ""
        while ((Get-Date) -lt $deadline) {
            $p.Refresh()
            if ($p.HasExited) {
                throw "Fixture $fixExe exited prematurely with code $($p.ExitCode)."
            }
            if ($p.MainWindowHandle -ne [IntPtr]::Zero) {
                $winTitle = $p.MainWindowTitle
                break
            }
            Start-Sleep -Milliseconds 150
        }
        if ($p.MainWindowHandle -eq [IntPtr]::Zero) {
            Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
            throw "Fixture $fixExe (pid=$($p.Id)) did not create a visible GUI window within 10s."
        }

        $fixturesList = @()
        if ($state.fixtures) { $fixturesList = @($state.fixtures) }
        $fixturesList += [ordered]@{
            pid         = $p.Id
            arch        = $Arch
            exe         = $fixExe
            windowTitle = $winTitle
            startedAt   = (Get-Date -Format "o")
        }
        $state.fixtures = $fixturesList
        Write-RunState $paths.StateFile $state

        [ordered]@{
            pid         = $p.Id
            arch        = $Arch
            exe         = $fixExe
            windowTitle = $winTitle
        } | ConvertTo-Json -Depth 4
    }

    "fixture-modules" {
        if ($TargetPid -le 0) { throw "Specify -TargetPid <pid> for fixture-modules." }
        $mods = Get-ProcessModulesWin32 -ProcessId $TargetPid
        $sp = @($mods | Where-Object { $_.Name -match '^speedpatch(32|64)\.dll$' })
        [ordered]@{
            pid               = $TargetPid
            moduleCount       = $mods.Count
            speedpatchLoaded  = ($sp.Count -gt 0)
            speedpatchModules = $sp
        } | ConvertTo-Json -Depth 5
    }

    "pipe" {
        if ($Arch -eq "both") { throw "Specify -Arch x64 or -Arch x86 for pipe." }
        if ([string]::IsNullOrWhiteSpace($Cmd)) { throw "Specify -Cmd '<bridge command>' for pipe." }
        $res = Invoke-BridgePipe -PipeArch $Arch -CommandText $Cmd
        if (-not [string]::IsNullOrWhiteSpace($RunId)) {
            $paths = Get-RunPaths $RunId
            if (Test-Path $paths.EvidenceDir) {
                ($res | ConvertTo-Json -Compress) | Add-Content -Path $paths.TranscriptFile -Encoding utf8
            }
        }
        $res | ConvertTo-Json -Depth 4
    }

    "evidence" {
        Require-RunId
        $paths = Get-RunPaths $RunId
        $state = Read-RunState $paths.StateFile
        $featDir = Join-Path $paths.EvidenceDir $Name
        New-Item -ItemType Directory -Path $featDir -Force | Out-Null

        $summary = [ordered]@{
            capturedAt  = (Get-Date -Format "o")
            runId       = $RunId
            feature     = $Name
            mode        = $state.mode
            targetPid   = if ($TargetPid -gt 0) { $TargetPid } else { $null }
            bridges     = [ordered]@{}
            modulesFile = $null
            logs        = [ordered]@{}
        }

        foreach ($prop in $state.bridges.PSObject.Properties) {
            $a = $prop.Name
            $entry = [ordered]@{}
            try { $entry.ping = (Invoke-BridgePipe -PipeArch $a -CommandText "PING" -ConnectTimeoutMs 2000).response } catch { $entry.ping = "ERROR: $($_.Exception.Message)" }
            try { $entry.speed = (Invoke-BridgePipe -PipeArch $a -CommandText "GETSPEED" -ConnectTimeoutMs 2000).response } catch { $entry.speed = "ERROR: $($_.Exception.Message)" }
            if ($TargetPid -gt 0) {
                try { $entry.status = (Invoke-BridgePipe -PipeArch $a -CommandText "STATUS $TargetPid" -ConnectTimeoutMs 2000).response } catch { $entry.status = "ERROR: $($_.Exception.Message)" }
                try { $entry.isEnabled = (Invoke-BridgePipe -PipeArch $a -CommandText "ISENABLED $TargetPid" -ConnectTimeoutMs 2000).response } catch { $entry.isEnabled = "ERROR: $($_.Exception.Message)" }
            }
            $summary.bridges[$a] = $entry
        }

        if ($TargetPid -gt 0 -and (Test-ProcessAlive $TargetPid)) {
            $mods = Get-ProcessModulesWin32 -ProcessId $TargetPid
            $sp = @($mods | Where-Object { $_.Name -match '^speedpatch(32|64)\.dll$' })
            $modOut = Join-Path $featDir "modules-pid-$TargetPid.json"
            [ordered]@{
                pid               = $TargetPid
                moduleCount       = $mods.Count
                speedpatchLoaded  = ($sp.Count -gt 0)
                speedpatchModules = $sp
                modules           = $mods
            } | ConvertTo-Json -Depth 5 | Set-Content -Path $modOut -Encoding utf8
            $summary.modulesFile = $modOut

            $spLogSrc = Join-Path $env:TEMP "dzsspeedy-speedpatch-$TargetPid.log"
            if (Test-Path $spLogSrc) {
                $spLogDst = Join-Path $featDir "speedpatch-pid-$TargetPid.utf8.log"
                # speedpatch.cpp writes UTF-16LE without BOM
                $rawBytes = [System.IO.File]::ReadAllBytes($spLogSrc)
                $decoded = [System.Text.Encoding]::Unicode.GetString($rawBytes)
                Set-Content -Path $spLogDst -Value $decoded -Encoding utf8
                $summary.logs.speedpatch = $spLogDst
            }
        }

        $bridgeLogSrc = Join-Path $env:TEMP "dzsspeedy-bridge.log"
        if (Test-Path $bridgeLogSrc) {
            $bridgeLogDst = Join-Path $featDir "bridge-tail.log"
            Get-Content -Path $bridgeLogSrc -Tail 120 -ErrorAction SilentlyContinue | Set-Content -Path $bridgeLogDst -Encoding utf8
            $summary.logs.bridge = $bridgeLogDst
        }

        $frontendLogSrc = Join-Path $env:TEMP "dzsspeedy-frontend.log"
        if (Test-Path $frontendLogSrc) {
            $frontendLogDst = Join-Path $featDir "frontend-tail.log"
            Get-Content -Path $frontendLogSrc -Tail 120 -ErrorAction SilentlyContinue | Set-Content -Path $frontendLogDst -Encoding utf8
            $summary.logs.frontend = $frontendLogDst
        }

        $summaryPath = Join-Path $featDir "summary.json"
        $summary | ConvertTo-Json -Depth 6 | Set-Content -Path $summaryPath -Encoding utf8
        $summary | ConvertTo-Json -Depth 6
    }

    "cleanup" {
        Require-RunId
        $paths = Get-RunPaths $RunId
        if (-not (Test-Path $paths.StateFile)) {
            throw "No state file at $($paths.StateFile); refusing to guess PIDs by process name."
        }
        $state = Read-RunState $paths.StateFile
        $report = [ordered]@{
            cleanedAt      = (Get-Date -Format "o")
            runId          = $RunId
            bridges        = [ordered]@{}
            app            = $null
            fixtures       = @()
            scratchRemoved = $false
            evidenceDir    = $paths.EvidenceDir
        }

        # 1. Reset speed to 1.0 and gracefully shut down owned bridges
        foreach ($prop in $state.bridges.PSObject.Properties) {
            $a = $prop.Name
            $bpid = [int]$prop.Value.pid
            $shutdownResp = $null
            $graceful = $false
            if (Test-ProcessAlive $bpid) {
                try { Invoke-BridgePipe -PipeArch $a -CommandText "SETSPEED 1.0" -ConnectTimeoutMs 1500 | Out-Null } catch {}
                try { $shutdownResp = (Invoke-BridgePipe -PipeArch $a -CommandText "SHUTDOWN" -ConnectTimeoutMs 2000).response } catch { $shutdownResp = "ERROR: $($_.Exception.Message)" }
                $deadline = (Get-Date).AddSeconds(10)
                while ((Get-Date) -lt $deadline) {
                    if (-not (Test-ProcessAlive $bpid)) {
                        $graceful = $true
                        break
                    }
                    Start-Sleep -Milliseconds 150
                }
                if (-not $graceful -and (Test-ProcessAlive $bpid)) {
                    Stop-Process -Id $bpid -Force -ErrorAction SilentlyContinue
                }
            } else {
                $graceful = $true
            }
            $report.bridges[$a] = [ordered]@{
                pid              = $bpid
                shutdownResponse = $shutdownResp
                exitedGracefully = $graceful
                stillAlive       = (Test-ProcessAlive $bpid)
            }
        }

        # 2. Stop owned DzsSpeedy.exe by exact PID if launched in gui mode
        if ($state.appPid) {
            $apid = [int]$state.appPid
            if (Test-ProcessAlive $apid) {
                Stop-Process -Id $apid -Force -ErrorAction SilentlyContinue
                Start-Sleep -Milliseconds 300
            }
            $report.app = [ordered]@{ pid = $apid; stillAlive = (Test-ProcessAlive $apid) }
        }

        # 3. Stop owned fixture processes by exact PID
        if ($state.fixtures) {
            foreach ($fx in @($state.fixtures)) {
                $fpid = [int]$fx.pid
                if (Test-ProcessAlive $fpid) {
                    Stop-Process -Id $fpid -Force -ErrorAction SilentlyContinue
                    Start-Sleep -Milliseconds 150
                }
                $report.fixtures += [ordered]@{
                    pid        = $fpid
                    arch       = $fx.arch
                    stillAlive = (Test-ProcessAlive $fpid)
                }
            }
        }

        # 4. Remove scratch dir only; preserve evidence dir untouched
        if (Test-Path $paths.ScratchDir) {
            Remove-Item -Path $paths.ScratchDir -Recurse -Force -ErrorAction SilentlyContinue
        }
        $report.scratchRemoved = -not (Test-Path $paths.ScratchDir)

        if (-not (Test-Path $paths.EvidenceDir)) {
            New-Item -ItemType Directory -Path $paths.EvidenceDir -Force | Out-Null
        }
        $cleanupReportPath = Join-Path $paths.EvidenceDir "cleanup-report.json"
        $report | ConvertTo-Json -Depth 6 | Set-Content -Path $cleanupReportPath -Encoding utf8
        $report | ConvertTo-Json -Depth 6
    }
}
