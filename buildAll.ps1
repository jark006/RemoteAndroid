[CmdletBinding()]
param([switch]$Check, [switch]$Module)

# Same entry point as RemoteOps; all tools come from this machine.
& (Join-Path $PSScriptRoot 'scripts/build.ps1') -Check:$Check -Module:$Module
