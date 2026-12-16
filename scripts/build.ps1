[CmdletBinding()]
param([switch]$Check, [switch]$Module)

. (Join-Path $PSScriptRoot 'toolchain.ps1')
Push-Location $RepoRoot
try {
    if ($Module) {
        $python = Get-Command python.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $python) { throw 'Packaging the module requires Python 3.11 or newer on PATH.' }
        Invoke-Native $python.Source @('-c', 'import tomllib')
    }
    & (Join-Path $PSScriptRoot 'setup-toolchain.ps1')
    & (Join-Path $PSScriptRoot 'build-ui-helper.ps1')

    $rustInfo = & rustc -vV
    if ($LASTEXITCODE -ne 0) { throw 'Unable to determine the Rust host target.' }
    $hostLine = $rustInfo | Where-Object { $_ -like 'host: *' } | Select-Object -First 1
    $hostTarget = $hostLine -replace '^host: ', ''
    if ($hostTarget -notlike '*-windows-*') { throw "Expected Windows Rust host, got $hostTarget" }
    # Respect Cargo's configured target directory rather than hardcoding target/.
    $metadataJson = & cargo metadata --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed.' }
    $targetDir = ($metadataJson | ConvertFrom-Json).target_directory

    Write-Host '== Building Android arm64 agent =='
    Invoke-Native cargo @('build', '--locked', '--release', '--target', 'aarch64-linux-android', '-p', 'remote-android-agent')
    Write-Host "== Building Windows proxy ($hostTarget) =="
    Invoke-Native cargo @('build', '--locked', '--release', '--target', $hostTarget, '-p', 'remote-android-proxy')

    if ($Check) {
        Invoke-Native cargo @('test', '--workspace', '--locked')
        Invoke-Native cargo @('check', '--workspace', '--locked')
        Invoke-Native cargo @('check-android', '--locked')
    }

    $dist = Join-Path $RepoRoot 'dist'
    New-Item -ItemType Directory -Path $dist -Force | Out-Null
    $hostArch = ($hostTarget -split '-')[0]
    $proxy = Join-Path $dist "remote-android-proxy-windows-$hostArch.exe"
    $agent = Join-Path $dist 'remote-android-agent-arm64'
    Copy-Item -LiteralPath (Join-Path $targetDir 'aarch64-linux-android/release/remote-android-agent') -Destination $agent -Force
    Copy-Item -LiteralPath (Join-Path $targetDir "$hostTarget/release/remote-android-proxy.exe") -Destination $proxy -Force
    Copy-Item -LiteralPath (Join-Path $RepoRoot 'assets/ra-ui.jar') -Destination (Join-Path $dist 'ra-ui.jar') -Force
    if ($Module) {
        Invoke-Native $python.Source @((Join-Path $PSScriptRoot 'package_module.py'), '--agent', $agent)
    }
    Invoke-Native $proxy @('--version')
    Get-ChildItem -LiteralPath $dist -File | Select-Object Name, Length
} finally {
    Pop-Location
}
