"""
Dieu khien quat & bom tren mainboard (ASUS ROG Crosshair X870E Glacial - Nuvoton NCT6701D)
qua LibreHardwareMonitorLib.dll (dung chung runtime + PawnIO voi sensor_lhm.py).

- Chi bat IsMotherboardEnabled=True -> doc/ghi nhanh, khong tranh chap SMBus/CPU/GPU.
- Ho tro 3 che do moi kenh:
    * "bios"  : mac dinh BIOS Q-Fan (khong ghi PWM; chuyen tu software ve bios -> SetDefault).
    * "fixed" : co dinh % PWM (0..100, co gioi han toi thieu cho kenh bom).
    * "curve" : duong cong theo nhiet do (CPU Package / GPU Temp / RAM / Max CPU-GPU) + hysteresis.
- Tu dong tra ve BIOS khi thoat app (tuy chon restore_on_exit).
"""

import copy
import threading
import time

DEFAULT_POINTS = [[35, 30], [50, 45], [70, 72], [85, 100]]
PUMP_MIN_DEFAULT = 30

# ho so nhanh: (ten hien thi, list diem cong hoac None = BIOS)
PRESETS = [
    ("bios", "BIOS", None),
    ("quiet", "Im lặng", [[35, 25], [55, 35], [75, 55], [88, 85]]),
    ("balanced", "Cân bằng", [[35, 30], [50, 45], [70, 72], [85, 100]]),
    ("perf", "Hiệu năng", [[30, 45], [50, 65], [68, 85], [80, 100]]),
]

SOURCES = [
    ("cpu", "CPU Package"),
    ("gpu", "GPU Temp"),
    ("ram", "RAM"),
    ("max", "Max CPU / GPU"),
    ("ssd", "SSD"),
    ("water", "Nước làm mát (T_Sensor)"),
]


# Vi tri cong quat/bom tren anh goc 637x707 (ROG Crosshair X870E Glacial)
HEADER_SPOTS = [
    {"id": "cpu_fan",  "header": "CPU_FAN",  "title": "Quạt CPU",     "where": "Cạnh trên · giữa", "pos": (456, 22),  "side": "top",    "dx": -118},
    {"id": "cha_fan1", "header": "CHA_FAN1", "title": "Quạt thùng 1", "where": "Cạnh phải · dưới", "pos": (616, 515), "side": "right",  "dx": 0},
    {"id": "cha_fan2", "header": "CHA_FAN2", "title": "Quạt thùng 2", "where": "Cạnh dưới · giữa", "pos": (356, 688), "side": "bottom", "dx": 0},
    {"id": "rad_fan1", "header": "RAD_FAN1", "title": "Quạt két 1",   "where": "Cạnh trên · phải", "pos": (536, 22),  "side": "top",    "dx": 90},
    {"id": "rad_fan2", "header": "RAD_FAN2", "title": "Quạt két 2",   "where": "Cạnh trên · phải", "pos": (536, 22),  "side": "top",    "dx": 90},
    {"id": "w_pump1",  "header": "W_PUMP+1", "title": "Bơm nước 1",   "where": "Cạnh phải · trên", "pos": (616, 218), "side": "right",  "dx": 0},
    {"id": "w_pump2",  "header": "W_PUMP+2", "title": "Bơm nước 2",   "where": "Cạnh phải · trên", "pos": (616, 218), "side": "right",  "dx": 0},
]
SPOT_BY_ID = {s["id"]: s for s in HEADER_SPOTS}


def default_channel(idx):
    sid = HEADER_SPOTS[idx]["id"] if 0 <= idx < len(HEADER_SPOTS) else "cha_fan2"
    return {
        "label": "",
        "spot": sid,
        "mode": "bios",
        "fixed": 50,
        "pump": False,
        "min_pct": PUMP_MIN_DEFAULT,
        "source": "cpu",
        "points": copy.deepcopy(DEFAULT_POINTS),
        "hyst": 3.0,
    }


def _norm_points(pts, min_pct=0):
    """Chuan hoa 4 diem (temp, pct) tang dan theo nhiet do va nam trong gioi han hop le."""
    out = []
    if isinstance(pts, (list, tuple)):
        for it in pts:
            if isinstance(it, (list, tuple)) and len(it) >= 2:
                try:
                    t = max(20, min(98, int(round(float(it[0])))))
                    p = max(int(min_pct), min(100, int(round(float(it[1])))))
                    out.append([t, p])
                except Exception:
                    pass
    if len(out) < 2:
        out = copy.deepcopy(DEFAULT_POINTS)
    out.sort(key=lambda x: x[0])
    # dam bao cac moc nhiet khong trung nhau (cach nhau it nhat 2 do)
    for i in range(1, len(out)):
        if out[i][0] < out[i - 1][0] + 2:
            out[i][0] = min(98, out[i - 1][0] + 2)
    return out


