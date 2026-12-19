"""Quet 5 kenh ARGB cua bo Aura tren main (Direct mode, khong luu) de biet thiet bi cam o kenh nao.
Moi kenh sang 1 mau rieng trong 5 giay roi tat; cuoi cung ap lai cau hinh LED da luu cua Astryx.
  python -I aura_sweep.py [thu muc Astryx]   (mac dinh C:\\Astryx)
"""
import json, os, sys, time

sys.stdout.reconfigure(encoding="utf-8")   # log tieng Viet cua aura_mb (python -I bo qua PYTHONIOENCODING)
APP = sys.argv[1] if len(sys.argv) > 1 else r"C:\Astryx"
sys.path.insert(0, APP)
import aura_mb as A  # noqa: E402

COLORS = [("DO", (255, 0, 0)), ("XANH LA", (0, 255, 0)), ("XANH DUONG", (0, 0, 255)),
          ("VANG", (255, 200, 0)), ("TIM", (200, 0, 255))]
N_LED = 120

a = A.AuraMainboard()
a.open()
print(f"Aura {a.fw} - {a.n_argb} kenh ARGB, {a.mb_leds} LED on-board", flush=True)
time.sleep(10)   # cho nguoi xem kip nhin vao may
try:
    for ch in range(a.n_argb):
        name, rgb = COLORS[ch % len(COLORS)]
        print(f"{time.strftime('%H:%M:%S')}  kenh {ch}: {name} (5 s)", flush=True)
        a.set_effect(ch, A.MODE_DIRECT)
        for _ in range(10):                      # gui lai vai lan: Direct can lam moi
            a.direct(ch, [rgb] * N_LED)
            time.sleep(0.5)
        a.direct(ch, [(0, 0, 0)] * N_LED)
        time.sleep(1)
finally:
    cfg_path = os.path.join(os.environ["APPDATA"], "RogLcdStudio", "config.json")
    try:
        with open(cfg_path, encoding="utf-8") as f:
            m = A.fill_cfg(json.load(f))
        print("Ap lai cau hinh Astryx:", a.apply_cfg(m), flush=True)
    finally:
        a.close()
