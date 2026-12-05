param(
    [Parameter(Mandatory = $true)]
    [string]$ResultsDirectory
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$native = Join-Path $repo 'target/release/ai-quota-native.exe'
$cli = Join-Path $repo 'target/release/aqd.exe'
$python = (Get-Command python -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
$null = New-Item -ItemType Directory -Path $ResultsDirectory -Force
$results = (Resolve-Path -LiteralPath $ResultsDirectory).Path
$tempRoot = (Resolve-Path -LiteralPath ([IO.Path]::GetTempPath())).Path
$testDir = Join-Path $tempRoot ('aqd-wallet-' + [Guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $testDir
$original = [Environment]::GetEnvironmentVariable('AI_QUOTA_PROFILE_DIR', 'Process')
$env:AI_QUOTA_PROFILE_DIR = $testDir
$fixture = Join-Path $testDir 'fixture.json'
$statePath = Join-Path $testDir 'state.json'
$app = $null
$report = [ordered]@{ passed = $false; source = 'Synthetic balance observations via File Harness'; checks = @() }

function Send-Native {
    & $native @args | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "Desktop command failed: $($args[0])" }
}

function Read-State {
    Send-Native --state-json $statePath
    Get-Content -LiteralPath $statePath -Raw | ConvertFrom-Json
}

function Wait-Wallet([string]$Cny, [string]$Usd, [int]$Timeout) {
    # Inspect the synthetic profile via a read-only WAL connection.
    $wait = @'
import json, pathlib, sqlite3, sys, time

file, cny, usd, timeout = sys.argv[1:]
deadline = time.monotonic() + int(timeout)
with sqlite3.connect(pathlib.Path(file).as_uri() + '?mode=ro', uri=True) as db:
    while time.monotonic() < deadline:
        row = db.execute('SELECT json FROM snapshot_cache WHERE account_id = ?', ('qa-wallet',)).fetchone()
        if row:
            snapshot = json.loads(row[0])
            values = {m['id']: m['limit']['remaining'] for m in snapshot['meters']}
            if snapshot['status'] == 'healthy' and values.get('balance-cny') == cny and values.get('balance-usd') == usd:
                sys.exit(0)
        time.sleep(0.15)
sys.exit(1)
'@
    & $python -c $wait (Join-Path $testDir 'quota.db') $Cny $Usd $Timeout
    return $LASTEXITCODE -eq 0
}

function Write-Wallet([string]$Cny, [string]$Usd) {
    $at = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
    $snapshot = [ordered]@{
        schemaVersion = 1
        revision = 1
        account = @{ id = 'qa-wallet'; alias = 'QA'; name = 'QA'; provider = 'harness' }
        source = 'harness'
        status = 'healthy'
        observedAt = $at
        attemptedAt = $at
        retryAt = $null
        problem = $null
        meters = @(
            @{ id = 'balance-cny'; label = 'CNY'; kind = 'balance'; limit = @{ kind = 'balance'; unit = 'CNY'; remaining = $Cny }; reset = @{ kind = 'none' } }
            @{ id = 'balance-usd'; label = 'USD'; kind = 'balance'; limit = @{ kind = 'balance'; unit = 'USD'; remaining = $Usd }; reset = @{ kind = 'none' } }
        )
    }
    [IO.File]::WriteAllText($fixture, ($snapshot | ConvertTo-Json -Depth 7))
}

function Check([string]$Name, [bool]$Passed) {
    $report.checks += [ordered]@{ name = $Name; passed = $Passed }
    if (!$Passed) { throw "Failed: $Name" }
    Write-Host "PASS $Name"
}

function Capture([string]$Name) {
    $png = Join-Path $results "$Name.png"
    Send-Native --capture $png
    (Get-FileHash -LiteralPath $png).Hash
}

function Capture-Debit([string]$Surface) {
    $first = Capture "wallet-$Surface-debit"
    Start-Sleep -Milliseconds 300
    $second = Capture "wallet-$Surface-debit-later"
    Start-Sleep -Milliseconds 4350
    $still = Capture "wallet-$Surface-still"
    Start-Sleep -Milliseconds 350
    $repeat = Capture "wallet-$Surface-still-later"
    Check "${Surface}_debit_frames_differ_then_settle" ($first -ne $second -and $second -ne $still -and $still -eq $repeat)
}

try {
    Write-Wallet '72.96' '18.42'
    $added = & $cli harness add --id qa-wallet --name 'QA' --file $fixture --json | ConvertFrom-Json
    Check 'fixture_connected' ($LASTEXITCODE -eq 0 -and $added.ok)
    # CLI Harness defaults to five minutes. Use the app's default cadence for this synthetic account.
    $configurePoll = @'
import sqlite3, sys
with sqlite3.connect(sys.argv[1]) as db:
    assert db.execute("UPDATE account_configs SET json = json_set(json, '$.pollSeconds', 0) WHERE account_id = ?", ('qa-wallet',)).rowcount == 1
'@
    & $python -c $configurePoll (Join-Path $testDir 'quota.db')
    if ($LASTEXITCODE -ne 0) { throw 'Could not configure the isolated polling fixture' }
    $app = Start-Process -FilePath $native -ArgumentList '--dashboard' -WindowStyle Normal -PassThru
    Start-Sleep -Seconds 2
    $baseline = Read-State
    Check 'both_currencies_are_visible' ($baseline.visible -and $baseline.widgetDisplayOrder.Count -eq 2)
    $clock = [Diagnostics.Stopwatch]::StartNew()
    Write-Wallet '72.89' '18.34'
    $observed = Wait-Wallet '72.89' '18.34' 78
    Check 'default_poll_automatically_reads_updated_balance' ($observed -and $clock.Elapsed.TotalSeconds -ge 45)
    $report.automaticPollSeconds = [Math]::Round($clock.Elapsed.TotalSeconds, 1)
    Start-Sleep -Milliseconds 200
    Capture-Debit 'dashboard'

    Send-Native --widget --auto-dodge
    Send-Native --disable-click-through
    $hud = Read-State
    Check 'tray_recovery_preserves_toolbar_preference' (
        $hud.widgetPreferredInputMode -eq 'auto_dodge' -and $hud.widgetInputSuspended -and !$hud.clickThrough
    )
    Write-Wallet '72.82' '18.29'
    Send-Native --refresh
    Check 'widget_receives_the_same_wallet_observation' (Wait-Wallet '72.82' '18.29' 6)
    Start-Sleep -Milliseconds 200
    Capture-Debit 'widget'
    $report.passed = $true
} finally {
    if ($app -and !$app.HasExited) {
        Send-Native --quit
        if (!$app.WaitForExit(8000)) { throw 'The isolated test process did not exit' }
    }
    [Environment]::SetEnvironmentVariable('AI_QUOTA_PROFILE_DIR', $original, 'Process')
    [IO.File]::WriteAllText((Join-Path $results 'wallet-motion-e2e.json'), ($report | ConvertTo-Json -Depth 6))
    if ($report.passed -and (Resolve-Path -LiteralPath $testDir).Path -eq $testDir) {
        Remove-Item -LiteralPath $testDir -Recurse
    }
}
