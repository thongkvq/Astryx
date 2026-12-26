//! Chi liet ke thiet bi HID that (quyen truy cap 0), khong gui gi:
//! `cargo test -p astryx-device --test win_liet_ke -- --ignored --nocapture`
#![cfg(windows)]

use astryx_device::io::HidBus;
use astryx_device::win::hid::WinHidBus;

#[test]
#[ignore]
fn liet_ke_hid() {
    for (vid, pid) in [
        (0x0B05u16, 0x1D93u16),
        (0x0B05, 0x1BED),
        (0x0C70, 0xF00E),
        (0x0C70, 0xF014),
    ] {
        match WinHidBus::new().enumerate(vid, pid) {
            Ok(list) => {
                for i in list {
                    println!(
                        "{:04x}:{:04x} if={} page={:04x} usage={:04x} {}",
                        i.vid, i.pid, i.interface_number, i.usage_page, i.usage, i.product
                    );
                }
            }
            Err(e) => println!("{vid:04x}:{pid:04x} loi {e:?}"),
        }
    }
}
