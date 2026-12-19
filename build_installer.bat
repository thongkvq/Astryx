@echo off
chcp 65001 >nul
cd /d "%~dp0"
set /p VER=<VERSION
echo ==================================================
echo   Astryx v%VER% - Tao bo cai dat thuong mai (Setup)
echo ==================================================
echo   Bo cai kieu bootstrapper: may cai thieu WebView2 / PawnIO
echo   thi bo cai tu tai dung thanh phan do roi cai.
echo.

:: 1. Thu vien Python + PyInstaller
echo [1/5] Kiem tra thu vien Python...
python -m pip install -q -r requirements.txt pyinstaller || goto :fail

:: 2. Dong goi dang thu muc -> dist\Astryx\
echo [2/5] Dang dong goi Astryx (dang thu muc)...
python -m PyInstaller --noconfirm --clean Astryx_dir.spec || goto :fail
if not exist "dist\Astryx\Astryx.exe" (
    echo Khong thay dist\Astryx\Astryx.exe sau khi dong goi.
    goto :fail
)

:: 3. (v2.3.4) Bo cai kieu bootstrapper: KHONG kem WebView2/PawnIO nua.
::    May cai thieu thanh phan nao thi bo cai tu tai thanh phan do (co thanh tien do).
echo [3/5] Bo cai kieu bootstrapper - bo qua buoc tai thanh phan offline.

:: 4. (Tuy chon) Ky so Astryx.exe - can chung chi code signing (.pfx)
::    Dat file vao sign\astryx.pfx va dat bien moi truong ASTRYX_PFX_PASS truoc khi chay.
call :sign "dist\Astryx\Astryx.exe"

:: 5. Inno Setup
set "ISCC="
for %%P in ("%ProgramFiles(x86)%\Inno Setup 6\ISCC.exe" "%ProgramFiles%\Inno Setup 6\ISCC.exe" "%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe" "%ProgramFiles(x86)%\Inno Setup 7\ISCC.exe" "%ProgramFiles%\Inno Setup 7\ISCC.exe" "%LOCALAPPDATA%\Programs\Inno Setup 7\ISCC.exe") do (
    if exist %%P set "ISCC=%%~P"
)
if not defined ISCC (
    echo [5/5] Chua co Inno Setup - dang cai bang winget...
    winget install -e --id JRSoftware.InnoSetup --accept-package-agreements --accept-source-agreements
    for %%P in ("%ProgramFiles(x86)%\Inno Setup 6\ISCC.exe" "%ProgramFiles%\Inno Setup 6\ISCC.exe" "%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe" "%ProgramFiles(x86)%\Inno Setup 7\ISCC.exe" "%ProgramFiles%\Inno Setup 7\ISCC.exe" "%LOCALAPPDATA%\Programs\Inno Setup 7\ISCC.exe") do (
        if exist %%P set "ISCC=%%~P"
    )
)
if not defined ISCC (
    echo Khong tim thay Inno Setup 6.6+ hoac 7. Cai tay: https://jrsoftware.org/isdl.php roi chay lai.
    goto :fail
)
echo [5/5] Dang tao file cai dat...
"%ISCC%" /Q Astryx.iss || (
    echo Neu bao "Can Inno Setup 6.6 tro len": chay  winget upgrade JRSoftware.InnoSetup  roi chay lai.
    goto :fail
)
call :sign "installer\Astryx_Setup_%VER%.exe"

echo.
echo Hoan tat! File cai dat: installer\Astryx_Setup_%VER%.exe
echo Chep file nay sang may khac la cai duoc. May thieu WebView2/PawnIO thi can mang de tu tai.
pause
exit /b 0

:: ---------------------------------------------------------------
:sign
if not exist "sign\astryx.pfx" exit /b 0
if not defined ASTRYX_PFX_PASS (
    echo   [ky so] Co sign\astryx.pfx nhung chua dat ASTRYX_PFX_PASS - bo qua ky.
    exit /b 0
)
set "SIGNTOOL="
for /f "delims=" %%S in ('dir /b /s "%ProgramFiles(x86)%\Windows Kits\10\bin\*signtool.exe" 2^>nul ^| findstr /i "x64"') do set "SIGNTOOL=%%S"
if not defined SIGNTOOL (
    echo   [ky so] Khong thay signtool.exe ^(cai Windows SDK^) - bo qua ky.
    exit /b 0
)
echo   [ky so] %~1
"%SIGNTOOL%" sign /f "sign\astryx.pfx" /p "%ASTRYX_PFX_PASS%" /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 "%~1"
exit /b 0

:fail
echo.
echo Tao bo cai dat THAT BAI - xem loi o tren.
pause
exit /b 1
