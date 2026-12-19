"""Test quat/bom cua Astryx (chay rieng, quyen admin, Astryx phai dang tat).

Tung kenh: ghi PWM o vai muc, doi quat on dinh, doc RPM; xong tra ve BIOS.
Bom: khong bao gio duoi max(min_pct, 60) %.
Ket qua: C:\\Astryx\\logs\\fan_test.json (+ .txt de doc nhanh).
"""
import json
import sys
import time
import traceback

sys.path.insert(0, r"C:\Astryx")
import fan_mb  # noqa: E402
import rog_lcd as RL  # noqa: E402

OUT = r"C:\Astryx\logs\fan_test"
FAN_LEVELS = [30, 60, 100]
SETTLE_S = 7.0      # quat/bom can vai giay de len/xuong toc do
SAMPLE_S = 2.0      # lay trung binh RPM 2 giay cuoi
PUMP_FLOOR = 60

lines = []


def log(msg):
    lines.append(f"[{time.strftime('%H:%M:%S')}] {msg}")


def rpm_of(ctrl, idx):
    for s in ctrl.snapshot():
        if s["idx"] == idx:
            return s
    return None


def measure(ctrl, idx):
    t_end = time.monotonic() + SETTLE_S
    while time.monotonic() < t_end - SAMPLE_S:
        time.sleep(0.25)
    vals = []
    while time.monotonic() < t_end:
        s = rpm_of(ctrl, idx)
        if s is not None:
            vals.append(float(s["rpm"]))
        time.sleep(0.25)
    return round(sum(vals) / len(vals)) if vals else None


def main():
    result = {"started": time.time(), "channels": []}
    cfg = RL.load_config()
    fan_mb.fill_cfg(cfg)
    chans = (cfg.get("mb_fan") or {}).get("channels") or {}
    result["cfg_channels"] = chans
    ctrl = fan_mb.FanController(log=log)
    name, cnt = ctrl.open()
    log(f"SuperIO: {name}, {cnt} kenh")
    try:
        base = ctrl.snapshot()
        result["baseline"] = base
        for s in base:
            idx = s["idx"]
            c = chans.get(str(idx), {})
            spot = c.get("spot", "")
            is_pump = bool(c.get("pump")) or str(spot).startswith("w_pump")
            entry = {
                "idx": idx,
                "label": fan_mb.channel_name(idx, c),
                "spot": spot,
                "hw_name": s["hw_name"],
                "pump": is_pump,
                "mode_cfg": c.get("mode"),
                "rpm_before": round(s["rpm"]),
                "pwm_before": round(s["pwm"]),
                "has_ctrl": s["has_ctrl"],
                "steps": [],
            }
            if not s["has_ctrl"]:
                entry["note"] = "khong co dieu khien PWM"
                result["channels"].append(entry)
                continue
            if is_pump:
                floor = max(int(c.get("min_pct") or 0), PUMP_FLOOR)
                levels = sorted({floor, 100})
            else:
                levels = FAN_LEVELS
            try:
                for pct in levels:
                    ctrl.set_pwm(idx, pct)
                    rpm = measure(ctrl, idx)
                    entry["steps"].append({"pct": pct, "rpm": rpm})
                    log(f"#{idx + 1} {entry['label']}: {pct}% -> {rpm} rpm")
            finally:
                ctrl.set_bios(idx)
            time.sleep(1.0)
            rpms = [st["rpm"] or 0 for st in entry["steps"]]
            if max(rpms) < 100:
                entry["verdict"] = "KHONG QUAY / khong co quat"
            elif all(b > a * 1.08 for a, b in zip(rpms, rpms[1:])):
                entry["verdict"] = "OK"
            elif max(rpms) - min(rpms) < max(rpms) * 0.08:
                entry["verdict"] = "KHONG DOI TOC (PWM khong tac dung: quat 3 chan / sai che do DC-PWM?)"
            else:
                entry["verdict"] = "TOC DO KHONG TANG DEU"
            result["channels"].append(entry)
    finally:
        try:
            ctrl.restore_all_bios(only_touched=False)
        except Exception:
            log("Loi tra BIOS: " + traceback.format_exc())
        ctrl.close(restore_bios=True)
        log("Da tra tat ca kenh ve BIOS")
    result["ended"] = time.time()
    return result


if __name__ == "__main__":
    try:
        res = main()
    except Exception:
        res = {"error": traceback.format_exc()}
    res["log"] = lines
    with open(OUT + ".json", "w", encoding="utf-8") as f:
        json.dump(res, f, ensure_ascii=False, indent=1, default=str)
    with open(OUT + ".txt", "w", encoding="utf-8") as f:
        f.write("\n".join(lines))
        for ch in res.get("channels", []):
            f.write(f"\n#{ch['idx'] + 1} {ch['label']} [{ch['hw_name']}] pump={ch['pump']} "
                    f"before={ch['rpm_before']}rpm/{ch['pwm_before']}% steps={ch['steps']} -> {ch.get('verdict', ch.get('note'))}")
        if res.get("error"):
            f.write("\nERROR\n" + res["error"])
