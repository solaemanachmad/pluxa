# Pluxa Zero-Config Agent Launcher (Windows PowerShell)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$HubUrl = '__HUB_URL__'
$WsUrl = $HubUrl -replace '^http', 'ws'

$BinDir = Join-Path $env:LOCALAPPDATA 'Pluxa\bin'
New-Item -ItemType Directory -Force -Path $BinDir | Out-Null
$AgentExe = Join-Path $BinDir 'agent.exe'

if (-not (Test-Path -LiteralPath $AgentExe) -or $env:PLUXA_UPDATE -eq '1') {
    Write-Host "[Pluxa] Downloading Windows Agent from $HubUrl/bin/agent.exe ..." -ForegroundColor Cyan
    Invoke-WebRequest -UseBasicParsing -Uri "$HubUrl/bin/agent.exe" -OutFile $AgentExe
}

if ($env:Path -notlike "*$BinDir*") {
    $env:Path = "$BinDir;$env:Path"
}
$UserPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if ($UserPath -notlike "*$BinDir*") {
    [Environment]::SetEnvironmentVariable('Path', "$BinDir;$UserPath", 'User')
}

$DeviceName = if ($env:PLUXA_NAME) { $env:PLUXA_NAME } else { $env:COMPUTERNAME.ToLower() }
$Mode = if ($env:PLUXA_MODE) { $env:PLUXA_MODE } else { 'workspace' }
$WorkDir = if ($env:PLUXA_DIR) { $env:PLUXA_DIR } else { (Join-Path $PWD 'workspace') }
New-Item -ItemType Directory -Force -Path $WorkDir | Out-Null

Write-Host "[Pluxa] Starting agent '$DeviceName' (mode: $Mode, dir: $WorkDir)..." -ForegroundColor Green
$ArgsList = @('--hub', "$WsUrl/ws/agent", '--name', $DeviceName, '--mode', $Mode, '--workspace', $WorkDir)
if ($env:PLUXA_EPHEMERAL -eq '1') { $ArgsList += '--ephemeral' }

& $AgentExe @ArgsList
