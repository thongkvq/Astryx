# Astryx v2.3.3 – context (mở chat mới làm tiếp)

**App:** `C:\Users\Administrator\Downloads\New folder\RogLcdStudio\gemini\ver 2.3.3\` – Python + pywebview (WebView2, giao diện HTML/CSS/JS), thay Armoury Crate + Gigabyte Control Center. Bản trước: `ver 2.3` (Gemini làm), `ver 2.3.1` (dọn code + sửa lỗi cảm biến), `ver 2.3.2` (logo, bộ cài, giao diện). Số phiên bản: file `VERSION` (1 chỗ duy nhất, xem CHANGELOG 2.3.3). App Tkinter cũ `RogLcdStudio\roglcd\` (v2.1.0) đã bỏ, chỉ còn tham khảo.
**Chạy:** `run.bat` (tự Admin). Exe 1 file: `build_exe.bat` → `dist\Astryx.exe`. Bộ cài: `build_installer.bat` → `installer\Astryx_Setup_2.3.2.exe` (cần Inno Setup 6, script tự cài bằng winget).
**Phần cứng:** ASUS ROG Crosshair X870E Glacial (LCD 5" 720x1280, Aura AULA3-AR36 PID 1BED) + Gigabyte AORUS RTX 5090 MASTER ICE (LCD Edge View 320x170 + LED 5 vùng) + Ryzen 9 9950X3D, 48 GB DDR5, custom loop, màn 40" 5K2K (Windows scale 150%).
**Cách làm việc với user:** trả lời ngắn, tiếng Việt, xưng mày/tao. Đổi giao diện: user bảo "render ảnh demo" → chỉ chụp mock, KHÔNG sửa app → duyệt → "ok tạo app đi" mới sửa. Hay gom việc "ghi nhớ, lát làm gộp". Chỉ đụng file máy user khi được cấp quyền cho việc đó (máy chơi game, sợ tụt FPS).

## Kiến trúc
- `astryx.py` – khởi động: DPI awareness, AppUserModelID "Astryx.App", 1 instance (tray.SingleInstance, socket 127.0.0.1:47391: "show" / "quit"), tạo cửa sổ frameless 1360x880 (min 1060x700), `_Win32WindowChrome` (bo góc Win11 + WM_SETICON, 2 bộ icon đổi theo theme), khay hệ thống, `on_shown` → khoá cửa sổ + khôi phục vị trí. CLI: `--tray`, `--debug`, `--quit`, `--autostart on|off`; chẩn đoán `--list-sensors`, `--aura-info`, `--aura-test3` (v2.3.4 bỏ các lệnh cũ `--apply/--live/--image/--brightness`).
- `astryx_api.py` – `AstryxController` (toàn bộ logic, cfg, telemetry, preview), `AstryxJsApi` (hàm JS gọi qua `window.pywebview.api.*`: bootstrap, poll, mb_lcd_*, mb_led_*, mb_fan_*, vga_lcd_*, vga_led_*, win_*, set_ui_theme/scale, notify_theme…), `AstryxHttpServer` (127.0.0.1 cổng ngẫu nhiên: /assets, /web, /api/preview/*). Cache nhiệt CPU/RAM hết hạn 15 s (TEMP_CACHE_TTL).
- `web/index.html | app.js | styles.css` – giao diện "Liquid Glass" 3 màn: Trang chủ (main + card + LIVE TELEMETRY + bảng 6 mục), Main ROG (Màn LCD / Ánh sáng LED / Tản nhiệt Fan), RTX 5090 (Màn Edge View / Đèn LED Card). Theme Sáng / Hệ thống / Tối (`data-theme` trên html), Cỡ giao diện 100/125/150% (CSS zoom trên html).
- `win_guard.py` – chặn phóng to (bỏ WS_MAXIMIZEBOX + Form.MaximumSize ≈1760x1100 × cỡ giao diện × DPI), lưu/khôi phục vị trí cửa sổ (cfg `win_geom`, toạ độ vật lý), `begin_drag` = kéo native (ReleaseCapture + WM_NCLBUTTONDOWN/HTCAPTION). Kéo bằng JS của pywebview đã tắt (DRAG_REGION_SELECTOR trỏ class không tồn tại); JS: mousedown trên #top-dock → `api().win_begin_drag()`.
- Driver: `rog_lcd.py` (màn main HID 0xEC + CLI), `aura_mb.py` (LED main), `fan_mb.py` (quạt/bơm qua LHM SuperIO), `sensor_lhm.py` (LibreHardwareMonitorLib qua pythonnet; tìm `lhm\` cạnh file hoặc trong `sys._MEIPASS`), `aorus_gpu.py` (VGA qua NVAPI I2C: LCD 0x61, LED 0x75, feed 0xE3), `temp_led.py`, `vga_demo.py` / `vga_hero.py` / `gpu_view.py` / `ui_extras.py` (vẽ preview), `tray.py` (pystray, autostart = Task Scheduler "RogLcdStudio" chạy `--tray`, quyền cao nhất, trễ 20 s).
- Cfg: `%APPDATA%` (RL.save_config). WebView2 data: `%LOCALAPPDATA%\Astryx\WebView2`.
- Đóng gói: `Astryx_dir.spec` = cấu hình duy nhất (thư mục, cho bộ cài); `Astryx.spec` chỉ bật ONEFILE rồi chạy lại file đó (1 file), `Astryx.iss` (Inno: Program Files, Start Menu, gỡ trong Settings, tự cài PawnIO + WebView2 nếu thiếu – `redist\` tải lúc build có kiểm hash/chữ ký; cài đè/gỡ thì `--quit` + `--autostart off`). Chỉ gói phần LHM cần (bỏ GUI LHM, OxyPlot, Aga, TaskScheduler, pdb/xml).
- Cần sẵn trên máy: .NET Framework 4.8 (pythonnet netfx), driver NVIDIA. PawnIO + WebView2 bộ cài lo.

- `fps_pm.py` – FPS game qua PresentMon 2.6.1 (`tools\PresentMon.exe`, ETW, phiên `ASTRYX_FPS`). Game = cửa sổ trước có khung + phủ kín màn. Cảm biến `[Tổng hợp] FPS (game đang chạy)` trong SensorHub; dòng FPS có `alt_sensor`/`alt_label` = hiện khi không chơi game (LiveRunner đổi cả tên lẫn số). Dùng WinDLL riêng (win_guard đặt argtypes khác trên windll.user32).
- Bộ cài `Astryx.iss`: cần Inno 6.6+ (sáng/tối theo Windows), kiểm phần cứng (main X870E Glacial + card 10DE:2B85 hãng 1458), ảnh `installer_assets\wizard_*/small_*.png`.

## Đã chốt (đừng làm lại)
- Logo "Đỉnh băng" (núi 3 mặt + gạch champagne + chấm đỏ), không nền: `assets/app_icon.png/.ico` = băng (theme tối), `app_icon_light.png/.ico` = đỏ garnet (theme sáng). Icon app/taskbar/khay đổi theo theme (JS applyTheme → `notify_theme` → chrome.set_theme + tray.set_theme). Exe dùng bản băng. Nguồn vẽ: SVG trong mkB.py (cloud).
- Nền theme tối bản A `#11141C` (astryx.py background_color cũng đổi theo).
- LIVE TELEMETRY: cột bằng nhau (minmax(0,1fr) + vạch ::before giữa khoảng cách); khối ở cột bên (Main/GPU, `.editorial-compact`) số + nhãn căn giữa; hàng lớn trang chủ căn trái.
- Đồ thị quạt: SVG vẽ đúng cỡ khung (không preserveAspectRatio none), ResizeObserver vẽ lại; kéo điểm cập nhật `svg.innerHTML = build()` để giữ pointer capture. Chip nhiệt "● 50°C › 45%" theo theme (`.live-chip`).
- Vùng cuộn `.workspace-scroll` chừa chỗ cho bóng + bóng mềm `--glass-shadow-soft` (hết mảng xám dưới khối nút tab VGA).
- Không cho phóng full màn (user thấy trống trải) – thay bằng Cỡ giao diện.
- Font: Segoe UI Variable Text/Display (Win11) → Segoe UI; số đậm 300. PIL vẽ màn dùng segoeuib.ttf / bahnschrift.ttf.
- Tab Main ROG: tên tab con LCD / LED / FAN. Tab LCD không cuộn: card cao full khung, thanh chế độ cùng hàng tiêu đề, badge "Chưa áp dụng" cạnh nút Áp dụng, ô bấm chọn ảnh ở chế độ Ảnh của bạn (chưa kéo thả). Đã BỎ card Quạt CPU mini khỏi tab LCD. Khung xem trước 5" lớn trong card đã BỎ (user thấy trùng) – màn ở cột trái (zoom) là xem trước. Bản web cũ: `backup_web_truoc_LCD\`, `backup_web_truoc_zoom\`.
- Cột trái tab Main = zoom động (`#mb-zoom` bọc `#mb-vitrine-stage`, CSS transform, 0.7 s): LCD → zoom vào màn (93,205 ×2.1); LED/FAN → toàn main khi vào tab; chọn cổng/quạt (thẻ hoặc chấm) → lướt tới đầu cắm ×1.7; nút "Toàn cảnh" ở đầu cột. Logic trong app.js: computeZoomTarget / zoomPickSpot / applyZoom (gọi trong renderBoardPins); nhãn chấm co lại theo zoom (wrapK).
- User BỎ không làm: màn Faith VGA nền trắng chữ đen; bước khởi tạo LED Aura khi không có Armoury (bắt gói USBPcap).
- Aura AULA3: slot màu = kênh; 2 kênh Direct 0/1 của cổng 6-pin ADD_GEN2_12 dùng CHUNG kênh hiệu ứng 2. g1 "BLOCK CPU" = kênh 0, g2 "TANK" = kênh 1. Không gửi 0x52.
- VGA zone: 0 quạt phải, 1 quạt trái, 2 quạt giữa, 3 cạnh, 5 backplate. Phải tắt GCC/AorusLcdService/OpenRGB (tranh I2C). Không chạy LibreHardwareMonitor.exe cùng lúc (tranh SMBus).

