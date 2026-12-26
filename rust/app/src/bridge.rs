//! Cau noi JS <-> Rust tuong thich pywebview 6 (`window.pywebview.api.*` + su kien `pywebviewready`).
//! Ho tro 2 kenh: WebView2 IPC (`window.ipc.postMessage`) va HTTP RPC (`POST /__rpc`, chi dung voi `--serve`).

use serde_json::Value;
use std::fmt;

/// Danh sach day du cac phuong thuc cong khai cua `AstryxJsApi` trong `astryx_api.py`.
/// Khong dung Proxy: ten la tren `window.pywebview.api` phai la `undefined`.
pub const API_METHODS: &[&str] = &[
    // Bootstrap & Polling
    "bootstrap",
    "rig_info",
    "poll",
    // Window Controls
    "win_begin_drag",
    "win_close",
    "hide_to_tray",
    "quit_app",
    // Settings
    "set_ui_theme",
    "set_ui_skin",
    "set_autostart",
    "set_close_to_tray",
    "set_ui_scale",
    "notify_theme",
    "rescan_all",
    // Update (OTA)
    "update_info",
    "update_check",
    "update_download",
    "update_cancel",
    "update_install",
    "update_set_auto",
    "update_skip",
    "get_logs",
    // Main LCD
    "mb_lcd_set_draft",
    "mb_lcd_apply",
    "mb_lcd_scan_sensors",
    "mb_lcd_pick_image",
    "mb_lcd_upload_image",
    "mb_lcd_delete_slot",
    "mb_lcd_clear_slots",
    // Main LED & RAM LED
    "led_temp_defaults",
    "led_presets",
    "led_apply_preset",
    "mb_led_save",
    "mb_led_apply",
    "mb_led_all_off",
    "mb_led_identify",
    "mb_led_detect",
    "ram_led_info",
    "ram_led_save",
    // Water cooling
    "water_info",
    "water_save",
    "water_default_curve",
    // Aqua Computer (D5 NEXT + LEAKSHIELD)
    "aqua_info",
    "aqua_set_channel",
    "aqua_set_light",
    "aqua_set_rgb",
    "aqua_restore",
    "aqua_stop_suite",
    // Main Fan
    "mb_fan_save",
    "mb_fan_apply_preset",
    "mb_fan_apply_all",
    "mb_fan_restore_all",
    "mb_fan_identify",
    // SSD & UI state
    "ssd_watch",
    "ui_state",
    "ssd_save",
    "ssd_apply",
    "mb_fan_redetect",
    // VGA LCD (giu tuong thich)
    "vga_lcd_save",
    "vga_lcd_set_mode",
    "vga_lcd_power",
    "vga_lcd_apply_dash",
    "vga_lcd_set_feed",
    "vga_lcd_apply_carousel",
    "vga_lcd_pick_file",
    "vga_lcd_upload",
    "vga_lcd_save_flash",
    "vga_lcd_recover",
    // VGA LED (giu tuong thich)
    "vga_led_save",
    "vga_led_apply",
    "vga_led_all_off",
    "vga_led_identify",
    "vga_ctl_info",
    "vga_ctl_save",
    // TURZX 5.2"
    "turzx_info",
    "turzx_save",
    "turzx_apply",
    "turzx_preview",
    "turzx_sources",
    "turzx_widget_types",
    "turzx_templates",
    "turzx_add_layout",
    "turzx_delete_layout",
    "turzx_duplicate_layout",
    "turzx_pick_file",
];

/// Kenh gui tin nhan tu JS sang Rust.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    /// Dung `window.ipc.postMessage(...)` cua wry/WebView2.
    WebViewIpc,
    /// Dung `fetch("/__rpc", ...)` khi chay `--serve` tren trinh duyet thuong.
    HttpRpc,
}

/// Dinh danh tin nhan RPC (chap nhan ca so nguyen lon hon 2^53 lan chuoi).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RpcId {
    Int(i64),
    Uint(u64),
    Str(String),
}

