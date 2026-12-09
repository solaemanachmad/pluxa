# Pluxa Zero-Config Agent Launcher (Windows PowerShell)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$HubUrl = '__HUB_URL__'
$WsUrl = $HubUrl -replace '^http', 'ws'

$BinDir = Join-Path $env:LOCALAPPDATA 'Pluxa\bin'
New-Item -ItemType Directory -Force -Path $BinDir | Out-Null
$AgentExe = Join-Path $BinDir 'agent.exe'

$QueryUpdate = '__UPDATE__'
if (-not (Test-Path -LiteralPath $AgentExe) -or $QueryUpdate -eq '1' -or $env:PLUXA_UPDATE -eq '1') {
    Write-Host "[Pluxa] Downloading Windows Agent from $HubUrl/bin/agent.exe ..." -ForegroundColor Cyan
    if (Get-Command curl.exe -ErrorAction SilentlyContinue) {
        & curl.exe -fsSL --ssl-no-revoke "$HubUrl/bin/agent.exe" -o $AgentExe
        if ($LASTEXITCODE -ne 0) { throw "Failed to download agent.exe (curl exit $LASTEXITCODE)" }
    } else {
        Invoke-WebRequest -UseBasicParsing -Uri "$HubUrl/bin/agent.exe" -OutFile $AgentExe
    }
}

if ($env:Path -notlike "*$BinDir*") {
    $env:Path = "$BinDir;$env:Path"
}
$UserPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if ($UserPath -notlike "*$BinDir*") {
    [Environment]::SetEnvironmentVariable('Path', "$BinDir;$UserPath", 'User')
}

$DefaultWorkDir = Join-Path $env:USERPROFILE 'Pluxa\workspace'
$QueryName = '__NAME__'
$QueryMode = '__MODE__'
$QueryDir = '__DIR__'
$QueryEphemeral = '__EPHEMERAL__'

$DeviceName = if ($QueryName) { $QueryName } elseif ($env:PLUXA_NAME) { $env:PLUXA_NAME } else { $env:COMPUTERNAME.ToLower() }
$Mode = if ($QueryMode) { $QueryMode } elseif ($env:PLUXA_MODE) { $env:PLUXA_MODE } else { 'workspace' }
$WorkDir = if ($QueryDir) { $QueryDir } elseif ($env:PLUXA_DIR) { $env:PLUXA_DIR } else { $DefaultWorkDir }

# Guard against running from C:\Windows\System32 with a relative path
if ([System.IO.Path]::IsPathRooted($WorkDir)) {
    $ResolvedDir = [System.IO.Path]::GetFullPath($WorkDir)
} else {
    $ResolvedDir = [System.IO.Path]::GetFullPath((Join-Path $PWD.Path $WorkDir))
}
if ($ResolvedDir -like "$env:SystemRoot*") {
    Write-Host "[Pluxa] Protected system directory detected ($ResolvedDir). Using $DefaultWorkDir instead." -ForegroundColor Yellow
    $WorkDir = $DefaultWorkDir
}

New-Item -ItemType Directory -Force -Path $WorkDir | Out-Null

Write-Host "[Pluxa] Starting agent '$DeviceName' (mode: $Mode, dir: $WorkDir)..." -ForegroundColor Green
$ArgsList = @('--hub', "$WsUrl/ws/agent", '--name', $DeviceName, '--mode', $Mode, '--workspace', $WorkDir)
if ($QueryEphemeral -eq '1' -or $env:PLUXA_EPHEMERAL -eq '1') { $ArgsList += '--ephemeral' }

& $AgentExe @ArgsList
