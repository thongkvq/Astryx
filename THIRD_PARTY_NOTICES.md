# Thành phần bên thứ ba

Giấy phép MIT trong `LICENSE` chỉ áp dụng cho code của Astryx. Các thành phần dưới đây giữ giấy phép riêng của chúng.

## LibreHardwareMonitor — `lhm/`

- Nguồn: https://github.com/LibreHardwareMonitor/LibreHardwareMonitor
- Giấy phép: **Mozilla Public License 2.0** — https://mozilla.org/MPL/2.0/
- Mã nguồn của các DLL này lấy tại kho trên. Astryx dùng nguyên bản, không sửa.
- Các DLL phụ thuộc đi kèm (`HidSharp`, `BlackSharp.Core`, `DiskInfoToolkit`, `RAMSPDToolkit-NDD`, `System.*`, `Microsoft.Bcl.*`) giữ giấy phép của tác giả tương ứng (Apache-2.0 / MIT / MPL-2.0), xem trang dự án của từng thư viện.

## PresentMon — `tools/PresentMon.exe`

- Nguồn: https://github.com/GameTechDev/PresentMon
- Giấy phép: **MIT**, Copyright (C) Intel Corporation — https://github.com/GameTechDev/PresentMon/blob/main/LICENSE.txt

## PawnIO (không nằm trong repo)

- Bộ cài tự tải khi máy thiếu: https://github.com/namazso/PawnIO.Setup — https://pawnio.eu

## Thư viện Python (`requirements.txt`)

Pillow, hidapi, pyusb, libusb-package, pynvml, pythonnet, pystray, pywebview, psutil, numpy — cài qua pip, giữ giấy phép riêng của từng gói.

## Tham khảo giao thức

Giao thức màn LCD / LED được tìm hiểu từ: OpenRGB-ASUS-LCD-Plugin (ImaEternal), X870E-LCD-Tool, CodeTorchAI/AorusLcd, OpenRGB.

### Màn TURZX (`turzx_lcd.py`)

- [jijiechen/turing-monitor](https://github.com/jijiechen/turing-monitor) — giấy phép **MIT**, Copyright (c) 2026 Jay Chen. Tài liệu giao thức, hằng số, vector kiểm tra và hành vi thiết bị.
- [xushouzun/TurzxOpenSource](https://github.com/xushouzun/TurzxOpenSource) — giấy phép **MIT**, Copyright (c) 2026 WinUsbDisplay contributors. Bảng lệnh và chi tiết định dạng gói.
- `turzx_lcd.py` được viết lại từ các dữ kiện giao thức công khai; không chép mã nguồn của các dự án trên.
- Đối chiếu thêm: [mathoudebine/turing-smart-screen-python](https://github.com/mathoudebine/turing-smart-screen-python) (GPL-3.0), [potato2058/turxzEasycommands](https://github.com/potato2058/turxzEasycommands) (GPL-3.0), [wanpidan1234-design/turzx-studio](https://github.com/wanpidan1234-design/turzx-studio) (không có giấy phép) và usausa/turing-smart-screen (MIT) — chỉ dùng dữ kiện kỹ thuật/đo lường, không chép mã.

## Nhãn hiệu & hình ảnh

ASUS, ROG, Aura, Armoury Crate là nhãn hiệu của ASUSTeK Computer Inc. GIGABYTE, AORUS là nhãn hiệu của GIGA-BYTE Technology Co., Ltd. NVIDIA, GeForce là nhãn hiệu của NVIDIA Corporation. Aqua Computer, D5 NEXT, LEAKSHIELD là tên sản phẩm và nhãn hiệu của Aqua Computer GmbH & Co. KG.
Astryx là dự án cá nhân, **không liên kết và không được các hãng trên bảo trợ**. Ảnh sản phẩm trong `assets/` thuộc về chủ sở hữu tương ứng; nếu bạn là chủ sở hữu và muốn gỡ, hãy mở issue.

### Ảnh Aqua Computer (`assets/aqua/`)

Ảnh sản phẩm lấy từ trang web của hãng, bản quyền thuộc **Aqua Computer GmbH & Co. KG**, không nằm trong giấy phép MIT của Astryx:

- `d5next.png`: [D5 NEXT](https://shop.aquacomputer.de/Water-Cooling/Pumps-Accessories/Pumps/D5-NEXT-pump)
- `leakshield.png`: [LEAKSHIELD](https://shop.aquacomputer.de/Water-Cooling/Reservoirs-Accessories/Accessories-for-ULTITUBE/LEAKSHIELD-leak-prevention-system-for-ULTITUBE)
