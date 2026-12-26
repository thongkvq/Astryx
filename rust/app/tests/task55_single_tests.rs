//! Test cho `single` (mot phien ban + IPC), chay tren Linux, dung cong 0.
//! Khong bao gio bind cong that 47391/47392.

use astryx::mode::AppMode;
use astryx::single::{
    ipc_port, is_ok_reply, parse_request, ping_show, request_quit, should_kill_listener,
    IpcRequest, SingleInstance, FULL_IPC_PORT, TRIAL_IPC_PORT,
};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

fn dem(hit: &Arc<Mutex<usize>>) -> usize {
    hit.lock().map(|g| *g).unwrap_or(0)
}

/// Gui nguyen byte tho roi doc toi khi server dong ket noi.
fn send_raw(port: u16, msg: &[u8]) -> Vec<u8> {
    let mut stream = match TcpStream::connect(("127.0.0.1", port)) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    if stream.write_all(msg).is_err() {
        return Vec::new();
    }
    let mut buf = Vec::new();
    let _ = stream.read_to_end(&mut buf);
    buf
}

#[test]
fn ipc_port_theo_che_do() {
    assert_eq!(FULL_IPC_PORT, 47391);
    assert_eq!(TRIAL_IPC_PORT, 47392);
    assert_eq!(ipc_port(AppMode::Full), 47391);
    assert_eq!(ipc_port(AppMode::Trial), 47392);
    assert_ne!(ipc_port(AppMode::Full), ipc_port(AppMode::Trial));
}

#[test]
fn parse_request_va_ok_reply() {
    // Giong Python: show truoc, startswith (byte thua phia sau van khop).
    assert_eq!(parse_request(b"show"), Some(IpcRequest::Show));
    assert_eq!(parse_request(b"showxyz"), Some(IpcRequest::Show));
    assert_eq!(parse_request(b"quit"), Some(IpcRequest::Quit));
    assert_eq!(parse_request(b"quit-now"), Some(IpcRequest::Quit));
    assert_eq!(parse_request(b"showquit"), Some(IpcRequest::Show));
    assert_eq!(parse_request(b""), None);
    assert_eq!(parse_request(b"s"), None);
    assert_eq!(parse_request(b"qui"), None);
    assert_eq!(parse_request(b"xyz"), None);
    assert_eq!(parse_request(b" SHOW"), None);
    assert_eq!(parse_request(&[0xff, 0x00, b's', b'h', b'o', b'w']), None);

    assert!(is_ok_reply(b"ok"));
    assert!(is_ok_reply(b"ok trailing"));
    assert!(!is_ok_reply(b"o"));
    assert!(!is_ok_reply(b"OK"));
    assert!(!is_ok_reply(b""));
    assert!(!is_ok_reply(b"nope"));
}

#[test]
fn should_kill_listener_cac_truong_hop() {
    let own_pid = 1000;
    let own_name = "astryx.exe";
    // Dung cong, khong phai minh, trung ten minh.
    assert!(should_kill_listener(
        47391, 47391, 2000, own_pid, "astryx.exe", own_name
    ));
    // Ten khac hoa/thuong van trung sau khi lower.
    assert!(should_kill_listener(
        47391, 47391, 2000, own_pid, "ASTRYX.EXE", own_name
    ));
    // Ten khac trung own_name (own_name rieng khong phai astryx).
    assert!(should_kill_listener(
        47391, 47391, 2000, own_pid, "myserver.exe", "MyServer.exe"
    ));
    // Ten chua "astryx" (vd exe phu cua Astryx).
    assert!(should_kill_listener(
        47391, 47391, 2000, own_pid, "astryx-helper.exe", "python.exe"
    ));
    // Sai cong -> khong.
    assert!(!should_kill_listener(
        47392, 47391, 2000, own_pid, "astryx.exe", own_name
    ));
    // Dung port nhung la pid cua chinh minh -> khong.
    assert!(!should_kill_listener(
        47391, 47391, own_pid, own_pid, "astryx.exe", own_name
    ));
    // Ten khac, khong chua astryx -> khong.
    assert!(!should_kill_listener(
        47391, 47391, 2000, own_pid, "python.exe", own_name
    ));
    assert!(!should_kill_listener(
        47391, 47391, 2000, own_pid, "python.exe", "MyServer.exe"
    ));
    // Ten rong -> khong.
    assert!(!should_kill_listener(
        47391, 47391, 2000, own_pid, "", own_name
    ));
    // own_name rong: khong khop theo ten minh, chi con dieu kien "astryx".
    assert!(!should_kill_listener(
        47391, 47391, 2000, own_pid, "python.exe", ""
    ));
    assert!(should_kill_listener(
        47391, 47391, 2000, own_pid, "Astryx.exe", ""
    ));
}

