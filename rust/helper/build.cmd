@echo off
setlocal
chcp 65001 >nul
set "CSC=%SystemRoot%\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
if not exist "%CSC%" (
  echo csc.exe of .NET Framework 4.x (64-bit) not found: "%CSC%"
  echo Install the .NET Framework 4.8 Developer Pack to get csc.exe.
  exit /b 1
)
set "LHMDIR=%~dp0..\..\lhm"
if not exist "%LHMDIR%\LibreHardwareMonitorLib.dll" (
  echo LibreHardwareMonitorLib.dll not found in "%LHMDIR%".
  echo Run setup_sensors.ps1 / run.bat to download the LHM libraries into lhm.
  exit /b 1
)
if not exist "%LHMDIR%\RAMSPDToolkit-NDD.dll" (
  echo RAMSPDToolkit-NDD.dll not found in "%LHMDIR%".
  echo Run setup_sensors.ps1 / run.bat to download all LHM libraries into lhm.
  exit /b 1
)
"%CSC%" /nologo /target:exe /platform:x64 /optimize+ /debug- /codepage:65001 /lib:"%LHMDIR%" /r:"%LHMDIR%\LibreHardwareMonitorLib.dll" /r:"%LHMDIR%\RAMSPDToolkit-NDD.dll" /out:"%~dp0AstryxSensors.exe" "%~dp0AstryxSensors.cs"
if errorlevel 1 (
  echo Build failed.
  exit /b 1
)
echo Built: "%~dp0AstryxSensors.exe"
exit /b 0
