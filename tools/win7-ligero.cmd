@echo off
rem Aligera Windows 7 para usarlo dentro de v64 (la CPU emulada es el recurso escaso).
rem Ejecutar DENTRO de Windows 7: clic derecho, "Ejecutar como administrador".
rem No borra nada. Para deshacerlo:  win7-ligero.cmd deshacer
net session >nul 2>&1 || (echo Ejecutalo como administrador. & pause & exit /b 1)
if /i "%1"=="deshacer" goto deshacer

rem Servicios que trabajan en segundo plano: indexacion, Superfetch, temas/Aero, ventanas DWM
for %%S in (WSearch SysMain UxSms Themes) do (
  sc stop %%S >nul 2>&1
  sc config %%S start= disabled >nul
)
rem Tareas programadas pesadas: desfragmentacion y analisis de rendimiento (WinSAT)
schtasks /change /tn "\Microsoft\Windows\Defrag\ScheduledDefrag" /disable >nul 2>&1
schtasks /change /tn "\Microsoft\Windows\Maintenance\WinSAT" /disable >nul 2>&1
rem Sin hibernacion (libera en disco tanto como la RAM), sin suspension y sin apagar pantalla
powercfg -h off
powercfg -change -standby-timeout-ac 0
powercfg -change -monitor-timeout-ac 0
rem Efectos visuales al minimo, sin salvapantallas ni fondo
reg add "HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects" /v VisualFXSetting /t REG_DWORD /d 2 /f >nul
reg add "HKCU\Control Panel\Desktop\WindowMetrics" /v MinAnimate /t REG_SZ /d 0 /f >nul
reg add "HKCU\Control Panel\Desktop" /v DragFullWindows /t REG_SZ /d 0 /f >nul
reg add "HKCU\Control Panel\Desktop" /v ScreenSaveActive /t REG_SZ /d 0 /f >nul
reg add "HKCU\Control Panel\Desktop" /v Wallpaper /t REG_SZ /d "" /f >nul
rem Sin animacion en el arranque
bcdedit /set {current} quietboot on >nul
echo Hecho. Reinicia Windows para aplicarlo todo.
pause
exit /b 0

:deshacer
for %%S in (WSearch SysMain UxSms Themes) do sc config %%S start= auto >nul
schtasks /change /tn "\Microsoft\Windows\Defrag\ScheduledDefrag" /enable >nul 2>&1
schtasks /change /tn "\Microsoft\Windows\Maintenance\WinSAT" /enable >nul 2>&1
powercfg -h on
reg add "HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects" /v VisualFXSetting /t REG_DWORD /d 0 /f >nul
reg add "HKCU\Control Panel\Desktop\WindowMetrics" /v MinAnimate /t REG_SZ /d 1 /f >nul
reg add "HKCU\Control Panel\Desktop" /v DragFullWindows /t REG_SZ /d 1 /f >nul
bcdedit /deletevalue {current} quietboot >nul
echo Hecho. Reinicia Windows. El fondo y el salvapantallas se eligen de nuevo en Personalizar.
pause
