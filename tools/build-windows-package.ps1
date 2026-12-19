[CmdletBinding()]
param(
    [switch]$Test,
    [switch]$OfflineCargo,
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
npm.cmd ci --prefix $tools --ignore-scripts --no-audit --no-fund
Assert-Native 'Locked npm install'
$build = [IO.Path]::GetFullPath((Join-Path $root $CargoTargetDir))
$target = [IO.Path]::GetFullPath((Join-Path $root 'target'))
if (-not $build.StartsWith($target + [IO.Path]::DirectorySeparatorChar,[StringComparison]::OrdinalIgnoreCase) -or
    $build -eq (Join-Path $target 'debug')) { throw 'Use an isolated build subdirectory beneath target.' }
$argsCargo = @('--locked','--target-dir',$build,'--bin','agent-chat')
if ($CargoBuildDir) {
    $abs = [IO.Path]::GetFullPath((Join-Path $root $CargoBuildDir))
    if ($abs -ne $target -and -not $abs.StartsWith($target+[IO.Path]::DirectorySeparatorChar,[StringComparison]::OrdinalIgnoreCase)) { throw 'Intermediate Cargo directory must be beneath target.' }
    $argsCargo += @('--config',('build.build-dir="'+$abs.Replace('\','/')+'"'))
}
if ($OfflineCargo) { $argsCargo += '--offline' }
cargo build @argsCargo
Assert-Native 'Windows Cargo build'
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
    cargo test @argsCargo signature_receipt_replaces_the_read_state_in_one_native_ru_en_row
    Assert-Native 'Native signature receipt rendering'
    cargo test @argsCargo lifecycle_http_cold_client_reenters_poll_receives_followup_and_disconnects
    Assert-Native 'Signature receipt over live MCP'
    python -B tests/test_managed_inbox_client.py
    Assert-Native 'Worker signature state and inbox contract'
}
Copy-Item -LiteralPath (Join-Path $build 'debug/agent-chat.exe') -Destination $stage
Copy-Item -LiteralPath (Join-Path $tools 'live-probe.js') -Destination $proof
Copy-Item -LiteralPath (Join-Path $tools 'host-stdin.mjs') -Destination $worker
Copy-Item -LiteralPath (Join-Path $root 'tools/agent_chat_worker.py') -Destination (Join-Path $stage 'tools')
Copy-Item -LiteralPath (Join-Path $root 'tools/agent_chat_verifier_stdio.py') -Destination (Join-Path $stage 'tools')
Copy-Item -LiteralPath (Join-Path $root 'MANAGED_VERIFIER.md') -Destination $stage
Copy-Item -LiteralPath (Join-Path $tools 'node_modules/@noble/curves/LICENSE') -Destination (Join-Path $licenses 'noble-curves.txt')
Copy-Item -LiteralPath (Join-Path $tools 'node_modules/@noble/hashes/LICENSE') -Destination (Join-Path $licenses 'noble-hashes.txt')
Copy-Item -LiteralPath (Join-Path $tools 'node_modules/node-forge/LICENSE') -Destination (Join-Path $licenses 'node-forge.txt')
$manifest = Get-ChildItem -LiteralPath $stage -Recurse -File | Sort-Object FullName | ForEach-Object {
    $rel=$_.FullName.Substring($stage.Length+1).Replace('\','/')
    '{0}  {1}' -f (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant(),$rel
}
Set-Content -LiteralPath (Join-Path $stage 'SHA256SUMS') -Value $manifest -Encoding ascii
$archive = Join-Path $target 'AgentChat-Windows.zip'
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $archive -Force
Write-Output "Package: $archive"
Get-FileHash -LiteralPath $archive -Algorithm SHA256
