<#
.SYNOPSIS
  Sets up OpenXClient with its assistant on one Windows computer in one run: installs the
  OpenXClient MSI, puts llama.cpp's llama-server and the assistant's model beside each other,
  and has Windows start the helper at every boot. Nothing in Milestone is changed.

.DESCRIPTION
  The steps, each skipped when there is nothing to do:
    1. OpenXClient    -Msi (else the one OpenXClient-*-win-x64.msi beside this script) is installed (or upgraded) and the service awaited.
    2. Model          -Model (a .gguf; else openxclient-assistant-Q4_K_M.gguf beside this script) is checked against -ModelSha256 and copied into -Folder.
    3. llama.cpp      the Windows build of the llama.cpp release -LlamaTag (b13409, the one the
                      model was tried with) is downloaded from GitHub (CUDA when an NVIDIA card is
                      found, else CPU), its SHA-256 compared with the one GitHub lists, and unpacked
                      into -Folder. -UpdateLlama takes it again over one already there.
    4. Start at boot  a scheduled task "OpenXClient assistant helper" runs llama-server as
                      LOCAL SERVICE at every start of Windows, on 127.0.0.1 only, and is started now.
    5. Check          waits until the helper answers /health.

  What stays for a person: the first setup of OpenXClient (management server and service account)
  and, as an administrator, Connection > Assistant > address http://127.0.0.1:<Port>. The script
  never asks for or keeps a password.

  -Remove stops and deletes the scheduled task and -Folder; OpenXClient stays (it is removed
  under Apps like any program).

  The helper must run on the computer of the OpenXClient service: the service accepts a loopback
  address only. Run this script elevated, with Windows PowerShell 5.1 or PowerShell 7.

.EXAMPLE
  Install.cmd in the unpacked zip of a release: the MSI, the model and this script lie beside it, nothing to give.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools\install-assistant.ps1 -Msi .\OpenXClient-0.2.0-win-x64.msi -Model .\openxclient-assistant-Q4_K_M.gguf

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools\install-assistant.ps1 -Model .\openxclient-assistant-Q4_K_M.gguf -Gpu cpu
#>
[CmdletBinding()]
param(
    [string] $Msi,
    [string] $Model,
    # SHA-256 of the model of the release "model-round10" of the training repository; give another for another model.
    [string] $ModelSha256 = 'da1a92fbdcac74ab505518f363502f613fdb5246e5c57aa98d49d08537eee992',
    [string] $Folder = (Join-Path $env:ProgramFiles 'OpenXClient Assistant'),
    [ValidateRange(1, 65535)] [int] $Port = 8080,
    [ValidateSet('auto', 'cpu', 'cuda')] [string] $Gpu = 'auto',
    [string] $LlamaTag = 'b13409',
    [switch] $UpdateLlama,
    [switch] $Remove
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue' # Invoke-WebRequest is many times slower with its progress bar
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
$TaskName = 'OpenXClient assistant helper'
# SHA-256 of the Windows zips of llama.cpp b13409, as GitHub listed them on 2026-12-17: checked even where GitHub lists none.
$Known = @{
    'llama-b13409-bin-win-cuda-12.4-x64.zip' = 'bca96a6734b4a03e6229bc773047752a70a337951311450c339402c9fee24fba'
    'cudart-llama-bin-win-cuda-12.4-x64.zip' = '8c79a9b226de4b3cacfd1f83d24f962d0773be79f1e7b75c6af4ded7e32ae1d6'
    'llama-b13409-bin-win-cpu-x64.zip'       = 'ad24386308a83f5c28ecb31343afad4c801374958711b6633c139774f0dee8db'
}

function Say($text) { Write-Host "== $text" }

$me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run this script as an administrator (it installs a service and a scheduled task).'
}

if ($Remove) {
    if (Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue) {
        Stop-ScheduledTask -TaskName $TaskName
        Unregister-ScheduledTask -TaskName $TaskName -Confirm:$false
    }
    # only a folder this script filled is deleted, whatever -Folder says
    if ((Test-Path (Join-Path $Folder 'llama-server.exe')) -or (Test-Path (Join-Path $Folder 'model.gguf'))) { Remove-Item $Folder -Recurse -Force }
    Say 'The helper and its folder are gone; set Connection > Assistant to empty in OpenXClient.'
    return
}