impl RpcId {
    /// Chuoi khoa dung chung voi bang pending trong JS.
    pub fn as_key(&self) -> String {
        match self {
            RpcId::Int(n) => n.to_string(),
            RpcId::Uint(n) => n.to_string(),
            RpcId::Str(s) => s.clone(),
        }
    }
}

impl fmt::Display for RpcId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_key())
    }
}

/// Tin nhan JS -> Rust sau khi phan tich JSON `{id, method, args}`.
#[derive(Debug, Clone, PartialEq)]
pub struct RpcRequest {
    pub id: RpcId,
    pub method: String,
    pub args: Vec<Value>,
}

/// Loi phan tich tin nhan RPC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcParseError {
    pub message: String,
}

impl fmt::Display for RpcParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RpcParseError {}

/// Phan tich tin nhan JSON `{id, method, args}` tu JS.
/// - `args` thieu hoac `null` -> mang rong.
/// - So nguyen lon hon 2^53 trong `id` hoac `args` duoc giu nguyen chinh xac.
pub fn parse_rpc_request(raw: &str) -> Result<RpcRequest, RpcParseError> {
    let val: Value = serde_json::from_str(raw).map_err(|e| RpcParseError {
        message: format!("JSON RPC khong hop le: {e}"),
    })?;
    let obj = val.as_object().ok_or_else(|| RpcParseError {
        message: "Tin nhan RPC phai la JSON object".to_string(),
    })?;

    let id = match obj.get("id") {
        Some(Value::Number(n)) => {
            if let Some(u) = n.as_u64() {
                RpcId::Uint(u)
            } else if let Some(i) = n.as_i64() {
                RpcId::Int(i)
            } else {
                return Err(RpcParseError {
                    message: "Truong `id` phai la so nguyen hoac chuoi".to_string(),
                });
            }
        }
        Some(Value::String(s)) if !s.is_empty() => RpcId::Str(s.clone()),
        _ => {
            return Err(RpcParseError {
                message: "Thieu hoac sai truong `id`".to_string(),
            })
        }
    };

    let method = match obj.get("method") {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        _ => {
            return Err(RpcParseError {
                message: "Thieu hoac sai truong `method`".to_string(),
            })
        }
    };

    let args = match obj.get("args") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(arr)) => arr.clone(),
        _ => {
            return Err(RpcParseError {
                message: "Truong `args` phai la mang JSON hoac null".to_string(),
            })
        }
    };

    Ok(RpcRequest { id, method, args })
}

