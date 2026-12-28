use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use astryx_core::{
    hub,
    quota::{self, DateTime, MergedCache, QuotaFs},
};
use serde_json::{json, Value};

const SERVER: &str = r"R:\test\server\state.json";
const PC: &str = r"R:\test\may-gia\state.json";
const SERVER_ALT: &str = r"S:\test\server\state.json";
const PC_ALT: &str = r"S:\test\may-gia\state.json";
const OVERRIDE: &str = "override.json";
const ROOTS: &str = r"R:\test;S:\test";
const EPOCH: i64 = 1_800_000_000;

#[derive(Default)]
struct FakeFs {
    files: HashMap<String, (f64, Vec<u8>)>,
    stats: RefCell<Vec<String>>,
    reads: RefCell<Vec<String>>,
    clock: Cell<f64>,
    read_delay: f64,
}

impl QuotaFs for FakeFs {
    fn stat_mtime(&self, path: &str) -> Option<f64> {
        self.stats.borrow_mut().push(path.to_string());
        self.files.get(path).map(|(mtime, _)| *mtime)
    }

    fn read_text(&self, path: &str) -> Option<Vec<u8>> {
        self.reads.borrow_mut().push(path.to_string());
        self.clock.set(self.clock.get() + self.read_delay);
        self.files.get(path).map(|(_, bytes)| bytes.clone())
    }
}

impl FakeFs {
    fn put(&mut self, path: &str, mtime: f64, doc: Value) {
        self.files
            .insert(path.to_string(), (mtime, serde_json::to_vec(&doc).unwrap()));
    }
}

fn time(offset: i64) -> DateTime {
    DateTime {
        secs: EPOCH + offset,
        micros: 0,
    }
}

fn doc(offset: i64, pools: &[(&str, f64)]) -> Value {
    let pools: Vec<Value> = pools
        .iter()
        .map(|(id, left)| {
            json!({
                "id": id,
                "buckets": [{"window": "5h", "remaining": left}],
            })
        })
        .collect();
    json!({"saved_at": time(offset).to_iso(), "quota": {"error": null, "data": {"pools": pools}}})
}

fn load(
    fs: &FakeFs,
    cache: &mut MergedCache,
    offset: i64,
    path: Option<&str>,
) -> (Option<Value>, Vec<String>) {
    quota::load_merged(
        path,
        &time(offset),
        Some(" MAY-GIA "),
        Some(ROOTS),
        cache,
        || offset as f64,
        fs,
    )
}

fn pool<'a>(block: &'a Value, id: &str) -> &'a Value {
    block["pools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == id)
        .unwrap()
}

fn left(block: &Value, id: &str) -> f64 {
    pool(block, id)["buckets"][0]["left"].as_f64().unwrap()
}

#[test]
fn chooses_per_pool_and_prefers_server_within_five_minutes() {
    let mut fs = FakeFs::default();
    let mut cache = MergedCache::default();
    fs.put(
        SERVER,
        1.0,
        doc(-120, &[("chatgpt", 0.25), ("gemini", 0.5), ("muse", 0.5)]),
    );
    fs.put(
        PC,
        1.0,
        doc(-180, &[("chatgpt", 0.75), ("opencode-go", 0.75)]),
    );
    let block = load(&fs, &mut cache, 0, None).0.unwrap();
    assert_eq!(left(&block, "chatgpt"), 25.0);
    assert_eq!(left(&block, "gemini"), 50.0);
    assert_eq!(left(&block, "opencode"), 75.0);
    assert_eq!(block["pools"].as_array().unwrap().len(), 3);

    for (now, saved, expected) in [(60, -60, 25.0), (480, 180, 25.0), (600, 480, 75.0)] {
        fs.put(PC, now as f64, doc(saved, &[("chatgpt", 0.75)]));
        assert_eq!(
            left(&load(&fs, &mut cache, now, None).0.unwrap(), "chatgpt"),
            expected
        );
    }
}