def fill_cfg(cfg, count=7):
    """Dam bao cfg['mb_fan'] du truong hop le."""
    f = cfg.setdefault("mb_fan", {})
    f.setdefault("sel", "0")
    f.setdefault("hide_zero", True)
    f.setdefault("restore_on_exit", True)
    f.setdefault("preset", "")
    chs = f.setdefault("channels", {})
    n = max(count, len(chs), 7)
    for i in range(n):
        k = str(i)
        c = chs.setdefault(k, default_channel(i))
        d = default_channel(i)
        for dk, dv in d.items():
            c.setdefault(dk, copy.deepcopy(dv))
        if c.get("spot") not in SPOT_BY_ID:
            c["spot"] = d["spot"]
        if c["mode"] not in ("bios", "fixed", "curve"):
            c["mode"] = "bios"
        if c["source"] not in ("cpu", "gpu", "ram", "max", "ssd", "water"):
            c["source"] = "cpu"
        c["pump"] = bool(c.get("pump", False))
        c["min_pct"] = max(10, min(60, int(c.get("min_pct", PUMP_MIN_DEFAULT))))
        floor = c["min_pct"] if c["pump"] else 0
        c["fixed"] = max(floor, min(100, int(round(float(c.get("fixed", 50))))))
        c["hyst"] = max(1.0, min(10.0, float(c.get("hyst", 3.0))))
        c["points"] = _norm_points(c.get("points"), floor)
    if str(f["sel"]) not in chs:
        f["sel"] = "0"
    return f


def channel_name(cid, ch_cfg):
    lbl = (ch_cfg.get("label") or "").strip()
    if lbl:
        return lbl
    try:
        return f"Fan #{int(cid) + 1}"
    except Exception:
        return str(cid)


def eval_curve(points, temp, pump_floor=0):
    """Noi suy tuyen tinh % PWM theo nhiet do tu danh sach diem [[t, p], ...]."""
    pts = _norm_points(points, pump_floor)
    if temp is None:
        return max(pump_floor, 50)
    t = float(temp)
    if t <= pts[0][0]:
        val = float(pts[0][1])
    elif t >= pts[-1][0]:
        val = float(pts[-1][1])
    else:
        val = float(pts[-1][1])
        for (t0, p0), (t1, p1) in zip(pts, pts[1:]):
            if t <= t1:
                k = (t - t0) / max(0.1, float(t1 - t0))
                val = p0 + k * (p1 - p0)
                break
    return max(int(pump_floor), min(100, int(round(val))))


def pick_temp(source, temps):
    """Lay gia tri nhiet do theo source ('cpu'|'gpu'|'ram'|'max'|'ssd'|'water') tu dict temps."""
    if not temps:
        return None
    if source == "max":
        vals = [temps.get("cpu"), temps.get("gpu")]
        vals = [float(v) for v in vals if v is not None]
        return max(vals) if vals else None
    v = temps.get(source)
    return float(v) if v is not None else None


def active_controlled(fcfg):
    """True neu co it nhat 1 kenh khong o che do BIOS."""
    return any(c.get("mode") in ("fixed", "curve") for c in fcfg.get("channels", {}).values())


