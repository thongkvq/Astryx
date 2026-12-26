//! Test cho `backend::psutil` va logic toc do mang/o dia cua core `DataFeed.build`.
//! Chay tren Linux, khong goi API Windows.

use astryx::backend::psutil::{
    delta_rate, disk_json, disk_json_from_rows, net_json, net_json_from_rows, psutil_snapshot_json,
    sum_disk, sum_net, vm_json, vm_percent, VmStats,
};
use astryx_core::hub;
use serde_json::{json, Value};

fn close(a: Option<f64>, b: f64) -> bool {
    match a {
        Some(x) => (x - b).abs() < 1e-9,
        None => false,
    }
}

#[test]
fn cong_don_bo_dem_nhieu_card_va_o_dia() {
    assert_eq!(sum_net([(10u64, 20u64), (30, 40), (0, 5)]), (40, 65));
    assert_eq!(sum_disk([(100u64, 200u64), (1, 2)]), (101, 202));
    assert_eq!(sum_net(std::iter::empty::<(u64, u64)>()), (0, 0));
    assert_eq!(sum_disk(std::iter::empty::<(u64, u64)>()), (0, 0));
}

#[test]
fn cong_don_bao_hoa_khong_panic() {
    // Nhieu hang gan tran u64: saturating_add, khong wrap va khong panic.
    assert_eq!(
        sum_net([(u64::MAX, 5u64), (10, u64::MAX)]),
        (u64::MAX, u64::MAX)
    );
    assert_eq!(
        sum_disk([(u64::MAX, 1u64), (u64::MAX, u64::MAX)]),
        (u64::MAX, u64::MAX)
    );
}

#[test]
fn json_net_va_disk_dung_ten_truong() {
    assert_eq!(
        net_json(123, 456),
        json!({"bytes_recv": 123, "bytes_sent": 456})
    );
    assert_eq!(
        disk_json(789, 1011),
        json!({"read_bytes": 789, "write_bytes": 1011})
    );
    assert_eq!(
        net_json_from_rows(vec![(1u64, 2u64), (3, 4)]),
        json!({"bytes_recv": 4, "bytes_sent": 6})
    );
    assert_eq!(
        disk_json_from_rows(vec![(5u64, 6u64)]),
        json!({"read_bytes": 5, "write_bytes": 6})
    );
}

#[test]
fn percent_bo_nho_lam_tron_1_chu_so() {
    assert_eq!(vm_percent(10_000_000, 7_654_321), 23.5);
    assert_eq!(vm_percent(16_000_000_000, 8_000_000_000), 50.0);
    assert_eq!(vm_percent(0, 0), 0.0);
    // available > total khong am.
    assert_eq!(vm_percent(100, 200), 0.0);

    let v = vm_json(10_000_000, 7_654_321);
    assert_eq!(v["total"], json!(10_000_000u64));
    assert_eq!(v["available"], json!(7_654_321u64));
    assert_eq!(v["percent"], json!(23.5));
}

#[test]
fn snapshot_json_dung_cau_truc_va_null() {
    let vm = VmStats {
        total: 16_000_000_000,
        available: 4_000_000_000,
    };
    let snap = psutil_snapshot_json(Some(vm), Some(net_json(10, 20)), None);
    let snap = match snap {
        Some(v) => v,
        None => {
            assert!(false, "co vm thi phai co snapshot");
            return;
        }
    };
    assert_eq!(snap["vm"]["total"], json!(16_000_000_000u64));
    assert_eq!(snap["vm"]["available"], json!(4_000_000_000u64));
    assert_eq!(snap["vm"]["percent"], json!(75.0));
    assert_eq!(snap["net"]["bytes_recv"], json!(10u64));
    assert_eq!(snap["net"]["bytes_sent"], json!(20u64));
    assert!(snap["disk"].is_null());

    // Thu tu khoa: vm, net, disk.
    let keys = match snap.as_object() {
        Some(m) => m.keys().cloned().collect::<Vec<String>>(),
        None => Vec::new(),
    };
    assert_eq!(keys, vec!["vm", "net", "disk"]);

    // Khong co vm -> khong co psutil.
    assert!(psutil_snapshot_json(None, Some(net_json(1, 2)), None).is_none());

    // Ca net/disk deu None -> hai truong null.
    let snap2 = psutil_snapshot_json(Some(vm), None, None);
    match snap2 {
        Some(v) => {
            assert!(v["net"].is_null());
            assert!(v["disk"].is_null());
        }
        None => assert!(false, "co vm thi phai co snapshot"),
    }
}