#[test]
fn uses_first_readable_root_and_override_is_exclusive() {
    let mut fs = FakeFs::default();
    let mut cache = MergedCache::default();
    fs.put(
        SERVER_ALT,
        1.0,
        doc(0, &[("chatgpt", 0.75), ("gemini", 0.5)]),
    );
    fs.put(PC, 1.0, doc(0, &[("chatgpt", 0.25)]));
    let block = load(&fs, &mut cache, 0, None).0.unwrap();
    assert_eq!(left(&block, "chatgpt"), 25.0);
    assert!(!fs
        .stats
        .borrow()
        .iter()
        .any(|path| path == SERVER_ALT || path == PC_ALT));

    fs.files.remove(PC);
    let block = load(&fs, &mut cache, 30, None).0.unwrap();
    assert_eq!(left(&block, "chatgpt"), 75.0);
    assert!(fs.stats.borrow().iter().any(|path| path == PC_ALT));

    fs.stats.borrow_mut().clear();
    assert!(load(&fs, &mut cache, 60, Some(OVERRIDE)).0.is_none());
    assert_eq!(&*fs.stats.borrow(), &[OVERRIDE]);
    fs.put(OVERRIDE, 1.0, doc(90, &[("chatgpt", 0.5)]));
    let block = load(&fs, &mut cache, 90, Some(OVERRIDE)).0.unwrap();
    assert_eq!(left(&block, "chatgpt"), 50.0);
    assert_eq!(block["pools"].as_array().unwrap().len(), 1);
    assert_eq!(&*fs.stats.borrow(), &[OVERRIDE, OVERRIDE]);
}

#[test]
fn ignores_failed_sections_and_accepts_claude_left_without_utilization() {
    let mut fs = FakeFs::default();
    let mut cache = MergedCache::default();
    let mut server = doc(0, &[("chatgpt", 0.5), ("gemini", 0.75)]);
    server["claude"] = json!({"error": "429", "data": null});
    server["quota"]["data"]["pools"][1]["error"] = json!("lỗi");
    let mut pc = doc(-120, &[("gemini", 0.25)]);
    pc["claude"] = json!({"error": null, "data": {"buckets": [
        {"label": "5h", "utilization": null, "left": 63}
    ]}});
    fs.put(SERVER, 1.0, server.clone());
    fs.put(PC, 1.0, pc);
    let block = load(&fs, &mut cache, 0, None).0.unwrap();
    assert_eq!(left(&block, "claude"), 63.0);
    assert_eq!(left(&block, "chatgpt"), 50.0);
    assert_eq!(left(&block, "gemini"), 25.0);

    server["claude"]["data"] = json!({"buckets": [{"label": "5h", "left": 1}]});
    server["quota"]["error"] = json!(false);
    fs.put(SERVER, 2.0, server);
    let mut cache = MergedCache::default();
    let block = load(&fs, &mut cache, 30, None).0.unwrap();
    assert_eq!(left(&block, "claude"), 63.0);
    assert_eq!(block["pools"].as_array().unwrap().len(), 2);
}

