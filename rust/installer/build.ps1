# Astryx (Rust) - build exe + sidecar cam bien + gom thu muc Astryx + bo cai Inno Setup.
# Chay tren Windows PowerShell 5.1:
#   powershell -ExecutionPolicy Bypass -File rust\installer\build.ps1
# Tham so: -Version, -TargetDir, -OutDir, -NoInstaller, -Trial
param(
    [string]$Version = '',
    [string]$TargetDir = '',
    [string]$OutDir = '',
    [switch]$NoInstaller,
    [switch]$Trial
)

$ErrorActionPreference = 'Stop'

$ScriptDir = $PSScriptRoot
$RustDir = Split-Path -Parent $ScriptDir
$Root = Split-Path -Parent $RustDir

if ([string]::IsNullOrWhiteSpace($Version)) {
    $cargoToml = Join-Path $RustDir 'Cargo.toml'
    if (-not (Test-Path -LiteralPath $cargoToml -PathType Leaf)) {
        throw "Khong thay $cargoToml"
    }
    $toml = [System.IO.File]::ReadAllText($cargoToml)
    $m = [regex]::Match($toml, '(?ms)^\[workspace\.package\].*?^\s*version\s*=\s*"([^"]+)"')
    if (-not $m.Success) {
        throw "Khong doc duoc version trong [workspace.package] cua $cargoToml"
    }
    $Version = $m.Groups[1].Value.Trim()
}
$Version = $Version.Trim()
if ($Version -notmatch '^[0-9A-Za-z][0-9A-Za-z._+-]*$') {
    throw "Version khong hop le: '$Version'"
}
if ([string]::IsNullOrWhiteSpace($TargetDir)) { $TargetDir = Join-Path $RustDir 'target' }
if ([string]::IsNullOrWhiteSpace($OutDir)) { $OutDir = Join-Path $RustDir 'dist' }
$TargetDir = [System.IO.Path]::GetFullPath($TargetDir)
$OutDir = [System.IO.Path]::GetFullPath($OutDir)