# 1. OpenXClient (the one OpenXClient MSI beside this script when -Msi is not given, as in the release's zip)
if (-not $Msi) {
    $found = @(Get-ChildItem -Path $PSScriptRoot -Filter 'OpenXClient-*-win-x64.msi' -File -ErrorAction SilentlyContinue)
    if ($found.Count -eq 1) { $Msi = $found[0].FullName }
}
if ($Msi) {
    $msiPath = (Resolve-Path $Msi).Path
    Say "Installing $msiPath"
    $p = Start-Process msiexec.exe -ArgumentList '/i', "`"$msiPath`"", '/passive', '/norestart' -Wait -PassThru
    if ($p.ExitCode -notin 0, 3010) { throw "The installer ended with $($p.ExitCode)." }
    $until = (Get-Date).AddSeconds(60)
    while ((Get-Service OpenXClient -ErrorAction SilentlyContinue).Status -ne 'Running') {
        if ((Get-Date) -gt $until) { throw 'The service OpenXClient did not start within 60 s. Its log is in %ProgramData%\OpenXClient.' }
        Start-Sleep -Seconds 2
    }
    Say 'OpenXClient runs'
} elseif (-not (Get-Service OpenXClient -ErrorAction SilentlyContinue)) {
    Write-Warning 'OpenXClient is not installed here and no -Msi was given: the helper is set up, but nothing will ask it.'
}

New-Item -ItemType Directory -Force -Path $Folder | Out-Null
# LOCAL SERVICE runs the helper: it reads the folder, nobody but administrators writes to it.
& icacls.exe $Folder /grant '*S-1-5-19:(OI)(CI)RX' | Out-Null
if ($LASTEXITCODE -ne 0) { throw "icacls could not give LOCAL SERVICE read access to $Folder." }

# 2. Model
$modelHere = Join-Path $Folder 'model.gguf'
$beside = Join-Path $PSScriptRoot 'openxclient-assistant-Q4_K_M.gguf'
if (-not $Model -and (Test-Path $beside)) { $Model = $beside }
# a running helper holds the model and llama-server.exe open
if (Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue) { Stop-ScheduledTask -TaskName $TaskName; Start-Sleep -Seconds 2 }
if ($Model) {
    $modelFrom = (Resolve-Path $Model).Path
    Say "Checking $modelFrom"
    $sum = (Get-FileHash $modelFrom -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($sum -ne $ModelSha256.ToLowerInvariant()) { throw "The model's SHA-256 is $sum, not $ModelSha256. Download it again." }
    Copy-Item $modelFrom $modelHere -Force
} elseif (-not (Test-Path $modelHere)) {
    throw 'Give the model with -Model <file.gguf> (from the release "model-round10" of the training repository).'
}

# 3. llama.cpp
$server = Join-Path $Folder 'llama-server.exe'
if ($Gpu -eq 'auto') {
    $Gpu = if (Get-CimInstance Win32_VideoController | Where-Object Name -Match 'NVIDIA') { 'cuda' } else { 'cpu' }
}
if ($UpdateLlama -or -not (Test-Path $server)) {
    Say "Looking for the Windows build of llama.cpp $LlamaTag ($Gpu)"
    $r = Invoke-RestMethod "https://api.github.com/repos/ggml-org/llama.cpp/releases/tags/$LlamaTag" -Headers @{ 'User-Agent' = 'openxclient-install' }
    $pick = $null
    if ($Gpu -eq 'cuda') {
        $main = $r.assets | Where-Object name -Match '^llama-.+-bin-win-cuda-([\d.]+)-x64\.zip$' | Sort-Object name | Select-Object -First 1 # the oldest CUDA asks the least of the driver
        if ($main) {
            $cuda = [regex]::Match($main.name, 'cuda-([\d.]+)-x64').Groups[1].Value
            $rt = $r.assets | Where-Object name -Match "^cudart-.+-win-cuda-$([regex]::Escape($cuda))-x64\.zip$" | Select-Object -First 1
            if ($rt) { $pick = @{ tag = $r.tag_name; assets = @($main, $rt) } }
        }
    } else {
        $main = $r.assets | Where-Object name -Match '^llama-.+-bin-win-cpu-x64\.zip$' | Select-Object -First 1
        if ($main) { $pick = @{ tag = $r.tag_name; assets = @($main) } }
    }
    if (-not $pick) { throw "The llama.cpp release $LlamaTag has no Windows build for $Gpu. Give another with -LlamaTag." }
    Say "Taking llama.cpp $($pick.tag)"
    $tmp = Join-Path ([IO.Path]::GetTempPath()) "llama-$([guid]::NewGuid())"
    New-Item -ItemType Directory -Path $tmp | Out-Null
    try {
        foreach ($a in $pick.assets) {
            $zip = Join-Path $tmp $a.name
            Invoke-WebRequest $a.browser_download_url -OutFile $zip -UseBasicParsing -Headers @{ 'User-Agent' = 'openxclient-install' }
            $want = if ($Known.ContainsKey($a.name)) { $Known[$a.name] } elseif ($a.digest -match '^sha256:([0-9a-f]{64})$') { $Matches[1] } else { $null }
            if ($want) {
                if ((Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant() -ne $want) { throw "$($a.name) does not match its SHA-256 $want." }
            } else {
                Write-Warning "No SHA-256 is known for $($a.name); it was taken over HTTPS without one."
            }
            Expand-Archive $zip -DestinationPath $Folder -Force
        }
    } finally {
        Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
    }
    $found = Get-ChildItem $Folder -Recurse -Filter llama-server.exe | Select-Object -First 1
    if (-not $found) { throw "The llama.cpp download holds no llama-server.exe; look into $Folder." }
    if ($found.FullName -ne $server) { Get-ChildItem $found.DirectoryName | Copy-Item -Destination $Folder -Recurse -Force } # a zip with a folder inside
}

# 4. Start at boot
Say "Scheduled task `"$TaskName`""
$arguments = @('-m', "`"$modelHere`"", '--host', '127.0.0.1', '--port', $Port, '--jinja', '--reasoning-budget', '0', '-c', '4096')
if ($Gpu -eq 'cuda') { $arguments += @('-ngl', '99') }
$action = New-ScheduledTaskAction -Execute $server -Argument ($arguments -join ' ') -WorkingDirectory $Folder
$trigger = New-ScheduledTaskTrigger -AtStartup
$principal = New-ScheduledTaskPrincipal -UserId 'NT AUTHORITY\LOCAL SERVICE' -LogonType ServiceAccount
$settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
if (Get-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue) { Stop-ScheduledTask -TaskName $TaskName }
Register-ScheduledTask -TaskName $TaskName -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null
Start-ScheduledTask -TaskName $TaskName

# 5. Check
# The first start on a new computer may take several minutes (measured 4 to 5.5 on a fresh lab with a T4: the first
# CUDA set-up, perhaps the virus scanner); later starts take seconds.
Say 'Waiting for the helper to load the model (the first start can take several minutes)'
$started = Get-Date
$said = $started
$answers = $false
while ($true) {
    try {
        $h = Invoke-RestMethod "http://127.0.0.1:$Port/health" -TimeoutSec 5
        if ($h.status -eq 'ok') { $answers = $true; break }
    } catch { }
    if ((Get-Date) -gt $started.AddMinutes(10)) { break }
    if ((Get-Date) -gt $said.AddSeconds(30)) {
        $said = Get-Date
        Write-Host ("    still loading the model ({0:N0} s)" -f ((Get-Date) - $started).TotalSeconds)
    }
    Start-Sleep -Seconds 3
}
if ($answers) {
    Say "The helper answers on http://127.0.0.1:$Port"
} else {
    Write-Warning "The helper did not answer on port $Port within 10 minutes. It may still be starting: try http://127.0.0.1:$Port/health in a while. If it never answers, start `"$server`" by hand with the same arguments to see why."
}
Write-Host ''
Write-Host 'Left to do in OpenXClient (https://localhost:5290, or the port given to the installer):'
Write-Host '  - the first setup, if this is a new installation;'
Write-Host "  - as an administrator: Connection > Assistant > address http://127.0.0.1:$Port, Save."
