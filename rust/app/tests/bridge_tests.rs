//! Kiem thu cau noi JS <-> Rust:
//! - Danh sach phuong thuc khop tuyet doi voi `AstryxJsApi` doc truc tiep tu `astryx_api.py`.
//! - Phan tich RPC voi so nguyen > 2^53, null, thieu args.
//! - Chay doan JS cau noi bang `node` voi `window` gia: resolve, reject, chuoi kho, pywebviewready truoc/sau.

use astryx::bridge::{
    self, format_reject_js, format_resolve_js, init_script, parse_rpc_request, RpcId, Transport,
    API_METHODS,
};
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

/// Doc `astryx_api.py` va trich danh sach phuong thuc cong khai cua `class AstryxJsApi`.
fn extract_astryx_js_api_methods() -> Vec<String> {
    let src = fs::read_to_string(repo_root().join("astryx_api.py")).expect("doc astryx_api.py");
    let mut in_class = false;
    let mut methods = Vec::new();
    for line in src.lines() {
        let trimmed_end = line.trim_end();
        if !in_class {
            if trimmed_end.starts_with("class AstryxJsApi") {
                in_class = true;
            }
            continue;
        }
        // Ra khoi class khi gap dinh nghia o cot 0 (khac dong trong/comment)
        if !trimmed_end.is_empty()
            && !trimmed_end.starts_with(' ')
            && !trimmed_end.starts_with('\t')
            && !trimmed_end.starts_with('#')
        {
            break;
        }
        // Phuong thuc truc tiep cua class co thut le 4 dau cach
        if let Some(rest) = trimmed_end.strip_prefix("    def ") {
            if let Some(name) = rest.split('(').next() {
                let name = name.trim();
                if !name.is_empty() && !name.starts_with('_') {
                    methods.push(name.to_string());
                }
            }
        }
    }
    methods
}

#[test]
fn bridge_methods_match_astryx_js_api_exactly() {
    let py_methods = extract_astryx_js_api_methods();
    assert_eq!(py_methods.len(), 85, "số hàm công khai của AstryxJsApi");
    let rust_methods: Vec<String> = API_METHODS.iter().map(|s| (*s).to_string()).collect();
    assert_eq!(
        rust_methods, py_methods,
        "API_METHODS phai khop chinh xac voi phuong thuc cong khai cua AstryxJsApi"
    );
}

