# Instala fastvnc-servidor en Windows para el usuario actual (ADR-013).
#
# - Programa en "C:\Program Files\FastVNC Servidor".
# - Configuración, certificado y contraseña en %LOCALAPPDATA%\FastVNC (privados del usuario).
# - Arranca al iniciar sesión (tarea programada, sin ventana) y ahora mismo.
# - Regla de firewall: solo TCP en el puerto elegido, solo desde la red local.
#
# Uso (PowerShell como administrador, en la carpeta del paquete):
#   powershell -ExecutionPolicy Bypass -File .\instalar.ps1 [-Escucha 192.168.100.239:5950]
# Repetirlo actualiza el programa y conserva la configuración y la contraseña.

[CmdletBinding()]
param(
    # IP:PUERTO de escucha. Por defecto: la IP de la LAN de este equipo y el puerto 5950.
    [string]$Escucha
)

$ErrorActionPreference = 'Stop'
$NOMBRE = 'FastVNC Servidor'

function Salir([string]$mensaje) {
    Write-Host "Error: $mensaje" -ForegroundColor Red
    exit 1
}

$identidad = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $identidad.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Salir 'ejecuta PowerShell como administrador (hace falta para el firewall y Program Files).'
}

$origen = $PSScriptRoot
foreach ($exe in 'fastvnc-servidor.exe', 'fastvnc-servidor-fondo.exe') {
    if (-not (Test-Path (Join-Path $origen $exe))) { Salir "falta $exe junto a este script." }
}

$programa = Join-Path $env:ProgramFiles $NOMBRE
$datos = Join-Path $env:LOCALAPPDATA 'FastVNC'
$config = Join-Path $datos 'servidor.toml'
$cli = Join-Path $programa 'fastvnc-servidor.exe'
$fondo = Join-Path $programa 'fastvnc-servidor-fondo.exe'

# 1. Programa (se detiene la instancia en ejecución para poder reemplazarlo).
Get-Process -Name 'fastvnc-servidor-fondo' -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 500
New-Item -ItemType Directory -Force -Path $programa | Out-Null
Copy-Item (Join-Path $origen 'fastvnc-servidor.exe') $programa -Force
Copy-Item (Join-Path $origen 'fastvnc-servidor-fondo.exe') $programa -Force
Copy-Item (Join-Path $origen 'desinstalar.ps1') $programa -Force -ErrorAction SilentlyContinue
Write-Host "Programa instalado en $programa"

# 2. Configuración (solo si no existe).
New-Item -ItemType Directory -Force -Path $datos | Out-Null
if (-not (Test-Path $config)) {
    if (-not $Escucha) {
        $red = Get-NetIPConfiguration | Where-Object { $_.IPv4DefaultGateway -and $_.NetAdapter.Status -eq 'Up' } | Select-Object -First 1
        if (-not $red) { Salir 'no se encontró la IP de la red local; usa -Escucha IP:PUERTO.' }
        $Escucha = "$($red.IPv4Address[0].IPAddress):5950"
    }
    if ($Escucha -notmatch '^(\d{1,3}\.){3}\d{1,3}:\d{1,5}$') { Salir "-Escucha debe ser IP:PUERTO (recibido: $Escucha)." }
    $ip = [System.Net.IPAddress]::Parse($Escucha.Split(':')[0])
    $b = $ip.GetAddressBytes()
    $privada = $b[0] -eq 10 -or ($b[0] -eq 172 -and $b[1] -ge 16 -and $b[1] -le 31) -or ($b[0] -eq 192 -and $b[1] -eq 168)
    if (-not $privada) { Salir "$ip no es una IP de red privada." }
    $contenido = @"
# Configuración de fastvnc-servidor (Windows). Ver README.md.
escucha = "$Escucha"
directorio_datos = '$datos'

[fuente]
tipo = "pantalla"
# monitor = 0   # 0 = principal; 1, 2... los demás

[video]
encoder = "auto"
fps_maximo = 30
bitrate_kbps = 6000
"@
    [System.IO.File]::WriteAllText($config, $contenido, (New-Object System.Text.UTF8Encoding $false))
    Write-Host "Configuración creada en $config (escucha $Escucha)"
} else {
    Write-Host "Se conserva la configuración de $config"
}
$puerto = [int](((Select-String -Path $config -Pattern '^\s*escucha\s*=\s*"([^"]+)"').Matches[0].Groups[1].Value).Split(':')[-1])

# 3. Contraseña de FastVNC (solo la primera vez).
if (-not (Test-Path (Join-Path $datos 'contrasena.hash'))) {
    Write-Host ''
    Write-Host 'Define la contraseña que se pedirá en el visor (mínimo 8 caracteres):'
    & $cli contrasena --config $config
    if ($LASTEXITCODE -ne 0) { Salir 'no se guardó la contraseña.' }
}

# 4. Firewall: solo este programa, solo TCP en el puerto, solo desde la subred local.
Get-NetFirewallRule -DisplayName $NOMBRE -ErrorAction SilentlyContinue | Remove-NetFirewallRule
New-NetFirewallRule -DisplayName $NOMBRE -Direction Inbound -Action Allow -Program $fondo `
    -Protocol TCP -LocalPort $puerto -RemoteAddress LocalSubnet -Profile Private, Domain | Out-Null
# mDNS (UDP 5353): para que el visor lo encuentre solo en la lista "En la red".
New-NetFirewallRule -DisplayName $NOMBRE -Direction Inbound -Action Allow -Program $fondo `
    -Protocol UDP -LocalPort 5353 -RemoteAddress LocalSubnet -Profile Private, Domain | Out-Null
Write-Host "Firewall: permitido TCP $puerto y mDNS (UDP 5353) desde la red local (perfiles Privado y Dominio)"
$publica = Get-NetConnectionProfile | Where-Object { $_.NetworkCategory -eq 'Public' }
if ($publica) {
    Write-Host "Aviso: la red '$($publica[0].Name)' está como Pública y la regla no aplica ahí." -ForegroundColor Yellow
    Write-Host "       Cámbiala a Privada en Configuración > Red e Internet si es tu red de casa u oficina." -ForegroundColor Yellow
}

# 5. Arranque al iniciar sesión, con el usuario actual y sin privilegios de administrador.
$usuario = "$env:USERDOMAIN\$env:USERNAME"
$accion = New-ScheduledTaskAction -Execute $fondo -Argument "--config `"$config`""
$disparador = New-ScheduledTaskTrigger -AtLogOn -User $usuario
$principal = New-ScheduledTaskPrincipal -UserId $usuario -LogonType Interactive -RunLevel Limited
$ajustes = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) -RestartCount 3 `
    -RestartInterval (New-TimeSpan -Minutes 1) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
Register-ScheduledTask -TaskName $NOMBRE -Action $accion -Trigger $disparador -Principal $principal `
    -Settings $ajustes -Description 'Escritorio remoto FastVNC (servidor)' -Force | Out-Null
Start-ScheduledTask -TaskName $NOMBRE
Start-Sleep -Seconds 2
if (Get-Process -Name 'fastvnc-servidor-fondo' -ErrorAction SilentlyContinue) {
    Write-Host 'Servidor en ejecución; arrancará solo al iniciar sesión.' -ForegroundColor Green
} else {
    Write-Host "El servidor no arrancó: revisa $(Join-Path $datos 'servidor.log')" -ForegroundColor Red
}

# 6. Huella TLS para comparar en el visor la primera vez.
Write-Host ''
Write-Host 'Huella TLS (debe coincidir con la que muestra el visor):'
& $cli huella --config $config
