; Astryx (Rust) - bo cai dat thuong mai (Inno Setup 6.6+ / 7). Build bang rust\installer\build.ps1
; - Kieu BOOTSTRAPPER (v2.3.4): bo cai tu quet may, thieu thanh phan nao (WebView2, PawnIO) thi tu tai dung
;   thanh phan do (co thanh tien do) roi cai. May da du thi khong can mang.
; - Trang "Kiem tra he thong" truoc khi cai; trong luc cai hien danh sach thanh phan + dau tich xanh.
#define AppName "Astryx"
#define AppPublisher "Đào Trọng Hiếu"
; Nguon, phien ban, thu muc ra nhan qua /D cua ISCC (khong doc file VERSION)
#ifndef AppVersion
  #error Thieu /DAppVersion=<phien ban>
#endif
#ifndef AppSource
  #error Thieu /DAppSource=<thu muc chua Astryx.exe/gom file>
#endif
#ifndef AppOut
  #error Thieu /DAppOut=<thu muc ra file Setup>
#endif
#define AppExe "Astryx.exe"
; Thanh phan tai khi thieu. WebView2: bootstrapper chinh thuc cua Microsoft (~2 MB, tu tai ban moi nhat).
; PawnIO: ghim ban 2.2.0 + kiem SHA-256 (giong build_installer.bat cu) -> file tai ve sai la bo cai tu tu choi.
#define WV2Setup "MicrosoftEdgeWebview2Setup.exe"
#define WV2Url "https://go.microsoft.com/fwlink/p/?LinkId=2124703"
#define PawnSetup "PawnIO_setup.exe"
#define PawnUrl "https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe"
#define PawnSha "1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032"

#if Ver < EncodeVer(6,6,0)
  #error Can Inno Setup 6.6 tro len (giao dien sang/toi theo Windows). Cap nhat: winget upgrade JRSoftware.InnoSetup
#endif

; Phien ban cho VersionInfo phai la so hop le (bo duoi -alpha / +build, giu x.y.z)
#define VerNoPlus AppVersion
#if Pos("+", VerNoPlus) > 0
  #define VerCoreTmp Copy(VerNoPlus, 1, Pos("+", VerNoPlus) - 1)
#else
  #define VerCoreTmp VerNoPlus
#endif
#if Pos("-", VerCoreTmp) > 0
  #define VerCore Copy(VerCoreTmp, 1, Pos("-", VerCoreTmp) - 1)
#else
  #define VerCore VerCoreTmp
#endif