#[test]
fn toc_do_tu_bo_dem_clamp_khong_am() {
    assert!(close(Some(delta_rate(1_000_000, 2_000_000, 1000.0)), 1.0));
    assert!(close(Some(delta_rate(0, 500_000, 500.0)), 1.0));
    // Bo dem quay ve 0 hoac giam -> 0.0, khong am.
    assert_eq!(delta_rate(2_000_000, 0, 1000.0), 0.0);
    assert_eq!(delta_rate(100, 50, 1000.0), 0.0);
    assert_eq!(delta_rate(0, 100, 0.0), 0.0);
    assert_eq!(delta_rate(0, 100, -1000.0), 0.0);
    assert_eq!(delta_rate(0, 100, f64::NAN), 0.0);
}

fn raw_psutil(net_recv: u64, net_sent: u64, read: u64, write: u64) -> Value {
    let snap = psutil_snapshot_json(
        Some(VmStats {
            total: 16_000_000_000,
            available: 4_000_000_000,
        }),
        Some(net_json(net_recv, net_sent)),
        Some(disk_json(read, write)),
    );
    let (vm, net, disk) = match snap {
        Some(s) => (s["vm"].clone(), s["net"].clone(), s["disk"].clone()),
        None => (Value::Null, Value::Null, Value::Null),
    };
    json!({
        "hub": {},
        "cpu_temp": null,
        "cpu_clock": null,
        "gpu_sample": {},
        "fan_snap": [],
        "ssd_drives": [],
        "cfg": {},
        "quota_block": null,
        "has_psutil": true,
        "vm": vm,
        "net": net,
        "disk": disk,
    })
}

fn build(state: &mut Value, raw: &Value, now: f64) -> Value {
    let mut args = vec![state.clone(), raw.clone(), json!(now)];
    let res = hub::eval("DataFeed.build", &mut args);
    // State moi duoc ghi nguoc vao args[0] (prev_net/prev_disk).
    *state = args.first().cloned().unwrap_or(Value::Null);
    assert!(
        res.is_ok(),
        "DataFeed.build loi: {:?}",
        res.as_ref().err().map(|e| (e.kind, e.msg.as_str()))
    );
    let out = match res {
        Ok(v) => v,
        Err(_) => Value::Null,
    };
    out.get(0).cloned().unwrap_or(Value::Null)
}

#[test]
fn datafeed_build_toc_do_mang_va_dia() {
    let mut state = json!({"prev_net": null, "prev_disk": null, "applied": {}});

    // Lan 1: chi lay moc ban dau, chua co toc do.
    let data1 = build(
        &mut state,
        &raw_psutil(1_000_000, 2_000_000, 3_000_000, 4_000_000),
        100.0,
    );
    // Lan dau chua co toc do: cac khoa co san trong SOURCE_BASE nhung la null.
    assert!(data1["net_rx"].is_null());
    assert!(data1["net_tx"].is_null());
    assert!(data1["disk_read"].is_null());
    assert!(data1["disk_write"].is_null());
    // Snapshot vm duoc core doc dung ten truong: total/available/percent.
    assert!(close(data1["ram_load"].as_f64(), 75.0));
    assert!(close(
        data1["ram_total_gb"].as_f64(),
        16_000_000_000.0 / 1_073_741_824.0
    ));
    assert!(!state["prev_net"].is_null());
    assert!(!state["prev_disk"].is_null());

    // Lan 2: dt = 1s, delta tinh ra MB/s.
    let data2 = build(
        &mut state,
        &raw_psutil(2_500_000, 4_500_000, 7_000_000, 4_500_000),
        101.0,
    );
    assert!(
        close(data2["net_rx"].as_f64(), 1.5),
        "net_rx = {}",
        data2["net_rx"]
    );
    assert!(
        close(data2["net_tx"].as_f64(), 2.5),
        "net_tx = {}",
        data2["net_tx"]
    );
    assert!(
        close(data2["disk_read"].as_f64(), 4.0),
        "disk_read = {}",
        data2["disk_read"]
    );
    assert!(
        close(data2["disk_write"].as_f64(), 0.5),
        "disk_write = {}",
        data2["disk_write"]
    );

    // Lan 3: bo dem quay ve 0 -> toc do 0.0, khong am.
    let data3 = build(&mut state, &raw_psutil(0, 0, 0, 0), 103.0);
    assert!(
        close(data3["net_rx"].as_f64(), 0.0),
        "net_rx = {}",
        data3["net_rx"]
    );
    assert!(close(data3["net_tx"].as_f64(), 0.0));
    assert!(close(data3["disk_read"].as_f64(), 0.0));
    assert!(close(data3["disk_write"].as_f64(), 0.0));
    for k in ["net_rx", "net_tx", "disk_read", "disk_write"] {
        assert!(
            data3[k].as_f64().map(|x| x >= 0.0).unwrap_or(false),
            "{k} khong duoc am/khong phai so: {}",
            data3[k]
        );
    }
}
