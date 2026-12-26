# Chưa phát hành

- **Trang quạt**: số % trên thẻ từng quạt giờ chạy theo mức thật, trước đây đứng yên cho tới khi mở lại trang.

# Astryx v1.2.3 (24/12/2026)

- **Luồng vẽ màn TURZX nhẹ hơn**: giảm việc co giãn ảnh và chuẩn hoá cấu hình mỗi khung, hình hiển thị không đổi.

# Astryx v1.2.2 (24/12/2026)

- **Trang chủ xếp lại**: CPU POWER nằm dưới nhiệt độ CPU, GPU POWER nằm dưới nhiệt độ card.
- **Thẻ Aqua Computer** nằm ngang hàng với khung "Chọn mục để điều chỉnh"; mô tả từng mục xuống dòng dưới tên nên không bị cắt chữ.

# Astryx v1.2.1 (24/12/2026)

- **Đơn vị trên màn 5" của main**: trong app ghi đúng `49°C`, `53 W`, `1200 RPM`. Màn thật hiện `49℃` bằng ký tự ℃ có sẵn trong font của màn (trước đây chỉ hiện `49C`).
- **LEAKSHIELD gom về tab Aqua Computer**: bỏ khỏi tab quạt. Cảnh báo áp suất chỉnh trong tab Aqua Computer và lưu ngay, không cần bấm Áp dụng bên tab quạt.
- **Màn TURZX**: quota AI cũ hơn 15 phút được làm mờ và ghi "· cũ".

# Astryx v1.2.0 (24/12/2026)

- **Tab Aqua Computer mới** cho bơm **D5 NEXT** và **LEAKSHIELD** qua USB: nhiệt nước, RPM, mức bơm, công suất, điện áp, áp suất vòng nước. Mở từ thẻ trên trang chủ.
- **Điều khiển D5 NEXT**: bơm và cổng quạt chạy mức cố định hoặc theo đường cong nhiệt nước 16 điểm. Bơm không xuống dưới 20 %.
- **Đèn của cả hai thiết bị**: bật/tắt, độ sáng, hiệu ứng, màu.
- Chỉ ghi khi bấm **Áp dụng**. Lần ghi đầu tự sao lưu cấu hình gốc, có nút khôi phục. Cảnh báo khi aquasuite đang chạy.
- Áp suất và chế độ chống rò của LEAKSHIELD vẫn chỉ đọc.
- Trang chủ: ô LOOP PRESSURE đổi thành CPU POWER; áp suất và cảnh báo áp suất nằm ở thẻ Aqua Computer.
- **Sửa LED main chạy loạn**: không đóng bộ Aura khi tạm thiếu nhiệt độ, lỗi HID thì tự mở lại sau giãn cách và vào Direct lại, các thao tác áp dụng/nháy thử/dò lại không còn ghi chồng gói, cổng cùng nhóm nhận đúng màu, và cảnh báo khi Windows Dynamic Lighting đang bật cho bộ Aura.
- **LED main tự vẽ hiệu ứng** (firmware AULA3): mọi kiểu đèn ARGB main do app vẽ từng khung qua Direct, không dùng hiệu ứng phần cứng; **Astryx phải đang chạy (kể cả thu xuống khay) thì đèn main mới đổi màu/chạy hiệu ứng**.

# Astryx v1.1.0 (20/12/2026)

- **Cập nhật OTA trong app** (Cài đặt → Cập nhật, hoặc menu khay "Kiểm tra cập nhật"): đọc bản mới nhất trên GitHub Releases của repo, tải bộ cài, kiểm tra SHA-256 do GitHub tính, rồi cài im lặng và tự mở lại dưới khay. Không tự tải hay tự cài khi chưa bấm.
- Tự kiểm tra 90 giây sau khi mở app, rồi 12 giờ một lần (tắt được). Có bản mới thì báo ở khay một lần cho mỗi bản; có "Bỏ qua bản này".
- An toàn: chỉ tải qua https từ host GitHub, kiểm cả sau redirect; thiếu SHA-256 hoặc sai kích thước / hash thì không cài; không bao giờ hạ cấp.
- Bộ cài hiểu `/RESTARTAPP=1` (tự mở lại app sau khi cài) và giữ lựa chọn "Khởi động cùng Windows" của lần cài trước.

