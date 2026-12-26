#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Barrier;
use std::thread;
use std::time::{Duration, Instant};

use astryx_device::turzx_runner::convert_h264;

const TEST_TIMEOUT: Duration = Duration::from_secs(5);

struct Fixture {
    dir: PathBuf,
    ffmpeg: PathBuf,
    source: PathBuf,
    out: PathBuf,
}

impl Fixture {
    fn new(name: &str, body: &str) -> Self {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../target")
            .join(format!("ffmpeg-guard-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let fixture = Self {
            ffmpeg: dir.join("ffmpeg"),
            source: dir.join("source.mp4"),
            out: dir.join("video.h264"),
            dir,
        };
        fs::write(&fixture.source, b"fake video").unwrap();
        fs::write(
            &fixture.ffmpeg,
            format!(
                "#!/bin/sh\nset -eu\n\
                 for out in \"$@\"; do :; done\n\
                 case \"$out\" in *.tmp) ;; *) exit 99 ;; esac\n\
                 printf '%s\\n' \"$$\" >> \"$0.calls\"\n{body}\n"
            ),
        )
        .unwrap();
        fs::set_permissions(&fixture.ffmpeg, fs::Permissions::from_mode(0o700)).unwrap();
        fixture
    }

    fn convert(
        &self,
        timeout: Duration,
        cancelled: &dyn Fn() -> bool,
        log: &mut dyn FnMut(String),
    ) -> bool {
        convert_h264(
            &self.ffmpeg,
            self.source.to_str().unwrap(),
            &self.out,
            timeout,
            cancelled,
            log,
        )
    }

    fn calls(&self) -> String {
        fs::read_to_string(self.dir.join("ffmpeg.calls")).unwrap_or_default()
    }

    fn assert_reaped(&self) {
        let calls = self.calls();
        let pid = calls.lines().next().unwrap();
        let alive = Command::new("/bin/sh")
            .args(["-c", r#"kill -0 "$1" 2>/dev/null"#, "sh", pid])
            .status()
            .unwrap()
            .success();
        assert!(!alive, "ffmpeg van con tien trinh {pid}");
    }

    fn assert_no_temps(&self) {
        for entry in fs::read_dir(&self.dir).unwrap() {
            let entry = entry.unwrap();
            assert!(
                matches!(
                    entry.file_name().to_str(),
                    Some("ffmpeg" | "source.mp4" | "video.h264" | "ffmpeg.calls")
                ),
                "tep tam con sot: {}",
                entry.path().display()
            );
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn ffmpeg_guard_timeout_kills_reaps_and_cleans_up() {
    let fixture = Fixture::new("timeout", r#"printf partial > "$out"; exec sleep 30"#);
    let mut logs = Vec::new();
    let timeout = Duration::from_millis(350);
    let start = Instant::now();
    assert!(!fixture.convert(timeout, &|| false, &mut |msg| logs.push(msg)));
    let elapsed = start.elapsed();
    assert!(
        elapsed >= timeout && elapsed < Duration::from_secs(2),
        "{elapsed:?}"
    );
    assert!(logs.iter().any(|msg| msg.contains("quá thời hạn")));
    fixture.assert_reaped();
    assert!(!fixture.out.exists());
    fixture.assert_no_temps();
}

#[test]
fn ffmpeg_guard_failure_leaves_no_partial_cache() {
    let fixture = Fixture::new(
        "failure",
        r#"printf partial > "$out"
           printf 'first line\nlast failure\n' >&2
           exit 7"#,
    );
    let mut logs = Vec::new();
    assert!(!fixture.convert(TEST_TIMEOUT, &|| false, &mut |msg| logs.push(msg)));
    assert!(logs.iter().any(|msg| msg.contains("last failure")));
    assert!(!fixture.out.exists());
    fixture.assert_no_temps();
}

#[test]
fn ffmpeg_guard_stderr_flood_does_not_block() {
    let fixture = Fixture::new(
        "stderr",
        r#"i=0
           while [ "$i" -lt 20000 ]; do
               printf '%s\n' 'abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789' >&2
               i=$((i + 1))
           done
           printf complete > "$out""#,
    );
    assert!(fixture.convert(TEST_TIMEOUT, &|| false, &mut |msg| panic!("{msg}")));
    assert_eq!(fs::read(&fixture.out).unwrap(), b"complete");
    fixture.assert_no_temps();
}

#[test]
fn ffmpeg_guard_concurrent_requests_share_conversion() {
    let fixture = Fixture::new(
        "concurrent",
        r#"printf partial > "$out"; sleep 0.3; printf complete > "$out""#,
    );
    let start = Barrier::new(3);
    thread::scope(|scope| {
        let convert = || {
            start.wait();
            assert!(fixture.convert(TEST_TIMEOUT, &|| false, &mut |msg| panic!("{msg}")));
            assert_eq!(fs::read(&fixture.out).unwrap(), b"complete");
        };
        let first = scope.spawn(convert);
        let second = scope.spawn(convert);
        start.wait();
        first.join().unwrap();
        second.join().unwrap();
    });
    assert_eq!(fixture.calls().lines().count(), 1);
    fixture.assert_no_temps();
}

#[test]
fn ffmpeg_guard_stop_cancels_running_child() {
    let fixture = Fixture::new("stop", r#"printf partial > "$out"; exec sleep 30"#);
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        let worker = scope.spawn(|| {
            fixture.convert(TEST_TIMEOUT, &|| stop.load(Ordering::SeqCst), &mut |_| {})
        });
        let waiting = Instant::now();
        while fixture.calls().trim().is_empty() {
            assert!(waiting.elapsed() < Duration::from_secs(2));
            thread::sleep(Duration::from_millis(5));
        }
        assert!(!fixture.out.exists());
        let start = Instant::now();
        stop.store(true, Ordering::SeqCst);
        assert!(!worker.join().unwrap());
        assert!(start.elapsed() < Duration::from_secs(2));
    });
    fixture.assert_reaped();
    assert!(!fixture.out.exists());
    fixture.assert_no_temps();
}
