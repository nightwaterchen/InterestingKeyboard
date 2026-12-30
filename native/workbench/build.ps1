param(
    [string]$BuildRoot = (Join-Path $PSScriptRoot '..\..\build\workbench'),
    [switch]$Release,
    [switch]$Test
)

$ErrorActionPreference = 'Stop'
$BuildRoot = [IO.Path]::GetFullPath($BuildRoot)

$process = New-Object System.Diagnostics.ProcessStartInfo
$process.FileName = (Get-Command cargo.exe -ErrorAction Stop).Source
$process.WorkingDirectory = $PSScriptRoot
$process.UseShellExecute = $false
$process.EnvironmentVariables['TEMP'] = "$BuildRoot/tmp"
$process.EnvironmentVariables['TMP'] = "$BuildRoot/tmp"
$process.EnvironmentVariables['CARGO_TARGET_DIR'] = "$BuildRoot/target"
New-Item -ItemType Directory -Force "$BuildRoot/tmp" | Out-Null
$action = if ($Test) { 'test' } else { 'build' }
$mode = if ($Release) { '--release' } else { '' }
$process.Arguments = "$action --locked --jobs 4 $mode"
$child = [Diagnostics.Process]::Start($process)
if (!$child.HasExited) { $child.PriorityClass = 'BelowNormal' }
$child.WaitForExit()
exit $child.ExitCode
