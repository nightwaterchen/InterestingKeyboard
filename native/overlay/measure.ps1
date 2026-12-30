[CmdletBinding()]
param(
    [string]$Exe = (Join-Path $PSScriptRoot '..\..\build\bin\keycap-overlay.exe'),
    [string]$OutDir = '',
    [ValidateRange(10,1200)][int]$Duration = 120,
    [ValidateRange(10,1200)][int]$BaselineSeconds = 120,
    [ValidateRange(10,1200)][int]$IdleSeconds = 30,
    [ValidateRange(1,20)][int]$Rounds = 2,
    [ValidateRange(0,300)][int]$Gap = 30,
    [ValidateRange(15,240)][int]$Fps = 60,
    [ValidateSet('default','bounded','small','full','local','local-visuals','local-composite')][string[]]$Modes = @('bounded','full'),
    [switch]$ReferenceSmall,
    [string[]]$BurstModes = @(),
    [switch]$Burst
)

$ErrorActionPreference = 'Stop'
$task = Join-Path $PSScriptRoot '..\..\build\overlay'
$repo = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
if (!$OutDir) { $OutDir = Join-Path $task ('measure-' + (Get-Date -Format 'yyyyMMdd-HHmmss')) }
$OutDir = [IO.Path]::GetFullPath($OutDir)
$taskRoot = [IO.Path]::GetFullPath($task).TrimEnd('\') + '\'
if (!$OutDir.StartsWith($taskRoot, [StringComparison]::OrdinalIgnoreCase)) { throw "OutDir must be under $taskRoot" }
$Exe = (Resolve-Path -LiteralPath $Exe).ProviderPath
$profile = Join-Path $OutDir 'profile'
$temp = Join-Path $task 'tmp'
New-Item -ItemType Directory -Force -Path $OutDir,$profile,$temp | Out-Null
if (Test-Path -LiteralPath (Join-Path $profile 'keycap_profile.json')) { throw "Choose a new measurement output directory: $OutDir" }
$fixture = @{
    current_layout_id = 'full_104'
    assignments = @{full_104 = @{A='ice_clear'; F='frosted_blue'; N='metal_silver'; O='ceramic_white'; Space='wood_walnut'; Y='opaque_red'}}
    mouse_random_play_enabled = $false
    gamepad_random_play_enabled = $false
} | ConvertTo-Json -Depth 4
[IO.File]::WriteAllText((Join-Path $profile 'keycap_profile.json'), $fixture)
$oldProfile = $env:KEYCAP_USER_DIR
$oldTemp = $env:TEMP
$oldTmp = $env:TMP

function Assert-Quiet {
    $other = @(Get-Process -Name 'keycap-overlay','keycap-overlay-gpu','KeycapOverlay','keycap-workbench' -ErrorAction SilentlyContinue)
    if ($other.Count) { throw "Other keycap process is running: $($other.Id -join ', ')" }
}

function Measure-Case([string]$Label, [int]$SampleSeconds, [string]$Mode, [int]$Keys, [int]$ReplaySeconds) {
    Assert-Quiet
    $log = Join-Path $OutDir "$Label.log"
    $proc = $null
    $argsForSampler = @{ Label = $Label; Duration = $SampleSeconds; WarmupSeconds = 0; KeysPerSecond = 0; OutDir = $OutDir }
    try {
        if ($Mode) {
            $argsForApp = @('--fps',$Fps,'--exit-after',([Math]::Min(3600,$SampleSeconds * 3 + 60)),'--log',('"' + $log + '"'))
            if ($Mode -ne 'default') {
                $argsForApp += @{ bounded='--bounded-canvas'; local='--local-canvas'; 'local-visuals'='--local-visuals'; 'local-composite'='--local-composite'; small='--small-surface'; full='--full-surface' }[$Mode]
            }
            if ($Keys) {
                $argsForApp += @('--replay-keys',$Keys,'--replay-seconds',$ReplaySeconds,'--replay-delay',4)
            }
            $proc = Start-Process -FilePath $Exe -WorkingDirectory (Split-Path $Exe -Parent) -ArgumentList $argsForApp -WindowStyle Hidden -PassThru
            $limit = [DateTime]::UtcNow.AddSeconds(10)
            do {
                if ($proc.HasExited) { throw "Overlay exited early. See $log" }
                if ((Test-Path -LiteralPath $log) -and (Select-String -LiteralPath $log -Pattern '^ready ' -Quiet)) { break }
                Start-Sleep -Milliseconds 40
            } while ([DateTime]::UtcNow -lt $limit)
            if (!(Test-Path -LiteralPath $log) -or !(Select-String -LiteralPath $log -Pattern '^ready ' -Quiet)) { throw "Overlay startup timed out. See $log" }
            $argsForSampler.ProcessId = $proc.Id
            Start-Sleep -Seconds 3
        }
        & (Join-Path $repo 'tools\measure_overlay.ps1') @argsForSampler
        if ($Keys) {
            $expected = $Keys * $ReplaySeconds
            $settled = "replayed=$expected spawned=$expected live=0 "
            $limit = [DateTime]::UtcNow.AddSeconds(20)
            do {
                if ($proc.HasExited) { throw "Overlay exited early. See $log" }
                if ((Get-Content -LiteralPath $log -Tail 4) -match $settled) { break }
                Start-Sleep -Milliseconds 250
            } while ([DateTime]::UtcNow -lt $limit)
            if (!((Get-Content -LiteralPath $log -Tail 4) -match $settled)) {
                throw "Replay did not deliver and expire $expected keys. See $log"
            }
        }
    } finally {
        if ($proc -and !$proc.HasExited) {
            $null = $proc.CloseMainWindow()
            if (!$proc.WaitForExit(2500)) { $proc.Kill(); $proc.WaitForExit() }
        }
    }
    if ($proc -and $proc.ExitCode -ne 0) { throw "Overlay exited with $($proc.ExitCode). See $log" }
}

try {
    $env:KEYCAP_USER_DIR = $profile
    $env:TEMP = $temp
    $env:TMP = $temp
    [ordered]@{
        Windows = Get-CimInstance Win32_OperatingSystem | Select-Object Caption,Version,BuildNumber
        CPU = @(Get-CimInstance Win32_Processor | Select-Object Name,NumberOfLogicalProcessors)
        GPU = @(Get-CimInstance Win32_VideoController | Select-Object Name,DriverVersion,CurrentRefreshRate,CurrentHorizontalResolution,CurrentVerticalResolution)
        PowerPlan = powercfg /GetActiveScheme | Out-String
        Exe = $Exe
        ExeSHA256 = (Get-FileHash -LiteralPath $Exe).Hash
        Duration = $Duration
        BaselineSeconds = $BaselineSeconds
        IdleSeconds = $IdleSeconds
        Rounds = $Rounds
        Gap = $Gap
        Fps = $Fps
        Modes = $Modes
        ReferenceSmall = [bool]$ReferenceSmall
        BurstModes = $BurstModes
        Burst = [bool]$Burst
    } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $OutDir 'machine.json') -Encoding utf8
    for ($round = 1; $round -le $Rounds; $round++) {
        $order = @($Modes)
        if ($round % 2 -eq 0) { [Array]::Reverse($order) }
        if ($round -eq 1 -and $ReferenceSmall -and 'small' -notin $order) { $order += 'small' }
        Measure-Case "r${round}_baseline" $BaselineSeconds '' 0 0
        if ($Gap) { Start-Sleep -Seconds $Gap }
        if ($round -eq 1) {
            foreach ($mode in $order) {
                Measure-Case "r${round}_${mode}_idle" $IdleSeconds $mode 0 0
                if ($Gap) { Start-Sleep -Seconds $Gap }
            }
        }
        foreach ($mode in $order) {
            Measure-Case "r${round}_${mode}_replay" $Duration $mode 8 $Duration
            if ($Gap) { Start-Sleep -Seconds $Gap }
        }
    }
    if ($Burst) {
        $burstOrder = if ($BurstModes.Count) { $BurstModes } else { $Modes }
        foreach ($mode in $burstOrder) {
            Measure-Case "r1_${mode}_burst" 60 $mode 30 20
            if ($Gap) { Start-Sleep -Seconds $Gap }
        }
    }
} finally {
    $env:KEYCAP_USER_DIR = $oldProfile
    $env:TEMP = $oldTemp
    $env:TMP = $oldTmp
}
Write-Host "Results in $OutDir"