[Setup]
AppId={{3EB1246D-6A44-4563-AB87-B7D75888FE81}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppCopyright=© 2026 {#AppPublisher}
VersionInfoVersion={#VerCore}.0
VersionInfoCompany={#AppPublisher}
VersionInfoDescription={#AppName} Setup
VersionInfoProductName={#AppName}
VersionInfoProductVersion={#VerCore}.0
VersionInfoProductTextVersion={#AppVersion}
VersionInfoCopyright=© 2026 {#AppPublisher}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
DisableWelcomePage=no
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir={#AppOut}
OutputBaseFilename=Astryx_Setup_{#AppVersion}
SetupIconFile=..\..\assets\app_icon.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName} {#AppVersion}
; Giao dien: tu sang/toi theo Windows, mau lay tu app (styles.css): toi #11141C, sang #ECEEF2, nhan garnet/champagne
WizardStyle=modern dynamic windows11 hidebevels
WizardSizePercent=125
WizardBackColor=#F3F4F7
WizardBackColorDynamicDark=#11141C
WizardImageFile=..\..\installer_assets\wizard_light_202.png,..\..\installer_assets\wizard_light_336.png,..\..\installer_assets\wizard_light_430.png,..\..\installer_assets\wizard_light_534.png
WizardImageFileDynamicDark=..\..\installer_assets\wizard_dark_202.png,..\..\installer_assets\wizard_dark_336.png,..\..\installer_assets\wizard_dark_430.png,..\..\installer_assets\wizard_dark_534.png
WizardImageBackColor=#ECEEF2
WizardImageBackColorDynamicDark=#11141C
WizardSmallImageFile=..\..\installer_assets\small_light_55.png,..\..\installer_assets\small_light_110.png,..\..\installer_assets\small_light_165.png
WizardSmallImageFileDynamicDark=..\..\installer_assets\small_dark_55.png,..\..\installer_assets\small_dark_110.png,..\..\installer_assets\small_dark_165.png
WizardSmallImageBackColor=#F3F4F7
WizardSmallImageBackColorDynamicDark=#11141C
Compression=lzma2/max
SolidCompression=yes
; nen o tien trinh 64-bit rieng (ISCC 32-bit de bao "Out of memory" khi goi lon)
LZMAUseSeparateProcess=yes
CloseApplications=no
ShowLanguageDialog=no

[Languages]
Name: "vi"; MessagesFile: "compiler:Default.isl"

[Messages]
SetupAppTitle=Cài đặt
SetupWindowTitle=Cài đặt %1
ButtonBack=< &Quay lại
ButtonNext=&Tiếp >
ButtonInstall=&Cài đặt
ButtonOK=OK
ButtonCancel=Huỷ
ButtonYes=&Có
ButtonNo=&Không
ButtonFinish=&Hoàn tất
ButtonBrowse=&Chọn...
ButtonWizardBrowse=C&họn...
ButtonNewFolder=&Tạo thư mục mới
BrowseDialogTitle=Chọn thư mục
BrowseDialogLabel=Chọn 1 thư mục trong danh sách rồi bấm OK.
ExitSetupTitle=Thoát cài đặt
ExitSetupMessage=Cài đặt chưa xong. Thoát bây giờ thì Astryx sẽ chưa được cài.%n%nBạn có thể chạy lại bộ cài bất cứ lúc nào.%n%nThoát cài đặt?
WelcomeLabel1=Chào mừng đến với bộ cài [name]
WelcomeLabel2=Bộ cài sẽ cài [name/ver] vào máy.%n%nĐiều khiển màn hình 5", đèn ARGB, LED RAM, quạt và bơm của ROG Crosshair X870E Glacial, màn TURZX 5.2" và nước làm mát (T_Sensor, LEAKSHIELD).%n%nBộ cài tự kiểm tra máy: thiếu thành phần nào sẽ tự tải đúng thành phần đó rồi cài. Máy đã đủ thì không cần mạng.
WizardSelectDir=Chọn nơi cài đặt
SelectDirDesc=Cài [name] vào đâu?
SelectDirLabel3=Bộ cài sẽ cài [name] vào thư mục sau.
SelectDirBrowseLabel=Bấm Tiếp để tiếp tục. Muốn chọn thư mục khác thì bấm Chọn.
DiskSpaceGBLabel=Cần ít nhất [gb] GB dung lượng trống.
DiskSpaceMBLabel=Cần ít nhất [mb] MB dung lượng trống.
WizardSelectTasks=Tuỳ chọn thêm
SelectTasksDesc=Bạn muốn bộ cài làm thêm gì?
SelectTasksLabel2=Chọn các tuỳ chọn thêm cho [name], rồi bấm Tiếp.
WizardReady=Sẵn sàng cài đặt
ReadyLabel1=Bộ cài đã sẵn sàng cài [name] vào máy.
ReadyLabel2a=Bấm Cài đặt để bắt đầu, hoặc Quay lại để xem lại lựa chọn.
ReadyLabel2b=Bấm Cài đặt để bắt đầu.
ReadyMemoDir=Nơi cài đặt:
ReadyMemoTasks=Tuỳ chọn thêm:
WizardPreparing=Chuẩn bị cài đặt
PreparingDesc=Bộ cài đang chuẩn bị cài [name].
WizardInstalling=Đang cài đặt
InstallingLabel=Đang cài [name] và các thành phần cần thiết, vui lòng chờ.
FinishedHeadingLabel=Cài đặt [name] hoàn tất
FinishedLabelNoIcons=[name] đã được cài vào máy.
FinishedLabel=[name] đã được cài vào máy. Mở app từ Start Menu hoặc icon ngoài Desktop.
ClickFinish=Bấm Hoàn tất để đóng bộ cài.
RunEntryExec=Mở %1 ngay
ConfirmUninstall=Gỡ hoàn toàn %1?%n%nCài đặt của bạn (màu đèn, đường cong quạt...) vẫn được giữ lại để lần sau cài lại dùng tiếp.
UninstallStatusLabel=Đang gỡ %1, vui lòng chờ.
UninstalledAll=Đã gỡ %1 khỏi máy.
WizardUninstalling=Đang gỡ cài đặt
StatusUninstalling=Đang gỡ %1...

[Tasks]
Name: "desktopicon"; Description: "Tạo icon ngoài Desktop"; GroupDescription: "Tuỳ chọn:"
#ifndef TrialInstaller
Name: "autostart"; Description: "Khởi động cùng Windows (chạy ẩn dưới khay hệ thống)"; GroupDescription: "Tuỳ chọn:"
#endif

[Files]
Source: "{#AppSource}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
; WebView2 + PawnIO KHONG con kem trong bo cai: thieu thi tai o trang "Tai thanh phan" ([Code])

[InstallDelete]
; xoa ban cu truoc khi chep ban moi (tranh sot file thu vien cu)
; chi xoa thu muc khi {app} dung la cho da cai Astryx: user chon nham thu muc khac thi khong dung vao
Type: filesandordirs; Name: "{app}\_internal"; Check: IsAstryxDir
Type: filesandordirs; Name: "{app}\web"; Check: IsAstryxDir
Type: filesandordirs; Name: "{app}\turzx"; Check: IsAstryxDir
Type: filesandordirs; Name: "{app}\lhm"; Check: IsAstryxDir
Type: files; Name: "{app}\astryx.mode"

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "Mở Astryx ngay"; Flags: postinstall nowait skipifsilent shellexec
; cap nhat OTA tu trong app: /VERYSILENT /RESTARTAPP=1 -> cai xong tu mo lai duoi khay
Filename: "{app}\{#AppExe}"; Parameters: "--tray"; Flags: nowait; Check: RestartApp

[UninstallRun]
#ifndef TrialInstaller
Filename: "{app}\{#AppExe}"; Parameters: "--autostart off"; Flags: runhidden waituntilterminated; RunOnceId: "AstryxAutostartOff"
#else
; Thay the muc --autostart off co the con trong uninstall log cua ban cu.
Filename: "{app}\{#AppExe}"; Parameters: "--help"; Flags: runhidden waituntilterminated; RunOnceId: "AstryxAutostartOff"
#endif

[Code]
const
  ST_PEND = 0;   { cho }
  ST_WORK = 1;   { dang lam }
  ST_OK   = 2;   { tich xanh }
  ST_WARN = 3;   { canh bao, van cai tiep }
  ST_FAIL = 4;   { loi, chan }
  ST_TODO = 5;   { se cai }
  ST_SKIP = 6;   { bo qua (khong chon) }

  { cac dong cai dat }
  I_FILES = 0;
  I_WV2   = 1;
  I_PAWN  = 2;
#ifndef TrialInstaller
  I_AUTO  = 3;
  I_ICONS = 4;
  I_COUNT = 5;
#else
  I_ICONS = 3;
  I_COUNT = 4;
#endif

  { trang thai task tu chay doc truoc khi OTA thay exe }
  AUTO_UNKNOWN = -1;
  AUTO_OFF     = 0;
  AUTO_ON      = 1;

  PROCESS_UNKNOWN = -1;
  PROCESS_GONE    = 0;
  PROCESS_RUNNING = 1;

type
  TLabels = array of TNewStaticText;

var
  { mau theo app (styles.css), gan trong SetPalette theo sang/toi }
  C_OK, C_WARN, C_FAIL, C_TODO, C_MUTE: TColor;
  HwBoardOK, HwGpuOK: Boolean;
  HwBoardName, HwGpuName: String;
  SysHasTodo: Boolean;
  SysPage: TWizardPage;
  SysIc, SysTi, SysDe: TLabels;
  SysBlock: Boolean;
  SysNote: TNewStaticText;

  InsIc, InsTi, InsDe: TLabels;
  InsState: array of Integer;
  InsDetail: array of String;
  InsBuilt: Boolean;

  { tai thanh phan thieu (bootstrapper) }
  DownloadPage: TDownloadWizardPage;
  NeedWV2, NeedPawn: Boolean;

  { trang thai task Astryx doc truoc khi OTA chep de file }
  OtaAutostartState: Integer;
  WmiService: Variant;
  WmiTried, WmiReady: Boolean;

{ ---------------------------------------------------------------- kiem tra }
// {app} da co san exe cua app -> dung la ban cai cu, duoc phep don thu muc con.
function IsAstryxDir: Boolean;
begin
  Result := FileExists(ExpandConstant('{app}\{#AppExe}'));
end;

function PawnIOInstalled: Boolean;
begin
  Result := RegKeyExists(HKLM, 'SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO') or
            RegKeyExists(HKLM, 'SYSTEM\CurrentControlSet\Services\PawnIO');
end;

function WebView2Version: String;
var
  V: String;
begin
  Result := '';
  if RegQueryStringValue(HKLM, 'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', V) and (V <> '') and (V <> '0.0.0.0') then
    Result := V
  else if RegQueryStringValue(HKCU, 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', V) and (V <> '') and (V <> '0.0.0.0') then
    Result := V;
end;

function WebView2Installed: Boolean;
begin
  Result := WebView2Version <> '';
end;

function NetFxRelease: Cardinal;
var
  R: Cardinal;
begin
  Result := 0;
  if RegQueryDWordValue(HKLM, 'SOFTWARE\Microsoft\NET Framework Setup\NDP\v4\Full', 'Release', R) then
    Result := R;
end;

function NetFxName(R: Cardinal): String;
begin
  if R >= 533320 then Result := '4.8.1'
  else if R >= 528040 then Result := '4.8'
  else if R >= 461808 then Result := '4.7.2'
  else Result := 'cũ hơn 4.7.2';
end;

{ Dich vu con that: co khoa, khong bi danh dau xoa (DeleteFlag - go roi nhung chua khoi dong lai),
  va file chay cua no con ton tai (go app thuong de lai khoa rong). }
function ServiceExists(const Name: String): Boolean;
var
  Key, Img, P, U: String;
  Del: Cardinal;
  I: Integer;
begin
  Result := False;
  Key := 'SYSTEM\CurrentControlSet\Services\' + Name;
  if not RegKeyExists(HKLM, Key) then Exit;
  if RegQueryDWordValue(HKLM, Key, 'DeleteFlag', Del) and (Del <> 0) then Exit;
  if not RegQueryStringValue(HKLM, Key, 'ImagePath', Img) then Exit;
  Img := Trim(Img);
  if Img = '' then Exit;
  { lay duong dan file: "C:\...\x.exe" -args  |  C:\...\x.exe -args  |  \SystemRoot\...\x.sys }
  if Img[1] = '"' then begin
    P := Copy(Img, 2, Length(Img));
    I := Pos('"', P);
    if I > 0 then P := Copy(P, 1, I - 1);
  end else begin
    U := Lowercase(Img);
    I := Pos('.exe', U);
    if I = 0 then I := Pos('.sys', U);
    if I > 0 then P := Copy(Img, 1, I + 3) else P := Img;
  end;
  if Pos('\??\', P) = 1 then P := Copy(P, 5, Length(P));
  if Pos('\systemroot\', Lowercase(P)) = 1 then P := ExpandConstant('{win}') + Copy(P, 12, Length(P));
  if Pos('%systemroot%', Lowercase(P)) = 1 then P := ExpandConstant('{win}') + Copy(P, 13, Length(P));
  if Pos('system32\', Lowercase(P)) = 1 then P := ExpandConstant('{win}\') + P;
  if (Length(P) > 2) and (P[2] = ':') then
    Result := FileExists(P)
  else
    Result := True;               { khong doc duoc duong dan -> coi nhu con }
  if Result then Log('Xung dot: dich vu ' + Name + ' -> ' + P);
end;

function AddConflict(const Cur, Name: String): String;
begin
  if Cur = '' then Result := Name else Result := Cur + ', ' + Name;
end;

function ConflictList: String;
begin
  Result := '';
  { chi cac dich vu giu den/quat; AsusCertService, AsusUpdateCheck do driver/app ASUS khac cung cai -> bo qua }
  if ServiceExists('ArmouryCrateService') or ServiceExists('LightingService') or
     ServiceExists('ROG Live Service') or ServiceExists('AsusFanControlService') then
    Result := AddConflict(Result, 'Armoury Crate');
  if ServiceExists('GCCService') or ServiceExists('AorusLcdService') or ServiceExists('GigabyteUpdateService') then
    Result := AddConflict(Result, 'Gigabyte GCC');
  if ServiceExists('CorsairDeviceControlService') or ServiceExists('CorsairService') or ServiceExists('iCUEDevicePluginHost') then
    Result := AddConflict(Result, 'Corsair iCUE');
  if ServiceExists('SignalRgbService') then
    Result := AddConflict(Result, 'SignalRGB');
end;

{ ---------------------------------------------------------------- phan cung duoc ho tro }
{ Astryx chi danh cho ROG Crosshair X870E Glacial + AORUS RTX 5090 (Gigabyte, PCI 10DE:2B85, subsystem vendor 1458) }
function BoardProduct: String;
var
  S: String;
begin
  Result := '';
  if RegQueryStringValue(HKLM, 'HARDWARE\DESCRIPTION\System\BIOS', 'BaseBoardProduct', S) then
    Result := Trim(S);
end;

function IsGlacialBoard(const N: String): Boolean;
var
  U: String;
begin
  U := Uppercase(N);
  Result := (Pos('CROSSHAIR', U) > 0) and (Pos('X870E', U) > 0) and (Pos('GLACIAL', U) > 0);
end;

{ PNP id dang: PCI\VEN_10DE&DEV_2B85&SUBSYS_xxxx1458&REV_A1 (4 so cuoi cua SUBSYS = hang lam card) }
function IsAorus5090Id(const Id: String): Boolean;
var
  U: String;
  P: Integer;
begin
  U := Uppercase(Id);
  P := Pos('SUBSYS_', U);
  Result := (Pos('VEN_10DE&DEV_2B85', U) > 0) and (P > 0) and (Copy(U, P + 11, 4) = '1458');
end;

function ConnectWmi: Boolean;
var
  Locator: Variant;
begin
  if not WmiTried then begin
    WmiTried := True;
    try
      Locator := CreateOleObject('WbemScripting.SWbemLocator');
      WmiService := Locator.ConnectServer('.', 'root\CIMV2', '', '', '', '', $80);
      WmiReady := True;
    except
      Log('Không kết nối được WMI: ' + GetExceptionMessage);
    end;
  end;
  Result := WmiReady;
end;

procedure DetectHardware;
var
  Items, Item: Variant;
  Keys: TArrayOfString;
  I: Integer;
  Pnp, Nm: String;
  WmiOK: Boolean;
begin
  WmiOK := False;
  HwBoardName := BoardProduct;
  HwBoardOK := IsGlacialBoard(HwBoardName);

  HwGpuOK := False;
  HwGpuName := '';
  if ConnectWmi then try
    Items := WmiService.ExecQuery('SELECT Name, PNPDeviceID FROM Win32_VideoController');
    WmiOK := True;
    for I := 0 to Items.Count - 1 do begin
      Item := Items.ItemIndex(I);
      Pnp := '';
      Nm := '';
      if not VarIsNull(Item.PNPDeviceID) then Pnp := Item.PNPDeviceID;
      if not VarIsNull(Item.Name) then Nm := Item.Name;
      if IsAorus5090Id(Pnp) then begin
        HwGpuOK := True;
        HwGpuName := Nm;
        Break;
      end;
      if (HwGpuName = '') or (Pos('NVIDIA', Uppercase(Nm)) > 0) then
        HwGpuName := Nm;
    end;
  except
    Log('WMI loi: ' + GetExceptionMessage);
  end;

  { du phong chi khi WMI loi: tim trong danh sach thiet bi PCI }
  if not WmiOK then
    if RegGetSubkeyNames(HKLM, 'SYSTEM\CurrentControlSet\Enum\PCI', Keys) then
      for I := 0 to GetArrayLength(Keys) - 1 do
        if IsAorus5090Id(Keys[I]) then begin
          HwGpuOK := True;
          Break;
        end;

  Log('Phan cung: main="' + HwBoardName + '" ok=' + IntToStr(Ord(HwBoardOK)) +
      ' · VGA="' + HwGpuName + '" ok=' + IntToStr(Ord(HwGpuOK)));
end;

function HardwareSupported: Boolean;
begin
  { Ban PC: chi can main X870E Glacial; card khac (RTX 5080 Astral...) chi doc cam bien }
  Result := HwBoardOK;
end;

{ ---------------------------------------------------------------- mau theo app }
procedure SetPalette;
begin
  if IsDarkInstallMode then begin
    C_OK   := StrToColor('#1FD18B');   { emerald }
    C_WARN := StrToColor('#D49B5E');   { champagne }
    C_FAIL := StrToColor('#F04A6A');   { danger }
    C_TODO := StrToColor('#8CB6E8');   { ice }
    C_MUTE := StrToColor('#8A909E');
  end else begin
    C_OK   := StrToColor('#12A56C');
    C_WARN := StrToColor('#B9783C');
    C_FAIL := StrToColor('#D1123F');   { garnet }
    C_TODO := StrToColor('#3F7FD0');
    C_MUTE := StrToColor('#6B7080');
  end;
end;

{ che do toi dung style -> phai bo seFont thi mau chu tu dat moi co tac dung }
procedure KeepFontColor(C: TControl);
begin
  C.StyleElements := C.StyleElements - [seFont];
end;

{ ---------------------------------------------------------------- giao dien dong trang thai }
procedure SetSt(Ic, De: TNewStaticText; St: Integer; const Detail: String);
begin
  case St of
    ST_PEND: begin Ic.Caption := #$25CB; Ic.Font.Color := C_MUTE; end;
    ST_WORK: begin Ic.Caption := #$25D4; Ic.Font.Color := C_TODO; end;
    ST_OK:   begin Ic.Caption := #$2713; Ic.Font.Color := C_OK;   end;
    ST_WARN: begin Ic.Caption := #$26A0; Ic.Font.Color := C_WARN; end;
    ST_FAIL: begin Ic.Caption := #$2717; Ic.Font.Color := C_FAIL; end;
    ST_TODO: begin Ic.Caption := #$2193; Ic.Font.Color := C_TODO; SysHasTodo := True; end;
    ST_SKIP: begin Ic.Caption := #$2013; Ic.Font.Color := C_MUTE; end;
  end;
  De.Caption := Detail;
  if St = ST_FAIL then De.Font.Color := C_FAIL
  else if St = ST_WARN then De.Font.Color := C_WARN
  else De.Font.Color := C_MUTE;
end;

{ 1 dong: [icon] Ten          Chi tiet }
procedure AddRow(Parent: TWinControl; var Ic, Ti, De: TLabels; Top, TitleW: Integer; const Title: String);
var
  N: Integer;
begin
  N := GetArrayLength(Ic);
  SetArrayLength(Ic, N + 1);
  SetArrayLength(Ti, N + 1);
  SetArrayLength(De, N + 1);

  Ic[N] := TNewStaticText.Create(WizardForm);
  Ic[N].Parent := Parent;
  Ic[N].Left := 0;
  Ic[N].Top := Top - ScaleY(2);
  Ic[N].Font.Name := 'Segoe UI Symbol';
  Ic[N].Font.Size := 11;
  Ic[N].Font.Style := [fsBold];
  KeepFontColor(Ic[N]);

  Ti[N] := TNewStaticText.Create(WizardForm);
  Ti[N].Parent := Parent;
  Ti[N].Left := ScaleX(24);
  Ti[N].Top := Top;
  Ti[N].Caption := Title;
  Ti[N].Font.Style := [fsBold];

  De[N] := TNewStaticText.Create(WizardForm);
  De[N].Parent := Parent;
  De[N].AutoSize := False;
  De[N].Left := ScaleX(24) + TitleW;
  De[N].Top := Top;
  De[N].Width := Parent.ClientWidth - De[N].Left;
  De[N].Height := ScaleY(18);
  KeepFontColor(De[N]);

  SetSt(Ic[N], De[N], ST_PEND, '');
end;

{ ---------------------------------------------------------------- trang Kiem tra he thong }
procedure RunSystemCheck;
var
  V: TWindowsVersion;
  R: Cardinal;
  S, WinName: String;
begin
  SysBlock := False;
  SysHasTodo := False;

  { 0-1. phan cung: chi X870E Glacial + AORUS RTX 5090 Master ICE }
  if HwBoardOK then
    SetSt(SysIc[0], SysDe[0], ST_OK, 'ROG Crosshair X870E Glacial')
  else begin
    if HwBoardName = '' then
      SetSt(SysIc[0], SysDe[0], ST_FAIL, 'Không hỗ trợ · không đọc được tên main')
    else
      SetSt(SysIc[0], SysDe[0], ST_FAIL, 'Không hỗ trợ · ' + HwBoardName);
    SysBlock := True;
  end;

  if HwGpuOK then
    SetSt(SysIc[1], SysDe[1], ST_OK, 'AORUS RTX 5090 Master ICE')
  else begin
    if HwGpuName = '' then
      SetSt(SysIc[1], SysDe[1], ST_WARN, 'Không thấy card · chỉ bỏ phần card')
    else
      SetSt(SysIc[1], SysDe[1], ST_OK, HwGpuName + ' · chỉ đọc cảm biến');
  end;

  GetWindowsVersionEx(V);
  if V.Build >= 22000 then WinName := 'Windows 11' else WinName := 'Windows 10';
  if IsWin64 then
    SetSt(SysIc[2], SysDe[2], ST_OK, WinName + ' 64-bit · build ' + IntToStr(V.Build))
  else begin
    SetSt(SysIc[2], SysDe[2], ST_FAIL, 'Cần Windows 64-bit');
    SysBlock := True;
  end;

  if IsAdmin then
    SetSt(SysIc[3], SysDe[3], ST_OK, 'Có')
  else begin
    SetSt(SysIc[3], SysDe[3], ST_FAIL, 'Chạy lại bộ cài bằng quyền Administrator');
    SysBlock := True;
  end;

  R := NetFxRelease;
  if R >= 461808 then
    SetSt(SysIc[4], SysDe[4], ST_OK, 'Có sẵn · ' + NetFxName(R))
  else begin
    SetSt(SysIc[4], SysDe[4], ST_FAIL, 'Thiếu · cài .NET Framework 4.8 rồi chạy lại');
    SysBlock := True;
  end;

  S := WebView2Version;
  if S <> '' then
    SetSt(SysIc[5], SysDe[5], ST_OK, 'Có sẵn · ' + S)
  else
    SetSt(SysIc[5], SysDe[5], ST_TODO, 'Thiếu · sẽ tự tải (~2 MB) và cài, cần mạng');

  if PawnIOInstalled then
    SetSt(SysIc[6], SysDe[6], ST_OK, 'Có sẵn')
  else
    SetSt(SysIc[6], SysDe[6], ST_TODO, 'Thiếu · sẽ tự tải (~3 MB) và cài, cần mạng');

  if FileExists(ExpandConstant('{sys}\nvapi64.dll')) then
    SetSt(SysIc[7], SysDe[7], ST_OK, 'Có sẵn')
  else
    SetSt(SysIc[7], SysDe[7], ST_WARN, 'Không thấy · phần card AORUS sẽ chưa chạy');

  S := ConflictList;
  if S = '' then
    SetSt(SysIc[8], SysDe[8], ST_OK, 'Không có')
  else
    SetSt(SysIc[8], SysDe[8], ST_WARN, 'Còn: ' + S + ' · nên gỡ để khỏi giành đèn/quạt');

  if not HardwareSupported then begin
    SysNote.Caption := #$26A0 + '  Astryx chỉ cài được trên ROG Crosshair X870E Glacial. ' +
      'Ghi lệnh lên phần cứng khác có thể làm sai đèn LED, màn LCD hoặc quạt.';
    SysNote.Font.Color := C_FAIL;
    SysNote.Font.Style := [fsBold];
  end else if SysBlock then begin
    SysNote.Caption := 'Máy chưa đủ điều kiện. Xử lý các dòng màu đỏ rồi chạy lại bộ cài.';
    SysNote.Font.Color := C_FAIL;
  end else begin
    if SysHasTodo then
      SysNote.Caption := 'Đủ điều kiện. Các dòng màu xanh dương sẽ được tự tải và cài (có thanh tiến độ) sau khi bấm Cài đặt. Cần kết nối mạng.'
    else
      SysNote.Caption := 'Đủ điều kiện. Bấm Tiếp để cài đặt.';
    SysNote.Font.Color := C_MUTE;
  end;
end;

procedure BuildSystemPage;
var
  Y, TW: Integer;
begin
  SysPage := CreateCustomPage(wpWelcome, 'Kiểm tra hệ thống',
    'Astryx chỉ dành cho ROG Crosshair X870E Glacial.');
  TW := ScaleX(168);
  Y := 0;
  AddRow(SysPage.Surface, SysIc, SysTi, SysDe, Y, TW, 'Bo mạch chủ');               Y := Y + ScaleY(24);
  AddRow(SysPage.Surface, SysIc, SysTi, SysDe, Y, TW, 'Card đồ hoạ');               Y := Y + ScaleY(32);
  AddRow(SysPage.Surface, SysIc, SysTi, SysDe, Y, TW, 'Windows 10/11 64-bit');      Y := Y + ScaleY(24);
  AddRow(SysPage.Surface, SysIc, SysTi, SysDe, Y, TW, 'Quyền Administrator');       Y := Y + ScaleY(24);
  AddRow(SysPage.Surface, SysIc, SysTi, SysDe, Y, TW, '.NET Framework 4.7.2+');     Y := Y + ScaleY(24);
  AddRow(SysPage.Surface, SysIc, SysTi, SysDe, Y, TW, 'Microsoft Edge WebView2');   Y := Y + ScaleY(24);
  AddRow(SysPage.Surface, SysIc, SysTi, SysDe, Y, TW, 'Driver PawnIO');             Y := Y + ScaleY(24);
  AddRow(SysPage.Surface, SysIc, SysTi, SysDe, Y, TW, 'Driver NVIDIA');             Y := Y + ScaleY(24);
  AddRow(SysPage.Surface, SysIc, SysTi, SysDe, Y, TW, 'Phần mềm xung đột');         Y := Y + ScaleY(30);

  SysNote := TNewStaticText.Create(WizardForm);
  SysNote.Parent := SysPage.Surface;
  SysNote.AutoSize := False;
  SysNote.WordWrap := True;
  SysNote.Left := 0;
  SysNote.Top := Y;
  SysNote.Width := SysPage.SurfaceWidth;
  SysNote.Height := SysPage.SurfaceHeight - Y;
  if SysNote.Height < ScaleY(40) then SysNote.Height := ScaleY(40);
  KeepFontColor(SysNote);
end;

{ ---------------------------------------------------------------- danh sach cai dat (tich xanh) }
procedure SetIns(I, St: Integer; const Detail: String);
begin
  InsState[I] := St;
  InsDetail[I] := Detail;
  if InsBuilt then
    SetSt(InsIc[I], InsDe[I], St, Detail);
end;

procedure BuildInstallRows;
var
  P: TWinControl;
  Y, TW, I: Integer;
begin
  if InsBuilt then Exit;
  P := WizardForm.InstallingPage;
  TW := ScaleX(190);
  Y := WizardForm.ProgressGauge.Top + WizardForm.ProgressGauge.Height + ScaleY(22);
  AddRow(P, InsIc, InsTi, InsDe, Y, TW, 'Chép file Astryx');                 Y := Y + ScaleY(27);
  AddRow(P, InsIc, InsTi, InsDe, Y, TW, 'Microsoft Edge WebView2');          Y := Y + ScaleY(27);
  AddRow(P, InsIc, InsTi, InsDe, Y, TW, 'Driver PawnIO');                    Y := Y + ScaleY(27);
#ifndef TrialInstaller
  AddRow(P, InsIc, InsTi, InsDe, Y, TW, 'Khởi động cùng Windows');           Y := Y + ScaleY(27);
#endif
  AddRow(P, InsIc, InsTi, InsDe, Y, TW, 'Shortcut Start Menu / Desktop');
  InsBuilt := True;
  for I := 0 to I_COUNT - 1 do
    SetSt(InsIc[I], InsDe[I], InsState[I], InsDetail[I]);
end;

{ Tom tat tren trang Hoan tat }
procedure BuildFinishedSummary;
var
  P: TWinControl;
  Ic, Tx: TNewStaticText;
  Y, I: Integer;
  Names: array of String;
begin
  SetArrayLength(Names, I_COUNT);
  Names[I_FILES] := 'Astryx';
  Names[I_WV2] := 'WebView2';
  Names[I_PAWN] := 'PawnIO';
#ifndef TrialInstaller
  Names[I_AUTO] := 'Khởi động cùng Windows';
#endif
  Names[I_ICONS] := 'Shortcut';

  P := WizardForm.FinishedPage;
  Y := WizardForm.FinishedLabel.Top + WizardForm.FinishedLabel.Height + ScaleY(14);
  for I := 0 to I_COUNT - 1 do begin
    Ic := TNewStaticText.Create(WizardForm);
    Ic.Parent := P;
    Ic.Left := WizardForm.FinishedLabel.Left;
    Ic.Top := Y - ScaleY(2);
    Ic.Font.Name := 'Segoe UI Symbol';
    Ic.Font.Size := 10;
    Ic.Font.Style := [fsBold];

    Tx := TNewStaticText.Create(WizardForm);
    Tx.Parent := P;
    Tx.AutoSize := False;
    Tx.Left := Ic.Left + ScaleX(22);
    Tx.Top := Y;
    Tx.Width := WizardForm.FinishedLabel.Width - ScaleX(22);
    Tx.Height := ScaleY(18);
    KeepFontColor(Ic);
    KeepFontColor(Tx);
    SetSt(Ic, Tx, InsState[I], Names[I] + ' · ' + InsDetail[I]);
    if InsState[I] = ST_OK then Tx.Font.Color := WizardForm.FinishedLabel.Font.Color;
    Y := Y + ScaleY(22);
  end;
  WizardForm.RunList.Top := Y + ScaleY(10);
end;

{ ---------------------------------------------------------------- cai tung thanh phan }
// file da tai ve thu muc tam o trang "Tai thanh phan"
function RunSetup(const FileName, Params: String; var Code: Integer): Boolean;
var
  P: String;
begin
  P := ExpandConstant('{tmp}\') + FileName;
  if not FileExists(P) then begin
    Code := -1;
    Result := False;
    Exit;
  end;
  Result := Exec(P, Params, '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

{ thanh tien do chay qua lai trong luc chay bo cai con (khong biet % that) }
procedure BusyBar(On: Boolean);
begin
  if On then
    WizardForm.ProgressGauge.Style := npbstMarquee
  else
    WizardForm.ProgressGauge.Style := npbstNormal;
end;

{ /RESTARTAPP=1 do Astryx truyen khi tu cap nhat (OTA) }
function RestartApp: Boolean;
begin
  Result := ExpandConstant('{param:RESTARTAPP|0}') = '1';
end;

function IsOtaSilent: Boolean;
begin
  Result := WizardSilent and RestartApp;
end;

{ Doc trang thai task Astryx truc tiep tu Task Scheduler COM truoc khi OTA thay exe.
  Task dang bat (Enabled=true) -> AUTO_ON; vang task hoac Enabled=false -> AUTO_OFF;
  loi ket noi/doc/COM -> AUTO_UNKNOWN (khong tu bat lai). }
function QueryAutostartTask: Integer;
var
  Svc, Folder, Tasks, Task: Variant;
  Count, I: Integer;
  TaskName: String;
  IsEnabled: Boolean;
begin
  Result := AUTO_UNKNOWN;
  try
    Svc := CreateOleObject('Schedule.Service');
    Svc.Connect();
    Folder := Svc.GetFolder('\');
    Tasks := Folder.GetTasks(1);
    Count := Tasks.Count;
    for I := 1 to Count do begin
      Task := Tasks.Item(I);
      TaskName := '';
      if not VarIsNull(Task.Name) then
        TaskName := Task.Name;
      if CompareText(TaskName, 'Astryx') = 0 then begin
        IsEnabled := Task.Enabled;
        if IsEnabled then begin
          Result := AUTO_ON;
          Log('Autostart OTA: task Astryx dang bat (Enabled=true)');
        end else begin
          Result := AUTO_OFF;
          Log('Autostart OTA: task Astryx dang tat (Enabled=false)');
        end;
        Exit;
      end;
    end;
    Result := AUTO_OFF;
    Log('Autostart OTA: khong co task Astryx trong Task Scheduler');
  except
    Result := AUTO_UNKNOWN;
    Log('Autostart OTA: loi doc Task Scheduler COM: ' + GetExceptionMessage);
  end;
end;

procedure InstallComponents;
var
  Code: Integer;
begin
  { 1. file app: [Files] da chep xong khi toi day }
  SetIns(I_FILES, ST_OK, 'Đã chép vào ' + ExpandConstant('{app}'));

  { 2. WebView2 }
  if WebView2Installed then
    SetIns(I_WV2, ST_OK, 'Có sẵn · ' + WebView2Version)
  else begin
    SetIns(I_WV2, ST_WORK, 'Đang cài (tải thêm từ Microsoft, 1–2 phút)...');
    WizardForm.StatusLabel.Caption := 'Đang cài Microsoft Edge WebView2...';
    BusyBar(True);
    RunSetup('{#WV2Setup}', '/silent /install', Code);
    BusyBar(False);
    if WebView2Installed then
      SetIns(I_WV2, ST_OK, 'Đã cài · ' + WebView2Version)
    else
      SetIns(I_WV2, ST_FAIL, 'Cài lỗi (mã ' + IntToStr(Code) + ') · giao diện app sẽ không mở được');
  end;

  { 3. PawnIO }
  if PawnIOInstalled then
    SetIns(I_PAWN, ST_OK, 'Có sẵn')
  else begin
    SetIns(I_PAWN, ST_WORK, 'Đang cài driver...');
    WizardForm.StatusLabel.Caption := 'Đang cài driver PawnIO (đọc cảm biến, điều khiển quạt)...';
    BusyBar(True);
    RunSetup('{#PawnSetup}', '-install -silent', Code);
    BusyBar(False);
    if PawnIOInstalled and (Code = 3010) then
      SetIns(I_PAWN, ST_WARN, 'Đã cài · cần khởi động lại máy để driver chạy')
    else if PawnIOInstalled then
      SetIns(I_PAWN, ST_OK, 'Đã cài')
    else
      SetIns(I_PAWN, ST_WARN, 'Cài lỗi (mã ' + IntToStr(Code) + ') · CPU/RAM/quạt sẽ chưa đọc được');
  end;

  { 4. Khoi dong cung Windows }
#ifndef TrialInstaller
  if IsOtaSilent then begin
    if OtaAutostartState = AUTO_ON then begin
      SetIns(I_AUTO, ST_WORK, 'Đang giữ tự chạy...');
      if Exec(ExpandConstant('{app}\{#AppExe}'), '--autostart on', '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0) then
        SetIns(I_AUTO, ST_OK, 'Giữ nguyên (đang bật)')
      else
        SetIns(I_AUTO, ST_WARN, 'Chưa cập nhật được task · bật lại trong Cài đặt của app');
    end else if OtaAutostartState = AUTO_OFF then begin
      Log('Autostart OTA: giu tat (task khong ton tai hoac dang bi vo hieu hoa)');
      SetIns(I_AUTO, ST_SKIP, 'Giữ nguyên (đang tắt)');
    end else begin
      Log('Autostart OTA: bo qua (khong xac dinh duoc trang thai task)');
      SetIns(I_AUTO, ST_SKIP, 'Không xác định · không tự bật');
    end;
  end else if WizardIsTaskSelected('autostart') then begin
    SetIns(I_AUTO, ST_WORK, 'Đang bật...');
    if Exec(ExpandConstant('{app}\{#AppExe}'), '--autostart on', '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0) then
      SetIns(I_AUTO, ST_OK, 'Đã bật (chạy ẩn dưới khay)')
    else
      SetIns(I_AUTO, ST_WARN, 'Chưa bật được · bật lại trong Cài đặt của app');
  end else
    SetIns(I_AUTO, ST_SKIP, 'Không chọn');
#endif

  { 5. Shortcut ([Icons] da tao) }
  if WizardIsTaskSelected('desktopicon') then
    SetIns(I_ICONS, ST_OK, 'Start Menu + Desktop')
  else
    SetIns(I_ICONS, ST_OK, 'Start Menu');

  WizardForm.StatusLabel.Caption := 'Hoàn tất.';
end;

{ ---------------------------------------------------------------- tai thanh phan thieu }
function OnDownloadProgress(const Url, FileName: String; const Progress, ProgressMax: Int64): Boolean;
begin
  if (ProgressMax > 0) and (Progress = ProgressMax) then
    Log('Tai xong: ' + FileName + ' (' + IntToStr(ProgressMax) + ' byte)');
  Result := True;
end;

{ Tai cac thanh phan thieu. True = tai du (hoac khong can tai). Loi -> hoi Thu lai / Huy. }
function DownloadMissing: Boolean;
var
  Again: Boolean;
begin
  NeedWV2 := not WebView2Installed;
  NeedPawn := not PawnIOInstalled;
  Result := True;
  if not (NeedWV2 or NeedPawn) then Exit;

  repeat
    Again := False;
    DownloadPage.Clear;
    if NeedWV2 then
      DownloadPage.Add('{#WV2Url}', '{#WV2Setup}', '');
    if NeedPawn then
      DownloadPage.Add('{#PawnUrl}', '{#PawnSetup}', '{#PawnSha}');
    DownloadPage.Show;
    try
      try
        DownloadPage.Download;
        Result := True;
      except
        Result := False;
        if DownloadPage.AbortedByUser then
          Log('Nguoi dung huy tai.')
        else begin
          Log('Tai loi: ' + GetExceptionMessage);
          Again := SuppressibleMsgBox('Không tải được thành phần còn thiếu.' + #13#10#13#10 +
            GetExceptionMessage + #13#10#13#10 +
            'Kiểm tra kết nối mạng rồi bấm Thử lại.', mbError, MB_RETRYCANCEL, IDCANCEL) = IDRETRY;
        end;
      end;
    finally
      DownloadPage.Hide;
    end;
  until not Again;
end;

{ ---------------------------------------------------------------- su kien Inno }
function InitializeSetup: Boolean;
begin
  Result := True;
  OtaAutostartState := AUTO_UNKNOWN;
  DetectHardware;
  { cai im lang (/SILENT, /VERYSILENT) khong qua trang Kiem tra -> chan o day }
  if WizardSilent and not HardwareSupported then begin
    Log('Huy: phan cung khong duoc ho tro.');
    SuppressibleMsgBox('Astryx chỉ cài được trên ROG Crosshair X870E Glacial.',
      mbCriticalError, MB_OK, IDOK);
    Result := False;
  end;
end;

procedure InitializeWizard;
var
  I: Integer;
begin
  SetArrayLength(InsState, I_COUNT);
  SetArrayLength(InsDetail, I_COUNT);
  for I := 0 to I_COUNT - 1 do begin
    InsState[I] := ST_PEND;
    InsDetail[I] := '';
  end;
  InsState[I_FILES] := ST_WORK;
  InsDetail[I_FILES] := 'Đang chép...';
  SetPalette;
  BuildSystemPage;
  DownloadPage := CreateDownloadPage('Tải thành phần còn thiếu',
    'Máy chưa có đủ thành phần. Bộ cài đang tải đúng phần còn thiếu, xong sẽ tự cài.', @OnDownloadProgress);
  DownloadPage.ShowBaseNameInsteadOfUrl := True;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = SysPage.ID then begin
    RunSystemCheck;
    WizardForm.NextButton.Enabled := not SysBlock;
  end else if CurPageID = wpInstalling then
    BuildInstallRows
  else if CurPageID = wpFinished then
    BuildFinishedSummary;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if (CurPageID = SysPage.ID) and SysBlock then
    Result := False
  else if CurPageID = wpReady then
    Result := DownloadMissing;      { tai xong moi sang buoc cai; huy/loi -> o lai trang San sang }
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    InstallComponents;
end;

type
  TWaitMessage = record
    Window: HWND;
    Message, WParam: Cardinal;
    LParam: Longint;
    Time: Cardinal;
    X, Y: Longint;
    PrivateData: Cardinal;
  end;

function OpenProcessForWait(Access: Cardinal; InheritHandle: Integer; PID: Cardinal): THandle;
  external 'OpenProcess@kernel32.dll stdcall';
function OpenExeForProbe(FileName: String; Access, ShareMode: Cardinal; Security: Cardinal;
  Creation, Flags: Cardinal; Template: THandle): THandle;
  external 'CreateFileW@kernel32.dll stdcall';
function CloseWaitHandle(Handle: THandle): Integer;
  external 'CloseHandle@kernel32.dll stdcall';
function WaitProcessHandle(Handle: THandle; Milliseconds: Cardinal): Cardinal;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function WaitTickCount: Int64;
  external 'GetTickCount64@kernel32.dll stdcall';
function PeekWaitMessage(var Msg: TWaitMessage; Window: HWND; MinMsg, MaxMsg, Remove: Cardinal): Integer;
  external 'PeekMessageW@user32.dll stdcall';
function TranslateWaitMessage(var Msg: TWaitMessage): Integer;
  external 'TranslateMessage@user32.dll stdcall';
function DispatchWaitMessage(var Msg: TWaitMessage): Longint;
  external 'DispatchMessageW@user32.dll stdcall';
procedure PostWaitQuitMessage(ExitCode: Integer);
  external 'PostQuitMessage@user32.dll stdcall';
function CreateUninstallLog(Dir, Prefix: String; Unique: Cardinal; Buffer: String): Cardinal;
  external 'GetTempFileNameW@kernel32.dll stdcall';

{ Kiem tra theo ten + duong dan. Duong dan WMI an thi chua the ket luan. }
function ProcessRunning(const ExeName, FullPath: String; var ProcessHandle: THandle): Integer;
var
  Items, Item: Variant;
  P: String;
  I: Integer;
  PID: Cardinal;
begin
  Result := PROCESS_UNKNOWN;
  ProcessHandle := 0;
  if not ConnectWmi then Exit;
  try
    Items := WmiService.ExecQuery('SELECT ProcessId, ExecutablePath FROM Win32_Process WHERE Name=''' + ExeName + '''');
    Result := PROCESS_GONE;
    for I := 0 to Items.Count - 1 do begin
      Item := Items.ItemIndex(I);
      P := '';
      if not VarIsNull(Item.ExecutablePath) then P := Item.ExecutablePath;
      if P = '' then
        Result := PROCESS_UNKNOWN
      else if CompareText(P, FullPath) = 0 then begin
        PID := Item.ProcessId;
        ProcessHandle := OpenProcessForWait($00100000, 0, PID); { SYNCHRONIZE }
        Result := PROCESS_RUNNING;
        Exit;
      end;
    end;
  except
    WmiReady := False;
    Result := PROCESS_UNKNOWN;
    Log('Không kiểm tra được tiến trình qua WMI: ' + GetExceptionMessage);
  end;
end;

{ Mo file da co voi quyen ghi doc quyen, khong sua noi dung hay tao file moi. }
function ProbeExeInUse(const FullPath: String): Integer;
var
  Handle: THandle;
  ErrorCode: Integer;
begin
  Handle := OpenExeForProbe(FullPath, $40000000, 0, 0, 3, $80, 0); { GENERIC_WRITE, OPEN_EXISTING }
  if Handle <> $FFFFFFFF then begin
    CloseWaitHandle(Handle);
    Result := PROCESS_GONE;
  end else begin
    ErrorCode := DLLGetLastError;
    case ErrorCode of
      2, 3: Result := PROCESS_GONE; { file/duong dan khong ton tai }
      32, 33: Result := PROCESS_RUNNING; { file dang bi giu }
    else
      begin { Pascal Script chi nhan mot lenh sau else cua case }
        Result := PROCESS_UNKNOWN;
        Log('Không kiểm tra được tệp ' + FullPath + ' (mã Windows ' + IntToStr(ErrorCode) + ').');
      end;
    end;
  end;
end;

{ Bom thong diep trong luc cho, gioi han so thong diep moi vong de kiem tra han. }
procedure PumpWaitMessages;
var
  Msg: TWaitMessage;
  I: Integer;
begin
  for I := 1 to 32 do begin
    if PeekWaitMessage(Msg, 0, 0, 0, 1) = 0 then Exit; { PM_REMOVE }
    if Msg.Message = $0012 then begin { WM_QUIT }
      PostWaitQuitMessage(Msg.WParam);
      Abort;
    end;
    TranslateWaitMessage(Msg);
    DispatchWaitMessage(Msg);
  end;
end;

function WaitProcessGone(const ExeName, FullPath: String; TimeoutMs: Integer): String;
var
  Deadline: Int64;
  State: Integer;
  Handle: THandle;
begin
  Result := '';
  Deadline := WaitTickCount + TimeoutMs;
  State := ProcessRunning(ExeName, FullPath, Handle);
  if State = PROCESS_GONE then Exit;
  try
    while True do begin
      { Neu co handle, cho dung tien trinh. Khong lap truy van COM trong vong cho. }
      if (Handle = 0) or (WaitProcessHandle(Handle, 0) <> 258) then { WAIT_TIMEOUT }
        State := ProbeExeInUse(FullPath);
      if State = PROCESS_GONE then Exit;
      if State = PROCESS_UNKNOWN then begin
        Result := 'Không xác định được ' + ExeName + ' đã thoát hay chưa. Hãy đóng Astryx rồi thử lại.';
        Exit;
      end;
      if WaitTickCount >= Deadline then begin
        Result := ExeName + ' vẫn đang chạy hoặc tệp đang được sử dụng. Hãy thoát Astryx từ khay hệ thống rồi thử lại.';
        Exit;
      end;
      PumpWaitMessages;
      Sleep(100);
    end;
  finally
    if Handle <> 0 then CloseWaitHandle(Handle);
  end;
end;

function QuitAndWaitForAstryx: String;
var
  Old: String;
  RC: Integer;
begin
  Old := ExpandConstant('{app}\{#AppExe}');
  if FileExists(Old) then
    if not Exec(Old, '--quit', '', SW_HIDE, ewWaitUntilTerminated, RC) or (RC <> 0) then
      Log('Yêu cầu Astryx thoát trả về mã ' + IntToStr(RC) + '. Đang kiểm tra các tiến trình.');
  Result := WaitProcessGone('{#AppExe}', Old, 30000);
  if Result = '' then
    Result := WaitProcessGone('AstryxSensors.exe', ExpandConstant('{app}\AstryxSensors.exe'), 30000);
  if Result <> '' then Log(Result);
end;

{ Cap nhat de len ban cu: dong Astryx dang chay mot cach em (tra quat ve BIOS) truoc khi chep file }
function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  { cai im lang khong qua trang San sang -> tai thanh phan thieu o day }
  if WizardSilent and not DownloadMissing then begin
    Result := 'Không tải được thành phần còn thiếu (WebView2 / PawnIO). Kiểm tra mạng rồi chạy lại bộ cài.';
    Exit;
  end;
  { OTA im lang: doc trang thai task tu chay that truoc khi thay exe }
#ifndef TrialInstaller
  if IsOtaSilent then
    OtaAutostartState := QueryAutostartTask
  else
    OtaAutostartState := AUTO_UNKNOWN;
#endif
  Result := QuitAndWaitForAstryx;
end;

procedure LogSilentUninstallError(const ErrorText: String);
var
  Path: String;
  Lines: TArrayOfString;
begin
  { Thu muc tam cua Inno se bi xoa khi thoat; tao log o thu muc cha khi vang /LOG. }
  Path := StringOfChar(#0, 260);
  if CreateUninstallLog(ExtractFileDir(ExpandConstant('{tmp}')), 'Ast', 0, Path) <> 0 then begin
    Path := Copy(Path, 1, Pos(#0, Path) - 1);
    SetArrayLength(Lines, 1);
    Lines[0] := 'Chưa thể gỡ Astryx. ' + ErrorText;
    if SaveStringsToUTF8File(Path, Lines, False) then
      Log('Đã ghi lỗi gỡ Astryx vào ' + Path)
    else
      DeleteFile(Path);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  ErrorText: String;
begin
  if CurUninstallStep <> usUninstall then Exit;
  ErrorText := QuitAndWaitForAstryx;
  if ErrorText <> '' then begin
    if UninstallSilent then
      LogSilentUninstallError(ErrorText)
    else
      SuppressibleMsgBox('Chưa thể gỡ Astryx.' + #13#10 + ErrorText, mbError, MB_OK, IDOK);
    Abort;
  end;
end;
