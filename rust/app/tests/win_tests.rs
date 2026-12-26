//! Kiem tra cac ham goi Windows API chi doc tren may that (chi chay tren Windows).
#![cfg(windows)]

use astryx::win::{cim, display, foreground, fps_monitor, registry, system};
use std::path::PathBuf;

#[test]
fn cim_chay_powershell_tra_json() {
    assert!(cim::PS_SCRIPT.starts_with("$ErrorActionPreference='SilentlyContinue';"));
    assert!(cim::PS_SCRIPT.contains("Get-CimInstance Win32_Processor"));
    assert!(cim::PS_SCRIPT.contains("ConvertTo-Json -Depth 4 -Compress"));

    let value = cim::query_cim().expect("PowerShell + CIM phai chay duoc");
    let obj = value.as_object().expect("ket qua CIM phai la object JSON");
    for key in ["cpu", "board", "ram", "gpu", "monitors", "monitor_params"] {
        assert!(obj.contains_key(key), "thieu khoa {key} trong JSON CIM");
    }
}

#[test]
fn registry_doc_va_thanh_phan_hop_le() {
    let gpus = registry::read_registry_gpus();
    for gpu in &gpus {
        assert!(!gpu.name.is_empty());
        assert!(!gpu.name.to_lowercase().contains("microsoft basic"));
        if let Some(bytes) = gpu.bytes {
            assert!(bytes > 0);
        }
        let json = gpu.to_json();
        assert!(json.get("name").is_some());
        assert!(json.get("bytes").is_some());
    }

    let rows = registry::read_hwinfo_vsb();
    let mut last_index: Option<u32> = None;
    for row in &rows {
        if let Some(prev) = last_index {
            assert!(row.index > prev, "index VSB phai tang dan");
        }
        last_index = Some(row.index);
        assert!(!row.sensor.is_empty());
        let json = row.to_json();
        for key in ["index", "sensor", "label", "value", "value_raw"] {
            assert!(json.get(key).is_some(), "thieu khoa {key} trong dong VSB");
        }
    }

    let theme = registry::system_theme();
    assert!(theme == "light" || theme == "dark");
    if let Some(light) = registry::apps_use_light_theme() {
        assert_eq!(light, theme == "light");
    }

    if let Some(board) = registry::query_string(
        registry::RegRoot::LocalMachine,
        r"HARDWARE\DESCRIPTION\System\BIOS",
        "BaseBoardProduct",
    ) {
        assert!(!board.trim().is_empty());
    }
}

#[test]
fn display_co_man_hinh_va_cau_truc_hop_le() {
    let displays = display::query_display_config().expect("QueryDisplayConfig phai chay duoc");
    // Ban Python goi QueryDisplayConfig voi so luong 0 nen tren Windows that luon rong,
    // app dung fallback_display; giu dung hanh vi do.
    assert!(displays.is_empty() || displays.iter().any(|d| d.primary), "phai co man hinh chinh");
    for d in &displays {
        if let Some(w) = d.w {
            assert!(w > 0 && w <= 32768);
        }
        if let Some(h) = d.h {
            assert!(h > 0 && h <= 32768);
        }
        if let Some(hz) = d.hz {
            assert!(hz > 0 && hz <= 1000);
        }
        assert!(d.device_path.is_some(), "ban ghi query phai co device_path");
        let json = d.to_json();
        assert!(json.get("device_path").is_some());
        assert!(json.get("primary").is_some());
    }

    let empty = display::fallback_display(&[]);
    for d in &empty {
        assert!(d.primary);
        assert!(d.device_path.is_none());
        if let Some(w) = d.w {
            assert!(w > 0);
        }
        if let Some(h) = d.h {
            assert!(h > 0);
        }
        assert!(d.to_json().get("device_path").is_none());
    }

    let records = [display::MonitorRecord {
        instance: None,
        name: Some("Man hinh gia".to_string()),
        inch: Some(27),
    }];
    let fb = display::fallback_display(&records);
    if let Some(d) = fb.first() {
        assert_eq!(d.name.as_deref(), Some("Man hinh gia"));
        assert_eq!(d.inch, Some(27));
        assert!(d.primary);
        assert!(d.device_path.is_none());
    }
}

#[test]
fn system_cpu_bo_nho_hop_le() {
    let mem = system::memory_status().expect("memory_status phai chay duoc");
    assert!(mem.total > 0, "tong RAM phai > 0");
    assert!(mem.available <= mem.total);
    assert_eq!(mem.used, mem.total - mem.available);
    assert!((0.0..=100.0).contains(&mem.percent));

    let mut meter = system::SystemMeter::new();
    std::thread::sleep(std::time::Duration::from_millis(150));
    let pct = meter.cpu_percent();
    assert!(
        (0.0..=100.0).contains(&pct),
        "% CPU phai nam trong 0..100, nhan duoc {pct}"
    );

    if let Some(freq) = system::cpu_frequency() {
        assert!(freq.current_mhz >= 0.0);
        assert!(freq.max_mhz >= 0.0);
        if freq.max_mhz > 0.0 {
            assert!(freq.current_mhz > 0.0);
        }
    }
    let _ = system::trim_working_set();
}

