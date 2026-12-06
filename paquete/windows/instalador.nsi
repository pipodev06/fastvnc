; Instalador de FastVNC Servidor para Windows (se compila con scripts/empaquetar-servidor-windows.sh).
; Extrae el paquete en una carpeta temporal y ejecuta instalar.ps1 en una consola visible, que
; pide la contraseña del visor y muestra la huella TLS. Hace falta administrador (firewall y
; Program Files).
Unicode true
!ifndef VERSION
  !define VERSION "0.0.0"
!endif
!ifndef ORIGEN
  !error "falta /DORIGEN=<carpeta con los .exe y los .ps1>"
!endif
!ifndef SALIDA
  !define SALIDA "fastvnc-servidor-setup.exe"
!endif

Name "FastVNC Servidor ${VERSION}"
OutFile "${SALIDA}"
RequestExecutionLevel admin
SilentInstall silent
ShowInstDetails nevershow

Section
  InitPluginsDir
  SetOutPath "$PLUGINSDIR\paquete"
  File "${ORIGEN}\fastvnc-servidor.exe"
  File "${ORIGEN}\fastvnc-servidor-fondo.exe"
  File "${ORIGEN}\instalar.ps1"
  File "${ORIGEN}\desinstalar.ps1"
  File "${ORIGEN}\LEEME.txt"
  ExecWait `powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "& '$PLUGINSDIR\paquete\instalar.ps1'; Write-Host; Read-Host 'Pulsa Enter para cerrar'"`
SectionEnd
