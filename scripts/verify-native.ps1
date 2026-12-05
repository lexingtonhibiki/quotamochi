param(
    [string]$ExePath,
    [string]$TuiPath,
    [string]$ResultsDirectory,
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
if (!$ExePath) { $ExePath = Join-Path $repo 'target/release/ai-quota-native.exe' }
if (!$TuiPath) { $TuiPath = Join-Path $repo 'target/release/ai-quota-tui.exe' }
$resultsPath = if ($ResultsDirectory) { $ResultsDirectory } else { Join-Path $repo 'results/native' }
New-Item -ItemType Directory -Path $resultsPath -Force | Out-Null
$resultsPath = (Resolve-Path -LiteralPath $resultsPath).Path

$thresholds = [ordered]@{
    trayColdPeakPrivateMiBMax = 15.0
    trayAfterClosePeakPrivateMiBMax = 15.0
    widgetPeakPrivateMiBMax = 60.0
    dashboardPeakPrivateMiBMax = 80.0
    themePeakPrivateMiBMax = 80.0
    idleCpuSingleCorePctMax = 0.5
    childProcessCountMax = 0
    recreateCountMin = 2
}
$glPattern = 'opengl32|nvoglv|igxelpicd|ig9icd|ig11icd|igc|atio6axx|atig6pxx|d3d|dxgi|vulkan'

$runId = [Guid]::NewGuid().ToString('N')
$profileTmp = Join-Path $resultsPath "final-profile-$runId.tmp"
$e2eTmp = Join-Path $resultsPath "e2e-profile-$runId.tmp"
$statePath = Join-Path $profileTmp 'state.json'
$oldProfile = [Environment]::GetEnvironmentVariable('AI_QUOTA_PROFILE_DIR', 'Process')
$app = $null
$clock = [Diagnostics.Stopwatch]::StartNew()

$profile = [ordered]@{
    measuredAtUtc = [DateTime]::UtcNow.ToString('o')
    executable = $ExePath
    sha256 = $null
    fileSizeBytes = $null
    startupToTrayMs = $null
    appStartupToTrayMs = $null
    trayAttached = $null
    firstFrameMs = $null
    warmupMs = 4000
    sampleIntervalMs = 2000
    sampleCount = 5
    stages = [ordered]@{}
    thresholds = $thresholds
    evaluation = [ordered]@{}
    exitCode = $null
    passed = $false
    error = $null
}

$e2e = [ordered]@{
    measuredAtUtc = [DateTime]::UtcNow.ToString('o')
    checks = @()
    passed = $false
    error = $null
}

function Start-Exe([string]$Bin, [string[]]$Options) {
    $arguments = ($Options | ForEach-Object {
        if ($_ -match '^--[a-z-]+$') { $_ } else { '"' + $_ + '"' }
    }) -join ' '
    $info = New-Object Diagnostics.ProcessStartInfo
    $info.FileName = $Bin
    $info.Arguments = $arguments
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $info.StandardOutputEncoding = [Text.Encoding]::UTF8
    $info.StandardErrorEncoding = [Text.Encoding]::UTF8
    return [Diagnostics.Process]::Start($info)
}

function Invoke-Exe([string]$Bin, [string[]]$Options) {
    $client = Start-Exe $Bin $Options
    try {
        if (!$client.WaitForExit(15000)) {
            Stop-Process -InputObject $client -Force
            throw "Timed out waiting for IPC/CLI ($($Options -join ' '))"
        }
        return @{
            code = $client.ExitCode
            stdout = $client.StandardOutput.ReadToEnd().Trim()
            error = $client.StandardError.ReadToEnd().Trim()
        }
    } finally {
        $client.Dispose()
    }
}

function Send-Native([string[]]$Options) {
    $result = Invoke-Exe $ExePath $Options
    if ($result.code -ne 0) {
        throw "Native command $($Options -join ' ') exited with code $($result.code). $($result.error)"
    }
    return $result
}

function Read-State([string]$Path) {
    Send-Native @('--state-json', $Path) | Out-Null
    Get-Content -LiteralPath $Path -Raw | ConvertFrom-Json
}

function Measure-Gpu([int]$ProcessId) {
    $gpu = @{ dedicated = $null; shared = $null }
    try {
        $paths = @(
            "\GPU Process Memory(*pid_$($ProcessId)_*)\Dedicated Usage",
            "\GPU Process Memory(*pid_$($ProcessId)_*)\Shared Usage"
        )
        $counters = Get-Counter -Counter $paths -ErrorAction Stop
        foreach ($kind in @('dedicated', 'shared')) {
            $values = @($counters.CounterSamples | Where-Object {
                $_.Path -like "*\$kind usage" -and $_.Status -in @(0, 1)
            })
            if ($values.Count) {
                $gpu[$kind] = [long](($values | Measure-Object -Property CookedValue -Sum).Sum)
            }
        }
    } catch { }
    return $gpu
}

function Measure-Stage([string]$Name, $State, [double]$MaxPrivateMiB, [bool]$Cold = $false) {
    Write-Host "Profiling $Name (4 s warmup, 5 samples)"
    $stage = [ordered]@{ state = $State; samples = @(); frameCountAfter = $null; summary = $null }
    $profile.stages[$Name] = $stage
    Start-Sleep -Milliseconds $profile.warmupMs
    $firstAt = $clock.Elapsed.TotalMilliseconds
    for ($i = 0; $i -lt $profile.sampleCount; $i++) {
        $wait = $firstAt + $profile.sampleIntervalMs * $i - $clock.Elapsed.TotalMilliseconds
        if ($wait -gt 0) { Start-Sleep -Milliseconds ([int][Math]::Ceiling($wait)) }
        $app.Refresh()
        if ($app.HasExited) { throw "Native process exited during $Name with code $($app.ExitCode)" }
        $timestamp = $clock.Elapsed.TotalMilliseconds
        $cpu = $app.TotalProcessorTime.TotalMilliseconds
        $private = $app.PrivateMemorySize64
        $working = $app.WorkingSet64
        $modules = @($app.Modules | Where-Object { $_.ModuleName -match $glPattern } |
            Select-Object -ExpandProperty ModuleName | Sort-Object -Unique)
        $children = @(Get-CimInstance -ClassName Win32_Process -Filter "ParentProcessId = $($app.Id)").Count
        $gpu = Measure-Gpu $app.Id
        $stage.samples += [ordered]@{
            timestampMs = $timestamp
            privateBytes = $private
            workingSetBytes = $working
            cpuMs = $cpu
            childProcessCount = $children
            gpuDedicatedBytes = $gpu.dedicated
            gpuSharedBytes = $gpu.shared
            loadedGlModules = $modules
        }
    }
    $stage.frameCountAfter = (Read-State $statePath).frameCount
    $first = $stage.samples[0]
    $last = $stage.samples[-1]
    $peakPrivate = ($stage.samples | ForEach-Object { $_.privateBytes } | Measure-Object -Maximum).Maximum / 1MB
    $peakWorking = ($stage.samples | ForEach-Object { $_.workingSetBytes } | Measure-Object -Maximum).Maximum / 1MB
    $peakChildren = ($stage.samples | ForEach-Object { $_.childProcessCount } | Measure-Object -Maximum).Maximum
    $wall = $last.timestampMs - $first.timestampMs
    $cpuPct = 100 * ($last.cpuMs - $first.cpuMs) / $wall
    $glModules = @($stage.samples | ForEach-Object { $_.loadedGlModules } | Sort-Object -Unique)
    $stage.summary = [ordered]@{
        privatePeakMiB = $peakPrivate
        privateFinalMiB = $last.privateBytes / 1MB
        workingSetPeakMiB = $peakWorking
        workingSetFinalMiB = $last.workingSetBytes / 1MB
        cpuSingleCorePct = $cpuPct
        measurementWindowMs = $wall
        childProcessCountMax = $peakChildren
        loadedGlModules = $glModules
    }
    $checks = [ordered]@{
        privatePeakMiBMax = $MaxPrivateMiB
        privateBytesPassed = $peakPrivate -le $MaxPrivateMiB
        idleCpuPassed = $cpuPct -le $thresholds.idleCpuSingleCorePctMax
        childProcessCountPassed = $peakChildren -le $thresholds.childProcessCountMax
        coldGlModulesPassed = if ($Cold) {
            @($glModules | Where-Object { $_ -match 'opengl32|nvoglv|igxelpicd|ig9icd|ig11icd|igc|atio6axx|atig6pxx' }).Count -eq 0
        } else { $null }
    }
    $checks.passed = $checks.privateBytesPassed -and $checks.idleCpuPassed -and
        $checks.childProcessCountPassed -and (!$Cold -or $checks.coldGlModulesPassed)
    $profile.evaluation[$Name] = $checks
}

function Stop-AppProcess($Proc, [switch]$RecordExit) {
    if ($null -eq $Proc) { return }
    if (!$Proc.HasExited) {
        $null = Invoke-Exe $ExePath @('--quit')
    }
    if (!$Proc.WaitForExit(10000)) {
        Stop-Process -InputObject $Proc -Force
        throw 'Native process did not exit after --quit'
    }
    if ($RecordExit) { $profile.exitCode = $Proc.ExitCode }
    if ($Proc.ExitCode -ne 0) { throw "Native process exited with code $($Proc.ExitCode)" }
}

function Wait-TrayReady([string]$Dir, [string]$JsonPath, [bool]$Demo = $false) {
    $env:AI_QUOTA_PROFILE_DIR = $Dir
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $options = if ($Demo) { @('--demo', '--stop-preview', '--tray') } else { @('--tray') }
    $proc = Start-Exe $ExePath $options
    do {
        if ($proc.HasExited) {
            $detail = $proc.StandardError.ReadToEnd().Trim()
            throw "Native tray exited prematurely with code $($proc.ExitCode). $detail"
        }
        $ready = (Invoke-Exe $ExePath @('--state-json', $JsonPath)).code -eq 0
        if (!$ready) { Start-Sleep -Milliseconds 50 }
    } until ($ready -or $sw.Elapsed.TotalSeconds -ge 15)
    if (!$ready) {
        Stop-Process -InputObject $proc -Force
        throw 'Native tray did not become ready within 15 seconds'
    }
    return @{ proc = $proc; elapsedMs = $sw.Elapsed.TotalMilliseconds }
}

function Record-Check([string]$Name, [bool]$Ok, [string]$Detail) {
    $e2e.checks += [ordered]@{ name = $Name; passed = $Ok; detail = $Detail }
    if (!$Ok) { throw "E2E check '$Name' failed: $Detail" }
    Write-Host "E2E PASS: $Name ($Detail)"
}

try {
    if (!$SkipBuild) {
        Push-Location -LiteralPath $repo
        try {
            cargo build --locked --release -p ai-quota-native -p ai-quota-tui
            if ($LASTEXITCODE -ne 0) { throw "cargo build exited with code $LASTEXITCODE" }
        } finally {
            Pop-Location
        }
    }
    if (!(Test-Path -LiteralPath $ExePath -PathType Leaf)) { throw "Executable missing at $ExePath" }
    if (!(Test-Path -LiteralPath $TuiPath -PathType Leaf)) { throw "TUI executable missing at $TuiPath" }
    $ExePath = (Resolve-Path -LiteralPath $ExePath).Path
    $TuiPath = (Resolve-Path -LiteralPath $TuiPath).Path
    $profile.executable = $ExePath
    $profile.sha256 = (Get-FileHash -LiteralPath $ExePath -Algorithm SHA256).Hash.ToLowerInvariant()
    $profile.fileSizeBytes = (Get-Item -LiteralPath $ExePath).Length

    # === Part A: Final 6-State Performance Profiling & Screenshots ===
    New-Item -ItemType Directory -Path $profileTmp | Out-Null

    $boot = Wait-TrayReady $profileTmp $statePath $true
    $app = $boot.proc
    $profile.startupToTrayMs = $boot.elapsedMs
    $state = Get-Content -LiteralPath $statePath -Raw | ConvertFrom-Json
    if ($state.view -ne 'tray' -or $state.visible -ne $false -or $state.recreateCount -ne 0 -or $state.accountsCount -ne 8) {
        throw "Unexpected tray_cold state: $($state | ConvertTo-Json -Compress)"
    }
    $profile.appStartupToTrayMs = $state.startupToTrayMs
    $profile.trayAttached = [bool]$state.trayAttached
    Measure-Stage 'tray_cold' $state $thresholds.trayColdPeakPrivateMiBMax $true

    foreach ($stage in @(
        @{ view = 'widget'; max = $thresholds.widgetPeakPrivateMiBMax },
        @{ view = 'dashboard'; max = $thresholds.dashboardPeakPrivateMiBMax },
        @{ view = 'theme'; max = $thresholds.themePeakPrivateMiBMax }
    )) {
        $v = $stage.view
        $open = @("--$v")
        if ($v -eq 'theme') { $open += '--stop-preview' }
        Send-Native ($open + @('--capture', (Join-Path $resultsPath "final-$v.png"))) | Out-Null
        $state = Read-State $statePath
        if ($state.view -ne $v -or $state.recreateCount -ne 1) {
            throw "Unexpected state for ${v}: $($state | ConvertTo-Json -Compress)"
        }
        if ($v -eq 'widget') { $profile.firstFrameMs = $state.firstFrameMs }
        Measure-Stage $v $state $stage.max
    }

    # Capture Accounts view screenshot as well
    Send-Native @('--accounts', '--capture', (Join-Path $resultsPath 'final-accounts.png')) | Out-Null
    $acctState = Read-State $statePath
    if ($acctState.view -ne 'accounts') { throw "Unexpected accounts view state" }

    Send-Native @('--close') | Out-Null
    Start-Sleep -Seconds 3
    $state = Read-State $statePath
    if ($state.view -ne 'tray' -or $state.visible -ne $false) { throw "Window did not close to tray" }
    Measure-Stage 'tray_after_close' $state $thresholds.trayAfterClosePeakPrivateMiBMax

    Send-Native @('--widget') | Out-Null
    $state = Read-State $statePath
    if ($state.view -ne 'widget' -or $state.recreateCount -lt 2) { throw "Widget did not recreate" }
    $profile.evaluation.recreateCountPassed = $state.recreateCount -ge $thresholds.recreateCountMin
    Measure-Stage 'widget_recreated' $state $thresholds.widgetPeakPrivateMiBMax

    Stop-AppProcess $app -RecordExit
    $app.Dispose()
    $app = $null

    $profile.passed = $profile.evaluation.recreateCountPassed -and
        @($profile.evaluation.Values | Where-Object { $_ -is [System.Collections.IDictionary] -and !$_.passed }).Count -eq 0
    if (!$profile.passed) { $profile.error = 'One or more final profiling thresholds failed.' }

    # === Part B: Functional E2E Gates ===
    New-Item -ItemType Directory -Path $e2eTmp | Out-Null
    $e2eState = Join-Path $e2eTmp 'state.json'
    $boot2 = Wait-TrayReady $e2eTmp $e2eState
    $app = $boot2.proc

    $normal = Read-State $e2eState
    Record-Check 'auto_dodge_default' ($normal.widgetInputMode -eq 'auto_dodge' -and $normal.widgetKeyWake) "mode=$($normal.widgetInputMode) wake=$($normal.widgetKeyWake)"
    Send-Native @('--demo') | Out-Null
    $s0 = Read-State $e2eState
    Record-Check 'tray_initial_state' ($normal.view -eq 'tray' -and $normal.dataMode -eq 'configured' -and $normal.accountsCount -eq 0 -and $normal.themeLowThreshold -eq 10 -and $s0.accountsCount -eq 8 -and $s0.dataMode -eq 'mock') "normal=$($normal.accountsCount) demo=$($s0.accountsCount) low=$($normal.themeLowThreshold)"

    # 2. Single-instance IPC forwarding
    $fwd = Invoke-Exe $ExePath @('--dashboard')
    $s1 = Read-State $e2eState
    Record-Check 'single_instance_ipc_forward' ($fwd.code -eq 0 -and $s1.pid -eq $s0.pid -and $s1.view -eq 'dashboard') "pid=$($s1.pid) view=$($s1.view)"

    # 3. Valid theme import
    $validTheme = @{
        version = 1
        accent = '#72ddbb'
        background = '#0e1817'
        surface = '#152320'
        density = 'compact'
        valueMode = 'percent'
        showCountdown = $true
        lowThreshold = 22
    } | ConvertTo-Json
    $validPath = Join-Path $e2eTmp 'valid-theme.json'
    [IO.File]::WriteAllText($validPath, $validTheme)
    Send-Native @('--import-theme', $validPath, '--theme') | Out-Null
    $s2 = Read-State $e2eState
    Record-Check 'valid_theme_import' ($s2.accent -eq '#72ddbb' -and $s2.themeDensity -eq 'compact' -and $s2.themeLowThreshold -eq 22) "accent=$($s2.accent) density=$($s2.themeDensity) low=$($s2.themeLowThreshold)"

    # 4. Invalid theme rejection (low contrast + malformed syntax) must exit non-zero and preserve valid theme
    $badThemePath = Join-Path $e2eTmp 'bad-contrast.json'
    [IO.File]::WriteAllText($badThemePath, ($validTheme -replace '#72ddbb', '#100000'))
    $badRes1 = Invoke-Exe $ExePath @('--import-theme', $badThemePath)
    $malformedPath = Join-Path $e2eTmp 'malformed.json'
    [IO.File]::WriteAllText($malformedPath, '{ invalid json')
    $badRes2 = Invoke-Exe $ExePath @('--import-theme', $malformedPath)
    $s3 = Read-State $e2eState
    Record-Check 'invalid_theme_rejected_preserves_prior' ($badRes1.code -ne 0 -and $badRes2.code -ne 0 -and $s3.accent -eq '#72ddbb') "codes=$($badRes1.code),$($badRes2.code) accent=$($s3.accent)"

    # 5. Theme export
    $exportPath = Join-Path $e2eTmp 'exported-theme.json'
    Send-Native @('--export-theme', $exportPath) | Out-Null
    $exported = Get-Content -LiteralPath $exportPath -Raw | ConvertFrom-Json
    Record-Check 'theme_export_roundtrip' ($exported.version -eq 1 -and $exported.accent -eq '#72ddbb' -and $exported.lowThreshold -eq 22) "exported accent=$($exported.accent)"

    $layoutPath = Join-Path $e2eTmp 'layout.json'
    $assetPath = Join-Path $e2eTmp 'preview.png'
    [IO.File]::WriteAllBytes($assetPath, [Convert]::FromBase64String('iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAIAAAAmkwkpAAAAE0lEQVR4nGNMz1rLAANMcBZeDgBLWgGGPzHkXAAAAABJRU5ErkJggg=='))
    [IO.File]::WriteAllText($layoutPath, '{"version":1,"dashboard":["accounts"],"showMonthly":false,"accountColors":{"oc-1":[47,106,190]},"widget":{"width":384,"height":112,"opacity":81},"background":{"png":"preview.png","opacity":18}}')
    Send-Native @('--import-layout', $layoutPath, '--widget') | Out-Null
    $layoutState = Read-State $e2eState
    $layoutPng = Join-Path $e2eTmp 'layout-widget.png'
    Send-Native @('--capture', $layoutPng) | Out-Null
    [IO.File]::WriteAllText($layoutPath, '{"version":1,"widget":{"opacity":7}}')
    $badLayout = Invoke-Exe $ExePath @('--import-layout', $layoutPath)
    $afterBadLayout = Read-State $e2eState
    Record-Check 'layout_hot_apply_and_png' ($layoutState.view -eq 'widget' -and $layoutState.widgetWidth -eq 384 -and $layoutState.widgetHeight -eq 112 -and $layoutState.widgetOpacity -eq 81 -and $layoutState.backgroundLoaded -and $layoutState.showMonthly -eq $false -and $layoutState.accountColors -eq 1 -and (Test-Path -LiteralPath $layoutPng) -and $badLayout.code -ne 0 -and $afterBadLayout.widgetOpacity -eq 81) "widget=$($layoutState.widgetWidth)x$($layoutState.widgetHeight) opacity=$($layoutState.widgetOpacity) png=$($layoutState.backgroundLoaded) month=$($layoutState.showMonthly) colors=$($layoutState.accountColors) invalid=$($badLayout.code)"

    $mainReference = Join-Path $e2eTmp 'main-size.png'
    $appearanceCapture = Join-Path $resultsPath 'widget-settings-en.png'
    Send-Native @('--dashboard', '--capture', $mainReference) | Out-Null
    Send-Native @('--widget-settings', '--language', 'en', '--capture', $appearanceCapture) | Out-Null
    $english = Read-State $e2eState
    Record-Check 'widget_settings_opens_and_switches_language' ($english.view -eq 'widget-settings' -and $english.language -eq 'english' -and !$english.clickThrough) "view=$($english.view) language=$($english.language)"
    $mainSize = ([IO.File]::ReadAllBytes($mainReference)[16..23] -join ',')
    $appearanceSize = ([IO.File]::ReadAllBytes($appearanceCapture)[16..23] -join ',')
    Record-Check 'appearance_inherits_main_window_size' ($mainSize -eq $appearanceSize) "dashboard and appearance share PNG IHDR dimensions"
    $roundTripsOk = $true
    for ($trip = 0; $trip -lt 3; $trip++) {
        Send-Native @('--widget') | Out-Null
        $hud = Read-State $e2eState
        Send-Native @('--widget-settings', '--stop-preview') | Out-Null
        $studio = Read-State $e2eState
        $roundTripsOk = $roundTripsOk -and $hud.view -eq 'widget' -and $studio.view -eq 'widget-settings' -and
            $hud.recreateCount -eq $english.recreateCount -and $studio.recreateCount -eq $english.recreateCount -and
            $hud.widgetWidth -eq $layoutState.widgetWidth -and $hud.widgetHeight -eq $layoutState.widgetHeight -and
            $hud.widgetOpacity -eq $layoutState.widgetOpacity -and !$studio.clickThrough
    }
    Record-Check 'widget_and_main_settings_round_trip' $roundTripsOk "three round trips through the same renderer, HUD size and opacity retained"
    $effectPath = Join-Path $e2eTmp 'effects.json'
    Send-Native @('--export-effects', $effectPath) | Out-Null
    $preset = Get-Content -LiteralPath $effectPath -Raw | ConvertFrom-Json
    $preset.style = 'embers'
    $preset.sensitivity = 175
    $preset.particles = 12
    $preset | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $effectPath -Encoding UTF8
    Send-Native @('--import-effects', $effectPath) | Out-Null
    $preset.particles = 25
    $preset | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $effectPath -Encoding UTF8
    $invalid = Invoke-Exe $ExePath @('--import-effects', $effectPath)
    Send-Native @('--export-effects', $effectPath) | Out-Null
    $export = Get-Content -LiteralPath $effectPath -Raw | ConvertFrom-Json
    Record-Check 'effect_presets_round_trip_and_invalid_rollback' ($invalid.code -ne 0 -and $export.style -eq 'embers' -and $export.sensitivity -eq 175 -and $export.particles -eq 12) "style=$($export.style) sensitivity=$($export.sensitivity) invalid=$($invalid.code)"

    # 6. Full process restart preserves SQLite theme state
    Stop-AppProcess $app
    $app.Dispose()
    $app = $null
    $boot3 = Wait-TrayReady $e2eTmp $e2eState
    $app = $boot3.proc
    $s4 = Read-State $e2eState
    Record-Check 'sqlite_persistence_across_restart' ($s4.accent -eq '#72ddbb' -and $s4.themeDensity -eq 'compact' -and (Test-Path (Join-Path $e2eTmp 'quota.db'))) "restored accent=$($s4.accent) newPid=$($s4.pid)"

    Record-Check 'layout_survives_restart' ($s4.widgetWidth -eq 384 -and $s4.widgetHeight -eq 112 -and $s4.widgetOpacity -eq 81 -and $s4.backgroundLoaded -and $s4.showMonthly -eq $false -and $s4.accountColors -eq 1) "widget=$($s4.widgetWidth)x$($s4.widgetHeight) opacity=$($s4.widgetOpacity) png=$($s4.backgroundLoaded) month=$($s4.showMonthly) colors=$($s4.accountColors)"
    Record-Check 'demo_is_session_only' ($s4.dataMode -eq 'configured' -and $s4.accountsCount -eq 0) "mode=$($s4.dataMode) accounts=$($s4.accountsCount)"
    Send-Native @('--export-effects', $effectPath) | Out-Null
    $restoredPreset = Get-Content -LiteralPath $effectPath -Raw | ConvertFrom-Json
    Record-Check 'language_and_effect_preset_survive_restart' ($s4.language -eq 'english' -and $restoredPreset.style -eq 'embers' -and $restoredPreset.sensitivity -eq 175) "language=$($s4.language) style=$($restoredPreset.style)"
    Record-Check 'three_day_schedule_survives_restart' ($s4.themeRotationEnabled -and $s4.themeRotationDays -eq 3 -and ([DateTime]$s4.themeRotationAt -gt [DateTime]::UtcNow.AddDays(2)) -and ($s4.themeRotationAt -eq $s2.themeRotationAt)) "next=$($s4.themeRotationAt) preset=$($s4.themePreset)"

    Send-Native @('--motion', 'full', '--widget-settings') | Out-Null
    Start-Sleep -Milliseconds 350
    $automatic = Read-State $e2eState
    Send-Native @('--stop-preview') | Out-Null
    Start-Sleep -Milliseconds 250
    $paused = Read-State $e2eState
    Record-Check 'studio_preview_autoplays_and_can_pause' ($automatic.burnActive -and !$paused.burnActive) "autoplay=$($automatic.burnActive) paused=$(!$paused.burnActive)"

    Send-Native @('--theme', '--preview-burn') | Out-Null
    $burnStart = Read-State $e2eState
    Start-Sleep -Milliseconds 1100
    $burnHeld = Read-State $e2eState
    $previewDeadline = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 120
        $burnEnd = Read-State $e2eState
    } while ($burnEnd.burnActive -and $previewDeadline.Elapsed.TotalSeconds -lt 6)
    Start-Sleep -Milliseconds 260
    $burnSettled = Read-State $e2eState
    Record-Check 'burn_preview_holds_then_settles' ($burnHeld.burnActive -and !$burnEnd.burnActive -and $burnHeld.frameCount -gt $burnStart.frameCount -and $burnEnd.frameCount -gt $burnHeld.frameCount -and $burnEnd.frameCount -eq $burnSettled.frameCount) "active=$($burnHeld.burnActive) -> $($burnEnd.burnActive) frames=$($burnStart.frameCount) -> $($burnHeld.frameCount) -> $($burnEnd.frameCount) -> $($burnSettled.frameCount)"

    Send-Native @('--demo', '--widget') | Out-Null
    Start-Sleep -Milliseconds 650
    $demoBurn = Read-State $e2eState
    Send-Native @('--capture', (Join-Path $resultsPath 'hud-burn-en.png')) | Out-Null
    Send-Native @('--stop-preview') | Out-Null
    Start-Sleep -Milliseconds 350
    $demoStop = Read-State $e2eState
    Send-Native @('--configured') | Out-Null
    Record-Check 'demo_widget_renders_burn_and_stops' ($demoBurn.burnActive -and $demoBurn.frameCount -lt $demoStop.frameCount -and !$demoStop.burnActive -and $demoStop.dataMode -eq 'mock') "demo=$($demoBurn.burnActive) stopped=$(!$demoStop.burnActive)"

    # Only max strength creates a native spark layer outside the widget.
    $sparkPreset = Get-Content -LiteralPath $effectPath -Raw | ConvertFrom-Json
    $sparkPreset.style = 'sparks'
    $sparkPreset.particles = 24
    $sparkPreset.spread = 100
    $sparkPresetPath = Join-Path $e2eTmp 'spark-preset.json'
    $sparkPreset.intensity = 149
    [IO.File]::WriteAllText($sparkPresetPath, ($sparkPreset | ConvertTo-Json -Depth 6))
    Send-Native @('--demo', '--widget', '--import-effects', $sparkPresetPath, '--preview-burn') | Out-Null
    Start-Sleep -Milliseconds 420
    $inBounds = Read-State $e2eState
    $sparkPreset.intensity = 150
    [IO.File]::WriteAllText($sparkPresetPath, ($sparkPreset | ConvertTo-Json -Depth 6))
    Send-Native @('--import-effects', $sparkPresetPath, '--preview-burn') | Out-Null
    Start-Sleep -Milliseconds 420
    $spill = Read-State $e2eState
    Send-Native @('--capture', (Join-Path $resultsPath 'hud-max-sparks.png')) | Out-Null
    Send-Native @('--motion', 'reduced') | Out-Null
    Start-Sleep -Milliseconds 250
    $reduced = Read-State $e2eState
    Send-Native @('--motion', 'full', '--preview-burn') | Out-Null
    Start-Sleep -Milliseconds 350
    $resumed = Read-State $e2eState
    Send-Native @('--stop-preview', '--configured') | Out-Null
    Start-Sleep -Milliseconds 350
    $settled = Read-State $e2eState
    Record-Check 'max_sparks_spill_only_while_animating' ($inBounds.burnActive -and !$inBounds.sparkSpillActive -and $spill.sparkSpillActive -and !$reduced.sparkSpillActive -and $resumed.sparkSpillActive -and !$settled.sparkSpillActive) "149%=$($inBounds.sparkSpillActive) 150%=$($spill.sparkSpillActive) reduced=$($reduced.sparkSpillActive) resumed=$($resumed.sparkSpillActive) stopped=$($settled.sparkSpillActive)"
    Send-Native @('--import-effects', $effectPath) | Out-Null

    Send-Native @('--rotate-theme') | Out-Null
    $rotated = Read-State $e2eState
    Record-Check 'random_theme_rotation_excludes_current_and_keeps_settings' (($rotated.themePreset -ne $s4.themePreset) -and ($rotated.configuredAccountsCount -eq $s4.configuredAccountsCount) -and ($rotated.themeLowThreshold -eq $s4.themeLowThreshold) -and ($rotated.widgetOpacity -eq $s4.widgetOpacity)) "preset=$($s4.themePreset) -> $($rotated.themePreset), next=$($rotated.themeRotationAt)"

    # 7. Click-through affects only the widget, with explicit tray/CLI recovery.
    Send-Native @('--widget', '--click-through') | Out-Null
    $s5 = Read-State $e2eState
    Send-Native @('--disable-click-through') | Out-Null
    $s6 = Read-State $e2eState
    Send-Native @('--click-through') | Out-Null
    Send-Native @('--dashboard') | Out-Null
    $s7 = Read-State $e2eState
    Record-Check 'click_through_enable_and_recovery' ($s5.clickThrough -eq $true -and $s6.clickThrough -eq $false -and $s7.clickThrough -eq $false -and $s7.view -eq 'dashboard') "on=$($s5.clickThrough) disabled=$($s6.clickThrough) afterSwitch=$($s7.clickThrough)"

    Send-Native @('--widget', '--auto-dodge') | Out-Null
    $auto = Read-State $e2eState
    Record-Check 'auto_dodge_is_pass_through_before_hover' ($auto.clickThrough -and $auto.widgetInputMode -eq 'auto_dodge' -and !$auto.widgetToolbar -and !$auto.widgetAwake) "mode=$($auto.widgetInputMode) pass=$($auto.clickThrough) toolbar=$($auto.widgetToolbar)"

    Send-Native @('--lock-click-through') | Out-Null
    $locked = Read-State $e2eState
    Stop-AppProcess $app
    $app.Dispose()
    $app = $null
    $lockBoot = Wait-TrayReady $e2eTmp $e2eState
    $app = $lockBoot.proc
    Send-Native @('--widget') | Out-Null
    $restored = Read-State $e2eState
    Send-Native @('--disable-click-through') | Out-Null
    $unlocked = Read-State $e2eState
    Record-Check 'pure_display_persists_without_an_input_timer' ($locked.clickThrough -and !$locked.widgetKeyWake -and !$locked.widgetInputTimer -and $restored.clickThrough -and !$restored.widgetKeyWake -and !$restored.widgetInputTimer -and !$unlocked.clickThrough -and $unlocked.widgetInputMode -eq 'interactive') "lock=$($locked.clickThrough) restored=$($restored.clickThrough) inputTimer=$($restored.widgetInputTimer) recovered=$($unlocked.widgetInputMode)"

    # 8. Refresh increments sequence
    Send-Native @('--demo') | Out-Null
    $seqBefore = (Read-State $e2eState).sequence
    Send-Native @('--refresh') | Out-Null
    $s8 = Read-State $e2eState
    Record-Check 'refresh_sequence_increment' ($s8.sequence -gt $seqBefore) "seq $seqBefore -> $($s8.sequence)"

    # 9. Standalone Ratatui TUI smoke test
    $tuiRes = Invoke-Exe $TuiPath @('--once')
    $tuiDemo = Invoke-Exe $TuiPath @('--demo', '--once')
    Record-Check 'tui_once_smoke' ($tuiRes.code -eq 0 -and $tuiRes.stdout -match 'QuotaMochi TUI \[Configured\] \(0 accounts' -and $tuiDemo.code -eq 0 -and $tuiDemo.stdout -match 'QuotaMochi TUI \[Mock\]' -and $tuiDemo.stdout -match 'oc-1' -and $tuiDemo.stdout -match '\$18\.42') "normal=$($tuiRes.code) demo=$($tuiDemo.code)"

    Stop-AppProcess $app
    $app.Dispose()
    $app = $null
    $e2e.passed = $true
} catch {
    $err = $_.Exception.Message
    if ($null -eq $profile.error -and !$profile.passed) { $profile.error = $err }
    $e2e.error = $err
} finally {
    if ($null -ne $app) {
        try {
            if (!$app.HasExited) { Stop-AppProcess $app }
        } catch {
            if (!$app.HasExited) {
                Stop-Process -InputObject $app -Force
                $null = $app.WaitForExit(3000)
            }
        } finally {
            $app.Dispose()
        }
    }
    [Environment]::SetEnvironmentVariable('AI_QUOTA_PROFILE_DIR', $oldProfile, 'Process')
    foreach ($tmp in @($profileTmp, $e2eTmp)) {
        $dir = Get-Item -LiteralPath $tmp -ErrorAction SilentlyContinue
        if (!$dir -or !$dir.PSIsContainer -or $dir.Attributes -band [IO.FileAttributes]::ReparsePoint) { continue }
        if ($dir.Parent.FullName -eq $resultsPath) {
            Remove-Item -LiteralPath $dir.FullName -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
    [IO.File]::WriteAllText((Join-Path $resultsPath 'final-profile.json'), ($profile | ConvertTo-Json -Depth 12))
    [IO.File]::WriteAllText((Join-Path $resultsPath 'e2e-report.json'), ($e2e | ConvertTo-Json -Depth 10))
    $report = @(
        '# QuotaMochi Final Release Profile', '',
        "- UTC run time: $($profile.measuredAtUtc)",
        "- Executable SHA-256: $($profile.sha256)",
        "- Executable size: $($profile.fileSizeBytes) bytes ($([Math]::Round($profile.fileSizeBytes / 1MB, 2)) MiB)",
        "- Process exit code: $($profile.exitCode)",
        "- Result: $(if ($profile.passed) { 'PASS' } elseif ($profile.error) { 'INCOMPLETE' } else { 'FAIL' })"
    )
    if ($null -ne $profile.startupToTrayMs) {
        $trayNote = if ($profile.trayAttached -eq $false) { ' (isolated desktop without Shell_TrayWnd)' } else { '' }
        $report += @(
            "- Native tray attached: $($profile.trayAttached)$trayNote",
            "- Tray ready (spawn to IPC): $($profile.startupToTrayMs) ms",
            "- Tray ready (in app): $($profile.appStartupToTrayMs) ms"
        )
    }
    if ($null -ne $profile.firstFrameMs) { $report += "- First widget frame: $($profile.firstFrameMs) ms" }
    if ($profile.stages.Count) {
        $report += @(
            '',
            '| State | Private peak / final MiB | Working set peak / final MiB | Single-core CPU % | Peak children | GL modules | Thresholds |',
            '| --- | ---: | ---: | ---: | ---: | --- | --- |'
        )
        foreach ($name in $profile.stages.Keys) {
            $s = $profile.stages[$name].summary
            if ($null -eq $s) { continue }
            $modules = if ($s.loadedGlModules.Count) { $s.loadedGlModules -join ', ' } else { 'None' }
            $verdict = if ($profile.evaluation[$name].passed) { 'PASS' } else { 'FAIL' }
            $report += '| {0} | {1:N2} / {2:N2} | {3:N2} / {4:N2} | {5:N3} | {6} | {7} | {8} |' -f
                $name, $s.privatePeakMiB, $s.privateFinalMiB, $s.workingSetPeakMiB, $s.workingSetFinalMiB,
                $s.cpuSingleCorePct, $s.childProcessCountMax, $modules, $verdict
        }
    }
    if ($profile.error) { $report += @('', "Error: $($profile.error)") }
    [IO.File]::WriteAllLines((Join-Path $resultsPath 'final-report.md'), [string[]]$report)
}

if ($profile.error) { throw $profile.error }
if ($e2e.error) { throw $e2e.error }
if (!$profile.passed -or !$e2e.passed) { throw 'Verification failed.' }
Write-Host 'ALL FINAL PROFILING AND E2E GATES PASSED!'