class FanController:
    """Doc RPM/PWM va dieu khien SuperIO tren mainboard qua 1 Computer LHM dung chung."""

    def __init__(self, log=print):
        self.log = log
        self._lock = threading.Lock()
        self._hw_lock = None
        self._sio = None
        self.chip_name = ""
        self._fans = {}      # idx -> Sensor (Fan RPM)
        self._ctrls = {}     # idx -> Sensor (Control PWM)
        self._touched = set()
        self.error = None

    @property
    def is_open(self):
        return self._sio is not None

    def open(self, reprobe=False):
        with self._lock:
            try:
                import sensor_lhm
                _mb, sio, SensorType, hw_lock = sensor_lhm.get_motherboard(log=self.log, reprobe=reprobe)
                if sio is None:
                    self._sio = None
                    self.error = "Không tìm thấy bộ điều khiển quạt trên mainboard."
                    raise RuntimeError(self.error)
                self._hw_lock = hw_lock
                self._sio = sio
                self.chip_name = str(sio.Name or "SuperIO")
                with hw_lock:
                    sio.Update()
                    self._fans = {}
                    self._ctrls = {}
                    for s in sio.Sensors:
                        if s.SensorType == SensorType.Fan:
                            self._fans[int(s.Index)] = s
                        elif s.SensorType == SensorType.Control and s.Control is not None:
                            self._ctrls[int(s.Index)] = s
                self.error = None
                return self.chip_name, max(len(self._fans), len(self._ctrls))
            except Exception as e:
                self.error = str(e)
                raise

    def snapshot(self):
        """Cap nhat SuperIO va tra ve danh sach trang thai cac kenh."""
        with self._lock:
            if self._sio is None or self._hw_lock is None:
                return []
            with self._hw_lock:
                self._sio.Update()
                out = []
                for idx in sorted(set(self._fans.keys()) | set(self._ctrls.keys())):
                    fs = self._fans.get(idx)
                    cs = self._ctrls.get(idx)
                    rpm = float(fs.Value) if (fs is not None and fs.Value is not None) else 0.0
                    pwm = float(cs.Value) if (cs is not None and cs.Value is not None) else 0.0
                    cmode = str(cs.Control.ControlMode) if (cs is not None and cs.Control is not None) else ""
                    name = str((cs or fs).Name) if (cs or fs) else f"Fan #{idx + 1}"
                    out.append({
                        "id": str(idx),
                        "idx": idx,
                        "hw_name": name,
                        "rpm": rpm,
                        "pwm": pwm,
                        "ctrl_mode": cmode,
                        "has_ctrl": cs is not None and cs.Control is not None,
                    })
                return out

    def set_pwm(self, idx, pct):
        idx = int(idx)
        val = max(0.0, min(100.0, float(pct)))
        with self._lock:
            cs = self._ctrls.get(idx)
            if cs is None or cs.Control is None or self._hw_lock is None:
                return False
            with self._hw_lock:
                cs.Control.SetSoftware(val)
            self._touched.add(idx)
            return True

    def set_bios(self, idx):
        idx = int(idx)
        with self._lock:
            cs = self._ctrls.get(idx)
            if cs is None or cs.Control is None or self._hw_lock is None:
                return False
            with self._hw_lock:
                cs.Control.SetDefault()
            self._touched.discard(idx)
            return True

    def restore_all_bios(self, only_touched=False):
        with self._lock:
            if self._hw_lock is None:
                return
            targets = list(self._touched) if only_touched else list(self._ctrls.keys())
            with self._hw_lock:
                for idx in targets:
                    cs = self._ctrls.get(idx)
                    if cs is not None and cs.Control is not None:
                        try:
                            cs.Control.SetDefault()
                        except Exception:
                            pass
            self._touched.clear()

    def close(self, restore_bios=True):
        """Chi tra cac kenh da dieu khien ve BIOS (khong dong Computer chung khi LHM con dung)."""
        with self._lock:
            if restore_bios and self._sio is not None and self._hw_lock is not None and self._touched:
                with self._hw_lock:
                    for idx in list(self._touched):
                        cs = self._ctrls.get(idx)
                        if cs is not None and cs.Control is not None:
                            try:
                                cs.Control.SetDefault()
                            except Exception:
                                pass
                self._touched.clear()
            self._sio = None
            self._fans = {}
            self._ctrls = {}


