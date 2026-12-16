@echo off
set "TARGET_PATH=%~dp0rust_monitor\target\release\wifi_monitor_rs.exe"
set "WORK_DIR=%~dp0rust_monitor\target\release"
set "SHORTCUT_NAME=WifiMonitor.lnk"
set "STARTUP_FOLDER=%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup"

if not exist "%TARGET_PATH%" (
    echo Error: %TARGET_PATH% not found. 
    echo Please build the application first to create the executable.
    pause
    exit /b
)

echo Creating startup shortcut...
powershell -Command "$WshShell = New-Object -ComObject WScript.Shell; $Shortcut = $WshShell.CreateShortcut('%STARTUP_FOLDER%\%SHORTCUT_NAME%'); $Shortcut.TargetPath = '%TARGET_PATH%'; $Shortcut.WorkingDirectory = '%WORK_DIR%'; $Shortcut.Save()"

if exist "%STARTUP_FOLDER%\%SHORTCUT_NAME%" (
    echo Success! WifiMonitor will now start automatically when you log in.
) else (
    echo Failed to create shortcut.
)
pause