/// Ma hoa chuoi thanh chuoi JS hop le, an toan voi `</script>`, U+2028, U+2029,
/// dau nhay, dau gach cheo nguoc, ky tu dieu khien va tieng Viet UTF-8.
pub fn js_string_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x08' => out.push_str("\\b"),
            '\x0C' => out.push_str("\\f"),
            // Tranh ket thuc the </script> hoac comment HTML <!-- khi nhung vao HTML/JS
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '/' => out.push_str("\\/"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Sinh doan JS tra ket qua thanh cong cho Promise dang cho tren `window.__astryxBridge`.
pub fn format_resolve_js(id: &RpcId, value: &Value) -> String {
    let json = serde_json::to_string(value).unwrap_or_else(|_| "null".to_string());
    let id_lit = js_string_literal(&id.as_key());
    let json_lit = js_string_literal(&json);
    format!(
        "window.__astryxBridge&&window.__astryxBridge.resolve({id_lit},JSON.parse({json_lit}));"
    )
}

/// Sinh doan JS tra loi (reject bang `Error` co `name` va `message`) cho Promise dang cho.
pub fn format_reject_js(id: &RpcId, name: &str, message: &str) -> String {
    let id_lit = js_string_literal(&id.as_key());
    let name_lit = js_string_literal(name);
    let msg_lit = js_string_literal(message);
    format!("window.__astryxBridge&&window.__astryxBridge.reject({id_lit},{name_lit},{msg_lit});")
}

/// Sinh doan JS tiem truoc khi trang chay, tao `window.pywebview.api` va ban `pywebviewready`.
pub fn init_script(transport: Transport) -> String {
    let methods_json = serde_json::to_string(API_METHODS).unwrap_or_else(|_| "[]".to_string());
    let send_body = match transport {
        Transport::WebViewIpc => {
            r#"
      var key = String(id);
      return new Promise(function (resolve, reject) {
        pending[key] = { resolve: resolve, reject: reject };
        try {
          var payload = stringifyPayload({ id: id, method: method, args: normArgs });
          if (!window.ipc || typeof window.ipc.postMessage !== "function") {
            throw new Error("WebView IPC khong kha dung");
          }
          window.ipc.postMessage(payload);
        } catch (e) {
          delete pending[key];
          reject(makeError((e && e.name) || "Error", (e && e.message) || String(e)));
        }
      });
"#
        }
        Transport::HttpRpc => {
            r#"
      var payload = stringifyPayload({ id: id, method: method, args: normArgs });
      return fetch("/__rpc", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: payload
      }).then(function (resp) {
        return resp.text().then(function (txt) {
          var body;
          try {
            body = JSON.parse(txt);
          } catch (_) {
            throw makeError("Error", txt || ("HTTP " + resp.status));
          }
          if (!resp.ok || !body || body.ok === false) {
            var err = (body && body.error) || {};
            throw makeError(err.name || "Error", err.message || ("HTTP " + resp.status));
          }
          return body.value;
        });
      });
"#
        }
    };

    format!(
        r#"(function () {{
  "use strict";
  if (window.__astryxBridgeInstalled) return;
  window.__astryxBridgeInstalled = true;

  var METHODS = {methods_json};
  var seq = 0;
  var pending = Object.create(null);
  var readyDispatched = false;

  function makeError(name, message) {{
    var err = new Error(message == null ? "" : String(message));
    err.name = name ? String(name) : "Error";
    return err;
  }}

  function normalizeArgs(raw) {{
    var out = [];
    for (var i = 0; i < raw.length; i++) {{
      out.push(raw[i] === undefined ? null : raw[i]);
    }}
    return out;
  }}

  function stringifyPayload(obj) {{
    return JSON.stringify(obj, function (_k, v) {{
      if (typeof v === "bigint") return Number(v);
      return v;
    }});
  }}

  function callBackend(method, rawArgs) {{
    var id = ++seq;
    var normArgs = normalizeArgs(rawArgs);
    {send_body}
  }}

  var api = {{}};
  for (var i = 0; i < METHODS.length; i++) {{
    (function (name) {{
      api[name] = function () {{
        return callBackend(name, arguments);
      }};
    }})(METHODS[i]);
  }}

  window.pywebview = window.pywebview || {{}};
  window.pywebview.api = api;

  window.__astryxBridge = {{
    resolve: function (id, value) {{
      var key = String(id);
      var entry = pending[key];
      if (!entry) return;
      delete pending[key];
      entry.resolve(value);
    }},
    reject: function (id, name, message) {{
      var key = String(id);
      var entry = pending[key];
      if (!entry) return;
      delete pending[key];
      entry.reject(makeError(name, message));
    }},
    fireReady: function () {{
      dispatchReady();
    }}
  }};

  function dispatchReady() {{
    if (readyDispatched) return;
    readyDispatched = true;
    var ev;
    if (typeof CustomEvent === "function") {{
      ev = new CustomEvent("pywebviewready");
    }} else if (typeof Event === "function") {{
      ev = new Event("pywebviewready");
    }} else {{
      ev = {{ type: "pywebviewready" }};
    }}
    if (typeof window.dispatchEvent === "function") {{
      window.dispatchEvent(ev);
    }}
  }}

  function scheduleReady() {{
    if (typeof document !== "undefined" && document && document.readyState === "loading" && typeof document.addEventListener === "function") {{
      document.addEventListener("DOMContentLoaded", function () {{
        dispatchReady();
      }}, {{ once: true }});
      if (typeof window.addEventListener === "function") {{
        window.addEventListener("load", function () {{
          dispatchReady();
        }}, {{ once: true }});
      }}
    }} else if (typeof setTimeout === "function") {{
      setTimeout(dispatchReady, 0);
    }} else {{
      Promise.resolve().then(dispatchReady);
    }}
  }}

  scheduleReady();
}})();
"#
    )
}
