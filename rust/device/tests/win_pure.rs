//! Test cac ham thuan cua lop Windows (chay duoc tren Linux).

use astryx_device::io::IoError;
use astryx_device::win::{
    hid_interface_number, map_win_error, mi_from_path, pad_report, parse_guid, path_matches_id,
    strip_zero_report_id, usb_interface_number,
};

#[test]
fn mi_tu_duong_dan_hid_va_usb() {
    let hid = r"\\?\hid#vid_0b05&pid_1a22&mi_02&col01#7&1f2c&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    assert_eq!(mi_from_path(hid), Some(2));
    assert_eq!(hid_interface_number(hid), 2);
    assert_eq!(usb_interface_number(hid), 2);

    let hoa = r"\\?\HID#VID_0B05&PID_1A22&MI_0A#abc";
    assert_eq!(mi_from_path(hoa), Some(0x0A));
    assert_eq!(hid_interface_number(hoa), 10);

    let khong_ghep = r"\\?\usb#vid_1cbe&pid_0050#5b152144649a4700#{dee824ef-729b-4a0e-9c14-b7117d33a817}";
    assert_eq!(mi_from_path(khong_ghep), None);
    assert_eq!(hid_interface_number(khong_ghep), -1);
    assert_eq!(usb_interface_number(khong_ghep), 0);

    // mi_XXX (3 chu so hex) khong phai mi_XX hop le.
    assert_eq!(mi_from_path(r"\\?\hid#vid_0000&pid_0000&mi_123#"), None);
    assert_eq!(mi_from_path(""), None);
}

#[test]
fn loc_vid_pid_trong_duong_dan() {
    let p = r"\\?\usb#vid_1cbe&pid_0050#serial#{guid}";
    assert!(path_matches_id(p, 0x1CBE, 0x0050));
    assert!(!path_matches_id(p, 0x1CBE, 0x0051));
    let hoa = r"\\?\USB#VID_1CBE&PID_0050#serial";
    assert!(path_matches_id(hoa, 0x1CBE, 0x0050));
    // Khong khop khi chu so ke tiep van la hex (vid_1cbe0).
    assert!(!path_matches_id(r"\\?\usb#vid_1cbe0&pid_0050#x", 0x1CBE, 0x0050));
    assert!(!path_matches_id("", 0, 0));
}

#[test]
fn dem_bao_cao_hid_va_bo_report_id_0() {
    assert_eq!(pad_report(&[0xEC, 1, 2], 5), vec![0xEC, 1, 2, 0, 0]);
    assert_eq!(pad_report(&[1, 2, 3, 4, 5, 6], 4), vec![1, 2, 3, 4]);
    assert_eq!(pad_report(&[], 0), Vec::<u8>::new());
    assert_eq!(pad_report(&[9], 1), vec![9]);

    assert_eq!(strip_zero_report_id(&[0, 1, 2]), vec![1, 2]);
    assert_eq!(strip_zero_report_id(&[1, 2]), vec![1, 2]);
    assert_eq!(strip_zero_report_id(&[0]), Vec::<u8>::new());
    assert_eq!(strip_zero_report_id(&[]), Vec::<u8>::new());
}

#[test]
fn doi_ma_loi_win32() {
    assert!(matches!(map_win_error(5), IoError::Busy(_)));
    assert!(matches!(map_win_error(32), IoError::Busy(_)));
    for code in [2u32, 3, 6, 31, 433, 995, 1167, 1617] {
        assert!(matches!(map_win_error(code), IoError::Gone(_)), "code {code}");
    }
    assert_eq!(map_win_error(121), IoError::Timeout);
    assert_eq!(map_win_error(258), IoError::Timeout);
    assert!(matches!(map_win_error(87), IoError::Other(_)));
    assert_eq!(map_win_error(5).to_string(), "Lỗi Windows 5");
    assert_eq!(map_win_error(1167).to_string(), "Lỗi Windows 1167");
}

#[test]
fn parse_guid_hop_le_va_khong_hop_le() {
    let want = u128::from_str_radix("88bae0325a8149f0bc3da4ff138216d6", 16)
        .expect("so guid");
    assert_eq!(
        parse_guid("{88BAE032-5A81-49f0-BC3D-A4FF138216D6}"),
        Some(want)
    );
    assert_eq!(parse_guid("88bae032-5a81-49f0-bc3d-a4ff138216d6"), Some(want));
    assert_eq!(
        parse_guid("dee824ef-729b-4a0e-9c14-b7117d33a817"),
        Some(u128::from_str_radix("dee824ef729b4a0e9c14b7117d33a817", 16).expect("so guid"))
    );
    assert_eq!(parse_guid("{88BAE0325A8149F0BC3DA4FF138216D6}"), None);
    assert_eq!(parse_guid("{88BAE032-5A81-49f0-BC3D-A4FF138216D}"), None);
    assert_eq!(parse_guid("{zzBAE032-5A81-49f0-BC3D-A4FF138216D6}"), None);
    assert_eq!(parse_guid(""), None);
}