#[test]
fn single_instance_nhan_show_quit_bo_rac_va_release() {
    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let (tx, rx) = mpsc::channel::<String>();
    let inst = SingleInstance::bind(0).expect("bind cong 0 phai thanh cong");
    let port = inst.port();
    assert_ne!(port, 0, "port() phai tra cong that, khong phai 0");

    let show_seen = Arc::clone(&seen);
    let show_tx = tx.clone();
    let quit_seen = Arc::clone(&seen);
    let quit_tx = tx.clone();
    inst.start(
        move || {
            if let Ok(mut v) = show_seen.lock() {
                v.push("show".to_string());
            }
            let _ = show_tx.send("show".to_string());
        },
        move || {
            if let Ok(mut v) = quit_seen.lock() {
                v.push("quit".to_string());
            }
            let _ = quit_tx.send("quit".to_string());
        },
    );

    // Goi start lan hai voi callback khac: khong duoc tao luong thu hai.
    let second_seen = Arc::clone(&seen);
    let second_tx = tx.clone();
    let second_quit_seen = Arc::clone(&seen);
    let second_quit_tx = tx.clone();
    inst.start(
        move || {
            if let Ok(mut v) = second_seen.lock() {
                v.push("show2".to_string());
            }
            let _ = second_tx.send("show2".to_string());
        },
        move || {
            if let Ok(mut v) = second_quit_seen.lock() {
                v.push("quit2".to_string());
            }
            let _ = second_quit_tx.send("quit2".to_string());
        },
    );
    drop(tx);

    // show -> tra "ok", callback show chay o luong rieng.
    let reply = send_raw(port, b"show");
    assert_eq!(reply, b"ok", "show phai tra ok");
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(2)).ok().as_deref(),
        Some("show")
    );
    assert_eq!(
        *seen.lock().expect("lock seen"),
        vec!["show".to_string()]
    );

    // quit -> callback quit chay, khong tra loi.
    let reply = send_raw(port, b"quit");
    assert!(reply.is_empty(), "quit khong tra loi, nhan duoc {reply:?}");
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(2)).ok().as_deref(),
        Some("quit")
    );
    assert_eq!(
        *seen.lock().expect("lock seen"),
        vec!["show".to_string(), "quit".to_string()]
    );

    // Rac -> khong callback nao, khong treo.
    let _ = send_raw(port, b"xyz");
    assert!(
        rx.recv_timeout(Duration::from_millis(250)).is_err(),
        "rac khong duoc kich hoat callback"
    );
    assert_eq!(
        *seen.lock().expect("lock seen"),
        vec!["show".to_string(), "quit".to_string()]
    );

    // ping_show that su goi on_show.
    assert!(
        ping_show(port, Duration::from_secs(1)),
        "ping_show tren instance that phai true"
    );
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(2)).ok().as_deref(),
        Some("show")
    );
    assert_eq!(
        *seen.lock().expect("lock seen"),
        vec!["show".to_string(), "quit".to_string(), "show".to_string()]
    );

    // release: phai join luong accept, khong treo lau.
    let t0 = Instant::now();
    inst.release();
    assert!(
        t0.elapsed() < Duration::from_secs(3),
        "release khong duoc treo lau, elapsed = {:?}",
        t0.elapsed()
    );
    // Sau release: khong con ai nghe -> ping false.
    assert!(
        !ping_show(port, Duration::from_millis(500)),
        "sau release ping_show phai false"
    );
    assert!(
        rx.recv_timeout(Duration::from_millis(150)).is_err(),
        "release khong duoc kich hoat callback"
    );

    // Bind lai dung cong do phai duoc (trong 1-2s).
    let mut rebound = None;
    for _ in 0..40 {
        match SingleInstance::bind(port) {
            Ok(x) => {
                rebound = Some(x);
                break;
            }
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
    assert!(
        rebound.is_some(),
        "phai bind lai duoc cong {port} sau release"
    );
}

#[test]
fn bind_cung_cong_lan_hai_loi_va_release_khong_start() {
    let inst = SingleInstance::bind(0).expect("bind cong 0");
    let port = inst.port();
    assert!(
        SingleInstance::bind(port).is_err(),
        "dang giu cong thi bind lan hai phai loi"
    );
    // release khi chua start cung phai sach, khong treo.
    inst.release();
    let mut ok = false;
    for _ in 0..40 {
        if SingleInstance::bind(port).is_ok() {
            ok = true;
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(ok, "sau release phai bind lai duoc cong {port}");
}

#[test]
fn ping_show_voi_listener_gia() {
    // Tra "ok" -> true.
    let l = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
    let port = l.local_addr().expect("addr").port();
    let h = thread::spawn(move || {
        if let Ok((mut s, _)) = l.accept() {
            let mut buf = [0u8; 16];
            let n = s.read(&mut buf).unwrap_or(0);
            let _ = s.write_all(b"ok");
            assert_eq!(&buf[..n], b"show");
        }
    });
    assert!(ping_show(port, Duration::from_secs(1)));
    h.join().expect("thread ping ok");

    // Tra "nope" -> false.
    let l = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
    let port_nope = l.local_addr().expect("addr").port();
    let h = thread::spawn(move || {
        if let Ok((mut s, _)) = l.accept() {
            let mut buf = [0u8; 16];
            let _ = s.read(&mut buf);
            let _ = s.write_all(b"nope");
        }
    });
    assert!(!ping_show(port_nope, Duration::from_secs(1)));
    h.join().expect("thread ping nope");

    // Khong tra loi -> het timeout -> false, khong treo lau.
    let l = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
    let port_slow = l.local_addr().expect("addr").port();
    let h = thread::spawn(move || {
        if let Ok((mut s, _)) = l.accept() {
            let mut buf = [0u8; 16];
            let _ = s.read(&mut buf);
            thread::sleep(Duration::from_millis(400));
            drop(s);
        }
    });
    let t0 = Instant::now();
    assert!(!ping_show(port_slow, Duration::from_millis(150)));
    assert!(
        t0.elapsed() < Duration::from_secs(2),
        "ping_show phai ton trong timeout, elapsed = {:?}",
        t0.elapsed()
    );
    h.join().expect("thread ping slow");
}

#[test]
fn request_quit_voi_listener_gia() {
    // Listener nhan "quit" roi dong -> true (cho quat/thoat).
    let l = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
    let port = l.local_addr().expect("addr").port();
    let h = thread::spawn(move || {
        #[cfg(windows)]
        {
            // Rust cu va Python bo qua lenh moi roi dong ket noi.
            let (mut probe, _) = l.accept().expect("accept pid probe");
            probe.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut cmd = [0];
            probe.read_exact(&mut cmd).unwrap();
            assert_eq!(&cmd, b"p");
        }
        if let Ok((mut s, _)) = l.accept() {
            let mut buf = [0u8; 16];
            let n = s.read(&mut buf).unwrap_or(0);
            assert_eq!(&buf[..n], b"quit");
            drop(s);
        }
        drop(l);
    });
    let t0 = Instant::now();
    assert!(
        request_quit(port, Duration::from_secs(3)),
        "listener dong phai tra true"
    );
    assert!(
        t0.elapsed() < Duration::from_secs(3),
        "request_quit thanh cong phai tra trong ~1.4s, elapsed = {:?}",
        t0.elapsed()
    );
    h.join().expect("thread quit closes");

    // Khong co ai nghe (port vua giai phong) -> true ngay.
    let l = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
    let port_free = l.local_addr().expect("addr").port();
    drop(l);
    let t0 = Instant::now();
    assert!(
        request_quit(port_free, Duration::from_secs(3)),
        "khong co instance nao phai tra true"
    );
    // Windows thu lai SYN khi cong dong: connect loi sau ~2s chu khong ngay.
    let limit = if cfg!(windows) { 3 } else { 1 };
    assert!(
        t0.elapsed() < Duration::from_secs(limit),
        "connect loi phai tra ngay, elapsed = {:?}",
        t0.elapsed()
    );

    // Listener khong dong -> het timeout -> false.
    let l = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
    let port_stay = l.local_addr().expect("addr").port();
    l.set_nonblocking(true).expect("nonblocking");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    let h = thread::spawn(move || {
        while !stop_thread.load(Ordering::SeqCst) {
            match l.accept() {
                Ok((mut s, _)) => {
                    let mut buf = [0u8; 16];
                    let _ = s.read(&mut buf);
                }
                Err(ref e) if e.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });
    let t0 = Instant::now();
    assert!(
        !request_quit(port_stay, Duration::from_secs(1)),
        "listener con song phai tra false"
    );
    let elapsed = t0.elapsed();
    assert!(
        elapsed >= Duration::from_secs(1),
        "phai cho den het timeout, elapsed = {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(3),
        "khong duoc treo lau, elapsed = {elapsed:?}"
    );
    stop.store(true, Ordering::SeqCst);
    h.join().expect("thread quit stays");
}

#[test]
fn trigger_nho_yeu_cau_truoc_khi_gan_va_khong_phat_lai_sau_clear() {
    // Trigger la bien toan cuc: gop show + quit vao mot test de chay tuan tu.
    use astryx::app;

    // Chua gan trigger (trang thai ban dau) -> nho yeu cau, phat lai dung mot lan.
    assert!(app::request_show());
    assert!(app::request_quit());

    let show_hits = Arc::new(Mutex::new(0usize));
    let s = Arc::clone(&show_hits);
    app::install_show_trigger(Arc::new(move || {
        if let Ok(mut g) = s.lock() {
            *g += 1;
        }
    }));
    assert_eq!(dem(&show_hits), 1, "show dang cho phai phat lai dung mot lan");

    let quit_hits = Arc::new(Mutex::new(0usize));
    let q = Arc::clone(&quit_hits);
    app::install_quit_trigger(Arc::new(move || {
        if let Ok(mut g) = q.lock() {
            *g += 1;
        }
    }));
    assert_eq!(dem(&quit_hits), 1, "quit dang cho phai phat lai dung mot lan");

    // Co trigger san -> goi ngay nhu cu.
    assert!(app::request_show());
    assert!(app::request_quit());
    assert_eq!(dem(&show_hits), 2);
    assert_eq!(dem(&quit_hits), 2);

    // clear luc thoat: yeu cau den sau do khong duoc giu, cung khong phat lai.
    app::clear_show_trigger();
    app::clear_quit_trigger();
    assert!(!app::request_show());
    assert!(!app::request_quit());

    let show_late = Arc::new(Mutex::new(0usize));
    let sl = Arc::clone(&show_late);
    app::install_show_trigger(Arc::new(move || {
        if let Ok(mut g) = sl.lock() {
            *g += 1;
        }
    }));
    let quit_late = Arc::new(Mutex::new(0usize));
    let ql = Arc::clone(&quit_late);
    app::install_quit_trigger(Arc::new(move || {
        if let Ok(mut g) = ql.lock() {
            *g += 1;
        }
    }));
    assert_eq!(dem(&show_late), 0, "sau clear show khong duoc phat lai");
    assert_eq!(dem(&quit_late), 0, "sau clear quit khong duoc phat lai");

    // Trigger moi van hoat dong binh thuong.
    assert!(app::request_show());
    assert!(app::request_quit());
    assert_eq!(dem(&show_late), 1);
    assert_eq!(dem(&quit_late), 1);

    app::clear_show_trigger();
    app::clear_quit_trigger();
}

#[test]
fn chi_dung_backend_sau_khi_chiem_duoc_cong() {
    // Ban khac dang giu cong do OS chon (khong dung 47391/47392).
    let held = SingleInstance::bind(0).expect("bind cong 0");
    let port = held.port();
    held.start(|| {}, || {});

    let called = Arc::new(AtomicBool::new(false));
    let mark = Arc::clone(&called);
    let result: Result<Option<(SingleInstance, ())>, String> =
        astryx::single::acquire_and_build(
            AppMode::Trial,
            port,
            || {},
            || {},
            move || {
                mark.store(true, Ordering::SeqCst);
                Ok(())
            },
        );
    assert!(
        result.expect("khong co loi khi cong dang ban").is_none(),
        "khong duoc chiem cong dang co ban khac giu"
    );
    assert!(
        !called.load(Ordering::SeqCst),
        "khong duoc dung backend khi chua chiem duoc cong"
    );
    held.release();
}

/// Bat tay thoat that qua socket: `p` -> PID 4 byte, `q` -> `k` + goi quit.
/// Ngat giua chung (co `p` nhung khong co `q`) thi khong duoc thoat.
#[test]
fn single_instance_bat_tay_pid_roi_moi_thoat() {
    let (tx, rx) = mpsc::channel::<()>();
    let inst = SingleInstance::bind(0).expect("bind cong 0");
    inst.start(|| {}, move || {
        let _ = tx.send(());
    });
    for gui_q in [false, true] {
        let mut s = TcpStream::connect(("127.0.0.1", inst.port())).expect("ket noi");
        s.set_read_timeout(Some(Duration::from_secs(3))).expect("timeout");
        s.write_all(b"p").expect("gui p");
        let mut pid = [0u8; 4];
        s.read_exact(&mut pid).expect("doc pid");
        assert_eq!(u32::from_le_bytes(pid), std::process::id());
        if gui_q {
            s.write_all(b"q").expect("gui q");
            let mut ack = [0u8; 1];
            s.read_exact(&mut ack).expect("doc k");
            assert_eq!(&ack, b"k");
        }
        drop(s);
        let da_thoat = rx.recv_timeout(Duration::from_millis(if gui_q { 3000 } else { 500 }));
        assert_eq!(da_thoat.is_ok(), gui_q);
    }
}
