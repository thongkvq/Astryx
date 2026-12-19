# Dong bo Astryx tu ban phat trien (X:) sang ban chay that tren o local.
# Tien trinh Admin khong thay o mang map (X:), nen run.bat phai chay tu o local.
#   powershell -ExecutionPolicy Bypass -File deploy-local.ps1 [-Dest C:\Astryx] [-Run]
param([string]$Dest = 'C:\Astryx', [switch]$Run)

$Src = Split-Path $PSScriptRoot -Parent
if (Get-CimInstance Win32_Process -Filter "Name='pythonw.exe' OR Name='python.exe'" | Where-Object { $_.CommandLine -match 'astryx\.py' }) {
    Write-Host "Astryx dang chay - thoat app (khay > Thoat) roi chay lai." -ForegroundColor Yellow
}
# /MIR giu Dest giong het Src, tru cac thu muc/tep loai tru va du lieu rieng cua ban chay (logs)
robocopy $Src $Dest /MIR /XD .git .delegate setup-windows __pycache__ logs dist build installer /XF *.pyc /NFL /NDL /NJH /NP | Out-Host
if ($LASTEXITCODE -ge 8) { Write-Host "robocopy loi ($LASTEXITCODE)" -ForegroundColor Red; exit 1 }
Write-Host "Da dong bo $Src -> $Dest" -ForegroundColor Green
if ($Run) { Start-Process -FilePath (Join-Path $Dest 'run.bat') -WorkingDirectory $Dest }