# Astryx v1.0.1 (20/12/2026)

- **Bỏ đường dẫn máy riêng khỏi code** (repo đã public): màn TURZX tìm file quota của quota-tray qua biến môi trường `ASTRYX_QUOTA_ROOT` (một hoặc nhiều thư mục gốc cách nhau bằng `;`, thử lần lượt), hoặc `cfg["turzx"]["quota_state"]`. Không đặt thì không hiện quota.
- Test dùng đường dẫn giả, thêm trường hợp chưa đặt biến môi trường.

# Astryx v1.0.0 (19/12/2026)

Bản riêng cho máy ROG (X870E Glacial, RTX 5080 Astral tản nước), tách từ GLACIS v2.3.4 và đổi tên thành **Astryx**.

- **Tên và nhận diện mới**: Astryx (Glacial × Astral). Icon ngôi sao tinh thể băng có lõi đỏ ROG, bản sáng và bản tối, vẽ bằng `tools/make_astryx_brand.py` (icon exe, khay, bộ cài, logo giao diện, ảnh bộ cài).
- Đổi tên file (`astryx.py`, `astryx_api.py`, `Astryx.iss`, `Astryx_dir.spec`), exe `Astryx.exe`, bộ cài `Astryx_Setup_<ver>.exe`, tác vụ tự khởi động `Astryx`, AppId bộ cài mới. Thư mục cấu hình `%APPDATA%\RogLcdStudio` giữ nguyên nên không mất cài đặt quạt/LED/màn hình.
- Gồm mọi thay đổi của bản PC: màn TURZX 5.2" (mẫu ROG), LED RAM ENE, LED v2 (nguồn nhiệt CPU/GPU/nước, Lăng kính, preset ROG, nhịp RAM), nhiệt nước T_Sensor + LEAKSHIELD, quạt theo nhiệt nước, tự đọc cấu hình máy, giao diện 4 phong cách ROG, test quạt/bơm.
- **Thu xuống khay đóng hẳn WebView2**: dưới khay còn khoảng 60 MB RAM (trước khoảng 530–740 MB).
- Bộ cài chỉ cần main X870E Glacial; card đồ hoạ khác chỉ đọc cảm biến.

# GLACIS v2.3.4 (18/12/2026)

Sửa lỗi "lâu lâu mở app bị treo, phải tắt đi mở lại".

- **Giao diện đứng do khởi tạo sai thời điểm** (nguyên nhân chính): pywebview tạo `window.pywebview.api` rỗng trước rồi mới gắn hàm. Nếu `app.js` chạy đúng lúc đó thì `bootstrap()` lỗi và giao diện không bao giờ khởi tạo lại. Giờ chỉ khởi tạo khi API đã sẵn sàng, lỗi thì tự thử lại.
- **Không giữ khoá chung khi hỏi schtasks** lúc nạp giao diện (trước đây có thể giữ tới 15 s lúc vừa bật máy, quạt/LCD/telemetry đứng chờ).
- **Gọi JS có giới hạn 3 s**: `evaluate_js` của pywebview chờ vô hạn; WebView2 không trả lời là luồng gọi kẹt mãi.
- **Mở lại khi bản cũ bị treo**: bản cũ phải trả lời trong 5 s, không trả lời thì tự tắt nó và chạy bản mới (không phải vào Task Manager). Lệnh "show" chạy ở luồng riêng, không chặn kênh 1-instance.
- **Cửa sổ hiện mà trang chưa nạp sau 12 s** thì tự nạp lại 1 lần.
- Log thêm các mốc giao diện (tạo cửa sổ / WebView2 nạp trang / giao diện lấy dữ liệu) để lần sau dò lỗi nhanh.
- **Bộ cài kiểu bootstrapper**: không còn kèm WebView2 (295 MB) và PawnIO. Bộ cài tự quét máy, thiếu thành phần nào thì tự tải đúng thành phần đó (có thanh tiến độ, lỗi mạng thì hỏi Thử lại) rồi cài. PawnIO ghim bản 2.2.0 và kiểm SHA-256. Bộ cài còn khoảng 45 MB.
- **Dọn code**: bỏ các lệnh dòng lệnh cũ từ thời bản Tkinter (`--apply`, `--live`, `--image`, `--slot`, `--brightness`, `--no-gpu`) cùng code chỉ chúng dùng (`gpu_apply_headless`, `_make_hub`, `AorusGpu.rgb_apply`); giữ lệnh chẩn đoán `--list-sensors`, `--aura-info`, `--aura-test3`. Gộp 2 file spec PyInstaller thành 1 cấu hình (`GLACIS.spec` chỉ bật ONEFILE). Vòng poll giao diện bỏ lượt khi lượt trước chưa xong (không dồn yêu cầu khi Python bận).