# Chi xoa dung thu muc do script tao: la con truc tiep cua Parent va ten Leaf.
function Remove-OwnedDir {
    param([string]$Dir, [string]$Parent, [string]$Leaf)
    if ([string]::IsNullOrWhiteSpace($Dir) -or [string]::IsNullOrWhiteSpace($Parent) -or [string]::IsNullOrWhiteSpace($Leaf)) {
        throw 'Duong dan xoa rong'
    }
    $dirFull = [System.IO.Path]::GetFullPath($Dir).TrimEnd('\')
    $parentFull = [System.IO.Path]::GetFullPath($Parent).TrimEnd('\')
    $expect = (Join-Path $parentFull $Leaf).TrimEnd('\')
    if (-not [string]::Equals($dirFull, $expect, [System.StringComparison]::OrdinalIgnoreCase)) {
        throw "Tu choi xoa thu muc khong do script tao: $dirFull"
    }
    if (Test-Path -LiteralPath $dirFull) {
        Remove-Item -LiteralPath $dirFull -Recurse -Force
    }
}

# Loc rac khi chep: __pycache__, .py, log, ban sao luu, file tam.
function Test-SkipEntry {
    param(
        [string]$Rel,
        [bool]$IsDir,
        [string[]]$ExcludeRel,
        [string[]]$ExcludeNames,
        [string[]]$ExcludeExt
    )
    $relNorm = $Rel.Replace('/', '\')
    $lower = $relNorm.ToLowerInvariant()
    $name = Split-Path -Leaf $relNorm
    if ($lower -match '(^|\\)(__pycache__|\.git|logs)(\\|$)') { return $true }
    foreach ($ex in $ExcludeRel) {
        if ([string]::IsNullOrWhiteSpace($ex)) { continue }
        $e = $ex.Replace('/', '\').Trim('\').ToLowerInvariant()
        if ($lower -eq $e -or $lower.StartsWith($e + '\')) { return $true }
    }
    foreach ($ex in $ExcludeNames) {
        if ($ex -and ($name -ieq $ex)) { return $true }
    }
    if ($IsDir) {
        if ($name -ieq '__pycache__' -or $name -ieq '.git' -or $name -ieq 'logs') { return $true }
        return $false
    }
    $ext = [System.IO.Path]::GetExtension($name).ToLowerInvariant()
    foreach ($ex in $ExcludeExt) {
        if ($ex -and ($ext -ieq $ex)) { return $true }
    }
    if ($ext -in @('.py', '.pyc', '.pyo', '.log', '.tmp', '.bak', '.old', '.orig', '.swp')) { return $true }
    if ($name.EndsWith('~') -or $name -ieq 'Thumbs.db' -or $name -ieq '.DS_Store') { return $true }
    if ($name -match '(?i)(\.bak|\.old|\.orig|\.backup)($|\.)') { return $true }
    return $false
}

function Copy-File {
    param([string]$Src, [string]$Dst)
    $srcPath = Join-Path $Root $Src
    if (-not (Test-Path -LiteralPath $srcPath -PathType Leaf)) { throw "Thieu file nguon: $Src" }
    $dstPath = Join-Path $Stage $Dst
    $parent = Split-Path -Parent $dstPath
    if ($parent -and -not (Test-Path -LiteralPath $parent -PathType Container)) {
        New-Item -ItemType Directory -Path $parent -Force | Out-Null
    }
    Copy-Item -LiteralPath $srcPath -Destination $dstPath -Force
}

function Copy-Tree {
    param(
        [string]$Src,
        [string]$Dst,
        [string[]]$ExcludeRel = @(),
        [string[]]$ExcludeNames = @(),
        [string[]]$ExcludeExt = @()
    )
    $srcPath = Join-Path $Root $Src
    if (-not (Test-Path -LiteralPath $srcPath -PathType Container)) { throw "Thieu thu muc nguon: $Src" }
    $srcFull = (Resolve-Path -LiteralPath $srcPath).Path.TrimEnd('\')
    $dstFull = Join-Path $Stage $Dst
    if (-not (Test-Path -LiteralPath $dstFull -PathType Container)) {
        New-Item -ItemType Directory -Path $dstFull -Force | Out-Null
    }
    foreach ($item in @(Get-ChildItem -LiteralPath $srcFull -Recurse -Force)) {
        $rel = $item.FullName.Substring($srcFull.Length).TrimStart('\')
        $isDir = $item.PSIsContainer
        if (Test-SkipEntry -Rel $rel -IsDir $isDir -ExcludeRel $ExcludeRel -ExcludeNames $ExcludeNames -ExcludeExt $ExcludeExt) { continue }
        $target = Join-Path $dstFull $rel
        if ($isDir) {
            if (-not (Test-Path -LiteralPath $target -PathType Container)) {
                New-Item -ItemType Directory -Path $target -Force | Out-Null
            }
        } else {
            $targetDir = Split-Path -Parent $target
            if ($targetDir -and -not (Test-Path -LiteralPath $targetDir -PathType Container)) {
                New-Item -ItemType Directory -Path $targetDir -Force | Out-Null
            }
            Copy-Item -LiteralPath $item.FullName -Destination $target -Force
        }
    }
}

# Tim ISCC giong build_installer.bat: Inno Setup 6 roi 7, Program Files (x86), Program Files, LOCALAPPDATA\Programs.
function Find-Iscc {
    $bases = @()
    if (${env:ProgramFiles(x86)}) { $bases += ${env:ProgramFiles(x86)} }
    if ($env:ProgramFiles) { $bases += $env:ProgramFiles }
    if ($env:LOCALAPPDATA) { $bases += (Join-Path $env:LOCALAPPDATA 'Programs') }
    foreach ($ed in @('Inno Setup 6', 'Inno Setup 7')) {
        foreach ($base in $bases) {
            $cand = Join-Path (Join-Path $base $ed) 'ISCC.exe'
            if (Test-Path -LiteralPath $cand -PathType Leaf) { return $cand }
        }
    }
    return $null
}

$Stage = $null
$tmp = $null
$tmpLeaf = $null
$failure = $null

try {
    # 1. Build ban Rust (release, offline, chi package astryx).
    Write-Host '[1/4] cargo build --release --offline -p astryx...'
    $oldTarget = $env:CARGO_TARGET_DIR
    $oldFlags = $env:CARGO_ENCODED_RUSTFLAGS
    Push-Location -LiteralPath $RustDir
    try {
        $env:CARGO_TARGET_DIR = $TargetDir
        # Bo duong dan may build (co ten tai khoan) khoi exe. Bien nay THAY rustflags
        # trong .cargo/config.toml nen phai ghi lai crt-static.
        $rustup = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE '.rustup' }
        $env:CARGO_ENCODED_RUSTFLAGS = @('-C', 'target-feature=+crt-static',
            "--remap-path-prefix=$rustup=rustup", "--remap-path-prefix=$RustDir=astryx") -join [char]0x1f
        & cargo build --release --offline -p astryx
        $code = $LASTEXITCODE
    } finally {
        $env:CARGO_TARGET_DIR = $oldTarget
        $env:CARGO_ENCODED_RUSTFLAGS = $oldFlags
        Pop-Location
    }
    if ($code -ne 0) { throw "cargo build that bai (ma $code)" }

    $releaseDir = Join-Path $TargetDir 'release'
    $builtExe = Join-Path $releaseDir 'astryx.exe'
    if (-not (Test-Path -LiteralPath $builtExe -PathType Leaf)) {
        $builtExe = Join-Path $releaseDir 'Astryx.exe'
        if (-not (Test-Path -LiteralPath $builtExe -PathType Leaf)) {
            throw "Không tìm thấy Astryx.exe trong $releaseDir."
        }
    }
    # Ten DLL import/delay-load trong PE la chuoi ASCII ket thuc bang NUL.
    $exeText = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes($builtExe))
    if ($exeText -match '(?i)(?:VCRUNTIME140|MSVCP140)[A-Z0-9_.-]*\.dll(?=\x00)') {
        throw "Astryx.exe còn phụ thuộc $($Matches[0]). Hãy build MSVC với CRT tĩnh (+crt-static)."
    }

    # 2. Bien dich sidecar C# bang csc .NET Framework 4.x (x64).
    #    X: la o mang: chep DLL + ma ve %TEMP% tren o may roi Unblock-File truoc khi bien dich.
    Write-Host '[2/4] Bien dich AstryxSensors.exe...'
    $csc = Join-Path $env:SystemRoot 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    if (-not (Test-Path -LiteralPath $csc -PathType Leaf)) {
        throw "Khong thay csc.exe cua .NET Framework 4.x (x64): $csc"
    }
    if ([string]::IsNullOrWhiteSpace($env:TEMP)) { throw 'Thieu bien moi truong TEMP' }
    $tmpLeaf = 'astryx-rs-build-' + [Guid]::NewGuid().ToString('N')
    $tmp = Join-Path $env:TEMP $tmpLeaf
    New-Item -ItemType Directory -Path $tmp -Force | Out-Null

    $srcCs = Join-Path $Root 'rust\helper\AstryxSensors.cs'
    if (-not (Test-Path -LiteralPath $srcCs -PathType Leaf)) { throw "Khong thay $srcCs" }
    $csTmp = Join-Path $tmp 'AstryxSensors.cs'
    Copy-Item -LiteralPath $srcCs -Destination $csTmp -Force
    Unblock-File -LiteralPath $csTmp

    $lhmSrc = Join-Path $Root 'lhm'
    foreach ($dll in @('LibreHardwareMonitorLib.dll', 'RAMSPDToolkit-NDD.dll')) {
        $dllSrc = Join-Path $lhmSrc $dll
        if (-not (Test-Path -LiteralPath $dllSrc -PathType Leaf)) { throw "Khong thay $dllSrc" }
        $dllTmp = Join-Path $tmp $dll
        Copy-Item -LiteralPath $dllSrc -Destination $dllTmp -Force
        Unblock-File -LiteralPath $dllTmp
    }

    $exeTmp = Join-Path $tmp 'AstryxSensors.exe'
    $cscArgs = @(
        '/nologo',
        '/warn:4',
        '/target:exe',
        '/platform:x64',
        '/optimize+',
        '/codepage:65001',
        ('/lib:' + $tmp),
        ('/r:' + (Join-Path $tmp 'LibreHardwareMonitorLib.dll')),
        ('/r:' + (Join-Path $tmp 'RAMSPDToolkit-NDD.dll')),
        ('/out:' + $exeTmp),
        $csTmp
    )
    & $csc @cscArgs
    $code = $LASTEXITCODE
    if ($code -ne 0) { throw "csc that bai (ma $code)" }
    if (-not (Test-Path -LiteralPath $exeTmp -PathType Leaf)) { throw "csc khong tao duoc $exeTmp" }
    Unblock-File -LiteralPath $exeTmp

    # 3. Gom vao <OutDir>\Astryx, chi chep thu app can luc chay.
    Write-Host '[3/4] Gom thu muc Astryx...'
    if (Test-Path -LiteralPath $OutDir -PathType Leaf) { throw "OutDir la file: $OutDir" }
    if (-not (Test-Path -LiteralPath $OutDir -PathType Container)) {
        New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
    }
    $Stage = Join-Path $OutDir 'Astryx'
    Remove-OwnedDir -Dir $Stage -Parent $OutDir -Leaf 'Astryx'
    New-Item -ItemType Directory -Path $Stage -Force | Out-Null

    Copy-Item -LiteralPath $builtExe -Destination (Join-Path $Stage 'Astryx.exe') -Force
    Copy-Item -LiteralPath $exeTmp -Destination (Join-Path $Stage 'AstryxSensors.exe') -Force

    $utf8 = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText((Join-Path $Stage 'VERSION'), $Version, $utf8)
    if (-not $Trial) {
        [System.IO.File]::WriteAllText((Join-Path $Stage 'astryx.mode'), 'full', $utf8)
    }

    # Danh sach chep - check.py doc cac dong Copy-File / Copy-Tree nay.
    Copy-Tree -Src 'assets' -Dst 'assets' -ExcludeRel @('original_rgb', 'vga_lcd\pet.gif', 'board_glacial.png')
    Copy-Tree -Src 'web' -Dst 'web'
    Copy-Tree -Src 'turzx\fonts' -Dst 'turzx\fonts'
    Copy-Tree -Src 'turzx\assets' -Dst 'turzx\assets'
    Copy-Tree -Src 'lhm' -Dst 'lhm' -ExcludeNames @('LibreHardwareMonitor.exe', 'LibreHardwareMonitor.exe.config', 'LibreHardwareMonitor.config', 'Aga.Controls.dll', 'OxyPlot.dll', 'OxyPlot.WindowsForms.dll', 'Microsoft.Win32.TaskScheduler.dll') -ExcludeExt @('.pdb', '.xml')
    Copy-File -Src 'tools\PresentMon.exe' -Dst 'tools\PresentMon.exe'
    Copy-File -Src 'LICENSE' -Dst 'LICENSE'
    Copy-File -Src 'THIRD_PARTY_NOTICES.md' -Dst 'THIRD_PARTY_NOTICES.md'

    # 4. Bo cai Inno Setup (tru khi -NoInstaller).
    if (-not $NoInstaller) {
        Write-Host '[4/4] Tao bo cai Inno Setup...'
        $iscc = Find-Iscc
        if (-not $iscc) {
            Write-Host 'Chua co Inno Setup - dang cai bang winget...'
            try {
                & winget install -e --id JRSoftware.InnoSetup --accept-package-agreements --accept-source-agreements
            } catch {
                Write-Host ("winget loi: " + $_.Exception.Message)
            }
            $iscc = Find-Iscc
        }
        if (-not $iscc) {
            throw 'Khong tim thay Inno Setup 6.6+ hoac 7. Cai tay: https://jrsoftware.org/isdl.php'
        }
        $iss = Join-Path $ScriptDir 'Astryx-rs.iss'
        if (-not (Test-Path -LiteralPath $iss -PathType Leaf)) { throw "Khong thay $iss" }
        $isccArgs = @(
            '/Q',
            ('/DAppVersion=' + $Version),
            ('/DAppSource=' + $Stage),
            ('/DAppOut=' + $OutDir)
        )
        if ($Trial) { $isccArgs += '/DTrialInstaller=1' }
        $isccArgs += $iss
        Push-Location -LiteralPath $ScriptDir
        try {
            & $iscc @isccArgs
            $code = $LASTEXITCODE
        } finally {
            Pop-Location
        }
        if ($code -ne 0) { throw "ISCC that bai (ma $code)" }

        $setup = Join-Path $OutDir ('Astryx_Setup_' + $Version + '.exe')
        if (-not (Test-Path -LiteralPath $setup -PathType Leaf)) { throw "Khong thay file cai dat: $setup" }
        $info = Get-Item -LiteralPath $setup
        $hash = (Get-FileHash -LiteralPath $setup -Algorithm SHA256).Hash
        Write-Host ('File cai dat: ' + $setup)
        Write-Host ('Co: ' + $info.Length + ' byte')
        Write-Host ('SHA-256: ' + $hash)
    } else {
        Write-Host ('Bo qua bo cai (-NoInstaller). Thu muc app: ' + $Stage)
    }
    Write-Host 'Hoan tat.'
} catch {
    $failure = $_.Exception.Message
} finally {
    if ($tmp -and $tmpLeaf) {
        try {
            Remove-OwnedDir -Dir $tmp -Parent $env:TEMP -Leaf $tmpLeaf
        } catch {
            Write-Host ("Khong xoa duoc thu muc tam: " + $_.Exception.Message)
        }
    }
}

if ($failure) {
    Write-Host ("LOI: " + $failure) -ForegroundColor Red
    exit 1
}
exit 0
