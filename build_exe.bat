@echo off
chcp 65001 >nul
cd /d "%~dp0"
set /p VER=<VERSION

echo [Astryx v%VER%] Dang dong goi Astryx.exe...
python -m pip show pyinstaller >nul 2>&1
if %errorlevel% neq 0 (
    echo [Astryx] Dang cai PyInstaller...
    python -m pip install pyinstaller
)

:: Ban 1 file: Astryx.spec chi bat ONEFILE roi dung chung cau hinh trong Astryx_dir.spec
python -m PyInstaller --noconfirm --clean Astryx.spec

if %errorlevel% equ 0 (
    echo.
    echo [Astryx v%VER%] Hoan tat! File nam tai: dist\Astryx.exe
) else (
    echo.
    echo [Astryx v%VER%] Dong goi that bai!
)
pause