# GLACIS v2.3.3 (18/12/2026)

- **Dọn code**: bỏ hàm không ai gọi (`aorus_gpu.rgb_off`, `aura_mb.detect_leds` / `all_off`, `fan_mb.indices`, thuộc tính `board_name`, `_last_temps`, `_last_targets`); CSS bỏ khai báo bị ghi đè hẳn ở dưới (`.workspace` overflow, bóng `.workspace-scroll .glass-panel` cũ, `.gz-state-txt.on`, `#mb-sub-lcd:not(.hidden)` min-height, cột `.sensor-row-item`, `width` lặp trong `.set-action` / `.chan-row`) và 3 biến màu không dùng. Chụp lại mọi tab sáng/tối trước–sau: giống hệt.
- **Exe / bộ cài nhẹ hơn ~3,8 MB**: không gói `assets/original_rgb` (bản sao), `assets/board_glacial.png`, `assets/vga_lcd/pet.gif` (không dùng).
- **`don_rac.bat`**: chuyển file rác của thư mục dự án (backup cũ, `__pycache__`, ảnh bộ cài `.bmp` cũ, ảnh không dùng) vào `_rac\` để xem lại rồi xoá.
- **Số phiên bản gom về 1 chỗ**: file `VERSION` (1 dòng). App, `glacis.py`, bộ cài (`GLACIS.iss`), tên file `GLACIS_Setup_x.x.x.exe`, thông tin trong GLACIS.exe (`version_info.txt` giờ là mẫu, spec tự sinh `build\version_info.gen.txt`) đều đọc từ đó. Lên bản sau chỉ sửa `VERSION`.
- **Bộ cài: chỉ cài trên đúng phần cứng** – trang Kiểm tra hệ thống có thêm dòng Bo mạch chủ (ROG Crosshair X870E Glacial) và Card đồ hoạ (AORUS RTX 5090, PCI 10DE:2B85 hãng Gigabyte); sai thì báo đỏ ⚠ và chặn nút Tiếp; cài im lặng (/SILENT) cũng bị chặn.
- **Bộ cài đổi màu theo app**: tự sáng/tối theo Windows (Inno Setup 6.6+), nền `#11141C` / `#F3F4F7`, ảnh bên trái + logo nhỏ vẽ lại theo GLACIS (bản băng cho tối, bản garnet cho sáng), màu trạng thái lấy từ `styles.css`. `build_installer.bat` nhận cả Inno Setup 7.
- **FPS trên màn LCD main** – cảm biến mới "[Tổng hợp] FPS (game đang chạy)" trong LIVE FEED (chọn vào dòng trống tự đặt tên "FPS"). Đo bằng PresentMon 2.6.1 của Intel (`tools\PresentMon.exe`, có chữ ký Intel, sự kiện ETW của Windows – không chèn vào game, an toàn anti-cheat). Chỉ chạy khi có dòng FPS trên màn, tắt hẳn khi đổi chế độ / thoát app (Job object + đóng phiên ETW). Chỉ tính là đang chơi game khi cửa sổ phía trước vẽ khung liên tục VÀ phủ kín màn (fullscreen / borderless). Không chơi game → dòng FPS tự đổi sang cảm biến "ngoài game" (tên + cảm biến riêng, mặc định CPU) chọn ngay dưới dòng FPS trong LIVE FEED. File mới: `fps_pm.py`.
- **Trang chủ – bảng "Chọn mục để điều chỉnh"**: tên gọn lại: Main → **LED**, **Fan**; RTX 5090 → **LED**, **Cảm biến**.
- **LIVE FEED – ô nguồn cảm biến** vừa đúng chữ, không bị cắt (`field-sizing: content`); tên gọn "Tích hợp", "HWiNFO".
- **Bộ cài – "Phần mềm xung đột"** hết báo nhầm Armoury Crate sau khi gỡ: chỉ tính dịch vụ giữ đèn/quạt (`ArmouryCrateService`, `LightingService`, `ROG Live Service`, `AsusFanControlService`) còn file chạy thật và không chờ xoá; bỏ qua `AsusCertService`, `AsusUpdateCheck`. Tên dịch vụ bắt được ghi vào log bộ cài.
- **FPS – sửa lỗi**: tính theo mốc thời gian của PresentMon (ETW gửi theo đợt ~1 s, tính theo giờ nhận bị hụt); dùng bản user32/kernel32 riêng trong `fps_pm.py` (`win_guard.py` đặt argtypes khác cho `GetWindowRect`… làm hàm lấy cửa sổ phía trước lỗi ngầm → luôn "không phải game"). Log ghi khi đổi trạng thái game / không game.

