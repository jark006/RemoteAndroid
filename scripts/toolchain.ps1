# Shared discovery for the Windows build scripts. No downloads or global changes.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$RepoRoot = Split-Path $PSScriptRoot -Parent

function Invoke-Native {
    param([string]$Program, [string[]]$Arguments = @())
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "$Program failed (exit code $LASTEXITCODE)."
    }
}

function Get-LocalSetting {
    param($Config, [string]$Name)
    if ($null -ne $Config -and $null -ne $Config.PSObject.Properties[$Name]) {
        return $Config.$Name
    }
    return $null
}

function Get-LatestVersionDirectory {
    param([string]$Parent)
    if (Test-Path -LiteralPath $Parent) {
        Get-ChildItem -LiteralPath $Parent -Directory |
            Where-Object { $_.Name -match '^\d+(\.\d+){1,3}$' } |
            Sort-Object { [version]$_.Name } -Descending |
            Select-Object -First 1 -ExpandProperty FullName
    }
}

function Get-AndroidToolchain {
    $configPath = Join-Path $RepoRoot 'toolchain.local.json'
    $config = if (Test-Path -LiteralPath $configPath) {
        Get-Content -LiteralPath $configPath -Raw | ConvertFrom-Json
    } else { $null }

    $sdkRoot = @(
        $env:ANDROID_SDK_ROOT,
        $env:ANDROID_HOME,
        (Get-LocalSetting $config 'sdkRoot')
    ) | Where-Object { $_ } | Select-Object -First 1
    if (-not $sdkRoot) {
        foreach ($adb in (Get-Command adb.exe -CommandType Application -All -ErrorAction SilentlyContinue)) {
            $platformTools = Split-Path -Parent $adb.Source
            $adbSdkRoot = Split-Path -Parent $platformTools
            if ($adbSdkRoot -and (Test-Path -LiteralPath (Join-Path $adbSdkRoot 'platforms') -PathType Container)) {
                $sdkRoot = $adbSdkRoot
                break
            }
        }
        if (-not $sdkRoot -and $env:LOCALAPPDATA) {
            $sdkRoot = Join-Path $env:LOCALAPPDATA 'Android/Sdk'
        }
    }
    if (-not $sdkRoot -or -not (Test-Path -LiteralPath $sdkRoot -PathType Container)) {
        throw 'Android SDK not found. Set ANDROID_SDK_ROOT or sdkRoot in toolchain.local.json.'
    }
    $sdkRoot = (Resolve-Path -LiteralPath $sdkRoot).Path

    $ndkRoot = $env:ANDROID_NDK_HOME
    if (-not $ndkRoot) { $ndkRoot = $env:ANDROID_NDK_ROOT }
    if (-not $ndkRoot) {
        $ndkVersion = Get-LocalSetting $config 'ndkVersion'
        $ndkRoot = if ($ndkVersion) { Join-Path $sdkRoot "ndk/$ndkVersion" }
                   else { Get-LatestVersionDirectory (Join-Path $sdkRoot 'ndk') }
    }
    if (-not $ndkRoot) { throw 'No NDK found. Install NDK (Side by side) in Android Studio.' }
    $ndkBin = Join-Path $ndkRoot 'toolchains/llvm/prebuilt/windows-x86_64/bin'

    $platform = Get-LocalSetting $config 'platform'
    if (-not $platform) {
        $platform = Get-ChildItem -LiteralPath (Join-Path $sdkRoot 'platforms') -Directory |
            Where-Object { $_.Name -match '^android-\d+$' } |
            Sort-Object { [int]($_.Name -replace '^android-', '') } -Descending |
            Select-Object -First 1 -ExpandProperty Name
    }
    if (-not $platform) { throw 'No stable Android SDK Platform found in the local SDK.' }
    $buildToolsVersion = Get-LocalSetting $config 'buildToolsVersion'
    $buildTools = if ($buildToolsVersion) { Join-Path $sdkRoot "build-tools/$buildToolsVersion" }
                  else { Get-LatestVersionDirectory (Join-Path $sdkRoot 'build-tools') }
    if (-not $buildTools) { throw 'No Android SDK Build-Tools found in the local SDK.' }

    $javaHome = $env:JAVA_HOME
    if (-not $javaHome) { $javaHome = Get-LocalSetting $config 'javaHome' }
    if (-not $javaHome) {
        $studioJdk = Join-Path $env:ProgramFiles 'Android/Android Studio/jbr'
        if (Test-Path -LiteralPath $studioJdk) { $javaHome = $studioJdk }
        else {
            $javac = Get-Command javac.exe -ErrorAction SilentlyContinue
            if ($javac) { $javaHome = Split-Path (Split-Path $javac.Source -Parent) -Parent }
        }
    }
    if (-not $javaHome) { throw 'JDK not found. Set JAVA_HOME (JDK 17 or 21 recommended).' }

    $minApi = Get-LocalSetting $config 'minApi'
    if ($null -eq $minApi) { $minApi = 28 }
    if ([int]$minApi -lt 28) { throw 'minApi must be at least 28 (Android 9).' }
    $toolchain = [pscustomobject]@{
        SdkRoot = $sdkRoot
        NdkRoot = $ndkRoot
        NdkBin = $ndkBin
        AndroidJar = Join-Path $sdkRoot "platforms/$platform/android.jar"
        D8Jar = Join-Path $buildTools 'lib/d8.jar'
        JavaHome = $javaHome
        Java = Join-Path $javaHome 'bin/java.exe'
        Javac = Join-Path $javaHome 'bin/javac.exe'
        Jar = Join-Path $javaHome 'bin/jar.exe'
        Clang = Join-Path $ndkBin 'clang.exe'
        Ar = Join-Path $ndkBin 'llvm-ar.exe'
        MinApi = [int]$minApi
    }
    foreach ($path in @($toolchain.AndroidJar, $toolchain.D8Jar, $toolchain.Java,
                        $toolchain.Javac, $toolchain.Jar, $toolchain.Clang, $toolchain.Ar,
                        (Join-Path $ndkBin "aarch64-linux-android$minApi-clang.cmd"))) {
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing dependency: $path" }
    }
    return $toolchain
}

function Use-AndroidToolchain {
    param($Toolchain)
    $env:ANDROID_SDK_ROOT = $Toolchain.SdkRoot
    $env:ANDROID_NDK_HOME = $Toolchain.NdkRoot
    $env:JAVA_HOME = $Toolchain.JavaHome
    # Invoke clang.exe directly: Rust need not execute an NDK .cmd wrapper.
    $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = $Toolchain.Clang
    $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS = "-Clink-arg=--target=aarch64-linux-android$($Toolchain.MinApi)"
    $env:AR_aarch64_linux_android = $Toolchain.Ar
}

function Show-AndroidToolchain {
    param($Toolchain)
    Write-Host "SDK:        $($Toolchain.SdkRoot)"
    Write-Host "NDK:        $($Toolchain.NdkRoot)"
    Write-Host "Platform:   $($Toolchain.AndroidJar)"
    Write-Host "D8:         $($Toolchain.D8Jar)"
    Write-Host "JDK:        $($Toolchain.JavaHome)"
    Write-Host "Android API minimum: $($Toolchain.MinApi)"
}
