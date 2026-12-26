//! Kiem thu MockBackend:
//! - Moi phuong thuc ma `web/app.js` goi deu co trong `MockBackend`.
//! - Moi phuong thuc trong `API_METHODS` deu duoc xu ly.
//! - Cac phuong thuc ghi/luu nho thay doi trong RAM, khong ghi dia.

use astryx::api::{Backend, MockBackend};
use astryx::bridge::API_METHODS;
use serde_json::json;
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn load_mock() -> MockBackend {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/ui.json");
    MockBackend::from_file(&fixture).expect("doc fixtures/ui.json")
}

/// Quet `web/app.js` lay tat ca ten phuong thuc duoc goi qua `api().<fn>`, `turzxApiFn("<fn>")`,
/// `otaApi("<fn>")`, `aquaApi("<fn>")`.
fn extract_js_called_methods() -> BTreeSet<String> {
    let js = fs::read_to_string(repo_root().join("web/app.js")).expect("doc web/app.js");
    let mut out = BTreeSet::new();

    // 1) api().<ident>
    let mut rest = js.as_str();
    while let Some(pos) = rest.find("api().") {
        let after = &rest[pos + "api().".len()..];
        let ident: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if !ident.is_empty() {
            out.insert(ident);
        }
        rest = after;
    }

    // 2) turzxApiFn("..."), otaApi("..."), aquaApi("...")
    for prefix in ["turzxApiFn(\"", "otaApi(\"", "aquaApi(\""] {
        let mut r = js.as_str();
        while let Some(pos) = r.find(prefix) {
            let after = &r[pos + prefix.len()..];
            if let Some(end) = after.find('"') {
                let ident = &after[..end];
                if !ident.is_empty() {
                    out.insert(ident.to_string());
                }
            }
            r = after;
        }
    }

    out
}

#[test]
fn every_method_called_by_app_js_exists_in_mock_backend() {
    let called = extract_js_called_methods();
    assert!(
        called.len() >= 55,
        "trich duoc qua it phuong thuc tu web/app.js: {}",
        called.len()
    );

    let mock = load_mock();
    for name in &called {
        let res = mock.call(name, &[]);
        if let Err(ref e) = res {
            assert_ne!(
                e.name, "AttributeError",
                "phuong thuc `{name}` duoc web/app.js goi nhung thieu trong MockBackend"
            );
        }
    }

    // Kiem tra moi phuong thuc trong API_METHODS
    assert_eq!(API_METHODS.len(), 85);
    for &name in API_METHODS {
        let res = mock.call(name, &[]);
        if let Err(ref e) = res {
            assert_ne!(
                e.name, "AttributeError",
                "phuong thuc `{name}` trong API_METHODS thieu trong MockBackend"
            );
        }
    }

    // Phuong thuc khong ton tai phai bao loi AttributeError
    let unknown = mock.call("khong_ton_tai_xyz", &[]).unwrap_err();
    assert_eq!(unknown.name, "AttributeError");
}

