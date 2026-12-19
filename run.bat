@echo off
chcp 65001 >nul
cd /d "%~dp0"

:: Tu dong xin quyen Administrator (can cho cam bien CPU/RAM + dieu khien quat)
net session >nul 2>&1
if %errorlevel% neq 0 (
    :: -ArgumentList '' (chay khong tham so) lam PowerShell 5.1 bao loi va khong hien UAC
    if "%~1"=="" (
        powershell -NoProfile -Command "Start-Process -FilePath '%~f0' -Verb RunAs"
    ) else (
        powershell -NoProfile -Command "Start-Process -FilePath '%~f0' -ArgumentList '%*' -Verb RunAs"
    )
    exit /b
)

:: Kiem tra Python
where python >nul 2>&1
if %errorlevel% neq 0 (
    echo [Astryx] Khong tim thay Python trong PATH. Vui long cai Python 3.10+.
    pause
    exit /b 1
)

:: Dam bao thu vien can thiet (bao gom pywebview)
python -c "import webview, PIL, hid, pystray" >nul 2>&1
if %errorlevel% neq 0 (
    echo [Astryx] Dang cai dat thu vien can thiet...
    python -m pip install -r requirements.txt
)

:: Khoi chay Astryx khong cua so console
where pythonw >nul 2>&1
if %errorlevel% equ 0 (
    start "" pythonw "%~dp0astryx.py" %*
) else (
    start "" python "%~dp0astryx.py" %*
)
exit /b 0
