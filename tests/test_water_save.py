import copy
import os
import sys
import threading
from unittest.mock import patch

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import astryx_api as A


def _ctl():
    c = A.AstryxController.__new__(A.AstryxController)
    c._lock = threading.RLock()
    c._log = lambda *_a, **_k: None
    c.cfg = {"water": {"source": "auto", "alarm_temp": 40.0, "alarm_pressure_mbar": None}}
    c.applied = copy.deepcopy(c.cfg)
    return c


def test_draft_is_not_applied():
    c = _ctl()
    with patch.object(A.RL, "save_config") as save:
        assert c.water_save({"alarm_temp": 45})["ok"]
    assert c.applied["water"]["alarm_temp"] == 40.0
    assert save.call_args[0][0]["water"]["alarm_temp"] == 40.0


def test_apply_now_saves_only_its_own_key():
    c = _ctl()
    with patch.object(A.RL, "save_config") as save:
        c.water_save({"alarm_temp": 45})
        assert c.water_save({"alarm_pressure_mbar": -30}, apply_now=True)["ok"]
    saved = save.call_args[0][0]["water"]
    assert saved["alarm_pressure_mbar"] == -30
    assert saved["alarm_temp"] == 40.0          # nhap ben tab quat van la nhap
    assert c.cfg["water"]["alarm_temp"] == 45


def test_apply_now_can_turn_alarm_off():
    c = _ctl()
    with patch.object(A.RL, "save_config") as save:
        c.water_save({"alarm_pressure_mbar": -30}, apply_now=True)
        c.water_save({"alarm_pressure_mbar": None}, apply_now=True)
    assert save.call_args[0][0]["water"]["alarm_pressure_mbar"] is None
