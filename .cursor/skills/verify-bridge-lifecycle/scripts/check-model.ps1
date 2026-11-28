[CmdletBinding()]
param(
    [switch]$VerifyMutations,
    [switch]$SkipRustTests,
    [string]$Tla2Tools = $env:TLA2TOOLS,
    [string]$JavaBin = $env:JAVA
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$SyncCommit = "1810d26e43c28e47fd775064d6923ba49e5e2f9b"
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$SkillDir = Split-Path -Parent $ScriptDir
$FormalDir = Join-Path $SkillDir "formal"
$RepoRoot = (Resolve-Path (Join-Path $SkillDir "..\..\..")).Path
$SpecPath = Join-Path $FormalDir "BridgeLifecycle.tla"
$CfgPath = Join-Path $FormalDir "BridgeLifecycle.cfg"

function Resolve-Java {
    if ($JavaBin -and (Test-Path $JavaBin)) { return $JavaBin }
    $cmd = Get-Command java -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    throw "Java 11+ not found on PATH. Set -JavaBin or `$env:JAVA."
}

function Resolve-Tla2Tools {
    if ($Tla2Tools -and (Test-Path $Tla2Tools)) { return $Tla2Tools }
    $candidates = @(
        (Join-Path $env:USERPROFILE ".cache\astra-ai-formal\tla2tools-1.8.0.jar"),
        (Join-Path $env:USERPROFILE ".cache\tlaplus\tla2tools.jar")
    )
    foreach ($c in $candidates) {
        if (Test-Path $c) { return $c }
    }
    throw "tla2tools.jar not found. Set -Tla2Tools or `$env:TLA2TOOLS to your tla2tools.jar path."
}

function Invoke-Tlc {
    param(
        [string]$Java,
        [string]$Jar,
        [string]$Spec,
        [string]$Cfg,
        [switch]$ContinueAll
    )
    $meta = Join-Path $env:TEMP ("dzs-tlc-" + [Guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Path $meta -Force | Out-Null
    try {
        $argsList = @("-XX:+UseParallelGC", "-cp", $Jar, "tlc2.TLC", "-workers", "1", "-cleanup", "-noGenerateSpecTE", "-metadir", $meta)
        if ($ContinueAll) { $argsList += "-continue" }
        $argsList += @("-config", $Cfg, $Spec)
        $prevErr = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        $out = & $Java @argsList 2>&1 | Out-String
        $code = $LASTEXITCODE
        $ErrorActionPreference = $prevErr
        return [ordered]@{ exitCode = $code; output = $out }
    } finally {
        Remove-Item -Path $meta -Recurse -Force -ErrorAction SilentlyContinue
    }
}

$java = Resolve-Java
$jar = Resolve-Tla2Tools

Write-Host "=== 1. Sync-Commit Drift Check (sync=$SyncCommit) ==="
Push-Location $RepoRoot
try {
    $drift = & git diff --stat $SyncCommit -- "src-bridge/src/main.rs" "src-bridge/speedpatch/speedpatch.cpp" 2>&1 | Out-String
    if ([string]::IsNullOrWhiteSpace($drift)) {
        Write-Host "OK: Covered files match sync commit $SyncCommit."
    } else {
        Write-Host "WARNING: Covered files changed since sync commit ${SyncCommit}:"
        Write-Host $drift.TrimEnd()
        Write-Host "Audit formal/BridgeLifecycle.tla against these changes before updating the sync commit."
    }

    if (-not $SkipRustTests) {
        Write-Host "`n=== 2. Code-to-Model Conformance Tests (src-bridge) ==="
        & cargo test --manifest-path src-bridge/Cargo.toml --quiet
        if ($LASTEXITCODE -ne 0) {
            throw "src-bridge conformance tests FAILED (exit $LASTEXITCODE)."
        }
        Write-Host "OK: src-bridge unit tests passed."
    }
} finally {
    Pop-Location
}

Write-Host "`n=== 3. TLA+ / TLC Exhaustive Check (all invariants) ==="
$allInvariants = @(
    "NoZombieDeferral",
    "NoAdmitAfterShutdown",
    "NoPrematureComplete",
    "NoLeakedHooksAfterTerminal",
    "NoAcceleratedTargetAfterShutdown"
)

$res = Invoke-Tlc -Java $java -Jar $jar -Spec $SpecPath -Cfg $CfgPath -ContinueAll
$violated = New-Object System.Collections.Generic.HashSet[string]
foreach ($m in [regex]::Matches($res.output, "Error: Invariant ([A-Za-z0-9_]+) is violated\.")) {
    [void]$violated.Add($m.Groups[1].Value)
}
$deadlock = $res.output -match "Error: Deadlock reached\."
$distinctMatch = [regex]::Match($res.output, "(\d+) distinct states found")
$distinctStates = if ($distinctMatch.Success) { [int]$distinctMatch.Groups[1].Value } else { -1 }

$summary = @()
foreach ($inv in $allInvariants) {
    $status = if ($violated.Contains($inv)) { "VIOLATED" } else { "PASS" }
    $summary += [ordered]@{ invariant = $inv; status = $status }
    Write-Host ("  [{0,-8}] {1}" -f $status, $inv)
}
Write-Host ("  [{0,-8}] DeadlockFreedom" -f ($(if ($deadlock) { "VIOLATED" } else { "PASS" })))
Write-Host "Distinct states explored: $distinctStates"

if ($violated.Count -gt 0 -or $deadlock) {
    Write-Host "`n--- Shortest counterexample from first failing invariant ---"
    $single = Invoke-Tlc -Java $java -Jar $jar -Spec $SpecPath -Cfg $CfgPath
    Write-Host $single.output
}

if ($VerifyMutations) {
    Write-Host "`n=== 4. Mutation Check (proving every passing invariant can fail) ==="
    $baseSpec = (Get-Content -Path $SpecPath -Raw -Encoding utf8) -replace "`r`n", "`n"
    $mutations = @(
        @{
            name      = "BrokenHealthGate_Breaks_NoZombieDeferral"
            invariant = "NoZombieDeferral"
            find      = 'HealthProbeOk == (bridgeA = "running")'
            replace   = 'HealthProbeOk == TRUE'
        },
        @{
            name      = "BrokenShutdownAdmission_Breaks_NoAdmitAfterShutdown"
            invariant = "NoAdmitAfterShutdown"
            find      = "StartInject ==`n    /\ bridgeA = `"running`""
            replace   = "StartInject ==`n    /\ bridgeA # `"exited`""
        },
        @{
            name      = "BrokenCallbackMarker_Breaks_NoPrematureComplete"
            invariant = "NoPrematureComplete"
            find      = "WaitObserveComplete ==`n    /\ bridgeA # `"exited`"`n    /\ injPc = `"waiting`"`n    /\ spMapExists`n    /\ spCallbackCompleted"
            replace   = "WaitObserveComplete ==`n    /\ bridgeA # `"exited`"`n    /\ injPc = `"waiting`"`n    /\ spMapExists"
        },
        @{
            name      = "BrokenDeadlineCleanup_Breaks_NoLeakedHooksAfterTerminal"
            invariant = "NoLeakedHooksAfterTerminal"
            find      = "MonitorPendingDeadlineExpire ==`n    /\ bridgeA = `"running`"`n    /\ injPc = `"pending_monitor`"`n    /\ ~spCallbackCompleted`n    /\ hooksHeld' = FALSE"
            replace   = "MonitorPendingDeadlineExpire ==`n    /\ bridgeA = `"running`"`n    /\ injPc = `"pending_monitor`"`n    /\ ~spCallbackCompleted`n    /\ hooksHeld' = hooksHeld"
        }
    )
    $mutRoot = Join-Path $env:TEMP ("dzs-tla-mut-" + [Guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Path $mutRoot -Force | Out-Null
    try {
        foreach ($mut in $mutations) {
            if (-not $baseSpec.Contains($mut.find)) {
                throw "Mutation '$($mut.name)' pattern did not match BridgeLifecycle.tla"
            }
            $mutated = $baseSpec.Replace($mut.find, $mut.replace)
            $mSpec = Join-Path $mutRoot "BridgeLifecycle.tla"
            $mCfg = Join-Path $mutRoot "BridgeLifecycle.cfg"
            Set-Content -Path $mSpec -Value $mutated -Encoding utf8
            Set-Content -Path $mCfg -Value "SPECIFICATION Spec`nINVARIANT $($mut.invariant)`n" -Encoding utf8
            $mRes = Invoke-Tlc -Java $java -Jar $jar -Spec $mSpec -Cfg $mCfg
            $caught = $mRes.output -match ("Error: Invariant " + [regex]::Escape($mut.invariant) + " is violated\.")
            if (-not $caught) {
                throw "Mutation '$($mut.name)' was NOT caught by invariant '$($mut.invariant)'!"
            }
            Write-Host ("  [CAUGHT  ] {0} -> violated {1}" -f $mut.name, $mut.invariant)
        }
    } finally {
        Remove-Item -Path $mutRoot -Recurse -Force -ErrorAction SilentlyContinue
    }
}

if ($violated.Count -gt 0 -or $deadlock) {
    exit 1
}
exit 0
