param(
    [string]$ReportPath
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$bin = Join-Path $repo 'target/release'
$native = Join-Path $bin 'ai-quota-native.exe'
$tui = Join-Path $bin 'ai-quota-tui.exe'
$cli = Join-Path $bin 'aqd.exe'
$tempRoot = (Resolve-Path -LiteralPath ([IO.Path]::GetTempPath())).Path
$testDir = Join-Path $tempRoot ('aqd-display-' + [Guid]::NewGuid().ToString('N'))
$previous = [Environment]::GetEnvironmentVariable('AI_QUOTA_PROFILE_DIR', 'Process')
$result = [ordered]@{ passed = $false; source = 'synthetic fixture via File Harness'; checks = @(); error = $null }
$app = $null

function Check([string]$Name, [bool]$Ok) {
    $result.checks += [ordered]@{ name = $Name; passed = $Ok }
    if (!$Ok) { throw "Failed: $Name" }
    Write-Host "PASS $Name"
}

function Invoke-Aqd {
    $raw = & $cli @args --json
    $code = $LASTEXITCODE
    $data = $raw | ConvertFrom-Json
    if (($code -eq 0) -ne $data.ok) { throw 'Process exit status and JSON disagree' }
    return $data
}

function Get-State {
    $path = Join-Path $testDir 'state.json'
    & $native --state-json $path | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Could not query native state' }
    Get-Content -LiteralPath $path -Raw -Encoding UTF8 | ConvertFrom-Json
}

function Start-Native {
    $proc = Start-Process -FilePath $native -ArgumentList @('--tray') -WindowStyle Hidden -PassThru
    $deadline = [DateTime]::UtcNow.AddSeconds(12)
    while (!$proc.HasExited -and [DateTime]::UtcNow -lt $deadline) {
        & $native --state-json (Join-Path $testDir 'state.json') | Out-Null
        if ($LASTEXITCODE -eq 0) { return $proc }
        Start-Sleep -Milliseconds 80
    }
    if (!$proc.HasExited) { Stop-Process -InputObject $proc -Force }
    $proc.Dispose()
    throw 'Isolated native profile did not start'
}

function Stop-Native($Proc) {
    if ($Proc.HasExited) { $Proc.Dispose(); return }
    & $native --quit | Out-Null
    if (!$Proc.WaitForExit(10000)) {
        Stop-Process -InputObject $Proc -Force
        $Proc.Dispose()
        throw 'Isolated native profile did not exit'
    }
    $Proc.Dispose()
}

try {
    New-Item -ItemType Directory -Path $testDir | Out-Null
    $env:AI_QUOTA_PROFILE_DIR = $testDir
    $fixtures = Get-Content -LiteralPath (Join-Path $repo 'crates/quota-adapters/tests/fixtures/display/ledger-snapshots.v1.json') -Raw | ConvertFrom-Json
    $alphaPath = Join-Path $testDir 'a.json'
    $betaPath = Join-Path $testDir 'b.json'
    $stamp = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
    foreach ($entry in @(
        @{ id = 'qa-alpha'; path = $alphaPath; snapshot = $fixtures[0] },
        @{ id = 'qa-beta'; path = $betaPath; snapshot = $fixtures[1] }
    )) {
        $entry.snapshot.account.id = $entry.id
        $entry.snapshot.account.provider = 'harness'
        $entry.snapshot.observedAt = $stamp
        $entry.snapshot.attemptedAt = $stamp
        $entry.snapshot.meters = @($entry.snapshot.meters | Where-Object { $_.kind -ne 'balance' })
        [IO.File]::WriteAllText($entry.path, ($entry.snapshot | ConvertTo-Json -Depth 12))
    }
    $start = Invoke-Aqd display order
    $alpha = Invoke-Aqd harness add --id qa-alpha --name Alpha --file $alphaPath --if-revision $start.revision
    Check 'file_harness_add_validates_snapshot' ($alpha.ok -and $alpha.changed)
    $app = Start-Native
    $beta = Invoke-Aqd harness add --id qa-beta --name Beta --file $betaPath --protocol quota-snapshot-v1 --if-revision $alpha.revision
    $afterAdd = Get-State
    Check 'running_desktop_sees_new_account' ($beta.ok -and $beta.desktopNotified -and $afterAdd.configuredAccountsCount -eq 2)
    $bad = Invoke-Aqd harness add --id wrong-id --name Rejected --file $betaPath
    Check 'failed_probe_keeps_account_list' (!$bad.ok -and $bad.error.code -eq 'FETCH_UNAVAILABLE' -and (Invoke-Aqd account list).accounts.Count -eq 2)

    $a = 'display:qa-alpha:main'
    $b = 'display:qa-beta:main'
    $before = Invoke-Aqd display order
    $preview = Invoke-Aqd display move --item $b --before $a --dry-run --if-revision $before.revision
    $readback = Invoke-Aqd display order
    Check 'dry_run_leaves_stored_order_and_revision' ($preview.ok -and $preview.position -eq 1 -and $readback.items[0].id -eq $a -and $readback.revision -eq $before.revision)
    $moved = Invoke-Aqd display move --item $b --before $a --if-revision $before.revision
    Check 'native_reads_shared_order_via_ipc' ($moved.ok -and $moved.desktopNotified -and (Get-State).displayOrder[0] -eq $b)
    $stale = Invoke-Aqd display hide --item $b --if-revision $before.revision
    Check 'stale_revision_is_rejected' (!$stale.ok -and $stale.error.code -eq 'DISPLAY_REVISION_CONFLICT' -and (Get-State).displayOrder[0] -eq $b)
    $hidden = Invoke-Aqd display hide --item $b --in widget --if-revision $moved.revision
    $desktop = Get-State
    Check 'widget_filter_preserves_dashboard_order' ($hidden.ok -and $desktop.displayOrder[0] -eq $b -and ($desktop.widgetDisplayOrder -join ',') -eq $a)
    $rename = Invoke-Aqd account update --id qa-beta --alias 'Renamed Beta' --if-revision $hidden.revision
    $renameState = Get-State
    Check 'account_rename_preserves_item_id_and_order' ($rename.ok -and $rename.desktopNotified -and (Invoke-Aqd account list).accounts[0].alias -eq 'Renamed Beta' -and $renameState.displayOrder[0] -eq $b)
    $rows = @(& $tui --once | Where-Object { $_ -match '^qa-' })
    Check 'tui_reads_same_global_order' ($LASTEXITCODE -eq 0 -and $rows.Count -eq 2 -and $rows[0].StartsWith('qa-beta') -and $rows[1].StartsWith('qa-alpha'))

    Stop-Native $app
    $app = $null
    $app = Start-Native
    $restarted = Get-State
    Check 'order_and_widget_choice_survive_restart' ($restarted.displayRevision -eq $rename.revision -and ($restarted.displayOrder -join ',') -eq "$b,$a" -and ($restarted.widgetDisplayOrder -join ',') -eq $a)
    $templates = Invoke-Aqd source templates
    Check 'machine_readable_source_templates' ($templates.ok -and ($templates.templates.id -join ',') -eq 'file,http,command' -and $templates.schema.properties.schemaVersion.const -eq 1)
    $custom = & $cli harness template --id qa-custom --name 'Custom usage' --provider my-tool --json | ConvertFrom-Json
    $templateCode = $LASTEXITCODE
    Check 'starter_snapshot_has_no_observed_usage' ($templateCode -eq 0 -and $custom.account.provider -eq 'my-tool' -and $null -eq $custom.observedAt -and $custom.meters.Count -eq 0)
    $custom.status = 'healthy'
    $custom.problem = $null
    $custom.observedAt = $stamp
    $custom.attemptedAt = $stamp
    $custom.meters = @($fixtures[0].meters[0])
    $customPath = Join-Path $testDir 'custom.json'
    [IO.File]::WriteAllText($customPath, ($custom | ConvertTo-Json -Depth 12))
    $added = Invoke-Aqd harness add --id qa-custom --name 'Custom usage' --provider my-tool --template file --file $customPath
    $updated = Invoke-Aqd harness update --id qa-custom --name 'Updated usage' --if-revision $added.revision
    $read = (Invoke-Aqd account list).accounts | Where-Object { $_.id -eq 'qa-custom' }
    Check 'custom_provider_name_and_snapshot_survive_cli_update' ($added.ok -and $updated.ok -and $updated.desktopNotified -and $read.provider -eq 'my-tool' -and $read.alias -eq 'Updated usage')
    $themePath = Join-Path $repo 'contracts/fixtures/theme.v1.default.json'
    & $native --import-theme $themePath --theme --preview-burn | Out-Null
    $themeCode = $LASTEXITCODE
    & $native --accounts | Out-Null
    $accountsState = Get-State
    Check 'theme_and_particle_preview_keep_configured_accounts' ($themeCode -eq 0 -and $accountsState.view -eq 'accounts' -and $accountsState.dataMode -eq 'configured' -and $accountsState.configuredAccountsCount -eq 3 -and $accountsState.displayRevision -eq $updated.revision)
    $result.passed = $true
} catch {
    $result.error = $_.Exception.Message
    Write-Host $result.error
} finally {
    if ($null -ne $app) { Stop-Native $app }
    [Environment]::SetEnvironmentVariable('AI_QUOTA_PROFILE_DIR', $previous, 'Process')
    $dir = Get-Item -LiteralPath $testDir -ErrorAction SilentlyContinue
    if ($dir -and $dir.PSIsContainer -and $dir.Parent.FullName -eq $tempRoot -and !($dir.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Remove-Item -LiteralPath $dir.FullName -Recurse -Force
    }
    if ($ReportPath) { [IO.File]::WriteAllText($ReportPath, ($result | ConvertTo-Json -Depth 6)) }
}
if (!$result.passed) { exit 1 }
