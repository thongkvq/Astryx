//! Port logic cam bien / nuoc / telemetry / DataFeed tu Python sang Rust.
//! Chi doc du lieu, khong goi Windows, khong panic tren du lieu vao.

use serde_json::{Map, Number, Value};

use crate::py;

#[derive(Debug, Clone)]
pub struct Error {
    pub kind: &'static str,
    pub msg: String,
}

impl Error {
    pub fn new(kind: &'static str, msg: impl Into<String>) -> Self {
        Error { kind, msg: msg.into() }
    }
}

type R<T> = Result<T, Error>;

fn err<T>(kind: &'static str) -> R<T> {
    Err(Error::new(kind, ""))
}

const VIRTUAL_CPU: &str = "[Tổng hợp] CPU Package (Tctl/Tdie)";
const VIRTUAL_RAM: &str = "[Tổng hợp] RAM nóng nhất (SPD Hub)";
const VIRTUAL_FPS: &str = "[Tổng hợp] FPS (game đang chạy)";
const VIRTUAL_WATER: &str = "[Tổng hợp] Nhiệt nước làm mát";
const TEMP_CACHE_TTL: f64 = 15.0;
const LEAK_FIELDS: [(&str, &str, &str); 10] = [
    ("pressure_mbar", "Áp suất", "mbar"),
    ("pressure_min", "Áp suất thấp nhất", "mbar"),
    ("pressure_target", "Áp suất mục tiêu", "mbar"),
    ("pressure_max", "Áp suất cao nhất", "mbar"),
    ("temp1", "Nhiệt độ 1", "°C"),
    ("temp2", "Nhiệt độ 2", "°C"),
    ("pump_rpm", "Tốc độ bơm", "RPM"),
    ("flow_lh", "Lưu lượng", "l/h"),
    ("reservoir_ml", "Dung tích bình", "ml"),
    ("filled_ml", "Mức nước", "ml"),
];
const D5_FIELDS: [(&str, &str, &str); 6] = [
    ("coolant", "Nhiệt độ nước", "°C"),
    ("pump.rpm", "Tốc độ bơm", "RPM"),
    ("pump.pct", "Mức bơm", "%"),
    ("pump.watt", "Công suất bơm", "W"),
    ("fan.rpm", "Tốc độ quạt", "RPM"),
    ("flow_lh", "Lưu lượng", "l/h"),
];

static FOLD: &[(u32, &str)] = &[
    (0xC0, "A"), (0xC1, "A"), (0xC2, "A"), (0xC3, "A"), (0xC4, "A"), (0xC5, "A"), (0xC7, "C"), (0xC8, "E"),
    (0xC9, "E"), (0xCA, "E"), (0xCB, "E"), (0xCC, "I"), (0xCD, "I"), (0xCE, "I"), (0xCF, "I"), (0xD1, "N"),
    (0xD2, "O"), (0xD3, "O"), (0xD4, "O"), (0xD5, "O"), (0xD6, "O"), (0xD9, "U"), (0xDA, "U"), (0xDB, "U"),
    (0xDC, "U"), (0xDD, "Y"), (0xE0, "a"), (0xE1, "a"), (0xE2, "a"), (0xE3, "a"), (0xE4, "a"), (0xE5, "a"),
    (0xE7, "c"), (0xE8, "e"), (0xE9, "e"), (0xEA, "e"), (0xEB, "e"), (0xEC, "i"), (0xED, "i"), (0xEE, "i"),
    (0xEF, "i"), (0xF1, "n"), (0xF2, "o"), (0xF3, "o"), (0xF4, "o"), (0xF5, "o"), (0xF6, "o"), (0xF9, "u"),
    (0xFA, "u"), (0xFB, "u"), (0xFC, "u"), (0xFD, "y"), (0xFF, "y"), (0x100, "A"), (0x101, "a"), (0x102, "A"),
    (0x103, "a"), (0x104, "A"), (0x105, "a"), (0x106, "C"), (0x107, "c"), (0x108, "C"), (0x109, "c"), (0x10A, "C"),
    (0x10B, "c"), (0x10C, "C"), (0x10D, "c"), (0x10E, "D"), (0x10F, "d"), (0x112, "E"), (0x113, "e"), (0x114, "E"),
    (0x115, "e"), (0x116, "E"), (0x117, "e"), (0x118, "E"), (0x119, "e"), (0x11A, "E"), (0x11B, "e"), (0x11C, "G"),
    (0x11D, "g"), (0x11E, "G"), (0x11F, "g"), (0x120, "G"), (0x121, "g"), (0x122, "G"), (0x123, "g"), (0x124, "H"),
    (0x125, "h"), (0x128, "I"), (0x129, "i"), (0x12A, "I"), (0x12B, "i"), (0x12C, "I"), (0x12D, "i"), (0x12E, "I"),
    (0x12F, "i"), (0x130, "I"), (0x134, "J"), (0x135, "j"), (0x136, "K"), (0x137, "k"), (0x139, "L"), (0x13A, "l"),
    (0x13B, "L"), (0x13C, "l"), (0x13D, "L"), (0x13E, "l"), (0x143, "N"), (0x144, "n"), (0x145, "N"), (0x146, "n"),
    (0x147, "N"), (0x148, "n"), (0x14C, "O"), (0x14D, "o"), (0x14E, "O"), (0x14F, "o"), (0x150, "O"), (0x151, "o"),
    (0x154, "R"), (0x155, "r"), (0x156, "R"), (0x157, "r"), (0x158, "R"), (0x159, "r"), (0x15A, "S"), (0x15B, "s"),
    (0x15C, "S"), (0x15D, "s"), (0x15E, "S"), (0x15F, "s"), (0x160, "S"), (0x161, "s"), (0x162, "T"), (0x163, "t"),
    (0x164, "T"), (0x165, "t"), (0x168, "U"), (0x169, "u"), (0x16A, "U"), (0x16B, "u"), (0x16C, "U"), (0x16D, "u"),
    (0x16E, "U"), (0x16F, "u"), (0x170, "U"), (0x171, "u"), (0x172, "U"), (0x173, "u"), (0x174, "W"), (0x175, "w"),
    (0x176, "Y"), (0x177, "y"), (0x178, "Y"), (0x179, "Z"), (0x17A, "z"), (0x17B, "Z"), (0x17C, "z"), (0x17D, "Z"),
    (0x17E, "z"), (0x1A0, "O"), (0x1A1, "o"), (0x1AF, "U"), (0x1B0, "u"), (0x1CD, "A"), (0x1CE, "a"), (0x1CF, "I"),
    (0x1D0, "i"), (0x1D1, "O"), (0x1D2, "o"), (0x1D3, "U"), (0x1D4, "u"), (0x1D5, "U"), (0x1D6, "u"), (0x1D7, "U"),
    (0x1D8, "u"), (0x1D9, "U"), (0x1DA, "u"), (0x1DB, "U"), (0x1DC, "u"), (0x1DE, "A"), (0x1DF, "a"), (0x1E0, "A"),
    (0x1E1, "a"), (0x1E2, "Æ"), (0x1E3, "æ"), (0x1E6, "G"), (0x1E7, "g"), (0x1E8, "K"), (0x1E9, "k"), (0x1EA, "O"),
    (0x1EB, "o"), (0x1EC, "O"), (0x1ED, "o"), (0x1EE, "Ʒ"), (0x1EF, "ʒ"), (0x1F0, "j"), (0x1F4, "G"), (0x1F5, "g"),
    (0x1F8, "N"), (0x1F9, "n"), (0x1FA, "A"), (0x1FB, "a"), (0x1FC, "Æ"), (0x1FD, "æ"), (0x1FE, "Ø"), (0x1FF, "ø"),
    (0x200, "A"), (0x201, "a"), (0x202, "A"), (0x203, "a"), (0x204, "E"), (0x205, "e"), (0x206, "E"), (0x207, "e"),
    (0x208, "I"), (0x209, "i"), (0x20A, "I"), (0x20B, "i"), (0x20C, "O"), (0x20D, "o"), (0x20E, "O"), (0x20F, "o"),
    (0x210, "R"), (0x211, "r"), (0x212, "R"), (0x213, "r"), (0x214, "U"), (0x215, "u"), (0x216, "U"), (0x217, "u"),
    (0x218, "S"), (0x219, "s"), (0x21A, "T"), (0x21B, "t"), (0x21E, "H"), (0x21F, "h"), (0x226, "A"), (0x227, "a"),
    (0x228, "E"), (0x229, "e"), (0x22A, "O"), (0x22B, "o"), (0x22C, "O"), (0x22D, "o"), (0x22E, "O"), (0x22F, "o"),
    (0x230, "O"), (0x231, "o"), (0x232, "Y"), (0x233, "y"), (0x300, ""), (0x301, ""), (0x302, ""), (0x303, ""),
    (0x304, ""), (0x305, ""), (0x306, ""), (0x307, ""), (0x308, ""), (0x309, ""), (0x30A, ""), (0x30B, ""),
    (0x30C, ""), (0x30D, ""), (0x30E, ""), (0x30F, ""), (0x310, ""), (0x311, ""), (0x312, ""), (0x313, ""),
    (0x314, ""), (0x315, ""), (0x316, ""), (0x317, ""), (0x318, ""), (0x319, ""), (0x31A, ""), (0x31B, ""),
    (0x31C, ""), (0x31D, ""), (0x31E, ""), (0x31F, ""), (0x320, ""), (0x321, ""), (0x322, ""), (0x323, ""),
    (0x324, ""), (0x325, ""), (0x326, ""), (0x327, ""), (0x328, ""), (0x329, ""), (0x32A, ""), (0x32B, ""),
    (0x32C, ""), (0x32D, ""), (0x32E, ""), (0x32F, ""), (0x330, ""), (0x331, ""), (0x332, ""), (0x333, ""),
    (0x334, ""), (0x335, ""), (0x336, ""), (0x337, ""), (0x338, ""), (0x339, ""), (0x33A, ""), (0x33B, ""),
    (0x33C, ""), (0x33D, ""), (0x33E, ""), (0x33F, ""), (0x340, ""), (0x341, ""), (0x342, ""), (0x343, ""),
    (0x344, ""), (0x345, ""), (0x346, ""), (0x347, ""), (0x348, ""), (0x349, ""), (0x34A, ""), (0x34B, ""),
    (0x34C, ""), (0x34D, ""), (0x34E, ""), (0x350, ""), (0x351, ""), (0x352, ""), (0x353, ""), (0x354, ""),
    (0x355, ""), (0x356, ""), (0x357, ""), (0x358, ""), (0x359, ""), (0x35A, ""), (0x35B, ""), (0x35C, ""),
    (0x35D, ""), (0x35E, ""), (0x35F, ""), (0x360, ""), (0x361, ""), (0x362, ""), (0x363, ""), (0x364, ""),
    (0x365, ""), (0x366, ""), (0x367, ""), (0x368, ""), (0x369, ""), (0x36A, ""), (0x36B, ""), (0x36C, ""),
    (0x36D, ""), (0x36E, ""), (0x36F, ""), (0x374, "ʹ"), (0x37E, ";"), (0x385, "¨"), (0x386, "Α"), (0x387, "·"),
    (0x388, "Ε"), (0x389, "Η"), (0x38A, "Ι"), (0x38C, "Ο"), (0x38E, "Υ"), (0x38F, "Ω"), (0x390, "ι"), (0x3AA, "Ι"),
    (0x3AB, "Υ"), (0x3AC, "α"), (0x3AD, "ε"), (0x3AE, "η"), (0x3AF, "ι"), (0x3B0, "υ"), (0x3CA, "ι"), (0x3CB, "υ"),
    (0x3CC, "ο"), (0x3CD, "υ"), (0x3CE, "ω"), (0x3D3, "ϒ"), (0x3D4, "ϒ"), (0x400, "Е"), (0x401, "Е"), (0x403, "Г"),
    (0x407, "І"), (0x40C, "К"), (0x40D, "И"), (0x40E, "У"), (0x419, "И"), (0x439, "и"), (0x450, "е"), (0x451, "е"),
    (0x453, "г"), (0x457, "і"), (0x45C, "к"), (0x45D, "и"), (0x45E, "у"), (0x476, "Ѵ"), (0x477, "ѵ"), (0x483, ""),
    (0x484, ""), (0x485, ""), (0x486, ""), (0x487, ""), (0x4C1, "Ж"), (0x4C2, "ж"), (0x4D0, "А"), (0x4D1, "а"),
    (0x4D2, "А"), (0x4D3, "а"), (0x4D6, "Е"), (0x4D7, "е"), (0x4DA, "Ә"), (0x4DB, "ә"), (0x4DC, "Ж"), (0x4DD, "ж"),
    (0x4DE, "З"), (0x4DF, "з"), (0x4E2, "И"), (0x4E3, "и"), (0x4E4, "И"), (0x4E5, "и"), (0x4E6, "О"), (0x4E7, "о"),
    (0x4EA, "Ө"), (0x4EB, "ө"), (0x4EC, "Э"), (0x4ED, "э"), (0x4EE, "У"), (0x4EF, "у"), (0x4F0, "У"), (0x4F1, "у"),
    (0x4F2, "У"), (0x4F3, "у"), (0x4F4, "Ч"), (0x4F5, "ч"), (0x4F8, "Ы"), (0x4F9, "ы"), (0x591, ""), (0x592, ""),
    (0x593, ""), (0x594, ""), (0x595, ""), (0x596, ""), (0x597, ""), (0x598, ""), (0x599, ""), (0x59A, ""),
    (0x59B, ""), (0x59C, ""), (0x59D, ""), (0x59E, ""), (0x59F, ""), (0x5A0, ""), (0x5A1, ""), (0x5A2, ""),
    (0x5A3, ""), (0x5A4, ""), (0x5A5, ""), (0x5A6, ""), (0x5A7, ""), (0x5A8, ""), (0x5A9, ""), (0x5AA, ""),
    (0x5AB, ""), (0x5AC, ""), (0x5AD, ""), (0x5AE, ""), (0x5AF, ""), (0x5B0, ""), (0x5B1, ""), (0x5B2, ""),
    (0x5B3, ""), (0x5B4, ""), (0x5B5, ""), (0x5B6, ""), (0x5B7, ""), (0x5B8, ""), (0x5B9, ""), (0x5BA, ""),
    (0x5BB, ""), (0x5BC, ""), (0x5BD, ""), (0x5BF, ""), (0x5C1, ""), (0x5C2, ""), (0x5C4, ""), (0x5C5, ""),
    (0x5C7, ""), (0x610, ""), (0x611, ""), (0x612, ""), (0x613, ""), (0x614, ""), (0x615, ""), (0x616, ""),
    (0x617, ""), (0x618, ""), (0x619, ""), (0x61A, ""), (0x622, "ا"), (0x623, "ا"), (0x624, "و"), (0x625, "ا"),
    (0x626, "ي"), (0x64B, ""), (0x64C, ""), (0x64D, ""), (0x64E, ""), (0x64F, ""), (0x650, ""), (0x651, ""),
    (0x652, ""), (0x653, ""), (0x654, ""), (0x655, ""), (0x656, ""), (0x657, ""), (0x658, ""), (0x659, ""),
    (0x65A, ""), (0x65B, ""), (0x65C, ""), (0x65D, ""), (0x65E, ""), (0x65F, ""), (0x670, ""), (0x6C0, "ە"),
    (0x6C2, "ہ"), (0x6D3, "ے"), (0x6D6, ""), (0x6D7, ""), (0x6D8, ""), (0x6D9, ""), (0x6DA, ""), (0x6DB, ""),
    (0x6DC, ""), (0x6DF, ""), (0x6E0, ""), (0x6E1, ""), (0x6E2, ""), (0x6E3, ""), (0x6E4, ""), (0x6E7, ""),
    (0x6E8, ""), (0x6EA, ""), (0x6EB, ""), (0x6EC, ""), (0x6ED, ""), (0x711, ""), (0x730, ""), (0x731, ""),
    (0x732, ""), (0x733, ""), (0x734, ""), (0x735, ""), (0x736, ""), (0x737, ""), (0x738, ""), (0x739, ""),
    (0x73A, ""), (0x73B, ""), (0x73C, ""), (0x73D, ""), (0x73E, ""), (0x73F, ""), (0x740, ""), (0x741, ""),
    (0x742, ""), (0x743, ""), (0x744, ""), (0x745, ""), (0x746, ""), (0x747, ""), (0x748, ""), (0x749, ""),
    (0x74A, ""), (0x7EB, ""), (0x7EC, ""), (0x7ED, ""), (0x7EE, ""), (0x7EF, ""), (0x7F0, ""), (0x7F1, ""),
    (0x7F2, ""), (0x7F3, ""), (0x7FD, ""), (0x816, ""), (0x817, ""), (0x818, ""), (0x819, ""), (0x81B, ""),
    (0x81C, ""), (0x81D, ""), (0x81E, ""), (0x81F, ""), (0x820, ""), (0x821, ""), (0x822, ""), (0x823, ""),
    (0x825, ""), (0x826, ""), (0x827, ""), (0x829, ""), (0x82A, ""), (0x82B, ""), (0x82C, ""), (0x82D, ""),
    (0x859, ""), (0x85A, ""), (0x85B, ""), (0x898, ""), (0x899, ""), (0x89A, ""), (0x89B, ""), (0x89C, ""),
    (0x89D, ""), (0x89E, ""), (0x89F, ""), (0x8CA, ""), (0x8CB, ""), (0x8CC, ""), (0x8CD, ""), (0x8CE, ""),
    (0x8CF, ""), (0x8D0, ""), (0x8D1, ""), (0x8D2, ""), (0x8D3, ""), (0x8D4, ""), (0x8D5, ""), (0x8D6, ""),
    (0x8D7, ""), (0x8D8, ""), (0x8D9, ""), (0x8DA, ""), (0x8DB, ""), (0x8DC, ""), (0x8DD, ""), (0x8DE, ""),
    (0x8DF, ""), (0x8E0, ""), (0x8E1, ""), (0x8E3, ""), (0x8E4, ""), (0x8E5, ""), (0x8E6, ""), (0x8E7, ""),
    (0x8E8, ""), (0x8E9, ""), (0x8EA, ""), (0x8EB, ""), (0x8EC, ""), (0x8ED, ""), (0x8EE, ""), (0x8EF, ""),
    (0x8F0, ""), (0x8F1, ""), (0x8F2, ""), (0x8F3, ""), (0x8F4, ""), (0x8F5, ""), (0x8F6, ""), (0x8F7, ""),
    (0x8F8, ""), (0x8F9, ""), (0x8FA, ""), (0x8FB, ""), (0x8FC, ""), (0x8FD, ""), (0x8FE, ""), (0x8FF, ""),
    (0x929, "न"), (0x931, "र"), (0x934, "ळ"), (0x93C, ""), (0x94D, ""), (0x951, ""), (0x952, ""), (0x953, ""),
    (0x954, ""), (0x958, "क"), (0x959, "ख"), (0x95A, "ग"), (0x95B, "ज"), (0x95C, "ड"), (0x95D, "ढ"), (0x95E, "फ"),
    (0x95F, "य"), (0x9BC, ""), (0x9CB, "ো"), (0x9CC, "ৌ"), (0x9CD, ""), (0x9DC, "ড"), (0x9DD, "ঢ"), (0x9DF, "য"),
    (0x9FE, ""), (0xA33, "ਲ"), (0xA36, "ਸ"), (0xA3C, ""), (0xA4D, ""), (0xA59, "ਖ"), (0xA5A, "ਗ"), (0xA5B, "ਜ"),
    (0xA5E, "ਫ"), (0xABC, ""), (0xACD, ""), (0xB3C, ""), (0xB48, "ୈ"), (0xB4B, "ୋ"), (0xB4C, "ୌ"), (0xB4D, ""),
    (0xB5C, "ଡ"), (0xB5D, "ଢ"), (0xB94, "ஔ"), (0xBCA, "ொ"), (0xBCB, "ோ"), (0xBCC, "ௌ"), (0xBCD, ""), (0xC3C, ""),
    (0xC48, "ె"), (0xC4D, ""), (0xC55, ""), (0xC56, ""), (0xCBC, ""), (0xCC0, "ೀ"), (0xCC7, "ೇ"), (0xCC8, "ೈ"),
    (0xCCA, "ೊ"), (0xCCB, "ೋ"), (0xCCD, ""), (0xD3B, ""), (0xD3C, ""), (0xD4A, "ൊ"), (0xD4B, "ോ"), (0xD4C, "ൌ"),
    (0xD4D, ""), (0xDCA, ""), (0xDDA, "ෙ"), (0xDDC, "ො"), (0xDDD, "ො"), (0xDDE, "ෞ"), (0xE38, ""), (0xE39, ""),
    (0xE3A, ""), (0xE48, ""), (0xE49, ""), (0xE4A, ""), (0xE4B, ""), (0xEB8, ""), (0xEB9, ""), (0xEBA, ""),
    (0xEC8, ""), (0xEC9, ""), (0xECA, ""), (0xECB, ""), (0xF18, ""), (0xF19, ""), (0xF35, ""), (0xF37, ""),
    (0xF39, ""), (0xF43, "གྷ"), (0xF4D, "ཌྷ"), (0xF52, "དྷ"), (0xF57, "བྷ"), (0xF5C, "ཛྷ"), (0xF69, "ཀྵ"), (0xF71, ""),
    (0xF72, ""), (0xF73, ""), (0xF74, ""), (0xF75, ""), (0xF76, "ྲ"), (0xF78, "ླ"), (0xF7A, ""), (0xF7B, ""),
    (0xF7C, ""), (0xF7D, ""), (0xF80, ""), (0xF81, ""), (0xF82, ""), (0xF83, ""), (0xF84, ""), (0xF86, ""),
    (0xF87, ""), (0xF93, "ྒྷ"), (0xF9D, "ྜྷ"), (0xFA2, "ྡྷ"), (0xFA7, "ྦྷ"), (0xFAC, "ྫྷ"), (0xFB9, "ྐྵ"), (0xFC6, ""),
    (0x1026, "ဦ"), (0x1037, ""), (0x1039, ""), (0x103A, ""), (0x108D, ""), (0x135D, ""), (0x135E, ""), (0x135F, ""),
    (0x1714, ""), (0x1715, ""), (0x1734, ""), (0x17D2, ""), (0x17DD, ""), (0x18A9, ""), (0x1939, ""), (0x193A, ""),
    (0x193B, ""), (0x1A17, ""), (0x1A18, ""), (0x1A60, ""), (0x1A75, ""), (0x1A76, ""), (0x1A77, ""), (0x1A78, ""),
    (0x1A79, ""), (0x1A7A, ""), (0x1A7B, ""), (0x1A7C, ""), (0x1A7F, ""), (0x1AB0, ""), (0x1AB1, ""), (0x1AB2, ""),
    (0x1AB3, ""), (0x1AB4, ""), (0x1AB5, ""), (0x1AB6, ""), (0x1AB7, ""), (0x1AB8, ""), (0x1AB9, ""), (0x1ABA, ""),
    (0x1ABB, ""), (0x1ABC, ""), (0x1ABD, ""), (0x1ABF, ""), (0x1AC0, ""), (0x1AC1, ""), (0x1AC2, ""), (0x1AC3, ""),
    (0x1AC4, ""), (0x1AC5, ""), (0x1AC6, ""), (0x1AC7, ""), (0x1AC8, ""), (0x1AC9, ""), (0x1ACA, ""), (0x1ACB, ""),
    (0x1ACC, ""), (0x1ACD, ""), (0x1ACE, ""), (0x1B06, "ᬆ"), (0x1B08, "ᬈ"), (0x1B0A, "ᬊ"), (0x1B0C, "ᬌ"), (0x1B0E, "ᬎ"),
    (0x1B12, "ᬒ"), (0x1B34, ""), (0x1B3B, "ᬻ"), (0x1B3D, "ᬽ"), (0x1B40, "ᭀ"), (0x1B41, "ᭁ"), (0x1B43, "ᭃ"), (0x1B44, ""),
    (0x1B6B, ""), (0x1B6C, ""), (0x1B6D, ""), (0x1B6E, ""), (0x1B6F, ""), (0x1B70, ""), (0x1B71, ""), (0x1B72, ""),
    (0x1B73, ""), (0x1BAA, ""), (0x1BAB, ""), (0x1BE6, ""), (0x1BF2, ""), (0x1BF3, ""), (0x1C37, ""), (0x1CD0, ""),
    (0x1CD1, ""), (0x1CD2, ""), (0x1CD4, ""), (0x1CD5, ""), (0x1CD6, ""), (0x1CD7, ""), (0x1CD8, ""), (0x1CD9, ""),
    (0x1CDA, ""), (0x1CDB, ""), (0x1CDC, ""), (0x1CDD, ""), (0x1CDE, ""), (0x1CDF, ""), (0x1CE0, ""), (0x1CE2, ""),
    (0x1CE3, ""), (0x1CE4, ""), (0x1CE5, ""), (0x1CE6, ""), (0x1CE7, ""), (0x1CE8, ""), (0x1CED, ""), (0x1CF4, ""),
    (0x1CF8, ""), (0x1CF9, ""), (0x1DC0, ""), (0x1DC1, ""), (0x1DC2, ""), (0x1DC3, ""), (0x1DC4, ""), (0x1DC5, ""),
    (0x1DC6, ""), (0x1DC7, ""), (0x1DC8, ""), (0x1DC9, ""), (0x1DCA, ""), (0x1DCB, ""), (0x1DCC, ""), (0x1DCD, ""),
    (0x1DCE, ""), (0x1DCF, ""), (0x1DD0, ""), (0x1DD1, ""), (0x1DD2, ""), (0x1DD3, ""), (0x1DD4, ""), (0x1DD5, ""),
    (0x1DD6, ""), (0x1DD7, ""), (0x1DD8, ""), (0x1DD9, ""), (0x1DDA, ""), (0x1DDB, ""), (0x1DDC, ""), (0x1DDD, ""),
    (0x1DDE, ""), (0x1DDF, ""), (0x1DE0, ""), (0x1DE1, ""), (0x1DE2, ""), (0x1DE3, ""), (0x1DE4, ""), (0x1DE5, ""),
    (0x1DE6, ""), (0x1DE7, ""), (0x1DE8, ""), (0x1DE9, ""), (0x1DEA, ""), (0x1DEB, ""), (0x1DEC, ""), (0x1DED, ""),
    (0x1DEE, ""), (0x1DEF, ""), (0x1DF0, ""), (0x1DF1, ""), (0x1DF2, ""), (0x1DF3, ""), (0x1DF4, ""), (0x1DF5, ""),
    (0x1DF6, ""), (0x1DF7, ""), (0x1DF8, ""), (0x1DF9, ""), (0x1DFA, ""), (0x1DFB, ""), (0x1DFC, ""), (0x1DFD, ""),
    (0x1DFE, ""), (0x1DFF, ""), (0x1E00, "A"), (0x1E01, "a"), (0x1E02, "B"), (0x1E03, "b"), (0x1E04, "B"), (0x1E05, "b"),
    (0x1E06, "B"), (0x1E07, "b"), (0x1E08, "C"), (0x1E09, "c"), (0x1E0A, "D"), (0x1E0B, "d"), (0x1E0C, "D"), (0x1E0D, "d"),
    (0x1E0E, "D"), (0x1E0F, "d"), (0x1E10, "D"), (0x1E11, "d"), (0x1E12, "D"), (0x1E13, "d"), (0x1E14, "E"), (0x1E15, "e"),
    (0x1E16, "E"), (0x1E17, "e"), (0x1E18, "E"), (0x1E19, "e"), (0x1E1A, "E"), (0x1E1B, "e"), (0x1E1C, "E"), (0x1E1D, "e"),
    (0x1E1E, "F"), (0x1E1F, "f"), (0x1E20, "G"), (0x1E21, "g"), (0x1E22, "H"), (0x1E23, "h"), (0x1E24, "H"), (0x1E25, "h"),
    (0x1E26, "H"), (0x1E27, "h"), (0x1E28, "H"), (0x1E29, "h"), (0x1E2A, "H"), (0x1E2B, "h"), (0x1E2C, "I"), (0x1E2D, "i"),
    (0x1E2E, "I"), (0x1E2F, "i"), (0x1E30, "K"), (0x1E31, "k"), (0x1E32, "K"), (0x1E33, "k"), (0x1E34, "K"), (0x1E35, "k"),
    (0x1E36, "L"), (0x1E37, "l"), (0x1E38, "L"), (0x1E39, "l"), (0x1E3A, "L"), (0x1E3B, "l"), (0x1E3C, "L"), (0x1E3D, "l"),
    (0x1E3E, "M"), (0x1E3F, "m"), (0x1E40, "M"), (0x1E41, "m"), (0x1E42, "M"), (0x1E43, "m"), (0x1E44, "N"), (0x1E45, "n"),
    (0x1E46, "N"), (0x1E47, "n"), (0x1E48, "N"), (0x1E49, "n"), (0x1E4A, "N"), (0x1E4B, "n"), (0x1E4C, "O"), (0x1E4D, "o"),
    (0x1E4E, "O"), (0x1E4F, "o"), (0x1E50, "O"), (0x1E51, "o"), (0x1E52, "O"), (0x1E53, "o"), (0x1E54, "P"), (0x1E55, "p"),
    (0x1E56, "P"), (0x1E57, "p"), (0x1E58, "R"), (0x1E59, "r"), (0x1E5A, "R"), (0x1E5B, "r"), (0x1E5C, "R"), (0x1E5D, "r"),
    (0x1E5E, "R"), (0x1E5F, "r"), (0x1E60, "S"), (0x1E61, "s"), (0x1E62, "S"), (0x1E63, "s"), (0x1E64, "S"), (0x1E65, "s"),
    (0x1E66, "S"), (0x1E67, "s"), (0x1E68, "S"), (0x1E69, "s"), (0x1E6A, "T"), (0x1E6B, "t"), (0x1E6C, "T"), (0x1E6D, "t"),
    (0x1E6E, "T"), (0x1E6F, "t"), (0x1E70, "T"), (0x1E71, "t"), (0x1E72, "U"), (0x1E73, "u"), (0x1E74, "U"), (0x1E75, "u"),
    (0x1E76, "U"), (0x1E77, "u"), (0x1E78, "U"), (0x1E79, "u"), (0x1E7A, "U"), (0x1E7B, "u"), (0x1E7C, "V"), (0x1E7D, "v"),
    (0x1E7E, "V"), (0x1E7F, "v"), (0x1E80, "W"), (0x1E81, "w"), (0x1E82, "W"), (0x1E83, "w"), (0x1E84, "W"), (0x1E85, "w"),
    (0x1E86, "W"), (0x1E87, "w"), (0x1E88, "W"), (0x1E89, "w"), (0x1E8A, "X"), (0x1E8B, "x"), (0x1E8C, "X"), (0x1E8D, "x"),
    (0x1E8E, "Y"), (0x1E8F, "y"), (0x1E90, "Z"), (0x1E91, "z"), (0x1E92, "Z"), (0x1E93, "z"), (0x1E94, "Z"), (0x1E95, "z"),
    (0x1E96, "h"), (0x1E97, "t"), (0x1E98, "w"), (0x1E99, "y"), (0x1E9B, "ſ"), (0x1EA0, "A"), (0x1EA1, "a"), (0x1EA2, "A"),
    (0x1EA3, "a"), (0x1EA4, "A"), (0x1EA5, "a"), (0x1EA6, "A"), (0x1EA7, "a"), (0x1EA8, "A"), (0x1EA9, "a"), (0x1EAA, "A"),
    (0x1EAB, "a"), (0x1EAC, "A"), (0x1EAD, "a"), (0x1EAE, "A"), (0x1EAF, "a"), (0x1EB0, "A"), (0x1EB1, "a"), (0x1EB2, "A"),
    (0x1EB3, "a"), (0x1EB4, "A"), (0x1EB5, "a"), (0x1EB6, "A"), (0x1EB7, "a"), (0x1EB8, "E"), (0x1EB9, "e"), (0x1EBA, "E"),
    (0x1EBB, "e"), (0x1EBC, "E"), (0x1EBD, "e"), (0x1EBE, "E"), (0x1EBF, "e"), (0x1EC0, "E"), (0x1EC1, "e"), (0x1EC2, "E"),
    (0x1EC3, "e"), (0x1EC4, "E"), (0x1EC5, "e"), (0x1EC6, "E"), (0x1EC7, "e"), (0x1EC8, "I"), (0x1EC9, "i"), (0x1ECA, "I"),
    (0x1ECB, "i"), (0x1ECC, "O"), (0x1ECD, "o"), (0x1ECE, "O"), (0x1ECF, "o"), (0x1ED0, "O"), (0x1ED1, "o"), (0x1ED2, "O"),
    (0x1ED3, "o"), (0x1ED4, "O"), (0x1ED5, "o"), (0x1ED6, "O"), (0x1ED7, "o"), (0x1ED8, "O"), (0x1ED9, "o"), (0x1EDA, "O"),
    (0x1EDB, "o"), (0x1EDC, "O"), (0x1EDD, "o"), (0x1EDE, "O"), (0x1EDF, "o"), (0x1EE0, "O"), (0x1EE1, "o"), (0x1EE2, "O"),
    (0x1EE3, "o"), (0x1EE4, "U"), (0x1EE5, "u"), (0x1EE6, "U"), (0x1EE7, "u"), (0x1EE8, "U"), (0x1EE9, "u"), (0x1EEA, "U"),
    (0x1EEB, "u"), (0x1EEC, "U"), (0x1EED, "u"), (0x1EEE, "U"), (0x1EEF, "u"), (0x1EF0, "U"), (0x1EF1, "u"), (0x1EF2, "Y"),
    (0x1EF3, "y"), (0x1EF4, "Y"), (0x1EF5, "y"), (0x1EF6, "Y"), (0x1EF7, "y"), (0x1EF8, "Y"), (0x1EF9, "y"), (0x1F00, "α"),
    (0x1F01, "α"), (0x1F02, "α"), (0x1F03, "α"), (0x1F04, "α"), (0x1F05, "α"), (0x1F06, "α"), (0x1F07, "α"), (0x1F08, "Α"),
    (0x1F09, "Α"), (0x1F0A, "Α"), (0x1F0B, "Α"), (0x1F0C, "Α"), (0x1F0D, "Α"), (0x1F0E, "Α"), (0x1F0F, "Α"), (0x1F10, "ε"),
    (0x1F11, "ε"), (0x1F12, "ε"), (0x1F13, "ε"), (0x1F14, "ε"), (0x1F15, "ε"), (0x1F18, "Ε"), (0x1F19, "Ε"), (0x1F1A, "Ε"),
    (0x1F1B, "Ε"), (0x1F1C, "Ε"), (0x1F1D, "Ε"), (0x1F20, "η"), (0x1F21, "η"), (0x1F22, "η"), (0x1F23, "η"), (0x1F24, "η"),
    (0x1F25, "η"), (0x1F26, "η"), (0x1F27, "η"), (0x1F28, "Η"), (0x1F29, "Η"), (0x1F2A, "Η"), (0x1F2B, "Η"), (0x1F2C, "Η"),
    (0x1F2D, "Η"), (0x1F2E, "Η"), (0x1F2F, "Η"), (0x1F30, "ι"), (0x1F31, "ι"), (0x1F32, "ι"), (0x1F33, "ι"), (0x1F34, "ι"),
    (0x1F35, "ι"), (0x1F36, "ι"), (0x1F37, "ι"), (0x1F38, "Ι"), (0x1F39, "Ι"), (0x1F3A, "Ι"), (0x1F3B, "Ι"), (0x1F3C, "Ι"),
    (0x1F3D, "Ι"), (0x1F3E, "Ι"), (0x1F3F, "Ι"), (0x1F40, "ο"), (0x1F41, "ο"), (0x1F42, "ο"), (0x1F43, "ο"), (0x1F44, "ο"),
    (0x1F45, "ο"), (0x1F48, "Ο"), (0x1F49, "Ο"), (0x1F4A, "Ο"), (0x1F4B, "Ο"), (0x1F4C, "Ο"), (0x1F4D, "Ο"), (0x1F50, "υ"),
    (0x1F51, "υ"), (0x1F52, "υ"), (0x1F53, "υ"), (0x1F54, "υ"), (0x1F55, "υ"), (0x1F56, "υ"), (0x1F57, "υ"), (0x1F59, "Υ"),
    (0x1F5B, "Υ"), (0x1F5D, "Υ"), (0x1F5F, "Υ"), (0x1F60, "ω"), (0x1F61, "ω"), (0x1F62, "ω"), (0x1F63, "ω"), (0x1F64, "ω"),
    (0x1F65, "ω"), (0x1F66, "ω"), (0x1F67, "ω"), (0x1F68, "Ω"), (0x1F69, "Ω"), (0x1F6A, "Ω"), (0x1F6B, "Ω"), (0x1F6C, "Ω"),
    (0x1F6D, "Ω"), (0x1F6E, "Ω"), (0x1F6F, "Ω"), (0x1F70, "α"), (0x1F71, "α"), (0x1F72, "ε"), (0x1F73, "ε"), (0x1F74, "η"),
    (0x1F75, "η"), (0x1F76, "ι"), (0x1F77, "ι"), (0x1F78, "ο"), (0x1F79, "ο"), (0x1F7A, "υ"), (0x1F7B, "υ"), (0x1F7C, "ω"),
    (0x1F7D, "ω"), (0x1F80, "α"), (0x1F81, "α"), (0x1F82, "α"), (0x1F83, "α"), (0x1F84, "α"), (0x1F85, "α"), (0x1F86, "α"),
    (0x1F87, "α"), (0x1F88, "Α"), (0x1F89, "Α"), (0x1F8A, "Α"), (0x1F8B, "Α"), (0x1F8C, "Α"), (0x1F8D, "Α"), (0x1F8E, "Α"),
    (0x1F8F, "Α"), (0x1F90, "η"), (0x1F91, "η"), (0x1F92, "η"), (0x1F93, "η"), (0x1F94, "η"), (0x1F95, "η"), (0x1F96, "η"),
    (0x1F97, "η"), (0x1F98, "Η"), (0x1F99, "Η"), (0x1F9A, "Η"), (0x1F9B, "Η"), (0x1F9C, "Η"), (0x1F9D, "Η"), (0x1F9E, "Η"),
    (0x1F9F, "Η"), (0x1FA0, "ω"), (0x1FA1, "ω"), (0x1FA2, "ω"), (0x1FA3, "ω"), (0x1FA4, "ω"), (0x1FA5, "ω"), (0x1FA6, "ω"),
    (0x1FA7, "ω"), (0x1FA8, "Ω"), (0x1FA9, "Ω"), (0x1FAA, "Ω"), (0x1FAB, "Ω"), (0x1FAC, "Ω"), (0x1FAD, "Ω"), (0x1FAE, "Ω"),
    (0x1FAF, "Ω"), (0x1FB0, "α"), (0x1FB1, "α"), (0x1FB2, "α"), (0x1FB3, "α"), (0x1FB4, "α"), (0x1FB6, "α"), (0x1FB7, "α"),
    (0x1FB8, "Α"), (0x1FB9, "Α"), (0x1FBA, "Α"), (0x1FBB, "Α"), (0x1FBC, "Α"), (0x1FBE, "ι"), (0x1FC1, "¨"), (0x1FC2, "η"),
    (0x1FC3, "η"), (0x1FC4, "η"), (0x1FC6, "η"), (0x1FC7, "η"), (0x1FC8, "Ε"), (0x1FC9, "Ε"), (0x1FCA, "Η"), (0x1FCB, "Η"),
    (0x1FCC, "Η"), (0x1FCD, "᾿"), (0x1FCE, "᾿"), (0x1FCF, "᾿"), (0x1FD0, "ι"), (0x1FD1, "ι"), (0x1FD2, "ι"), (0x1FD3, "ι"),
    (0x1FD6, "ι"), (0x1FD7, "ι"), (0x1FD8, "Ι"), (0x1FD9, "Ι"), (0x1FDA, "Ι"), (0x1FDB, "Ι"), (0x1FDD, "῾"), (0x1FDE, "῾"),
    (0x1FDF, "῾"), (0x1FE0, "υ"), (0x1FE1, "υ"), (0x1FE2, "υ"), (0x1FE3, "υ"), (0x1FE4, "ρ"), (0x1FE5, "ρ"), (0x1FE6, "υ"),
    (0x1FE7, "υ"), (0x1FE8, "Υ"), (0x1FE9, "Υ"), (0x1FEA, "Υ"), (0x1FEB, "Υ"), (0x1FEC, "Ρ"), (0x1FED, "¨"), (0x1FEE, "¨"),
    (0x1FEF, "`"), (0x1FF2, "ω"), (0x1FF3, "ω"), (0x1FF4, "ω"), (0x1FF6, "ω"), (0x1FF7, "ω"), (0x1FF8, "Ο"), (0x1FF9, "Ο"),
    (0x1FFA, "Ω"), (0x1FFB, "Ω"), (0x1FFC, "Ω"), (0x1FFD, "´"),
];

