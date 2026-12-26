# AstryxSensors: giao thức giữa app Rust và tiến trình phụ C# (phiên bản 1)

Tài liệu này là hợp đồng giữa `AstryxSensors.exe` (`rust/helper/AstryxSensors.cs`)
và `astryx::sensors::SensorClient` (`rust/app/src/sensors/`). Bản gốc để đối chiếu là
`sensor_lhm.py` (và `fan_mb.py`/`ene_dram.py` cho các lệnh ghi). Mặc định tiến trình
phụ **chỉ đọc** cảm biến; các lệnh ghi quạt và LED RAM chỉ được phép khi khởi động kèm
`--allow-write ...`. Không có lệnh SMBus tuỳ ý và không thay đổi hành vi đọc.

## 1. Tiến trình

- Chương trình console `AstryxSensors.exe` (C# 5, .NET Framework 4.8, x64), dùng
  `LibreHardwareMonitorLib.dll` và `RAMSPDToolkit-NDD.dll` trong thư mục `lhm`.
- Tham số: `--lhm <thư mục>` chỉ thư mục chứa DLL. Không có `--lhm` thì thử
  `<thư mục exe>/lhm` rồi `<thư mục hiện tại>/lhm`.
- Quyền ghi mặc định **tắt hết**. `--allow-write fan` cho phép lệnh ghi quạt,
  `--allow-write ram-led` cho phép lệnh LED RAM; lặp lại được; dạng
  `--allow-write=fan` / `--allow-write=ram-led` cũng được. `--allow-write` trần
  (không có giá trị, hoặc tham số kế tiếp bắt đầu bằng `--`) = cho phép cả hai.
  Giá trị lạ bị bỏ qua (vẫn từ chối). Rust truyền lại đúng các cờ này ở mỗi lần
  khởi động lại tiến trình phụ.
- DLL được nạp qua `AssemblyResolve` theo tên file (`<Tên>.dll`), bỏ qua số phiên bản.
  Mọi mã đụng tới kiểu của LHM nằm trong lớp riêng, chỉ chạy sau khi đã gắn
  `AssemblyResolve`. `RAMSPDToolkit-NDD.dll` được nạp theo đường dẫn
  `<lhm>/RAMSPDToolkit-NDD.dll` khi lệnh ENE cần; helper dùng reflection nên không
  phụ thuộc kiểu biên dịch của assembly này.
- UTF-8 **không BOM**. stdin: mỗi dòng một lệnh JSON. stdout: mỗi dòng một JSON.
  Nhật ký và chuỗi chẩn đoán ra stderr. stdout không có gì ngoài JSON.
- Đóng stdin (EOF) hoặc lệnh `quit`: dừng vòng đọc, trả các kênh quạt đã `SetSoftware`
  (tập `touched`) về BIOS bằng `SetDefault()` nếu có, rồi đóng LHM và thoát mã 0. Tiến
  trình cha chết làm stdin đóng, nên cũng thoát theo cùng quy trình dọn dẹp. Lỗi ở một
  lệnh (tham số, thiếu quyền, phần cứng) chỉ trả `ok:false` cho lệnh đó; tiến trình vẫn
  chạy, trừ `quit`.
- Thiếu DLL, thiếu quyền Administrator hoặc LHM lỗi khi mở: phát một sự kiện `ready`
  với `ok:false` và `error`, rồi vẫn nghe lệnh (`snapshot`, `quit`...) cho tới khi
  stdin đóng hoặc `quit`. Không tự thử lại LHM.
- Nhịp như `sensor_lhm.LhmReader`:
  - CPU đọc mỗi `cpu_interval` giây (mặc định 1,0; nhỏ nhất 0,5).
  - RAM đọc mỗi `ram_interval` giây (mặc định 10,0; nhỏ nhất 2,0), chỉ khi
    `ram_enabled` (mặc định bật). Nhiệt từng thanh RAM (SMBus/SPD) chỉ đọc khi
    `ram_active` bật (mặc định **tắt**). Bật `ram_active` từ tắt sang bật thì đọc RAM
    ngay, không chờ hết chu kỳ.
  - Ổ đĩa tắt mặc định (`storage_interval = 0`). Bật: đọc mỗi
    `max(2,0; storage_interval)` giây (bản gốc dùng 4,0 giây). Tắt: sau hơn 15 giây
    kể từ lần đọc cuối, xoá mọi khoá `SSD / ...` trong `values`, danh sách ổ rỗng và
    `storage.age` thành `null`.
  - `storage_once`: đọc ổ đĩa một lần ngay bất kể `storage_interval`.
  - Vòng lặp kiểm mỗi 250 ms như bản gốc.
- Kênh quạt SuperIO trong `state` vẫn chỉ đọc: tên, vòng/phút, phần trăm hiện tại;
  không đọc/ghi chế độ điều khiển ở đường đọc. Lệnh ghi quạt mới (mục 9) mới gọi
  `SetSoftware`/`SetDefault`, và chỉ khi có `--allow-write fan`.

## 2. Dòng lệnh (stdin)

Mọi lệnh là một đối tượng JSON. Có thể có `"id"` (số nguyên hoặc chuỗi) để ghép câu
trả lời; thiếu `id` thì câu trả lời có `"id": null`. Câu trả lời luôn là một dòng:
`{"id": <id|null>, "ok": <bool>, ...}`; lỗi kèm `"error": "<tiếng Việt>"`.

| `cmd` | trường | tác dụng |
|---|---|---|
| `ping` | | trả `proto` |
| `set` | `ram_active` (bool), `ram_enabled` (bool), `storage_interval` (số giây), `cpu_interval` (số giây), `ram_interval` (số giây). Mọi trường đều tuỳ chọn. | đổi cấu hình; giá trị ngoài khoảng bị kẹp như mục 1 |
| `storage_once` | `timeout` (số giây, mặc định 3,0; kẹp 0..30) | đặt yêu cầu đọc ổ đĩa ngay, chờ tới khi có lần đọc mới hoặc quá hạn |
| `reprobe` | | quét lại SuperIO trên `Computer` chung, kể cả tắt/bật lại `IsMotherboardEnabled` như bản gốc; phát `state` mới |
| `snapshot` | | trả toàn bộ ảnh chụp hiện tại |
| `fan_open` | `reprobe` (bool, mặc định `false`) | mở/làm mới bảng quạt SuperIO; trả `name`, `count`; không ghi (mục 9) |
| `fan_list` | | trả `open`, `channels`; không ghi (mục 9) |
| `fan_set_pwm` | `idx` (số nguyên), `pct` (số hữu hạn) | **cần `--allow-write fan`**; kẹp `pct` 0..100; trả `written` (mục 9) |
| `fan_bios` | `idx` (số nguyên) | **cần `--allow-write fan`**; gọi `SetDefault()`; trả `written` (mục 9) |
| `fan_restore` | `only_touched` (bool, mặc định `false`) | **cần `--allow-write fan`**; trả `restored` (mục 9) |
| `ene_detect` | | **cần `--allow-write ram-led`**; dò LED RAM ENE trên `0x70..0x77`; trả `devices` (mục 10) |
| `ene_read` | `bus_port`, `addr`, `regs` | **cần `--allow-write ram-led`**; trả `values`; chỉ `0x71/0x73` + thiết bị đã xác minh (mục 10) |
| `ene_write` | `bus_port`, `addr`, `writes` | **cần `--allow-write ram-led`**; trả `count`; chỉ `0x71/0x73` + đã xác minh; chặn `0x80A0=0xAA` (mục 10) |
| `quit` | | trả lời, trả kênh quạt đã touched về BIOS nếu có, rồi đóng LHM và thoát |

Ví dụ:

```json
{"id":1,"cmd":"ping"}
{"id":2,"cmd":"set","ram_active":true,"storage_interval":4.0}
{"id":3,"cmd":"storage_once","timeout":3.0}
{"id":4,"cmd":"snapshot"}
{"id":5,"cmd":"quit"}
```

Trả lời:

```json
{"id":1,"ok":true,"proto":1}
{"id":2,"ok":true,"ram_active":true,"ram_enabled":true,"storage_interval":4.0,"cpu_interval":1.0,"ram_interval":10.0,"storage_on":true}
{"id":3,"ok":true,"done":true}
{"id":4,"ok":true,"state":{}}
```

- `set` trả các giá trị **sau khi kẹp** (`ram_active`, `ram_enabled`,
  `storage_interval`, `cpu_interval`, `ram_interval`, `storage_on`). Khi chưa mở được
  LHM, `set` vẫn trả `ok:true` với giá trị đã lưu để dùng lại; `storage_once` trả
  `{"ok":true,"done":false}`; `reprobe` trả `{"ok":false,"error":"..."}`.
- Lệnh không biết: `{"id":..., "ok":false, "error":"Lệnh không hỗ trợ: <tên>"}`.
- Dòng không phải JSON hợp lệ: `{"id":null,"ok":false,"error":"JSON không hợp lệ"}`.
  Dòng trống bị bỏ qua, không trả lời.
- `quit` trả `{"id":..., "ok":true}` trước khi thoát.
- Thiếu quyền ghi: lệnh quạt trả
  `{"id":...,"ok":false,"error":"Chưa được phép ghi quạt (thiếu --allow-write fan)."}`;
  lệnh LED RAM trả
  `{"id":...,"ok":false,"error":"Chưa được phép ghi LED RAM (thiếu --allow-write ram-led)."}`.
  Không có giao dịch phần cứng nào được thực hiện.
- Lỗi tham số/phần cứng của một lệnh chỉ trả `ok:false` cho lệnh đó, tiến trình vẫn
  tiếp tục phục vụ lệnh sau (trừ `quit`).

`ping` trả thêm `"proto": 1`; trường này chỉ có trong câu trả lời `ping`.

## 3. Sự kiện (stdout, không có `id`/`ok`)

### 3.1. `ready`

Phát một lần sau khi thử mở LHM (thành công hay không):

```json
{"event":"ready","ok":true,"cpus":1,"mems":1,"superio":true}
{"event":"ready","ok":false,"error":"Cần chạy app bằng quyền Administrator để đọc/điều khiển cảm biến phần cứng."}
```

- `cpus`: số hardware `HardwareType.Cpu`; `mems`: số hardware `HardwareType.Memory`;
  `superio`: có tìm thấy hardware con SuperIO có cảm biến quạt/điều khiển hay không.
- `ok:false` chỉ có `error`. Sau đó vẫn phục vụ lệnh như mục 2.

### 3.2. `state`

```json
{"event":"state","state":{ ... }}
```

Phát: ngay sau `ready` (trạng thái ban đầu, chưa đọc gì), sau mỗi lần đọc CPU, RAM,
ổ đĩa thành công, sau khi xoá số liệu SSD quá 15 giây, sau `reprobe`, và sau mỗi lần
`storage_once` có đọc ổ đĩa. Ngoài ra, nếu một lần đọc lỗi làm chuỗi `error` đổi thì
helper cũng phát thêm `state` (các bộ đếm `seq` có thể không đổi). `state` là ảnh
chụp **đầy đủ** hiện tại, thay thế ảnh chụp trước; không có sự kiện chỉ cập nhật một
phần.

| trường | kiểu | ý nghĩa |
|---|---|---|
| `ready` | bool | LHM đã mở và vòng đọc đang chạy |
| `error` | chuỗi hoặc null | lỗi gần nhất (mở LHM hoặc lần đọc); `null` khi hết lỗi... xem ghi chú |
| `values` | đối tượng | bản đồ đầy đủ khoá -> `[giá trị, đơn vị]` (mục 4) |
| `ram` | đối tượng | `ago`, `ms`, `interval`, `active` (mục 5) |
| `storage` | đối tượng | `drives`, `age`, `read_ms`, `on` (mục 6) |
| `superio` | đối tượng | `mb`, `channels` (mục 7) |
| `seq` | đối tượng | `cpu`, `ram`, `storage`: bộ đếm tăng dần trong một tiến trình (mục 8) |

Ghi chú `error`: giống bản gốc, lỗi được giữ lại tới khi mở LHM thành công lần sau
(hoặc khởi động lại tiến trình); một lần đọc thành công không xoá `error`.

### 3.3. Câu trả lời

Mọi câu trả lời lệnh (có `id`, có `ok`) cũng đi trên stdout, mỗi dòng một JSON.
Client bỏ qua chúng trừ khi cần đọc `error`.

Ví dụ đầy đủ một dòng `state`:

```json
{"event":"state","state":{"ready":true,"error":null,"values":{"CPU / Package Power":[95.5,"W"],"CPU / Clock":[4200.0,"MHz"],"CPU / Clock Max":[4300.0,"MHz"],"CPU / Core (Tctl/Tdie)":[62.5,"°C"],"CPU / Load":[17.0,"%"],"RAM / Load":[33.0,"%"],"RAM / DIMM 0":[41.25,"°C"],"SSD / NVMe 1":[45.0,"°C"]},"ram":{"ago":0.5,"ms":12.5,"interval":10.0,"active":true},"storage":{"drives":[{"id":"/nvme/0","name":"NVMe 1","idx":0,"kind":"NVMe","temp":45.0,"health":99.0,"spare":100.0,"used_pct":10.0,"written_gb":1.5,"read_gb":2.5,"r_bps":0.0,"w_bps":0.0,"activity":1.0}],"age":0.0,"read_ms":5.5,"on":true},"superio":{"mb":"ASUS ROG Crosshair X870E Glacial","channels":[{"idx":0,"name":"CPU Fan","rpm":900.0,"pct":40.0}]},"seq":{"cpu":1,"ram":1,"storage":1}}}
```

## 4. `values`: tên khoá, giá trị, đơn vị

Giá trị là mảng 2 phần tử `[số, "đơn vị"]`. Nếu số không hữu hạn (NaN/Infinity), ghi
`[null, "đơn vị"]`; client bỏ qua mục có giá trị `null`. Không có giá trị nào khác
kiểu số. Thứ tự khoá không quan trọng.

Quy tắc tạo khoá giống `sensor_lhm.py`:

- CPU (mọi hardware con của hardware `Cpu`, đệ quy, gọi `Update()`):
  - `SensorType.Temperature`: `CPU / <tên cảm biến>` → `"°C"`.
  - `Power` tên đúng `Package`: `CPU / Package Power` → `"W"`.
  - `Load` tên đúng `CPU Total`: `CPU / Load` → `"%"`.
  - `Clock`: tên có `"Average"` và không có `"Effective"` → `avg`; tên bắt đầu
    `Core #` và giá trị > 100 → thêm vào `cores`.
    Khi `cores` khác rỗng hoặc `avg` khác 0/không null: `CPU / Clock` = `avg` nếu
    `avg` có và khác 0 (`bool(avg)` của Python), ngược lại trung bình `cores` → `"MHz"`.
    Nếu `cores` khác rỗng: `CPU / Clock Max` = max của `cores` → `"MHz"`.
  - Các loại cảm biến khác bỏ qua.
- RAM (hardware `Memory`, đệ quy):
  - `_is_dimm(hw)`: `"dimm"` trong `Identifier` viết thường, **hoặc** tên không bắt
    đầu bằng `Total`/`Virtual`/`Generic`. Không phải DIMM thì bỏ qua khi `smbus=false`
    (không gọi `Update()`).
  - `Temperature` có `Index == 0`: `RAM / <tên hardware>` → `"°C"`.
  - `Load` tên có `"Memory"` và tên hardware bắt đầu `Total`: `RAM / Load` → `"%"`.
  - Mỗi lần đọc RAM, **xoá hết** khoá `RAM / ...` cũ rồi thay bằng kết quả lần này.
- Ổ đĩa (hardware `Storage`, trước đó bật `IsStorageEnabled = true`):
  - `Temperature`: lấy cảm biến cuối cùng có tên `Temperature` hoặc
    `Composite Temperature`; nếu chưa có temp thì lấy cảm biến đầu tiên; sau đó cảm
    biến không phải hai tên trên chỉ điền khi temp còn `null`.
  - `Level`: `Percentage Used` → health = max(0, 100 - v); `Remaining Life` →
    health = v; `Available Spare` → spare = v.
  - `Load`: `Used Space` → used_pct; `Total Activity` → activity.
  - `Data`: `Data Written`/`Total Bytes Written`/`Host Writes` → written_gb;
    `Data Read`/`Total Bytes Read`/`Host Reads` → read_gb.
  - `Throughput`: `Read Rate` → r_bps; `Write Rate` → w_bps.
  - Bản ghi ổ đĩa lưu cảm biến gốc; khi ghi `values`, mỗi ổ có `temp` khác null
    thành khoá `SSD / <tên ổ>` → `"°C"`. Mỗi lần đọc ổ đĩa, xoá hết khoá `SSD / ...`
    cũ rồi thay bằng kết quả lần này.
- Tên khoá lấy đúng `str(Name)` của .NET, không đổi dấu.

## 5. `ram`

```json
{"ago": 0.5, "ms": 12.5, "interval": 10.0, "active": true}
```

- `ago`: giây kể từ lần đọc RAM có chạm SMBus/DIMM gần nhất tại lúc phát `state`;
  `null` nếu chưa từng đọc có chạm DIMM. Đây là `time.monotonic() - ram_ts` của bản gốc.
- `ms`: thời gian lần đọc RAM gần nhất (mili giây), làm tròn 1 chữ số thập phân; 0.0
  nếu chưa đọc.
- `interval`: `ram_interval` hiện tại (giây).
- `active`: `ram_active` hiện tại.

Lịch sử và mức lớn nhất của từng thanh RAM (60 mẫu) do **client Rust** giữ, dựa trên
`seq.ram` và các khoá `RAM / ...` đơn vị `"°C"` trong `values` (xem mục 8).

## 6. `storage`

```json
{
  "drives": [
    {"id": "/nvme/0", "name": "NVMe 1", "idx": 0, "kind": "NVMe",
     "temp": 45.0, "health": 99.0, "spare": 100.0, "used_pct": 10.0,
     "written_gb": 1.5, "read_gb": 2.5, "r_bps": 0.0, "w_bps": 0.0, "activity": 1.0}
  ],
  "age": 0.0,
  "read_ms": 5.5,
  "on": true
}
```

- `drives`: danh sách ổ của lần đọc gần nhất (thứ tự `Computer.Hardware`), rỗng nếu
  chưa đọc hoặc đã tắt quá 15 giây. `id` = `Identifier.ToString()`, `name` =
  `Name`, `idx` = thứ tự trong danh sách ổ, `kind` = `"NVMe"` nếu `Identifier` viết
  thường có `"nvme"`, còn lại `"SATA"`. Các trường số khác là `null` nếu cảm biến
  không có.
- `age`: giây kể từ lần đọc ổ đĩa gần nhất (`null` nếu chưa đọc).
- `read_ms`: thời gian lần đọc gần nhất (ms), làm tròn 1 chữ số.
- `on`: `storage_interval > 0`.

Lịch sử (150 mẫu, cặp thời điểm/nhiệt độ) và mức lớn nhất của từng ổ do **client
Rust** giữ, dựa trên `seq.storage` và `temp` của từng phần tử `drives`.

## 7. `superio`

```json
{"mb": "ASUS ROG Crosshair X870E Glacial", "channels": [{"idx": 0, "name": "CPU Fan", "rpm": 900.0, "pct": 40.0}]}
```

- `mb`: tên hardware `Motherboard` gần nhất tìm được (hoặc `null`).
- SuperIO: hardware con đầu tiên của mainboard có ít nhất một cảm biến `Fan` hoặc
  `Control` (gọi `Update()` trên từng sub-hardware như bản gốc).
- `channels`: gộp cảm biến `Fan` và `Control` theo `Index`, sắp xếp tăng dần.
  - `name`: tên cảm biến `Control` nếu có, không thì tên cảm biến `Fan`, không thì
    `"Fan #<idx+1>"`.
  - `rpm`: giá trị cảm biến `Fan` (0.0 nếu không có/không có giá trị).
  - `pct`: giá trị cảm biến `Control` (0.0 nếu không có/không có giá trị).
  - Không có trường chế độ điều khiển; đường đọc không gọi bất cứ hàm ghi nào. Lệnh
    quạt (mục 9) mới gọi `SetSoftware`/`SetDefault` và chỉ khi có `--allow-write fan`.
- `superio` trong `state` là ảnh của lần đọc cuối (sau `reprobe` hoặc mỗi lần phát
  `state`). `reprobe` cũng trả ngay `superio` mới trong câu trả lời.

## 8. `seq`: lịch sử phía Rust

```json
{"cpu": 3, "ram": 1, "storage": 2}
```

- Bộ đếm bắt đầu 0, mỗi lần đọc thành công tăng 1. Khởi động lại tiến trình phụ thì
  bộ đếm về 0.
- `ram` chỉ tăng khi lần đọc RAM thực sự chạm DIMM/SMBus (`touched` của bản gốc).
  Client chỉ ghi lịch sử RAM khi `seq.ram` đổi: lấy mọi khoá `RAM / ...` đơn vị `"°C"`
  trong `values` lúc đó, thêm `round(v, 1)` vào hàng đợi (tối đa 60) và cập nhật
  `max` bằng `v` thô.
- `storage` tăng mỗi lần đọc ổ đĩa. Client ghi lịch sử ổ đĩa khi `seq.storage` đổi:
  với mỗi ổ có `temp != null`, thêm `(thời điểm nhận, temp)` vào hàng đợi (tối đa
  150) và cập nhật `max` bằng `temp` thô; khi trả về thì làm tròn mỗi nhiệt độ 1 chữ
  số (`round(x, 1)` kiểu Python).
- `cpu` chỉ để theo dõi/ghi nhật ký; client không dùng để tính lịch sử.

## 9. Lệnh quạt (SuperIO)

Mọi lệnh quạt chạy trong cùng khóa phần cứng của engine LHM (`LhmEngine.sync`) và dùng
SuperIO đã mở bởi tiến trình (không mở `Computer` thứ hai). Bản gốc để đối chiếu là
`fan_mb.py` (`FanController`). Đường đọc cảm biến trong `state` không thay đổi.

- `fan_open` (`reprobe` tuỳ chọn, mặc định `false`): quét lại SuperIO như `fan_mb.py`
  (kể cả tắt/bật `IsMotherboardEnabled` khi cần) rồi làm mới bảng cảm biến `Fan` và
  `Control`. Trả `{"ok":true,"name":"<tên SuperIO>","count":N}` với
  `N = max(số cảm biến Fan, số cảm biến Control có IControl)`. Lỗi nếu LHM chưa mở
  hoặc không tìm thấy SuperIO. Lệnh này **không ghi** gì xuống phần cứng.
- `fan_list`: trả `{"ok":true,"open":bool,"channels":[...]}`. Khi chưa `fan_open`:
  `open:false`, `channels:[]`. Mỗi kênh:
  `{"id":"<idx>","idx":int,"hw_name":"...","rpm":số,"pwm":số,"ctrl_mode":"...","has_ctrl":bool}`.
  `channels` gộp cảm biến `Fan` và `Control` theo `Index`, sắp xếp tăng dần; `rpm`/`pwm`
  là 0.0 nếu không có cảm biến/không có giá trị; `ctrl_mode` là tên `ControlMode` nếu có
  `IControl`, còn lại `""`; `hw_name` lấy tên cảm biến `Control` trước, rồi `Fan`, rồi
  `Fan #<idx+1>`. `fan_list` không ghi.
- `fan_set_pwm` `{idx:int, pct:số}`: yêu cầu `--allow-write fan`. `idx` phải là số
  nguyên. `pct` bắt buộc, phải là số hữu hạn (thiếu/không phải số/NaN/Inf → `ok:false`,
  không ghi); giá trị được kẹp vào `0..100`. Nếu quạt chưa `fan_open` hoặc kênh không
  có `IControl`: `{"ok":true,"written":false}`. Ngược lại gọi
  `IControl.SetSoftware(float)` và trả `written:true`, đồng thời ghi nhớ kênh vào tập
  `touched`.
- `fan_bios` `{idx:int}`: yêu cầu `--allow-write fan`. Nếu chưa mở/không có `IControl`:
  `written:false`; nếu có: gọi `IControl.SetDefault()` và trả `written:true`, bỏ `idx`
  khỏi tập `touched`.
- `fan_restore` `{only_touched?:bool=false}`: yêu cầu `--allow-write fan`.
  `only_touched:true` chỉ gọi `SetDefault()` cho các kênh trong tập `touched`;
  `false` gọi cho tất cả kênh `Control` đang biết. Lỗi từng kênh bị bỏ qua; trả
  `{"ok":true,"restored":N}` là số kênh `SetDefault()` thành công. Chỉ các kênh trả
  thành công mới bị bỏ khỏi `touched`; kênh lỗi còn lại để lần gọi sau (hoặc lúc
  thoát) thử lại. Chưa mở quạt → `restored:0`.
- Quyền: `fan_open`/`fan_list` không cần cờ. `fan_set_pwm`/`fan_bios`/`fan_restore`
  thiếu cờ trả `ok:false`,
  `error:"Chưa được phép ghi quạt (thiếu --allow-write fan)."` và không chạm phần cứng.
- Tập `touched` nằm trong helper, gồm các `idx` đã gọi `SetSoftware` (đánh dấu trước khi
  ghi để lỗi giữa chừng vẫn được trả về BIOS) và chưa được trả BIOS thành công. Khi
  `quit`, EOF, hoặc bất kỳ đường thoát/lỗi nào khác, helper
  dừng vòng đọc, gọi `SetDefault()` **chỉ cho các kênh `touched`** (không phải tất cả),
  rồi mới đóng LHM. Lúc khởi động không ghi kênh nào. Lỗi khi trả từng kênh bị bỏ qua
  và kênh đó vẫn nằm trong `touched` để thử lại ở lần gọi sau/lúc thoát.

## 10. Lệnh LED RAM ENE (SMBus)

Tất cả lệnh ENE yêu cầu `--allow-write ram-led` (**kể cả `ene_detect`/`ene_read`**, vì
giao dịch thanh ghi phải ghi số thanh ghi trước khi đọc). Chúng chạy dưới khóa
`LhmEngine.sync`, sau khi LHM đã mở, dùng `Computer` chung (bật nhóm Memory nếu đang
tắt, giống `ene_dram.py`). Không có lệnh SMBus thô; không chạm thiết bị ngoài các lệnh
này. Thiếu cờ trả `ok:false`,
`error:"Chưa được phép ghi LED RAM (thiếu --allow-write ram-led)."`.

Giao thức thanh ghi mirror `ene_dram.py`: `REG_INDEX=0x00`, `REG_DATA_RW=0x01`,
`REG_DATA_RD=0x81`, `NAME=0x1000` (16 byte), `CFG_LED_COUNT=0x1C02`,
`REG_DIRECT=0x8020`, `REG_MODE=0x8021`, `REG_SPEED=0x8022`, `REG_DIRECTION=0x8023`,
`REG_APPLY=0x80A0`, `REG_EFFECT_COLORS=0x8160`, `REG_DIRECT_COLORS=0x8100`. Số thanh ghi
được đổi byte (`((reg<<8)&0xFF00) | ((reg>>8)&0xFF)`) và ghi vào `REG_INDEX` bằng
`i2c_smbus_write_word_data(addr, 0x00, word)`; đọc dùng
`i2c_smbus_read_byte_data(addr, 0x81)`; ghi giá trị dùng
`i2c_smbus_write_byte_data(addr, 0x01, value)`. Kết quả trả về âm (hoặc `null` khi đọc)
là lỗi, trả `ok:false` kèm thông báo tiếng Việt; lỗi reflection
(`TargetInvocationException`) được bóc inner để lấy thông báo.

- `ene_detect`: **cần `ram-led`**. Duyệt các SMBus trong
  `RAMSPDToolkit.I2CSMBus.SMBusManager.RegisteredSMBuses` (assembly nạp theo đường dẫn
  `<lhm>/RAMSPDToolkit-NDD.dll`; `bus_port` lấy theo `IsPortIDSet`/`PortID`, nếu không có
  thì dùng chỉ số trong danh sách). Với mỗi bus, probe **chỉ** địa chỉ `0x70..0x77` bằng
  `i2c_smbus_read_byte`; nếu có, đọc 16 thanh ghi tên từ `0x1000` bằng giao thức chỉ số
  (đây là ngoại lệ duy nhất được phép ghi số thanh ghi ở địa chỉ ngoài `0x71/0x73`, và
  chỉ trong lúc dò), rồi đọc `CFG_LED_COUNT`. Chỉ nhận tên bắt đầu `AUDA`/`AUMA`
  (phân biệt hoa thường); số LED kẹp `1..16`. Lỗi ở từng thiết bị/bus bị bỏ qua, không
  làm chết tiến trình. Kết quả:
  `{"ok":true,"devices":[{"bus_port":int,"addr":int,"name":"...","leds":int}]}`.
  Danh sách thiết bị đã xác minh được thay bằng kết quả lần `ene_detect` gần nhất; nếu
  lệnh lỗi trước khi quét xong, danh sách cũ được giữ nguyên.
- `ene_read` `{bus_port:int, addr:int, regs:[int,...]}`: **cần `ram-led`**. `addr` chỉ
  được là `0x71` hoặc `0x73`, và phải trùng một thiết bị đã xác minh bởi `ene_detect`
  gần nhất của chính helper này (cùng `bus_port`). `regs` dài `1..256`, mỗi số nguyên
  `0..65535`. Trả `{"ok":true,"values":[int,...]}` cùng thứ tự/độ dài, mỗi byte
  `0..255`. Ghi số thanh ghi chỉ tới `0x71/0x73` và chỉ cho thiết bị đã xác minh.
- `ene_write` `{bus_port:int, addr:int, writes:[[reg,value],...]}`: **cần `ram-led`**.
  Cùng điều kiện `addr`/thiết bị đã xác minh; `writes` dài `1..1024`, mỗi `[reg,value]`
  với `reg` nguyên `0..65535`, `value` nguyên `0..255`. **Từ chối** cặp
  `reg == 0x80A0 && value == 0xAA` (lệnh ghi flash). Toàn bộ danh sách được kiểm tra
  trước khi ghi cặp đầu tiên. Thực hiện tuần tự trong một lệnh; lỗi giữa chừng trả
  `ok:false` (các ghi trước đó có thể đã xảy ra), thành công trả
  `{"ok":true,"count":N}` (`N` = số cặp đã ghi).
- Không hỗ trợ đọc/ghi thanh ghi tuỳ ý tới thiết bị khác, không ghi vào `0x70/0x72/...`
  ngoài bước dò tên, và không tự khôi phục LED RAM khi thoát (client Rust chịu trách
  nhiệm đọc/khôi phục trạng thái LED; helper không ghi gì thêm lúc thoát ngoài việc trả
  kênh quạt `touched` về BIOS).

## 11. Ví dụ một phiên

```text
<< {"id":1,"cmd":"ping"}
>> {"id":1,"ok":true,"proto":1}
>> {"event":"ready","ok":true,"cpus":1,"mems":1,"superio":true}
>> {"event":"state","state":{"ready":true,"error":null,"values":{},"ram":{"ago":null,"ms":0.0,"interval":10.0,"active":false},"storage":{"drives":[],"age":null,"read_ms":0.0,"on":false},"superio":{"mb":"ASUS ROG Crosshair X870E Glacial","channels":[]},"seq":{"cpu":0,"ram":0,"storage":0}}}
<< {"id":2,"cmd":"set","ram_active":true,"storage_interval":4.0}
>> {"id":2,"ok":true,"ram_active":true,"ram_enabled":true,"storage_interval":4.0,"cpu_interval":1.0,"ram_interval":10.0,"storage_on":true}
<< {"id":3,"cmd":"storage_once"}
>> {"id":3,"ok":true,"done":true}
>> {"event":"state","state":{"ready":true,"error":null,"values":{"CPU / Clock":[4200.0,"MHz"]},"ram":{"ago":0.0,"ms":12.5,"interval":10.0,"active":true},"storage":{"drives":[],"age":0.0,"read_ms":5.5,"on":true},"superio":{"mb":"ASUS ROG Crosshair X870E Glacial","channels":[]},"seq":{"cpu":1,"ram":1,"storage":1}}}
<< {"id":4,"cmd":"quit"}
>> {"id":4,"ok":true}
```

## 12. Bảo đảm an toàn đọc/ghi

- Đường đọc cảm biến (CPU/RAM/ổ đĩa, `state`, `ping`, `set`, `snapshot`, `reprobe`,
  `storage_once`, `fan_list`, `fan_open`) **không** ghi trực tiếp xuống phần cứng. Riêng
  `fan_open`/`reprobe` có thể quét lại SuperIO (tắt/bật lại nhóm Motherboard của LHM)
  nhưng không gọi `SetSoftware`/`SetDefault`. Đọc dùng `Computer` +
  `IHardware.Update()` + `ISensor.Value`, và bật `IsStorageEnabled` để đọc ổ đĩa.
- Chỉ các lệnh mới được ghi: `fan_set_pwm`, `fan_bios`, `fan_restore` (quyền fan) và
  `ene_detect`, `ene_read`, `ene_write` (quyền ram-led). Mặc định khởi động là từ chối
  tất cả; thiếu cờ thì lệnh ghi trả `ok:false` và không mở giao dịch phần cứng nào.
- Không gọi hàm điều khiển quạt/LED ngoài `IControl.SetSoftware`/`SetDefault` (chỉ trong
  lệnh quạt được phép) và các giao dịch SMBus thanh ghi của ENE ở mục 10. Không ghi
  `0xAA` vào `0x80A0`; mọi giao dịch phần cứng của quạt/LED RAM nằm trong khóa
  `LhmEngine.sync`.
- Quạt: helper chỉ gọi `SetDefault()` cho các kênh đã `SetSoftware` thành công (tập
  `touched`) khi `quit`/EOF/lỗi thoát, trước khi đóng LHM; không tự trả tất cả kênh trừ
  khi có lệnh `fan_restore` với `only_touched:false`. Khởi động không ghi kênh nào.
- LED RAM: helper không tự ghi/khôi phục khi thoát; mọi ghi LED RAM chỉ đến từ
  `ene_write` (hoặc `ene_detect` ở bước probe tên). Client/API chịu trách nhiệm khôi
  phục trạng thái LED.
- Không mở `Computer` thứ hai; chỉ một `Computer` trong suốt vòng đời tiến trình.

## 13. Phiên bản

Phiên bản giao thức hiện tại: **1** (`ping` trả `"proto": 1`, client kiểm nếu cần).
Mọi thay đổi không tương thích phải tăng số này và sửa cả `SensorClient` lẫn
`PROTOCOL.md`.