#[test]
fn rpc_parse_handles_large_ints_null_and_missing_args() {
    // So nguyen vuot 2^53 (9007199254740993) + null + u64::MAX
    let raw = r#"{"id":9007199254740993,"method":"mb_fan_save","args":[9007199254740993, null, -9007199254740993]}"#;
    let req = parse_rpc_request(raw).expect("parse RPC so lon");
    assert_eq!(req.id, RpcId::Uint(9007199254740993));
    assert_eq!(req.method, "mb_fan_save");
    assert_eq!(req.args.len(), 3);
    assert_eq!(req.args[0].as_u64(), Some(9007199254740993));
    assert!(req.args[1].is_null());
    assert_eq!(req.args[2].as_i64(), Some(-9007199254740993));

    // Thieu args hoac args=null
    let r2 = parse_rpc_request(r#"{"id":1,"method":"bootstrap"}"#).unwrap();
    assert!(r2.args.is_empty());
    let r3 = parse_rpc_request(r#"{"id":"abc","method":"poll","args":null}"#).unwrap();
    assert_eq!(r3.id, RpcId::Str("abc".to_string()));
    assert!(r3.args.is_empty());

    // Loi cu phap / thieu method
    assert!(parse_rpc_request(r#"{"id":1}"#).is_err());
    assert!(parse_rpc_request(r#"not json"#).is_err());
}

#[test]
fn js_reply_escapes_tricky_sequences() {
    let tricky = "</script><SCRIPT>\"'\\\u{2028}\u{2029}Tiếng Việt có dấu\n\r\t";
    let res_js = format_resolve_js(&RpcId::Uint(1), &json!({"s": tricky, "n": null}));
    assert!(!res_js.contains("</script>"));
    assert!(!res_js.contains("<SCRIPT>"));
    assert!(!res_js.contains('\u{2028}'));
    assert!(!res_js.contains('\u{2029}'));

    let rej_js = format_reject_js(&RpcId::Uint(2), "ValueError", tricky);
    assert!(!rej_js.contains("</script>"));
    assert!(!rej_js.contains('\u{2028}'));
    assert!(!rej_js.contains('\u{2029}'));
}

#[test]
fn bridge_runs_in_node_for_resolve_reject_tricky_strings_and_ready_ordering() {
    let init_ipc = init_script(Transport::WebViewIpc);
    let init_http = init_script(Transport::HttpRpc);

    let tricky_val = json!({
        "text": "</script>\"'\\\u{2028}\u{2029}Tiếng Việt có dấu\n\t",
        "nil": null,
        "big": 9007199254740993u64
    });
    let resolve_tricky = format_resolve_js(&RpcId::Uint(1), &tricky_val);
    let reject_tricky = format_reject_js(
        &RpcId::Uint(2),
        "ValueError",
        "Lỗi </script> \"nháy\" 'đơn' \u{2028} \u{2029} \\path",
    );
    let resolve_missing_args = format_resolve_js(&RpcId::Uint(3), &json!({"ok": true}));

    let harness = format!(
        r#"
const vm = require("vm");
const assert = require("assert");

const INIT_IPC = {init_ipc_lit};
const INIT_HTTP = {init_http_lit};
const RESOLVE_1 = {res1_lit};
const REJECT_2 = {rej2_lit};
const RESOLVE_3 = {res3_lit};

function makeWindow(readyState) {{
  const winListeners = Object.create(null);
  const docListeners = Object.create(null);
  const sent = [];
  const win = {{
    ipc: {{ postMessage(msg) {{ sent.push(msg); }} }},
    addEventListener(ev, fn) {{
      (winListeners[ev] = winListeners[ev] || []).push(fn);
    }},
    dispatchEvent(ev) {{
      const list = (winListeners[ev.type] || []).slice();
      for (const fn of list) fn(ev);
    }},
    setTimeout,
    clearTimeout,
    Promise,
    Error,
    Object,
    JSON,
    String,
    Number,
  }};
  const doc = {{
    readyState,
    addEventListener(ev, fn) {{
      (docListeners[ev] = docListeners[ev] || []).push(fn);
    }},
    fire(ev) {{
      const list = (docListeners[ev] || []).slice();
      docListeners[ev] = [];
      for (const fn of list) fn({{ type: ev }});
    }}
  }};
  win.window = win;
  win.document = doc;
  return {{ win, doc, sent }};
}}

(async () => {{
  // 1) Truong hop pywebviewready den SAU khi app.js gan listener (document.readyState === "loading")
  {{
    const {{ win, doc, sent }} = makeWindow("loading");
    const ctx = vm.createContext(win);
    vm.runInContext(INIT_IPC, ctx);

    assert.strictEqual(typeof win.pywebview.api.bootstrap, "function");
    assert.strictEqual(win.pywebview.api.unknown_fake_name, undefined, "khong duoc dung Proxy");

    let readyCount = 0;
    win.addEventListener("pywebviewready", () => {{ readyCount += 1; }});
    assert.strictEqual(readyCount, 0, "chua ban ready khi DOM dang loading");
    doc.readyState = "interactive";
    doc.fire("DOMContentLoaded");
    assert.strictEqual(readyCount, 1, "phai ban pywebviewready sau DOMContentLoaded");

    // Test resolve + chuoi kho + so lon + null
    const p1 = win.pywebview.api.bootstrap("hello", undefined, null);
    assert.strictEqual(sent.length, 1);
    const req1 = JSON.parse(sent[0]);
    assert.strictEqual(req1.id, 1);
    assert.strictEqual(req1.method, "bootstrap");
    assert.deepStrictEqual(req1.args, ["hello", null, null]);
    vm.runInContext(RESOLVE_1, ctx);
    const out1 = await p1;
    assert.strictEqual(out1.text, "</script>\"'\\\u2028\u2029Tiếng Việt có dấu\n\t");
    assert.strictEqual(out1.nil, null);
    assert.strictEqual(typeof out1.big, "number");

    // Test reject -> Error co name va message
    const p2 = win.pywebview.api.poll();
    vm.runInContext(REJECT_2, ctx);
    let caught = null;
    try {{
      await p2;
    }} catch (e) {{
      caught = e;
    }}
    assert(caught instanceof win.Error, "reject phai la Error");
    assert.strictEqual(caught.name, "ValueError");
    assert.strictEqual(caught.message, "Lỗi </script> \"nháy\" 'đơn' \u2028 \u2029 \\path");

    // Test thieu tham so
    const p3 = win.pywebview.api.mb_led_apply();
    const req3 = JSON.parse(sent[2]);
    assert.deepStrictEqual(req3.args, []);
    vm.runInContext(RESOLVE_3, ctx);
    assert.deepStrictEqual(await p3, {{ ok: true }});
  }}

  // 2) Truong hop su kien ready da ban TRUOC khi app.js chay (app.js kiem apiReady() + tryInit())
  {{
    const {{ win }} = makeWindow("complete");
    const ctx = vm.createContext(win);
    let earlyHits = 0;
    win.addEventListener("pywebviewready", () => {{ earlyHits += 1; }});
    vm.runInContext(INIT_IPC, ctx);
    await new Promise((r) => setTimeout(r, 20));
    assert.strictEqual(earlyHits, 1, "su kien ready phai da ban");
    // Mo phong app.js nap muon sau khi pywebviewready da ban
    const apiReady = !!(win.pywebview && win.pywebview.api && typeof win.pywebview.api.bootstrap === "function");
    assert.strictEqual(apiReady, true, "app.js nap muon van phai thay apiReady() === true");
  }}

  // 3) Kiem tra Transport::HttpRpc (che do --serve) voi fetch gia
  {{
    const {{ win }} = makeWindow("complete");
    win.fetch = async (url, opts) => {{
      assert.strictEqual(url, "/__rpc");
      assert.strictEqual(opts.method, "POST");
      const req = JSON.parse(opts.body);
      if (req.method === "poll") {{
        return {{
          ok: true,
          status: 200,
          async text() {{ return JSON.stringify({{ ok: true, value: {{ cpu_temp: 55 }} }}); }}
        }};
      }}
      return {{
        ok: true,
        status: 200,
        async text() {{ return JSON.stringify({{ ok: false, error: {{ name: "KeyError", message: "Khong co" }} }}); }}
      }};
    }};
    const ctx = vm.createContext(win);
    vm.runInContext(INIT_HTTP, ctx);
    const val = await win.pywebview.api.poll();
    assert.deepStrictEqual(val, {{ cpu_temp: 55 }});
    let err = null;
    try {{
      await win.pywebview.api.rig_info();
    }} catch (e) {{
      err = e;
    }}
    assert(err instanceof win.Error);
    assert.strictEqual(err.name, "KeyError");
    assert.strictEqual(err.message, "Khong co");
  }}

  console.log("NODE_BRIDGE_OK");
}})().catch((e) => {{
  console.error(e);
  process.exit(1);
}});
"#,
        init_ipc_lit = bridge::js_string_literal(&init_ipc),
        init_http_lit = bridge::js_string_literal(&init_http),
        res1_lit = bridge::js_string_literal(&resolve_tricky),
        rej2_lit = bridge::js_string_literal(&reject_tricky),
        res3_lit = bridge::js_string_literal(&resolve_missing_args),
    );

    let out = Command::new("node")
        .arg("-e")
        .arg(&harness)
        .output()
        .expect("chay node kiem tra cau noi JS");
    assert!(
        out.status.success(),
        "node that bai:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("NODE_BRIDGE_OK"));
}

#[test]
fn no_unwrap_or_expect_in_app_http_api_bridge_sources() {
    let root = repo_root();
    for rel in [
        "rust/app/src/http.rs",
        "rust/app/src/api.rs",
        "rust/app/src/bridge.rs",
    ] {
        let src = fs::read_to_string(root.join(rel)).expect("doc ma nguon");
        for (idx, line) in src.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            assert!(
                !trimmed.contains(".unwrap()"),
                "{rel}:{} con dung .unwrap()",
                idx + 1
            );
            assert!(
                !trimmed.contains(".expect("),
                "{rel}:{} con dung .expect(",
                idx + 1
            );
        }
        // Neu co dung .lock() thi phai phuc hoi khoa nhiem doc bang into_inner()
        if src.contains(".lock()") {
            assert!(
                src.contains("into_inner()"),
                "{rel} co .lock() nhung chua xu ly nhiem doc bang into_inner()"
            );
        }
    }
}
