[CmdletBinding()]
param()

. (Join-Path $PSScriptRoot 'toolchain.ps1')
$toolchain = Get-AndroidToolchain
$build = Join-Path $RepoRoot 'ui-helper/build'
$classes = Join-Path $build 'classes'
$dex = Join-Path $build 'dex'

# Only remove the generated build directory inside this repository.
$expected = [IO.Path]::GetFullPath((Join-Path $RepoRoot 'ui-helper/build'))
if ([IO.Path]::GetFullPath($build) -ne $expected -or
    -not $expected.StartsWith($RepoRoot + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
    throw "Unexpected build directory: $build"
}
if (Test-Path -LiteralPath $build) {
    $generated = Get-Item -LiteralPath $build
    if ($generated.Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "Refusing to remove a linked build directory: $build"
    }
    Remove-Item -LiteralPath $build -Recurse -Force
}
New-Item -ItemType Directory -Path $classes, $dex, (Join-Path $RepoRoot 'assets') -Force | Out-Null

Invoke-Native $toolchain.Javac @(
    '-J-Duser.language=en', '--release', '8', '-encoding', 'UTF-8', '-classpath', $toolchain.AndroidJar,
    '-d', $classes, (Join-Path $RepoRoot 'ui-helper/src/com/remoteandroid/UiServer.java')
)
$classFiles = @(Get-ChildItem -LiteralPath $classes -Recurse -Filter '*.class' -File |
    Select-Object -ExpandProperty FullName)
if ($classFiles.Count -eq 0) { throw 'javac produced no class files.' }
Invoke-Native $toolchain.Java (@(
    '-cp', $toolchain.D8Jar, 'com.android.tools.r8.D8',
    '--min-api', "$($toolchain.MinApi)", '--lib', $toolchain.AndroidJar, '--output', $dex
) + $classFiles)
$output = Join-Path $RepoRoot 'assets/ra-ui.jar'
Invoke-Native $toolchain.Jar @('--create', '--file', $output, '-C', $dex, 'classes.dex')
Write-Host "Built $output"
