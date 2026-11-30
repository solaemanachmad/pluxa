# Pluxa Per-User Agent Bootstrap (Windows PowerShell)
$ErrorActionPreference = 'Stop'
$HubUrl = '__HUB_URL__'
$WsUrl = $HubUrl -replace '^http', 'ws'
$Root = Join-Path $env:LOCALAPPDATA 'Pluxa'
New-Item -ItemType Directory -Force -Path $Root | Out-Null

Write-Host "[Pluxa] Prepared user directory: $Root" -ForegroundColor Cyan
Write-Host "[Pluxa] Hub Endpoint: $HubUrl" -ForegroundColor Cyan
Write-Host "Start the agent binary with:"
Write-Host "  agent.exe --hub $WsUrl/ws/agent --name $($env:COMPUTERNAME.ToLower()) --mode workspace --workspace $PWD" -ForegroundColor Green
