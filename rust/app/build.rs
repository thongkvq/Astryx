//! Build script: gan icon va thong tin phien ban vao exe Windows (MSVC).
//! Tu ghi file .res (khong dung rc.exe / winres); link.exe nhan truc tiep file .res.
//! Dich khac (Linux, windows-gnu, ...) khong lam gi.

use std::env;
use std::fs;
use std::path::PathBuf;

const ICON_REL: &str = "../../assets/app_icon.ico";

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;

const LANG_EN_US: u16 = 0x0409;
const UNICODE_CODE_PAGE: u16 = 1200;

const FLAGS_ICON: u16 = 0x1030;
const FLAGS_PLAIN: u16 = 0x0030;

const VS_FIXED_SIGNATURE: u32 = 0xFEEF_04BD;
const VS_FIXED_LEN: usize = 52;

/// Mot resource: loai, id, co, du lieu. Ngon ngu luon la en-US.
struct Entry {
    kind: u16,
    id: u16,
    flags: u16,
    data: Vec<u8>,
}

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os != "windows" || target_env != "msvc" {
        return;
    }

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=../Cargo.toml");
    println!("cargo:rerun-if-changed={ICON_REL}");

    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let icon_path = manifest.join(ICON_REL);
    let icon = fs::read(&icon_path)
        .unwrap_or_else(|e| panic!("khong doc duoc {}: {e}", icon_path.display()));
    let version = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));

    let mut entries = vec![Entry {
        kind: RT_VERSION,
        id: 1,
        flags: FLAGS_PLAIN,
        data: version_info(&version),
    }];
    let icons = icon_entries(&icon)
        .unwrap_or_else(|e| panic!("icon {} khong hop le: {e}", icon_path.display()));
    entries.extend(icons);

    let res_path = out_dir.join("astryx.res");
    fs::write(&res_path, res_file(&entries))
        .unwrap_or_else(|e| panic!("khong ghi duoc {}: {e}", res_path.display()));
    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}

impl Entry {
    fn new(kind: u16, id: u16, flags: u16, data: Vec<u8>) -> Self {
        Entry {
            kind,
            id,
            flags,
            data,
        }
    }
}

/// File .res gom cac resource, mo dau bang mot entry rong (dung nhu rc.exe).
fn res_file(entries: &[Entry]) -> Vec<u8> {
    let mut out = Vec::new();
    push_entry(&mut out, 0, 0, 0, 0, &[]);
    for e in entries {
        push_entry(&mut out, e.kind, e.id, e.flags, LANG_EN_US, &e.data);
    }
    out
}

/// Mot entry trong .res voi loai/ten dang so: header 32 byte, roi du lieu can 4 byte.
fn push_entry(out: &mut Vec<u8>, kind: u16, id: u16, flags: u16, lang: u16, data: &[u8]) {
    let size = u32::try_from(data.len()).expect("resource duoi 4 GiB");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&lang.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // Version
    out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    out.extend_from_slice(data);
    pad4(out);
}

fn pad4(out: &mut Vec<u8>) {
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

/// Chuoi UTF-16LE kem null ket thuc.
fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// Bon so phien ban Windows: bo phan sau '-'/'+', toi da 4 phan so.
/// Vi du "2.0.0-alpha.1" -> [2, 0, 0, 0].
fn version_numbers(version: &str) -> [u16; 4] {
    let core = version.split(['-', '+']).next().unwrap_or("");
    let mut out = [0u16; 4];
    for (slot, part) in out.iter_mut().zip(core.split('.')) {
        let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
        *slot = if digits.is_empty() {
            0
        } else {
            digits.parse().unwrap_or(u16::MAX)
        };
    }
    out
}

/// Mot khoi VS_VERSIONINFO: do dai, do dai gia tri, kieu, khoa (szKey), gia tri, cac con.
/// value_len: byte neu text=false, so ky tu UTF-16 (ke ca null) neu text=true.
/// Ca khoi duoc can 4 byte; do dai ghi vao block gom ca phan can.
fn block(key: &str, text: bool, value_len: usize, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0u8; 6];
    out.extend_from_slice(&wide(key));
    pad4(&mut out);
    out.extend_from_slice(value);
    pad4(&mut out);
    for child in children {
        out.extend_from_slice(child);
    }
    pad4(&mut out);
    let len = u16::try_from(out.len()).expect("khoi version duoi 64 KiB");
    let vlen = u16::try_from(value_len).expect("gia tri version duoi 64 KiB");
    out[0..2].copy_from_slice(&len.to_le_bytes());
    out[2..4].copy_from_slice(&vlen.to_le_bytes());
    out[4..6].copy_from_slice(&(if text { 1u16 } else { 0u16 }).to_le_bytes());
    out
}

