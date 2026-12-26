use std::sync::{Arc, Mutex};

use astryx_device::clock::FakeClock;
use astryx_device::fake::{FakeBulkBus, FakeBulkDevice, FakeOp, FakeReply, FakeScript};
use astryx_device::io::{DeviceKind, WriteGate};
use astryx_device::turzx::Screen;
use astryx_device::turzx_runner::{RunnerHost, StopSignal, TurzxRunner, RETRY_SECONDS};
use astryx_render::turzx::Renderer;
use serde_json::{json, Value};

struct StepOnly;

impl StopSignal for StepOnly {
    fn is_set(&self) -> bool {
        false
    }

    fn wait(&self, _: f64) {}
}

fn fake_bus(short_write: bool) -> FakeBulkBus {
    let mut ack = vec![0; 512];
    ack[0] = 10;
    ack[1] = 0xc8;
    let mut script = FakeScript::new();
    if short_write {
        script.push_write(FakeReply::ok(vec![])); // Sync day du.
        script.push_write(FakeReply::partial(511)); // Lenh dung stream cu.
    }
    // Phan hoi co san ke ca khi ghi thieu, de phat hien viec doc nham ACK cu.
    script.on_write(&[], FakeReply::ok(ack));
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::Turzx);
    FakeBulkBus::with_devices(
        gate,
        vec![FakeBulkDevice::new(0x1cbe, 0x0050, 0)
            .with_endpoints(Some(1), Some(0x81))
            .with_script(script)],
    )
}

#[test]
fn short_write_discards_connection_and_reopens_without_resending_tail() {
    let broken = fake_bus(true);
    let healthy = fake_bus(false);
    let clock = Arc::new(FakeClock::at(1_766_000_000.0));
    let logs = Arc::new(Mutex::new(Vec::<String>::new()));
    let host = RunnerHost {
        cfg_applied: Box::new(|| {
            json!({"turzx": {"enabled": true, "active": "a", "layouts": {
                "a": {"name": "A", "orient": "landscape", "widgets": [],
                      "background": {"type": "color", "value": "#102030"}}
            }}})
        }),
        cfg_draft: Box::new(|| Value::Null),
        cfg_version: None,
        feed: Box::new(|_| Ok((json!({}), json!({})))),
        screen_factory: {
            let first = Mutex::new(Some(broken.clone()));
            let healthy = healthy.clone();
            let clock = clock.clone();
            Box::new(move || {
                let bus = first
                    .lock()
                    .unwrap()
                    .take()
                    .unwrap_or_else(|| healthy.clone());
                Ok(Box::new(Screen::new(Box::new(bus), clock.clone(), 0)))
            })
        },
        log: {
            let logs = logs.clone();
            Box::new(move |line| logs.lock().unwrap().push(line.to_owned()))
        },
    };
    let runner = TurzxRunner::new(host, Renderer::new(".", "."), clock.clone());
    runner.step(&StepOnly);
    assert!(!runner.connected());
    assert_eq!(runner.info()["state"], "lost");
    let ops = broken.ops();
    let writes: Vec<_> = ops
        .iter()
        .filter_map(|op| match op {
            FakeOp::Write { data, result, .. } => Some((data.len(), result.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(writes, [(512, Ok(512)), (512, Ok(511))]);
    assert!(matches!(ops.last(), Some(FakeOp::Close { .. })));
    assert!(matches!(ops.get(ops.len() - 2), Some(FakeOp::Write { .. })));
    let log = logs.lock().unwrap();
    let lost: Vec<_> = log
        .iter()
        .filter(|line| line.contains("Mất kết nối"))
        .collect();
    assert_eq!(lost.len(), 1);
    assert!(lost[0].contains("ghi USB thiếu byte: 511 / 512 byte"));
    drop(log);

    runner.step(&StepOnly);
    assert!(healthy.ops().is_empty());
    clock.advance(RETRY_SECONDS);
    runner.step(&StepOnly);
    assert!(runner.connected());
    assert_eq!(runner.info()["state"], "ok");
}
