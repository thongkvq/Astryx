# Chuyển Astryx từ Python sang Rust

Chủ app quyết định ngày 24/12/2026. Giao diện giữ nguyên toàn bộ. Bản gốc: commit `3de76bf` cộng thay đổi 1.2.3.

## Mốc so sánh (bản 1.2.3 đang chạy trên máy thật)
- CPU 6,7 % của một luồng (máy có 32 luồng), RAM riêng 38 MB, thư mục cài 126,8 MB. WebView2 thêm khoảng 98 MB, không đổi khi sang Rust.
- Vẽ một khung TURZX: 17,6 ms.

## Luật
- Mã Python là đặc tả, kể cả chỗ kỳ lạ. Muốn khác thì nêu trong báo cáo, không tự đổi.
- `web/` và mọi file `.py` ở thư mục gốc: chỉ đọc. Không chép `web/` thành bản thứ hai.
- App Python vẫn là app đang dùng. Hai app không được cùng điều khiển thiết bị.
- Bản Rust không ghi gì ra phần cứng (LED, quạt, bơm, màn hình, Aqua Computer) cho tới khi chủ app đồng ý từng bước.
- Repo công khai: dữ liệu ghi mẫu phải là dữ liệu giả. Dữ liệu thật chỉ để ở `parity/private/` (git bỏ qua).
- Không thêm crate ngoài `rust/vendor`. Thiếu crate thì hỏi, đừng tự viết thay hay tải.

## Cấu trúc
- `rust/core` (`astryx-core`): logic thuần, không gọi Windows, test được trên Linux.
- `rust/app` (`astryx`): cửa sổ, HTTP, cầu nối JS. Phần Windows nằm sau `cfg(windows)`.
- `rust/cargo.sh`: gọi cargo trên mọi worker, ví dụ `sh rust/cargo.sh test -p astryx-core`.
- `parity/`: script ghi hành vi bản Python và file mẫu.
- Cảm biến và quạt (LibreHardwareMonitor) cùng SMBus RAM (RAMSPDToolkit) là thư viện .NET, không có bản Rust: dùng một tiến trình phụ C# nhỏ, nói chuyện bằng JSON từng dòng qua stdin/stdout.

## Định dạng file mẫu `parity/<tên>.jsonl`
Mỗi dòng `{"fn": "...", "args": [...], "out": ...}` hoặc `{"fn": "...", "args": [...], "err": "TênLỗi"}`.
- `{"$f": "nan" | "inf" | "-inf" | "-0.0"}` cho số thực đặc biệt, `{"$b": "<hex>"}` cho bytes.
- Hàm sửa tham số tại chỗ: thêm `"args_after"`.
- So sánh chặt: số nguyên khác số thực (`1` khác `1.0`), số thực bằng nhau từng bit, thứ tự khoá trong dict phải giống.
- Script ghi nhận `--seed N --out <file>`, cùng seed cho ra cùng file từng byte (đóng băng giờ, múi giờ, random). Seed mặc định 1.
- Test Rust đọc file mặc định, hoặc file trong biến môi trường `ASTRYX_PARITY_<TÊN>` khi có. Người duyệt sẽ chạy với seed khác.

## Các đợt
1. Logic thuần (LED, quạt, nước, Aqua, gói TURZX, quota) và vỏ app hiện đúng giao diện cũ bằng dữ liệu giả.
2. Cấu hình, `AstryxJsApi`, sysinfo, FPS, lịch sử; tiến trình phụ C# cho cảm biến (chỉ đọc).
3. Bộ vẽ TURZX (so từng ảnh với bản Python, chấp nhận sai khác nhỏ ở khử răng cưa chữ) và ảnh xem trước.
4. Ghi thiết bị: LED main, LED RAM, màn 5", màn TURZX, quạt, Aqua. Thử từng cái khi chủ app đồng ý.
5. Khay hệ thống, tự chạy, OTA, bộ cài. Đo lại với mốc ở trên, chạy song song rồi mới thay.

**2026-12-25 15:40:** code đợt 5 xong, task 55–58 đã duyệt. Windows: 62/62 file test đạt (413 ca). Lỗi chỉ lộ trên Windows đã sửa: bản sao socket mất chế độ nonblocking làm `release()` treo khi thoát (`single.rs`). Bản thử ở `%USERPROFILE%\Astryx-Rust-Test` (`7-Quat-bom.cmd` = quạt/bơm, `8-Tat-ca.cmd` = mọi thiết bị). Tự kiểm không thiết bị: đóng xuống khay, mở lần hai hiện lại, `--quit` thoát 2,4 s. User đang thử từng phần; còn lại: đo CPU/RAM so với mốc, chạy ISCC tạo bộ cài, cài đè 1.2.3 (phải hỏi).