/// VS_FIXEDFILEINFO cua file chay tren Windows NT.
fn fixed_info(version: [u16; 4]) -> Vec<u8> {
    let most = (u32::from(version[0]) << 16) | u32::from(version[1]);
    let least = (u32::from(version[2]) << 16) | u32::from(version[3]);
    let words: [u32; 13] = [
        VS_FIXED_SIGNATURE,
        0x0001_0000,
        most,
        least,
        most,
        least,
        0x3F,
        0,
        0x0004_0004,
        1,
        0,
        0,
        0,
    ];
    let mut out = Vec::with_capacity(VS_FIXED_LEN);
    for word in words {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out
}

/// Du lieu RT_VERSION theo version_info.txt; so tu cac phan so cua version,
/// FileVersion la so 4 phan, ProductVersion giu nguyen chuoi (ke ca alpha).
fn version_info(version: &str) -> Vec<u8> {
    let nums = version_numbers(version);
    let file_version = format!("{}.{}.{}.{}", nums[0], nums[1], nums[2], nums[3]);
    let pairs: [(&str, &str); 8] = [
        ("CompanyName", "Đào Trọng Hiếu"),
        (
            "FileDescription",
            "Astryx - ROG X870E Glacial hardware control (LCD, LED, fan, pump, water)",
        ),
        ("FileVersion", file_version.as_str()),
        ("InternalName", "Astryx"),
        ("LegalCopyright", "© 2026 Đào Trọng Hiếu"),
        ("OriginalFilename", "Astryx.exe"),
        ("ProductName", "Astryx"),
        ("ProductVersion", version),
    ];
    let strings: Vec<Vec<u8>> = pairs
        .iter()
        .map(|(key, value)| {
            let val = wide(value);
            block(key, true, val.len() / 2, &val, &[])
        })
        .collect();
    let table = block("040904B0", true, 0, &[], &strings);
    let string_file_info = block("StringFileInfo", true, 0, &[], &[table]);

    let code_page: Vec<u8> = [LANG_EN_US, UNICODE_CODE_PAGE]
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .collect();
    let translation = block("Translation", false, code_page.len(), &code_page, &[]);
    let var_file_info = block("VarFileInfo", true, 0, &[], &[translation]);

    let fixed = fixed_info(nums);
    block(
        "VS_VERSION_INFO",
        false,
        VS_FIXED_LEN,
        &fixed,
        &[string_file_info, var_file_info],
    )
}

/// Cac anh RT_ICON cua file .ico, id 1..n, va RT_GROUP_ICON id 1 tro toi chung.
fn icon_entries(ico: &[u8]) -> Result<Vec<Entry>, String> {
    let truncated = || "file .ico bi cat".to_string();
    if ico.len() < 6 {
        return Err(truncated());
    }
    if le_u16(ico, 0) != Some(0) || le_u16(ico, 2) != Some(1) {
        return Err("khong phai file .ico".to_string());
    }
    let count = le_u16(ico, 4).ok_or_else(truncated)?;
    if count == 0 {
        return Err("file .ico rong".to_string());
    }
    let mut group = vec![0u8, 0, 1, 0];
    group.extend_from_slice(&count.to_le_bytes());
    let mut entries = Vec::new();
    for index in 0..usize::from(count) {
        let at = 6 + index * 16;
        let dir = ico.get(at..at + 16).ok_or_else(truncated)?;
        let size =
            usize::try_from(le_u32(dir, 8).ok_or_else(truncated)?).map_err(|_| truncated())?;
        let offset =
            usize::try_from(le_u32(dir, 12).ok_or_else(truncated)?).map_err(|_| truncated())?;
        let end = offset.checked_add(size).ok_or_else(truncated)?;
        let image = ico.get(offset..end).ok_or_else(truncated)?.to_vec();
        let id = u16::try_from(index + 1).map_err(|_| "qua nhieu anh icon".to_string())?;
        group.extend_from_slice(&dir[..12]);
        group.extend_from_slice(&id.to_le_bytes());
        entries.push(Entry::new(RT_ICON, id, FLAGS_ICON, image));
    }
    entries.push(Entry::new(RT_GROUP_ICON, 1, FLAGS_ICON, group));
    Ok(entries)
}

fn le_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(at..at + 2)?.try_into().ok()?,
    ))
}

fn le_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(at..at + 4)?.try_into().ok()?,
    ))
}