fn fold_nfd(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let cp = c as u32;
        if cp < 0x2000 {
            if let Ok(i) = FOLD.binary_search_by_key(&cp, |(k, _)| *k) {
                out.push_str(FOLD[i].1);
                continue;
            }
        }
        out.push(c);
    }
    out
}


// ============================================================ tien ich =====

fn marker(v: &Value) -> Option<f64> {
    if let Value::Object(m) = v {
        if m.len() == 1 {
            if let Some(Value::String(t)) = m.get("$f") {
                return match t.as_str() {
                    "nan" => Some(f64::NAN),
                    "inf" => Some(f64::INFINITY),
                    "-inf" => Some(f64::NEG_INFINITY),
                    "-0.0" => Some(-0.0),
                    _ => None,
                };
            }
        }
    }
    None
}

fn is_marker(v: &Value) -> bool {
    marker(v).is_some()
}

fn marker_obj(tag: &str) -> Value {
    let mut m = Map::new();
    m.insert("$f".to_string(), Value::String(tag.to_string()));
    Value::Object(m)
}

fn encode_f64(x: f64) -> Value {
    if x.is_nan() {
        return marker_obj("nan");
    }
    if x.is_infinite() {
        return marker_obj(if x < 0.0 { "-inf" } else { "inf" });
    }
    if x == 0.0 && x.is_sign_negative() {
        return marker_obj("-0.0");
    }
    match Number::from_f64(x) {
        Some(n) => Value::Number(n),
        None => Value::Null,
    }
}

fn int_value(i: i128) -> Value {
    if i >= i64::MIN as i128 && i <= i64::MAX as i128 {
        Value::Number(Number::from(i as i64))
    } else if i >= 0 && i <= u64::MAX as i128 {
        Value::Number(Number::from(i as u64))
    } else {
        encode_f64(i as f64)
    }
}

fn as_obj(v: &Value) -> Option<&Map<String, Value>> {
    if is_marker(v) {
        return None;
    }
    match v {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

fn as_arr(v: &Value) -> Option<&Vec<Value>> {
    match v {
        Value::Array(a) => Some(a),
        _ => None,
    }
}

fn as_obj_mut(v: &mut Value) -> Option<&mut Map<String, Value>> {
    if is_marker(v) {
        return None;
    }
    match v {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug)]
enum Num {
    Int(i128),
    Float(f64),
}

fn num_of(v: &Value) -> Option<Num> {
    if let Some(f) = marker(v) {
        return Some(Num::Float(f));
    }
    match v {
        Value::Bool(b) => Some(Num::Int(if *b { 1 } else { 0 })),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(Num::Int(i as i128))
            } else if let Some(u) = n.as_u64() {
                Some(Num::Int(u as i128))
            } else {
                n.as_f64().map(Num::Float)
            }
        }
        _ => None,
    }
}

fn num_f64(n: Num) -> f64 {
    match n {
        Num::Int(i) => i as f64,
        Num::Float(f) => f,
    }
}

fn py_isspace(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}

fn py_strip(s: &str) -> &str {
    s.trim_matches(py_isspace)
}

fn parse_py_float_string(s: &str) -> Option<f64> {
    let t = py_strip(s);
    if t.is_empty() {
        return None;
    }
    let mut sign = 1.0_f64;
    let mut rest = t;
    if let Some(r) = rest.strip_prefix('-') {
        sign = -1.0;
        rest = r;
    } else if let Some(r) = rest.strip_prefix('+') {
        rest = r;
    }
    let lower = rest.to_ascii_lowercase();
    if lower == "inf" || lower == "infinity" {
        return Some(sign * f64::INFINITY);
    }
    if lower == "nan" {
        return Some(f64::NAN);
    }
    let chars: Vec<char> = rest.chars().collect();
    let mut clean = String::new();
    let mut prev_digit = false;
    for i in 0..chars.len() {
        let c = chars[i];
        if c == '_' {
            if !prev_digit {
                return None;
            }
            let nxt = chars.get(i + 1).copied().unwrap_or('\0');
            if !nxt.is_ascii_digit() {
                return None;
            }
            prev_digit = false;
            continue;
        }
        if c.is_ascii_digit() {
            prev_digit = true;
            clean.push(c);
        } else {
            prev_digit = false;
            clean.push(c);
        }
    }
    if clean.is_empty() {
        return None;
    }
    match clean.parse::<f64>() {
        Ok(v) => Some(sign * v),
        Err(_) => None,
    }
}

fn to_f64(v: &Value) -> R<f64> {
    if let Some(f) = marker(v) {
        return Ok(f);
    }
    match v {
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => match n.as_f64() {
            Some(f) => Ok(f),
            None => err("OverflowError"),
        },
        Value::String(s) => match parse_py_float_string(s) {
            Some(f) => Ok(f),
            None => err("ValueError"),
        },
        _ => err("TypeError"),
    }
}

fn truthy(v: &Value) -> bool {
    if let Some(f) = marker(v) {
        return f != 0.0;
    }
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|x| x != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn py_float_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x < 0.0 { "-inf".to_string() } else { "inf".to_string() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0".to_string() } else { "0.0".to_string() };
    }
    let sci = format!("{:e}", x);
    let (mant, exp) = match sci.split_once('e') {
        Some(v) => v,
        None => return sci,
    };
    let exp: i32 = exp.parse().unwrap_or(0);
    let neg = mant.starts_with('-');
    let mant = mant.trim_start_matches('-');
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    if digits.is_empty() {
        return if neg { "-0.0".to_string() } else { "0.0".to_string() };
    }
    let decpt = exp + 1;
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if decpt <= -4 || decpt > 16 {
        out.push(digits.as_bytes()[0] as char);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        if exp < 0 {
            out.push('-');
        } else {
            out.push('+');
        }
        let ae = exp.abs();
        if ae < 10 {
            out.push('0');
        }
        out.push_str(&ae.to_string());
    } else if decpt <= 0 {
        out.push_str("0.");
        for _ in 0..(-decpt) {
            out.push('0');
        }
        out.push_str(&digits);
    } else {
        let dlen = digits.len() as i32;
        if decpt >= dlen {
            out.push_str(&digits);
            for _ in 0..(decpt - dlen) {
                out.push('0');
            }
            out.push_str(".0");
        } else {
            let k = decpt as usize;
            out.push_str(&digits[..k]);
            out.push('.');
            out.push_str(&digits[k..]);
        }
    }
    out
}