# GLACIS v2.3.2 (16/12/2026)

Bản làm đẹp giao diện từ v2.3.1. Không đổi phần điều khiển phần cứng.

- **Logo mới "Đỉnh băng"**, không nền: bản màu băng cho giao diện tối, bản đỏ garnet cho giao diện sáng, tự đổi theo theme. `app_icon.ico` vẽ lại đủ cỡ 16–256 px (cỡ nhỏ có nét đậm hơn để dễ nhìn trên taskbar/khay).
- **Nền giao diện tối sáng hơn** (`#07080D` → `#11141C`), quầng màu góc đậm hơn chút, bóng phần cứng nhẹ lại.
- **LIVE TELEMETRY**: các cột rộng bằng nhau, vạch ngăn nằm giữa khoảng cách.
- **Nhãn nhiệt trên đồ thị quạt**: thành chip nhỏ có đuôi trỏ xuống đường nhiệt, theo theme sáng/tối.
- **Tab VGA**: hết mảng bóng xám hình chữ nhật dưới khối nút (vùng cuộn cắt mất bóng của khung).
- **Không phóng full màn hình**: bỏ nút phóng to và double-click thanh tiêu đề; Windows (Win+↑, kéo lên mép) cũng không phóng được. Cỡ cửa sổ tối đa ~1760×1100 (theo cỡ giao diện, DPI).
- **Cài đặt → Cỡ giao diện 100/125/150 %**: phóng cả giao diện theo tỉ lệ, cửa sổ tự to/nhỏ theo.
- **Nhớ vị trí + cỡ cửa sổ** khi ẩn xuống khay / thoát, mở lại đúng chỗ cũ (bỏ qua nếu màn đó không còn).
- **Đồ thị quạt**: chữ/số trên đồ thị không còn bị kéo giãn ngang (vẽ đúng cỡ khung thật, tự vẽ lại khi đổi cỡ cửa sổ).
- **Sửa lỗi kéo điểm đồ thị quạt**: trước đây kéo chỉ nhận bước đầu tiên (mỗi lần di chuột app vẽ lại cả khung SVG nên mất "bắt chuột"); giờ kéo mượt suốt.
- Số lớn telemetry dùng độ đậm 300 (mức mảnh nhất có thật của Segoe UI Variable).
- **Kéo cửa sổ**: tự làm kéo kiểu native của Windows (nhấn giữ thanh trên cùng → kéo như thanh tiêu đề thật, có Snap trái/phải), thay cho cơ chế kéo bằng JS của pywebview.
- **Icon đồng nhất**: icon taskbar / thanh tiêu đề / exe / khay hệ thống dùng chung một hình với logo trong app (mọi cỡ cùng nét, cùng khung).
- **Icon taskbar + khay đổi theo theme**: theme tối → icon băng, theme sáng → icon đỏ garnet (theo cả chế độ "Hệ thống"). File mới `assets/app_icon_light.ico`.
- **Bộ cài đặt** `GLACIS_Setup_2.3.2.exe` (Inno Setup): chạy `build_installer.bat` → ra file trong `installer\`. Cài vào `C:\Program Files\GLACIS`, có Start Menu, gỡ trong Settings → Apps. Tự cài driver PawnIO và WebView2 nếu máy chưa có. Tuỳ chọn icon Desktop + khởi động cùng Windows.
  Cập nhật đè bản cũ / gỡ cài: tự đóng GLACIS êm (trả quạt về BIOS) và xoá task khởi động cùng Windows.
- Lệnh mới: `GLACIS.exe --quit` (đóng app đang chạy), `GLACIS.exe --autostart on|off`.
- **Tab Main – zoom động cột trái**: tab LCD zoom vào màn 5" (thay khung xem trước lớn đã bỏ), tab LED/FAN thấy toàn main, chọn cổng LED hoặc quạt/bơm thì lướt tới đúng đầu cắm; nút "Toàn cảnh" để lùi ra.
- **Thanh trên cùng**: bỏ nút thu nhỏ; nút đóng thành "ĐÓNG ×" kiểu chữ giãn cách (rê chuột: chữ sáng, × đỏ xoay 90°).
- **Hình card 5090 đổi màu theo LED thật** (`gpu_tint.py`): dải đèn, chữ AORUS, vòng quạt, tấm AORUS mặt sau lấy đúng màu từng vùng ở tab LED card (đồng bộ / từng vùng / theo nhiệt độ); vùng tắt → màu bạc; kiểu nhiều màu (Color Cycle, Wave...) → giữ ảnh gốc. Mặt sau: giữ nguyên màu thân card, tấm AORUS chỉ chữ sáng. Ảnh trong `assets` là ảnh gốc, tô màu lúc vẽ.
- **Chọn vùng LED trên hình card** (quạt / backplate / logo): thân card giữ nguyên độ sáng; chỉ vùng đang chọn bật sáng + toả quầng nhiều lớp cùng màu đèn, các vùng khác vẫn sáng màu thật nhưng dịu hơn (vùng tắt thật → bạc); đổi vùng/góc nhìn có chuyển mờ ~0.4 s.
- **Màn cạnh trên hình card nét hơn**: màn Faith vẽ hình nền từ mặt nạ gốc 896 px đúng cỡ hiển thị (vạch đan đậm, không nhoè); hình card tải theo đúng tỉ lệ phóng của Windows (devicePixelRatio).
- **Tab Main – LIVE TELEMETRY cột trái**: ô GPU đổi thành xung nhịp CPU (MHz, trung bình các nhân, từ LHM / HWiNFO).
- **Tab LCD**: bỏ mục "Tắt màn" khỏi dãy chế độ → công tắc "MÀN HÌNH BẬT/TẮT" riêng cạnh dãy; tắt thì chế độ cũ mờ đi + phủ "ĐANG TẮT", bật lại về đúng chế độ trước.
- **Nút Áp dụng** gom về 1 thanh cố định ở đáy phải (mọi tab main & card): chấm đỏ + "Có thay đổi chưa áp dụng · tên mục", nút mờ khi chưa có gì đổi.
- **Công tắc LED** bỏ xanh lá → kiểu kim loại (rãnh xám, núm bạc, chấm LED đỏ garnet bên main / cam AORUS bên card); chữ "Đang bật" màu trắng.
- **Mọi thay đổi phần cứng chỉ chạy khi bấm Áp dụng**: tách bản nháp (`cfg`) và bản đã áp dụng (`applied`) trong `glacis_api.py`. Quạt/bơm (hồ sơ, đường cong, Fixed, Trả về BIOS), đèn main/card (kể cả "Tắt tất cả", công tắc vùng ở cột trái), màn Edge View (chọn chế độ, nguồn màn, đẩy thông số) đều chỉ là nháp. File cấu hình chỉ lưu bản đã áp dụng → tắt app chưa áp dụng thì lần sau về như cũ. Ngoại lệ chạy ngay: Nháy thử / Chạy thử, Dò lại, Nạp ảnh, Lưu vào màn, Khôi phục màn, tuỳ chọn Cài đặt.
- Mọi công tắc bật/tắt trong app (Standby, Đẩy thông số, Cài đặt…) cùng kiểu kim loại; bỏ popup khi mới chọn nháp (chỉ báo khi bấm Áp dụng); ẩn badge "Chưa áp dụng" trùng trong khung LCD.
- **Tab SSD (main)**: thẻ từng ổ (nhiệt, sức khoẻ, % đã dùng), biểu đồ nhiệt 10 phút, SMART (sức khoẻ, dự phòng, đã ghi/đọc, tốc độ đọc/ghi). Chỉ đọc qua LHM, mỗi 4s, và **chỉ khi cần** (đang mở tab SSD / bật cảnh báo / màn 5" đang hiện nhiệt SSD / quạt đang theo nhiệt SSD). Cảnh báo nóng ở khay (mặc định tắt, qua Áp dụng). Nhiệt SSD có trong danh sách cảm biến màn 5" và nguồn nhiệt quạt "SSD". Nhật ký ghi lúc bắt đầu/ngừng đọc ổ.
- **Tab RAM (main, chỉ xem)**: thẻ từng thanh (nhiệt, cao nhất phiên), dung lượng (Windows), biểu đồ nhiệt 10 phút, top 5 app ăn RAM, bảng **"Ai đang đọc SMBus"** (màn 5" · Live Telemetry · tab RAM · quạt) + lần đọc gần nhất / thời gian đọc. Ảnh main bên trái zoom vào khe RAM.
- **SMBus chỉ đọc khi cần**: trước đây nhiệt RAM (SPD hub) đọc 10s/lần suốt kể cả khi ẩn khay. Giờ chỉ đọc khi màn 5" ở Thông số có dòng nhiệt RAM, cửa sổ đang mở ở trang chủ/main, đang mở tab RAM, hoặc có quạt theo nhiệt RAM. Các mục dùng chung 1 lần đọc. Nhật ký ghi lúc bắt đầu/ngừng và lý do.
- **Dọn code rác** (~1.350 dòng): bỏ giao diện Tkinter cũ của RogLcdStudio (GpuViewer, VgaDemo, VgaHero, ThumbGrid, build_overview, ảnh board vẽ tay…), hằng/hàm không còn ai gọi, nhánh "Tắt màn" cũ trong LCD, CSS của khung xem trước LCD lớn đã bỏ; build exe loại `tkinter` → nhẹ hơn. Ảnh chụp mọi tab trước/sau giống hệt.
- **Sửa lỗi mất cảm biến CPU/RAM/quạt ngẫu nhiên**: pywebview và LHM cùng nạp .NET song song → `Failed to resolve Python.Runtime.Loader.Initialize`. Giờ nạp .NET 1 lần ở luồng chính trước mọi thứ (`glacis.py`).
- **Nhật ký ra file** `logs/glacis.log` + tự chẩn đoán lúc mở (quyền Admin, PawnIO, NVIDIA, số cảm biến đọc được, service/driver ASUS·Gigabyte·Corsair còn sót).
- **Bộ cài thương mại (Inno Setup)**: cài **offline** (kèm WebView2 Runtime bản đầy đủ + PawnIO), trang **Kiểm tra hệ thống** (Windows 64-bit, Admin, .NET 4.7.2+, WebView2, PawnIO, driver NVIDIA, phần mềm xung đột ASUS/Gigabyte/Corsair/SignalRGB; thiếu điều kiện bắt buộc thì chặn), trong lúc cài hiện **danh sách thành phần + tích xanh** từng bước, trang Hoàn tất có tóm tắt. Giao diện bộ cài tiếng Việt, ảnh bên trái theo phong cách GLACIS. `GLACIS.exe` có thông tin phiên bản/nhà phát hành (`version_info.txt`). Ký số tuỳ chọn (`sign\glacis.pfx` + `GLACIS_PFX_PASS`).
- File mới: `win_guard.py`, `GLACIS_dir.spec`, `GLACIS.iss`, `build_installer.bat`.

# GLACIS v2.3.1 (16/12/2026)

Bản sửa lỗi + dọn code từ v2.3. Giao diện và tính năng giữ nguyên.

## Sửa lỗi
- **Nhiệt RAM/CPU mất khi chạy GLACIS.exe**: `sensor_lhm.py` tìm thư mục `lhm` cạnh exe, nhưng bản onefile giải nén `lhm` vào thư mục tạm (`sys._MEIPASS`). Giờ tìm cả hai chỗ.
- **Nhiệt CPU/RAM bị ghi đè bằng số sai** (`glacis_api.py`): app từng lấy số trên các dòng màn main làm nhiệt độ theo chữ "CPU"/"RAM" trong nhãn → dòng "CPU PWR 53W" bị hiểu là 53 °C. Bỏ hẳn cách đoán này; nhiệt luôn đọc từ cảm biến.
- **Nhiệt cũ được dùng mãi**: cache nhiệt CPU/RAM giờ hết hạn sau 15 giây (`TEMP_CACHE_TTL`). Cảm biến lỗi lâu hơn thì quạt về mức an toàn, LED theo nhiệt dừng đổi màu thay vì dùng số cũ.
- Thoát app giờ đóng LHM (PawnIO) sau khi đã trả quạt về BIOS.
- `requirements.txt` thêm `psutil` (nguồn cảm biến "Cơ bản") và `numpy` (chuyển ảnh màn VGA nhanh hơn).

## Dọn code
- Bỏ ~2.550 dòng giao diện Tkinter cũ không còn dùng và đã hỏng (gọi tới 6 file không còn tồn tại):
  `rog_lcd.run_gui`, `gpu_tabs.build_gpu_tabs` / `GpuTabsApi`. `rog_lcd.py` chỉ còn dùng cho lệnh dòng lệnh.
- Bỏ lệnh thử nghiệm `--aura-test`, `--aura-test2`. Giữ `--aura-info` và `--aura-test3` (chẩn đoán khi cắm thêm thiết bị ARGB).
- Bỏ import / biến không dùng.

## Đóng gói
- `GLACIS.spec` là cấu hình đóng gói **duy nhất**; `build_exe.bat` chỉ gọi file này.
- Chỉ đóng gói phần LHM mà app cần: bỏ LibreHardwareMonitor.exe (GUI), OxyPlot, Aga.Controls, TaskScheduler, file `.pdb`/`.xml`, thư mục bản dịch. Thư mục `lhm` nguồn vẫn đủ (vẫn mở được LibreHardwareMonitor.exe để kiểm tra).
- Tắt nén UPX (hay bị antivirus báo nhầm, mở app chậm hơn).

## Lưu ý còn lại
- Nếu app bị tắt ngang (crash / kill), quạt giữ tốc độ cuối tới khi khởi động lại máy.
- Không mở LibreHardwareMonitor.exe cùng lúc với GLACIS (tranh đọc RAM qua SMBus).
