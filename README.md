# Astryx

App Windows tự làm để điều khiển màn LCD, LED, quạt cho **ASUS ROG Crosshair X870E Glacial** và **Gigabyte AORUS RTX 5090 Master ICE**, thay cho Armoury Crate và Gigabyte Control Center.

Phiên bản: **2.3.4** · Lịch sử thay đổi: [CHANGELOG.md](CHANGELOG.md)

## Tính năng

- **Màn LCD 5" trên main**: ảnh, GIF, chữ, thông số trực tiếp (nhiệt CPU/GPU/RAM, xung, FPS game qua PresentMon)
- **Màn Edge View trên card**: các chế độ có sẵn, ảnh/GIF/chữ, carousel, đẩy thông số
- **LED**: cổng ARGB Gen2 trên main (ASUS Aura USB), LED card AORUS theo vùng, LED đổi màu theo nhiệt độ
- **Quạt & bơm** trên main: đường cong theo nhiệt, chỉ áp khi bấm **Áp dụng**
- **Cảm biến**: CPU, RAM, SSD, GPU (LibreHardwareMonitor + NVML)
- Chạy nền dưới khay, tự khởi động cùng Windows

## Phần cứng

Chỉ được viết và test trên đúng máy này:

| Thành phần | Model |
|---|---|
| Mainboard | ASUS ROG Crosshair X870E Glacial |
| Card đồ hoạ | Gigabyte AORUS GeForce RTX 5090 Master ICE |
| Hệ điều hành | Windows 11 |

> ⚠️ Trên phần cứng khác, phần **quạt** (ghi PWM SuperIO) và **LED/màn card** (ghi I2C qua NVAPI) có thể gửi lệnh nhầm thiết bị. Bộ cài chặn phần cứng khác; chạy thẳng từ code thì không có lớp chặn đó.

## Build từ đầu

Cần: Windows 10 1809+ / Windows 11, **Python 3.12** (có trong PATH), quyền Administrator.

```bat
:: 1. Thu vien Python
python -m pip install -r requirements.txt

:: 2. Driver PawnIO (doc SMBus/SuperIO) - thu vien LHM da co san trong lhmpowershell -ExecutionPolicy Bypass -File setup_sensors.ps1

:: 3a. Chay thu tu code (tu xin quyen admin)
run.bat

:: 3b. Hoac dong goi bo cai -> installer\Astryx_Setup_<phien ban>.exe
build_installer.bat
```

`build_installer.bat` tự cài PyInstaller và Inno Setup (qua winget) nếu máy chưa có.
`build_exe.bat` đóng gói ra 1 file `dist\Astryx.exe` chạy không cần cài.

Bộ cài kiểu **bootstrapper**: chỉ chứa app (~40 MB), máy cài thiếu WebView2 hoặc PawnIO thì tự tải đúng phần đó (có thanh tiến độ).

## Cấu trúc

| Đường dẫn | Nội dung |
|---|---|
| `astryx.py` | Điểm vào: cửa sổ pywebview, khay, 1 instance, lệnh dòng lệnh |
| `astryx_api.py` | Bộ điều khiển trung tâm + API cho giao diện + server ảnh nội bộ |
| `web/` | Giao diện (HTML/CSS/JS) chạy trong WebView2 |
| `rog_lcd.py` | Driver màn LCD main, cấu hình, cảm biến, vòng chạy thông số |
| `aura_mb.py` | LED Aura trên main |
| `fan_mb.py` | Quạt/bơm trên main (SuperIO qua LHM) |
| `aorus_gpu.py` | Màn Edge View + LED card AORUS (I2C qua NVAPI) |
| `sensor_lhm.py`, `fps_pm.py` | Cảm biến LibreHardwareMonitor, FPS qua PresentMon |
| `assets/`, `installer_assets/` | Ảnh app, ảnh bộ cài |
| `lhm/`, `tools/` | Thư viện LibreHardwareMonitor, PresentMon.exe |
| `Astryx.iss` | Script bộ cài Inno Setup |

Lệnh chẩn đoán: `python astryx.py --list-sensors` · `--aura-info` · `--aura-test3`

## Giấy phép

Code Astryx: **MIT** — xem [LICENSE](LICENSE).
Thư viện, công cụ đi kèm và nhãn hiệu, hình ảnh của các hãng: xem [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Astryx là dự án cá nhân, không liên kết với ASUS, GIGABYTE hay NVIDIA.

> ⚠️ App ghi trực tiếp xuống phần cứng (I2C, SuperIO, USB). Dùng với rủi ro của bạn.