fn py_str_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn py_repr(v: &Value) -> String {
    if let Some(f) = marker(v) {
        return py_float_repr(f);
    }
    match v {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else if let Some(f) = n.as_f64() {
                py_float_repr(f)
            } else {
                String::new()
            }
        }
        Value::String(s) => py_str_repr(s),
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(py_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(o) => {
            let parts: Vec<String> = o
                .iter()
                .map(|(k, v)| format!("{}: {}", py_str_repr(k), py_repr(v)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

fn py_str(v: &Value) -> String {
    if let Some(f) = marker(v) {
        return py_float_repr(f);
    }
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Null => "None".to_string(),
        _ => py_repr(v),
    }
}

fn str_or_empty(v: &Value) -> String {
    if truthy(v) {
        py_str(v)
    } else {
        String::new()
    }
}

fn py_eq(a: &Value, b: &Value) -> bool {
    match (num_of(a), num_of(b)) {
        (Some(x), Some(y)) => match (x, y) {
            (Num::Int(i), Num::Int(j)) => i == j,
            _ => num_f64(x) == num_f64(y),
        },
        _ => {
            if is_marker(a) || is_marker(b) {
                return false;
            }
            match (a, b) {
                (Value::String(x), Value::String(y)) => x == y,
                (Value::Null, Value::Null) => true,
                (Value::Array(x), Value::Array(y)) => {
                    x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| py_eq(p, q))
                }
                (Value::Object(x), Value::Object(y)) => {
                    x.len() == y.len()
                        && x.iter()
                            .all(|(k, va)| y.get(k).map(|vb| py_eq(va, vb)).unwrap_or(false))
                }
                _ => false,
            }
        }
    }
}

fn py_gt(a: &Value, b: &Value) -> R<bool> {
    match (num_of(a), num_of(b)) {
        (Some(x), Some(y)) => Ok(num_f64(x) > num_f64(y)),
        _ => {
            if is_marker(a) || is_marker(b) {
                return err("TypeError");
            }
            match (a, b) {
                (Value::String(x), Value::String(y)) => Ok(x > y),
                _ => err("TypeError"),
            }
        }
    }
}

fn py_lt(a: &Value, b: &Value) -> R<bool> {
    match (num_of(a), num_of(b)) {
        (Some(x), Some(y)) => Ok(num_f64(x) < num_f64(y)),
        _ => {
            if is_marker(a) || is_marker(b) {
                return err("TypeError");
            }
            match (a, b) {
                (Value::String(x), Value::String(y)) => Ok(x < y),
                _ => err("TypeError"),
            }
        }
    }
}

fn py_contains(container: &Value, item: &Value) -> R<bool> {
    if is_marker(container) {
        return err("TypeError");
    }
    match container {
        Value::String(s) => match item {
            Value::String(t) => Ok(s.contains(t.as_str())),
            _ => err("TypeError"),
        },
        Value::Array(a) => {
            for x in a {
                if py_eq(x, item) {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        Value::Object(m) => match item {
            Value::String(t) => Ok(m.contains_key(t)),
            Value::Array(_) | Value::Object(_) => {
                if is_marker(item) {
                    Ok(false)
                } else {
                    err("TypeError")
                }
            }
            _ => Ok(false),
        },
        _ => err("TypeError"),
    }
}

fn index_py(v: &Value, i: i64) -> R<Value> {
    if is_marker(v) {
        return err("TypeError");
    }
    match v {
        Value::Array(a) => {
            let n = a.len() as i64;
            let idx = if i < 0 { n + i } else { i };
            if idx < 0 || idx >= n {
                err("IndexError")
            } else {
                Ok(a[idx as usize].clone())
            }
        }
        Value::Object(_) => err("KeyError"),
        Value::String(s) => {
            let chars: Vec<char> = s.chars().collect();
            let n = chars.len() as i64;
            let idx = if i < 0 { n + i } else { i };
            if idx < 0 || idx >= n {
                err("IndexError")
            } else {
                Ok(Value::String(chars[idx as usize].to_string()))
            }
        }
        _ => err("TypeError"),
    }
}

fn py_int(v: &Value) -> R<i128> {
    if let Some(f) = marker(v) {
        if f.is_nan() {
            return err("ValueError");
        }
        if f.is_infinite() {
            return err("OverflowError");
        }
        let t = f.trunc();
        if t < i128::MIN as f64 || t > i128::MAX as f64 {
            return err("OverflowError");
        }
        return Ok(t as i128);
    }
    match v {
        Value::Bool(b) => Ok(if *b { 1 } else { 0 }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i as i128)
            } else if let Some(u) = n.as_u64() {
                Ok(u as i128)
            } else if let Some(f) = n.as_f64() {
                let t = f.trunc();
                if t < i128::MIN as f64 || t > i128::MAX as f64 {
                    return err("OverflowError");
                }
                Ok(t as i128)
            } else {
                err("ValueError")
            }
        }
        Value::String(s) => {
            let t = py_strip(s);
            if t.is_empty() {
                return err("ValueError");
            }
            let (neg, rest) = if let Some(r) = t.strip_prefix('-') {
                (true, r)
            } else if let Some(r) = t.strip_prefix('+') {
                (false, r)
            } else {
                (false, t)
            };
            let chars: Vec<char> = rest.chars().collect();
            let mut digits = String::new();
            let mut prev_digit = false;
            for i in 0..chars.len() {
                let c = chars[i];
                if c == '_' {
                    if !prev_digit {
                        return err("ValueError");
                    }
                    let nxt = chars.get(i + 1).copied().unwrap_or('\0');
                    if !nxt.is_ascii_digit() {
                        return err("ValueError");
                    }
                    prev_digit = false;
                    continue;
                }
                if c.is_ascii_digit() {
                    prev_digit = true;
                    digits.push(c);
                } else {
                    return err("ValueError");
                }
            }
            if digits.is_empty() {
                return err("ValueError");
            }
            let mut val: i128 = 0;
            for c in digits.chars() {
                let d = c.to_digit(10).unwrap_or(0) as i128;
                val = match val.checked_mul(10).and_then(|x| x.checked_add(d)) {
                    Some(x) => x,
                    None => return err("ValueError"),
                };
            }
            Ok(if neg { -val } else { val })
        }
        _ => err("TypeError"),
    }
}

fn round_int(v: &Value) -> R<i128> {
    if let Some(f) = marker(v) {
        return round_int_f64(f);
    }
    match v {
        Value::Bool(b) => Ok(if *b { 1 } else { 0 }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i as i128)
            } else if let Some(u) = n.as_u64() {
                Ok(u as i128)
            } else if let Some(f) = n.as_f64() {
                round_int_f64(f)
            } else {
                err("ValueError")
            }
        }
        _ => err("TypeError"),
    }
}

fn round_int_f64(f: f64) -> R<i128> {
    if f.is_nan() {
        return err("ValueError");
    }
    if f.is_infinite() {
        return err("OverflowError");
    }
    let r = py::round(f);
    if r < i128::MIN as f64 || r > i128::MAX as f64 {
        return err("OverflowError");
    }
    Ok(r as i128)
}

fn round_nd_value(v: &Value, nd: usize) -> R<Value> {
    if let Some(f) = marker(v) {
        let r = py::round_nd(f, nd);
        return Ok(encode_f64(r));
    }
    match v {
        Value::Bool(b) => Ok(int_value(if *b { 1 } else { 0 })),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(int_value(i as i128))
            } else if let Some(u) = n.as_u64() {
                Ok(int_value(u as i128))
            } else if let Some(f) = n.as_f64() {
                Ok(encode_f64(py::round_nd(f, nd)))
            } else {
                err("ValueError")
            }
        }
        _ => err("TypeError"),
    }
}

fn num_sub(a: &Value, b: &Value) -> R<Value> {
    match (num_of(a), num_of(b)) {
        (Some(x), Some(y)) => match (x, y) {
            (Num::Int(i), Num::Int(j)) => Ok(int_value(i - j)),
            _ => Ok(encode_f64(num_f64(x) - num_f64(y))),
        },
        _ => err("TypeError"),
    }
}

fn num_div(a: &Value, b: &Value) -> R<Value> {
    match (num_of(a), num_of(b)) {
        (Some(x), Some(y)) => {
            let fb = num_f64(y);
            if fb == 0.0 {
                return err("ZeroDivisionError");
            }
            Ok(encode_f64(num_f64(x) / fb))
        }
        _ => err("TypeError"),
    }
}

// -- ascii / panel ----------------------------------------------------------

fn ascii_fold(text: &Value) -> R<Value> {
    let s: String = if !truthy(text) {
        String::new()
    } else {
        match text {
            Value::String(s) => s.clone(),
            _ => return err("AttributeError"),
        }
    };
    Ok(Value::String(fold_ascii(&s)))
}

