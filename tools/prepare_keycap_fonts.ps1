<#
.SYNOPSIS
  从固定的 Google Fonts 提交准备原始字体及各自的版权许可。只写程序的 assets/fonts。
  指定 -SourceDir 可从已下载的字体目录离线打包，例 -SourceDir .\assets\fonts。
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BinDir,
    [string]$SourceDir = ''
)
$ErrorActionPreference = 'Stop'
$indexPath = Join-Path $PSScriptRoot '..\native\appearance\assets\font-pack.json'
$pack = Get-Content -LiteralPath $indexPath -Encoding utf8 -Raw | ConvertFrom-Json
$folder = Join-Path ([IO.Path]::GetFullPath($BinDir)) 'assets\fonts'
$prefix = "https://raw.githubusercontent.com/google/fonts/$($pack.revision)/ofl"
foreach ($font in $pack.fonts) {
    $slug, $name = $font.file.Split('/')
    $target = Join-Path $folder $slug
    New-Item -ItemType Directory -Force -Path $target | Out-Null
    foreach ($part in @(@($name,$font.sha256),@('OFL.txt',$font.license))) {
        $file, $sha = $part
        $destination = Join-Path $target $file
        if ((Test-Path -LiteralPath $destination) -and (Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash -eq $sha) {
            continue
        }
        $tmp = "$destination.$PID.part"
        try {
            if ($SourceDir) {
                Copy-Item -LiteralPath (Join-Path $SourceDir "$slug\$file") -Destination $tmp
            } else {
                $url = "$prefix/$slug/$([Uri]::EscapeDataString($file))"
                Invoke-WebRequest -Uri $url -OutFile $tmp -TimeoutSec 90 -UseBasicParsing
            }
            if ((Get-FileHash -LiteralPath $tmp -Algorithm SHA256).Hash -ne $sha) {
                throw "字体或许可校验失败 $slug/$file"
            }
            [IO.File]::Copy($tmp,$destination,$true)
        } finally {
            if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp }
        }
    }
}
Copy-Item -LiteralPath $indexPath -Destination (Join-Path $folder 'font-pack.json') -Force
Write-Host "已核对 $($pack.fonts.Count) 款字体和各自的 OFL 许可。$folder"
