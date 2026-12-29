[CmdletBinding()]
param(
    [switch]$Test,
    [switch]$FullSuite,
    [switch]$OfflineCargo,
    [switch]$ApplicationOnly,
    [string]$CargoTargetDir = 'target/package-build',
    [string]$CargoBuildDir = ''
)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
$root = (Get-Location).Path
function Assert-Native($label) {
    if ($LASTEXITCODE -ne 0) { throw "$label failed (exit $LASTEXITCODE)." }
}
$tools = Join-Path $root 'tools/native_owner_verifier'
# Embed only the reviewed pinned Rune math guest and its matching font pack.
$mathAssets = Join-Path $root 'extensions/rune-kit/assets/math'
foreach ($entry in @(
    @('ratex-math.wasm.deflate','8167e4645ef3dd936699b69bed0cb9d3765a9e3dd8cc0c59e6700c02ff6eea4d'),
    @('katex-fonts.pack.deflate','b6b5322233648fdfc75db5ba09ce653db71a6cc2bcaf00928eb1bcee4ec84d29')
)) {
    if ((Get-FileHash -LiteralPath (Join-Path $mathAssets $entry[0]) -Algorithm SHA256).Hash.ToLowerInvariant() -cne $entry[1]) {
        throw "Pinned Rune math asset digest mismatch: $($entry[0])"
    }
}
$build = [IO.Path]::GetFullPath((Join-Path $root $CargoTargetDir))
$target = [IO.Path]::GetFullPath((Join-Path $root 'target'))
if (-not $build.StartsWith($target + [IO.Path]::DirectorySeparatorChar,[StringComparison]::OrdinalIgnoreCase) -or
    $build -eq (Join-Path $target 'debug')) { throw 'Use an isolated build subdirectory beneath target.' }