- Thanh trên: không có nút thu nhỏ; nút đóng "ĐÓNG ×" (`.win-close-ed`). Hình card tô màu đèn theo cấu hình LED thật lúc vẽ (`gpu_tint.py`: zone_colors / zone_masks / tint / back_badge_letters_only; KHÔNG đổi màu thân card (user muốn giữ nguyên, whiten_back không dùng); `AstryxController._tinted_base` cache theo bộ màu). Ảnh trong `assets` là ảnh gốc nhiều màu (bản sao ở `assets/original_rgb/`). Màn Faith trên hình card: `_hero_lcd` / `_hero_faith_layer` (astryx_api) vẽ từ mặt nạ 896 px + ImageChops.darker với chữ thật. Ảnh hero tải `w = 820 × devicePixelRatio` (tối đa 1400).

## Test trên cloud (Linux)
`/home/claude/tools/ui_shot.py <app_dir> <out.png> dark|light` – Playwright + Chrome, giả `window.pywebview.api` (expose_function `__rpc` gọi AstryxJsApi thật), giả HID (`tools/fakehid`). Biến môi trường: VW/VH/DSF (cỡ khung), UISCALE, FAKE_TEL=1 (số giả cho poll), XJS/XCSS (script bấm tab, vd `fs/nav_mb_fan.js`), WAIT. In lỗi JS/console/HTTP. `tools/drag_test.py` test kéo đồ thị. Cloud không có font Segoe và không có Win32 → phần cửa sổ/icon/taskbar phải test trên máy thật.

## Còn treo
- Chưa test trên Windows thật: kéo cửa sổ native, chặn Win+↑ / kéo lên mép, giới hạn cỡ, nhớ vị trí, icon đổi theo theme, bộ cài Inno (`Astryx.iss`, `build_installer.bat` chưa từng chạy).
- Quạt CPU kéo được về 0% trên đồ thị – đã đề xuất mức tối thiểu ~20%, user chưa trả lời.
- Gỡ Armoury Crate: GCC xoá được; Armoury nên thử (gỡ bằng Uninstall Tool + BIOS Tool → Armoury Crate Disabled → tắt máy hẳn → kiểm LCD/LED/quạt). Rủi ro: LED Aura có thể không nghe lệnh nếu thiếu bước khởi tạo của Armoury.
- Hỏi về viết lại bằng Rust: đã khuyên giữ Python (WebView2 chiếm phần lớn RAM), đo Task Manager trước; tối ưu rẻ nhất = tắt WebView2 khi ẩn xuống khay.
- Carousel VGA: chưa kiểm chứng firmware chạy theo thứ tự nào. Tự nhận số LED Gen2 chưa giải mã.
