//! Truy van thong tin phan cung bang PowerShell (CIM), giong `_query_cim` ben Python.

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

/// Lenh PowerShell ghep tu `_PS_SCRIPT` trong `sysinfo.py` (giu nguyen tung ky tu).
pub const PS_SCRIPT: &str = r#"$ErrorActionPreference='SilentlyContinue';[Console]::OutputEncoding=[System.Text.Encoding]::UTF8;$cpu=Get-CimInstance Win32_Processor -ErrorAction SilentlyContinue | Select-Object -First 1 Name,NumberOfCores,NumberOfLogicalProcessors;$board=Get-CimInstance Win32_BaseBoard -ErrorAction SilentlyContinue | Select-Object -First 1 Manufacturer,Product;$ram=@(Get-CimInstance Win32_PhysicalMemory -ErrorAction SilentlyContinue | Select-Object Manufacturer,PartNumber,Capacity,Speed,ConfiguredClockSpeed,SMBIOSMemoryType);$gpu=@(Get-CimInstance Win32_VideoController -ErrorAction SilentlyContinue | Select-Object Name,AdapterRAM);$mon=@(Get-CimInstance -Namespace root/wmi -Class WmiMonitorID -ErrorAction SilentlyContinue | Select-Object InstanceName,UserFriendlyName);$par=@(Get-CimInstance -Namespace root/wmi -Class WmiMonitorBasicDisplayParams -ErrorAction SilentlyContinue | Select-Object InstanceName,MaxHorizontalImageSize,MaxVerticalImageSize);[pscustomobject]@{cpu=$cpu;board=$board;ram=$ram;gpu=$gpu;monitors=$mon;monitor_params=$par} | ConvertTo-Json -Depth 4 -Compress"#;

/// Chay PowerShell dung mot lan; loi/timeout -> None.
pub fn query_cim() -> Option<serde_json::Value> {
    let mut child = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", PS_SCRIPT])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;

    let stdout = match child.stdout.take() {
        Some(stdout) => stdout,
        None => {
            kill_and_wait(&mut child);
            return None;
        }
    };
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let reader = thread::Builder::new()
        .name("cim-reader".to_string())
        .spawn(move || {
            let mut stdout = stdout;
            let mut buf = Vec::new();
            if stdout.read_to_end(&mut buf).is_ok() {
                let _ = tx.send(buf);
            }
        });
    if reader.is_err() {
        kill_and_wait(&mut child);
        return None;
    }

    let deadline = Instant::now() + Duration::from_secs(8);
    let mut output: Option<Vec<u8>> = None;
    loop {
        if output.is_none() {
            if let Ok(buf) = rx.try_recv() {
                output = Some(buf);
            }
        }
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {}
            Err(_) => {
                kill_and_wait(&mut child);
                return None;
            }
        }
        if Instant::now() >= deadline {
            kill_and_wait(&mut child);
            return None;
        }
        thread::sleep(Duration::from_millis(10));
    }

    if output.is_none() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(remaining) {
            Ok(buf) => output = Some(buf),
            Err(_) => return None,
        }
    }
    let bytes = output?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim().trim_start_matches('\u{feff}');
    if text.is_empty() {
        return None;
    }
    serde_json::from_str(text).ok()
}

/// Diet tien trinh va cho toi da 2 giay; khong chan vo han.
fn kill_and_wait(child: &mut Child) {
    let _ = child.kill();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) => {
                if Instant::now() >= deadline {
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return,
        }
    }
}