#[test]
fn remembers_per_pool_through_bad_json_and_disconnect_then_recovers() {
    let mut fs = FakeFs::default();
    let mut cache = MergedCache::default();
    fs.put(SERVER, 1.0, doc(0, &[("chatgpt", 0.25), ("gemini", 0.75)]));
    fs.put(PC, 1.0, doc(0, &[("chatgpt", 0.5)]));
    let (_, logs) = load(&fs, &mut cache, 0, None);
    assert_eq!(logs.len(), 2);
    assert!(logs
        .iter()
        .all(|log| log.contains("máy chủ") && !log.contains(ROOTS)));

    fs.put(SERVER, 2.0, doc(30, &[("chatgpt", 0.5), ("gemini", 0.75)]));
    fs.files.get_mut(SERVER).unwrap().1.truncate(12);
    fs.files.remove(PC);
    let (block, logs) = load(&fs, &mut cache, 30, None);
    let block = block.unwrap();
    assert_eq!(left(&block, "chatgpt"), 25.0);
    assert_eq!(left(&block, "gemini"), 75.0);
    assert_eq!(block["stale"], false);
    assert!(logs.iter().all(|log| log.contains("số đã nhớ")));
    fs.files.remove(SERVER);
    assert!(load(&fs, &mut cache, 60, None).1.is_empty());

    let (block, logs) = load(&fs, &mut cache, 901, None);
    assert_eq!(block.unwrap()["stale"], true);
    assert_eq!(logs.iter().filter(|msg| msg.contains("số cũ")).count(), 2);
    assert!(load(&fs, &mut cache, 1000, None).1.is_empty());

    fs.put(
        SERVER,
        3.0,
        doc(1030, &[("chatgpt", 0.5), ("gemini", 0.75)]),
    );
    let (block, logs) = load(&fs, &mut cache, 1030, None);
    let block = block.unwrap();
    assert_eq!(left(&block, "chatgpt"), 50.0);
    assert_eq!(block["stale"], false);
    assert_eq!(
        logs.iter()
            .filter(|msg| msg.contains("có lại số mới"))
            .count(),
        2
    );
    assert!(load(&fs, &mut cache, 1060, None).1.is_empty());
}

#[test]
fn expires_missing_pool_and_uses_it_again_when_file_returns() {
    let mut fs = FakeFs::default();
    let mut cache = MergedCache::default();
    let old = doc(0, &[("chatgpt", 0.25)]);
    fs.put(SERVER, 1.0, old.clone());
    assert!(load(&fs, &mut cache, 0, None).0.is_some());
    fs.files.remove(SERVER);
    assert!(load(&fs, &mut cache, 21_570, None).0.is_some());
    assert!(load(&fs, &mut cache, 21_600, None).0.is_none());
    fs.put(SERVER, 2.0, old);
    let block = load(&fs, &mut cache, 21_630, None).0.unwrap();
    assert_eq!(left(&block, "chatgpt"), 25.0);
    assert_eq!(pool(&block, "chatgpt")["stale"], true);
}

#[test]
fn keeps_readable_ten_hour_old_pools_across_calls() {
    let mut fs = FakeFs::default();
    let mut cache = MergedCache::default();
    fs.put(SERVER, 1.0, doc(-36_600, &[("chatgpt", 0.25)]));
    fs.put(PC, 1.0, doc(-36_000, &[("chatgpt", 0.75)]));
    for now in [0, 1, 30, 31, 60] {
        let block = load(&fs, &mut cache, now, None).0.unwrap();
        assert_eq!(left(&block, "chatgpt"), 75.0);
        assert_eq!(pool(&block, "chatgpt")["stale"], true);
        assert_eq!(block["stale"], true);
    }
    assert_eq!(&*fs.reads.borrow(), &[SERVER, PC]);
}

#[test]
fn exports_only_stale_pool_ids_to_hub() {
    let mut fs = FakeFs::default();
    let mut cache = MergedCache::default();
    fs.put(
        SERVER,
        1.0,
        doc(0, &[("chatgpt", 0.25), ("chatgpt-business", 0.25)]),
    );
    load(&fs, &mut cache, 0, None);
    fs.put(SERVER, 2.0, doc(901, &[("chatgpt-business", 0.75)]));
    let block = load(&fs, &mut cache, 901, None).0.unwrap();
    assert_eq!(pool(&block, "chatgpt")["stale"], true);
    assert_eq!(pool(&block, "chatgptbiz")["stale"], false);
    assert_eq!(block["stale"], false);

    let raw = json!({"quota_block": block});
    let out = hub::eval("DataFeed.build", &mut [json!({}), raw, json!(901.0)]).unwrap();
    assert_eq!(out[0]["quota_stale"], false);
    assert_eq!(out[0]["quota_stale_pools"], json!(["chatgpt"]));
    assert_eq!(out[0]["quota_chatgpt_5h"], 25.0);
    assert_eq!(out[0]["quota_chatgptbiz_5h"], 75.0);
}