fn fold_ascii(s: &str) -> String {
    let t = s.replace('đ', "d").replace('Đ', "D").replace('°', "");
    fold_nfd(&t)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn sub_degree_c(t: &str) -> String {
    let chars: Vec<char> = t.chars().collect();
    let n = chars.len();
    let mut out = String::new();
    let mut i = 0usize;
    while i < n {
        let mut matched: Option<usize> = None;
        if py_isspace(chars[i]) || chars[i] == '°' {
            let mut j = i;
            while j < n && py_isspace(chars[j]) {
                j += 1;
            }
            if j < n && chars[j] == '°' {
                j += 1;
                while j < n && py_isspace(chars[j]) {
                    j += 1;
                }
                if j < n && chars[j] == 'C' {
                    let k = j + 1;
                    if k >= n || !is_word(chars[k]) {
                        matched = Some(k);
                    }
                }
            }
        }
        if let Some(end) = matched {
            out.push('\u{2103}');
            i = end;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn sub_degree_ws(t: &str) -> String {
    let chars: Vec<char> = t.chars().collect();
    let n = chars.len();
    let mut out = String::new();
    let mut i = 0usize;
    while i < n {
        let mut matched: Option<usize> = None;
        if py_isspace(chars[i]) || chars[i] == '°' {
            let mut j = i;
            while j < n && py_isspace(chars[j]) {
                j += 1;
            }
            if j < n && chars[j] == '°' {
                j += 1;
                while j < n && py_isspace(chars[j]) {
                    j += 1;
                }
                matched = Some(j);
            }
        }
        if let Some(end) = matched {
            out.push(' ');
            i = end;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn panel_value(text: &Value, limit: &Value) -> R<Value> {
    let s: String = if !truthy(text) {
        String::new()
    } else {
        match text {
            Value::String(s) => s.clone(),
            _ => return err("TypeError"),
        }
    };
    let t = sub_degree_c(&s);
    let t2 = sub_degree_ws(&t);
    let folded = fold_ascii(&t2).trim_matches(py_isspace).to_string();
    let filtered: String = folded
        .chars()
        .filter(|c| c.is_ascii() || *c == '\u{2103}')
        .collect();
    let bytes = filtered.as_bytes();
    let sliced: &[u8] = if limit.is_null() {
        bytes
    } else {
        let i = slice_index(limit)?;
        let len = bytes.len() as i128;
        let stop = if i < 0 { (len + i).max(0) } else { i.min(len) };
        &bytes[0..stop as usize]
    };
    // bo byte cut giua ky tu: dung cach Python decode("utf-8","ignore")
    let dec = decode_ignore(sliced);
    let bytes = dec.into_bytes();
    let mut out = Map::new();
    let mut hex = String::with_capacity(bytes.len() * 2);
    for b in bytes.iter() {
        hex.push_str(&format!("{:02x}", b));
    }
    out.insert("$b".to_string(), Value::String(hex));
    Ok(Value::Object(out))
}

fn slice_index(v: &Value) -> R<i128> {
    if let Some(_f) = marker(v) {
        return err("TypeError");
    }
    match v {
        Value::Bool(b) => Ok(if *b { 1 } else { 0 }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i as i128)
            } else if let Some(u) = n.as_u64() {
                Ok(u as i128)
            } else {
                err("TypeError")
            }
        }
        _ => err("TypeError"),
    }
}

fn decode_ignore(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        let (need, min_cp) = if b < 0x80 {
            out.push(b as char);
            i += 1;
            continue;
        } else if (0xC0..0xE0).contains(&b) {
            (2usize, 0x80u32)
        } else if (0xE0..0xF0).contains(&b) {
            (3usize, 0x800u32)
        } else if (0xF0..0xF8).contains(&b) {
            (4usize, 0x10000u32)
        } else {
            i += 1;
            continue;
        };
        if i + need > bytes.len() {
            break;
        }
        let mut ok = true;
        let mut cp: u32 = (b as u32) & (0x7F >> need);
        for k in 1..need {
            let cb = bytes[i + k];
            if (cb & 0xC0) != 0x80 {
                ok = false;
                break;
            }
            cp = (cp << 6) | ((cb as u32) & 0x3F);
        }
        if !ok || cp < min_cp || cp > 0x10FFFF || (0xD800..=0xDFFF).contains(&cp) {
            i += 1;
            continue;
        }
        match char::from_u32(cp) {
            Some(c) => out.push(c),
            None => {}
        }
        i += need;
    }
    out
}

// -- danh sach khoa / find water --------------------------------------------

fn leakshield_keys(snap: &Value) -> R<Value> {
    let mut out = Map::new();
    let obj = match as_obj(snap) {
        Some(m) => m,
        None => return Ok(Value::Object(out)),
    };
    for (field, label, unit) in LEAK_FIELDS.iter() {
        let v = match obj.get(*field) {
            Some(x) => x,
            None => continue,
        };
        if v.is_null() {
            continue;
        }
        let fv = match to_f64(v) {
            Ok(f) => f,
            Err(e) => {
                if e.kind == "TypeError" || e.kind == "ValueError" {
                    continue;
                }
                return Err(e);
            }
        };
        out.insert(
            format!("[LEAKSHIELD] {label}"),
            Value::Array(vec![encode_f64(fv), Value::String(unit.to_string())]),
        );
    }
    Ok(Value::Object(out))
}

fn d5next_keys(snap: &Value) -> R<Value> {
    let mut out = Map::new();
    if as_obj(snap).is_none() {
        return Ok(Value::Object(out));
    }
    for (path, label, unit) in D5_FIELDS.iter() {
        let mut cur: Option<&Value> = Some(snap);
        for part in path.split('.') {
            cur = match cur {
                Some(v) => match as_obj(v) {
                    Some(m) => m.get(part),
                    None => None,
                },
                None => None,
            };
            if cur.is_none() {
                break;
            }
        }
        let v = match cur {
            Some(x) => x,
            None => continue,
        };
        if v.is_null() {
            continue;
        }
        let fv = match to_f64(v) {
            Ok(f) => f,
            Err(e) => {
                if e.kind == "TypeError" || e.kind == "ValueError" {
                    continue;
                }
                return Err(e);
            }
        };
        if *path == "fan.rpm" && fv <= 0.0 {
            continue;
        }
        out.insert(
            format!("[D5 NEXT] {label}"),
            Value::Array(vec![encode_f64(fv), Value::String(unit.to_string())]),
        );
    }
    Ok(Value::Object(out))
}

fn key_parts(key: &Value) -> (String, String, String) {
    let s = if truthy(key) { py_str(key) } else { String::new() };
    let mut pref = String::new();
    let mut rest = s.clone();
    if rest.starts_with('[') {
        if let Some(i) = rest.find(']') {
            pref = py_strip(&rest[1..i]).to_lowercase();
            rest = py_strip(&rest[i + 1..]).to_string();
        }
    }
    let (sensor, label) = match rest.rsplit_once(" / ") {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (String::new(), rest.clone()),
    };
    (
        pref,
        py_strip(&sensor).to_lowercase(),
        py_strip(&label).to_lowercase(),
    )
}

fn hub_parts(key: &Value) -> (String, String, String) {
    let s = py_str(key);
    let mut prefix = String::new();
    let mut rest = s.clone();
    if s.starts_with('[') {
        if let Some(i) = s.find(']') {
            prefix = s[1..i].to_string();
            rest = py_strip(&s[i + 1..]).to_string();
        }
    }
    let (sensor, label) = match rest.rsplit_once(" / ") {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (String::new(), rest.clone()),
    };
    (prefix, sensor.to_lowercase(), label.to_lowercase())
}

fn raw_value(raw: &Value) -> Value {
    if let Some(a) = as_arr(raw) {
        if a.is_empty() {
            Value::Null
        } else {
            a[0].clone()
        }
    } else {
        raw.clone()
    }
}

fn find_water_key(data: &Value, source: &Value) -> R<Value> {
    let obj = match as_obj(data) {
        Some(m) => m,
        None => return Ok(Value::Null),
    };
    let src0 = if truthy(source) { py_str(source) } else { "auto".to_string() };
    let src = py_strip(&src0).to_string();
    let src = if src.is_empty() { "auto".to_string() } else { src };
    if src != "auto" {
        return Ok(if obj.contains_key(&src) {
            Value::String(src)
        } else {
            Value::Null
        });
    }
    let mut rows: Vec<(String, String, String, String, Option<Value>)> = Vec::new();
    for (k, v) in obj.iter() {
        if k == VIRTUAL_WATER {
            continue;
        }
        let (pref, sensor, label) = key_parts(&Value::String(k.clone()));
        let val = raw_value(v);
        let val = if val.is_null() { None } else { Some(val) };
        rows.push((k.clone(), pref, sensor, label, val));
    }
    let is_hw = |p: &str| p == "hwinfo" || p == "hwinfo-reg";
    let pick = |pred: &dyn Fn(&str, &str, &str) -> bool| -> Option<String> {
        for r in rows.iter() {
            if r.4.is_some() && pred(&r.1, &r.2, &r.3) {
                return Some(r.0.clone());
            }
        }
        for r in rows.iter() {
            if pred(&r.1, &r.2, &r.3) {
                return Some(r.0.clone());
            }
        }
        None
    };
    let water_labels = ["water temperature", "nhiệt độ nước", "nhiệt độ nước làm mát"];
    if let Some(f) = pick(&|p, _s, l| is_hw(p) && l.starts_with("t_sensor")) {
        return Ok(Value::String(f));
    }
    if let Some(f) = pick(&|_p, _s, l| l.starts_with("t_sensor")) {
        return Ok(Value::String(f));
    }
    if let Some(f) = pick(&|p, _s, l| is_hw(p) && water_labels.iter().any(|w| l.contains(w))) {
        return Ok(Value::String(f));
    }
    Ok(match pick(&|_p, _s, l| water_labels.iter().any(|w| l.contains(w))) {
        Some(k) => Value::String(k),
        None => Value::Null,
    })
}

fn guess_unit(key: &Value) -> R<String> {
    let k = if truthy(key) {
        match key {
            Value::String(s) => s.to_lowercase(),
            _ => return err("AttributeError"),
        }
    } else {
        String::new()
    };
    let is_virtual = match key {
        Value::String(s) => s == VIRTUAL_CPU || s == VIRTUAL_RAM || s == VIRTUAL_WATER,
        _ => false,
    };
    if is_virtual
        || ["temp", "tctl", "tdie", "nhiet", "hot spot", "hotspot"]
            .iter()
            .any(|t| k.contains(t))
    {
        return Ok("\u{00b0}C".to_string());
    }
    if ["power", "ppt", "watt", "cong suat"].iter().any(|t| k.contains(t)) {
        return Ok("W".to_string());
    }
    if ["load", "usage", "utiliz"].iter().any(|t| k.contains(t)) {
        return Ok("%".to_string());
    }
    if k.contains("clock") || k.contains("mhz") {
        return Ok("MHz".to_string());
    }
    if k.contains("rpm") || k.contains("fan") {
        return Ok("RPM".to_string());
    }
    if k.contains("volt") || k.contains("vcore") {
        return Ok("V".to_string());
    }
    Ok(String::new())
}

fn norm_unit(unit: &Value, key: &Value) -> R<String> {
    let u0: String = if truthy(unit) {
        match unit {
            Value::String(s) => s.clone(),
            _ => return err("AttributeError"),
        }
    } else {
        String::new()
    };
    let u = u0.replace('\u{00c2}', "");
    let u = py_strip(&u).to_string();
    let up = u.to_uppercase();
    if up == "C"
        || up == "\u{00b0}C"
        || up == "\u{2103}"
        || (up.ends_with('C') && u.to_lowercase().contains("deg"))
    {
        return Ok("\u{00b0}C".to_string());
    }
    if !u.is_empty() {
        Ok(u)
    } else {
        guess_unit(key)
    }
}

fn join_unit_str(num: &str, unit: &str) -> String {
    if unit.is_empty() {
        return num.to_string();
    }
    let first = unit.chars().next().unwrap_or(' ');
    if first == '\u{00b0}' || first == '%' {
        format!("{num}{unit}")
    } else {
        format!("{num} {unit}")
    }
}

fn join_unit(num: &Value, unit: &Value) -> R<Value> {
    if !truthy(unit) {
        return Ok(num.clone());
    }
    if is_marker(unit) {
        return err("TypeError");
    }
    let (sep, unit_str) = match unit {
        Value::String(s) => {
            let first = s.chars().next().unwrap_or(' ');
            let sep = if first == '\u{00b0}' || first == '%' { "" } else { " " };
            (sep.to_string(), s.clone())
        }
        Value::Array(a) => {
            if a.is_empty() {
                return Ok(num.clone());
            }
            let item = &a[0];
            let cond = match item {
                Value::String(t) => t.is_empty() || "\u{00b0}%".contains(t.as_str()),
                _ => return err("TypeError"),
            };
            let sep = if cond { "" } else { " " };
            (sep.to_string(), py_str(unit))
        }
        Value::Object(_) => return err("KeyError"),
        _ => return err("TypeError"),
    };
    Ok(Value::String(format!("{}{}{}", py_str(num), sep, unit_str)))
}

// -- format -----------------------------------------------------------------

#[derive(Clone, Debug)]
struct Spec {
    fill: char,
    has_fill: bool,
    align: Option<char>,
    sign: Option<char>,
    z: bool,
    alt: bool,
    zero: bool,
    width: usize,
    grouping: Option<char>,
    precision: Option<usize>,
    ty: Option<char>,
}

fn parse_spec(spec: &str) -> R<Spec> {
    let c: Vec<char> = spec.chars().collect();
    let n = c.len();
    let mut i = 0usize;
    let mut sp = Spec {
        fill: ' ',
        has_fill: false,
        align: None,
        sign: None,
        z: false,
        alt: false,
        zero: false,
        width: 0,
        grouping: None,
        precision: None,
        ty: None,
    };
    if n >= 2 && matches!(c[1], '<' | '>' | '^' | '=') {
        sp.fill = c[0];
        sp.has_fill = true;
        sp.align = Some(c[1]);
        i = 2;
    } else if n >= 1 && matches!(c[0], '<' | '>' | '^' | '=') {
        sp.align = Some(c[0]);
        i = 1;
    }
    if i < n && matches!(c[i], '+' | '-' | ' ') {
        sp.sign = Some(c[i]);
        i += 1;
    }
    if i < n && c[i] == 'z' {
        sp.z = true;
        i += 1;
    }
    if i < n && c[i] == '#' {
        sp.alt = true;
        i += 1;
    }
    if i < n && c[i] == '0' {
        sp.zero = true;
        i += 1;
    }
    while i < n && c[i].is_ascii_digit() {
        sp.width = sp.width.saturating_mul(10).saturating_add(c[i].to_digit(10).unwrap_or(0) as usize);
        i += 1;
    }
    if i < n && (c[i] == ',' || c[i] == '_') {
        sp.grouping = Some(c[i]);
        i += 1;
    }
    if i < n && c[i] == '.' {
        i += 1;
        let mut p = 0usize;
        let mut any = false;
        while i < n && c[i].is_ascii_digit() {
            any = true;
            p = p.saturating_mul(10).saturating_add(c[i].to_digit(10).unwrap_or(0) as usize);
            i += 1;
        }
        if !any {
            return err("ValueError");
        }
        sp.precision = Some(p);
    }
    if i < n {
        let ch = c[i];
        if matches!(ch, 'b' | 'c' | 'd' | 'e' | 'E' | 'f' | 'F' | 'g' | 'G' | 'n' | 'o' | 's' | 'x' | 'X' | '%') {
            sp.ty = Some(ch);
            i += 1;
        } else {
            return err("ValueError");
        }
        if i < n {
            return err("ValueError");
        }
    }
    Ok(sp)
}

fn group_digits(digits: &str, group: usize, sep: char) -> String {
    let chars: Vec<char> = digits.chars().collect();
    let n = chars.len();
    let mut out = String::new();
    for (idx, ch) in chars.iter().enumerate() {
        if idx > 0 && group > 0 && (n - idx) % group == 0 {
            out.push(sep);
        }
        out.push(*ch);
    }
    out
}

fn pad_body(body: String, head_chars: usize, sp: &Spec, default_align: char, is_numeric: bool) -> R<String> {
    let len = body.chars().count();
    if len >= sp.width {
        return Ok(body);
    }
    let pad_n = sp.width - len;
    let align = match sp.align {
        Some(a) => a,
        None => {
            if is_numeric && sp.zero {
                '='
            } else {
                default_align
            }
        }
    };
    let fill = if sp.has_fill {
        sp.fill
    } else if sp.zero {
        '0'
    } else {
        ' '
    };
    match align {
        '<' => Ok(format!("{}{}", body, std::iter::repeat(fill).take(pad_n).collect::<String>())),
        '>' => Ok(format!("{}{}", std::iter::repeat(fill).take(pad_n).collect::<String>(), body)),
        '^' => {
            let left = pad_n / 2;
            let right = pad_n - left;
            Ok(format!(
                "{}{}{}",
                std::iter::repeat(fill).take(left).collect::<String>(),
                body,
                std::iter::repeat(fill).take(right).collect::<String>()
            ))
        }
        '=' => {
            if !is_numeric {
                return err("ValueError");
            }
            let chars: Vec<char> = body.chars().collect();
            let h = head_chars.min(chars.len());
            let head: String = chars[..h].iter().collect();
            let tail: String = chars[h..].iter().collect();
            Ok(format!(
                "{}{}{}",
                head,
                std::iter::repeat(fill).take(pad_n).collect::<String>(),
                tail
            ))
        }
        _ => Ok(body),
    }
}

fn to_base(mut n: u128, base: u32) -> String {
    if n == 0 {
        return "0".to_string();
    }
    let mut digits = Vec::new();
    let b = base as u128;
    while n > 0 {
        let d = (n % b) as u32;
        digits.push(std::char::from_digit(d, base).unwrap_or('0'));
        n /= b;
    }
    digits.reverse();
    digits.into_iter().collect()
}

fn format_string(s: &str, sp: &Spec) -> R<String> {
    if let Some(t) = sp.ty {
        if t != 's' {
            return err("ValueError");
        }
    }
    if sp.sign.is_some() || sp.alt || sp.grouping.is_some() || sp.z || sp.align == Some('=') {
        return err("ValueError");
    }
    let body: String = match sp.precision {
        Some(p) => s.chars().take(p).collect(),
        None => s.to_string(),
    };
    pad_body(body, 0, sp, '<', false)
}

fn trim_trailing_zeros(s: &mut String) {
    if !s.contains('.') {
        return;
    }
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
}

fn fmt_exp(abs: f64, prec: usize, upper: bool) -> String {
    let s = format!("{:.*e}", prec, abs);
    let (mant, exp_s) = match s.split_once('e') {
        Some(v) => v,
        None => (s.as_str(), "0"),
    };
    let exp: i32 = exp_s.parse().unwrap_or(0);
    let mut out = String::from(mant);
    out.push(if upper { 'E' } else { 'e' });
    if exp < 0 {
        out.push('-');
    } else {
        out.push('+');
    }
    let ae = exp.abs();
    if ae < 10 {
        out.push('0');
    }
    out.push_str(&ae.to_string());
    out
}

fn fmt_general(abs: f64, prec: usize, upper: bool, alt: bool) -> String {
    let p = if prec == 0 { 1 } else { prec };
    let e_str = format!("{:.*e}", p - 1, abs);
    let (mant, exp_s) = match e_str.split_once('e') {
        Some(v) => v,
        None => (e_str.as_str(), "0"),
    };
    let exp: i32 = exp_s.parse().unwrap_or(0);
    let use_sci = exp < -4 || exp >= p as i32;
    if use_sci {
        let mut m = mant.to_string();
        if alt {
            if !m.contains('.') {
                m.push('.');
            }
        } else {
            trim_trailing_zeros(&mut m);
        }
        let mut out = m;
        out.push(if upper { 'E' } else { 'e' });
        if exp < 0 {
            out.push('-');
        } else {
            out.push('+');
        }
        let ae = exp.abs();
        if ae < 10 {
            out.push('0');
        }
        out.push_str(&ae.to_string());
        out
    } else {
        let decimals = (p as i32 - 1 - exp).max(0) as usize;
        let mut s = format!("{:.*}", decimals, abs);
        if alt {
            if !s.contains('.') {
                s.push('.');
            }
        } else {
            trim_trailing_zeros(&mut s);
        }
        s
    }
}

fn group_float(body: &str, sep: char) -> String {
    let (core, suffix) = match body.strip_suffix('%') {
        Some(c) => (c, "%"),
        None => (body, ""),
    };
    match core.split_once('.') {
        Some((int_part, frac)) => format!("{}.{}{}", group_digits(int_part, 3, sep), frac, suffix),
        None => format!("{}{}", group_digits(core, 3, sep), suffix),
    }
}

fn is_zero_magnitude(body: &str) -> bool {
    for c in body.chars() {
        if c.is_ascii_digit() {
            if c != '0' {
                return false;
            }
        } else if matches!(c, 'e' | 'E') {
            break;
        }
    }
    true
}

fn format_num_float(x: f64, sp: &Spec) -> R<String> {
    if let Some(t) = sp.ty {
        if matches!(t, 'd' | 'x' | 'X' | 'b' | 'o' | 'c' | 's') {
            return err("ValueError");
        }
    }
    let upper = matches!(sp.ty, Some('E') | Some('F') | Some('G'));
    if !x.is_finite() {
        let (neg, mag) = if x.is_nan() {
            (false, "nan")
        } else if x.is_sign_negative() {
            (true, "inf")
        } else {
            (false, "inf")
        };
        let mag = if upper { mag.to_uppercase() } else { mag.to_string() };
        let sign = if neg {
            "-".to_string()
        } else {
            match sp.sign {
                Some('+') => "+".to_string(),
                Some(' ') => " ".to_string(),
                _ => String::new(),
            }
        };
        let head = sign.chars().count();
        let body = format!("{}{}", sign, mag);
        return pad_body(body, head, sp, '>', true);
    }
    let neg = x.is_sign_negative();
    let abs = x.abs();
    let sign = if neg {
        "-".to_string()
    } else {
        match sp.sign {
            Some('+') => "+".to_string(),
            Some(' ') => " ".to_string(),
            _ => String::new(),
        }
    };
    let mut body_mag;
    let mut groupable = true;
    match sp.ty {
        Some('f') | Some('F') => {
            let p = sp.precision.unwrap_or(6);
            body_mag = format!("{:.*}", p, abs);
        }
        Some('e') | Some('E') => {
            if sp.grouping.is_some() {
                return err("ValueError");
            }
            let p = sp.precision.unwrap_or(6);
            body_mag = fmt_exp(abs, p, upper);
            groupable = false;
        }
        Some('g') | Some('G') => {
            if sp.grouping.is_some() {
                return err("ValueError");
            }
            let p = sp.precision.unwrap_or(6);
            body_mag = fmt_general(abs, p, upper, sp.alt);
            groupable = false;
        }
        Some('n') => {
            let p = sp.precision.unwrap_or(6);
            body_mag = fmt_general(abs, p, false, sp.alt);
            groupable = false;
        }
        Some('%') => {
            let p = sp.precision.unwrap_or(6);
            body_mag = format!("{:.*}", p, abs * 100.0);
            body_mag.push('%');
        }
        None => {
            if let Some(p) = sp.precision {
                body_mag = fmt_general(abs, p, false, sp.alt);
                groupable = false;
            } else {
                body_mag = py_float_repr(abs);
                if sp.alt && !body_mag.contains('.') && !body_mag.contains('e') {
                    body_mag.push('.');
                }
            }
        }
        _ => return err("ValueError"),
    }
    if let Some(g) = sp.grouping {
        if groupable && !body_mag.contains('e') && !body_mag.contains('E') {
            body_mag = group_float(&body_mag, g);
        }
    }
    let mut sign_s = sign;
    if sp.z && neg && is_zero_magnitude(&body_mag) {
        sign_s.clear();
    }
    let head = sign_s.chars().count();
    let body = format!("{}{}", sign_s, body_mag);
    pad_body(body, head, sp, '>', true)
}

fn format_int_value(i: i128, sp: &Spec) -> R<String> {
    if let Some(t) = sp.ty {
        if t == 's' {
            return err("ValueError");
        }
        if t == 'c' {
            if i < 0 || i > 0x10FFFF {
                return err("OverflowError");
            }
            let ch = std::char::from_u32(i as u32).unwrap_or('\u{FFFD}');
            let body = ch.to_string();
            return pad_body(body, 0, sp, '>', true);
        }
    }
    if sp.precision.is_some() {
        return err("ValueError");
    }
    let neg = i < 0;
    let mag: u128 = if neg { i.unsigned_abs() } else { i as u128 };
    let base: u32 = match sp.ty {
        Some('x') | Some('X') => 16,
        Some('b') => 2,
        Some('o') => 8,
        _ => 10,
    };
    let mut digits = to_base(mag, base);
    if sp.ty == Some('X') {
        digits = digits.to_uppercase();
    }
    if let Some(g) = sp.grouping {
        let nondec = matches!(sp.ty, Some('x') | Some('X') | Some('b') | Some('o'));
        if g == ',' && nondec {
            return err("ValueError");
        }
        if g == '_' && nondec {
            digits = group_digits(&digits, 4, '_');
        } else {
            digits = group_digits(&digits, 3, g);
        }
    }
    let prefix = if sp.alt {
        match sp.ty {
            Some('x') => "0x",
            Some('X') => "0X",
            Some('b') => "0b",
            Some('o') => "0o",
            _ => "",
        }
    } else {
        ""
    };
    let sign = if neg {
        "-".to_string()
    } else {
        match sp.sign {
            Some('+') => "+".to_string(),
            Some(' ') => " ".to_string(),
            _ => String::new(),
        }
    };
    let head = sign.chars().count() + prefix.chars().count();
    let body = format!("{}{}{}", sign, prefix, digits);
    pad_body(body, head, sp, '>', true)
}

fn format_int_dispatch(i: i128, sp: &Spec) -> R<String> {
    if let Some(t) = sp.ty {
        match t {
            'f' | 'F' | 'e' | 'E' | 'g' | 'G' | '%' => {
                let f = i as f64;
                return format_num_float(f, sp);
            }
            's' => return err("ValueError"),
            _ => {}
        }
    }
    format_int_value(i, sp)
}

fn py_format(val: &Value, spec: &str) -> R<String> {
    if spec.is_empty() {
        return Ok(py_str(val));
    }
    let sp = parse_spec(spec)?;
    if let Some(f) = marker(val) {
        return format_num_float(f, &sp);
    }
    match val {
        Value::String(s) => format_string(s, &sp),
        Value::Bool(b) => format_int_dispatch(if *b { 1 } else { 0 }, &sp),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                format_int_dispatch(i as i128, &sp)
            } else if let Some(u) = n.as_u64() {
                format_int_dispatch(u as i128, &sp)
            } else if let Some(f) = n.as_f64() {
                format_num_float(f, &sp)
            } else {
                err("ValueError")
            }
        }
        _ => err("TypeError"),
    }
}

fn format_string_template(fmt: &str, val: &Value) -> R<String> {
    let chars: Vec<char> = fmt.chars().collect();
    let n = chars.len();
    let mut out = String::new();
    let mut i = 0usize;
    let mut auto_idx = 0usize;
    while i < n {
        match chars[i] {
            '{' => {
                if i + 1 < n && chars[i + 1] == '{' {
                    out.push('{');
                    i += 2;
                } else {
                    let mut j = i + 1;
                    while j < n && chars[j] != '}' {
                        j += 1;
                    }
                    if j >= n {
                        return err("ValueError");
                    }
                    let content: String = chars[i + 1..j].iter().collect();
                    let (fname, spec) = match content.find(':') {
                        Some(k) => (content[..k].to_string(), content[k + 1..].to_string()),
                        None => (content.clone(), String::new()),
                    };
                    let fname = match fname.find('!') {
                        Some(k) => fname[..k].to_string(),
                        None => fname,
                    };
                    if fname.is_empty() {
                        if auto_idx != 0 {
                            return err("IndexError");
                        }
                        auto_idx += 1;
                    } else if fname != "0" {
                        if fname.chars().all(|c| c.is_ascii_digit()) {
                            return err("IndexError");
                        }
                        return err("ValueError");
                    }
                    let piece = py_format(val, &spec)?;
                    out.push_str(&piece);
                    i = j + 1;
                }
            }
            '}' => {
                if i + 1 < n && chars[i + 1] == '}' {
                    out.push('}');
                    i += 2;
                } else {
                    return err("ValueError");
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    Ok(out)
}

fn format_value(val: &Value, unit: &Value, fmt: &Value, key: &Value) -> R<Value> {
    let s: String = if !truthy(fmt) {
        format_string_template("{:.0f}", val)?
    } else {
        match fmt {
            Value::String(f) => match format_string_template(f, val) {
                Ok(x) => x,
                Err(_) => py_format(val, ".0f")?,
            },
            _ => py_format(val, ".0f")?,
        }
    };
    let u = norm_unit(unit, key)?;
    Ok(Value::String(join_unit_str(&s, &u)))
}

// -- virtual / sensor hub ---------------------------------------------------

fn unpack_pair(v: &Value) -> R<(Value, Value)> {
    if is_marker(v) {
        return err("TypeError");
    }
    match v {
        Value::Array(a) => {
            if a.len() == 2 {
                Ok((a[0].clone(), a[1].clone()))
            } else {
                err("ValueError")
            }
        }
        Value::String(s) => {
            let chars: Vec<char> = s.chars().collect();
            if chars.len() == 2 {
                Ok((
                    Value::String(chars[0].to_string()),
                    Value::String(chars[1].to_string()),
                ))
            } else {
                err("ValueError")
            }
        }
        Value::Object(m) => {
            if m.len() == 2 {
                let keys: Vec<String> = m.keys().cloned().collect();
                Ok((
                    Value::String(keys[0].clone()),
                    Value::String(keys[1].clone()),
                ))
            } else {
                err("ValueError")
            }
        }
        _ => err("TypeError"),
    }
}

fn virtual_impl(hw: &Value) -> R<Value> {
    let obj = match as_obj(hw) {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    let mut out = Map::new();
    let mut cpu: Option<(Value, Value)> = None;
    for want in ["CPU (Tctl/Tdie)", "CPU Package", "CPU Tctl", "CPU Die (average)"] {
        let suffix = format!("/ {want}");
        for (k, raw) in obj.iter() {
            if k.ends_with(&suffix) {
                let (v, u) = unpack_pair(raw)?;
                if py_contains(&u, &Value::String("C".to_string()))? {
                    cpu = Some((v, u));
                    break;
                }
            }
        }
        if cpu.is_some() {
            break;
        }
    }
    if let Some((v, u)) = cpu {
        out.insert(VIRTUAL_CPU.to_string(), Value::Array(vec![v, u]));
    }
    let mut rams: Vec<(Value, Value)> = Vec::new();
    for (k, raw) in obj.iter() {
        let (v, u) = unpack_pair(raw)?;
        if !py_contains(&u, &Value::String("C".to_string()))? {
            continue;
        }
        if !py_lt(&Value::from(0), &v)? {
            continue;
        }
        if !py_lt(&v, &Value::from(150))? {
            continue;
        }
        let sensor_part = k.split(" / ").next().unwrap_or("");
        if k.contains("SPD Hub Temperature")
            || (sensor_part.contains("DIMM") && k.contains("Temperature"))
        {
            rams.push((v, u));
        }
    }
    if !rams.is_empty() {
        let mut best = 0usize;
        for j in 1..rams.len() {
            if py_gt(&rams[j].0, &rams[best].0)? {
                best = j;
            }
        }
        let (v, u) = rams[best].clone();
        out.insert(VIRTUAL_RAM.to_string(), Value::Array(vec![v, u]));
    }
    Ok(Value::Object(out))
}

fn index_string(v: &Value, key: &str) -> R<Value> {
    if is_marker(v) {
        return err("TypeError");
    }
    match v {
        Value::Object(m) => match m.get(key) {
            Some(x) => Ok(x.clone()),
            None => err("KeyError"),
        },
        _ => err("TypeError"),
    }
}

fn update_prefixed(src: &Value, prefix: &str, data: &mut Map<String, Value>) -> R<()> {
    let m = match as_obj(src) {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    for (k, v) in m.iter() {
        data.insert(format!("{prefix}{k}"), v.clone());
    }
    Ok(())
}

fn sensor_hub_read(inp: &Value) -> R<Value> {
    let obj = match as_obj(inp) {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    let mut data = Map::new();
    if let Some(basic) = obj.get("basic") {
        if !basic.is_null() {
            update_prefixed(basic, "[Cơ bản] ", &mut data)?;
        }
    }
    let mut hw_val = Value::Object(Map::new());
    if let Some(hw) = obj.get("hw") {
        if !hw.is_null() {
            let m = match as_obj(hw) {
                Some(m) => m,
                None => return err("AttributeError"),
            };
            hw_val = hw.clone();
            for (k, v) in m.iter() {
                data.insert(format!("[HWiNFO] {k}"), v.clone());
            }
            let virt = virtual_impl(&hw_val)?;
            if let Some(vm) = as_obj(&virt) {
                for (k, v) in vm.iter() {
                    data.insert(k.clone(), v.clone());
                }
            }
        }
    }
    let hw_truthy = match &hw_val {
        Value::Object(m) => !m.is_empty(),
        _ => truthy(&hw_val),
    };
    if !hw_truthy {
        if let Some(reg) = obj.get("reg") {
            if truthy(reg) {
                update_prefixed(reg, "[HWiNFO-REG] ", &mut data)?;
            }
        }
    }
    if let Some(lhm) = obj.get("lhm") {
        if !lhm.is_null() {
            update_prefixed(lhm, "[Tự đọc] ", &mut data)?;
            let v = obj.get("lhm_virtual").cloned().unwrap_or(Value::Null);
            let v = if v.is_null() { Value::Object(Map::new()) } else { v };
            if py_contains(&v, &Value::String("cpu".to_string()))? {
                let val = index_string(&v, "cpu")?;
                data.insert(VIRTUAL_CPU.to_string(), val);
            }
            if py_contains(&v, &Value::String("ram".to_string()))? {
                let val = index_string(&v, "ram")?;
                data.insert(VIRTUAL_RAM.to_string(), val);
            }
        }
    }
    if let Some(leak) = obj.get("leak") {
        if let Ok(v) = leakshield_keys(leak) {
            if let Some(m) = as_obj(&v) {
                for (k, val) in m.iter() {
                    data.insert(k.clone(), val.clone());
                }
            }
        }
    }
    if let Some(d5) = obj.get("d5") {
        if let Ok(v) = d5next_keys(d5) {
            if let Some(m) = as_obj(&v) {
                for (k, val) in m.iter() {
                    data.insert(k.clone(), val.clone());
                }
            }
        }
    }
    let src = obj.get("water_source").cloned().unwrap_or(Value::Null);
    let data_val = Value::Object(data.clone());
    let wkey = find_water_key(&data_val, &src)?;
    let mut wval = Value::Null;
    if truthy(&wkey) {
        let key = match &wkey {
            Value::String(s) => s.clone(),
            _ => return err("KeyError"),
        };
        if let Some(rawv) = data.get(&key).cloned() {
            let raw = raw_value(&rawv);
            if !raw.is_null() {
                match to_f64(&raw) {
                    Ok(f) => wval = encode_f64(f),
                    Err(e) => {
                        if e.kind != "TypeError" && e.kind != "ValueError" {
                            return Err(e);
                        }
                    }
                }
            }
        }
    }
    data.insert(
        VIRTUAL_WATER.to_string(),
        Value::Array(vec![wval, Value::String("°C".to_string())]),
    );
    let fps = obj.get("fps").cloned().unwrap_or(Value::Null);
    data.insert(
        VIRTUAL_FPS.to_string(),
        Value::Array(vec![fps, Value::String(String::new())]),
    );
    Ok(Value::Object(data))
}

fn basic_sensors_read(inp: &Value) -> R<Value> {
    let obj = match as_obj(inp) {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    let mut out = Map::new();
    if let Some(ps) = obj.get("ps") {
        if !ps.is_null() {
            let psobj = match as_obj(ps) {
                Some(m) => m,
                None => return err("AttributeError"),
            };
            let cpu = psobj.get("cpu_percent").cloned().unwrap_or(Value::Null);
            out.insert(
                "CPU / Load".to_string(),
                Value::Array(vec![cpu, Value::String("%".to_string())]),
            );
            let f = psobj.get("cpu_freq").cloned().unwrap_or(Value::Null);
            if !f.is_null() {
                let fobj = match as_obj(&f) {
                    Some(m) => m,
                    None => return err("TypeError"),
                };
                let cur = match fobj.get("current") {
                    Some(x) => x.clone(),
                    None => return err("AttributeError"),
                };
                out.insert(
                    "CPU / Clock".to_string(),
                    Value::Array(vec![cur, Value::String("MHz".to_string())]),
                );
            }
            let v = psobj.get("vm").cloned().unwrap_or(Value::Null);
            if v.is_null() {
                return err("AttributeError");
            }
            let vm = match as_obj(&v) {
                Some(m) => m,
                None => return err("TypeError"),
            };
            let used = match vm.get("used") {
                Some(x) => x.clone(),
                None => return err("AttributeError"),
            };
            let used_gb = num_div(&used, &Value::from(1073741824i64))?;
            out.insert(
                "RAM / Used".to_string(),
                Value::Array(vec![used_gb, Value::String("GB".to_string())]),
            );
            let percent = match vm.get("percent") {
                Some(x) => x.clone(),
                None => return err("AttributeError"),
            };
            out.insert(
                "RAM / Load".to_string(),
                Value::Array(vec![percent, Value::String("%".to_string())]),
            );
        }
    }
    if let Some(nv) = obj.get("nv") {
        if !nv.is_null() {
            if let Some(nvobj) = as_obj(nv) {
                let mut step = || -> R<()> {
                    let temp = nvobj.get("temp").cloned().unwrap_or(Value::Null);
                    out.insert(
                        "GPU / Temp".to_string(),
                        Value::Array(vec![temp, Value::String("°C".to_string())]),
                    );
                    let load = nvobj.get("load").cloned().unwrap_or(Value::Null);
                    out.insert(
                        "GPU / Load".to_string(),
                        Value::Array(vec![load, Value::String("%".to_string())]),
                    );
                    let power = nvobj.get("power").cloned().unwrap_or(Value::Null);
                    let pv = num_div(&power, &Value::from(1000i64))?;
                    out.insert(
                        "GPU / Power".to_string(),
                        Value::Array(vec![pv, Value::String("W".to_string())]),
                    );
                    let clock = nvobj.get("clock").cloned().unwrap_or(Value::Null);
                    out.insert(
                        "GPU / Clock".to_string(),
                        Value::Array(vec![clock, Value::String("MHz".to_string())]),
                    );
                    let vram = nvobj.get("vram_used").cloned().unwrap_or(Value::Null);
                    let vgb = num_div(&vram, &Value::from(1073741824i64))?;
                    out.insert(
                        "GPU / VRAM Used".to_string(),
                        Value::Array(vec![vgb, Value::String("GB".to_string())]),
                    );
                    Ok(())
                };
                let _ = step();
            }
        }
    }
    Ok(Value::Object(out))
}

// -- _hub_parts / _hub_num / _find_hub / water sources ----------------------

fn to_float_after(v: &Value) -> Option<f64> {
    if let Some(f) = marker(v) {
        return if f.is_finite() { Some(f) } else { None };
    }
    match v {
        Value::Bool(_) | Value::Null => None,
        Value::Number(n) => n.as_f64().filter(|f| f.is_finite()),
        Value::String(s) => {
            let t = py_strip(s);
            let t = t.replace('%', "").replace('\u{00a0}', "").replace(',', ".");
            parse_py_float_string(&t).filter(|f| f.is_finite())
        }
        _ => None,
    }
}

fn to_float_turzx(value: &Value) -> Option<f64> {
    if let Some(f) = marker(value) {
        return if f.is_finite() { Some(f) } else { None };
    }
    match value {
        Value::Object(m) => match m.get("value") {
            Some(x) => to_float_after(x),
            None => None,
        },
        Value::Array(a) => {
            if a.len() >= 2 && matches!(a[1], Value::String(_)) {
                to_float_after(&a[0])
            } else {
                None
            }
        }
        _ => to_float_after(value),
    }
}

fn hub_num(raw: &Value) -> Value {
    let inner = if let Some(a) = as_arr(raw) {
        if a.is_empty() {
            return Value::Null;
        }
        a[0].clone()
    } else {
        raw.clone()
    };
    match to_float_turzx(&inner) {
        Some(f) => encode_f64(f),
        None => Value::Null,
    }
}

fn hub_unit(raw: &Value) -> String {
    if let Some(a) = as_arr(raw) {
        if a.len() >= 2 {
            return str_or_empty(&a[1]);
        }
    }
    String::new()
}

fn collect_iter(v: &Value) -> R<Vec<Value>> {
    if is_marker(v) {
        return err("TypeError");
    }
    match v {
        Value::Array(a) => Ok(a.clone()),
        Value::String(s) => Ok(s.chars().map(|c| Value::String(c.to_string())).collect()),
        Value::Object(m) => Ok(m.keys().map(|k| Value::String(k.clone())).collect()),
        _ => err("TypeError"),
    }
}

fn find_hub(
    hub: &Value,
    labels: &Value,
    sensor_pats: &Value,
    prefixes: &Value,
    starts: bool,
) -> R<Value> {
    let obj = match as_obj(hub) {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    for (key, raw) in obj.iter() {
        let (prefix, sensor, label) = hub_parts(&Value::String(key.clone()));
        if truthy(prefixes) {
            let contained = py_contains(prefixes, &Value::String(prefix.clone()))?;
            if !contained {
                continue;
            }
        }
        if truthy(sensor_pats) {
            let iter = collect_iter(sensor_pats)?;
            let mut any = false;
            for sp in iter.iter() {
                if py_contains(&Value::String(sensor.clone()), sp)? {
                    any = true;
                    break;
                }
            }
            if !any {
                continue;
            }
        }
        let mut matched = false;
        let label_iter = collect_iter(labels)?;
        for want in label_iter.iter() {
            let w = match want {
                Value::String(s) => s.to_lowercase(),
                _ => return err("AttributeError"),
            };
            if starts {
                if label.starts_with(&w) {
                    matched = true;
                    break;
                }
            } else if label == w || label.contains(&w) {
                matched = true;
                break;
            }
        }
        if matched {
            return Ok(Value::Array(vec![raw.clone(), Value::String(hub_unit(raw))]));
        }
    }
    Ok(Value::Null)
}

fn water_temp_sources(data: &Value) -> R<Value> {
    let obj = match as_obj(data) {
        Some(m) => m,
        None => return Ok(Value::Array(Vec::new())),
    };
    let mut out: Vec<(Value, String)> = Vec::new();
    for (k, raw) in obj.iter() {
        if k == VIRTUAL_WATER {
            continue;
        }
        let a = match as_arr(raw) {
            Some(a) if a.len() >= 2 => a,
            _ => continue,
        };
        let v = &a[0];
        let u = &a[1];
        if v.is_null() {
            continue;
        }
        let fv = match to_f64(v) {
            Ok(f) => f,
            Err(e) => {
                if e.kind == "TypeError" || e.kind == "ValueError" {
                    continue;
                }
                return Err(e);
            }
        };
        if !fv.is_finite() {
            continue;
        }
        let key_val = Value::String(k.clone());
        match norm_unit(u, &key_val) {
            Ok(nu) => {
                if nu != "\u{00b0}C" {
                    continue;
                }
            }
            Err(_) => continue,
        }
        let mut label = py_str(&key_val);
        if label.starts_with('[') {
            if let Some(i) = label.find(']') {
                let rest = py_strip(&label[i + 1..]).to_string();
                if !rest.is_empty() {
                    label = rest;
                }
            }
        }
        let mut item = Map::new();
        item.insert("key".to_string(), Value::String(k.clone()));
        item.insert("label".to_string(), Value::String(label));
        item.insert("value".to_string(), encode_f64(py::round_nd(fv, 2)));
        out.push((Value::Object(item), k.to_lowercase()));
    }
    out.sort_by(|(ia, ka), (ib, kb)| {
        let a_key = ia.get("key").and_then(|v| v.as_str()).unwrap_or("");
        let b_key = ib.get("key").and_then(|v| v.as_str()).unwrap_or("");
        let a1 = if a_key.to_lowercase().contains("t_sensor") { 0 } else { 1 };
        let b1 = if b_key.to_lowercase().contains("t_sensor") { 0 } else { 1 };
        let a2 = if a_key.to_lowercase().contains("hwinfo") { 0 } else { 1 };
        let b2 = if b_key.to_lowercase().contains("hwinfo") { 0 } else { 1 };
        a1.cmp(&b1).then(a2.cmp(&b2)).then(ka.cmp(kb))
    });
    Ok(Value::Array(out.into_iter().map(|(v, _)| v).collect()))
}

// ============================================================ state ========

fn map_aura(e: crate::aura::Error) -> Error {
    Error { kind: e.kind, msg: e.msg }
}

fn map_water(e: crate::water::Error) -> Error {
    Error { kind: e.kind, msg: e.msg }
}

fn map_fan(e: crate::fan::Error) -> Error {
    Error { kind: e.kind, msg: e.msg }
}

fn state_get(state: &Value, key: &str) -> Value {
    match as_obj(state) {
        Some(m) => m.get(key).cloned().unwrap_or(Value::Null),
        None => Value::Null,
    }
}

fn state_set(state: &mut Value, key: &str, val: Value) {
    if let Some(m) = state.as_object_mut() {
        m.insert(key.to_string(), val);
    }
}

fn state_ensure(state: &mut Value, key: &str, default: Value) {
    if let Some(m) = state.as_object_mut() {
        if !m.contains_key(key) {
            m.insert(key.to_string(), default);
        }
    }
}

fn py_len(v: &Value) -> R<usize> {
    if is_marker(v) {
        return err("TypeError");
    }
    match v {
        Value::Array(a) => Ok(a.len()),
        Value::String(s) => Ok(s.chars().count()),
        Value::Object(m) => Ok(m.len()),
        _ => err("TypeError"),
    }
}

fn py_list(v: &Value) -> R<Value> {
    if is_marker(v) {
        return err("TypeError");
    }
    match v {
        Value::Array(a) => Ok(Value::Array(a.clone())),
        Value::String(s) => Ok(Value::Array(
            s.chars().map(|c| Value::String(c.to_string())).collect(),
        )),
        Value::Object(m) => Ok(Value::Array(
            m.keys().map(|k| Value::String(k.clone())).collect(),
        )),
        _ => err("TypeError"),
    }
}

fn py_dict(v: &Value) -> R<Value> {
    if is_marker(v) {
        return err("TypeError");
    }
    match v {
        Value::Object(_) => Ok(v.clone()),
        Value::Array(a) => {
            let mut out = Map::new();
            for item in a.iter() {
                match item {
                    Value::Array(pair) if pair.len() == 2 => {
                        let key = pair_key(&pair[0])?;
                        out.insert(key, pair[1].clone());
                    }
                    Value::String(s) => {
                        let chars: Vec<char> = s.chars().collect();
                        if chars.len() == 2 {
                            out.insert(chars[0].to_string(), Value::String(chars[1].to_string()));
                        } else {
                            return err("ValueError");
                        }
                    }
                    _ => return err("ValueError"),
                }
            }
            Ok(Value::Object(out))
        }
        Value::String(s) => {
            if s.is_empty() {
                Ok(Value::Object(Map::new()))
            } else {
                err("ValueError")
            }
        }
        _ => err("TypeError"),
    }
}

fn pair_key(v: &Value) -> R<String> {
    if is_marker(v) {
        return Ok(py_float_repr(marker(v).unwrap_or(f64::NAN)));
    }
    match v {
        Value::String(s) => Ok(s.clone()),
        Value::Bool(b) => Ok(if *b { "True".to_string() } else { "False".to_string() }),
        Value::Number(n) => Ok(n.to_string()),
        Value::Null => Ok("None".to_string()),
        _ => err("TypeError"),
    }
}

fn py_dict_or_empty(v: &Value) -> R<Value> {
    if !truthy(v) {
        return Ok(Value::Object(Map::new()));
    }
    py_dict(v)
}

fn aura_fill_applied(state: &mut Value) -> R<Value> {
    if as_obj(state).is_none() {
        return err("AttributeError");
    }
    state_ensure(state, "applied", Value::Null);
    let app = match state.as_object_mut().and_then(|m| m.get_mut("applied")) {
        Some(v) => v,
        None => return err("AttributeError"),
    };
    aura_fill_cfg(app)?;
    let m = match as_obj(app) {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    Ok(m.get("mb_led").cloned().unwrap_or(Value::Null))
}

fn aura_default_cfg() -> R<Value> {
    let mut args: Vec<Value> = Vec::new();
    crate::aura::eval("default_cfg", &mut args).map_err(map_aura)
}

fn aura_fill_cfg(cfg: &mut Value) -> R<()> {
    let d = aura_default_cfg()?;
    if is_marker(cfg) || !matches!(cfg, Value::Object(_)) {
        return err("AttributeError");
    }
    {
        let cm = match cfg {
            Value::Object(m) => m,
            _ => return err("AttributeError"),
        };
        if !cm.contains_key("mb_led") {
            cm.insert("mb_led".to_string(), Value::Object(Map::new()));
        }
    }
    let cm = match cfg {
        Value::Object(m) => m,
        _ => return err("AttributeError"),
    };
    let mobj = match cm.get_mut("mb_led").and_then(as_obj_mut) {
        Some(m) => m,
        None => return err("TypeError"),
    };
    let dmap = match as_obj(&d) {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    for (k, v) in dmap.iter() {
        if !mobj.contains_key(k) {
            mobj.insert(k.clone(), v.clone());
        }
    }
    {
        let dall = match dmap.get("all").and_then(as_obj) {
            Some(m) => m,
            None => return err("AttributeError"),
        };
        let all = match mobj.get_mut("all").and_then(as_obj_mut) {
            Some(m) => m,
            None => return err("AttributeError"),
        };
        for (k, v) in dall.iter() {
            if !all.contains_key(k) {
                all.insert(k.clone(), v.clone());
            }
        }
    }
    {
        let dports = match dmap.get("ports").and_then(as_obj) {
            Some(m) => m,
            None => return err("AttributeError"),
        };
        let ports = match mobj.get_mut("ports").and_then(as_obj_mut) {
            Some(m) => m,
            None => return err("AttributeError"),
        };
        for (pid, pv) in dports.iter() {
            if !ports.contains_key(pid) {
                ports.insert(pid.clone(), pv.clone());
            }
            let pobj = match ports.get_mut(pid).and_then(as_obj_mut) {
                Some(m) => m,
                None => return err("AttributeError"),
            };
            if let Some(pvobj) = as_obj(pv) {
                for (k, v) in pvobj.iter() {
                    if !pobj.contains_key(k) {
                        pobj.insert(k.clone(), v.clone());
                    }
                }
            }
        }
    }
    {
        let dtemp = match dmap.get("temp").and_then(as_obj) {
            Some(m) => m,
            None => return err("AttributeError"),
        };
        let temp = match mobj.get_mut("temp").and_then(as_obj_mut) {
            Some(m) => m,
            None => return err("AttributeError"),
        };
        for (k, v) in dtemp.iter() {
            if !temp.contains_key(k) {
                temp.insert(k.clone(), v.clone());
            }
        }
        let src0 = match temp.get("source") {
            Some(v) if truthy(v) => py_str(v),
            _ => "cpu".to_string(),
        };
        let s = py_strip(&src0).to_lowercase();
        let norm = if ["cpu", "gpu", "water", "max"].contains(&s.as_str()) {
            s
        } else {
            "cpu".to_string()
        };
        temp.insert("source".to_string(), Value::String(norm));
        let af = temp.get("alarm_flash").cloned().unwrap_or(Value::Bool(true));
        temp.insert("alarm_flash".to_string(), Value::Bool(truthy(&af)));
    }
    let sel = mobj.get("sel").cloned().unwrap_or(Value::Null);
    let valid = match &sel {
        Value::String(s) => matches!(s.as_str(), "g1" | "g2" | "g3" | "g4"),
        Value::Array(_) | Value::Object(_) => {
            if is_marker(&sel) {
                false
            } else {
                return err("TypeError");
            }
        }
        _ => false,
    };
    if !valid {
        mobj.insert("sel".to_string(), Value::String("g1".to_string()));
    }
    Ok(())
}

fn fan_fill_applied(state: &mut Value) -> R<Value> {
    if as_obj(state).is_none() {
        return err("AttributeError");
    }
    state_ensure(state, "applied", Value::Null);
    let app = match state.as_object_mut().and_then(|m| m.get_mut("applied")) {
        Some(v) => v,
        None => return err("AttributeError"),
    };
    crate::fan::fill_cfg(app, &Value::from(7i64)).map_err(map_fan)
}

fn water_fill_applied(state: &mut Value) -> R<Value> {
    if as_obj(state).is_none() {
        return err("AttributeError");
    }
    state_ensure(state, "applied", Value::Null);
    let app = match state.as_object_mut().and_then(|m| m.get_mut("applied")) {
        Some(v) => v,
        None => return err("AttributeError"),
    };
    crate::water::fill_cfg(app).map_err(map_water)
}

fn append_log(state: &mut Value, msg: &str) -> R<()> {
    let m = match as_obj(state) {
        Some(_) => state.as_object_mut(),
        None => return err("AttributeError"),
    };
    let m = match m {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    if !m.contains_key("logs") {
        m.insert("logs".to_string(), Value::Array(Vec::new()));
    }
    match m.get_mut("logs") {
        Some(Value::Array(a)) => {
            a.push(Value::String(msg.to_string()));
            Ok(())
        }
        _ => err("AttributeError"),
    }
}

fn temps_fresh(now: &Value, temp_ts: &Value) -> R<bool> {
    let d = num_sub(now, temp_ts)?;
    match num_of(&d) {
        Some(n) => Ok(num_f64(n) < TEMP_CACHE_TTL),
        None => err("TypeError"),
    }
}

fn set_temps(state: &mut Value, cpu: Option<&Value>, ram: Option<&Value>, now: &Value) -> R<()> {
    let mut touched = false;
    if let Some(c) = cpu {
        if !c.is_null() {
            let f = to_f64(c)?;
            state_set(state, "cpu_temp", encode_f64(f));
            touched = true;
        }
    }
    if let Some(r) = ram {
        if !r.is_null() {
            let f = to_f64(r)?;
            state_set(state, "ram_temp", encode_f64(f));
            touched = true;
        }
    }
    if touched {
        state_set(state, "temp_ts", now.clone());
    }
    Ok(())
}

fn read_sensor_float(state: &Value, key: &str) -> Option<f64> {
    let data = state_get(state, "hub_data");
    let obj = as_obj(&data)?;
    let val = obj.get(key)?;
    if val.is_null() {
        return None;
    }
    let first = index_py(val, 0).ok()?;
    to_f64(&first).ok()
}

fn read_cpu_temp(state: &mut Value, now: &Value) -> R<Option<f64>> {
    if let Some(v) = read_sensor_float(state, VIRTUAL_CPU) {
        let vv = encode_f64(v);
        set_temps(state, Some(&vv), None, now)?;
        return Ok(Some(v));
    }
    let ct = state_get(state, "cpu_temp");
    if !ct.is_null() {
        let ts = state_get(state, "temp_ts");
        if temps_fresh(now, &ts)? {
            return Ok(Some(to_f64(&ct)?));
        }
    }
    Ok(None)
}

fn deque_from(v: &Value) -> R<Vec<Value>> {
    if !truthy(v) {
        return Ok(Vec::new());
    }
    if is_marker(v) {
        return err("TypeError");
    }
    match v {
        Value::Array(a) => Ok(a.clone()),
        Value::String(s) => Ok(s.chars().map(|c| Value::String(c.to_string())).collect()),
        Value::Object(m) => Ok(m.keys().map(|k| Value::String(k.clone())).collect()),
        _ => err("TypeError"),
    }
}

fn led_water_temp(state: &Value, now: &Value) -> R<Value> {
    if as_obj(state).is_none() {
        return err("AttributeError");
    }
    let hist = deque_from(&state_get(state, "water_hist"))?;
    let last = match hist.last() {
        Some(v) if !v.is_null() => v.clone(),
        _ => return Ok(Value::Null),
    };
    let step = || -> R<Option<f64>> {
        let a = index_py(&last, 0)?;
        let ts = to_f64(&a)?;
        let b = index_py(&last, 1)?;
        let val = to_f64(&b)?;
        let _ = ts;
        Ok(Some(val))
    };
    let val = match step() {
        Ok(v) => v,
        Err(_) => return Ok(Value::Null),
    };
    let val = match val {
        Some(v) => v,
        None => return Ok(Value::Null),
    };
    let a = match index_py(&last, 0) {
        Ok(v) => v,
        Err(_) => return Ok(Value::Null),
    };
    let ts = match to_f64(&a) {
        Ok(v) => v,
        Err(_) => return Ok(Value::Null),
    };
    if !val.is_finite() {
        return Ok(Value::Null);
    }
    let nowf = match num_of(now) {
        Some(n) => num_f64(n),
        None => return Ok(Value::Null),
    };
    if nowf - ts > 10.0 {
        return Ok(Value::Null);
    }
    Ok(encode_f64(val))
}

fn absorb_clock(state: &mut Value, data: &Value, now: &Value) -> R<Value> {
    if as_obj(state).is_none() {
        return err("AttributeError");
    }
    let _ = (|| -> R<()> {
        let d = match as_obj(data) {
            Some(m) => m,
            None => return Ok(()),
        };
        let mut v: Option<Value> = None;
        for k in ["[Tự đọc] CPU / Clock", "CPU / Clock", "[Cơ bản] CPU / Clock"] {
            if let Some(raw) = d.get(k) {
                v = Some(index_py(raw, 0)?);
                break;
            }
        }
        if matches!(&v, None) || matches!(&v, Some(Value::Null)) {
            for (k, val) in d.iter() {
                if k.starts_with("[HWiNFO]") && k.contains("Core Clocks (avg)") {
                    v = Some(index_py(val, 0)?);
                    break;
                }
            }
        }
        if let Some(val) = &v {
            if !val.is_null() {
                let f = to_f64(val)?;
                if f > 100.0 {
                    state_set(state, "cpu_clock", encode_f64(f));
                    state_set(state, "cpu_clock_ts", now.clone());
                }
            }
        }
        Ok(())
    })();
    state_ensure(state, "cpu_clock", Value::Null);
    state_ensure(state, "cpu_clock_ts", Value::Null);
    Ok(Value::Null)
}

fn absorb_power(state: &mut Value, data: &Value, now: &Value) -> R<Value> {
    if as_obj(state).is_none() {
        return err("AttributeError");
    }
    let _ = (|| -> R<()> {
        let d = match as_obj(data) {
            Some(m) => m,
            None => return Ok(()),
        };
        let mut clean = Map::new();
        for (k, raw) in d.iter() {
            let (prefix, sensor, label) = hub_parts(&Value::String(k.clone()));
            let cond = sensor.contains("gpu")
                || label.contains("gpu")
                || prefix.to_lowercase().contains("d5")
                || sensor.contains("d5")
                || label.contains("bơm")
                || label.contains("pump")
                || ["core ", "soc", "ppt", "limit", "accumulated"]
                    .iter()
                    .any(|x| label.contains(x));
            if cond {
                continue;
            }
            clean.insert(k.clone(), raw.clone());
        }
        let labels = Value::Array(
            [
                "package power",
                "cpu package power",
                "mức tiêu thụ toàn bộ nguồn của cpu",
                "cpu power",
            ]
            .iter()
            .map(|s| Value::String((*s).to_string()))
            .collect(),
        );
        let sensors = Value::Array(vec![Value::String("cpu".to_string())]);
        let found = find_hub(
            &Value::Object(clean),
            &labels,
            &sensors,
            &Value::Null,
            false,
        )?;
        let v = if truthy(&found) {
            hub_num(&index_py(&found, 0)?)
        } else {
            Value::Null
        };
        if v.is_null() {
            return Ok(());
        }
        let f = to_f64(&v)?;
        if !f.is_finite() || f <= 0.0 || f > 1000.0 {
            return Ok(());
        }
        state_set(state, "cpu_power", encode_f64(f));
        state_set(state, "cpu_power_ts", now.clone());
        Ok(())
    })();
    state_ensure(state, "cpu_power", Value::Null);
    state_ensure(state, "cpu_power_ts", Value::Null);
    Ok(Value::Null)
}

fn read_led_temp(state: &mut Value, source_arg: &Value, now: &Value) -> R<Value> {
    if as_obj(state).is_none() {
        return err("AttributeError");
    }
    let mut source = source_arg.clone();
    if source.is_null() {
        let r: R<Value> = (|| {
            let m = aura_fill_applied(state)?;
            let appm = match as_obj(&m) {
                Some(m) => m,
                None => return err("AttributeError"),
            };
            let temp = appm.get("temp").cloned().unwrap_or(Value::Null);
            let src = if truthy(&temp) {
                let tm = match as_obj(&temp) {
                    Some(m) => m,
                    None => return err("AttributeError"),
                };
                tm.get("source").cloned().unwrap_or(Value::Null)
            } else {
                Value::Null
            };
            Ok(if truthy(&src) { src } else { Value::String("cpu".to_string()) })
        })();
        source = match r {
            Ok(v) => v,
            Err(_) => Value::String("cpu".to_string()),
        };
    }
    let s0 = if truthy(&source) { py_str(&source) } else { "cpu".to_string() };
    let src = py_strip(&s0).to_lowercase();
    let out: R<Value> = (|| {
        if src == "water" {
            return led_water_temp(state, now);
        }
        if src == "gpu" {
            let gsv = state_get(state, "gpu_sample");
            let gs = py_dict_or_empty(&gsv)?;
            let gm = match as_obj(&gs) {
                Some(m) => m,
                None => return Ok(Value::Null),
            };
            let t = gm.get("temp").cloned().unwrap_or(Value::Null);
            if t.is_null() {
                return Ok(Value::Null);
            }
            return Ok(encode_f64(to_f64(&t)?));
        }
        if src == "max" {
            let mut vals: Vec<f64> = Vec::new();
            if let Ok(Some(c)) = read_cpu_temp(state, now) {
                vals.push(c);
            }
            let gsv = state_get(state, "gpu_sample");
            let gs = py_dict_or_empty(&gsv)?;
            let gm = match as_obj(&gs) {
                Some(m) => m,
                None => return Ok(Value::Null),
            };
            let g = gm.get("temp").cloned().unwrap_or(Value::Null);
            if !g.is_null() {
                vals.push(to_f64(&g)?);
            }
            if vals.is_empty() {
                return Ok(Value::Null);
            }
            let mut best = vals[0];
            for x in vals.iter().skip(1) {
                if *x > best {
                    best = *x;
                }
            }
            return Ok(encode_f64(best));
        }
        match read_cpu_temp(state, now)? {
            Some(f) => Ok(encode_f64(f)),
            None => Ok(Value::Null),
        }
    })();
    let _ = out;
    // ghi lai state (wrapper luon ghi 5 khoa)
    state_ensure(state, "water_hist", Value::Array(Vec::new()));
    state_ensure(state, "cpu_temp", Value::Null);
    state_ensure(state, "ram_temp", Value::Null);
    state_ensure(state, "temp_ts", Value::Null);
    state_ensure(state, "applied", Value::Null);
    out
}

fn alarm_type(v: &Value) -> Value {
    match as_obj(v) {
        Some(m) => m.get("type").cloned().unwrap_or(Value::Null),
        None => Value::Null,
    }
}

fn update_water_core(state: &mut Value, hub_arg: Option<&Value>, now: &Value) -> Value {
    let res: R<()> = (|| {
        let hub_data: Value = match hub_arg {
            Some(v) => v.clone(),
            None => {
                let h = state_get(state, "hub_data");
                if truthy(&h) { h } else { Value::Object(Map::new()) }
            }
        };
        let mut raw: Value = Value::Null;
        if let Some(m) = as_obj(&hub_data) {
            if let Some(x) = m.get(VIRTUAL_WATER) {
                raw = x.clone();
            }
        }
        if let Some(a) = as_arr(&raw) {
            let a = a.clone();
            raw = if a.is_empty() { Value::Null } else { a[0].clone() };
        }
        if raw.is_null() {
            if let Some(m) = as_obj(&hub_data) {
                let w = water_fill_applied(state)?;
                let wm = match as_obj(&w) {
                    Some(m) => m,
                    None => return err("AttributeError"),
                };
                let srcv = wm.get("source").cloned().unwrap_or(Value::Null);
                let src = Value::String(if truthy(&srcv) { py_str(&srcv) } else { "auto".to_string() });
                let wkey = match find_water_key(&hub_data, &src) {
                    Ok(k) => k,
                    Err(_) => Value::Null,
                };
                if truthy(&wkey) {
                    if let Value::String(key) = &wkey {
                        if let Some(x) = m.get(key) {
                            raw = x.clone();
                            if let Some(a) = as_arr(&raw) {
                                let a = a.clone();
                                raw = if a.is_empty() { Value::Null } else { a[0].clone() };
                            }
                        }
                    }
                }
            }
        }
        let mut v: Option<f64> = None;
        if !raw.is_null() {
            match to_f64(&raw) {
                Ok(f) => v = Some(f),
                Err(e) => {
                    if e.kind != "TypeError" && e.kind != "ValueError" {
                        return Err(e);
                    }
                }
            }
        }
        let snap = state_get(state, "leak_snap");
        let w = water_fill_applied(state)?;
        let snap_obj = match as_obj(&snap) {
            Some(m) => m,
            None => return err("AttributeError"),
        };
        let pressure = snap_obj.get("pressure_mbar").cloned().unwrap_or(Value::Null);
        let temp_val = match v {
            Some(f) => encode_f64(f),
            None => Value::Null,
        };
        let alarm = crate::water::evaluate_alarm(&temp_val, &pressure, &w).map_err(map_water)?;
        // hist update
        if !matches!(as_arr(&state_get(state, "water_hist")), Some(_)) {
            return err("TypeError");
        }
        if let Some(fv) = v {
            if fv.is_finite() {
                let hist = state_get(state, "water_hist");
                let arr = match as_arr(&hist) {
                    Some(a) => a,
                    None => return err("TypeError"),
                };
                let last = arr.last().cloned();
                let cond = match last {
                    None => true,
                    Some(l) => {
                        if l.is_null() {
                            true
                        } else {
                            let ts = to_f64(&index_py(&l, 0)?)?;
                            let d = num_sub(now, &encode_f64(ts))?;
                            let df = match num_of(&d) {
                                Some(n) => num_f64(n),
                                None => return err("TypeError"),
                            };
                            df >= 1.0
                        }
                    }
                };
                if cond {
                    let entry = Value::Array(vec![
                        round_nd_value(now, 3)?,
                        round_nd_value(&encode_f64(fv), 2)?,
                    ]);
                    if let Some(m) = state.as_object_mut() {
                        if let Some(Value::Array(a)) = m.get_mut("water_hist") {
                            a.push(entry);
                        }
                    }
                }
            }
        }
        loop {
            let hist = state_get(state, "water_hist");
            let arr = match as_arr(&hist) {
                Some(a) if !a.is_empty() => a,
                Some(_) => break,
                None => return err("TypeError"),
            };
            let first = arr[0].clone();
            let ts = to_f64(&index_py(&first, 0)?)?;
            let d = num_sub(now, &encode_f64(ts))?;
            let df = match num_of(&d) {
                Some(n) => num_f64(n),
                None => return err("TypeError"),
            };
            if df > 600.0 {
                if let Some(m) = state.as_object_mut() {
                    if let Some(Value::Array(a)) = m.get_mut("water_hist") {
                        if !a.is_empty() {
                            a.remove(0);
                        }
                    }
                }
            } else {
                break;
            }
        }
        let prev = state_get(state, "water_alarm");
        let prev_type = alarm_type(&prev);
        let new_type = alarm_type(&alarm);
        state_set(state, "water_alarm", alarm.clone());
        if !py_eq(&new_type, &prev_type) {
            if truthy(&alarm) {
                let msg = match as_obj(&alarm).and_then(|m| m.get("message")) {
                    Some(x) if truthy(x) => py_str(x),
                    _ => format!("Cảnh báo nước làm mát ({}).", py_str(&new_type)),
                };
                append_log(state, &msg)?;
            } else if truthy(&prev_type) {
                append_log(state, "Nước làm mát: đã hết cảnh báo.")?;
            }
        }
        Ok(())
    })();
    let _ = res;
    state_get(state, "water_alarm")
}

fn update_water_eval(state: &mut Value, hub_arg: &Value, now: &Value) -> R<Value> {
    if as_obj(state).is_none() {
        return err("AttributeError");
    }
    let hub_opt: Option<&Value> = if hub_arg.is_null() { None } else { Some(hub_arg) };
    let out = update_water_core(state, hub_opt, now);
    state_ensure(state, "applied", Value::Null);
    state_ensure(state, "water_hist", Value::Array(Vec::new()));
    state_ensure(state, "water_alarm", Value::Null);
    Ok(out)
}

fn read_fan_temps(state: &mut Value, now: &Value) -> R<Value> {
    if as_obj(state).is_none() {
        return err("AttributeError");
    }
    let data_val = state_get(state, "hub_data");
    let mut out = Map::new();
    let _ = (|| -> R<()> {
        for (key, name, conv) in [
            (VIRTUAL_CPU, "cpu", true),
            (VIRTUAL_RAM, "ram", true),
        ] {
            if py_contains(&data_val, &Value::String(key.to_string()))? {
                let raw = index_key(&data_val, key)?;
                let first = index_py(&raw, 0)?;
                out.insert(name.to_string(), encode_f64(to_f64(&first)?));
                let _ = conv;
            }
        }
        if py_contains(&data_val, &Value::String(VIRTUAL_WATER.to_string()))? {
            let raw = index_key(&data_val, VIRTUAL_WATER)?;
            let first = index_py(&raw, 0)?;
            if !first.is_null() {
                out.insert("water".to_string(), encode_f64(to_f64(&first)?));
            }
        }
        let cpu = out.get("cpu").cloned();
        let ram = out.get("ram").cloned();
        set_temps(state, cpu.as_ref(), ram.as_ref(), now)?;
        Ok(())
    })();
    if truthy(&data_val) {
        let _ = update_water_core(state, Some(&data_val), now);
    }
    let fresh = temps_fresh(now, &state_get(state, "temp_ts"))?;
    if !out.contains_key("cpu") {
        let ct = state_get(state, "cpu_temp");
        if !ct.is_null() && fresh {
            out.insert("cpu".to_string(), encode_f64(to_f64(&ct)?));
        }
    }
    if !out.contains_key("ram") {
        let rt = state_get(state, "ram_temp");
        if !rt.is_null() && fresh {
            out.insert("ram".to_string(), encode_f64(to_f64(&rt)?));
        }
    }
    let gsv = state_get(state, "gpu_sample");
    if truthy(&gsv) {
        let gsm = match as_obj(&gsv) {
            Some(m) => m,
            None => return err("AttributeError"),
        };
        let t = gsm.get("temp").cloned().unwrap_or(Value::Null);
        if !t.is_null() {
            out.insert("gpu".to_string(), encode_f64(to_f64(&t)?));
        }
    }
    let ssd = state_get(state, "ssd");
    if !ssd.is_null() {
        let _ = (|| -> R<()> {
            let sm = match as_obj(&ssd) {
                Some(m) => m,
                None => return err("AttributeError"),
            };
            let storage_ts = sm.get("storage_ts").cloned().unwrap_or(Value::Null);
            let storage = sm.get("storage").cloned().unwrap_or(Value::Null);
            if truthy(&storage_ts) {
                let d = num_sub(now, &storage_ts)?;
                let df = match num_of(&d) {
                    Some(n) => num_f64(n),
                    None => return err("TypeError"),
                };
                if df < 20.0 {
                    let items = collect_iter(&storage)?;
                    let mut vals: Vec<Value> = Vec::new();
                    for dv in items.iter() {
                        let dm = match as_obj(dv) {
                            Some(m) => m,
                            None => return err("AttributeError"),
                        };
                        let t = dm.get("temp").cloned().unwrap_or(Value::Null);
                        if !t.is_null() {
                            vals.push(t);
                        }
                    }
                    if !vals.is_empty() {
                        let mut best = 0usize;
                        for j in 1..vals.len() {
                            if py_gt(&vals[j], &vals[best])? {
                                best = j;
                            }
                        }
                        out.insert("ssd".to_string(), vals[best].clone());
                    }
                }
            }
            Ok(())
        })();
    }
    state_ensure(state, "water_hist", Value::Array(Vec::new()));
    state_ensure(state, "water_alarm", Value::Null);
    state_ensure(state, "cpu_temp", Value::Null);
    state_ensure(state, "ram_temp", Value::Null);
    state_ensure(state, "temp_ts", Value::Null);
    state_ensure(state, "applied", Value::Null);
    Ok(Value::Object(out))
}

fn index_key(v: &Value, key: &str) -> R<Value> {
    if is_marker(v) {
        return err("TypeError");
    }
    match v {
        Value::Object(m) => match m.get(key) {
            Some(x) => Ok(x.clone()),
            None => err("KeyError"),
        },
        _ => err("TypeError"),
    }
}

fn water_tel(state: &Value, now: &Value) -> R<Value> {
    if as_obj(state).is_none() {
        return err("AttributeError");
    }
    let hist = deque_from(&state_get(state, "water_hist"))?;
    let alarm = state_get(state, "water_alarm");
    let mut temp = Value::Null;
    if let Some(last) = hist.last() {
        if !last.is_null() {
            let a = index_py(last, 0)?;
            let ts = to_f64(&a)?;
            let nown = match num_of(now) {
                Some(n) => num_f64(n),
                None => return err("TypeError"),
            };
            if nown - ts <= 10.0 {
                temp = index_py(last, 1)?;
            }
        }
    }
    let snap = state_get(state, "leak_snap");
    let snap_obj = match as_obj(&snap) {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    let connected = truthy(snap_obj.get("connected").unwrap_or(&Value::Null));
    let pressure = if connected {
        snap_obj.get("pressure_mbar").cloned().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let alarm_out = alarm_type(&alarm);
    let mut out = Map::new();
    out.insert("temp".to_string(), temp);
    out.insert("pressure_mbar".to_string(), pressure);
    out.insert("leak_connected".to_string(), Value::Bool(connected));
    out.insert("alarm".to_string(), alarm_out);
    Ok(Value::Object(out))
}

fn gpu_default() -> Value {
    let mut m = Map::new();
    m.insert("lcd_mode".to_string(), Value::from(0));
    m.insert("image".to_string(), Value::String(String::new()));
    m.insert("fit".to_string(), Value::String("cover".to_string()));
    m.insert("text".to_string(), Value::String("ROG|5090".to_string()));
    m.insert("text_size".to_string(), Value::from(40));
    m.insert("rainbow".to_string(), Value::Bool(true));
    m.insert("gif".to_string(), Value::String(String::new()));
    m.insert("gif_max_frames".to_string(), Value::from(120));
    m.insert("dash_mask".to_string(), Value::from(129));
    m.insert("dash_interval".to_string(), Value::from(3));
    m.insert("feed".to_string(), Value::Bool(true));
    m.insert(
        "carousel".to_string(),
        Value::Array(vec![Value::from(0), Value::from(3), Value::from(5)]),
    );
    m.insert("carousel_interval".to_string(), Value::from(5));
    m.insert("rgb_mode".to_string(), Value::String("Static".to_string()));
    m.insert(
        "rgb_colors".to_string(),
        Value::Array(vec![
            Value::String("#ff4000".to_string()),
            Value::String("#00a0ff".to_string()),
            Value::String("#ffffff".to_string()),
        ]),
    );
    m.insert("rgb_speed".to_string(), Value::from(3));
    m.insert("rgb_brightness".to_string(), Value::from(10));
    Value::Object(m)
}

fn default_zone_map() -> Value {
    Value::Array(
        vec![1, 2, 0, 3, 5]
            .into_iter()
            .map(|x| Value::Array(vec![Value::from(x)]))
            .collect(),
    )
}

fn ensure_gpu_cfg_applied(state: &mut Value) -> R<Value> {
    if as_obj(state).is_none() {
        return err("AttributeError");
    }
    state_ensure(state, "applied", Value::Null);
    let app = match state.as_object_mut().and_then(|m| m.get_mut("applied")) {
        Some(v) => v,
        None => return err("AttributeError"),
    };
    if is_marker(app) || !matches!(app, Value::Object(_)) {
        return err("AttributeError");
    }
    let appm = match app {
        Value::Object(m) => m,
        _ => return err("AttributeError"),
    };
    if !appm.contains_key("gpu") {
        appm.insert("gpu".to_string(), Value::Object(Map::new()));
    }
    let gc = match appm.get_mut("gpu") {
        Some(v) => v,
        None => return err("AttributeError"),
    };
    if is_marker(gc) || !matches!(gc, Value::Object(_)) {
        return err("AttributeError");
    }
    let gcm = match gc {
        Value::Object(m) => m,
        _ => return err("AttributeError"),
    };
    let d = gpu_default();
    if let Some(dm) = as_obj(&d) {
        for (k, v) in dm.iter() {
            if !gcm.contains_key(k) {
                gcm.insert(k.clone(), v.clone());
            }
        }
    }
    if !gcm.contains_key("temp_led") {
        gcm.insert("temp_led".to_string(), Value::Object(Map::new()));
    }
    {
        let tc = match gcm.get_mut("temp_led").and_then(as_obj_mut) {
            Some(m) => m,
            None => return err("AttributeError"),
        };
        let tld = crate::water::TEMP_LED_DEFAULT;
        for (k, v) in [
            ("source", Value::String(tld.source.to_string())),
            ("t_low", encode_f64(tld.t_low)),
            ("t_high", encode_f64(tld.t_high)),
            ("interval", encode_f64(tld.interval)),
            ("smooth", encode_f64(tld.smooth)),
        ] {
            if !tc.contains_key(k) {
                tc.insert(k.to_string(), v);
            }
        }
    }
    let rgb_mode = gcm.get("rgb_mode").cloned().unwrap_or(Value::Null);
    let rgb_colors = gcm.get("rgb_colors").cloned().unwrap_or(Value::Null);
    let rgb_speed = gcm.get("rgb_speed").cloned().unwrap_or(Value::Null);
    let rgb_brightness = gcm.get("rgb_brightness").cloned().unwrap_or(Value::Null);
    let nz = 5usize;
    let need_new = match gcm.get("rgb_zones") {
        None => true,
        Some(v) => py_len(v)? != nz,
    };
    if need_new {
        let mut zones = Vec::new();
        for _ in 0..nz {
            let mut z = Map::new();
            z.insert("mode".to_string(), rgb_mode.clone());
            z.insert("colors".to_string(), py_list(&rgb_colors)?);
            z.insert("speed".to_string(), rgb_speed.clone());
            z.insert("brightness".to_string(), rgb_brightness.clone());
            z.insert("off".to_string(), Value::Bool(false));
            zones.push(Value::Object(z));
        }
        gcm.insert("rgb_zones".to_string(), Value::Array(zones));
    } else {
        let mut zones_val = gcm.get("rgb_zones").cloned().unwrap_or(Value::Null);
        let items = collect_iter(&zones_val)?;
        let mut new_items = Vec::new();
        for mut z in items.into_iter() {
            let zm = match as_obj_mut(&mut z) {
                Some(m) => m,
                None => return err("AttributeError"),
            };
            for (k, v) in [
                ("mode", rgb_mode.clone()),
                ("colors", py_list(&rgb_colors)?),
                ("speed", rgb_speed.clone()),
                ("brightness", rgb_brightness.clone()),
                ("off", Value::Bool(false)),
            ] {
                if !zm.contains_key(k) {
                    zm.insert(k.to_string(), v);
                }
            }
            new_items.push(z);
        }
        zones_val = Value::Array(new_items);
        gcm.insert("rgb_zones".to_string(), zones_val);
    }
    if !gcm.contains_key("rgb_sync") {
        gcm.insert("rgb_sync".to_string(), Value::Bool(true));
    }
    if !gcm.contains_key("rgb_zone_map") {
        gcm.insert("rgb_zone_map".to_string(), default_zone_map());
    }
    let map_len = match gcm.get("rgb_zone_map") {
        Some(v) => py_len(v)?,
        None => nz,
    };
    if map_len != nz {
        gcm.insert("rgb_zone_map".to_string(), default_zone_map());
    }
    Ok(Value::Object(gcm.clone()))
}

fn no_turzx_info() -> Value {
    let mut m = Map::new();
    m.insert("connected".to_string(), Value::Bool(false));
    m.insert("error".to_string(), Value::String("no turzx".to_string()));
    m.insert("mode".to_string(), Value::String(String::new()));
    Value::Object(m)
}

fn connection_status_core(state: &mut Value, ti: &Value) -> R<Value> {
    if as_obj(state).is_none() {
        return err("AttributeError");
    }
    let _ = aura_fill_applied(state)?;
    let gc_cfg = ensure_gpu_cfg_applied(state)?;
    let cfg = state_get(state, "cfg");
    let cfgm = match as_obj(&cfg) {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    let mode_val = cfgm.get("mode").cloned().unwrap_or(Value::from(4));
    let mb_mode = py_int(&mode_val)?;
    let mb_mode_short = if (0..=4).contains(&mb_mode) {
        [
            "Tắt màn",
            "Hình nền",
            "Ảnh của bạn",
            "Animation",
            "Thông số trực tiếp",
        ][mb_mode as usize]
            .to_string()
    } else {
        "Thông số".to_string()
    };
    let br_val = cfgm.get("brightness").cloned().unwrap_or(Value::from(80));
    let mb_br = py_int(&br_val)?;
    let app = state_get(state, "applied");
    let appm = match as_obj(&app) {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    let m = match appm.get("mb_led").and_then(as_obj) {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    let sync = truthy(m.get("sync").unwrap_or(&Value::Null));
    let (led_on, led_sub) = {
        let ports = match m.get("ports").and_then(as_obj) {
            Some(p) => p,
            None => return err("AttributeError"),
        };
        let sync_true = sync;
        let mut count = 0i64;
        for p in ports.values() {
            let pm = match as_obj(p) {
                Some(pm) => pm,
                None => return err("AttributeError"),
            };
            let off = truthy(pm.get("off").unwrap_or(&Value::Null));
            if sync_true {
                if !off {
                    count += 1;
                }
            } else {
                let plug = pm.get("plug").cloned().unwrap_or(Value::Null);
                if !py_eq(&plug, &Value::String("none".to_string())) && !off {
                    count += 1;
                }
            }
        }
        if sync_true {
            let all = match m.get("all").and_then(as_obj) {
                Some(a) => a,
                None => return err("AttributeError"),
            };
            let mode = all.get("mode").cloned().unwrap_or(Value::String("Static".to_string()));
            (count, format!("Đồng bộ · {}", py_str(&mode)))
        } else {
            let sub = if count > 0 {
                format!("{} cổng bật", count)
            } else {
                "Đang tắt".to_string()
            };
            (count, sub)
        }
    };
    let _ = led_on;
    let fc = fan_fill_applied(state)?;
    let fcm = match as_obj(&fc) {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    let fan_snap = state_get(state, "fan_snap");
    let snap_items = collect_iter(&fan_snap)?;
    let mut rpms: Vec<i128> = Vec::new();
    for s in snap_items.iter() {
        let sm = match as_obj(s) {
            Some(m) => m,
            None => return err("AttributeError"),
        };
        let rpmv = sm.get("rpm").cloned().unwrap_or(Value::from(0));
        if py_gt(&rpmv, &Value::from(50))? {
            rpms.push(round_int(&rpmv)?);
        }
    }
    let fan_rpm_str = if rpms.is_empty() {
        "-- RPM".to_string()
    } else {
        format!("{} RPM", rpms[0])
    };
    let preset_val = fcm.get("preset").cloned().unwrap_or(Value::String(String::new()));
    let active = truthy(&crate::fan::active_controlled(&fc).map_err(map_fan)?);
    let default_preset = if active { "Tùy chỉnh" } else { "BIOS" };
    let preset_map = [
        ("bios", "BIOS"),
        ("quiet", "Im lặng"),
        ("balanced", "Cân bằng"),
        ("perf", "Hiệu năng"),
    ];
    let fan_preset = match &preset_val {
        Value::String(s) => preset_map
            .iter()
            .find(|(k, _)| *k == s.as_str())
            .map(|(_, v)| (*v).to_string())
            .unwrap_or_else(|| default_preset.to_string()),
        Value::Array(_) | Value::Object(_) => {
            if is_marker(&preset_val) {
                default_preset.to_string()
            } else {
                return err("TypeError");
            }
        }
        _ => default_preset.to_string(),
    };
    let gc = match as_obj(&gc_cfg) {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    let vm_val = gc.get("lcd_mode").cloned().unwrap_or(Value::from(0));
    let vm = py_int(&vm_val)?;
    let vga_mode_names = [
        "Faith 1",
        "Faith 2",
        "Faith 3",
        "Ảnh tĩnh",
        "Chữ",
        "GIF",
        "Chibi",
        "Carousel",
    ];
    let vga_mode_name = if (0..8).contains(&vm) {
        vga_mode_names[vm as usize]
    } else {
        "Faith 1"
    };
    let gpu_feed_running = truthy(&state_get(state, "gpu_feed_running"));
    let _vga_lcd_sub = format!(
        "{} · {}",
        vga_mode_name,
        if gpu_feed_running { "Đẩy thông số" } else { "Sẵn sàng" }
    );
    let rgb_sync = truthy(gc.get("rgb_sync").unwrap_or(&Value::Bool(true)));
    if rgb_sync {
        let rgb_mode = gc
            .get("rgb_mode")
            .cloned()
            .unwrap_or(Value::String("Static".to_string()));
        let _vga_led_sub = format!("Đồng bộ · {}", py_str(&rgb_mode));
    } else {
        let zones = gc.get("rgb_zones").cloned().unwrap_or(Value::Array(Vec::new()));
        let zitems = collect_iter(&zones)?;
        let mut on_z = 0i64;
        for z in zitems.iter() {
            let zm = match as_obj(z) {
                Some(m) => m,
                None => return err("AttributeError"),
            };
            if !truthy(zm.get("off").unwrap_or(&Value::Null)) {
                on_z += 1;
            }
        }
        let _vga_led_sub = format!("{}/5 vùng bật · Từng vùng", on_z);
    }
    let gsv = state_get(state, "gpu_sample");
    let gs_map = if truthy(&gsv) {
        match as_obj(&gsv) {
            Some(m) => Some(m.clone()),
            None => return err("AttributeError"),
        }
    } else {
        None
    };
    let gs_get = |key: &str| -> Result<Value, Error> {
        match &gs_map {
            Some(m) => Ok(m.get(key).cloned().unwrap_or(Value::Null)),
            None => Ok(Value::Null),
        }
    };
    let g_t = {
        let t = gs_get("temp")?;
        if t.is_null() {
            "--°C".to_string()
        } else {
            format!("{}°C", round_int(&t)?)
        }
    };
    let g_c = {
        let t = gs_get("clk")?;
        if t.is_null() {
            "-- MHz".to_string()
        } else {
            format!("{} MHz", round_int(&t)?)
        }
    };
    let g_w = {
        let t = gs_get("pw")?;
        if t.is_null() {
            "-- W".to_string()
        } else {
            format!("{} W", round_int(&t)?)
        }
    };
    let ti_obj = match as_obj(ti) {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    let mode_raw = ti_obj.get("mode").cloned().unwrap_or(Value::Null);
    let key_val = if truthy(&mode_raw) { mode_raw } else { Value::String(String::new()) };
    let t_mode = match &key_val {
        Value::String(s) => match s.as_str() {
            "stream" => "stream video",
            "frames" => "frames",
            _ => "",
        },
        Value::Array(_) | Value::Object(_) => {
            if is_marker(&key_val) {
                ""
            } else {
                return err("TypeError");
            }
        }
        _ => "",
    };
    let connected_t = truthy(ti_obj.get("connected").unwrap_or(&Value::Null));
    let t_sub: Value = if connected_t {
        let s = if t_mode.is_empty() {
            "Đang chạy".to_string()
        } else {
            format!("Đang chạy · {}", t_mode)
        };
        Value::String(s)
    } else {
        let errv = ti_obj.get("error").cloned().unwrap_or(Value::Null);
        if truthy(&errv) {
            errv
        } else {
            Value::String("Chưa kết nối".to_string())
        }
    };
    let t_sub_str: String = py_str(&t_sub).chars().take(120).collect();
    let lcd_open = truthy(&state_get(state, "lcd_open"));
    let aura_open = truthy(&state_get(state, "aura_open"));
    let fan_open = truthy(&state_get(state, "fan_open"));
    let mut out = Map::new();
    {
        let mut mm = Map::new();
        mm.insert("ok".to_string(), Value::Bool(lcd_open));
        mm.insert("sub".to_string(), Value::String(format!("{} · {}%", mb_mode_short, mb_br)));
        out.insert("mb_lcd".to_string(), Value::Object(mm));
    }
    {
        let mut mm = Map::new();
        mm.insert("ok".to_string(), Value::Bool(aura_open));
        mm.insert("sub".to_string(), Value::String(led_sub));
        out.insert("mb_led".to_string(), Value::Object(mm));
    }
    {
        let mut mm = Map::new();
        mm.insert("ok".to_string(), Value::Bool(fan_open));
        mm.insert(
            "sub".to_string(),
            Value::String(format!("{} · {}", fan_rpm_str, fan_preset)),
        );
        out.insert("mb_fan".to_string(), Value::Object(mm));
    }
    {
        let mut mm = Map::new();
        mm.insert("ok".to_string(), Value::Bool(false));
        mm.insert(
            "sub".to_string(),
            Value::String("Đã bỏ (dùng màn TURZX 5.2\")".to_string()),
        );
        out.insert("vga_lcd".to_string(), Value::Object(mm));
    }
    {
        let mut mm = Map::new();
        mm.insert("ok".to_string(), Value::Bool(false));
        mm.insert("sub".to_string(), Value::String("Không có LED card AORUS".to_string()));
        out.insert("vga_led".to_string(), Value::Object(mm));
    }
    {
        let mut mm = Map::new();
        mm.insert("ok".to_string(), Value::Bool(connected_t));
        mm.insert("sub".to_string(), Value::String(t_sub_str));
        out.insert("turzx".to_string(), Value::Object(mm));
    }
    {
        let mut mm = Map::new();
        mm.insert("ok".to_string(), Value::Bool(gs_map.is_some()));
        mm.insert("sub".to_string(), Value::String(format!("{} · {} · {}", g_t, g_c, g_w)));
        out.insert("vga_sensor".to_string(), Value::Object(mm));
    }
    let online = lcd_open || aura_open || fan_open || gs_map.is_some() || connected_t;
    out.insert("online".to_string(), Value::Bool(online));
    Ok(Value::Object(out))
}

fn connection_status_eval(state: &mut Value) -> R<Value> {
    if as_obj(state).is_none() {
        return err("AttributeError");
    }
    let ti = if truthy(&state_get(state, "turzx_raise")) {
        no_turzx_info()
    } else {
        state_get(state, "turzx_info")
    };
    let out = connection_status_core(state, &ti);
    state_ensure(state, "applied", Value::Null);
    out
}

fn get_telemetry(state: &mut Value, now: &Value) -> R<Value> {
    if as_obj(state).is_none() {
        return err("AttributeError");
    }
    let gsv = state_get(state, "gpu_sample");
    let gs = py_dict_or_empty(&gsv)?;
    let gsm = match as_obj(&gs) {
        Some(m) => m,
        None => return err("TypeError"),
    };
    let cpu_temp = {
        let ct = state_get(state, "cpu_temp");
        if ct.is_null() {
            Value::Null
        } else {
            let f = to_f64(&ct)?;
            encode_f64(py::round_nd(f, 1))
        }
    };
    let ram_temp = {
        let rt = state_get(state, "ram_temp");
        if rt.is_null() {
            Value::Null
        } else {
            let f = to_f64(&rt)?;
            encode_f64(py::round_nd(f, 1))
        }
    };
    let cpu_clock = {
        let cc = state_get(state, "cpu_clock");
        if cc.is_null() {
            Value::Null
        } else {
            let ts = state_get(state, "cpu_clock_ts");
            let d = num_sub(now, &ts)?;
            let fresh = match num_of(&d) {
                Some(n) => num_f64(n) < TEMP_CACHE_TTL,
                None => false,
            };
            if fresh {
                int_value(round_int(&cc)?)
            } else {
                Value::Null
            }
        }
    };
    let cpu_power = {
        let cp = state_get(state, "cpu_power");
        if cp.is_null() {
            Value::Null
        } else {
            let ts = state_get(state, "cpu_power_ts");
            let d = num_sub(now, &ts)?;
            let fresh = match num_of(&d) {
                Some(n) => num_f64(n) < TEMP_CACHE_TTL,
                None => false,
            };
            if fresh {
                int_value(round_int(&cp)?)
            } else {
                Value::Null
            }
        }
    };
    let gpu_field = |key: &str| -> R<Value> {
        let v = gsm.get(key).cloned().unwrap_or(Value::Null);
        if v.is_null() {
            Ok(Value::Null)
        } else {
            Ok(int_value(round_int(&v)?))
        }
    };
    let gpu_temp = gpu_field("temp")?;
    let gpu_power = gpu_field("pw")?;
    let gpu_clock = gpu_field("clk")?;
    let gpu_usage = gpu_field("use")?;
    let gpu_vram = gpu_field("mu")?;
    let gpu_fan = gpu_field("fan")?;
    let gpu_mclock = gpu_field("mclk")?;
    let mb_rows = py_list(&state_get(state, "mb_rows"))?;
    let fan_snap = py_list(&state_get(state, "fan_snap"))?;
    let fan_temps = py_dict(&state_get(state, "fan_temps"))?;
    let fan_targets = py_dict(&state_get(state, "fan_targets"))?;
    let mb_live_running = truthy(&state_get(state, "live_running"));
    let vga_feed_running = truthy(&state_get(state, "gpu_feed_running"));
    let vga_lcd_on = truthy(&state_get(state, "vga_lcd_on"));
    let mb_temp_led_running = truthy(&state_get(state, "mb_temp_led_running"));
    let vga_temp_led_running = truthy(&state_get(state, "vga_temp_led_running"));
    let mb_temp_sample = state_get(state, "mb_temp_sample");
    let vga_temp_sample = state_get(state, "vga_temp_sample");
    let upload = py_dict(&state_get(state, "upload_progress"))?;
    let turzx_val = state_get(state, "turzx");
    let status = connection_status_core(state, &turzx_val)?;
    let sys_theme = state_get(state, "sys_theme");
    let ssd = state_get(state, "ssd_tel");
    let ram = state_get(state, "ram_tel");
    let turzx = state_get(state, "turzx");
    let water = water_tel(state, now)?;
    let aqua = state_get(state, "aqua_tel");
    let update = state_get(state, "update");
    let mut out = Map::new();
    out.insert("cpu_temp".to_string(), cpu_temp);
    out.insert("ram_temp".to_string(), ram_temp);
    out.insert("cpu_clock".to_string(), cpu_clock);
    out.insert("cpu_power".to_string(), cpu_power);
    out.insert("gpu_temp".to_string(), gpu_temp);
    out.insert("gpu_power".to_string(), gpu_power);
    out.insert("gpu_clock".to_string(), gpu_clock);
    out.insert("gpu_usage".to_string(), gpu_usage);
    out.insert("gpu_vram".to_string(), gpu_vram);
    out.insert("gpu_fan".to_string(), gpu_fan);
    out.insert("gpu_mclock".to_string(), gpu_mclock);
    out.insert("mb_rows".to_string(), mb_rows);
    out.insert("fan_snap".to_string(), fan_snap);
    out.insert("fan_temps".to_string(), fan_temps);
    out.insert("fan_targets".to_string(), fan_targets);
    out.insert("mb_live_running".to_string(), Value::Bool(mb_live_running));
    out.insert("vga_feed_running".to_string(), Value::Bool(vga_feed_running));
    out.insert("vga_lcd_on".to_string(), Value::Bool(vga_lcd_on));
    out.insert("mb_temp_led_running".to_string(), Value::Bool(mb_temp_led_running));
    out.insert("vga_temp_led_running".to_string(), Value::Bool(vga_temp_led_running));
    out.insert("mb_temp_sample".to_string(), mb_temp_sample);
    out.insert("vga_temp_sample".to_string(), vga_temp_sample);
    out.insert("upload".to_string(), upload);
    out.insert("status".to_string(), status);
    out.insert("sys_theme".to_string(), sys_theme);
    out.insert("ssd".to_string(), ssd);
    out.insert("ram".to_string(), ram);
    out.insert("turzx".to_string(), turzx);
    out.insert("water".to_string(), water);
    out.insert("aqua".to_string(), aqua);
    out.insert("update".to_string(), update);
    state_ensure(state, "water_hist", Value::Array(Vec::new()));
    state_ensure(state, "water_alarm", Value::Null);
    state_ensure(state, "applied", Value::Null);
    Ok(Value::Object(out))
}

// ============================================================ DataFeed =====

const SOURCE_BASE: [(&str, &str, &str, &str); 72] = [
    ("cpu_temp", "Nhiệt độ CPU", "°C", "CPU"),
    ("cpu_load", "Tải CPU", "%", "CPU"),
    ("cpu_power", "Công suất CPU", "W", "CPU"),
    ("cpu_clock", "Xung nhịp CPU", "MHz", "CPU"),
    ("cpu_clock_max", "Xung nhịp CPU cao nhất", "MHz", "CPU"),
    ("gpu_temp", "Nhiệt độ GPU", "°C", "GPU"),
    ("gpu_load", "Tải GPU", "%", "GPU"),
    ("gpu_power", "Công suất GPU", "W", "GPU"),
    ("gpu_clock", "Xung nhịp GPU", "MHz", "GPU"),
    ("gpu_mem_clock", "Xung nhịp VRAM", "MHz", "GPU"),
    ("gpu_vram", "Sử dụng VRAM", "%", "GPU"),
    ("gpu_fan", "Quạt GPU", "RPM", "GPU"),
    ("ram_temp", "Nhiệt độ RAM cao nhất", "°C", "RAM"),
    ("ram_temp_1", "RAM thanh 1", "°C", "RAM"),
    ("ram_temp_2", "RAM thanh 2", "°C", "RAM"),
    ("ram_load", "Tải RAM", "%", "RAM"),
    ("ram_used_gb", "RAM đã dùng", "GB", "RAM"),
    ("ram_total_gb", "Tổng RAM", "GB", "RAM"),
    ("fan_0", "Fan #1", "RPM", "Quạt"),
    ("fan_1", "Fan #2", "RPM", "Quạt"),
    ("fan_2", "Fan #3", "RPM", "Quạt"),
    ("fan_3", "Fan #4", "RPM", "Quạt"),
    ("fan_4", "Fan #5", "RPM", "Quạt"),
    ("fan_5", "Fan #6", "RPM", "Quạt"),
    ("fan_6", "Fan #7", "RPM", "Quạt"),
    ("fan_0_pwm", "PWM Fan #1", "%", "Quạt"),
    ("fan_1_pwm", "PWM Fan #2", "%", "Quạt"),
    ("fan_2_pwm", "PWM Fan #3", "%", "Quạt"),
    ("fan_3_pwm", "PWM Fan #4", "%", "Quạt"),
    ("fan_4_pwm", "PWM Fan #5", "%", "Quạt"),
    ("fan_5_pwm", "PWM Fan #6", "%", "Quạt"),
    ("fan_6_pwm", "PWM Fan #7", "%", "Quạt"),
    ("pump_rpm", "Bơm", "RPM", "Nước"),
    ("pump_pwm", "PWM Bơm", "%", "Nước"),
    ("water_temp", "Nhiệt độ nước", "°C", "Nước"),
    ("water_flow", "Lưu lượng nước", "l/h", "Nước"),
    ("water_delta", "Delta CPU–nước", "°C", "Nước"),
    ("leak_pressure", "Áp suất LEAKSHIELD", "mbar", "Nước"),
    ("leak_temp1", "Nhiệt độ LEAKSHIELD 1", "°C", "Nước"),
    ("leak_temp2", "Nhiệt độ LEAKSHIELD 2", "°C", "Nước"),
    ("leak_flow", "Lưu lượng LEAKSHIELD", "l/h", "Nước"),
    ("leak_pump", "Bơm LEAKSHIELD", "RPM", "Nước"),
    ("d5_pump", "Tốc độ bơm D5 NEXT", "RPM", "Nước"),
    ("d5_pump_pct", "Mức bơm D5 NEXT", "%", "Nước"),
    ("d5_watt", "Công suất bơm D5 NEXT", "W", "Nước"),
    ("d5_temp", "Nhiệt độ nước D5 NEXT", "°C", "Nước"),
    ("disk_temp", "Nhiệt độ SSD cao nhất", "°C", "Ổ đĩa"),
    ("disk_0_temp", "SSD 1", "°C", "Ổ đĩa"),
    ("disk_1_temp", "SSD 2", "°C", "Ổ đĩa"),
    ("disk_2_temp", "SSD 3", "°C", "Ổ đĩa"),
    ("disk_3_temp", "SSD 4", "°C", "Ổ đĩa"),
    ("disk_read", "Đọc ổ đĩa", "MB/s", "Ổ đĩa"),
    ("disk_write", "Ghi ổ đĩa", "MB/s", "Ổ đĩa"),
    ("net_rx", "Mạng nhận", "MB/s", "Mạng"),
    ("net_tx", "Mạng gửi", "MB/s", "Mạng"),
    ("fps", "FPS", "FPS", "FPS"),
    ("quota_claude", "Claude", "%", "AI"),
    ("quota_claude_5h", "Claude 5h", "%", "AI"),
    ("quota_claude_tuan", "Claude tuần", "%", "AI"),
    ("quota_chatgpt", "GPT Plus", "%", "AI"),
    ("quota_chatgpt_5h", "GPT Plus 5h", "%", "AI"),
    ("quota_chatgpt_tuan", "GPT Plus tuần", "%", "AI"),
    ("quota_chatgptbiz", "GPT Biz", "%", "AI"),
    ("quota_chatgptbiz_5h", "GPT Biz 5h", "%", "AI"),
    ("quota_chatgptbiz_tuan", "GPT Biz tuần", "%", "AI"),
    ("quota_gemini", "Gemini", "%", "AI"),
    ("quota_gemini_5h", "Gemini 5h", "%", "AI"),
    ("quota_gemini_tuan", "Gemini tuần", "%", "AI"),
    ("quota_opencode", "DeepSeek", "%", "AI"),
    ("quota_opencode_5h", "DeepSeek 5h", "%", "AI"),
    ("quota_opencode_tuan", "DeepSeek tuần", "%", "AI"),
    ("quota_opencode_thang", "DeepSeek tháng", "%", "AI"),
];

const HUB_CPU: &str = "[Tổng hợp] CPU Package (Tctl/Tdie)";
const HUB_RAM: &str = "[Tổng hợp] RAM nóng nhất (SPD Hub)";
const HUB_FPS: &str = "[Tổng hợp] FPS (game đang chạy)";
const HUB_WATER: &str = "[Tổng hợp] Nhiệt nước làm mát";

fn vstrs(items: &[&str]) -> Value {
    Value::Array(items.iter().map(|s| Value::String((*s).to_string())).collect())
}

fn ensure_reg(reg: &mut Map<String, Value>, key: &str, label: String, unit: &str, group: &str) {
    if let Some(Value::Object(m)) = reg.get_mut(key) {
        m.insert("label".to_string(), Value::String(label));
        if !unit.is_empty() {
            m.insert("unit".to_string(), Value::String(unit.to_string()));
        }
        m.insert("group".to_string(), Value::String(group.to_string()));
    } else {
        let mut m = Map::new();
        m.insert("key".to_string(), Value::String(key.to_string()));
        m.insert("label".to_string(), Value::String(label));
        m.insert("unit".to_string(), Value::String(unit.to_string()));
        m.insert("group".to_string(), Value::String(group.to_string()));
        reg.insert(key.to_string(), Value::Object(m));
    }
}

fn reg_set_unit(reg: &mut Map<String, Value>, key: &str, unit: &str) {
    if let Some(Value::Object(m)) = reg.get_mut(key) {
        m.insert("unit".to_string(), Value::String(unit.to_string()));
    }
}

fn source_base_meta(key: &str) -> Option<(&'static str, &'static str, &'static str)> {
    for (k, label, unit, group) in SOURCE_BASE.iter() {
        if *k == key {
            return Some((label, unit, group));
        }
    }
    None
}

fn slug_fn(text: &str) -> String {
    let s = py_strip(text).to_lowercase().replace('đ', "d");
    let s = fold_nfd(&s);
    let kept: String = s
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    if kept.is_empty() {
        "x".to_string()
    } else {
        kept
    }
}

#[derive(Clone)]
struct Prev {
    t: Value,
    obj: Option<Value>,
}

fn parse_prev(entry: &Value) -> R<Option<Prev>> {
    if entry.is_null() {
        return Ok(None);
    }
    let items = match collect_iter(entry) {
        Ok(v) => v,
        Err(_) => return err("TypeError"),
    };
    if items.len() != 2 {
        return err("ValueError");
    }
    let t = items[0].clone();
    let data = &items[1];
    if data.is_null() {
        return Ok(Some(Prev { t, obj: None }));
    }
    match as_obj(data) {
        Some(m) => Ok(Some(Prev {
            t,
            obj: Some(Value::Object(m.clone())),
        })),
        None => err("TypeError"),
    }
}

fn dump_prev(prev: &Option<Prev>) -> Value {
    match prev {
        None => Value::Null,
        Some(p) => {
            let obj_val = match &p.obj {
                None => Value::Null,
                Some(o) => {
                    let mut m = Map::new();
                    if let Some(om) = as_obj(o) {
                        for k in ["bytes_recv", "bytes_sent", "read_bytes", "write_bytes"] {
                            if let Some(v) = om.get(k) {
                                m.insert(k.to_string(), v.clone());
                            }
                        }
                    }
                    Value::Object(m)
                }
            };
            Value::Array(vec![p.t.clone(), obj_val])
        }
    }
}

fn mk_counter(raw: &Value, keys: &[&str]) -> R<Value> {
    if raw.is_null() {
        return Ok(Value::Null);
    }
    let mut out = Map::new();
    for k in keys.iter() {
        if py_contains(raw, &Value::String((*k).to_string()))? {
            let m = match as_obj(raw) {
                Some(m) => m,
                None => return err("AttributeError"),
            };
            if let Some(v) = m.get(*k) {
                out.insert((*k).to_string(), v.clone());
            }
        }
    }
    Ok(Value::Object(out))
}

fn rate_block(
    data: &mut Map<String, Value>,
    now_f: f64,
    val: &Value,
    prev: &Option<Prev>,
    k1: &str,
    k2: &str,
    out1: &str,
    out2: &str,
) -> R<()> {
    if val.is_null() {
        return Ok(());
    }
    let prev = match prev {
        Some(p) => p,
        None => return Ok(()),
    };
    let dtv = num_sub(&encode_f64(now_f), &prev.t)?;
    let dt = match num_of(&dtv) {
        Some(n) => num_f64(n),
        None => return err("TypeError"),
    };
    if !(dt > 0.0) {
        return Ok(());
    }
    let vm = match as_obj(val) {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    let pm = match prev.obj.as_ref().and_then(as_obj) {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    let a = vm.get(k1).cloned().ok_or_else(|| Error::new("AttributeError", ""))?;
    let b = pm.get(k1).cloned().ok_or_else(|| Error::new("AttributeError", ""))?;
    let diff = num_sub(&a, &b)?;
    let mx = if py_gt(&diff, &Value::from(0))? { diff } else { Value::from(0) };
    let r = num_div(&num_div(&mx, &encode_f64(dt))?, &Value::from(1000000i64))?;
    data.insert(out1.to_string(), r);
    let a2 = vm.get(k2).cloned().ok_or_else(|| Error::new("AttributeError", ""))?;
    let b2 = pm.get(k2).cloned().ok_or_else(|| Error::new("AttributeError", ""))?;
    let diff2 = num_sub(&a2, &b2)?;
    let mx2 = if py_gt(&diff2, &Value::from(0))? { diff2 } else { Value::from(0) };
    let r2 = num_div(&num_div(&mx2, &encode_f64(dt))?, &Value::from(1000000i64))?;
    data.insert(out2.to_string(), r2);
    Ok(())
}

fn net_disk_block(
    rawobj: &Map<String, Value>,
    data: &mut Map<String, Value>,
    now_f: f64,
    prev_net: &Option<Prev>,
    prev_disk: &Option<Prev>,
) -> R<(Option<Prev>, Option<Prev>)> {
    if !truthy(rawobj.get("has_psutil").unwrap_or(&Value::Bool(true))) {
        return err("ImportError");
    }
    let net_raw = rawobj.get("net").cloned().unwrap_or(Value::Null);
    let net_val = mk_counter(&net_raw, &["bytes_recv", "bytes_sent"])?;
    rate_block(data, now_f, &net_val, prev_net, "bytes_recv", "bytes_sent", "net_rx", "net_tx")?;
    let disk_raw = rawobj.get("disk").cloned().unwrap_or(Value::Null);
    let disk_val = mk_counter(&disk_raw, &["read_bytes", "write_bytes"])?;
    rate_block(data, now_f, &disk_val, prev_disk, "read_bytes", "write_bytes", "disk_read", "disk_write")?;
    let net_new = Some(Prev {
        t: encode_f64(now_f),
        obj: if net_val.is_null() { None } else { Some(net_val) },
    });
    let disk_new = Some(Prev {
        t: encode_f64(now_f),
        obj: if disk_val.is_null() { None } else { Some(disk_val) },
    });
    Ok((net_new, disk_new))
}

fn py_max_f64(items: &[f64]) -> f64 {
    let mut best = items[0];
    for x in items.iter().skip(1) {
        if *x > best {
            best = *x;
        }
    }
    best
}

fn datafeed_build(state: &mut Value, raw: &Value, now_arg: &Value) -> R<Value> {
    if as_obj(state).is_none() {
        return err("AttributeError");
    }
    let rawobj = match as_obj(raw) {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    let now_f = to_f64(now_arg)?;
    let prev_net = parse_prev(&state_get(state, "prev_net"))?;
    let prev_disk = parse_prev(&state_get(state, "prev_disk"))?;

    let mut data = Map::new();
    let mut reg = Map::new();
    for (k, label, unit, group) in SOURCE_BASE.iter() {
        data.insert((*k).to_string(), Value::Null);
        let mut m = Map::new();
        m.insert("key".to_string(), Value::String((*k).to_string()));
        m.insert("label".to_string(), Value::String((*label).to_string()));
        m.insert("unit".to_string(), Value::String((*unit).to_string()));
        m.insert("group".to_string(), Value::String((*group).to_string()));
        reg.insert((*k).to_string(), Value::Object(m));
    }

    let hub_raw = rawobj.get("hub").cloned().unwrap_or(Value::Null);
    let hub = match as_obj(&hub_raw) {
        Some(m) => Value::Object(m.clone()),
        None => Value::Object(Map::new()),
    };
    let hub_obj = match as_obj(&hub) {
        Some(m) => m,
        None => return err("AttributeError"),
    };

    // CPU
    let mut cpu_temp = hub_num(hub_obj.get(HUB_CPU).unwrap_or(&Value::Null));
    if cpu_temp.is_null() {
        let found = find_hub(
            &hub,
            &vstrs(&[
                "cpu (tctl/tdie)",
                "cpu (tctl)",
                "cpu temperature",
                "core (tctl/tdie)",
                "core (tctl)",
                "ccds max (tdie)",
                "package",
            ]),
            &vstrs(&["cpu", "nuvoton"]),
            &Value::Null,
            false,
        )?;
        if truthy(&found) {
            cpu_temp = hub_num(&index_py(&found, 0)?);
        }
    }
    if cpu_temp.is_null() {
        let rv = rawobj.get("cpu_temp").cloned().unwrap_or(Value::Null);
        match to_float_turzx(&rv) {
            Some(f) => cpu_temp = encode_f64(f),
            None => {}
        }
    }
    data.insert("cpu_temp".to_string(), cpu_temp.clone());

    let load = find_hub(
        &hub,
        &vstrs(&["load", "total cpu usage", "tổng mức sử dụng cpu", "cpu total"]),
        &vstrs(&["cpu"]),
        &vstrs(&["Tự đọc", "Cơ bản", "HWiNFO"]),
        false,
    )?;
    data.insert(
        "cpu_load".to_string(),
        if truthy(&load) { hub_num(&index_py(&load, 0)?) } else { Value::Null },
    );

    let power = find_hub(
        &hub,
        &vstrs(&[
            "package power",
            "cpu package power",
            "mức tiêu thụ toàn bộ nguồn của cpu",
            "cpu power",
        ]),
        &vstrs(&["cpu"]),
        &Value::Null,
        false,
    )?;
    data.insert(
        "cpu_power".to_string(),
        if truthy(&power) { hub_num(&index_py(&power, 0)?) } else { Value::Null },
    );

    let mut clock = Value::Null;
    for cand in ["[Tự đọc] CPU / Clock", "[Cơ bản] CPU / Clock", "[HWiNFO] CPU / Clock"] {
        if let Some(rv) = hub_obj.get(cand) {
            let v = hub_num(rv);
            if !v.is_null() {
                clock = v;
                break;
            }
        }
    }
    if clock.is_null() {
        let found = find_hub(
            &hub,
            &vstrs(&["core clocks (avg)"]),
            &Value::Null,
            &vstrs(&["HWiNFO"]),
            false,
        )?;
        if truthy(&found) {
            clock = hub_num(&index_py(&found, 0)?);
        }
    }
    if clock.is_null() {
        let rv = rawobj.get("cpu_clock").cloned().unwrap_or(Value::Null);
        if let Some(f) = to_float_turzx(&rv) {
            clock = encode_f64(f);
        }
    }
    data.insert("cpu_clock".to_string(), clock);

    let mut clock_max = Value::Null;
    for cand in ["[Tự đọc] CPU / Clock Max", "[Cơ bản] CPU / Clock Max"] {
        if let Some(rv) = hub_obj.get(cand) {
            let v = hub_num(rv);
            if !v.is_null() {
                clock_max = v;
                break;
            }
        }
    }
    if clock_max.is_null() {
        let found = find_hub(
            &hub,
            &vstrs(&["core clocks max"]),
            &Value::Null,
            &vstrs(&["HWiNFO"]),
            false,
        )?;
        if truthy(&found) {
            clock_max = hub_num(&index_py(&found, 0)?);
        }
    }
    data.insert("cpu_clock_max".to_string(), clock_max);

    // GPU
    let gs_raw = rawobj.get("gpu_sample").cloned().unwrap_or(Value::Null);
    let smp: Value = if !truthy(&gs_raw) {
        Value::Object(Map::new())
    } else if let Some(m) = as_obj(&gs_raw) {
        Value::Object(m.clone())
    } else {
        Value::Object(Map::new())
    };
    let smpm = match as_obj(&smp) {
        Some(m) => m,
        None => return err("AttributeError"),
    };
    for (src, dst) in [
        ("temp", "gpu_temp"),
        ("use", "gpu_load"),
        ("pw", "gpu_power"),
        ("clk", "gpu_clock"),
        ("mclk", "gpu_mem_clock"),
        ("mu", "gpu_vram"),
        ("fan", "gpu_fan"),
    ] {
        let f = to_float_turzx(smpm.get(src).unwrap_or(&Value::Null));
        data.insert(
            dst.to_string(),
            match f {
                Some(x) => encode_f64(x),
                None => Value::Null,
            },
        );
    }
    if data.get("gpu_temp").map(|v| v.is_null()).unwrap_or(true) {
        let found = find_hub(
            &hub,
            &vstrs(&["gpu temperature", "nhiệt độ gpu"]),
            &vstrs(&["dgpu", "gpu"]),
            &Value::Null,
            false,
        )?;
        if truthy(&found) {
            data.insert("gpu_temp".to_string(), hub_num(&index_py(&found, 0)?));
        }
    }
    if data.get("gpu_load").map(|v| v.is_null()).unwrap_or(true) {
        let found = find_hub(
            &hub,
            &vstrs(&["gpu core load", "tải trọng lõi gpu"]),
            &vstrs(&["dgpu", "gpu"]),
            &Value::Null,
            false,
        )?;
        if truthy(&found) {
            data.insert("gpu_load".to_string(), hub_num(&index_py(&found, 0)?));
        }
    }
    if data.get("gpu_power").map(|v| v.is_null()).unwrap_or(true) {
        let found = find_hub(
            &hub,
            &vstrs(&[
                "gpu power",
                "mức tiêu thụ điện năng của dòng gpu",
                "gpu sự tiêu thụ năng lượng",
            ]),
            &vstrs(&["dgpu", "gpu"]),
            &Value::Null,
            false,
        )?;
        if truthy(&found) {
            data.insert("gpu_power".to_string(), hub_num(&index_py(&found, 0)?));
        }
    }
    if data.get("gpu_vram").map(|v| v.is_null()).unwrap_or(true) {
        let found = find_hub(
            &hub,
            &vstrs(&["gpu memory usage", "sử dụng bộ nhớ gpu"]),
            &vstrs(&["dgpu", "gpu"]),
            &Value::Null,
            false,
        )?;
        if truthy(&found) {
            data.insert("gpu_vram".to_string(), hub_num(&index_py(&found, 0)?));
        }
    }

    // RAM
    let mut ram_temps: Vec<f64> = Vec::new();
    for (key, rv) in hub_obj.iter() {
        let (prefix, sensor, label) = hub_parts(&Value::String(key.clone()));
        let unit = hub_unit(rv);
        if (prefix == "Tự đọc" || prefix == "Cơ bản")
            && sensor == "ram"
            && unit.to_lowercase().contains('c')
        {
            if matches!(label.as_str(), "load" | "used" | "available") || label.contains("clock") {
                continue;
            }
            if let Some(f) = to_float_turzx(&hub_num(rv)) {
                ram_temps.push(f);
            }
        } else if prefix == "HWiNFO"
            && sensor.contains("dimm")
            && label.contains("spd hub")
            && unit.to_lowercase().contains('c')
        {
            if let Some(f) = to_float_turzx(&hub_num(rv)) {
                ram_temps.push(f);
            }
        }
    }
    if !ram_temps.is_empty() {
        data.insert("ram_temp_1".to_string(), encode_f64(ram_temps[0]));
        data.insert(
            "ram_temp_2".to_string(),
            if ram_temps.len() > 1 { encode_f64(ram_temps[1]) } else { Value::Null },
        );
        data.insert("ram_temp".to_string(), encode_f64(py_max_f64(&ram_temps)));
    } else {
        data.insert("ram_temp".to_string(), Value::Null);
    }

    let mut ram_load = Value::Null;
    for cand in ["[Tự đọc] RAM / Load", "[Cơ bản] RAM / Load"] {
        if let Some(rv) = hub_obj.get(cand) {
            let v = hub_num(rv);
            if !v.is_null() {
                ram_load = v;
                break;
            }
        }
    }
    if ram_load.is_null() {
        let found = find_hub(
            &hub,
            &vstrs(&["physical memory load", "tải bộ nhớ vật lý"]),
            &Value::Null,
            &vstrs(&["HWiNFO"]),
            false,
        )?;
        if truthy(&found) {
            ram_load = hub_num(&index_py(&found, 0)?);
        }
    }
    let mut ram_used = Value::Null;
    for cand in ["[Tự đọc] RAM / Used", "[Cơ bản] RAM / Used"] {
        if let Some(rv) = hub_obj.get(cand) {
            let v = hub_num(rv);
            if !v.is_null() {
                ram_used = v;
                break;
            }
        }
    }
    if ram_used.is_null() {
        let found = find_hub(
            &hub,
            &vstrs(&["physical memory used", "bộ nhớ vật lý được sử dụng"]),
            &Value::Null,
            &vstrs(&["HWiNFO"]),
            false,
        )?;
        if truthy(&found) {
            let v = hub_num(&index_py(&found, 0)?);
            let unit = match index_py(&found, 1) {
                Ok(Value::String(s)) => s.to_uppercase(),
                _ => String::new(),
            };
            if !v.is_null() {
                if unit.contains("MB") {
                    let f = to_float_turzx(&v).unwrap_or(0.0);
                    ram_used = encode_f64(f / 1024.0);
                } else {
                    ram_used = v;
                }
            }
        }
    }
    let mut ram_total = Value::Null;
    if truthy(rawobj.get("has_psutil").unwrap_or(&Value::Bool(true))) {
        let res: R<()> = (|| {
            let vm_raw = rawobj.get("vm").cloned().unwrap_or(Value::Null);
            if vm_raw.is_null() {
                return Ok(());
            }
            let vm = match as_obj(&vm_raw) {
                Some(m) => m,
                None => return err("AttributeError"),
            };
            let total = match vm.get("total") {
                Some(v) => v.clone(),
                None => return err("AttributeError"),
            };
            let t = num_div(&total, &Value::from(1073741824i64))?;
            ram_total = t;
            if ram_used.is_null() {
                let avail = match vm.get("available") {
                    Some(v) => v.clone(),
                    None => return err("AttributeError"),
                };
                let diff = num_sub(&total, &avail)?;
                ram_used = num_div(&diff, &Value::from(1073741824i64))?;
            }
            if ram_load.is_null() {
                let pct = match vm.get("percent") {
                    Some(v) => v.clone(),
                    None => return err("AttributeError"),
                };
                let pf = to_f64(&pct)?;
                ram_load = encode_f64(pf);
            }
            Ok(())
        })();
        let _ = res;
    }
    data.insert("ram_load".to_string(), ram_load);
    data.insert("ram_used_gb".to_string(), ram_used);
    data.insert("ram_total_gb".to_string(), ram_total);
    if data.get("ram_temp").map(|v| v.is_null()).unwrap_or(true) {
        data.insert(
            "ram_temp".to_string(),
            hub_num(hub_obj.get(HUB_RAM).unwrap_or(&Value::Null)),
        );
    }

    // Fan
    let applied_raw = state_get(state, "applied");
    let fc: Value = if truthy(&applied_raw) {
        match fan_fill_applied(state) {
            Ok(v) => v,
            Err(_) => Value::Object(Map::new()),
        }
    } else {
        let mut tmp = Value::Object(Map::new());
        match crate::fan::fill_cfg(&mut tmp, &Value::from(7i64)) {
            Ok(v) => v,
            Err(_) => Value::Object(Map::new()),
        }
    };
    let fcm = as_obj(&fc);
    let channels_val = fcm
        .and_then(|m| m.get("channels"))
        .cloned()
        .unwrap_or(Value::Null);
    let channels_val = if truthy(&channels_val) {
        channels_val
    } else {
        Value::Object(Map::new())
    };
    let channels = match as_obj(&channels_val) {
        Some(m) => m.clone(),
        None => Map::new(),
    };
    let raw_snap = rawobj.get("fan_snap").cloned().unwrap_or(Value::Null);
    let snap_items = if truthy(&raw_snap) { collect_iter(&raw_snap)? } else { Vec::new() };
    let mut pump_set = false;
    for item in snap_items.iter() {
        let sm = match as_obj(item) {
            Some(m) => m,
            None => continue,
        };
        let id_default = sm.get("id").cloned().unwrap_or(Value::from(0));
        let idx_raw = sm.get("idx").cloned().unwrap_or(id_default);
        let idx = match py_int(&idx_raw) {
            Ok(v) => v,
            Err(e) => {
                if e.kind == "TypeError" || e.kind == "ValueError" {
                    continue;
                }
                return Err(e);
            }
        };
        let chk = idx.to_string();
        let c_raw = channels.get(&chk).cloned().unwrap_or(Value::Null);
        let c = match as_obj(&c_raw) {
            Some(m) => m.clone(),
            None => Map::new(),
        };
        let lbl1_0 = str_or_empty(c.get("label").unwrap_or(&Value::Null));
        let lbl1 = py_strip(&lbl1_0).to_string();
        let label = if !lbl1.is_empty() {
            lbl1
        } else {
            let lbl2_0 = str_or_empty(sm.get("hw_name").unwrap_or(&Value::Null));
            let lbl2 = py_strip(&lbl2_0).to_string();
            if !lbl2.is_empty() {
                lbl2
            } else {
                format!("Fan #{}", idx + 1)
            }
        };
        let rpm = match to_float_turzx(sm.get("rpm").unwrap_or(&Value::Null)) {
            Some(f) => encode_f64(f),
            None => Value::Null,
        };
        let pwm = match to_float_turzx(sm.get("pwm").unwrap_or(&Value::Null)) {
            Some(f) => encode_f64(f),
            None => Value::Null,
        };
        let key = format!("fan_{}", idx);
        ensure_reg(&mut reg, &key, label.clone(), "RPM", "Quạt");
        data.insert(key.clone(), rpm.clone());
        let kpwm = format!("{}_pwm", key);
        ensure_reg(&mut reg, &kpwm, format!("PWM {}", label), "%", "Quạt");
        data.insert(kpwm, pwm.clone());
        let spot = str_or_empty(c.get("spot").unwrap_or(&Value::Null));
        let mut is_pump = truthy(c.get("pump").unwrap_or(&Value::Null)) || spot.starts_with("w_pump");
        let hw_name = str_or_empty(sm.get("hw_name").unwrap_or(&Value::Null));
        let txt = format!("{} {}", label, hw_name).to_lowercase();
        if ["pump", "bơm", "bom", "ddc"].iter().any(|w| txt.contains(w)) {
            is_pump = true;
        }
        if is_pump && !pump_set {
            pump_set = true;
            data.insert("pump_rpm".to_string(), rpm.clone());
            data.insert("pump_pwm".to_string(), pwm.clone());
            ensure_reg(&mut reg, "pump_rpm", label.clone(), "RPM", "Nước");
            ensure_reg(&mut reg, "pump_pwm", format!("PWM {}", label), "%", "Nước");
        }
    }
    let pump_none = data.get("pump_rpm").map(|v| v.is_null()).unwrap_or(true);
    if pump_none {
        let found = find_hub(
            &hub,
            &vstrs(&["w_pump+", "w_pump", "water pump"]),
            &vstrs(&["nuvoton"]),
            &Value::Null,
            false,
        )?;
        if truthy(&found) {
            data.insert("pump_rpm".to_string(), hub_num(&index_py(&found, 0)?));
        }
    }

    // Water
    if let Some(vw_raw) = hub_obj.get(HUB_WATER) {
        let vw = hub_num(vw_raw);
        if !vw.is_null() {
            data.insert("water_temp".to_string(), vw);
            let vw_unit = hub_unit(vw_raw);
            if !vw_unit.is_empty() {
                reg_set_unit(&mut reg, "water_temp", &vw_unit);
            }
        }
    }
    let d5_labels = [
        ("nhiệt độ nước", "d5_temp", "Nhiệt độ nước D5 NEXT", "°C"),
        ("tốc độ bơm", "d5_pump", "Tốc độ bơm D5 NEXT", "RPM"),
        ("mức bơm", "d5_pump_pct", "Mức bơm D5 NEXT", "%"),
        ("công suất bơm", "d5_watt", "Công suất bơm D5 NEXT", "W"),
    ];
    let mut d5_flow: Option<Value> = None;
    for (key, rv) in hub_obj.iter() {
        let (prefix, _sensor, label) = hub_parts(&Value::String(key.clone()));
        if prefix.to_uppercase() != "D5 NEXT" {
            continue;
        }
        if label == "lưu lượng" {
            let fv = hub_num(rv);
            if !fv.is_null() {
                d5_flow = Some(fv);
            }
            continue;
        }
        let spec = d5_labels.iter().find(|(l, _, _, _)| *l == label);
        let (_, dk, dlabel, dunit) = match spec {
            Some(s) => s,
            None => continue,
        };
        let v = hub_num(rv);
        if v.is_null() {
            continue;
        }
        let unit0 = hub_unit(rv);
        let unit = if unit0.is_empty() { (*dunit).to_string() } else { unit0 };
        ensure_reg(&mut reg, dk, (*dlabel).to_string(), &unit, "Nước");
        data.insert((*dk).to_string(), v);
        if !unit.is_empty() {
            reg_set_unit(&mut reg, dk, &unit);
        }
    }
    if data.get("water_flow").map(|v| v.is_null()).unwrap_or(true) {
        if let Some(v) = d5_flow {
            data.insert("water_flow".to_string(), v);
        }
    }
    if data.get("pump_rpm").map(|v| v.is_null()).unwrap_or(true) {
        if let Some(v) = data.get("d5_pump").cloned() {
            if !v.is_null() {
                data.insert("pump_rpm".to_string(), v);
            }
        }
    }

    // LEAKSHIELD
    let leak_labels = [
        ("áp suất", "leak_pressure"),
        ("nhiệt độ 1", "leak_temp1"),
        ("nhiệt độ 2", "leak_temp2"),
        ("lưu lượng", "leak_flow"),
        ("tốc độ bơm", "leak_pump"),
    ];
    for (key, rv) in hub_obj.iter() {
        let (prefix, _sensor, label) = hub_parts(&Value::String(key.clone()));
        if prefix.to_uppercase() != "LEAKSHIELD" {
            continue;
        }
        let lk = match leak_labels.iter().find(|(l, _)| *l == label) {
            Some((_, lk)) => *lk,
            None => continue,
        };
        let v = hub_num(rv);
        if v.is_null() {
            continue;
        }
        data.insert(lk.to_string(), v);
        let unit = hub_unit(rv);
        if !unit.is_empty() {
            reg_set_unit(&mut reg, lk, &unit);
        }
    }
    if data.get("water_flow").map(|v| v.is_null()).unwrap_or(true) {
        if let Some(v) = data.get("leak_flow").cloned() {
            if !v.is_null() {
                data.insert("water_flow".to_string(), v);
            }
        }
    }
    if data.get("pump_rpm").map(|v| v.is_null()).unwrap_or(true) {
        if let Some(v) = data.get("leak_pump").cloned() {
            if !v.is_null() {
                data.insert("pump_rpm".to_string(), v);
            }
        }
    }

    // HWiNFO fallback
    let mut leak_idx: i64 = 0;
    for (key, rv) in hub_obj.iter() {
        let (prefix, sensor, label) = hub_parts(&Value::String(key.clone()));
        if !(prefix == "HWiNFO" || prefix == "Tự đọc" || prefix == "Cơ bản") {
            continue;
        }
        let unit = hub_unit(rv);
        let v = hub_num(rv);
        let water_temp_none = data.get("water_temp").map(|x| x.is_null()).unwrap_or(true);
        if water_temp_none
            && (label.contains("t_sensor") || label.contains("water temperature") || label.contains("nhiệt độ nước"))
        {
            data.insert("water_temp".to_string(), v.clone());
            if !unit.is_empty() {
                reg_set_unit(&mut reg, "water_temp", &unit);
            }
        }
        let water_flow_none = data.get("water_flow").map(|x| x.is_null()).unwrap_or(true);
        if water_flow_none
            && (label.contains("flow") || label.contains("lưu lượng"))
            && (label.contains("water")
                || label.contains("nước")
                || sensor.contains("leak")
                || label.contains("leak"))
        {
            data.insert("water_flow".to_string(), v.clone());
            if !unit.is_empty() {
                reg_set_unit(&mut reg, "water_flow", &unit);
            }
        }
        if sensor.contains("leakshield") || label.contains("leakshield") {
            if label.contains("flow") || label.contains("lưu lượng") {
                if data.get("water_flow").map(|x| x.is_null()).unwrap_or(true) {
                    data.insert("water_flow".to_string(), v.clone());
                    if !unit.is_empty() {
                        reg_set_unit(&mut reg, "water_flow", &unit);
                    }
                }
            } else if label.contains("temp") || label.contains("nhiệt") {
                if data.get("water_temp").map(|x| x.is_null()).unwrap_or(true) {
                    data.insert("water_temp".to_string(), v.clone());
                    if !unit.is_empty() {
                        reg_set_unit(&mut reg, "water_temp", &unit);
                    }
                }
            } else {
                leak_idx += 1;
                let lk = format!("hwinfo_leak_{}", leak_idx);
                let nice0 = if sensor.is_empty() { "LEAKSHIELD".to_string() } else { sensor.clone() };
                let nice0 = nice0.replace("hwinfo", "");
                let nice = py_strip(&nice0).to_string();
                let comb = format!("{} / {}", nice, label);
                let comb_trim: String = comb.trim_matches(|c| c == ' ' || c == '/').to_string();
                let comb_trim: String = comb_trim.chars().take(60).collect();
                ensure_reg(&mut reg, &lk, comb_trim, &unit, "Nước");
                if unit.is_empty() {
                    data.insert(lk, v);
                } else {
                    data.insert(lk, Value::Array(vec![v, Value::String(unit)]));
                }
            }
        }
    }

    // water delta
    let cpu_t = data.get("cpu_temp").cloned().unwrap_or(Value::Null);
    let water_t = data.get("water_temp").cloned().unwrap_or(Value::Null);
    if !cpu_t.is_null() && !water_t.is_null() {
        let a = to_f64(&cpu_t)?;
        let b = to_f64(&water_t)?;
        data.insert("water_delta".to_string(), encode_f64(py::round_nd(a - b, 1)));
    }

    // Disk
    let drives_res: R<Vec<Value>> = (|| {
        let ssd_raw = rawobj.get("ssd_drives").cloned().unwrap_or(Value::Null);
        if let Value::String(s) = &ssd_raw {
            if s == "__ERR__" {
                return err("RuntimeError");
            }
        }
        if ssd_raw.is_null() {
            return Ok(Vec::new());
        }
        let listv = if truthy(&ssd_raw) { ssd_raw } else { Value::Array(Vec::new()) };
        let items = collect_iter(&listv)?;
        Ok(items
            .into_iter()
            .filter(|x| as_obj(x).is_some())
            .collect::<Vec<Value>>())
    })();
    let mut drives = match drives_res {
        Ok(v) => v,
        Err(_) => Vec::new(),
    };
    if drives.is_empty() {
        for (key, rv) in hub_obj.iter() {
            let (prefix, sensor, label) = hub_parts(&Value::String(key.clone()));
            let unit = hub_unit(rv);
            if (prefix == "Tự đọc" || prefix == "Cơ bản")
                && sensor == "ssd"
                && unit.to_lowercase().contains('c')
            {
                let mut d = Map::new();
                d.insert("name".to_string(), Value::String(label));
                d.insert("temp".to_string(), hub_num(rv));
                drives.push(Value::Object(d));
            } else if prefix == "HWiNFO"
                && sensor.starts_with("s.m.a.r.t")
                && (label.contains("drive temperature") || label.contains("nhiệt độ đĩa"))
            {
                let name = if sensor.starts_with("s.m.a.r.t.:") {
                    py_strip(&sensor["s.m.a.r.t.:".len()..]).to_string()
                } else {
                    sensor.clone()
                };
                let name = if name.is_empty() { "SSD".to_string() } else { name };
                let mut d = Map::new();
                d.insert("name".to_string(), Value::String(name));
                d.insert("temp".to_string(), hub_num(rv));
                drives.push(Value::Object(d));
            }
        }
    }
    let mut temp_vals: Vec<f64> = Vec::new();
    let n = drives.len().min(8);
    for i in 0..n {
        let d = &drives[i];
        let dm = as_obj(d);
        let key = format!("disk_{}_temp", i);
        let name_raw = dm.and_then(|m| m.get("name")).cloned().unwrap_or(Value::Null);
        let name = if truthy(&name_raw) {
            py_str(&name_raw)
        } else {
            format!("SSD {}", i + 1)
        };
        let name_trunc: String = name.chars().take(28).collect();
        ensure_reg(&mut reg, &key, name_trunc, "°C", "Ổ đĩa");
        let t = to_float_turzx(dm.and_then(|m| m.get("temp")).unwrap_or(&Value::Null));
        let tv = match t {
            Some(f) => encode_f64(f),
            None => Value::Null,
        };
        data.insert(key, tv);
        if let Some(f) = t {
            temp_vals.push(f);
        }
    }
    data.insert(
        "disk_temp".to_string(),
        if temp_vals.is_empty() {
            Value::Null
        } else {
            encode_f64(py_max_f64(&temp_vals))
        },
    );

    // net / disk speed
    let (new_net, new_disk) = match net_disk_block(
        rawobj,
        &mut data,
        now_f,
        &prev_net,
        &prev_disk,
    ) {
        Ok(p) => p,
        Err(_) => (prev_net.clone(), prev_disk.clone()),
    };

    // FPS
    let mut fps = hub_num(hub_obj.get(HUB_FPS).unwrap_or(&Value::Null));
    if fps.is_null() {
        let found = find_hub(
            &hub,
            &vstrs(&["fps"]),
            &Value::Null,
            &vstrs(&["Tổng hợp"]),
            false,
        )?;
        if truthy(&found) {
            fps = hub_num(&index_py(&found, 0)?);
        }
    }
    data.insert("fps".to_string(), fps);

    // Quota
    let block_res: R<Value> = (|| {
        let cfg_raw = rawobj.get("cfg").cloned().unwrap_or(Value::Null);
        let cfg0 = if truthy(&cfg_raw) { cfg_raw } else { Value::Object(Map::new()) };
        let cfgo = match as_obj(&cfg0) {
            Some(m) => m,
            None => return err("AttributeError"),
        };
        let tcfg_raw = cfgo.get("turzx").cloned().unwrap_or(Value::Null);
        let tcfg0 = if truthy(&tcfg_raw) { tcfg_raw } else { Value::Object(Map::new()) };
        let tcfgo = match as_obj(&tcfg0) {
            Some(m) => m,
            None => return err("AttributeError"),
        };
        let qs = tcfgo.get("quota_state").cloned().unwrap_or(Value::Null);
        let _override = {
            let s = str_or_empty(&qs);
            let s = py_strip(&s).to_string();
            if s.is_empty() { None } else { Some(s) }
        };
        Ok(rawobj.get("quota_block").cloned().unwrap_or(Value::Null))
    })();
    let block = block_res.unwrap_or(Value::Null);
    if let Some(bm) = as_obj(&block) {
        let stale = truthy(bm.get("stale").unwrap_or(&Value::Null));
        data.insert("quota_stale".to_string(), Value::Bool(stale));
        let pools_raw = bm.get("pools").cloned().unwrap_or(Value::Null);
        let pools = if truthy(&pools_raw) {
            collect_iter(&pools_raw)?
        } else {
            Vec::new()
        };
        let mut stale_pools = Vec::new();
        let mut has_pool_stale = false;
        for pool in pools.iter() {
            let pm = match as_obj(pool) {
                Some(m) => m,
                None => continue,
            };
            let pid0 = str_or_empty(pm.get("id").unwrap_or(&Value::Null));
            let pid = py_strip(&pid0).to_string();
            if pid.is_empty() {
                continue;
            }
            if let Some(stale) = pm.get("stale").and_then(Value::as_bool) {
                has_pool_stale = true;
                if stale {
                    stale_pools.push(Value::String(pid.clone()));
                }
            }
            let name_raw = pm.get("name").cloned().unwrap_or(Value::Null);
            let pname = if truthy(&name_raw) { py_str(&name_raw) } else { pid.clone() };
            let buckets_raw = pm.get("buckets").cloned().unwrap_or(Value::Null);
            let bitems = if truthy(&buckets_raw) {
                collect_iter(&buckets_raw)?
            } else {
                Vec::new()
            };
            let mut buckets: Vec<Map<String, Value>> = Vec::new();
            for b in bitems.iter() {
                if let Some(m) = as_obj(b) {
                    buckets.push(m.clone());
                }
            }
            if buckets.is_empty() {
                continue;
            }
            let primary_key = format!("quota_{}", pid);
            let base_label = match source_base_meta(&primary_key) {
                Some(meta) => meta.0.to_string(),
                None => pname.clone(),
            };
            ensure_reg(&mut reg, &primary_key, base_label, "%", "AI");
            let left0 = to_float_turzx(buckets[0].get("left").unwrap_or(&Value::Null));
            data.insert(
                primary_key.clone(),
                match left0 {
                    Some(f) => encode_f64(f),
                    None => Value::Null,
                },
            );
            for b in buckets.iter() {
                let blabel0 = str_or_empty(b.get("label").unwrap_or(&Value::Null));
                let blabel = py_strip(&blabel0).to_string();
                let slug = slug_fn(&blabel);
                let k2 = format!("quota_{}_{}", pid, slug);
                let k2_label = match source_base_meta(&k2) {
                    Some(meta) => meta.0.to_string(),
                    None => {
                        let s = format!("{} {}", pname, blabel);
                        py_strip(&s).to_string()
                    }
                };
                ensure_reg(&mut reg, &k2, k2_label, "%", "AI");
                let left = to_float_turzx(b.get("left").unwrap_or(&Value::Null));
                data.insert(
                    k2,
                    match left {
                        Some(f) => encode_f64(f),
                        None => Value::Null,
                    },
                );
            }
        }
        if has_pool_stale {
            data.insert("quota_stale_pools".to_string(), Value::Array(stale_pools));
        }
    }

    state_set(state, "prev_net", dump_prev(&new_net));
    state_set(state, "prev_disk", dump_prev(&new_disk));
    state_ensure(state, "applied", Value::Null);
    Ok(Value::Array(vec![
        Value::Object(data),
        Value::Object(reg),
    ]))
}

pub fn eval(name: &str, args: &mut [Value]) -> Result<Value, Error> {
    let a = |i: usize| -> Value { args.get(i).cloned().unwrap_or(Value::Null) };
    match name {
        "ascii_fold" => ascii_fold(&a(0)),
        "panel_value" => panel_value(&a(0), &args.get(1).cloned().unwrap_or(Value::from(43))),
        "leakshield_keys" => leakshield_keys(&a(0)),
        "d5next_keys" => d5next_keys(&a(0)),
        "_key_parts" => {
            let (p, s, l) = key_parts(&a(0));
            Ok(Value::Array(vec![
                Value::String(p),
                Value::String(s),
                Value::String(l),
            ]))
        }
        "_raw_value" => Ok(raw_value(&a(0))),
        "find_water_key" => find_water_key(&a(0), &args.get(1).cloned().unwrap_or(Value::String("auto".into()))),
        "guess_unit" => Ok(Value::String(guess_unit(&a(0))?)),
        "norm_unit" => Ok(Value::String(norm_unit(&a(0), &args.get(1).cloned().unwrap_or(Value::Null))?)),
        "join_unit" => join_unit(&a(0), &a(1)),
        "format_value" => format_value(&a(0), &a(1), &a(2), &args.get(3).cloned().unwrap_or(Value::Null)),
        "_virtual" => virtual_impl(&a(0)),
        "SensorHub.read" => sensor_hub_read(&a(0)),
        "BasicSensors.read" => basic_sensors_read(&a(0)),
        "_hub_parts" => {
            let (p, s, l) = hub_parts(&a(0));
            Ok(Value::Array(vec![
                Value::String(p),
                Value::String(s),
                Value::String(l),
            ]))
        }
        "_hub_num" => Ok(hub_num(&a(0))),
        "_find_hub" => find_hub(
            &a(0),
            &a(1),
            &args.get(2).cloned().unwrap_or(Value::Null),
            &args.get(3).cloned().unwrap_or(Value::Null),
            truthy(&args.get(4).cloned().unwrap_or(Value::Bool(false))),
        ),
        "_water_temp_sources" => water_temp_sources(&a(0)),
        "_absorb_clock" => {
            if args.is_empty() {
                return err("TypeError");
            }
            let now = a(2);
            let data = a(1);
            absorb_clock(&mut args[0], &data, &now)
        }
        "_absorb_power" => {
            if args.is_empty() {
                return err("TypeError");
            }
            let now = a(2);
            let data = a(1);
            absorb_power(&mut args[0], &data, &now)
        }
        "_led_water_temp" => led_water_temp(&a(0), &a(1)),
        "_read_led_temp" => {
            if args.is_empty() {
                return err("TypeError");
            }
            let src = args.get(1).cloned().unwrap_or(Value::Null);
            let now = a(2);
            read_led_temp(&mut args[0], &src, &now)
        }
        "_read_fan_temps" => {
            if args.is_empty() {
                return err("TypeError");
            }
            let now = a(1);
            read_fan_temps(&mut args[0], &now)
        }
        "_water_tel" => water_tel(&a(0), &a(1)),
        "_update_water" => {
            if args.is_empty() {
                return err("TypeError");
            }
            let hub_arg = args.get(1).cloned().unwrap_or(Value::Null);
            let now = a(2);
            update_water_eval(&mut args[0], &hub_arg, &now)
        }
        "_connection_status" => {
            if args.is_empty() {
                return err("TypeError");
            }
            connection_status_eval(&mut args[0])
        }
        "get_telemetry" => {
            if args.is_empty() {
                return err("TypeError");
            }
            let now = a(1);
            get_telemetry(&mut args[0], &now)
        }
        "DataFeed.build" => {
            if args.is_empty() {
                return err("TypeError");
            }
            let raw = a(1);
            let now = a(2);
            datafeed_build(&mut args[0], &raw, &now)
        }
        _ => Err(Error::new("AttributeError", format!("hub khong co {name}"))),
    }
}
