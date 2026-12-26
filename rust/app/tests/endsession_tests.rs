use astryx::window_state::{endsession_action, EndSessionAction, WindowExit};

#[test]
fn endsession_decision() {
    use EndSessionAction::{Forward, Ignore, RequestQuit};

    for (busy, quitting, requested, expected) in [
        (false, false, false, Forward),
        (false, false, true, Forward),
        (false, true, false, Ignore),
        (false, true, true, Ignore),
        (true, false, false, RequestQuit),
        (true, false, true, Ignore),
        (true, true, false, Ignore),
        (true, true, true, Ignore),
    ] {
        assert_eq!(endsession_action(busy, quitting, requested), expected);
    }
}

#[test]
fn endsession_cleanup_once_and_latch_afterwards() {
    let exit = WindowExit::default();
    let done = exit.latch();
    let mut posted = 0;
    exit.request(|| posted += 1);
    exit.request(|| posted += 1);
    assert_eq!(posted, 1);
    assert_eq!(exit.endsession_action(true), EndSessionAction::Ignore);

    let mut cleanups = 0;
    exit.run(|| {
        cleanups += 1;
        assert!(!done.is_done());
        assert_eq!(exit.endsession_action(false), EndSessionAction::Ignore);
        exit.run(|| panic!("Dọn dẹp lồng nhau"));
        exit.request(|| panic!("Đã bắt đầu thoát"));
        assert!(!done.is_done());
    });
    assert!(done.is_done());
    exit.run(|| cleanups += 1);
    assert_eq!(cleanups, 1);
}

#[cfg(windows)]
mod windows {
    use super::*;
    use astryx::win::endsession::EndSessionHook;
    use std::env;
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::path::Path;
    use std::process::Command;
    use std::ptr;
    use std::sync::{mpsc, Arc};
    use std::thread;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
    use tao::event::{Event, StartCause};
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use tao::platform::run_return::EventLoopExtRunReturn;
    use tao::platform::windows::EventLoopBuilderExtWindows;
    use windows_sys::Win32::Foundation::{HWND, TRUE, WPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        PeekMessageW, SendMessageW, MSG, PM_NOREMOVE, PM_QS_SENDMESSAGE, WM_ENDSESSION,
    };

    const CHILD_MODE: &str = "ASTRYX_ENDSESSION_TEST_MODE";
    const MARKER_PATH: &str = "ASTRYX_ENDSESSION_TEST_MARKER";

    enum TestEvent {
        Busy,
        Quit,
    }

    fn run_child(mode: &str, marker: &Path) {
        let busy = match mode {
            "idle" => false,
            "busy" => true,
            _ => panic!("Chế độ tiến trình con không hợp lệ"),
        };
        let mut event_loop = EventLoopBuilder::<TestEvent>::with_user_event()
            .with_any_thread(true)
            .build();
        let proxy = event_loop.create_proxy();
        let exit = Arc::new(WindowExit::default());
        let hook = EndSessionHook::install(Arc::clone(&exit), {
            let proxy = proxy.clone();
            move || {
                let _ = proxy.send_event(TestEvent::Quit);
            }
        })
        .expect("Không cài được subclass trên cửa sổ tao");

        let hwnd = hook.hwnd() as isize;
        let (send_now, ready) = mpsc::channel();
        let (sent, wait_sent) = mpsc::channel();
        let sender = thread::spawn(move || {
            ready.recv().unwrap();
            // SAFETY: cua so tao con song tren luong dang chay event loop.
            unsafe { SendMessageW(hwnd as HWND, WM_ENDSESSION, TRUE as WPARAM, 0) };
            let _ = sent.send(());
        });

        let done = exit.latch();
        let clean_up = |source: &str| {
            exit.run(|| {
                assert!(!done.is_done());
                // SAFETY: gui lap long tren cung luong khi cua so tao con song.
                unsafe { SendMessageW(hook.hwnd(), WM_ENDSESSION, TRUE as WPARAM, 0) };
                thread::sleep(Duration::from_millis(500));
                let mut file = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(marker)
                    .unwrap();
                writeln!(file, "{source}").unwrap();
            });
            assert!(done.is_done());
        };

        let code = event_loop.run_return(|event, _, flow| {
            let _busy = hook.enter();
            match event {
                Event::NewEvents(StartCause::Init) => {
                    *flow = ControlFlow::Wait;
                    if busy {
                        assert!(proxy.send_event(TestEvent::Busy).is_ok());
                    } else {
                        send_now.send(()).unwrap();
                    }
                }
                Event::UserEvent(TestEvent::Busy) => {
                    send_now.send(()).unwrap();
                    // Dispatch tin gui dong bo trong handler, giu lai tin Quit da post.
                    let mut msg = MSG::default();
                    loop {
                        match wait_sent.try_recv() {
                            Ok(()) => break,
                            Err(mpsc::TryRecvError::Disconnected) => panic!("Luồng gửi đã dừng"),
                            Err(mpsc::TryRecvError::Empty) => {}
                        }
                        // SAFETY: buffer hop le, chi xu ly tin gui toi luong hien tai.
                        unsafe {
                            PeekMessageW(
                                &mut msg,
                                ptr::null_mut(),
                                0,
                                0,
                                PM_NOREMOVE | PM_QS_SENDMESSAGE,
                            );
                        }
                        thread::sleep(Duration::from_millis(1));
                    }
                    assert!(!done.is_done());
                }
                Event::UserEvent(TestEvent::Quit) => {
                    clean_up("quit");
                    *flow = ControlFlow::Exit;
                }
                Event::LoopDestroyed => {
                    clean_up("loop destroyed");
                }
                _ => {}
            }
        });
        assert_eq!(code, 0);
        assert!(busy, "tao phải thoát tiến trình khi nhận tin lúc rảnh");
        sender.join().unwrap();
        // SAFETY: EventLoop chua drop, nhung tao da go handler sau run_return.
        unsafe { SendMessageW(hook.hwnd(), WM_ENDSESSION, TRUE as WPARAM, 0) };
        writeln!(OpenOptions::new().append(true).open(marker).unwrap(), "returned").unwrap();
    }

    #[test]
    fn endsession_tao_child() {
        if let Ok(mode) = env::var(CHILD_MODE) {
            let marker = env::var_os(MARKER_PATH).unwrap();
            run_child(&mode, Path::new(&marker));
        }
    }

    #[test]
    fn endsession_tao_idle_and_busy() {
        for (mode, expected) in [("idle", "loop destroyed\n"), ("busy", "quit\nreturned\n")] {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir =
                env::temp_dir().join(format!("astryx-endsession-{}-{stamp}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            let marker = dir.join("done");
            let mut child = Command::new(env::current_exe().unwrap())
                .args(["--exact", "windows::endsession_tao_child", "--nocapture"])
                .env(CHILD_MODE, mode)
                .env(MARKER_PATH, &marker)
                .spawn()
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(20);
            let status = loop {
                if let Some(status) = child.try_wait().unwrap() {
                    break Some(status);
                }
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    child.wait().unwrap();
                    break None;
                }
                thread::sleep(Duration::from_millis(20));
            };
            let contents = fs::read_to_string(&marker);
            fs::remove_dir_all(dir).unwrap();
            let status = status.unwrap_or_else(|| panic!("Tiến trình con {mode} quá hạn 20 giây"));
            assert_eq!(status.code(), Some(0), "{mode}: {status}");
            assert_eq!(contents.unwrap(), expected, "{mode}");
        }
    }
}