# Resolve a Cargo vendor export automatically so the supported desktop package
# always has Rune's native wheel/selection hooks. Never alter the user's shared
# Git checkout for Rune or Cargo's read-only cache.
$vendor = $null
$sourceConfig = @()
$metadata = cargo metadata --format-version 1 --locked --offline 2>$null
if ($LASTEXITCODE -eq 0) {
    $meta = ($metadata -join "`n") | ConvertFrom-Json
    $rune = $meta.packages | Where-Object {
        $_.name -eq 'rune' -and $_.source -like 'git+https://github.com/anomalyco/rune?rev=*'
    } | Select-Object -First 1
    if ($rune) {
        $crate = Split-Path -Parent $rune.manifest_path
        $candidate = Split-Path -Parent $crate
        if ($candidate.StartsWith($target+[IO.Path]::DirectorySeparatorChar,[StringComparison]::OrdinalIgnoreCase) -and
            (Test-Path -LiteralPath (Join-Path $crate '.cargo-checksum.json'))) { $vendor = $candidate }
    }
}
if (-not $vendor -and $OfflineCargo -and
    (Test-Path -LiteralPath (Join-Path $target 'rune-offline-vendor/rune-0.0.1/.cargo-checksum.json'))) {
    $vendor = Join-Path $target 'rune-offline-vendor'
    $sourceConfig = @('--config',(Join-Path $root '.cargo/offline.toml'))
}
if (-not $vendor) {
    $vendor = Join-Path $target 'desktop-package-vendor'
    $vendorConfig = Join-Path $target 'desktop-package-vendor.toml'
    New-Item -ItemType Directory -Force -Path $target | Out-Null
    $argsVendor = @('--locked','--versioned-dirs')
    if ($OfflineCargo) { $argsVendor += '--offline' }
    $generated = cargo vendor @argsVendor $vendor
    Assert-Native 'Locked Cargo vendor preparation'
    $generated | Set-Content -LiteralPath $vendorConfig -Encoding utf8
    $sourceConfig = @('--config',$vendorConfig)
}
python -X utf8 (Join-Path $root 'tools/prepare_rune_wheel_preview.py') $vendor --ensure
Assert-Native 'Pinned native Rune history support'
# Cargo's Git unit fingerprint does not include altered vendor bytes.
# Use a distinct Cargo target for each verified patch, even when reusing builds.
$overlay = Get-Content -Raw (Join-Path $root 'tools/rune_preview/e6d03e3.json') | ConvertFrom-Json
$nativeKey = 'native-history-' + $overlay.patch_sha256.Substring(0,16)
function Set-NativeBuildStamp([string]$path) {
    New-Item -ItemType Directory -Force -Path $path | Out-Null
    $stamp = Join-Path $path 'rune-overlay.sha256'
    if (Test-Path -LiteralPath $stamp) {
        if ((Get-Content -Raw -LiteralPath $stamp).Trim() -cne $overlay.patch_sha256) {
            throw 'Cargo target overlay digest mismatch.'
        }
    } else {
        $overlay.patch_sha256 | Set-Content -LiteralPath $stamp -Encoding ascii
    }
}
$build = Join-Path $build $nativeKey
Set-NativeBuildStamp $build
$argsCargo = @('--locked','--target-dir',$build,'--bin','agent-chat','--features','rune-native-history') + $sourceConfig
if ($CargoBuildDir) {
    $abs = [IO.Path]::GetFullPath((Join-Path $root $CargoBuildDir))
    if ($abs -ne $target -and -not $abs.StartsWith($target+[IO.Path]::DirectorySeparatorChar,[StringComparison]::OrdinalIgnoreCase)) {
        throw 'Intermediate Cargo directory must be beneath target.'
    }
    $nativeObjects = Join-Path $abs $nativeKey
    Set-NativeBuildStamp $nativeObjects
    $argsCargo += @('--config',('build.build-dir="'+$nativeObjects.Replace([char]92,[char]47)+'"'))
}
if ($OfflineCargo) { $argsCargo += '--offline' }
cargo build @argsCargo
Assert-Native 'Windows Cargo build'
if ($Test -or $FullSuite) {
    # Use an ordinary per-run scratch folder, not a redirected executor/AppContainer
    # TEMP whose ACLs and host path are unsuitable for synthetic Windows child processes.
    $previousTemp = $env:TEMP; $previousTmp = $env:TMP
    $fixtureTemp = Join-Path $target ('test-scratch-' + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $fixtureTemp | Out-Null
    $env:TEMP = $fixtureTemp; $env:TMP = $fixtureTemp
    try {
        if ($FullSuite) {
            cargo test @argsCargo
            Assert-Native 'Complete Agent Chat test suite'
        }
        cargo test @argsCargo history_ui_tests
        Assert-Native 'Native continuous history, search and edge input'
        $argsEngineTest = @($argsCargo | Where-Object { $_ -notin @('--bin','agent-chat') })
        cargo test @argsEngineTest --test rune_vertical_wheel_exhaustion
        Assert-Native 'Rune routed wheel ownership, nested scroll and exhausted edge'
        foreach ($case in @(
            'historical_offline_address_unsigned_adoption_preserves_undelivered_queue',
            'new_worker_without_dot_signer_only_receives_its_new_owner_route_and_can_reenter',
            'fresh_stale_seat_connect_wait_delivers_only_new_inbox_and_fences_old_session',
            'fresh_named_worker_prefers_last_vacant_slot_without_inheriting_offline_mail',
            'owner_restore_ticket_settles_without_reservation_and_does_not_authenticate_fresh_identity',
            'managed_send_unknown_receipt_is_idempotent_and_does_not_consume_new_steering',
            'lifecycle_http_cold_client_reenters_poll_receives_followup_and_disconnects',
            'native_composer_lists_only_current_slots_and_keeps_selected_owner',
            'native_composer_keeps_exact_worker_during_steering_and_across_normal_completion',
            'native_launch_request_copies_metadata_only_without_claiming_a_slot',
            'signature_receipt_replaces_the_read_state_in_one_native_ru_en_row',
            'native_wasmi_math_preview_geometry_and_pixels',
            'literal_math_and_end_of_turn_alert_on_the_managed_http_route'
        )) {
            cargo test @argsCargo $case
            Assert-Native $case
        }
    } finally {
        $env:TEMP = $previousTemp; $env:TMP = $previousTmp
    }
}
if ($ApplicationOnly) {
    Write-Output (Join-Path $build 'debug/agent-chat.exe')
    return
}
npm.cmd ci --prefix $tools --ignore-scripts --no-audit --no-fund
Assert-Native 'Locked npm install'
$stage = Join-Path $target ('agent-chat-bundle-'+[Guid]::NewGuid().ToString('N'))
$proof = Join-Path $stage 'verifier'
$worker = Join-Path $stage 'tools/native_owner_verifier'
$licenses = Join-Path $stage 'licenses'
New-Item -ItemType Directory -Path $proof,$worker,$licenses -Force | Out-Null
$bundle = Join-Path $proof 'owner-verifier.js'
node (Join-Path $tools 'build.mjs') $bundle
Assert-Native 'Verifier bundle'
node tests/native_owner_verifier.mjs $bundle
Assert-Native 'Independent ES256 and RS256 vectors'
node tests/native_signature_check_order.mjs
Assert-Native 'Native signature check published before preparation'
python -B tests/managed_verifier_cli.py $bundle
Assert-Native 'Private stdin verifier'
if ($Test) {
    cargo test @argsCargo approval::tests
    Assert-Native 'Server-side Hello verification tests'
    python -B tests/test_managed_inbox_client.py
    Assert-Native 'Worker signature state and inbox contract'
    node --test tests/operation_receipt_template.mjs
    Assert-Native 'Emitted coding receipt capture template'
}
Copy-Item -LiteralPath (Join-Path $build 'debug/agent-chat.exe') -Destination $stage
Copy-Item -LiteralPath (Join-Path $tools 'live-probe.js') -Destination $proof
Copy-Item -LiteralPath (Join-Path $tools 'host-stdin.mjs') -Destination $worker
Copy-Item -LiteralPath (Join-Path $root 'tools/agent_chat_worker.py') -Destination (Join-Path $stage 'tools')
Copy-Item -LiteralPath (Join-Path $root 'docs/integration/MANAGED_VERIFIER.md') -Destination $stage
Copy-Item -LiteralPath (Join-Path $tools 'node_modules/@noble/curves/LICENSE') -Destination (Join-Path $licenses 'noble-curves.txt')
Copy-Item -LiteralPath (Join-Path $tools 'node_modules/@noble/hashes/LICENSE') -Destination (Join-Path $licenses 'noble-hashes.txt')
Copy-Item -LiteralPath (Join-Path $tools 'node_modules/node-forge/LICENSE') -Destination (Join-Path $licenses 'node-forge.txt')
Copy-Item -LiteralPath (Join-Path $root 'extensions/rune-kit/LICENSE') -Destination (Join-Path $licenses 'rune-kit.txt')
Copy-Item -LiteralPath (Join-Path $mathAssets 'RATEX_LICENSE.txt') -Destination (Join-Path $licenses 'ratex.txt')
Copy-Item -LiteralPath (Join-Path $mathAssets 'OFL.txt') -Destination (Join-Path $licenses 'katex-fonts-OFL.txt')
Copy-Item -LiteralPath (Join-Path $mathAssets 'FONT_NOTICE.txt') -Destination (Join-Path $licenses 'katex-fonts-notice.txt')
$manifest = Get-ChildItem -LiteralPath $stage -Recurse -File | Sort-Object FullName | ForEach-Object {
    $rel=$_.FullName.Substring($stage.Length+1).Replace('\','/')
    '{0}  {1}' -f (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant(),$rel
}
Set-Content -LiteralPath (Join-Path $stage 'SHA256SUMS') -Value $manifest -Encoding ascii
$archive = Join-Path $target 'AgentChat-Windows.zip'
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $archive -Force
Write-Output "Package: $archive"
Get-FileHash -LiteralPath $archive -Algorithm SHA256
