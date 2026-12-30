[CmdletBinding()]
param(
    [string]$BuildRoot = (Join-Path $PSScriptRoot '..\build'),
    [string]$CargoHome = '',
    [string]$TargetDir = '',
    [switch]$Offline,
    [switch]$WithFonts,
    [string]$FontDir = '',
    [switch]$Portable
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$root = [IO.Path]::GetFullPath($BuildRoot)
if ($CargoHome -eq '') {
    $CargoHome = if ($env:CARGO_HOME) {
        $env:CARGO_HOME
    } else { Join-Path $root 'cargo-cache' }
}
$CargoHome = [IO.Path]::GetFullPath($CargoHome)
if (!$TargetDir) { $TargetDir = Join-Path $root 'target' }
$TargetDir = [IO.Path]::GetFullPath($TargetDir)

# Keep changes scoped to this script, including when invoked from an existing terminal.
$variables = 'PATH','LIB','INCLUDE','TEMP','TMP','CARGO_HOME','CARGO_TARGET_DIR','CARGO_ENCODED_RUSTFLAGS'
$previous = @{}
foreach ($name in $variables) { $previous[$name] = [Environment]::GetEnvironmentVariable($name,'Process') }
try {
    $env:TEMP = Join-Path $root 'tmp'
    $env:TMP = $env:TEMP
    $env:CARGO_TARGET_DIR = $TargetDir
    $env:CARGO_HOME = $CargoHome
    $output = Join-Path $root $(if ($Portable) { 'portable' } else { 'bin' })
    New-Item -ItemType Directory -Force $env:TEMP,$output,$CargoHome | Out-Null

    $cargo = Get-Command cargo.exe -ErrorAction SilentlyContinue
    if (!$cargo) { throw '需要 Windows MSVC 版 Rust 工具链。' }
    if (!(Get-Command link.exe -ErrorAction SilentlyContinue) -or !$env:LIB) {
        $vswhere = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio\Installer\vswhere.exe'
        $vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
        if (!$vs) { throw '需要 Visual Studio 的 x64 C++ 构建工具。' }
        $vc = Get-ChildItem (Join-Path $vs 'VC\Tools\MSVC') -Directory | Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
        $kits = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots').KitsRoot10
        $sdk = Get-ChildItem (Join-Path $kits Lib) -Directory | Where-Object { Test-Path (Join-Path $_.FullName 'um\x64\kernel32.lib') } | Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
        $inc = Join-Path $kits "Include\$($sdk.Name)"
        $env:PATH = "$($vc.FullName)\bin\Hostx64\x64;$kits\bin\$($sdk.Name)\x64;$env:PATH"
        $env:LIB = "$($vc.FullName)\lib\x64;$($sdk.FullName)\um\x64;$($sdk.FullName)\ucrt\x64"
        $env:INCLUDE = "$($vc.FullName)\include;$inc\ucrt;$inc\shared;$inc\um;$inc\winrt"
    }

    $flags = @('-C', 'link-arg=/PDBALTPATH:%_PDB%')
    foreach ($path in @($env:USERPROFILE, $env:RUSTUP_HOME, $CargoHome, $TargetDir, $repo, $root)) {
        if ($path) { $flags += "--remap-path-prefix=$path=/build" }
    }
    if ($env:CARGO_ENCODED_RUSTFLAGS) { $flags = @($env:CARGO_ENCODED_RUSTFLAGS) + $flags }
    elseif ($env:RUSTFLAGS) { $flags = @($env:RUSTFLAGS -split '\s+') + $flags }
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    $cargoArgs = @('build','--locked','--release')
    if ($Offline) { $cargoArgs += '--offline' }
    if ($Portable) { $cargoArgs += '--features','keycap-profile/portable' }
    foreach ($name in 'overlay','workbench') {
        if (Select-String -LiteralPath (Join-Path $repo "native\$name\Cargo.lock") -Pattern '^name = "(i-)?slint(-[^"]*)?"') {
            throw "原生版禁止引入 Slint 及其运行时。"
        }
    }
    # The workbench is a library in the tray process. Its developer test
    # harness is intentionally excluded from the portable release.
    & cargo @cargoArgs --manifest-path (Join-Path $repo 'native\overlay\Cargo.toml') --bin keycap-overlay
    if ($LASTEXITCODE -ne 0) { throw "合并版构建失败，退出码 $LASTEXITCODE" }
    Copy-Item -LiteralPath (Join-Path $env:CARGO_TARGET_DIR 'release\keycap-overlay.exe') -Destination $output -Force
    Copy-Item -LiteralPath (Join-Path $repo 'native\overlay\使用说明.txt') -Destination $output -Force
    $assetNotices = Join-Path $output 'assets'
    New-Item -ItemType Directory -Force $assetNotices | Out-Null
    Copy-Item -LiteralPath (Join-Path $repo 'native\appearance\assets\OpenSans-OFL.txt') -Destination $assetNotices -Force
    $notes = [IO.File]::ReadAllText((Join-Path $repo 'native\appearance\README.md'))
    $notes = ($notes -split '(?m)^## 底座与预览', 2)[0].TrimEnd()
    [IO.File]::WriteAllText((Join-Path $output '键帽素材说明.md'), $notes + [Environment]::NewLine, [Text.UTF8Encoding]::new($false))
    # Only ship the artwork listed in the same catalog compiled into the app.
    $prints = Join-Path $repo 'native\appearance\assets\prints'
    $printOutput = Join-Path $assetNotices 'prints'
    New-Item -ItemType Directory -Force -Path $printOutput | Out-Null
    $index = Join-Path $prints 'index.json'
    $catalog = Get-Content -LiteralPath $index -Raw -Encoding utf8 | ConvertFrom-Json
    Copy-Item -LiteralPath $index,(Join-Path $prints '来源.md') -Destination $printOutput -Force
    foreach ($entry in $catalog) {
        Copy-Item -LiteralPath (Join-Path $prints "$($entry.id).png") -Destination $printOutput -Force
    }
    if ($WithFonts -or $FontDir) {
        if ($Offline -and !$FontDir) { $FontDir = Join-Path $assetNotices 'fonts' }
        & (Join-Path $repo 'tools\prepare_keycap_fonts.ps1') -BinDir $output -SourceDir $FontDir
    }
    Get-ChildItem -LiteralPath $output -Filter '*.exe' | Select-Object FullName,Length
} finally {
    foreach ($name in $variables) {
        if ($null -eq $previous[$name]) {
            Remove-Item -LiteralPath "Env:$name" -ErrorAction SilentlyContinue
        } else {
            [Environment]::SetEnvironmentVariable($name,$previous[$name],'Process')
        }
    }
}