#[test]
fn future_timestamp_is_stale_and_cannot_beat_a_valid_clock() {
    let mut fs = FakeFs::default();
    let mut cache = MergedCache::default();
    fs.put(
        SERVER,
        1.0,
        doc(600, &[("chatgpt", 0.25), ("gemini", 0.25)]),
    );
    fs.put(PC, 1.0, doc(-1200, &[("chatgpt", 0.75)]));
    let block = load(&fs, &mut cache, 0, None).0.unwrap();
    assert_eq!(left(&block, "chatgpt"), 75.0);
    assert_eq!(pool(&block, "gemini")["stale"], true);
    let block = load(&fs, &mut cache, 360, None).0.unwrap();
    assert_eq!(left(&block, "chatgpt"), 25.0);
    assert_eq!(pool(&block, "gemini")["stale"], false);
    assert_eq!(&*fs.reads.borrow(), &[SERVER, PC]);

    fs.put(SERVER, 2.0, doc(390, &[("chatgpt", 0.5)]));
    fs.put(PC, 2.0, doc(1_000_000, &[("chatgpt", 0.75)]));
    let block = load(&fs, &mut cache, 390, None).0.unwrap();
    assert_eq!(left(&block, "chatgpt"), 50.0);
    assert_eq!(pool(&block, "chatgpt")["stale"], false);
}

#[test]
fn caches_each_path_for_thirty_seconds_even_after_failed_reads() {
    let mut fs = FakeFs::default();
    let mut cache = MergedCache::default();
    fs.files.insert(SERVER.to_string(), (1.0, b"{".to_vec()));
    load(&fs, &mut cache, 0, None);
    assert_eq!(&*fs.stats.borrow(), &[SERVER, PC, SERVER_ALT, PC_ALT]);
    assert_eq!(&*fs.reads.borrow(), &[SERVER]);

    fs.put(SERVER, 1.0, doc(5, &[("chatgpt", 0.25)]));
    fs.put(PC, 1.0, doc(5, &[("chatgpt", 0.75)]));
    assert!(load(&fs, &mut cache, 29, None).0.is_none());
    assert_eq!(fs.stats.borrow().len(), 4);
    assert_eq!(fs.reads.borrow().len(), 1);
    assert_eq!(
        left(&load(&fs, &mut cache, 30, None).0.unwrap(), "chatgpt"),
        25.0
    );
    assert_eq!(
        &*fs.stats.borrow(),
        &[SERVER, PC, SERVER_ALT, PC_ALT, SERVER, PC]
    );
    assert_eq!(&*fs.reads.borrow(), &[SERVER, SERVER, PC]);

    load(&fs, &mut cache, 60, None);
    assert_eq!(fs.stats.borrow().len(), 8);
    assert_eq!(fs.reads.borrow().len(), 3);
}

#[test]
fn slow_failed_read_starts_the_retry_interval_after_io() {
    let mut fs = FakeFs {
        read_delay: 40.0,
        ..FakeFs::default()
    };
    fs.files.insert(OVERRIDE.to_string(), (1.0, b"{".to_vec()));
    let mut cache = MergedCache::default();
    let mut load = || {
        quota::load_merged(
            Some(OVERRIDE),
            &time(0),
            None,
            None,
            &mut cache,
            || fs.clock.get(),
            &fs,
        )
    };
    assert!(load().0.is_none());
    assert_eq!(fs.clock.get(), 40.0);
    fs.clock.set(69.0);
    assert!(load().0.is_none());
    assert_eq!(&*fs.reads.borrow(), &[OVERRIDE]);
    fs.clock.set(70.0);
    assert!(load().0.is_none());
    assert_eq!(&*fs.reads.borrow(), &[OVERRIDE, OVERRIDE]);
}