#[test]
fn system_tien_trinh_co_bo_nho() {
    let procs = system::list_processes();
    assert!(!procs.is_empty(), "phai co it nhat mot tien trinh");
    let own_pid = std::process::id();
    let own = procs
        .iter()
        .find(|p| p.pid == own_pid)
        .expect("phai thay tien trinh test trong danh sach");
    assert!(!own.name.is_empty());
    assert!(own.memory_bytes.unwrap_or(0) > 0);

    let names = system::process_names();
    assert!(names.iter().any(|n| n == &own.name));

    let top = system::top_memory_processes(5);
    assert!(top.len() <= 5);
    assert!(!top.is_empty());
    assert!(top.iter().all(|p| p.bytes > 0));
    assert!(top.iter().all(|p| p.name != "System Idle Process"));
    for pair in top.windows(2) {
        assert!(pair[0].bytes >= pair[1].bytes);
    }

    let own_name = own.name.clone();
    assert!(system::is_any_process_running(&[own_name.as_str()]));
    assert!(system::is_any_process_running(&["khong-co-tien-trinh-nay-astryx.exe"]) == false);
}

#[test]
fn system_dich_vu_va_phan_mem_xung_dot() {
    let all = system::enumerate_services();
    assert!(!all.is_empty(), "phai co dich vu Windows");
    assert!(all.iter().any(|s| s.name.eq_ignore_ascii_case("EventLog")));
    for svc in &all {
        assert!(!svc.name.is_empty());
        assert!(svc.state_label() == "chạy" || svc.state_label() == "dừng");
        assert_eq!(svc.running, svc.state_label() == "chạy");
        let _ = svc.is_driver();
    }

    let ev = system::query_service("EventLog").expect("dich vu EventLog phai co");
    assert_eq!(ev.name, "EventLog");
    assert!(system::service_exists("EventLog"));
    assert!(!system::service_exists("AstryxKhongCoDichVuNay"));

    let conflicts = system::conflicting_software();
    for name in &conflicts {
        assert!(matches!(
            *name,
            "Armoury Crate" | "Gigabyte GCC" | "Corsair iCUE" | "SignalRGB"
        ));
    }

    let leftovers = system::vendor_leftover_services();
    for svc in &leftovers {
        assert!(system::vendor_match(&format!("{} {}", svc.name, svc.display_name)));
    }
    let mut leftover_names = system::vendor_leftover_process_names();
    let sorted = {
        let mut copy = leftover_names.clone();
        copy.sort();
        copy
    };
    assert_eq!(leftover_names, sorted);
    leftover_names.dedup();
    assert!(system::vendor_match("ArmouryCrateService"));
    assert!(system::vendor_match("ROG Live Service"));
    assert!(!system::vendor_match("notepad.exe"));
    let _ = system::pawnio_image_path();
    let _ = system::nvapi_available();
}

#[test]
fn system_hwinfo_shared_memory_dung_kich_thuoc() {
    if let Some(bytes) = system::read_hwinfo_shared_memory() {
        assert!(bytes.len() >= 44);
        assert!(bytes.len() <= 64 * 1024 * 1024);
    }
}

#[test]
fn system_nvml_doc_thong_so_gpu() {
    let nvml = match system::Nvml::load() {
        Some(n) => n,
        None => return, // may khong co nvml.dll: hop le, tra None
    };
    let count = nvml.gpu_count().expect("NVML da nap thi phai dem duoc GPU");
    if count == 0 {
        return;
    }
    if let Some(s) = nvml.sample(0) {
        assert!(s.temp_c <= 150);
        assert!(s.usage_pct <= 100);
        assert!(s.vram_total_bytes > 0);
        assert!(s.vram_used_bytes <= s.vram_total_bytes);
        assert!(s.clock_mhz > 0);
        assert!(s.mem_clock_mhz > 0);
        let used = s.vram_used_pct();
        assert!((0.0..=100.0).contains(&used));
        let _ = s.power_mw;
        let _ = s.power_w;
        let _ = s.fan();
    }
    let _ = nvml.temperature_c(0);
    let _ = nvml.utilization_pct(0);
    let _ = nvml.power_mw(0);
    let _ = nvml.clock_mhz(0);
    let _ = nvml.mem_clock_mhz(0);
    let _ = nvml.memory_info(0);
    let _ = nvml.fan_rpm(0);
    let _ = nvml.fan_pct(0);

    // Nvml phai dua sang luong khac duoc (Send + Sync).
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<system::Nvml>();
}

#[test]
fn foreground_chay_khong_loi() {
    assert_eq!(foreground::SHELL_CLASSES.len(), 6);
    assert!(foreground::SHELL_CLASSES.contains(&"Progman"));
    let (pid, _full) = foreground::foreground();
    if let Some(p) = pid {
        assert!(p > 0);
    }
}

#[test]
fn fps_tim_exe_trong_project() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let found = fps_monitor::find_exe_in(&[root]).expect("phai thay tools/PresentMon.exe");
    assert!(found.is_file());
    assert_eq!(
        found.file_name().and_then(|f| f.to_str()),
        Some("PresentMon.exe")
    );
    assert!(fps_monitor::find_exe_in(&[PathBuf::from("Z:\\khong-ton-tai-astryx")]).is_none());
    assert_eq!(fps_monitor::SESSION, "ASTRYX_FPS");
    assert_eq!(fps_monitor::EXCLUDE.len(), 5);
    assert!(fps_monitor::EXCLUDE.contains(&"dwm.exe"));
}

#[test]
fn fps_monitor_khong_co_exe_bao_loi_va_stop_an_toan() {
    let mon = fps_monitor::FpsMonitor::new(None, |_line| {});
    assert!(!mon.is_running());
    let err = mon.start().err().expect("phai loi khi khong co exe");
    assert!(err.contains("PresentMon"));
    assert!(!mon.is_running());
    mon.stop();
    mon.stop();
    assert!(!mon.is_running());
}
