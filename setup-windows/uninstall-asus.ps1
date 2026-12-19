# Go Armoury Crate va cac app ASUS tranh quyen voi GLACIS.
# Chay bang PowerShell (Admin). Script tu xin quyen Admin neu thieu.
#   powershell -ExecutionPolicy Bypass -File uninstall-asus.ps1          -> go tat ca
#   powershell -ExecutionPolicy Bypass -File uninstall-asus.ps1 -Check   -> chi liet ke phan con sot
param([switch]$Check)

$ErrorActionPreference = 'Continue'
$ToolZip  = Join-Path $env:USERPROFILE 'Downloads\Armoury_Crate_Uninstall_Tool.zip'
$ToolHash = '8D9FBAC0A27C8FB6C6878E1AAC4085E21DAD83173B26AD5EFADC583C1E999872'   # ASUS cong bo, v2.4.3.0
$ToolDir  = Join-Path $env:USERPROFILE 'Downloads\ArmouryCrateUninstall'

# App go them theo yeu cau (ten hien trong Apps & features)
$Extra = '^(GPU Tweak III|GPU Tweak III Install|GPUTweak III Mobile|ROG FAN XPERT 4|GameFirst)$'
# Phan con sot cua Armoury Crate / Aura, chi go neu tool ASUS bo sot
$Leftover = 'Armoury|AURA|Aura SDK|ROG Live|GameSDK|ASUS Framework|AIOFan HAL|Ambient HAL|AniMeVision|ROGFont|ASUS Update Helper'

function Get-AsusEntries {
    $keys = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
            'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*',
            'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
    Get-ItemProperty $keys -ErrorAction SilentlyContinue |
        Where-Object { $_.DisplayName -and ($_.Publisher -match 'ASUS' -or $_.DisplayName -match 'ASUS|Armoury|AURA|ROG') }
}

function Show-Leftovers {
    Write-Host "`n=== Muc ASUS con trong Apps & features ===" -ForegroundColor Cyan
    Get-AsusEntries | Sort-Object DisplayName | Format-Table DisplayName, DisplayVersion -AutoSize | Out-String -Width 160 | Write-Host
    Write-Host "=== Service ASUS con lai ===" -ForegroundColor Cyan
    Get-Service | Where-Object { $_.Name -match 'Armoury|Asus|\bROG\b|LightingService|AURA' -or $_.DisplayName -match 'ASUS|Armoury|\bROG\b|AURA' } |
        Format-Table Status, StartType, Name, DisplayName -AutoSize | Out-String -Width 160 | Write-Host
    Write-Host "=== Scheduled task \ASUS\ ===" -ForegroundColor Cyan
    Get-ScheduledTask -TaskPath '\ASUS\' -ErrorAction SilentlyContinue | Format-Table TaskName, State -AutoSize | Out-String | Write-Host
    Write-Host "=== Thu muc con lai ===" -ForegroundColor Cyan
    $Folders | Where-Object { Test-Path $_ } | ForEach-Object { Write-Host "  $_" }
    $wpbt = Get-Item "$env:windir\System32\wpbbin.exe" -ErrorAction SilentlyContinue
    $boot = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime
    if ($wpbt -and $wpbt.LastWriteTime -ge $boot) {   # BIOS ghi lai file nay moi lan khoi dong khi WPBT bat
        Write-Host "`n!! wpbbin.exe co mat: BIOS dang bat 'Download & Install ARMOURY CRATE app' (WPBT) -> se tu cai lai Armoury Crate. Tat trong BIOS." -ForegroundColor Yellow
    }
}

$Folders = "$env:ProgramFiles\ASUS", "${env:ProgramFiles(x86)}\ASUS", "$env:ProgramData\ASUS"

if ($Check) { Show-Leftovers; return }

