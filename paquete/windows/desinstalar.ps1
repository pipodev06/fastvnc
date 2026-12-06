# Desinstala fastvnc-servidor de Windows.
#
# Uso (PowerShell como administrador):
#   powershell -ExecutionPolicy Bypass -File .\desinstalar.ps1 [-Purgar]
# Con -Purgar también borra %LOCALAPPDATA%\FastVNC (configuración, certificado,
# contraseña y logs). Sin -Purgar se conservan para una reinstalación con la misma huella.

[CmdletBinding()]
param([switch]$Purgar)

$ErrorActionPreference = 'Stop'
$NOMBRE = 'FastVNC Servidor'

$identidad = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $identidad.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Write-Host 'Error: ejecuta PowerShell como administrador.' -ForegroundColor Red
    exit 1
}

Get-Process -Name 'fastvnc-servidor-fondo' -ErrorAction SilentlyContinue | Stop-Process -Force
Unregister-ScheduledTask -TaskName $NOMBRE -Confirm:$false -ErrorAction SilentlyContinue
Get-NetFirewallRule -DisplayName $NOMBRE -ErrorAction SilentlyContinue | Remove-NetFirewallRule
Start-Sleep -Milliseconds 500
$programa = Join-Path $env:ProgramFiles $NOMBRE
if (Test-Path $programa) { Remove-Item $programa -Recurse -Force }
Write-Host 'Programa, tarea de inicio y regla de firewall eliminados.'

$datos = Join-Path $env:LOCALAPPDATA 'FastVNC'
if ($Purgar) {
    if (Test-Path $datos) { Remove-Item $datos -Recurse -Force }
    Write-Host "Datos borrados ($datos)."
} else {
    Write-Host "Se conservan la configuración y la contraseña en $datos (usa -Purgar para borrarlas)."
}
