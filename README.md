<p align="center">
  <img src="assets/app_icon.png" width="128" alt="Astryx" />
</p>

<h1 align="center">Astryx</h1>

<p align="center">
  Điều khiển màn hình, LED, quạt, bơm và theo dõi vòng nước cho một dàn máy ROG tản nước tự chế.<br/>
  Thay cho Armoury Crate, chạy nền dưới khay với khoảng 50 MB RAM.
</p>

<p align="center">
  Phiên bản <b>1.2.3</b> · <a href="CHANGELOG.md">Lịch sử thay đổi</a> · Windows 11
</p>

---

Astryx được tách ra từ [GLACIS](https://github.com/hieu101193-eng/GLACIS) của hieu101193-eng, rồi viết lại cho máy của chủ repo. Tên ghép từ **Glacial** (bo mạch chủ) và **Astral** (card đồ hoạ).

## Hình ảnh

**Trang chủ**: thông số trực tiếp, cấu hình máy tự đọc, nhiệt độ nước và áp suất vòng nước.

![Trang chủ Astryx](docs/app-home.png)

| LED: preset ROG, đồng bộ cổng ARGB | Quạt và bơm: đường cong theo nhiệt |
|---|---|
| ![Tab LED](docs/app-led.png) | ![Tab Quạt](docs/app-fan.png) |
| **Nước làm mát: T_Sensor và LEAKSHIELD** | **Màn TURZX 5.2": thư viện mẫu, chỉnh bố cục** |
| ![Nước làm mát](docs/app-water.png) | ![Trình chỉnh màn TURZX](docs/app-turzx.png) |

**Màn TURZX 5.2"**: ba mẫu ROG có sẵn (ảnh do chính bộ vẽ của app xuất ra).

| ROG Strix | ROG Glacial |
|---|---|
| ![TURZX ROG Strix](docs/turzx-rog-strix.png) | ![TURZX ROG Glacial](docs/turzx-rog-glacial.png) |

![TURZX ROG Astral](docs/turzx-rog-astral.png)

## Tính năng

**Màn hình**
- **Màn LCD 5" trên main**: ảnh, GIF, chữ, thông số trực tiếp (nhiệt CPU/GPU/RAM, xung, FPS game qua PresentMon).
- **Màn TURZX 5.2" (USB)**:
  - Bố cục widget tự kéo thả.
  - Nhiều mẫu có sẵn, trong đó có bộ mẫu ROG Strix / Glacial / Astral.
  - Nền video, hiển thị quota AI.

**LED**
- **LED ARGB trên main** (ASUS Aura USB): hiệu ứng có sẵn của chip, cộng thêm 2 hiệu ứng phần mềm:
  - **Theo nhiệt độ**: chọn nguồn CPU, GPU, **nước làm mát** hoặc max CPU/GPU. Nháy đỏ khi cảnh báo nước.
  - **Lăng kính (Astral)**: dải đỏ → tím → xanh chạy dọc LED.
- **LED RAM DDR5** (chip ENE qua SMBus):
  - Có thể chạy riêng hoặc đồng bộ theo main.
  - Khi đồng bộ, RAM đổi màu theo nhiệt cùng main, có chỉnh nhịp cho khớp.
- **Preset ROG một chạm** cho cả main và RAM: Strix, Glacial, Astral, Theo nhiệt nước.

**Làm mát**
- **Quạt và bơm** (7 kênh PWM trên Nuvoton NCT6701D):
  - Đặt tên từng kênh, chạy mức cố định hoặc theo đường cong nhiệt.
  - Nguồn nhiệt cho đường cong: CPU, GPU, RAM hoặc nước.
  - Chỉ ghi xuống phần cứng khi bấm **Áp dụng**.
- **Nước làm mát**:
  - Nhiệt độ nước từ T_Sensor trên main (đọc qua HWiNFO).
  - Tab **Aqua Computer** cho bơm **D5 NEXT** và **LEAKSHIELD** (USB): xem nhiệt nước, RPM, công suất, áp suất; chỉnh bơm, cổng quạt và đèn.
  - Áp suất và chế độ chống rò của LEAKSHIELD chỉ đọc, chỉnh trong aquasuite.
  - Ảnh D5 NEXT và LEAKSHIELD lấy từ trang web của [Aqua Computer](https://shop.aquacomputer.de), bản quyền thuộc hãng.
  - Cảnh báo khi nước quá nóng hoặc mất áp.
- **Test quạt và bơm**: [setup-windows/fan_test.py](setup-windows/fan_test.py) chạy từng kênh ở 30 / 60 / 100 % rồi báo kênh nào quay, kênh nào PWM không có tác dụng.

**Giao diện**
- 4 phong cách: ROG, Glacial, Astral, Classic. Mỗi phong cách có chế độ sáng và tối.
- Trang chủ hiện cấu hình máy tự đọc (WMI/registry), nhiệt độ nước và áp suất.
- Thu xuống khay là đóng hẳn WebView2 để giải phóng RAM. Bấm biểu tượng thì mở lại trong khoảng 1 giây.
- Tự khởi động cùng Windows, chạy ẩn dưới khay.
- **Cập nhật OTA**: Cài đặt → Cập nhật (hoặc menu khay) kiểm tra GitHub Releases, tải bộ cài, kiểm tra SHA-256, rồi cài im lặng và tự mở lại. Tự kiểm tra 12 giờ một lần; không tự cài khi chưa bấm.

## Phần cứng

Astryx chỉ được viết và test trên đúng máy này:

| Thành phần | Model |
|---|---|
| CPU | AMD Ryzen 9 9950X3D |
| Mainboard | ASUS ROG Crosshair X870E Glacial (Aura AULA3-AR36, SuperIO NCT6701D) |
| RAM | 2 × 16 GB DDR5-6000 Colorful (LED ENE AUDA0-E6K5) |
| Card đồ hoạ | ASUS ROG Astral RTX 5080 gắn block nước (không còn LED, chỉ đọc cảm biến qua NVML) |
| Tản nhiệt | Custom loop: bơm Aqua Computer D5 NEXT, LEAKSHIELD, T_Sensor trên main |
| Màn phụ | TURZX 5.2" USB (1CBE:0050) |
| Hệ điều hành | Windows 11 |

> ⚠️ Astryx ghi trực tiếp xuống phần cứng: PWM của SuperIO, SMBus của RAM, USB HID của Aura và LCD. Trên máy khác, lệnh có thể tới nhầm thiết bị. Bộ cài chỉ cho cài khi thấy main X870E Glacial. Chạy thẳng từ code thì không có lớp chặn này.

Code điều khiển màn Edge View và LED của card AORUS RTX 5090 trong bản gốc vẫn còn (`aorus_gpu.py`, `gpu_*.py`, `vga_*.py`). Máy này không có card đó nên phần đó không chạy.

## Cài đặt

### Từ bộ cài

1. Trong BIOS, **bật LED** và cho phép Windows điều khiển LED. Nếu không bật, LED main sẽ không sáng dù app báo đã áp dụng.
2. Gỡ Armoury Crate và các app ASUS khác để chúng không tranh quyền điều khiển đèn và quạt: [setup-windows/uninstall-asus.ps1](setup-windows/uninstall-asus.ps1).
3. Muốn có nhiệt độ nước thì cài **HWiNFO64** và bật đẩy cảm biến T_Sensor ra registry (Gadget / VSB).
4. Chạy `installer\Astryx_Setup_<phiên bản>.exe`. Nếu máy thiếu WebView2 hoặc driver PawnIO, bộ cài tự tải đúng phần còn thiếu.

App được cài vào `C:\Program Files\Astryx\`. Tác vụ khởi động cùng Windows tên là `Astryx`.

Các bản sau cập nhật ngay trong app. Bộ cài tải về nằm ở `%LOCALAPPDATA%\Astryx\updates\`, kèm `install.log` của lần cài gần nhất.

### Chạy từ code

Cần Python 3.12 có trong PATH và quyền Administrator.

```bat
python -m pip install -r requirements.txt
powershell -ExecutionPolicy Bypass -File setup_sensors.ps1
run.bat
```

`setup_sensors.ps1` cài driver PawnIO, cần để đọc SMBus và SuperIO. Thư viện LibreHardwareMonitor đã có sẵn trong `lhm/`.

## Build

```bat
build_installer.bat
```

Lệnh này đóng gói bằng PyInstaller (dạng thư mục, cấu hình trong `Astryx_dir.spec`), rồi tạo bộ cài bằng Inno Setup (`Astryx.iss`). Kết quả là `installer\Astryx_Setup_<phiên bản>.exe`, khoảng 63 MB. Máy chưa có PyInstaller hoặc Inno Setup thì script tự cài.

`build_exe.bat` đóng gói thành một file `dist\Astryx.exe` chạy không cần cài.

**Cập nhật bản đang chạy:**
1. Thoát app: `"C:\Program Files\Astryx\Astryx.exe" --quit`. Lệnh này trả quạt về BIOS trước khi thoát.
2. Build lại.
3. Cài đè: `Astryx_Setup_<ver>.exe /VERYSILENT /TASKS="autostart"`.

Cài đặt của bạn không mất khi cài đè.

Icon và ảnh bộ cài được vẽ bằng code: chạy `python tools/make_astryx_brand.py`.

## Dữ liệu và nhật ký

| Thứ | Vị trí |
|---|---|
| Cấu hình (quạt, LED, màn hình) | `%APPDATA%\RogLcdStudio\config.json` (giữ tên cũ để không mất cài đặt) |
| Cấu hình máy tự đọc | `%APPDATA%\RogLcdStudio\sysinfo.json` |
| Nhật ký | `C:\Program Files\Astryx\logs\astryx.log` |
| Dữ liệu WebView2 | `%LOCALAPPDATA%\Astryx\WebView2` |
| Quota AI trên màn TURZX (tuỳ chọn) | Biến môi trường `ASTRYX_QUOTA_ROOT`: thư mục gốc của quota-tray, nhiều thư mục cách nhau bằng `;` |

## Cấu trúc

| Đường dẫn | Nội dung |
|---|---|
| `astryx.py` | Điểm vào: cửa sổ pywebview, khay hệ thống, chỉ cho chạy 1 bản, lệnh dòng lệnh |
| `astryx_api.py` | Bộ điều khiển trung tâm, API cho giao diện, server ảnh nội bộ |
| `web/` | Giao diện HTML/CSS/JS chạy trong WebView2 |
| `rog_lcd.py` | Driver màn LCD trên main, cấu hình, hub cảm biến |
| `aura_mb.py` | LED Aura trên main, hiệu ứng phần mềm (theo nhiệt, Lăng kính), preset |
| `ene_dram.py` | LED RAM ENE DDR5 qua SMBus |
| `fan_mb.py` | Quạt và bơm qua SuperIO (LibreHardwareMonitor) |
| `water_cfg.py`, `hwinfo_vsb.py`, `aqua_leakshield.py` | Nước làm mát: đường cong, cảnh báo, T_Sensor từ HWiNFO, LEAKSHIELD |
| `aqua_d5next.py`, `aqua_ctl.py` | Bơm D5 NEXT; ghi cấu hình bơm, cổng quạt và đèn cho D5 NEXT / LEAKSHIELD |
| `turzx_screen.py`, `turzx/` | Màn TURZX 5.2": driver USB, bố cục widget, mẫu, font, nền |
| `sysinfo.py` | Tự đọc cấu hình máy |
| `sensor_lhm.py`, `fps_pm.py` | Cảm biến LibreHardwareMonitor, FPS qua PresentMon |
| `tray.py`, `win_guard.py` | Khay hệ thống, khởi động cùng Windows, khoá kích thước cửa sổ |
| `setup-windows/` | Script dành cho máy này: gỡ ASUS, test quạt/bơm, dò kênh LED, đồng bộ bản dev |
| `tools/` | Vẽ icon và ảnh bộ cài, vẽ nền TURZX, PresentMon |
| `tests/` | Test không cần phần cứng: `python -m unittest discover -s tests` |

Lệnh chẩn đoán (không mở giao diện):

```bat
python astryx.py --list-sensors   :: in moi cam bien doc duoc
python astryx.py --aura-info      :: thong tin bo LED Aura tren main
python astryx.py --aura-test3     :: do kenh hieu ung LED main
```

## Giấy phép

Code: **MIT**, xem [LICENSE](LICENSE). Thư viện, công cụ đi kèm, nhãn hiệu và hình ảnh của các hãng: xem [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Astryx là dự án cá nhân, không liên kết với ASUS, Aqua Computer, TURZX hay NVIDIA. ROG, Aura, Crosshair, Glacial và Astral là nhãn hiệu của ASUS.

> ⚠️ App ghi trực tiếp xuống phần cứng. Bạn tự chịu rủi ro khi dùng.