#[test]
fn mock_backend_remembers_mutations_in_ram() {
    let mock = load_mock();

    // Bootstrap & poll co du du lieu cac tab
    let boot = mock.call("bootstrap", &[]).unwrap();
    assert_eq!(boot["app"]["name"], "Astryx");
    assert_eq!(boot["telemetry"]["fan_snap"].as_array().unwrap().len(), 7);

    // Doi skin & theme trong RAM
    let r = mock.call("set_ui_skin", &[json!("glacial")]).unwrap();
    assert_eq!(r["ok"], true);
    let r = mock.call("set_ui_theme", &[json!("light")]).unwrap();
    assert_eq!(r["ok"], true);
    let boot2 = mock.call("bootstrap", &[]).unwrap();
    assert_eq!(boot2["cfg"]["ui_skin"], "glacial");
    assert_eq!(boot2["cfg"]["ui_theme"], "light");

    // SSD watch va tab RAM bat/tat du lieu trong poll()
    assert!(mock.call("poll", &[]).unwrap()["ssd"].is_null());
    mock.call("ssd_watch", &[json!(true)]).unwrap();
    let poll_ssd = mock.call("poll", &[]).unwrap();
    assert_eq!(poll_ssd["ssd"]["drives"].as_array().unwrap().len(), 2);

    assert!(poll_ssd["ram"].is_null());
    mock.call("ui_state", &[json!("mb"), json!("ram")]).unwrap();
    let poll_ram = mock.call("poll", &[]).unwrap();
    assert_eq!(poll_ram["ram"]["sticks"].as_array().unwrap().len(), 2);

    // Aqua: set_channel -> aqua_info doi -> aqua_restore ve goc
    let aq0 = mock.call("aqua_info", &[json!(false)]).unwrap();
    let orig_pct = aq0["d5"]["pump"]["pct"].clone();
    let r = mock
        .call("aqua_set_channel", &[json!("pump"), json!({"mode": "manual", "pct": 82.0})])
        .unwrap();
    assert_eq!(r["ok"], true);
    assert_eq!(r["d5"]["pump"]["pct"], json!(82.0));
    let r = mock.call("aqua_restore", &[json!("d5")]).unwrap();
    assert_eq!(r["ok"], true);
    assert_eq!(r["d5"]["pump"]["pct"], orig_pct);

    // Main fan preset & restore
    let f = mock.call("mb_fan_apply_preset", &[json!("quiet")]).unwrap();
    assert_eq!(f["ok"], true);
    assert_eq!(f["mb_fan"]["preset"], "quiet");
    let f2 = mock.call("mb_fan_restore_all", &[]).unwrap();
    assert_eq!(f2["ok"], true);
    assert_eq!(f2["mb_fan"]["preset"], "bios");

    // Main LED preset + RAM LED save
    let lp = mock.call("led_apply_preset", &[json!("rog_glacial")]).unwrap();
    assert_eq!(lp["ok"], true);
    assert_eq!(lp["mb_led"]["sync"], true);
    let rl = mock.call("ram_led_save", &[json!({"brightness": 60})]).unwrap();
    assert_eq!(rl["ok"], true);
    assert_eq!(rl["ram_led"]["brightness"], 60);

    // TURZX them / nhan ban / xoa bo cuc + preview
    let add = mock
        .call("turzx_add_layout", &[json!("game"), json!("Bo cuc test")])
        .unwrap();
    assert_eq!(add["ok"], true);
    let new_id = add["id"].as_str().unwrap().to_string();
    let prev = mock.call("turzx_preview", &[json!(&new_id)]).unwrap();
    assert_eq!(prev["ok"], true);
    assert!(prev["png"].as_str().unwrap().starts_with("data:image/png;base64,"));

    let dup = mock.call("turzx_duplicate_layout", &[json!(&new_id)]).unwrap();
    assert_eq!(dup["ok"], true);
    let dup_id = dup["id"].as_str().unwrap().to_string();
    assert_eq!(
        mock.call("turzx_delete_layout", &[json!(&dup_id)]).unwrap()["ok"],
        true
    );
    assert_eq!(
        mock.call("turzx_delete_layout", &[json!(&new_id)]).unwrap()["ok"],
        true
    );

    // Legacy VGA tra loi an toan dung ban goc
    let legacy = mock.call("vga_lcd_set_mode", &[json!(1)]).unwrap();
    assert_eq!(legacy["ok"], false);
    assert!(legacy["error"].as_str().unwrap().contains("TURZX"));
}

#[test]
fn logs_keep_at_most_160_newest_entries() {
    let mock = load_mock();
    for i in 0..200 {
        let br = i % 101;
        let r = mock
            .call("mb_lcd_apply", &[json!({"brightness": br})])
            .unwrap();
        assert_eq!(r["ok"], true);
    }
    let res = mock.call("get_logs", &[]).unwrap();
    assert_eq!(res["ok"], true);
    let logs = res["logs"].as_array().unwrap();
    assert_eq!(logs.len(), 160, "nhat ky phai giu toi da 160 dong");
    // Dong cuoi cung phai tu lan goi thu 199 (brightness = 199 % 101 = 98)
    assert!(
        logs.last().unwrap().as_str().unwrap().contains("98%"),
        "dong moi nhat phai o cuoi: {:?}",
        logs.last()
    );
    // Dong dau tien phai tu lan goi thu 40 (brightness = 40), khong phai dong khoi dong ban dau
    assert!(
        logs.first().unwrap().as_str().unwrap().contains("40%"),
        "dong cu nhat con lai phai la dong thu 40: {:?}",
        logs.first()
    );

    // Fixture ban dau co > 160 dong cung phai cat con 160 dong moi nhat
    let many_logs: Vec<String> = (0..185).map(|i| format!("[12:00:00] dong {i}")).collect();
    let custom = MockBackend::from_value(json!({
        "bootstrap": {"cfg": {}},
        "get_logs": {"ok": true, "logs": many_logs}
    }))
    .unwrap();
    let res2 = custom.call("get_logs", &[]).unwrap();
    let logs2 = res2["logs"].as_array().unwrap();
    assert_eq!(logs2.len(), 160);
    assert_eq!(logs2.first().unwrap(), "[12:00:00] dong 25");
    assert_eq!(logs2.last().unwrap(), "[12:00:00] dong 184");
}

