[CmdletBinding()]
param()

. (Join-Path $PSScriptRoot 'toolchain.ps1')
$toolchain = Get-AndroidToolchain
Use-AndroidToolchain $toolchain
Show-AndroidToolchain $toolchain

foreach ($command in @('cargo', 'rustc', 'rustup')) {
    if (-not (Get-Command $command -ErrorAction SilentlyContinue)) {
        throw "$command not found. Install Rust with rustup and reopen PowerShell."
    }
}
Invoke-Native rustc @('--version')
Invoke-Native $toolchain.Java @('-version')
# Only the missing Rust standard library is downloaded; SDK/NDK/JDK are reused.
$installedTargets = & rustup target list --installed
if ($LASTEXITCODE -ne 0) { throw 'Unable to list installed Rust targets.' }
if ($installedTargets -notcontains 'aarch64-linux-android') {
    Invoke-Native rustup @('target', 'add', 'aarch64-linux-android')
}
Write-Host 'Local toolchain ready for this PowerShell session.'
