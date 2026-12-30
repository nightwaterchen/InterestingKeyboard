[CmdletBinding()]
param(
    [string]$BuildRoot = (Join-Path $PSScriptRoot '..\build\installer'),
    [string]$CargoHome = $env:CARGO_HOME,
    [string]$FontDir = '',
    [string]$Compiler = (Get-Command ISCC.exe -ErrorAction SilentlyContinue).Source,
    [switch]$Offline
)
$ErrorActionPreference = 'Stop'
if ($Offline -and !$FontDir) { throw '离线构建需提供 -FontDir。' }
if (!$Compiler -or !(Test-Path -LiteralPath $Compiler -PathType Leaf)) { throw '请用 -Compiler 指定 Inno Setup 7 的 ISCC.exe。' }
$root = [IO.Path]::GetFullPath($BuildRoot)
if (!$CargoHome) { $CargoHome = Join-Path $root 'cargo-cache' }
$build = Join-Path $root ("install-" + [guid]::NewGuid().ToString('N'))
$bin = Join-Path $build 'bin'
$manifest = Join-Path $PSScriptRoot '..\native\overlay\Cargo.toml'
# 每次从空目录收集文件，不从已运行过的程序目录复制数据。
& "$PSScriptRoot\build_native.ps1" -BuildRoot $build -CargoHome $CargoHome -TargetDir "$root\target" -WithFonts -Offline:$Offline -FontDir $FontDir
$previous = $env:CARGO_HOME
try {
    $env:CARGO_HOME = $CargoHome
    $packages = cargo metadata --offline --locked --manifest-path $manifest --format-version 1 --filter-platform x86_64-pc-windows-msvc
    if ($LASTEXITCODE) { throw '无法读取本次编译使用的依赖信息。' }
    $notices = foreach ($pkg in ($packages | ConvertFrom-Json).packages) {
        if (!$pkg.source) { continue }
        $dir = Split-Path -Parent $pkg.manifest_path
        $files = Get-ChildItem -LiteralPath $dir -File | Where-Object Name -Match '^(LICEN[CS]E|COPYING|NOTICE|AUTHORS)' | Sort-Object Name
        if (!$files) { throw "缺少第三方许可 $($pkg.name)" }
        foreach ($item in $files) {
            "===== $($pkg.name) $($pkg.version) | $($item.Name) ====="
            Get-Content -LiteralPath $item.FullName -Raw -Encoding utf8
        }
    }
    $notices | Set-Content -LiteralPath "$bin\第三方许可.txt" -Encoding utf8BOM
} finally {
    $env:CARGO_HOME = $previous
}
$exe = Join-Path $root 'KeycapSimulator-1.0-windows-x64-setup.exe'
& $Compiler /Q "/DPayload=$bin" "/O$root" "$PSScriptRoot\keycap.iss"
if ($LASTEXITCODE) { throw '生成安装包失败。' }
$hash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.ToLowerInvariant()
"$hash  $(Split-Path -Leaf $exe)" | Set-Content -LiteralPath "$exe.sha256" -Encoding ascii
Get-Item -LiteralPath $exe,"$exe.sha256"