#[test]
fn update_install_mb_lcd_upload_and_turzx_add_layout_match_python() {
    let mock = load_mock();

    // 1) update_install khi idle phai tra du dict trang thai nhu ota.Updater.install()
    let info = mock.call("update_info", &[]).unwrap();
    let inst = mock.call("update_install", &[]).unwrap();
    assert_eq!(inst, info, "update_install khi chua ready phai tra du dict trang thai");
    for key in [
        "ok",
        "state",
        "current",
        "latest",
        "tag",
        "name",
        "notes",
        "published_at",
        "url",
        "size",
        "progress",
        "error",
        "checked_at",
        "auto_check",
        "skip_version",
    ] {
        assert!(inst.get(key).is_some(), "update_install thieu truong {key}");
    }

    // 2) mb_lcd_upload_image dat mode=2 (MODE_SLOT), mode_index=slot, used_slots, mb_draft
    let up = mock
        .call(
            "mb_lcd_upload_image",
            &[json!({
                "path": "/fake/wall.png",
                "fit": "contain",
                "rotate": 90,
                "quality": 85,
                "slot": 5
            })],
        )
        .unwrap();
    assert_eq!(up["ok"], true);
    let boot = mock.call("bootstrap", &[]).unwrap();
    assert_eq!(boot["cfg"]["mode"], 2, "mode phai dat thanh MODE_SLOT (2)");
    assert_eq!(boot["cfg"]["mode_index"], 5, "mode_index phai bang slot");
    assert_eq!(boot["mb_draft"]["mode"], 2);
    assert_eq!(boot["mb_draft"]["mode_index"], 5);
    assert_eq!(boot["mb_draft"]["image_path"], "/fake/wall.png");
    let used: Vec<i64> = boot["used_slots"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_i64())
        .collect();
    assert!(used.contains(&5), "used_slots phai chua slot 5: {used:?}");
    let mut sorted = used.clone();
    sorted.sort_unstable();
    assert_eq!(used, sorted, "used_slots phai duoc sap xep");

    // 3) turzx_add_layout lay tu mau goc, khong lay tu bo cuc dang sua trong cfg
    let orig_game = boot["cfg"]["turzx"]["layouts"]["game"].clone();
    let orig_widgets_len = orig_game["widgets"].as_array().unwrap().len();
    assert!(orig_widgets_len > 0, "mau game goc phai co widget");

    // Sua bo cuc "game" trong cfg thanh rong va doi ten
    let save_res = mock
        .call(
            "turzx_save",
            &[json!({
                "layouts": {
                    "game": {
                        "name": "Game da sua",
                        "orient": "landscape",
                        "background": {"type": "color", "value": "#000000"},
                        "widgets": []
                    }
                }
            })],
        )
        .unwrap();
    assert_eq!(save_res["ok"], true);

    // Them bo cuc moi tu mau "game" -> phai lay mau goc (con nguyen widget, khong bi "Game da sua")
    let add = mock
        .call("turzx_add_layout", &[json!("game"), json!(null)])
        .unwrap();
    assert_eq!(add["ok"], true);
    let new_id = add["id"].as_str().unwrap();
    let added = &add["turzx"]["layouts"][new_id];
    assert_ne!(
        added["name"], "Game da sua",
        "khong duoc copy ten cua bo cuc dang sua"
    );
    assert_eq!(
        added["widgets"].as_array().unwrap().len(),
        orig_widgets_len,
        "phai lay du widget tu mau goc"
    );

    // Xoa bo cuc "game" khoi cfg roi van them duoc tu mau "game" goc
    assert_eq!(
        mock.call("turzx_delete_layout", &[json!("game")]).unwrap()["ok"],
        true
    );
    let add_after_del = mock
        .call("turzx_add_layout", &[json!("game"), json!(null)])
        .unwrap();
    assert_eq!(add_after_del["ok"], true);
    let new_id2 = add_after_del["id"].as_str().unwrap();
    assert_eq!(
        add_after_del["turzx"]["layouts"][new_id2]["widgets"]
            .as_array()
            .unwrap()
            .len(),
        orig_widgets_len
    );

    // Truyen id cua bo cuc tu tao (khong phai mau co san) -> phai bao loi "Mau khong ton tai."
    let bad_tpl = mock
        .call("turzx_add_layout", &[json!(new_id), json!(null)])
        .unwrap();
    assert_eq!(bad_tpl["ok"], false);
    assert_eq!(bad_tpl["error"], "Mẫu không tồn tại.");
}