class FanRunner:
    """Vong lap nen: doc RPM/PWM + ap dung che do Fixed / Curve theo nhiet do."""

    def __init__(self, ctrl, cfg_get, read_temps, log=print, on_sample=None, water_alarm=None):
        self.ctrl = ctrl
        self.cfg_get = cfg_get
        self.read_temps = read_temps
        self.log = log
        self.on_sample = on_sample
        self.water_alarm = water_alarm    # callable -> True khi co canh bao nhiet nuoc
        self._stop = threading.Event()
        self._wake = threading.Event()
        self._thread = None
        self._force = False
        self._id_lock = threading.Lock()
        self._identifying = {}        # idx -> expire monotonic time
        self._eff_temp = {}           # idx -> hysteresis-filtered temp
        self._last_sent = {}          # idx -> last PWM sent
        self._last_write = 0.0
        self._last_snap = []
        self._water_seen = None       # None chua ro | True co nhiet nuoc | False mat

    @property
    def running(self):
        return self._thread is not None and self._thread.is_alive()

    def start(self):
        if self.running:
            self.apply_now()
            return
        self._stop.clear()
        self._wake.clear()
        self._force = True
        self._thread = threading.Thread(target=self._run, daemon=True, name="FanRunner")
        self._thread.start()

    def apply_now(self):
        self._force = True
        self._wake.set()

    def redetect(self, on_done=None):
        """Quet lai SuperIO de do lai kenh quat (ke ca khi truoc do bi khoa luc boot)."""
        def job():
            try:
                self._last_sent.clear()
                self._eff_temp.clear()
                name, cnt = self.ctrl.open(reprobe=True)
                self.log(f"Fan main: phát hiện {name} ({cnt} kênh PWM).")
                if not self.running:
                    self.start()
                else:
                    self.apply_now()
                if on_done:
                    on_done(True, name, cnt)
            except Exception as e:
                self.log(f"Fan main: lỗi dò phần cứng: {e}")
                if on_done:
                    on_done(False, str(e), 0)
        threading.Thread(target=job, daemon=True).start()

    def identify(self, idx, pct=75, secs=3.0, on_done=None):
        """Tang toc 1 kenh trong vai giay de nhan dien, roi tra lai che do hien tai."""
        idx = int(idx)
        if not self.ctrl.is_open:
            try:
                self.ctrl.open()
            except Exception as e:
                self.log(f"Fan main: không mở được SuperIO: {e}")
                if on_done:
                    on_done()
                return
        # lay toc do hien tai de chac chan thay doi ro ret
        cur_pwm = 0.0
        for s in self._last_snap:
            if s["idx"] == idx:
                cur_pwm = s["pwm"]
                break
        test_pct = max(int(pct), min(95, int(round(cur_pwm + 25))))
        if cur_pwm >= 85:
            test_pct = max(40, int(round(cur_pwm - 35)))

        def job():
            until = time.monotonic() + float(secs)
            with self._id_lock:
                self._identifying[idx] = until
            try:
                self.ctrl.set_pwm(idx, test_pct)
                self.log(f"Fan main: chạy thử Fan #{idx + 1} ở {test_pct}% trong {secs:g}s...")
                self._wake.set()
                while not self._stop.is_set() and time.monotonic() < until:
                    time.sleep(0.15)
            finally:
                with self._id_lock:
                    if self._identifying.get(idx) == until:
                        del self._identifying[idx]
                # tra ve BIOS neu kenh dang o che do BIOS, nguoc lai force ap lai
                try:
                    fc = self.cfg_get()
                    c = fc.get("channels", {}).get(str(idx), {})
                    if c.get("mode", "bios") == "bios":
                        self.ctrl.set_bios(idx)
                        self._last_sent.pop(idx, None)
                    else:
                        self._last_sent.pop(idx, None)
                        self.apply_now()
                except Exception:
                    pass
                if on_done:
                    on_done()
        threading.Thread(target=job, daemon=True).start()

    def restore_all_bios(self):
        self._last_sent.clear()
        self._eff_temp.clear()
        try:
            if self.ctrl.is_open:
                self.ctrl.restore_all_bios(only_touched=False)
                self.log("Fan main: đã trả tất cả kênh về mặc định BIOS.")
        except Exception as e:
            self.log(f"Fan main: lỗi trả về BIOS: {e}")
        self._wake.set()

    def stop(self, restore_bios=True):
        self._stop.set()
        self._wake.set()
        if self._thread and self._thread.is_alive() and self._thread is not threading.current_thread():
            self._thread.join(timeout=3)
        self._thread = None
        try:
            self.ctrl.close(restore_bios=restore_bios)
        except Exception:
            pass

    def _run(self):
        errs = 0
        open_tries = 0
        while not self._stop.is_set():
            t0 = time.monotonic()
            self._wake.clear()
            if not self.ctrl.is_open:
                try:
                    open_tries += 1
                    name, cnt = self.ctrl.open(reprobe=(open_tries > 1))
                    self.log(f"Fan main OK: {name} ({cnt} kênh PWM).")
                    open_tries = 0
                    self._force = True
                except Exception as e:
                    if open_tries in (1, 5):
                        self.log(f"Fan main chưa sẵn sàng (tự thử lại): {e}")
                    # Khong chet luong: thu lai moi 4s (tranh fail vinh vien khi boot bi khoa SuperIO)
                    if "Administrator" in str(e) or "Chưa có thư viện LHM" in str(e):
                        return
                    self._wake.wait(4.0)
                    continue
            try:
                fc = self.cfg_get()
                snap = self.ctrl.snapshot()
                need_temps = any(c.get("mode") == "curve" for c in fc.get("channels", {}).values())
                temps = {}
                try:
                    # luon doc nhiet de hien tren UI du dang chon BIOS hay Fixed (nhe, dung lai cache)
                    temps = self.read_temps() or {}
                except Exception:
                    if need_temps:
                        temps = {}

                water_alarm = False
                if self.water_alarm is not None:
                    try:
                        water_alarm = bool(self.water_alarm())
                    except Exception:
                        water_alarm = False
                water_used = any(c.get("mode") == "curve" and c.get("source") == "water"
                                 for c in fc.get("channels", {}).values())
                if water_used:
                    water_present = temps.get("water") is not None
                    if self._water_seen is None:
                        self._water_seen = water_present
                        if not water_present:
                            self.log("Fan main: chưa có nhiệt độ nước – dùng mức an toàn cho quạt theo nước.")
                    elif water_present != self._water_seen:
                        self._water_seen = water_present
                        if water_present:
                            self.log("Fan main: đã có lại nhiệt độ nước.")
                        else:
                            self.log("Fan main: mất nhiệt độ nước – giữ mức cũ / 50%.")
                else:
                    self._water_seen = None

                force = self._force
                self._force = False
                periodic = (t0 - self._last_write) > 30.0
                targets = {}
                wrote_any = False

                with self._id_lock:
                    id_set = set(self._identifying.keys())

                for item in snap:
                    idx = item["idx"]
                    cid = item["id"]
                    if not item["has_ctrl"] or idx in id_set:
                        continue
                    c = fc.get("channels", {}).get(cid)
                    if not c:
                        continue
                    mode = c.get("mode", "bios")
                    floor = int(c.get("min_pct", PUMP_MIN_DEFAULT)) if c.get("pump") else 0

                    if mode == "bios":
                        if idx in self._last_sent or idx in self.ctrl._touched:
                            self.ctrl.set_bios(idx)
                            self._last_sent.pop(idx, None)
                            self._eff_temp.pop(idx, None)
                        continue

                    if mode == "fixed":
                        target = max(floor, min(100, int(round(float(c.get("fixed", 50))))))
                        targets[cid] = (target, None)
                    else:
                        src = c.get("source", "cpu")
                        raw_t = pick_temp(src, temps)
                        pts = c.get("points", DEFAULT_POINTS)
                        hyst = max(0.5, float(c.get("hyst", 3.0)))
                        if raw_t is None:
                            # cam bien tam loi: giu toc do cu hoac muc an toan 50%
                            target = self._last_sent.get(idx, max(floor, 50))
                            targets[cid] = (target, None)
                        elif src == "water" and water_alarm:
                            # canh bao nhiet nuoc: day quat len 100% (pump cung vay)
                            self._eff_temp[idx] = raw_t
                            target = 100
                            targets[cid] = (target, raw_t)
                        else:
                            prev_t = self._eff_temp.get(idx)
                            max_t = pts[-1][0] if pts else 85
                            if prev_t is None or force or raw_t >= max_t:
                                eff_t = raw_t
                            elif raw_t > prev_t + hyst * 0.5:
                                # nhiet tang: phan ung nhanh
                                eff_t = raw_t
                            elif raw_t < prev_t - hyst:
                                # nhiet giam: doi vuot nguong hysteresis de khong rung toc do
                                eff_t = raw_t
                            else:
                                eff_t = prev_t
                            self._eff_temp[idx] = eff_t
                            target = eval_curve(pts, eff_t, floor)
                            targets[cid] = (target, raw_t)

                    last = self._last_sent.get(idx)
                    hw_drift = abs(float(target) - float(item.get("pwm", target))) >= 3.0
                    if last is None or abs(target - last) >= 1 or hw_drift or force or periodic:
                        self.ctrl.set_pwm(idx, target)
                        self._last_sent[idx] = target
                        wrote_any = True

                if wrote_any:
                    self._last_write = t0
                    # doc lai 1 nhip nhe de UI thay ngay % PWM moi
                    snap = self.ctrl.snapshot()

                self._last_snap = snap
                errs = 0
                if self.on_sample:
                    self.on_sample(snap, temps, targets)
            except Exception as e:
                errs += 1
                if errs in (1, 10):
                    self.log(f"Fan main lỗi vòng lặp: {e}")

            wait_s = max(0.2, 1.5 - (time.monotonic() - t0))
            self._wake.wait(wait_s)
