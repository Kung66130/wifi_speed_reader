@echo off
set "SHORTCUT_NAME=WifiMonitor.lnk"
set "STARTUP_FOLDER=%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup"

if exist "%STARTUP_FOLDER%\%SHORTCUT_NAME%" (
    del "%STARTUP_FOLDER%\%SHORTCUT_NAME%"
    echo Startup shortcut removed successfully.
) else (
    echo Startup shortcut not found.
)
pause