$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) {
    Start-Process powershell -Verb RunAs -ArgumentList "-NoExit -ExecutionPolicy Bypass -File `"$PSCommandPath`""
    return
}

function Invoke-Uninstall($e) {
    $name = $e.DisplayName
    $cmd  = if ($e.QuietUninstallString) { $e.QuietUninstallString } else { $e.UninstallString }
    if (-not $cmd) { Write-Host "  bo qua (khong co lenh go): $name" -ForegroundColor DarkYellow; return }
    if ($cmd -match '\{[0-9A-Fa-f-]{36}\}' -and $cmd -match 'msiexec') {
        $guid = $Matches[0]
        Write-Host "  MSI  $name"
        Start-Process msiexec.exe -ArgumentList "/x $guid /qn /norestart" -Wait
        return
    }
    if ($cmd -match '^\s*"([^"]+)"\s*(.*)$') { $exe = $Matches[1]; $argl = $Matches[2] }
    else { $exe, $argl = $cmd -split '\s+', 2 }
    if (-not $e.QuietUninstallString -and $exe -match 'unins\d+\.exe$') { $argl = "$argl /VERYSILENT /SUPPRESSMSGBOXES /NORESTART" }
    Write-Host "  EXE  $name  ($exe $argl)"
    if (Test-Path $exe) { Start-Process -FilePath $exe -ArgumentList $argl -Wait }
    else { Write-Host "  khong thay file go: $exe" -ForegroundColor DarkYellow }
}

# 1. Dung cac tien trinh dang giu thiet bi
Get-Process | Where-Object { $_.Name -match '^(ArmouryCrate.*|ArmourySocketServer|ArmourySwAgent|ArmouryHtmlDebugServer|LightingService|ROGLiveService|GPUTweak.*|FanXpert.*|GameFirst.*)$' } |
    ForEach-Object { Write-Host "Dung $($_.Name)"; Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }

# 2. GPU Tweak III, Fan Xpert 4, GameFirst
Write-Host "`n=== Go GPU Tweak III, ROG Fan Xpert 4, GameFirst ===" -ForegroundColor Cyan
Get-AsusEntries | Where-Object { $_.DisplayName -match $Extra } | Sort-Object DisplayName -Unique | ForEach-Object { Invoke-Uninstall $_ }

# 3. Tool go chinh thuc cua ASUS (kiem tra SHA-256 truoc khi chay)
Write-Host "`n=== Armoury Crate Uninstall Tool ===" -ForegroundColor Cyan
if (-not (Test-Path $ToolZip)) {
    Write-Host "Khong thay $ToolZip - bo qua (Armoury Crate da go tay)." -ForegroundColor Yellow
} else {
    $h = (Get-FileHash $ToolZip -Algorithm SHA256).Hash
    if ($h -ne $ToolHash) {
        Write-Host "SHA-256 KHONG KHOP ($h) - khong chay." -ForegroundColor Red
    } else {
        Expand-Archive $ToolZip -DestinationPath $ToolDir -Force
        $exe = Get-ChildItem $ToolDir -Recurse -Filter *.exe | Select-Object -First 1
        Write-Host "Chay $($exe.FullName) - lam theo cua so cua ASUS, KHOAN khoi dong lai neu no hoi."
        Start-Process -FilePath $exe.FullName -WorkingDirectory $exe.DirectoryName -Wait
    }
}

# 4. Phan tool ASUS bo sot
Write-Host "`n=== Don phan con sot ===" -ForegroundColor Cyan
Get-AsusEntries | Where-Object { $_.DisplayName -match $Leftover } | Sort-Object DisplayName -Unique | ForEach-Object { Invoke-Uninstall $_ }

# 5. Service, scheduled task, driver va thu muc con sot
Write-Host "`n=== Service / task / thu muc ===" -ForegroundColor Cyan
foreach ($s in 'AsusUpdateCheck', 'asus', 'asusm', 'AsusROGLSLService', 'Asusgio3') {
    if (Get-Service $s -ErrorAction SilentlyContinue) { Write-Host "  xoa service $s"; sc.exe stop $s | Out-Null; sc.exe delete $s | Out-Null }
}
Get-ScheduledTask -TaskPath '\ASUS\' -ErrorAction SilentlyContinue | ForEach-Object {
    Write-Host "  xoa task \ASUS\$($_.TaskName)"; Unregister-ScheduledTask -TaskName $_.TaskName -TaskPath '\ASUS\' -Confirm:$false
}
foreach ($f in $Folders) {
    if (Test-Path $f) { Write-Host "  xoa $f"; Remove-Item $f -Recurse -Force -ErrorAction SilentlyContinue }
}

Show-Leftovers
Write-Host "`nXong. Vao BIOS tat: Tool > ASUS Armoury Crate > Download & Install ARMOURY CRATE app = Disabled, roi khoi dong lai." -ForegroundColor Green
