//! Cau hinh + bo cuc man TURZX 5.2 (port phan cau hinh cua turzx_screen.py).
//! Khong port ve anh, phong chu, DataFeed, History, Runner.
//! Moi ham tra ve Value kieu JSON giong Python; dict giu thu tu khoa.

use crate::py::round as py_round;
use serde_json::{Map, Number, Value};
use std::sync::OnceLock;

/// Loi kieu Python: `kind` la ten lop (ValueError, TypeError, ...).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub kind: &'static str,
    pub msg: String,
}

impl Error {
    pub fn new(kind: &'static str, msg: impl Into<String>) -> Self {
        Error { kind, msg: msg.into() }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.msg)
    }
}

impl std::error::Error for Error {}

// ---------------------------------------------------------------- hang so --

const DEFAULT_VIDEO_NAME: &str = "bg_rog.h264";
const CANVAS_SIZES: [&str; 2] = ["landscape", "portrait"];
const FPS_MAX: i128 = 10;
const ROTATE_VALUES: [i128; 4] = [0, 90, 180, 270];
const BACKGROUND_TYPES: [&str; 4] = ["color", "image", "gif", "video"];
const FIT_VALUES: [&str; 3] = ["cover", "contain", "stretch"];
#[allow(dead_code)]
const TEMPLATE_REV: i128 = 4;
const LEGACY_TEMPLATE_IDS: [&str; 4] = ["goc", "tongquan", "game", "doc"];

// Du lieu nguon sinh tu Python (xem /delegate: khong go tay).
const RAW_TEMPLATES_JSON: &str = r####"{"goc":{"name":"Turzx Screen gốc","orient":"landscape","background":{"type":"video","value":"bg_rog.h264","fit":"cover"},"widgets":[{"id":"hdr_bg","type":"rect","x":424,"y":8,"w":432,"h":72,"z":0,"props":{"alpha":205,"radius":10}},{"id":"hdr_title","type":"text","x":440,"y":16,"w":160,"h":56,"z":1,"props":{"text":"PARODA","size":24,"font":"ChakraPetch-Bold"}},{"id":"hdr_clock","type":"clock","x":608,"y":16,"w":232,"h":56,"z":1,"props":{"size":46,"align":"right"}},{"id":"cpu_bg","type":"rect","x":16,"y":8,"w":392,"h":244,"z":0,"props":{"alpha":212,"radius":14}},{"id":"cpu_title","type":"text","x":32,"y":16,"w":360,"h":24,"z":1,"props":{"text":"CPU · AMD Ryzen 9 9950X3D","size":17,"color":"#c6d0e0"}},{"id":"cpu_temp","type":"value","x":32,"y":44,"w":208,"h":104,"z":1,"props":{"label":"NHIỆT ĐỘ","size":64,"label_size":14,"warn":80,"hot":90}},{"id":"cpu_gauge","type":"gauge","x":272,"y":44,"w":104,"h":96,"z":1,"props":{"show_label":false,"thickness":12,"warn":80,"hot":90}},{"id":"cpu_power","type":"value","x":248,"y":144,"w":144,"h":40,"z":1,"props":{"source":"cpu_power","label":"CÔNG SUẤT","size":22,"label_size":11,"align":"right"}},{"id":"cpu_load","type":"bar","x":32,"y":192,"w":360,"h":48,"z":1,"props":{"label":"TẢI CPU","thickness":12,"warn":95,"decimals":1}},{"id":"ram_bg","type":"rect","x":16,"y":260,"w":392,"h":232,"z":0,"props":{"alpha":212,"radius":14}},{"id":"ram_title","type":"text","x":32,"y":268,"w":360,"h":24,"z":1,"props":{"text":"RAM · 2 thanh DDR5","size":17,"color":"#c6d0e0"}},{"id":"ram_temp","type":"value","x":32,"y":296,"w":200,"h":84,"z":1,"props":{"source":"ram_temp","label":"NHIỆT ĐỘ","size":50,"label_size":14,"warn":55,"hot":70}},{"id":"ram_used","type":"value","x":248,"y":296,"w":144,"h":84,"z":1,"props":{"source":"ram_used_gb","label":"ĐÃ DÙNG","size":28,"label_size":12,"align":"right"}},{"id":"ram_t1","type":"value","x":32,"y":388,"w":160,"h":56,"z":1,"props":{"source":"ram_temp_1","label":"Thanh 1","size":24,"label_size":12,"warn":55,"hot":70}},{"id":"ram_t2","type":"value","x":208,"y":388,"w":184,"h":56,"z":1,"props":{"source":"ram_temp_2","label":"Thanh 2","size":24,"label_size":12,"align":"right","warn":55,"hot":70}},{"id":"ram_load","type":"bar","x":32,"y":452,"w":360,"h":24,"z":1,"props":{"source":"ram_load","show_label":false,"show_value":false,"color":"#8b5cf6"}},{"id":"gpu_bg","type":"rect","x":872,"y":8,"w":392,"h":244,"z":0,"props":{"alpha":212,"radius":14}},{"id":"gpu_title","type":"text","x":888,"y":16,"w":360,"h":24,"z":1,"props":{"text":"GPU · ROG Astral RTX 5080","size":17,"color":"#c6d0e0"}},{"id":"gpu_temp","type":"value","x":888,"y":44,"w":208,"h":104,"z":1,"props":{"source":"gpu_temp","label":"NHIỆT ĐỘ","size":64,"label_size":14,"warn":75,"hot":83}},{"id":"gpu_gauge","type":"gauge","x":1128,"y":44,"w":104,"h":96,"z":1,"props":{"source":"gpu_temp","show_label":false,"thickness":12,"warn":75,"hot":83}},{"id":"gpu_power","type":"value","x":1104,"y":144,"w":144,"h":40,"z":1,"props":{"source":"gpu_power","label":"CÔNG SUẤT","size":22,"label_size":11,"align":"right"}},{"id":"gpu_load","type":"bar","x":888,"y":192,"w":168,"h":48,"z":1,"props":{"source":"gpu_load","label":"TẢI GPU","thickness":12,"warn":95,"decimals":1}},{"id":"gpu_vram","type":"bar","x":1080,"y":192,"w":168,"h":48,"z":1,"props":{"source":"gpu_vram","label":"VRAM","thickness":12,"color":"#8b5cf6"}},{"id":"ssd_bg","type":"rect","x":872,"y":260,"w":392,"h":232,"z":0,"props":{"alpha":212,"radius":14}},{"id":"ssd_title","type":"text","x":888,"y":268,"w":360,"h":24,"z":1,"props":{"text":"SSD","size":17,"color":"#c6d0e0"}},{"id":"ssd0","type":"value","x":888,"y":300,"w":168,"h":76,"z":1,"props":{"source":"disk_0_temp","label":"SSD 1","decimals":0,"size":30,"label_size":12,"warn":60,"hot":70}},{"id":"ssd1","type":"value","x":1080,"y":300,"w":168,"h":76,"z":1,"props":{"source":"disk_1_temp","label":"SSD 2","decimals":0,"size":30,"label_size":12,"warn":60,"hot":70}},{"id":"ssd2","type":"value","x":888,"y":392,"w":168,"h":76,"z":1,"props":{"source":"disk_2_temp","label":"SSD 3","decimals":0,"size":30,"label_size":12,"warn":60,"hot":70}},{"id":"ssd3","type":"value","x":1080,"y":392,"w":168,"h":76,"z":1,"props":{"source":"disk_3_temp","label":"SSD 4","decimals":0,"size":30,"label_size":12,"warn":60,"hot":70}},{"id":"water_bg","type":"rect","x":424,"y":364,"w":432,"h":128,"z":0,"props":{"alpha":212,"radius":14}},{"id":"water_title","type":"text","x":440,"y":372,"w":192,"h":24,"z":1,"props":{"text":"NƯỚC","size":16,"font":"ChakraPetch-Bold","color":"#8491a6"}},{"id":"water_temp","type":"value","x":440,"y":400,"w":192,"h":84,"z":1,"props":{"source":"water_temp","label":"NHIỆT ĐỘ NƯỚC","size":50,"label_size":12,"warn":38,"hot":42}},{"id":"pump","type":"value","x":648,"y":376,"w":192,"h":52,"z":1,"props":{"source":"pump_rpm","label":"BƠM","decimals":0,"size":26,"label_size":12,"align":"right"}},{"id":"flow","type":"value","x":648,"y":436,"w":192,"h":48,"z":1,"props":{"source":"water_flow","label":"LƯU LƯỢNG","size":22,"label_size":12,"align":"right"}},{"id":"quota_bg","type":"rect","x":16,"y":504,"w":1248,"h":200,"z":0,"props":{"alpha":212,"radius":14}},{"id":"q_hdr","type":"text","x":32,"y":514,"w":104,"h":22,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#8491a6","letter_spacing":1}},{"id":"q_h5","type":"text","x":148,"y":514,"w":539,"h":22,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#94a3b8","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":709,"y":514,"w":539,"h":22,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#94a3b8","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":32,"y":542,"w":104,"h":27,"z":1,"props":{"text":"Claude","size":18,"font":"BeVietnamPro-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":148,"y":542,"w":473,"h":27,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"segments":20,"thickness":13,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":629,"y":542,"w":58,"h":27,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":709,"y":542,"w":473,"h":27,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"segments":20,"thickness":13,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":1190,"y":542,"w":58,"h":27,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":32,"y":573,"w":104,"h":27,"z":1,"props":{"text":"GPT Plus","size":18,"font":"BeVietnamPro-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":148,"y":573,"w":473,"h":27,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"segments":20,"thickness":13,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":629,"y":573,"w":58,"h":27,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":709,"y":573,"w":473,"h":27,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"segments":20,"thickness":13,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":1190,"y":573,"w":58,"h":27,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":32,"y":604,"w":104,"h":27,"z":1,"props":{"text":"GPT Biz","size":18,"font":"BeVietnamPro-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":148,"y":604,"w":473,"h":27,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"segments":20,"thickness":13,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":629,"y":604,"w":58,"h":27,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":709,"y":604,"w":473,"h":27,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"segments":20,"thickness":13,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":1190,"y":604,"w":58,"h":27,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":32,"y":635,"w":104,"h":27,"z":1,"props":{"text":"Gemini","size":18,"font":"BeVietnamPro-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":148,"y":635,"w":473,"h":27,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"segments":20,"thickness":13,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":629,"y":635,"w":58,"h":27,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":709,"y":635,"w":473,"h":27,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"segments":20,"thickness":13,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":1190,"y":635,"w":58,"h":27,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":32,"y":666,"w":104,"h":27,"z":1,"props":{"text":"DeepSeek","size":18,"font":"BeVietnamPro-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":148,"y":666,"w":473,"h":27,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"segments":20,"thickness":13,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":629,"y":666,"w":58,"h":27,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":709,"y":666,"w":473,"h":27,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"segments":20,"thickness":13,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":1190,"y":666,"w":58,"h":27,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}],"template":"goc","rev":4},"tongquan":{"name":"Tổng quan hệ thống","orient":"landscape","background":{"type":"color","value":"#05070c","fit":"cover"},"widgets":[{"id":"hdr_bg","type":"rect","x":16,"y":16,"w":1248,"h":64,"z":0,"props":{"alpha":200,"radius":12}},{"id":"title","type":"text","x":40,"y":24,"w":480,"h":48,"z":1,"props":{"text":"TỔNG QUAN HỆ THỐNG","size":28,"font":"ChakraPetch-Bold"}},{"id":"fps","type":"value","x":544,"y":24,"w":192,"h":48,"z":1,"props":{"source":"fps","label":"FPS","decimals":0,"size":34,"label_size":12,"color":"#3fb950","align":"center"}},{"id":"clock","type":"clock","x":920,"y":24,"w":320,"h":48,"z":1,"props":{"format":"%H:%M:%S","size":38,"align":"right"}},{"id":"cpu_gauge","type":"gauge","x":36,"y":92,"w":240,"h":240,"z":1,"props":{"label":"CPU","thickness":20,"warn":80,"hot":90,"decimals":1}},{"id":"gpu_gauge","type":"gauge","x":320,"y":92,"w":240,"h":240,"z":1,"props":{"source":"gpu_temp","label":"GPU","thickness":20,"warn":75,"hot":83,"decimals":1}},{"id":"ram_gauge","type":"gauge","x":604,"y":92,"w":240,"h":240,"z":1,"props":{"source":"ram_load","label":"RAM","thickness":20,"color":"#8b5cf6"}},{"id":"side_bg","type":"rect","x":888,"y":92,"w":376,"h":240,"z":0,"props":{"alpha":190,"radius":12}},{"id":"cpu_load","type":"value","x":904,"y":100,"w":168,"h":52,"z":1,"props":{"source":"cpu_load","label":"TẢI CPU","size":23,"label_size":12}},{"id":"gpu_load","type":"value","x":1080,"y":100,"w":168,"h":52,"z":1,"props":{"source":"gpu_load","label":"TẢI GPU","size":23,"label_size":12,"align":"right"}},{"id":"cpu_power","type":"value","x":904,"y":156,"w":168,"h":52,"z":1,"props":{"source":"cpu_power","label":"CPU W","size":23,"label_size":12}},{"id":"gpu_power","type":"value","x":1080,"y":156,"w":168,"h":52,"z":1,"props":{"source":"gpu_power","label":"GPU W","size":23,"label_size":12,"align":"right"}},{"id":"cpu_clock","type":"value","x":904,"y":212,"w":168,"h":52,"z":1,"props":{"source":"cpu_clock","label":"CPU MHz","decimals":0,"size":22,"label_size":12}},{"id":"gpu_clock","type":"value","x":1080,"y":212,"w":168,"h":52,"z":1,"props":{"source":"gpu_clock","label":"GPU MHz","decimals":0,"size":22,"label_size":12,"align":"right"}},{"id":"ram_temp","type":"value","x":904,"y":268,"w":168,"h":52,"z":1,"props":{"source":"ram_temp","label":"NHIỆT RAM","size":22,"label_size":12,"warn":55,"hot":70}},{"id":"ram_used","type":"value","x":1080,"y":268,"w":168,"h":52,"z":1,"props":{"source":"ram_used_gb","label":"RAM DÙNG","size":22,"label_size":12,"align":"right"}},{"id":"water_bg","type":"rect","x":16,"y":344,"w":312,"h":128,"z":0,"props":{"alpha":190,"radius":12}},{"id":"water_temp","type":"value","x":32,"y":356,"w":136,"h":104,"z":1,"props":{"source":"water_temp","label":"NƯỚC","size":40,"label_size":12,"warn":38,"hot":42}},{"id":"pump","type":"value","x":176,"y":356,"w":136,"h":48,"z":1,"props":{"source":"pump_rpm","label":"BƠM","decimals":0,"size":22,"label_size":12,"align":"right"}},{"id":"flow","type":"value","x":176,"y":412,"w":136,"h":48,"z":1,"props":{"source":"water_flow","label":"LƯU LƯỢNG","size":20,"label_size":12,"align":"right"}},{"id":"fans_bg","type":"rect","x":344,"y":344,"w":400,"h":128,"z":0,"props":{"alpha":190,"radius":12}},{"id":"fan0","type":"value","x":360,"y":356,"w":88,"h":48,"z":1,"props":{"source":"fan_0","label":"Fan 1","decimals":0,"size":20,"label_size":11}},{"id":"fan1","type":"value","x":456,"y":356,"w":88,"h":48,"z":1,"props":{"source":"fan_1","label":"Fan 2","decimals":0,"size":20,"label_size":11}},{"id":"fan2","type":"value","x":552,"y":356,"w":88,"h":48,"z":1,"props":{"source":"fan_2","label":"Fan 3","decimals":0,"size":20,"label_size":11}},{"id":"fan3","type":"value","x":648,"y":356,"w":88,"h":48,"z":1,"props":{"source":"fan_3","label":"Fan 4","decimals":0,"size":20,"label_size":11}},{"id":"fan4","type":"value","x":360,"y":412,"w":88,"h":48,"z":1,"props":{"source":"fan_4","label":"Fan 5","decimals":0,"size":20,"label_size":11}},{"id":"fan5","type":"value","x":456,"y":412,"w":88,"h":48,"z":1,"props":{"source":"fan_5","label":"Fan 6","decimals":0,"size":20,"label_size":11}},{"id":"fan6","type":"value","x":552,"y":412,"w":88,"h":48,"z":1,"props":{"source":"fan_6","label":"Fan 7","decimals":0,"size":20,"label_size":11}},{"id":"pump_pwm","type":"value","x":648,"y":412,"w":88,"h":48,"z":1,"props":{"source":"pump_pwm","label":"Bơm PWM","decimals":0,"size":20,"label_size":11}},{"id":"disk_bg","type":"rect","x":760,"y":344,"w":504,"h":128,"z":0,"props":{"alpha":190,"radius":12}},{"id":"ssd0","type":"value","x":776,"y":356,"w":112,"h":48,"z":1,"props":{"source":"disk_0_temp","label":"SSD 1","decimals":0,"size":22,"label_size":11,"warn":60,"hot":70}},{"id":"ssd1","type":"value","x":896,"y":356,"w":112,"h":48,"z":1,"props":{"source":"disk_1_temp","label":"SSD 2","decimals":0,"size":22,"label_size":11,"warn":60,"hot":70}},{"id":"ssd2","type":"value","x":1016,"y":356,"w":112,"h":48,"z":1,"props":{"source":"disk_2_temp","label":"SSD 3","decimals":0,"size":22,"label_size":11,"warn":60,"hot":70}},{"id":"ssd3","type":"value","x":1136,"y":356,"w":112,"h":48,"z":1,"props":{"source":"disk_3_temp","label":"SSD 4","decimals":0,"size":22,"label_size":11,"warn":60,"hot":70}},{"id":"disk_read","type":"value","x":776,"y":412,"w":224,"h":48,"z":1,"props":{"source":"disk_read","label":"ĐỌC Ổ ĐĨA","size":20,"label_size":11}},{"id":"disk_write","type":"value","x":1016,"y":412,"w":232,"h":48,"z":1,"props":{"source":"disk_write","label":"GHI Ổ ĐĨA","size":20,"label_size":11,"align":"right"}},{"id":"graph_cpu","type":"graph","x":16,"y":484,"w":336,"h":220,"z":1,"props":{"label":"CPU 60s","unit":"°C"}},{"id":"graph_gpu","type":"graph","x":368,"y":484,"w":336,"h":220,"z":1,"props":{"source":"gpu_temp","label":"GPU 60s","color":"#3fb950","unit":"°C"}},{"id":"quota_bg","type":"rect","x":720,"y":484,"w":544,"h":220,"z":0,"props":{"alpha":190,"radius":12}},{"id":"q_hdr","type":"text","x":736,"y":496,"w":96,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#8491a6","letter_spacing":1}},{"id":"q_h5","type":"text","x":842,"y":496,"w":195,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#94a3b8","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":1053,"y":496,"w":195,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#94a3b8","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":736,"y":527,"w":96,"h":28,"z":1,"props":{"text":"Claude","size":17,"font":"BeVietnamPro-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":842,"y":527,"w":133,"h":28,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":983,"y":527,"w":54,"h":28,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":17,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":1053,"y":527,"w":133,"h":28,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":1194,"y":527,"w":54,"h":28,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":17,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":736,"y":561,"w":96,"h":28,"z":1,"props":{"text":"GPT Plus","size":17,"font":"BeVietnamPro-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":842,"y":561,"w":133,"h":28,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":983,"y":561,"w":54,"h":28,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":17,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":1053,"y":561,"w":133,"h":28,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":1194,"y":561,"w":54,"h":28,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":17,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":736,"y":595,"w":96,"h":28,"z":1,"props":{"text":"GPT Biz","size":17,"font":"BeVietnamPro-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":842,"y":595,"w":133,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":983,"y":595,"w":54,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":17,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":1053,"y":595,"w":133,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":1194,"y":595,"w":54,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":17,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":736,"y":629,"w":96,"h":28,"z":1,"props":{"text":"Gemini","size":17,"font":"BeVietnamPro-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":842,"y":629,"w":133,"h":28,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":983,"y":629,"w":54,"h":28,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":17,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":1053,"y":629,"w":133,"h":28,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":1194,"y":629,"w":54,"h":28,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":17,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":736,"y":663,"w":96,"h":28,"z":1,"props":{"text":"DeepSeek","size":17,"font":"BeVietnamPro-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":842,"y":663,"w":133,"h":28,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":983,"y":663,"w":54,"h":28,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":17,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":1053,"y":663,"w":133,"h":28,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":1194,"y":663,"w":54,"h":28,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":17,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}],"template":"tongquan","rev":4},"game":{"name":"Game / FPS","orient":"landscape","background":{"type":"color","value":"#05070c","fit":"cover"},"widgets":[{"id":"title","type":"text","x":32,"y":16,"w":424,"h":48,"z":1,"props":{"text":"GAME / FPS","size":30,"font":"ChakraPetch-Bold"}},{"id":"clock","type":"clock","x":920,"y":16,"w":328,"h":48,"z":1,"props":{"size":38,"align":"right"}},{"id":"fps","type":"value","x":32,"y":72,"w":496,"h":192,"z":1,"props":{"source":"fps","label":"FPS","decimals":0,"size":146,"label_size":22,"color":"#3fb950"}},{"id":"fps_graph","type":"graph","x":32,"y":280,"w":496,"h":192,"z":1,"props":{"source":"fps","label":"FPS 60s","auto_range":false,"max":240,"color":"#3fb950","decimals":0}},{"id":"gpu_bg","type":"rect","x":552,"y":80,"w":344,"h":392,"z":0,"props":{"alpha":190,"radius":14}},{"id":"gpu_temp","type":"value","x":576,"y":92,"w":296,"h":124,"z":1,"props":{"source":"gpu_temp","label":"GPU","size":84,"warn":75,"hot":83}},{"id":"gpu_load","type":"bar","x":576,"y":224,"w":296,"h":56,"z":1,"props":{"source":"gpu_load","label":"TẢI GPU","thickness":14,"warn":95,"decimals":1}},{"id":"gpu_vram","type":"bar","x":576,"y":288,"w":296,"h":56,"z":1,"props":{"source":"gpu_vram","label":"VRAM","thickness":14,"color":"#8b5cf6"}},{"id":"gpu_power","type":"value","x":576,"y":356,"w":144,"h":88,"z":1,"props":{"source":"gpu_power","label":"CÔNG SUẤT","size":28,"label_size":12}},{"id":"gpu_clock","type":"value","x":728,"y":356,"w":144,"h":88,"z":1,"props":{"source":"gpu_clock","label":"XUNG NHỊP","decimals":0,"size":22,"label_size":12,"align":"right"}},{"id":"cpu_bg","type":"rect","x":920,"y":80,"w":328,"h":392,"z":0,"props":{"alpha":190,"radius":14}},{"id":"cpu_temp","type":"value","x":944,"y":92,"w":280,"h":124,"z":1,"props":{"label":"CPU","size":84,"warn":80,"hot":90}},{"id":"cpu_load","type":"bar","x":944,"y":224,"w":280,"h":56,"z":1,"props":{"label":"TẢI CPU","thickness":14,"warn":95,"decimals":1}},{"id":"cpu_power","type":"value","x":944,"y":288,"w":136,"h":78,"z":1,"props":{"source":"cpu_power","label":"CÔNG SUẤT","size":26,"label_size":12}},{"id":"cpu_clock","type":"value","x":1088,"y":288,"w":136,"h":78,"z":1,"props":{"source":"cpu_clock","label":"XUNG NHỊP","decimals":0,"size":20,"label_size":12,"align":"right"}},{"id":"ram_load","type":"value","x":944,"y":374,"w":136,"h":78,"z":1,"props":{"source":"ram_load","label":"RAM","size":26,"label_size":12}},{"id":"ram_temp","type":"value","x":1088,"y":374,"w":136,"h":78,"z":1,"props":{"source":"ram_temp","label":"NHIỆT RAM","size":26,"label_size":12,"align":"right","warn":55,"hot":70}},{"id":"quota_bg","type":"rect","x":32,"y":484,"w":552,"h":220,"z":0,"props":{"alpha":190,"radius":12}},{"id":"q_hdr","type":"text","x":48,"y":496,"w":96,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#8491a6","letter_spacing":1}},{"id":"q_h5","type":"text","x":154,"y":496,"w":199,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#94a3b8","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":369,"y":496,"w":199,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#94a3b8","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":48,"y":527,"w":96,"h":28,"z":1,"props":{"text":"Claude","size":17,"font":"BeVietnamPro-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":154,"y":527,"w":137,"h":28,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":299,"y":527,"w":54,"h":28,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":17,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":369,"y":527,"w":137,"h":28,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":514,"y":527,"w":54,"h":28,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":17,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":48,"y":561,"w":96,"h":28,"z":1,"props":{"text":"GPT Plus","size":17,"font":"BeVietnamPro-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":154,"y":561,"w":137,"h":28,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":299,"y":561,"w":54,"h":28,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":17,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":369,"y":561,"w":137,"h":28,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":514,"y":561,"w":54,"h":28,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":17,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":48,"y":595,"w":96,"h":28,"z":1,"props":{"text":"GPT Biz","size":17,"font":"BeVietnamPro-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":154,"y":595,"w":137,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":299,"y":595,"w":54,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":17,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":369,"y":595,"w":137,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":514,"y":595,"w":54,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":17,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":48,"y":629,"w":96,"h":28,"z":1,"props":{"text":"Gemini","size":17,"font":"BeVietnamPro-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":154,"y":629,"w":137,"h":28,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":299,"y":629,"w":54,"h":28,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":17,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":369,"y":629,"w":137,"h":28,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":514,"y":629,"w":54,"h":28,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":17,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":48,"y":663,"w":96,"h":28,"z":1,"props":{"text":"DeepSeek","size":17,"font":"BeVietnamPro-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":154,"y":663,"w":137,"h":28,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":299,"y":663,"w":54,"h":28,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":17,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":369,"y":663,"w":137,"h":28,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":514,"y":663,"w":54,"h":28,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":17,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"graph_cpu","type":"graph","x":600,"y":484,"w":316,"h":220,"z":1,"props":{"label":"CPU 60s","unit":"°C"}},{"id":"graph_gpu","type":"graph","x":932,"y":484,"w":316,"h":220,"z":1,"props":{"source":"gpu_temp","label":"GPU 60s","color":"#3fb950","unit":"°C"}}],"template":"game","rev":4},"doc":{"name":"Dọc 720×1280","orient":"portrait","background":{"type":"color","value":"#05070c","fit":"cover"},"widgets":[{"id":"hdr_bg","type":"rect","x":24,"y":24,"w":672,"h":104,"z":0,"props":{"alpha":210,"radius":14}},{"id":"title","type":"text","x":48,"y":32,"w":224,"h":48,"z":1,"props":{"text":"ASTRYX","size":30,"font":"ChakraPetch-Bold"}},{"id":"date","type":"clock","x":48,"y":80,"w":224,"h":32,"z":1,"props":{"format":"%d/%m/%Y","size":18,"color":"#8491a6","font":"BeVietnamPro-Regular"}},{"id":"clock","type":"clock","x":296,"y":32,"w":376,"h":80,"z":1,"props":{"format":"%H:%M:%S","size":48,"align":"right"}},{"id":"cpu_gauge","type":"gauge","x":48,"y":140,"w":276,"h":276,"z":1,"props":{"label":"CPU","thickness":22,"warn":80,"hot":90,"decimals":1}},{"id":"gpu_gauge","type":"gauge","x":396,"y":140,"w":276,"h":276,"z":1,"props":{"source":"gpu_temp","label":"GPU","thickness":22,"warn":75,"hot":83,"decimals":1}},{"id":"cpu_load","type":"value","x":40,"y":428,"w":304,"h":76,"z":1,"props":{"source":"cpu_load","label":"TẢI CPU","size":34,"label_size":14}},{"id":"cpu_power","type":"value","x":376,"y":428,"w":304,"h":76,"z":1,"props":{"source":"cpu_power","label":"CÔNG SUẤT CPU","size":34,"label_size":14,"align":"right"}},{"id":"ram_load","type":"value","x":40,"y":512,"w":304,"h":76,"z":1,"props":{"source":"ram_load","label":"TẢI RAM","size":34,"label_size":14}},{"id":"ram_used","type":"value","x":376,"y":512,"w":304,"h":76,"z":1,"props":{"source":"ram_used_gb","label":"RAM ĐÃ DÙNG","size":34,"label_size":14,"align":"right"}},{"id":"ram_bar","type":"bar","x":40,"y":596,"w":640,"h":22,"z":1,"props":{"source":"ram_load","show_label":false,"show_value":false,"color":"#8b5cf6"}},{"id":"water_bg","type":"rect","x":24,"y":632,"w":672,"h":128,"z":0,"props":{"alpha":190,"radius":12}},{"id":"water_temp","type":"value","x":48,"y":644,"w":216,"h":104,"z":1,"props":{"source":"water_temp","label":"NƯỚC","size":52,"label_size":14,"warn":38,"hot":42}},{"id":"pump","type":"value","x":280,"y":660,"w":192,"h":72,"z":1,"props":{"source":"pump_rpm","label":"BƠM","decimals":0,"size":26,"label_size":12}},{"id":"flow","type":"value","x":480,"y":660,"w":192,"h":72,"z":1,"props":{"source":"water_flow","label":"LƯU LƯỢNG","size":24,"label_size":12,"align":"right"}},{"id":"fans_bg","type":"rect","x":24,"y":776,"w":672,"h":200,"z":0,"props":{"alpha":190,"radius":12}},{"id":"fan0","type":"value","x":48,"y":792,"w":144,"h":72,"z":1,"props":{"source":"fan_0","label":"Fan 1","decimals":0,"size":22,"label_size":12}},{"id":"fan1","type":"value","x":208,"y":792,"w":144,"h":72,"z":1,"props":{"source":"fan_1","label":"Fan 2","decimals":0,"size":22,"label_size":12}},{"id":"fan2","type":"value","x":368,"y":792,"w":144,"h":72,"z":1,"props":{"source":"fan_2","label":"Fan 3","decimals":0,"size":22,"label_size":12}},{"id":"fan3","type":"value","x":528,"y":792,"w":144,"h":72,"z":1,"props":{"source":"fan_3","label":"Fan 4","decimals":0,"size":22,"label_size":12}},{"id":"fan4","type":"value","x":48,"y":880,"w":144,"h":72,"z":1,"props":{"source":"fan_4","label":"Fan 5","decimals":0,"size":22,"label_size":12}},{"id":"fan5","type":"value","x":208,"y":880,"w":144,"h":72,"z":1,"props":{"source":"fan_5","label":"Fan 6","decimals":0,"size":22,"label_size":12}},{"id":"fan6","type":"value","x":368,"y":880,"w":144,"h":72,"z":1,"props":{"source":"fan_6","label":"Fan 7","decimals":0,"size":22,"label_size":12}},{"id":"pump_pwm","type":"value","x":528,"y":880,"w":144,"h":72,"z":1,"props":{"source":"pump_pwm","label":"PWM Bơm","decimals":0,"size":22,"label_size":12}},{"id":"quota_bg","type":"rect","x":24,"y":992,"w":672,"h":264,"z":0,"props":{"alpha":190,"radius":12}},{"id":"q_hdr","type":"text","x":40,"y":1004,"w":104,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#8491a6","letter_spacing":1}},{"id":"q_h5","type":"text","x":156,"y":1004,"w":251,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#94a3b8","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":429,"y":1004,"w":251,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#94a3b8","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":40,"y":1036,"w":104,"h":35,"z":1,"props":{"text":"Claude","size":18,"font":"BeVietnamPro-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":156,"y":1036,"w":185,"h":35,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":349,"y":1036,"w":58,"h":35,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":429,"y":1036,"w":185,"h":35,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":622,"y":1036,"w":58,"h":35,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":40,"y":1079,"w":104,"h":35,"z":1,"props":{"text":"GPT Plus","size":18,"font":"BeVietnamPro-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":156,"y":1079,"w":185,"h":35,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":349,"y":1079,"w":58,"h":35,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":429,"y":1079,"w":185,"h":35,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":622,"y":1079,"w":58,"h":35,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":40,"y":1122,"w":104,"h":35,"z":1,"props":{"text":"GPT Biz","size":18,"font":"BeVietnamPro-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":156,"y":1122,"w":185,"h":35,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":349,"y":1122,"w":58,"h":35,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":429,"y":1122,"w":185,"h":35,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":622,"y":1122,"w":58,"h":35,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":40,"y":1165,"w":104,"h":35,"z":1,"props":{"text":"Gemini","size":18,"font":"BeVietnamPro-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":156,"y":1165,"w":185,"h":35,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":349,"y":1165,"w":58,"h":35,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":429,"y":1165,"w":185,"h":35,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":622,"y":1165,"w":58,"h":35,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":40,"y":1208,"w":104,"h":35,"z":1,"props":{"text":"DeepSeek","size":18,"font":"BeVietnamPro-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":156,"y":1208,"w":185,"h":35,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":349,"y":1208,"w":58,"h":35,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":429,"y":1208,"w":185,"h":35,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":622,"y":1208,"w":58,"h":35,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}],"template":"doc","rev":4},"rog":{"name":"ROG Đỏ Đen","orient":"landscape","background":{"type":"image","value":"bg/rog_strix_l.png","fit":"cover"},"widgets":[{"id":"hdr_tag","type":"rect","x":16,"y":16,"w":336,"h":60,"z":0,"props":{"fill":"#e30019","fill2":"#8f0012","gradient":"horizontal","alpha":238,"skew":18,"outline":"#ff3b52","glow":3}},{"id":"rog_brand","type":"text","x":38,"y":22,"w":290,"h":48,"z":1,"props":{"text":"ROG // ASTRYX","size":26,"font":"ChakraPetch-Bold","color":"#ffffff","glow":2,"glow_color":"#ff0a2b","letter_spacing":3}},{"id":"hdr_mid","type":"rect","x":368,"y":16,"w":616,"h":60,"z":0,"props":{"fill":"#120a0d","fill2":"#1c0e14","gradient":"horizontal","alpha":225,"chamfer":12,"chamfer_corners":"tr_bl","outline":"#6e1424","accent_line":"bottom"}},{"id":"rog_rig","type":"text","x":388,"y":24,"w":380,"h":44,"z":1,"props":{"text":"X870E GLACIAL | ASTRAL 5080","size":15,"font":"ChakraPetch-SemiBold","color":"#c9b3b8","letter_spacing":2}},{"id":"rog_fps","type":"value","x":784,"y":20,"w":180,"h":52,"z":1,"props":{"source":"fps","label":"FPS","decimals":0,"size":30,"label_size":11,"color":"#ff0a2b","label_color":"#a38d93","align":"right","glow":2}},{"id":"hdr_clk","type":"rect","x":1000,"y":16,"w":264,"h":60,"z":0,"props":{"fill":"#140b0e","alpha":232,"skew":18,"outline":"#ff0a2b","border_width":2,"glow":3}},{"id":"rog_clock","type":"clock","x":1020,"y":20,"w":224,"h":52,"z":1,"props":{"size":42,"color":"#f8fafc","align":"center"}},{"id":"cpu_bg","type":"rect","x":16,"y":92,"w":616,"h":352,"z":0,"props":{"fill":"#120a0e","fill2":"#1c0d14","gradient":"diagonal","alpha":228,"chamfer":20,"chamfer_corners":"tl_br","outline":"#ff0a2b","border_width":2,"glow":3,"pattern":"stripes","pattern_color":"#ff0a2b","pattern_alpha":13,"pattern_spacing":16,"accent_line":"top"}},{"id":"cpu_hdr","type":"text","x":40,"y":108,"w":420,"h":26,"z":1,"props":{"text":"CPU // RYZEN 9 9950X3D","size":17,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":2}},{"id":"cpu_temp","type":"value","x":40,"y":142,"w":336,"h":126,"z":1,"props":{"label":"NHIỆT ĐỘ CPU","size":86,"label_size":14,"color":"#ffffff","label_color":"#a89298","warn":80,"hot":90,"hot_color":"#ff0a2b","glow":2}},{"id":"cpu_gauge","type":"gauge","x":404,"y":138,"w":200,"h":200,"z":1,"props":{"label":"CPU °C","min":20,"style":"segments","glow":3,"color":"#ff0a2b","track":"#2c141c","warn":80,"hot":90}},{"id":"cpu_load","type":"bar","x":40,"y":276,"w":340,"h":62,"z":1,"props":{"label":"TẢI CPU","style":"segments","segments":18,"skew":8,"thickness":14,"color":"#ff0a2b","track":"#2c141c","warn":85,"hot":95,"decimals":1,"label_size":13,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"cpu_power","type":"value","x":40,"y":350,"w":140,"h":78,"z":1,"props":{"source":"cpu_power","label":"CÔNG SUẤT","size":30,"label_size":12,"label_color":"#a89298"}},{"id":"cpu_clock","type":"value","x":188,"y":350,"w":152,"h":78,"z":1,"props":{"source":"cpu_clock","label":"XUNG NHỊP","decimals":0,"size":28,"label_size":12,"label_color":"#a89298"}},{"id":"ram_used","type":"value","x":348,"y":350,"w":132,"h":78,"z":1,"props":{"source":"ram_used_gb","label":"RAM DÙNG","size":28,"label_size":12,"color":"#e2e8f0","label_color":"#a89298","align":"right"}},{"id":"ram_temp","type":"value","x":488,"y":350,"w":120,"h":78,"z":1,"props":{"source":"ram_temp","label":"NHIỆT RAM","size":28,"label_size":12,"color":"#ff6b7d","label_color":"#a89298","align":"right","warn":55,"hot":70}},{"id":"gpu_bg","type":"rect","x":648,"y":92,"w":616,"h":352,"z":0,"props":{"fill":"#120a0e","fill2":"#1c0d14","gradient":"diagonal","alpha":228,"chamfer":20,"chamfer_corners":"tr_bl","outline":"#ff0a2b","border_width":2,"glow":3,"pattern":"stripes","pattern_color":"#ff0a2b","pattern_alpha":13,"pattern_spacing":16,"accent_line":"top"}},{"id":"gpu_hdr","type":"text","x":672,"y":108,"w":440,"h":26,"z":1,"props":{"text":"GPU // ROG ASTRAL RTX 5080","size":17,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":2}},{"id":"gpu_temp","type":"value","x":672,"y":142,"w":336,"h":126,"z":1,"props":{"source":"gpu_temp","label":"NHIỆT ĐỘ GPU","size":86,"label_size":14,"color":"#ffffff","label_color":"#a89298","warn":75,"hot":83,"hot_color":"#ff0a2b","glow":2}},{"id":"gpu_gauge","type":"gauge","x":1036,"y":138,"w":200,"h":200,"z":1,"props":{"source":"gpu_temp","label":"GPU °C","min":20,"style":"segments","glow":3,"color":"#ff0a2b","track":"#2c141c","warn":75,"hot":83}},{"id":"gpu_load","type":"bar","x":672,"y":276,"w":166,"h":62,"z":1,"props":{"source":"gpu_load","label":"TẢI GPU","style":"segments","segments":10,"skew":6,"thickness":14,"color":"#ff0a2b","track":"#2c141c","warn":95,"label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"gpu_vram","type":"bar","x":848,"y":276,"w":166,"h":62,"z":1,"props":{"source":"gpu_vram","label":"VRAM","style":"segments","segments":10,"skew":6,"thickness":14,"color":"#ff5c72","track":"#2c141c","label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"gpu_power","type":"value","x":672,"y":350,"w":180,"h":78,"z":1,"props":{"source":"gpu_power","label":"CÔNG SUẤT","size":30,"label_size":12,"label_color":"#a89298"}},{"id":"gpu_clock","type":"value","x":864,"y":350,"w":180,"h":78,"z":1,"props":{"source":"gpu_clock","label":"XUNG GPU","decimals":0,"size":28,"label_size":12,"label_color":"#a89298"}},{"id":"ram_load","type":"bar","x":1052,"y":358,"w":188,"h":62,"z":1,"props":{"source":"ram_load","label":"TẢI RAM","style":"segments","segments":10,"skew":6,"thickness":12,"color":"#ff3b52","track":"#2c141c","label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"wat_bg","type":"rect","x":16,"y":460,"w":296,"h":244,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":14,"chamfer_corners":"bl","outline":"#7d1828","accent_line":"left"}},{"id":"wat_hdr","type":"text","x":34,"y":472,"w":260,"h":24,"z":1,"props":{"text":"LOOP // LEAKSHIELD","size":14,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":2}},{"id":"water_t","type":"value","x":34,"y":504,"w":136,"h":86,"z":1,"props":{"source":"water_temp","label":"NHIỆT NƯỚC","size":40,"label_size":12,"color":"#3fb6e8","label_color":"#a89298","warn":38,"hot":42}},{"id":"pump_rpm","type":"value","x":176,"y":504,"w":118,"h":86,"z":1,"props":{"source":"pump_rpm","label":"BƠM","decimals":0,"size":24,"label_size":12,"label_color":"#a89298","align":"right"}},{"id":"leak_p","type":"value","x":34,"y":602,"w":260,"h":86,"z":1,"props":{"source":"leak_pressure","label":"ÁP SUẤT LEAKSHIELD","size":36,"label_size":12,"color":"#ff6b7d","label_color":"#a89298"}},{"id":"gr_bg","type":"rect","x":328,"y":460,"w":328,"h":244,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":14,"chamfer_corners":"tr_bl","outline":"#6e1424"}},{"id":"gr_cpu","type":"graph","x":344,"y":474,"w":296,"h":102,"z":1,"props":{"label":"CPU 60s","color":"#ff0a2b","fill_alpha":65,"glow":3}},{"id":"gr_gpu","type":"graph","x":344,"y":586,"w":296,"h":102,"z":1,"props":{"source":"gpu_temp","label":"GPU 60s","color":"#ff5c72","fill_alpha":65,"glow":3}},{"id":"quota_bg","type":"rect","x":672,"y":460,"w":592,"h":244,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":14,"chamfer_corners":"tr_bl","outline":"#ff0a2b","accent_line":"bottom"}},{"id":"q_hdr","type":"text","x":688,"y":472,"w":96,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":1}},{"id":"q_h5","type":"text","x":794,"y":472,"w":219,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#c4b0b6","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":1029,"y":472,"w":219,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#c4b0b6","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":688,"y":506,"w":96,"h":32,"z":1,"props":{"text":"Claude","size":17,"font":"ChakraPetch-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":794,"y":506,"w":157,"h":32,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"style":"segments","segments":11,"skew":6,"thickness":14,"color":"#f08a5d","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":959,"y":506,"w":54,"h":32,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":17,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":1029,"y":506,"w":157,"h":32,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"style":"segments","segments":11,"skew":6,"thickness":14,"color":"#f08a5d","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":1194,"y":506,"w":54,"h":32,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":17,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":688,"y":544,"w":96,"h":32,"z":1,"props":{"text":"GPT Plus","size":17,"font":"ChakraPetch-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":794,"y":544,"w":157,"h":32,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"style":"segments","segments":11,"skew":6,"thickness":14,"color":"#22c55e","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":959,"y":544,"w":54,"h":32,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":17,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":1029,"y":544,"w":157,"h":32,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"style":"segments","segments":11,"skew":6,"thickness":14,"color":"#22c55e","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":1194,"y":544,"w":54,"h":32,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":17,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":688,"y":582,"w":96,"h":32,"z":1,"props":{"text":"GPT Biz","size":17,"font":"ChakraPetch-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":794,"y":582,"w":157,"h":32,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"style":"segments","segments":11,"skew":6,"thickness":14,"color":"#2dd4bf","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":959,"y":582,"w":54,"h":32,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":17,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":1029,"y":582,"w":157,"h":32,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"style":"segments","segments":11,"skew":6,"thickness":14,"color":"#2dd4bf","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":1194,"y":582,"w":54,"h":32,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":17,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":688,"y":620,"w":96,"h":32,"z":1,"props":{"text":"Gemini","size":17,"font":"ChakraPetch-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":794,"y":620,"w":157,"h":32,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"style":"segments","segments":11,"skew":6,"thickness":14,"color":"#60a5fa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":959,"y":620,"w":54,"h":32,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":17,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":1029,"y":620,"w":157,"h":32,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"style":"segments","segments":11,"skew":6,"thickness":14,"color":"#60a5fa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":1194,"y":620,"w":54,"h":32,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":17,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":688,"y":658,"w":96,"h":32,"z":1,"props":{"text":"DeepSeek","size":17,"font":"ChakraPetch-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":794,"y":658,"w":157,"h":32,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"style":"segments","segments":11,"skew":6,"thickness":14,"color":"#a78bfa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":959,"y":658,"w":54,"h":32,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":17,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":1029,"y":658,"w":157,"h":32,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"style":"segments","segments":11,"skew":6,"thickness":14,"color":"#a78bfa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":1194,"y":658,"w":54,"h":32,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":17,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}],"template":"rog","rev":4},"rog_strix":{"name":"ROG Strix","orient":"landscape","background":{"type":"image","value":"bg/rog_strix_l.png","fit":"cover"},"widgets":[{"id":"hdr_tag","type":"rect","x":16,"y":16,"w":336,"h":60,"z":0,"props":{"fill":"#e30019","fill2":"#8a0010","gradient":"horizontal","alpha":240,"skew":18,"outline":"#ff3b52","glow":3}},{"id":"stx_brand","type":"text","x":38,"y":22,"w":290,"h":48,"z":1,"props":{"text":"ROG // STRIX","size":28,"font":"ChakraPetch-Bold","color":"#ffffff","glow":2,"glow_color":"#ff0a2b","letter_spacing":4}},{"id":"hdr_mid","type":"rect","x":368,"y":16,"w":624,"h":60,"z":0,"props":{"fill":"#110a0d","alpha":225,"chamfer":12,"chamfer_corners":"tr_bl","outline":"#661422","accent_line":"bottom"}},{"id":"stx_rig","type":"text","x":388,"y":24,"w":384,"h":44,"z":1,"props":{"text":"CYBER HUD | X870E GLACIAL","size":15,"font":"ChakraPetch-SemiBold","color":"#c2acb2","letter_spacing":2}},{"id":"stx_fps","type":"value","x":788,"y":20,"w":184,"h":52,"z":1,"props":{"source":"fps","label":"FPS","decimals":0,"size":30,"label_size":11,"color":"#ff0a2b","label_color":"#9a868c","align":"right","glow":2}},{"id":"hdr_clk","type":"rect","x":1008,"y":16,"w":256,"h":60,"z":0,"props":{"fill":"#140a0e","alpha":235,"skew":18,"outline":"#ff0a2b","border_width":2,"glow":3}},{"id":"stx_clk","type":"clock","x":1028,"y":20,"w":216,"h":52,"z":1,"props":{"size":42,"color":"#f8fafc","align":"center"}},{"id":"cpu_bg","type":"rect","x":16,"y":90,"w":468,"h":372,"z":0,"props":{"fill":"#120a0e","fill2":"#1c0d14","gradient":"diagonal","alpha":228,"chamfer":18,"chamfer_corners":"tl_br","outline":"#ff0a2b","border_width":2,"glow":3,"pattern":"stripes","pattern_color":"#ff0a2b","pattern_alpha":14,"pattern_spacing":16,"accent_line":"top"}},{"id":"cpu_hdr","type":"text","x":38,"y":106,"w":424,"h":26,"z":1,"props":{"text":"CPU // RYZEN 9 9950X3D","size":16,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":2}},{"id":"cpu_gauge","type":"gauge","x":36,"y":144,"w":212,"h":212,"z":1,"props":{"label":"CPU °C","min":20,"style":"segments","glow":3,"color":"#ff0a2b","track":"#2c141c","warn":80,"hot":90,"decimals":1}},{"id":"cpu_temp","type":"value","x":258,"y":144,"w":206,"h":112,"z":1,"props":{"label":"NHIỆT ĐỘ","size":62,"label_size":13,"color":"#ffffff","label_color":"#a89298","align":"right","warn":80,"hot":90,"hot_color":"#ff0a2b","glow":2}},{"id":"cpu_power","type":"value","x":258,"y":268,"w":100,"h":88,"z":1,"props":{"source":"cpu_power","label":"CÔNG SUẤT","decimals":0,"size":24,"label_size":11,"label_color":"#a89298"}},{"id":"cpu_clock","type":"value","x":364,"y":268,"w":100,"h":88,"z":1,"props":{"source":"cpu_clock","label":"XUNG NHỊP","decimals":0,"size":22,"label_size":11,"label_color":"#a89298","align":"right"}},{"id":"cpu_load","type":"bar","x":38,"y":374,"w":426,"h":70,"z":1,"props":{"label":"TẢI CPU","style":"segments","segments":20,"skew":8,"thickness":14,"color":"#ff0a2b","track":"#2c141c","warn":85,"hot":95,"decimals":1,"label_size":13,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"gpu_bg","type":"rect","x":500,"y":90,"w":468,"h":372,"z":0,"props":{"fill":"#120a0e","fill2":"#1c0d14","gradient":"diagonal","alpha":228,"chamfer":18,"chamfer_corners":"tr_bl","outline":"#ff0a2b","border_width":2,"glow":3,"pattern":"stripes","pattern_color":"#ff0a2b","pattern_alpha":14,"pattern_spacing":16,"accent_line":"top"}},{"id":"gpu_hdr","type":"text","x":522,"y":106,"w":424,"h":26,"z":1,"props":{"text":"GPU // ROG ASTRAL RTX 5080","size":16,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":2}},{"id":"gpu_gauge","type":"gauge","x":520,"y":144,"w":212,"h":212,"z":1,"props":{"source":"gpu_temp","label":"GPU °C","min":20,"style":"segments","glow":3,"color":"#ff0a2b","track":"#2c141c","warn":75,"hot":83,"decimals":1}},{"id":"gpu_temp","type":"value","x":742,"y":144,"w":206,"h":112,"z":1,"props":{"source":"gpu_temp","label":"NHIỆT ĐỘ","size":62,"label_size":13,"color":"#ffffff","label_color":"#a89298","align":"right","warn":75,"hot":83,"hot_color":"#ff0a2b","glow":2}},{"id":"gpu_power","type":"value","x":742,"y":268,"w":100,"h":88,"z":1,"props":{"source":"gpu_power","label":"CÔNG SUẤT","decimals":0,"size":24,"label_size":11,"label_color":"#a89298"}},{"id":"gpu_clock","type":"value","x":848,"y":268,"w":100,"h":88,"z":1,"props":{"source":"gpu_clock","label":"XUNG GPU","decimals":0,"size":22,"label_size":11,"label_color":"#a89298","align":"right"}},{"id":"gpu_load","type":"bar","x":522,"y":374,"w":206,"h":70,"z":1,"props":{"source":"gpu_load","label":"TẢI GPU","style":"segments","segments":12,"skew":6,"thickness":14,"color":"#ff0a2b","track":"#2c141c","warn":95,"label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"gpu_vram","type":"bar","x":742,"y":374,"w":206,"h":70,"z":1,"props":{"source":"gpu_vram","label":"VRAM","style":"segments","segments":12,"skew":6,"thickness":14,"color":"#ff5c72","track":"#2c141c","label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"wat_bg","type":"rect","x":984,"y":90,"w":280,"h":206,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":14,"chamfer_corners":"tr","outline":"#8a182b","accent_line":"left"}},{"id":"wat_hdr","type":"text","x":1002,"y":102,"w":244,"h":24,"z":1,"props":{"text":"LOOP // LEAKSHIELD","size":14,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":2}},{"id":"water_temp","type":"value","x":1002,"y":132,"w":136,"h":78,"z":1,"props":{"source":"water_temp","label":"NƯỚC","size":40,"label_size":11,"color":"#3fb6e8","label_color":"#a89298","warn":38,"hot":42}},{"id":"pump_rpm","type":"value","x":1144,"y":132,"w":102,"h":78,"z":1,"props":{"source":"pump_rpm","label":"BƠM","decimals":0,"size":22,"label_size":11,"label_color":"#a89298","align":"right"}},{"id":"leak_pressure","type":"value","x":1002,"y":218,"w":244,"h":66,"z":1,"props":{"source":"leak_pressure","label":"ÁP SUẤT LEAKSHIELD","size":32,"label_size":11,"color":"#ff6b7d","label_color":"#a89298"}},{"id":"ram_bg","type":"rect","x":984,"y":310,"w":280,"h":152,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":14,"chamfer_corners":"bl","outline":"#661422"}},{"id":"ram_hdr","type":"text","x":1002,"y":320,"w":244,"h":22,"z":1,"props":{"text":"MEMORY // DDR5","size":13,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":2}},{"id":"ram_used","type":"value","x":1002,"y":346,"w":134,"h":54,"z":1,"props":{"source":"ram_used_gb","label":"ĐÃ DÙNG","size":26,"label_size":11,"label_color":"#a89298"}},{"id":"ram_temp","type":"value","x":1142,"y":346,"w":104,"h":54,"z":1,"props":{"source":"ram_temp","label":"NHIỆT","size":26,"label_size":11,"color":"#ff6b7d","label_color":"#a89298","align":"right","warn":55,"hot":70}},{"id":"ram_load","type":"bar","x":1002,"y":406,"w":244,"h":46,"z":1,"props":{"source":"ram_load","label":"RAM","style":"segments","segments":14,"skew":6,"thickness":10,"color":"#ff3b52","track":"#2c141c","label_size":12,"value_size":16,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"gr_bg","type":"rect","x":16,"y":476,"w":500,"h":228,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":14,"chamfer_corners":"bl","outline":"#6e1424"}},{"id":"gr_cpu","type":"graph","x":32,"y":492,"w":226,"h":196,"z":1,"props":{"label":"CPU 60s","color":"#ff0a2b","fill_alpha":65,"glow":4}},{"id":"gr_gpu","type":"graph","x":274,"y":492,"w":226,"h":196,"z":1,"props":{"source":"gpu_temp","label":"GPU 60s","color":"#ff5c72","fill_alpha":65,"glow":4}},{"id":"quota_bg","type":"rect","x":532,"y":476,"w":732,"h":228,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":14,"chamfer_corners":"tr_bl","outline":"#ff0a2b","accent_line":"left"}},{"id":"q_hdr","type":"text","x":548,"y":488,"w":104,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":1}},{"id":"q_h5","type":"text","x":664,"y":488,"w":281,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#c4b0b6","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":967,"y":488,"w":281,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#c4b0b6","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":548,"y":521,"w":104,"h":29,"z":1,"props":{"text":"Claude","size":18,"font":"ChakraPetch-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":664,"y":521,"w":215,"h":29,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#f08a5d","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":887,"y":521,"w":58,"h":29,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":967,"y":521,"w":215,"h":29,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#f08a5d","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":1190,"y":521,"w":58,"h":29,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":548,"y":556,"w":104,"h":29,"z":1,"props":{"text":"GPT Plus","size":18,"font":"ChakraPetch-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":664,"y":556,"w":215,"h":29,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#22c55e","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":887,"y":556,"w":58,"h":29,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":967,"y":556,"w":215,"h":29,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#22c55e","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":1190,"y":556,"w":58,"h":29,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":548,"y":591,"w":104,"h":29,"z":1,"props":{"text":"GPT Biz","size":18,"font":"ChakraPetch-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":664,"y":591,"w":215,"h":29,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#2dd4bf","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":887,"y":591,"w":58,"h":29,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":967,"y":591,"w":215,"h":29,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#2dd4bf","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":1190,"y":591,"w":58,"h":29,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":548,"y":626,"w":104,"h":29,"z":1,"props":{"text":"Gemini","size":18,"font":"ChakraPetch-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":664,"y":626,"w":215,"h":29,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#60a5fa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":887,"y":626,"w":58,"h":29,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":967,"y":626,"w":215,"h":29,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#60a5fa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":1190,"y":626,"w":58,"h":29,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":548,"y":661,"w":104,"h":29,"z":1,"props":{"text":"DeepSeek","size":18,"font":"ChakraPetch-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":664,"y":661,"w":215,"h":29,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#a78bfa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":887,"y":661,"w":58,"h":29,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":967,"y":661,"w":215,"h":29,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#a78bfa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":1190,"y":661,"w":58,"h":29,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}],"template":"rog_strix","rev":4},"rog_strix_doc":{"name":"ROG Strix dọc","orient":"portrait","background":{"type":"image","value":"bg/rog_strix_p.png","fit":"cover"},"widgets":[{"id":"hdr_bg","type":"rect","x":16,"y":16,"w":688,"h":112,"z":0,"props":{"fill":"#140a0e","fill2":"#1f0e15","gradient":"horizontal","alpha":232,"chamfer":16,"chamfer_corners":"tr_bl","outline":"#ff0a2b","border_width":2,"glow":3,"accent_line":"top"}},{"id":"hdr_tag","type":"rect","x":32,"y":26,"w":286,"h":44,"z":0,"props":{"fill":"#e30019","fill2":"#8f0012","gradient":"horizontal","alpha":240,"skew":14}},{"id":"stx_brand","type":"text","x":48,"y":30,"w":252,"h":36,"z":1,"props":{"text":"ROG // STRIX","size":24,"font":"ChakraPetch-Bold","color":"#ffffff","letter_spacing":3}},{"id":"stx_date","type":"clock","x":36,"y":78,"w":220,"h":36,"z":1,"props":{"format":"%d/%m/%Y","size":20,"color":"#c9b3b8","font":"ChakraPetch-SemiBold"}},{"id":"stx_fps","type":"value","x":268,"y":72,"w":160,"h":46,"z":1,"props":{"source":"fps","label":"FPS","decimals":0,"size":26,"label_size":11,"color":"#ff0a2b","label_color":"#a89298","align":"right","glow":2}},{"id":"stx_clk","type":"clock","x":444,"y":26,"w":240,"h":92,"z":1,"props":{"size":68,"color":"#ffffff","align":"right"}},{"id":"cpu_bg","type":"rect","x":16,"y":144,"w":688,"h":244,"z":0,"props":{"fill":"#120a0e","fill2":"#1c0d14","gradient":"diagonal","alpha":228,"chamfer":18,"chamfer_corners":"tl_br","outline":"#ff0a2b","border_width":2,"glow":3,"pattern":"stripes","pattern_color":"#ff0a2b","pattern_alpha":13,"pattern_spacing":16,"accent_line":"left"}},{"id":"cpu_hdr","type":"text","x":36,"y":156,"w":648,"h":24,"z":1,"props":{"text":"CPU // RYZEN 9 9950X3D","size":16,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":2}},{"id":"cpu_gauge","type":"gauge","x":36,"y":190,"w":184,"h":184,"z":1,"props":{"label":"CPU °C","min":20,"thickness":16,"style":"segments","glow":3,"color":"#ff0a2b","track":"#2c141c","warn":80,"hot":90,"decimals":1}},{"id":"cpu_temp","type":"value","x":236,"y":190,"w":218,"h":108,"z":1,"props":{"label":"NHIỆT ĐỘ","size":68,"label_size":13,"color":"#ffffff","label_color":"#a89298","warn":80,"hot":90,"hot_color":"#ff0a2b","glow":2}},{"id":"cpu_power","type":"value","x":468,"y":190,"w":216,"h":50,"z":1,"props":{"source":"cpu_power","label":"CÔNG SUẤT","size":24,"label_size":11,"label_color":"#a89298","align":"right"}},{"id":"cpu_clock","type":"value","x":468,"y":248,"w":216,"h":50,"z":1,"props":{"source":"cpu_clock","label":"XUNG NHỊP","decimals":0,"size":22,"label_size":11,"label_color":"#a89298","align":"right"}},{"id":"cpu_load","type":"bar","x":236,"y":310,"w":448,"h":64,"z":1,"props":{"label":"TẢI CPU","style":"segments","segments":20,"skew":8,"thickness":14,"color":"#ff0a2b","track":"#2c141c","warn":85,"hot":95,"decimals":1,"label_size":13,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"gpu_bg","type":"rect","x":16,"y":404,"w":688,"h":256,"z":0,"props":{"fill":"#120a0e","fill2":"#1c0d14","gradient":"diagonal","alpha":228,"chamfer":18,"chamfer_corners":"tr_bl","outline":"#ff0a2b","border_width":2,"glow":3,"pattern":"stripes","pattern_color":"#ff0a2b","pattern_alpha":13,"pattern_spacing":16,"accent_line":"left"}},{"id":"gpu_hdr","type":"text","x":36,"y":416,"w":648,"h":24,"z":1,"props":{"text":"GPU // ROG ASTRAL RTX 5080","size":16,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":2}},{"id":"gpu_gauge","type":"gauge","x":36,"y":452,"w":192,"h":192,"z":1,"props":{"source":"gpu_temp","label":"GPU °C","min":20,"thickness":16,"style":"segments","glow":3,"color":"#ff0a2b","track":"#2c141c","warn":75,"hot":83,"decimals":1}},{"id":"gpu_temp","type":"value","x":244,"y":452,"w":212,"h":112,"z":1,"props":{"source":"gpu_temp","label":"NHIỆT ĐỘ","size":68,"label_size":13,"color":"#ffffff","label_color":"#a89298","warn":75,"hot":83,"hot_color":"#ff0a2b","glow":2}},{"id":"gpu_power","type":"value","x":472,"y":452,"w":212,"h":52,"z":1,"props":{"source":"gpu_power","label":"CÔNG SUẤT","size":24,"label_size":11,"label_color":"#a89298","align":"right"}},{"id":"gpu_clock","type":"value","x":472,"y":512,"w":212,"h":52,"z":1,"props":{"source":"gpu_clock","label":"XUNG GPU","decimals":0,"size":22,"label_size":11,"label_color":"#a89298","align":"right"}},{"id":"gpu_load","type":"bar","x":244,"y":576,"w":216,"h":68,"z":1,"props":{"source":"gpu_load","label":"TẢI GPU","style":"segments","segments":12,"skew":6,"thickness":14,"color":"#ff0a2b","track":"#2c141c","warn":95,"label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"gpu_vram","type":"bar","x":472,"y":576,"w":212,"h":68,"z":1,"props":{"source":"gpu_vram","label":"VRAM","style":"segments","segments":12,"skew":6,"thickness":14,"color":"#ff5c72","track":"#2c141c","label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"wat_bg","type":"rect","x":16,"y":676,"w":380,"h":188,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":14,"chamfer_corners":"tl_br","outline":"#8a182b","accent_line":"top"}},{"id":"wat_hdr","type":"text","x":34,"y":688,"w":344,"h":22,"z":1,"props":{"text":"LOOP // LEAKSHIELD","size":14,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":2}},{"id":"water_temp","type":"value","x":34,"y":718,"w":168,"h":72,"z":1,"props":{"source":"water_temp","label":"NHIỆT NƯỚC","size":40,"label_size":11,"color":"#3fb6e8","label_color":"#a89298","warn":38,"hot":42}},{"id":"pump_rpm","type":"value","x":210,"y":718,"w":168,"h":72,"z":1,"props":{"source":"pump_rpm","label":"BƠM","decimals":0,"size":24,"label_size":11,"label_color":"#a89298","align":"right"}},{"id":"leak_pressure","type":"value","x":34,"y":796,"w":344,"h":56,"z":1,"props":{"source":"leak_pressure","label":"ÁP SUẤT LEAKSHIELD","size":30,"label_size":11,"color":"#ff6b7d","label_color":"#a89298"}},{"id":"ram_bg","type":"rect","x":412,"y":676,"w":292,"h":188,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":14,"chamfer_corners":"tr_bl","outline":"#6e1424"}},{"id":"ram_hdr","type":"text","x":430,"y":688,"w":256,"h":22,"z":1,"props":{"text":"MEMORY // DDR5","size":14,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":2}},{"id":"ram_used","type":"value","x":430,"y":718,"w":128,"h":72,"z":1,"props":{"source":"ram_used_gb","label":"ĐÃ DÙNG","size":28,"label_size":11,"label_color":"#a89298"}},{"id":"ram_temp","type":"value","x":564,"y":718,"w":122,"h":72,"z":1,"props":{"source":"ram_temp","label":"NHIỆT","size":28,"label_size":11,"color":"#ff6b7d","label_color":"#a89298","align":"right","warn":55,"hot":70}},{"id":"ram_load","type":"bar","x":430,"y":798,"w":256,"h":54,"z":1,"props":{"source":"ram_load","label":"TẢI RAM","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#ff3b52","track":"#2c141c","label_size":12,"value_size":17,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"gr_bg","type":"rect","x":16,"y":880,"w":688,"h":136,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":12,"chamfer_corners":"bl","outline":"#6e1424"}},{"id":"gr_cpu","type":"graph","x":34,"y":892,"w":318,"h":112,"z":1,"props":{"label":"CPU 60s","color":"#ff0a2b","fill_alpha":65,"glow":3}},{"id":"gr_gpu","type":"graph","x":368,"y":892,"w":318,"h":112,"z":1,"props":{"source":"gpu_temp","label":"GPU 60s","color":"#ff5c72","fill_alpha":65,"glow":3}},{"id":"quota_bg","type":"rect","x":16,"y":1032,"w":688,"h":232,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":16,"chamfer_corners":"tr_bl","outline":"#ff0a2b","accent_line":"bottom"}},{"id":"q_hdr","type":"text","x":32,"y":1044,"w":104,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":1}},{"id":"q_h5","type":"text","x":148,"y":1044,"w":259,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#c4b0b6","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":429,"y":1044,"w":259,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#c4b0b6","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":32,"y":1077,"w":104,"h":30,"z":1,"props":{"text":"Claude","size":18,"font":"ChakraPetch-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":148,"y":1077,"w":193,"h":30,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#f08a5d","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":349,"y":1077,"w":58,"h":30,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":429,"y":1077,"w":193,"h":30,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#f08a5d","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":630,"y":1077,"w":58,"h":30,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":32,"y":1113,"w":104,"h":30,"z":1,"props":{"text":"GPT Plus","size":18,"font":"ChakraPetch-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":148,"y":1113,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#22c55e","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":349,"y":1113,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":429,"y":1113,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#22c55e","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":630,"y":1113,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":32,"y":1149,"w":104,"h":30,"z":1,"props":{"text":"GPT Biz","size":18,"font":"ChakraPetch-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":148,"y":1149,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#2dd4bf","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":349,"y":1149,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":429,"y":1149,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#2dd4bf","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":630,"y":1149,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":32,"y":1185,"w":104,"h":30,"z":1,"props":{"text":"Gemini","size":18,"font":"ChakraPetch-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":148,"y":1185,"w":193,"h":30,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#60a5fa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":349,"y":1185,"w":58,"h":30,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":429,"y":1185,"w":193,"h":30,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#60a5fa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":630,"y":1185,"w":58,"h":30,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":32,"y":1221,"w":104,"h":30,"z":1,"props":{"text":"DeepSeek","size":18,"font":"ChakraPetch-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":148,"y":1221,"w":193,"h":30,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#a78bfa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":349,"y":1221,"w":58,"h":30,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":429,"y":1221,"w":193,"h":30,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#a78bfa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":630,"y":1221,"w":58,"h":30,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}],"template":"rog_strix_doc","rev":4},"rog_glacial":{"name":"ROG Glacial","orient":"landscape","background":{"type":"image","value":"bg/rog_glacial_l.png","fit":"cover"},"widgets":[{"id":"hdr_tag","type":"rect","x":16,"y":16,"w":356,"h":60,"z":0,"props":{"fill":"#0f2030","fill2":"#19354d","gradient":"horizontal","alpha":225,"skew":14,"outline":"#62cefa","glow":3,"accent_line":"bottom","accent_color":"#e30019"}},{"id":"glc_brand","type":"text","x":38,"y":22,"w":310,"h":48,"z":1,"props":{"text":"ROG // GLACIAL","size":26,"font":"ChakraPetch-Bold","color":"#edf6fc","glow":2,"glow_color":"#3fb6e8","letter_spacing":3}},{"id":"hdr_mid","type":"rect","x":388,"y":16,"w":584,"h":60,"z":0,"props":{"fill":"#0d1824","alpha":212,"chamfer":12,"chamfer_corners":"tr_bl","outline":"#4e92b5","accent_line":"bottom","accent_color":"#3fb6e8"}},{"id":"glc_rig","type":"text","x":408,"y":24,"w":368,"h":44,"z":1,"props":{"text":"CROSSHAIR X870E GLACIAL","size":15,"font":"ChakraPetch-SemiBold","color":"#9fd3ee","letter_spacing":2}},{"id":"glc_fps","type":"value","x":784,"y":20,"w":168,"h":52,"z":1,"props":{"source":"fps","label":"FPS","decimals":0,"size":30,"label_size":11,"color":"#62cefa","label_color":"#8cb6ce","align":"right","glow":2}},{"id":"hdr_clk","type":"rect","x":988,"y":16,"w":276,"h":60,"z":0,"props":{"fill":"#0f1e2e","alpha":222,"skew":14,"outline":"#9ad2f5","glow":2}},{"id":"glc_clk","type":"clock","x":1008,"y":20,"w":236,"h":52,"z":1,"props":{"size":42,"color":"#edf6fc","align":"center"}},{"id":"wat_bg","type":"rect","x":16,"y":92,"w":304,"h":224,"z":0,"props":{"fill":"#0d1926","fill2":"#142a3d","gradient":"diagonal","alpha":218,"chamfer":16,"chamfer_corners":"tl_br","outline":"#3fb6e8","border_width":2,"glow":3,"pattern":"hex","pattern_color":"#9ad2f5","pattern_alpha":12,"pattern_spacing":20,"accent_line":"top","accent_color":"#3fb6e8"}},{"id":"wat_hdr","type":"text","x":34,"y":104,"w":268,"h":22,"z":1,"props":{"text":"CRYOGEN // LEAKSHIELD","size":13,"font":"ChakraPetch-Bold","color":"#62cefa","letter_spacing":2}},{"id":"wat_gauge","type":"gauge","x":32,"y":132,"w":126,"h":126,"z":1,"props":{"source":"water_temp","label":"NƯỚC","min":20,"max":50,"thickness":12,"style":"segments","glow":3,"color":"#3fb6e8","track":"#162d40","warn":38,"hot":42,"decimals":1}},{"id":"pump_rpm","type":"value","x":166,"y":136,"w":136,"h":56,"z":1,"props":{"source":"pump_rpm","label":"BƠM","decimals":0,"size":24,"label_size":11,"color":"#edf6fc","label_color":"#8cb6ce","align":"right"}},{"id":"leak_pressure","type":"value","x":166,"y":198,"w":136,"h":58,"z":1,"props":{"source":"leak_pressure","label":"LEAKSHIELD","size":22,"label_size":11,"color":"#62cefa","label_color":"#8cb6ce","align":"right"}},{"id":"water_temp","type":"value","x":34,"y":262,"w":268,"h":44,"z":1,"props":{"source":"water_temp","label":"T_SENSOR","size":26,"label_size":10,"color":"#9ee2fd","label_color":"#8cb6ce","warn":38,"hot":42}},{"id":"ram_bg","type":"rect","x":16,"y":330,"w":304,"h":138,"z":0,"props":{"fill":"#0d1926","fill2":"#132638","gradient":"vertical","alpha":218,"chamfer":14,"chamfer_corners":"bl","outline":"#6eb4d6","pattern":"grid","pattern_color":"#9ad2f5","pattern_alpha":10,"pattern_spacing":18}},{"id":"ram_hdr","type":"text","x":34,"y":340,"w":268,"h":20,"z":1,"props":{"text":"MEMORY // DDR5","size":13,"font":"ChakraPetch-Bold","color":"#62cefa","letter_spacing":2}},{"id":"ram_used","type":"value","x":34,"y":364,"w":140,"h":48,"z":1,"props":{"source":"ram_used_gb","label":"ĐÃ DÙNG","size":24,"label_size":10,"color":"#edf6fc","label_color":"#8cb6ce"}},{"id":"ram_temp","type":"value","x":180,"y":364,"w":122,"h":48,"z":1,"props":{"source":"ram_temp","label":"NHIỆT","size":24,"label_size":10,"color":"#9ee2fd","label_color":"#8cb6ce","align":"right","warn":55,"hot":70}},{"id":"ram_load","type":"bar","x":34,"y":416,"w":268,"h":42,"z":1,"props":{"source":"ram_load","label":"RAM","style":"segments","thickness":10,"color":"#3fb6e8","track":"#162d40","radius":2,"label_size":11,"value_size":15,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"cpu_bg","type":"rect","x":336,"y":92,"w":456,"h":376,"z":0,"props":{"fill":"#0d1926","fill2":"#152b3f","gradient":"diagonal","alpha":218,"chamfer":16,"chamfer_corners":"tr_bl","outline":"#7cc6e8","border_width":2,"glow":3,"pattern":"hex","pattern_color":"#9ad2f5","pattern_alpha":12,"pattern_spacing":22,"accent_line":"top","accent_color":"#3fb6e8"}},{"id":"cpu_hdr","type":"text","x":358,"y":108,"w":412,"h":24,"z":1,"props":{"text":"CPU // RYZEN 9 9950X3D","size":16,"font":"ChakraPetch-Bold","color":"#62cefa","letter_spacing":2}},{"id":"cpu_gauge","type":"gauge","x":356,"y":144,"w":204,"h":204,"z":1,"props":{"label":"CPU °C","min":20,"thickness":16,"style":"segments","segments":28,"glow":3,"color":"#3fb6e8","track":"#162d40","warn":80,"hot":90,"hot_color":"#e30019","decimals":1}},{"id":"cpu_temp","type":"value","x":570,"y":144,"w":200,"h":110,"z":1,"props":{"label":"NHIỆT ĐỘ","size":60,"label_size":12,"color":"#edf6fc","label_color":"#8cb6ce","align":"right","warn":80,"hot":90,"hot_color":"#ff2442","glow":2}},{"id":"cpu_power","type":"value","x":570,"y":266,"w":96,"h":82,"z":1,"props":{"source":"cpu_power","label":"CÔNG SUẤT","decimals":0,"size":22,"label_size":10,"color":"#edf6fc","label_color":"#8cb6ce"}},{"id":"cpu_clock","type":"value","x":672,"y":266,"w":98,"h":82,"z":1,"props":{"source":"cpu_clock","label":"XUNG NHỊP","decimals":0,"size":21,"label_size":10,"color":"#edf6fc","label_color":"#8cb6ce","align":"right"}},{"id":"cpu_load","type":"bar","x":358,"y":374,"w":412,"h":74,"z":1,"props":{"label":"TẢI CPU","style":"segments","segments":20,"thickness":14,"color":"#3fb6e8","track":"#162d40","radius":2,"warn":85,"hot":95,"hot_color":"#ff2442","decimals":1,"label_size":13,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"gpu_bg","type":"rect","x":808,"y":92,"w":456,"h":376,"z":0,"props":{"fill":"#0d1926","fill2":"#152b3f","gradient":"diagonal","alpha":218,"chamfer":16,"chamfer_corners":"tr_bl","outline":"#7cc6e8","border_width":2,"glow":3,"pattern":"hex","pattern_color":"#9ad2f5","pattern_alpha":12,"pattern_spacing":22,"accent_line":"top","accent_color":"#3fb6e8"}},{"id":"gpu_hdr","type":"text","x":830,"y":108,"w":412,"h":24,"z":1,"props":{"text":"GPU // ROG ASTRAL RTX 5080","size":16,"font":"ChakraPetch-Bold","color":"#62cefa","letter_spacing":2}},{"id":"gpu_gauge","type":"gauge","x":828,"y":144,"w":204,"h":204,"z":1,"props":{"source":"gpu_temp","label":"GPU °C","min":20,"thickness":16,"style":"segments","segments":28,"glow":3,"color":"#62cefa","track":"#162d40","warn":75,"hot":83,"hot_color":"#e30019","decimals":1}},{"id":"gpu_temp","type":"value","x":1042,"y":144,"w":200,"h":110,"z":1,"props":{"source":"gpu_temp","label":"NHIỆT ĐỘ","size":60,"label_size":12,"color":"#edf6fc","label_color":"#8cb6ce","align":"right","warn":75,"hot":83,"hot_color":"#ff2442","glow":2}},{"id":"gpu_power","type":"value","x":1042,"y":266,"w":96,"h":82,"z":1,"props":{"source":"gpu_power","label":"CÔNG SUẤT","decimals":0,"size":22,"label_size":10,"color":"#edf6fc","label_color":"#8cb6ce"}},{"id":"gpu_clock","type":"value","x":1144,"y":266,"w":98,"h":82,"z":1,"props":{"source":"gpu_clock","label":"XUNG GPU","decimals":0,"size":21,"label_size":10,"color":"#edf6fc","label_color":"#8cb6ce","align":"right"}},{"id":"gpu_load","type":"bar","x":830,"y":374,"w":198,"h":74,"z":1,"props":{"source":"gpu_load","label":"TẢI GPU","style":"segments","segments":12,"thickness":14,"color":"#3fb6e8","track":"#162d40","radius":2,"warn":95,"hot_color":"#ff2442","label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"gpu_vram","type":"bar","x":1044,"y":374,"w":198,"h":74,"z":1,"props":{"source":"gpu_vram","label":"VRAM","style":"segments","segments":12,"thickness":14,"color":"#9ee2fd","track":"#162d40","radius":2,"label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"gr_bg","type":"rect","x":16,"y":484,"w":464,"h":220,"z":0,"props":{"fill":"#0d1926","alpha":218,"chamfer":14,"chamfer_corners":"bl","outline":"#4e92b5"}},{"id":"gr_cpu","type":"graph","x":32,"y":498,"w":208,"h":192,"z":1,"props":{"label":"CPU 60s","color":"#3fb6e8","glow":3}},{"id":"gr_gpu","type":"graph","x":256,"y":498,"w":208,"h":192,"z":1,"props":{"source":"gpu_temp","label":"GPU 60s","color":"#9ee2fd","glow":3}},{"id":"quota_bg","type":"rect","x":496,"y":484,"w":768,"h":220,"z":0,"props":{"fill":"#0d1926","alpha":218,"chamfer":14,"chamfer_corners":"tr_bl","outline":"#62cefa","accent_line":"left","accent_color":"#e30019"}},{"id":"q_hdr","type":"text","x":512,"y":496,"w":104,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#62cefa","letter_spacing":1}},{"id":"q_h5","type":"text","x":628,"y":496,"w":299,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#9fd3ee","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":949,"y":496,"w":299,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#9fd3ee","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":512,"y":527,"w":104,"h":28,"z":1,"props":{"text":"Claude","size":18,"font":"ChakraPetch-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":628,"y":527,"w":233,"h":28,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#f08a5d","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":869,"y":527,"w":58,"h":28,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":949,"y":527,"w":233,"h":28,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#f08a5d","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":1190,"y":527,"w":58,"h":28,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":512,"y":561,"w":104,"h":28,"z":1,"props":{"text":"GPT Plus","size":18,"font":"ChakraPetch-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":628,"y":561,"w":233,"h":28,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#22c55e","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":869,"y":561,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":949,"y":561,"w":233,"h":28,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#22c55e","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":1190,"y":561,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":512,"y":595,"w":104,"h":28,"z":1,"props":{"text":"GPT Biz","size":18,"font":"ChakraPetch-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":628,"y":595,"w":233,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#2dd4bf","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":869,"y":595,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":949,"y":595,"w":233,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#2dd4bf","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":1190,"y":595,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":512,"y":629,"w":104,"h":28,"z":1,"props":{"text":"Gemini","size":18,"font":"ChakraPetch-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":628,"y":629,"w":233,"h":28,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#60a5fa","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":869,"y":629,"w":58,"h":28,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":949,"y":629,"w":233,"h":28,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#60a5fa","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":1190,"y":629,"w":58,"h":28,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":512,"y":663,"w":104,"h":28,"z":1,"props":{"text":"DeepSeek","size":18,"font":"ChakraPetch-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":628,"y":663,"w":233,"h":28,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#a78bfa","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":869,"y":663,"w":58,"h":28,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":949,"y":663,"w":233,"h":28,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#a78bfa","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":1190,"y":663,"w":58,"h":28,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}],"template":"rog_glacial","rev":4},"rog_glacial_doc":{"name":"ROG Glacial dọc","orient":"portrait","background":{"type":"image","value":"bg/rog_glacial_p.png","fit":"cover"},"widgets":[{"id":"hdr_bg","type":"rect","x":16,"y":16,"w":688,"h":112,"z":0,"props":{"fill":"#0d1926","fill2":"#162d42","gradient":"horizontal","alpha":225,"chamfer":16,"chamfer_corners":"tr_bl","outline":"#62cefa","border_width":2,"glow":3,"accent_line":"left","accent_color":"#e30019"}},{"id":"glc_brand","type":"text","x":36,"y":28,"w":340,"h":40,"z":1,"props":{"text":"ROG // GLACIAL","size":26,"font":"ChakraPetch-Bold","color":"#edf6fc","glow":2,"glow_color":"#3fb6e8","letter_spacing":3}},{"id":"glc_date","type":"clock","x":36,"y":76,"w":220,"h":36,"z":1,"props":{"format":"%d/%m/%Y","size":20,"color":"#9fd3ee","font":"ChakraPetch-SemiBold"}},{"id":"glc_fps","type":"value","x":268,"y":72,"w":160,"h":44,"z":1,"props":{"source":"fps","label":"FPS","decimals":0,"size":26,"label_size":11,"color":"#62cefa","label_color":"#8cb6ce","align":"right","glow":2}},{"id":"glc_clk","type":"clock","x":444,"y":26,"w":240,"h":92,"z":1,"props":{"size":68,"color":"#edf6fc","align":"right"}},{"id":"cpu_bg","type":"rect","x":16,"y":144,"w":688,"h":244,"z":0,"props":{"fill":"#0d1926","fill2":"#152b3f","gradient":"diagonal","alpha":218,"chamfer":16,"chamfer_corners":"tl_br","outline":"#7cc6e8","border_width":2,"glow":3,"pattern":"hex","pattern_color":"#9ad2f5","pattern_alpha":12,"pattern_spacing":22,"accent_line":"top","accent_color":"#3fb6e8"}},{"id":"cpu_hdr","type":"text","x":36,"y":156,"w":648,"h":24,"z":1,"props":{"text":"CPU // RYZEN 9 9950X3D","size":16,"font":"ChakraPetch-Bold","color":"#62cefa","letter_spacing":2}},{"id":"cpu_gauge","type":"gauge","x":36,"y":190,"w":184,"h":184,"z":1,"props":{"label":"CPU °C","min":20,"thickness":16,"style":"segments","segments":28,"glow":3,"color":"#3fb6e8","track":"#162d40","warn":80,"hot":90,"hot_color":"#ff2442","decimals":1}},{"id":"cpu_temp","type":"value","x":236,"y":190,"w":218,"h":108,"z":1,"props":{"label":"NHIỆT ĐỘ","size":68,"label_size":13,"color":"#edf6fc","label_color":"#8cb6ce","warn":80,"hot":90,"hot_color":"#ff2442","glow":2}},{"id":"cpu_power","type":"value","x":468,"y":190,"w":216,"h":50,"z":1,"props":{"source":"cpu_power","label":"CÔNG SUẤT","size":24,"label_size":11,"color":"#edf6fc","label_color":"#8cb6ce","align":"right"}},{"id":"cpu_clock","type":"value","x":468,"y":248,"w":216,"h":50,"z":1,"props":{"source":"cpu_clock","label":"XUNG NHỊP","decimals":0,"size":22,"label_size":11,"color":"#edf6fc","label_color":"#8cb6ce","align":"right"}},{"id":"cpu_load","type":"bar","x":236,"y":310,"w":448,"h":64,"z":1,"props":{"label":"TẢI CPU","style":"segments","segments":20,"thickness":14,"color":"#3fb6e8","track":"#162d40","radius":2,"warn":85,"hot":95,"hot_color":"#ff2442","decimals":1,"label_size":13,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"gpu_bg","type":"rect","x":16,"y":404,"w":688,"h":256,"z":0,"props":{"fill":"#0d1926","fill2":"#152b3f","gradient":"diagonal","alpha":218,"chamfer":16,"chamfer_corners":"tr_bl","outline":"#7cc6e8","border_width":2,"glow":3,"pattern":"hex","pattern_color":"#9ad2f5","pattern_alpha":12,"pattern_spacing":22,"accent_line":"top","accent_color":"#3fb6e8"}},{"id":"gpu_hdr","type":"text","x":36,"y":416,"w":648,"h":24,"z":1,"props":{"text":"GPU // ROG ASTRAL RTX 5080","size":16,"font":"ChakraPetch-Bold","color":"#62cefa","letter_spacing":2}},{"id":"gpu_gauge","type":"gauge","x":36,"y":452,"w":192,"h":192,"z":1,"props":{"source":"gpu_temp","label":"GPU °C","min":20,"thickness":16,"style":"segments","segments":28,"glow":3,"color":"#62cefa","track":"#162d40","warn":75,"hot":83,"hot_color":"#ff2442","decimals":1}},{"id":"gpu_temp","type":"value","x":244,"y":452,"w":212,"h":112,"z":1,"props":{"source":"gpu_temp","label":"NHIỆT ĐỘ","size":68,"label_size":13,"color":"#edf6fc","label_color":"#8cb6ce","warn":75,"hot":83,"hot_color":"#ff2442","glow":2}},{"id":"gpu_power","type":"value","x":472,"y":452,"w":212,"h":52,"z":1,"props":{"source":"gpu_power","label":"CÔNG SUẤT","size":24,"label_size":11,"color":"#edf6fc","label_color":"#8cb6ce","align":"right"}},{"id":"gpu_clock","type":"value","x":472,"y":512,"w":212,"h":52,"z":1,"props":{"source":"gpu_clock","label":"XUNG GPU","decimals":0,"size":22,"label_size":11,"color":"#edf6fc","label_color":"#8cb6ce","align":"right"}},{"id":"gpu_load","type":"bar","x":244,"y":576,"w":216,"h":68,"z":1,"props":{"source":"gpu_load","label":"TẢI GPU","style":"segments","segments":12,"thickness":14,"color":"#3fb6e8","track":"#162d40","radius":2,"warn":95,"hot_color":"#ff2442","label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"gpu_vram","type":"bar","x":472,"y":576,"w":212,"h":68,"z":1,"props":{"source":"gpu_vram","label":"VRAM","style":"segments","segments":12,"thickness":14,"color":"#9ee2fd","track":"#162d40","radius":2,"label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"wat_bg","type":"rect","x":16,"y":676,"w":380,"h":188,"z":0,"props":{"fill":"#0d1926","alpha":220,"chamfer":14,"chamfer_corners":"tl_br","outline":"#3fb6e8","border_width":2,"glow":2,"accent_line":"top","accent_color":"#3fb6e8"}},{"id":"wat_hdr","type":"text","x":34,"y":688,"w":344,"h":22,"z":1,"props":{"text":"CRYOGEN // LEAKSHIELD","size":14,"font":"ChakraPetch-Bold","color":"#62cefa","letter_spacing":2}},{"id":"water_temp","type":"value","x":34,"y":718,"w":168,"h":72,"z":1,"props":{"source":"water_temp","label":"NHIỆT NƯỚC","size":40,"label_size":11,"color":"#3fb6e8","label_color":"#8cb6ce","warn":38,"hot":42,"hot_color":"#ff2442"}},{"id":"pump_rpm","type":"value","x":210,"y":718,"w":168,"h":72,"z":1,"props":{"source":"pump_rpm","label":"BƠM","decimals":0,"size":24,"label_size":11,"color":"#edf6fc","label_color":"#8cb6ce","align":"right"}},{"id":"leak_pressure","type":"value","x":34,"y":796,"w":344,"h":56,"z":1,"props":{"source":"leak_pressure","label":"ÁP SUẤT LEAKSHIELD","size":30,"label_size":11,"color":"#9ee2fd","label_color":"#8cb6ce"}},{"id":"ram_bg","type":"rect","x":412,"y":676,"w":292,"h":188,"z":0,"props":{"fill":"#0d1926","alpha":220,"chamfer":14,"chamfer_corners":"tr_bl","outline":"#4e92b5","pattern":"grid","pattern_color":"#9ad2f5","pattern_alpha":10,"pattern_spacing":18}},{"id":"ram_hdr","type":"text","x":430,"y":688,"w":256,"h":22,"z":1,"props":{"text":"MEMORY // DDR5","size":14,"font":"ChakraPetch-Bold","color":"#62cefa","letter_spacing":2}},{"id":"ram_used","type":"value","x":430,"y":718,"w":128,"h":72,"z":1,"props":{"source":"ram_used_gb","label":"ĐÃ DÙNG","size":28,"label_size":11,"color":"#edf6fc","label_color":"#8cb6ce"}},{"id":"ram_temp","type":"value","x":564,"y":718,"w":122,"h":72,"z":1,"props":{"source":"ram_temp","label":"NHIỆT","size":28,"label_size":11,"color":"#9ee2fd","label_color":"#8cb6ce","align":"right","warn":55,"hot":70}},{"id":"ram_load","type":"bar","x":430,"y":798,"w":256,"h":54,"z":1,"props":{"source":"ram_load","label":"TẢI RAM","style":"segments","segments":14,"thickness":12,"color":"#3fb6e8","track":"#162d40","radius":2,"label_size":12,"value_size":17,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"gr_bg","type":"rect","x":16,"y":880,"w":688,"h":136,"z":0,"props":{"fill":"#0d1926","alpha":218,"chamfer":12,"chamfer_corners":"bl","outline":"#4e92b5"}},{"id":"gr_cpu","type":"graph","x":34,"y":892,"w":318,"h":112,"z":1,"props":{"label":"CPU 60s","color":"#3fb6e8","glow":3}},{"id":"gr_gpu","type":"graph","x":368,"y":892,"w":318,"h":112,"z":1,"props":{"source":"gpu_temp","label":"GPU 60s","color":"#9ee2fd","glow":3}},{"id":"quota_bg","type":"rect","x":16,"y":1032,"w":688,"h":232,"z":0,"props":{"fill":"#0d1926","alpha":220,"chamfer":16,"chamfer_corners":"tr_bl","outline":"#62cefa","accent_line":"bottom","accent_color":"#3fb6e8"}},{"id":"q_hdr","type":"text","x":32,"y":1044,"w":104,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#62cefa","letter_spacing":1}},{"id":"q_h5","type":"text","x":148,"y":1044,"w":259,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#9fd3ee","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":429,"y":1044,"w":259,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#9fd3ee","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":32,"y":1077,"w":104,"h":30,"z":1,"props":{"text":"Claude","size":18,"font":"ChakraPetch-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":148,"y":1077,"w":193,"h":30,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#f08a5d","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":349,"y":1077,"w":58,"h":30,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":429,"y":1077,"w":193,"h":30,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#f08a5d","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":630,"y":1077,"w":58,"h":30,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":32,"y":1113,"w":104,"h":30,"z":1,"props":{"text":"GPT Plus","size":18,"font":"ChakraPetch-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":148,"y":1113,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#22c55e","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":349,"y":1113,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":429,"y":1113,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#22c55e","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":630,"y":1113,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":32,"y":1149,"w":104,"h":30,"z":1,"props":{"text":"GPT Biz","size":18,"font":"ChakraPetch-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":148,"y":1149,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#2dd4bf","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":349,"y":1149,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":429,"y":1149,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#2dd4bf","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":630,"y":1149,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":32,"y":1185,"w":104,"h":30,"z":1,"props":{"text":"Gemini","size":18,"font":"ChakraPetch-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":148,"y":1185,"w":193,"h":30,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#60a5fa","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":349,"y":1185,"w":58,"h":30,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":429,"y":1185,"w":193,"h":30,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#60a5fa","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":630,"y":1185,"w":58,"h":30,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":32,"y":1221,"w":104,"h":30,"z":1,"props":{"text":"DeepSeek","size":18,"font":"ChakraPetch-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":148,"y":1221,"w":193,"h":30,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#a78bfa","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":349,"y":1221,"w":58,"h":30,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":429,"y":1221,"w":193,"h":30,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#a78bfa","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":630,"y":1221,"w":58,"h":30,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}],"template":"rog_glacial_doc","rev":4},"rog_astral":{"name":"ROG Astral","orient":"landscape","background":{"type":"image","value":"bg/rog_astral_l.png","fit":"cover"},"widgets":[{"id":"hdr_tag","type":"rect","x":16,"y":16,"w":360,"h":60,"z":0,"props":{"fill":"#151720","fill2":"#212432","gradient":"horizontal","alpha":235,"skew":14,"outline":"prism","border_width":2,"glow":3,"accent_line":"bottom","accent_color":"prism"}},{"id":"ast_brand","type":"text","x":38,"y":22,"w":312,"h":48,"z":1,"props":{"text":"ROG // ASTRAL","size":26,"font":"ChakraPetch-Bold","color":"prism","glow":2,"letter_spacing":3}},{"id":"hdr_mid","type":"rect","x":392,"y":16,"w":568,"h":60,"z":0,"props":{"fill":"#12141b","alpha":225,"chamfer":10,"chamfer_corners":"tl_br","outline":"#747d94","pattern":"brushed","pattern_color":"#dce4f4","pattern_alpha":12,"pattern_spacing":12,"accent_line":"top","accent_color":"prism"}},{"id":"ast_rig","type":"text","x":412,"y":24,"w":356,"h":44,"z":1,"props":{"text":"ROG ASTRAL RTX 5080 | EDITION","size":15,"font":"ChakraPetch-SemiBold","color":"#c6cddc","letter_spacing":2}},{"id":"ast_fps","type":"value","x":776,"y":20,"w":168,"h":52,"z":1,"props":{"source":"fps","label":"FPS","decimals":0,"size":30,"label_size":11,"label_color":"#9ca4b8","align":"right","prism":true,"glow":2}},{"id":"hdr_clk","type":"rect","x":976,"y":16,"w":288,"h":60,"z":0,"props":{"fill":"#151720","alpha":232,"skew":14,"outline":"#9aa4bc","glow":2}},{"id":"ast_clk","type":"clock","x":996,"y":20,"w":248,"h":52,"z":1,"props":{"size":42,"color":"#f2f4f8","align":"center"}},{"id":"gpu_bg","type":"rect","x":16,"y":92,"w":472,"h":376,"z":0,"props":{"fill":"#13151c","fill2":"#1d202b","gradient":"vertical","alpha":228,"chamfer":12,"chamfer_corners":"tl_br","outline":"#9ba4bc","border_width":2,"glow":2,"pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":14,"pattern_spacing":12,"accent_line":"top","accent_color":"prism"}},{"id":"gpu_hdr","type":"text","x":38,"y":108,"w":428,"h":24,"z":1,"props":{"text":"GPU // ROG ASTRAL RTX 5080","size":16,"font":"ChakraPetch-Bold","color":"#e2e8f6","letter_spacing":2}},{"id":"gpu_gauge","type":"gauge","x":36,"y":144,"w":212,"h":212,"z":1,"props":{"source":"gpu_temp","label":"GPU °C","min":20,"style":"segments","glow":3,"prism":true,"track":"#222532","warn":75,"hot":83,"decimals":1}},{"id":"gpu_temp","type":"value","x":258,"y":144,"w":208,"h":112,"z":1,"props":{"source":"gpu_temp","label":"NHIỆT ĐỘ","size":62,"label_size":12,"label_color":"#9ca4b8","align":"right","warn":75,"hot":83,"prism":true,"glow":2}},{"id":"gpu_power","type":"value","x":258,"y":266,"w":100,"h":84,"z":1,"props":{"source":"gpu_power","label":"CÔNG SUẤT","decimals":0,"size":24,"label_size":10,"color":"#f2f4f8","label_color":"#9ca4b8"}},{"id":"gpu_clock","type":"value","x":366,"y":266,"w":100,"h":84,"z":1,"props":{"source":"gpu_clock","label":"XUNG GPU","decimals":0,"size":22,"label_size":10,"color":"#f2f4f8","label_color":"#9ca4b8","align":"right"}},{"id":"gpu_load","type":"bar","x":38,"y":374,"w":206,"h":74,"z":1,"props":{"source":"gpu_load","label":"TẢI GPU","style":"segments","segments":12,"skew":6,"prism":true,"thickness":14,"track":"#222532","warn":95,"label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"gpu_vram","type":"bar","x":260,"y":374,"w":206,"h":74,"z":1,"props":{"source":"gpu_vram","label":"VRAM","style":"segments","segments":12,"skew":6,"prism":true,"thickness":14,"track":"#222532","label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"cpu_bg","type":"rect","x":504,"y":92,"w":456,"h":376,"z":0,"props":{"fill":"#13151c","fill2":"#1d202b","gradient":"vertical","alpha":228,"chamfer":12,"chamfer_corners":"tr_bl","outline":"#8b94ab","border_width":2,"glow":2,"pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":14,"pattern_spacing":12,"accent_line":"top","accent_color":"prism"}},{"id":"cpu_hdr","type":"text","x":526,"y":108,"w":412,"h":24,"z":1,"props":{"text":"CPU // RYZEN 9 9950X3D","size":16,"font":"ChakraPetch-Bold","color":"#e2e8f6","letter_spacing":2}},{"id":"cpu_gauge","type":"gauge","x":524,"y":144,"w":204,"h":204,"z":1,"props":{"label":"CPU °C","min":20,"style":"segments","glow":3,"prism":true,"track":"#222532","warn":80,"hot":90,"decimals":1}},{"id":"cpu_temp","type":"value","x":738,"y":144,"w":200,"h":112,"z":1,"props":{"label":"NHIỆT ĐỘ","size":60,"label_size":12,"label_color":"#9ca4b8","align":"right","warn":80,"hot":90,"prism":true,"glow":2}},{"id":"cpu_power","type":"value","x":738,"y":266,"w":96,"h":84,"z":1,"props":{"source":"cpu_power","label":"CÔNG SUẤT","decimals":0,"size":24,"label_size":10,"color":"#f2f4f8","label_color":"#9ca4b8"}},{"id":"cpu_clock","type":"value","x":840,"y":266,"w":98,"h":84,"z":1,"props":{"source":"cpu_clock","label":"XUNG NHỊP","decimals":0,"size":21,"label_size":10,"color":"#f2f4f8","label_color":"#9ca4b8","align":"right"}},{"id":"cpu_load","type":"bar","x":526,"y":374,"w":412,"h":74,"z":1,"props":{"label":"TẢI CPU","style":"segments","segments":20,"skew":6,"prism":true,"thickness":14,"track":"#222532","warn":85,"hot":95,"decimals":1,"label_size":13,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"wat_bg","type":"rect","x":976,"y":92,"w":288,"h":204,"z":0,"props":{"fill":"#13151c","fill2":"#1b1e28","gradient":"vertical","alpha":228,"chamfer":10,"chamfer_corners":"tr","outline":"#7b849b","pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":12,"pattern_spacing":12,"accent_line":"left","accent_color":"prism"}},{"id":"wat_hdr","type":"text","x":994,"y":104,"w":252,"h":22,"z":1,"props":{"text":"LOOP // LEAKSHIELD","size":13,"font":"ChakraPetch-Bold","color":"#c792ff","letter_spacing":2}},{"id":"water_temp","type":"value","x":994,"y":134,"w":140,"h":76,"z":1,"props":{"source":"water_temp","label":"NHIỆT NƯỚC","size":38,"label_size":11,"color":"#38bdf8","label_color":"#9ca4b8","warn":38,"hot":42}},{"id":"pump_rpm","type":"value","x":1140,"y":134,"w":106,"h":76,"z":1,"props":{"source":"pump_rpm","label":"BƠM","decimals":0,"size":22,"label_size":11,"color":"#f2f4f8","label_color":"#9ca4b8","align":"right"}},{"id":"leak_pressure","type":"value","x":994,"y":218,"w":252,"h":64,"z":1,"props":{"source":"leak_pressure","label":"ÁP SUẤT LEAKSHIELD","size":30,"label_size":11,"color":"#c792ff","label_color":"#9ca4b8"}},{"id":"ram_bg","type":"rect","x":976,"y":310,"w":288,"h":158,"z":0,"props":{"fill":"#13151c","alpha":228,"chamfer":10,"chamfer_corners":"bl","outline":"#747d94","pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":12,"pattern_spacing":12}},{"id":"ram_hdr","type":"text","x":994,"y":320,"w":252,"h":22,"z":1,"props":{"text":"MEMORY // DDR5","size":13,"font":"ChakraPetch-Bold","color":"#7dd3fc","letter_spacing":2}},{"id":"ram_used","type":"value","x":994,"y":346,"w":138,"h":56,"z":1,"props":{"source":"ram_used_gb","label":"ĐÃ DÙNG","size":26,"label_size":11,"color":"#f2f4f8","label_color":"#9ca4b8"}},{"id":"ram_temp","type":"value","x":1138,"y":346,"w":108,"h":56,"z":1,"props":{"source":"ram_temp","label":"NHIỆT","size":26,"label_size":11,"color":"#c792ff","label_color":"#9ca4b8","align":"right","warn":55,"hot":70}},{"id":"ram_load","type":"bar","x":994,"y":408,"w":252,"h":48,"z":1,"props":{"source":"ram_load","label":"RAM","style":"segments","segments":14,"skew":6,"prism":true,"thickness":10,"track":"#222532","label_size":12,"value_size":16,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"gr_bg","type":"rect","x":16,"y":484,"w":480,"h":220,"z":0,"props":{"fill":"#13151c","alpha":228,"chamfer":10,"chamfer_corners":"bl","outline":"#747d94","pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":10,"pattern_spacing":12}},{"id":"gr_gpu","type":"graph","x":32,"y":498,"w":216,"h":192,"z":1,"props":{"source":"gpu_temp","label":"GPU 60s","color":"#a855f7","fill_alpha":65,"glow":4}},{"id":"gr_cpu","type":"graph","x":264,"y":498,"w":216,"h":192,"z":1,"props":{"label":"CPU 60s","color":"#38bdf8","fill_alpha":65,"glow":4}},{"id":"quota_bg","type":"rect","x":512,"y":484,"w":752,"h":220,"z":0,"props":{"fill":"#13151c","alpha":228,"chamfer":10,"chamfer_corners":"tr_bl","outline":"#8b94ab","pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":10,"pattern_spacing":12,"accent_line":"bottom","accent_color":"prism"}},{"id":"q_hdr","type":"text","x":528,"y":496,"w":104,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#e2e8f6","letter_spacing":1}},{"id":"q_h5","type":"text","x":644,"y":496,"w":291,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#a8b0c4","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":957,"y":496,"w":291,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#a8b0c4","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":528,"y":527,"w":104,"h":28,"z":1,"props":{"text":"Claude","size":18,"font":"ChakraPetch-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":644,"y":527,"w":225,"h":28,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#f08a5d","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":877,"y":527,"w":58,"h":28,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":957,"y":527,"w":225,"h":28,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#f08a5d","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":1190,"y":527,"w":58,"h":28,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":528,"y":561,"w":104,"h":28,"z":1,"props":{"text":"GPT Plus","size":18,"font":"ChakraPetch-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":644,"y":561,"w":225,"h":28,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#22c55e","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":877,"y":561,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":957,"y":561,"w":225,"h":28,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#22c55e","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":1190,"y":561,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":528,"y":595,"w":104,"h":28,"z":1,"props":{"text":"GPT Biz","size":18,"font":"ChakraPetch-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":644,"y":595,"w":225,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#2dd4bf","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":877,"y":595,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":957,"y":595,"w":225,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#2dd4bf","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":1190,"y":595,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":528,"y":629,"w":104,"h":28,"z":1,"props":{"text":"Gemini","size":18,"font":"ChakraPetch-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":644,"y":629,"w":225,"h":28,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#60a5fa","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":877,"y":629,"w":58,"h":28,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":957,"y":629,"w":225,"h":28,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#60a5fa","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":1190,"y":629,"w":58,"h":28,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":528,"y":663,"w":104,"h":28,"z":1,"props":{"text":"DeepSeek","size":18,"font":"ChakraPetch-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":644,"y":663,"w":225,"h":28,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#a78bfa","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":877,"y":663,"w":58,"h":28,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":957,"y":663,"w":225,"h":28,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#a78bfa","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":1190,"y":663,"w":58,"h":28,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}],"template":"rog_astral","rev":4},"rog_astral_doc":{"name":"ROG Astral dọc","orient":"portrait","background":{"type":"image","value":"bg/rog_astral_p.png","fit":"cover"},"widgets":[{"id":"hdr_bg","type":"rect","x":16,"y":16,"w":688,"h":112,"z":0,"props":{"fill":"#14161e","fill2":"#1f2230","gradient":"horizontal","alpha":232,"chamfer":12,"chamfer_corners":"tl_br","outline":"prism","border_width":2,"glow":3,"pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":12,"pattern_spacing":12,"accent_line":"bottom","accent_color":"prism"}},{"id":"ast_brand","type":"text","x":36,"y":26,"w":350,"h":42,"z":1,"props":{"text":"ROG // ASTRAL","size":26,"font":"ChakraPetch-Bold","color":"prism","glow":2,"letter_spacing":3}},{"id":"ast_date","type":"clock","x":36,"y":76,"w":220,"h":36,"z":1,"props":{"format":"%d/%m/%Y","size":20,"color":"#c6cddc","font":"ChakraPetch-SemiBold"}},{"id":"ast_fps","type":"value","x":268,"y":72,"w":160,"h":44,"z":1,"props":{"source":"fps","label":"FPS","decimals":0,"size":26,"label_size":11,"label_color":"#9ca4b8","align":"right","prism":true,"glow":2}},{"id":"ast_clk","type":"clock","x":444,"y":26,"w":240,"h":92,"z":1,"props":{"size":68,"color":"#f2f4f8","align":"right"}},{"id":"gpu_bg","type":"rect","x":16,"y":144,"w":688,"h":256,"z":0,"props":{"fill":"#13151c","fill2":"#1d202b","gradient":"vertical","alpha":228,"chamfer":12,"chamfer_corners":"tl_br","outline":"#9ba4bc","border_width":2,"glow":2,"pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":14,"pattern_spacing":12,"accent_line":"top","accent_color":"prism"}},{"id":"gpu_hdr","type":"text","x":36,"y":156,"w":648,"h":24,"z":1,"props":{"text":"GPU // ROG ASTRAL RTX 5080","size":16,"font":"ChakraPetch-Bold","color":"#e2e8f6","letter_spacing":2}},{"id":"gpu_gauge","type":"gauge","x":36,"y":192,"w":192,"h":192,"z":1,"props":{"source":"gpu_temp","label":"GPU °C","min":20,"thickness":16,"style":"segments","glow":3,"prism":true,"track":"#222532","warn":75,"hot":83,"decimals":1}},{"id":"gpu_temp","type":"value","x":244,"y":192,"w":212,"h":112,"z":1,"props":{"source":"gpu_temp","label":"NHIỆT ĐỘ","size":68,"label_size":13,"label_color":"#9ca4b8","warn":75,"hot":83,"prism":true,"glow":2}},{"id":"gpu_power","type":"value","x":472,"y":192,"w":212,"h":52,"z":1,"props":{"source":"gpu_power","label":"CÔNG SUẤT","size":24,"label_size":11,"color":"#f2f4f8","label_color":"#9ca4b8","align":"right"}},{"id":"gpu_clock","type":"value","x":472,"y":252,"w":212,"h":52,"z":1,"props":{"source":"gpu_clock","label":"XUNG GPU","decimals":0,"size":22,"label_size":11,"color":"#f2f4f8","label_color":"#9ca4b8","align":"right"}},{"id":"gpu_load","type":"bar","x":244,"y":316,"w":216,"h":68,"z":1,"props":{"source":"gpu_load","label":"TẢI GPU","style":"segments","segments":12,"skew":6,"prism":true,"thickness":14,"track":"#222532","warn":95,"label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"gpu_vram","type":"bar","x":472,"y":316,"w":212,"h":68,"z":1,"props":{"source":"gpu_vram","label":"VRAM","style":"segments","segments":12,"skew":6,"prism":true,"thickness":14,"track":"#222532","label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"cpu_bg","type":"rect","x":16,"y":416,"w":688,"h":244,"z":0,"props":{"fill":"#13151c","fill2":"#1d202b","gradient":"vertical","alpha":228,"chamfer":12,"chamfer_corners":"tr_bl","outline":"#8b94ab","border_width":2,"glow":2,"pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":14,"pattern_spacing":12,"accent_line":"top","accent_color":"prism"}},{"id":"cpu_hdr","type":"text","x":36,"y":428,"w":648,"h":24,"z":1,"props":{"text":"CPU // RYZEN 9 9950X3D","size":16,"font":"ChakraPetch-Bold","color":"#e2e8f6","letter_spacing":2}},{"id":"cpu_gauge","type":"gauge","x":36,"y":462,"w":184,"h":184,"z":1,"props":{"label":"CPU °C","min":20,"thickness":16,"style":"segments","glow":3,"prism":true,"track":"#222532","warn":80,"hot":90,"decimals":1}},{"id":"cpu_temp","type":"value","x":236,"y":462,"w":218,"h":108,"z":1,"props":{"label":"NHIỆT ĐỘ","size":68,"label_size":13,"label_color":"#9ca4b8","warn":80,"hot":90,"prism":true,"glow":2}},{"id":"cpu_power","type":"value","x":468,"y":462,"w":216,"h":50,"z":1,"props":{"source":"cpu_power","label":"CÔNG SUẤT","size":24,"label_size":11,"color":"#f2f4f8","label_color":"#9ca4b8","align":"right"}},{"id":"cpu_clock","type":"value","x":468,"y":520,"w":216,"h":50,"z":1,"props":{"source":"cpu_clock","label":"XUNG NHỊP","decimals":0,"size":22,"label_size":11,"color":"#f2f4f8","label_color":"#9ca4b8","align":"right"}},{"id":"cpu_load","type":"bar","x":236,"y":582,"w":448,"h":64,"z":1,"props":{"label":"TẢI CPU","style":"segments","segments":20,"skew":6,"prism":true,"thickness":14,"track":"#222532","warn":85,"hot":95,"decimals":1,"label_size":13,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"wat_bg","type":"rect","x":16,"y":676,"w":380,"h":188,"z":0,"props":{"fill":"#13151c","alpha":228,"chamfer":10,"chamfer_corners":"tl_br","outline":"#7b849b","pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":12,"pattern_spacing":12,"accent_line":"left","accent_color":"prism"}},{"id":"wat_hdr","type":"text","x":34,"y":688,"w":344,"h":22,"z":1,"props":{"text":"LOOP // LEAKSHIELD","size":14,"font":"ChakraPetch-Bold","color":"#c792ff","letter_spacing":2}},{"id":"water_temp","type":"value","x":34,"y":718,"w":168,"h":72,"z":1,"props":{"source":"water_temp","label":"NHIỆT NƯỚC","size":40,"label_size":11,"color":"#38bdf8","label_color":"#9ca4b8","warn":38,"hot":42}},{"id":"pump_rpm","type":"value","x":210,"y":718,"w":168,"h":72,"z":1,"props":{"source":"pump_rpm","label":"BƠM","decimals":0,"size":24,"label_size":11,"color":"#f2f4f8","label_color":"#9ca4b8","align":"right"}},{"id":"leak_pressure","type":"value","x":34,"y":796,"w":344,"h":56,"z":1,"props":{"source":"leak_pressure","label":"ÁP SUẤT LEAKSHIELD","size":30,"label_size":11,"color":"#c792ff","label_color":"#9ca4b8"}},{"id":"ram_bg","type":"rect","x":412,"y":676,"w":292,"h":188,"z":0,"props":{"fill":"#13151c","alpha":228,"chamfer":10,"chamfer_corners":"tr_bl","outline":"#747d94","pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":12,"pattern_spacing":12}},{"id":"ram_hdr","type":"text","x":430,"y":688,"w":256,"h":22,"z":1,"props":{"text":"MEMORY // DDR5","size":14,"font":"ChakraPetch-Bold","color":"#7dd3fc","letter_spacing":2}},{"id":"ram_used","type":"value","x":430,"y":718,"w":128,"h":72,"z":1,"props":{"source":"ram_used_gb","label":"ĐÃ DÙNG","size":28,"label_size":11,"color":"#f2f4f8","label_color":"#9ca4b8"}},{"id":"ram_temp","type":"value","x":564,"y":718,"w":122,"h":72,"z":1,"props":{"source":"ram_temp","label":"NHIỆT","size":28,"label_size":11,"color":"#c792ff","label_color":"#9ca4b8","align":"right","warn":55,"hot":70}},{"id":"ram_load","type":"bar","x":430,"y":798,"w":256,"h":54,"z":1,"props":{"source":"ram_load","label":"TẢI RAM","style":"segments","segments":14,"skew":6,"prism":true,"thickness":12,"track":"#222532","label_size":12,"value_size":17,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"gr_bg","type":"rect","x":16,"y":880,"w":688,"h":136,"z":0,"props":{"fill":"#13151c","alpha":228,"chamfer":10,"chamfer_corners":"bl","outline":"#747d94","pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":10,"pattern_spacing":12}},{"id":"gr_gpu","type":"graph","x":34,"y":892,"w":318,"h":112,"z":1,"props":{"source":"gpu_temp","label":"GPU 60s","color":"#a855f7","fill_alpha":65,"glow":3}},{"id":"gr_cpu","type":"graph","x":368,"y":892,"w":318,"h":112,"z":1,"props":{"label":"CPU 60s","color":"#38bdf8","fill_alpha":65,"glow":3}},{"id":"quota_bg","type":"rect","x":16,"y":1032,"w":688,"h":232,"z":0,"props":{"fill":"#13151c","alpha":228,"chamfer":12,"chamfer_corners":"tr_bl","outline":"#8b94ab","pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":10,"pattern_spacing":12,"accent_line":"bottom","accent_color":"prism"}},{"id":"q_hdr","type":"text","x":32,"y":1044,"w":104,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#e2e8f6","letter_spacing":1}},{"id":"q_h5","type":"text","x":148,"y":1044,"w":259,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#a8b0c4","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":429,"y":1044,"w":259,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#a8b0c4","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":32,"y":1077,"w":104,"h":30,"z":1,"props":{"text":"Claude","size":18,"font":"ChakraPetch-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":148,"y":1077,"w":193,"h":30,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#f08a5d","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":349,"y":1077,"w":58,"h":30,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":429,"y":1077,"w":193,"h":30,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#f08a5d","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":630,"y":1077,"w":58,"h":30,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":32,"y":1113,"w":104,"h":30,"z":1,"props":{"text":"GPT Plus","size":18,"font":"ChakraPetch-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":148,"y":1113,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#22c55e","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":349,"y":1113,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":429,"y":1113,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#22c55e","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":630,"y":1113,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":32,"y":1149,"w":104,"h":30,"z":1,"props":{"text":"GPT Biz","size":18,"font":"ChakraPetch-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":148,"y":1149,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#2dd4bf","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":349,"y":1149,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":429,"y":1149,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#2dd4bf","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":630,"y":1149,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":32,"y":1185,"w":104,"h":30,"z":1,"props":{"text":"Gemini","size":18,"font":"ChakraPetch-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":148,"y":1185,"w":193,"h":30,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#60a5fa","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":349,"y":1185,"w":58,"h":30,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":429,"y":1185,"w":193,"h":30,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#60a5fa","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":630,"y":1185,"w":58,"h":30,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":32,"y":1221,"w":104,"h":30,"z":1,"props":{"text":"DeepSeek","size":18,"font":"ChakraPetch-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":148,"y":1221,"w":193,"h":30,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#a78bfa","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":349,"y":1221,"w":58,"h":30,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":429,"y":1221,"w":193,"h":30,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#a78bfa","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":630,"y":1221,"w":58,"h":30,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}],"template":"rog_astral_doc","rev":4},"cyberpunk":{"name":"Neon Cyberpunk","orient":"landscape","background":{"type":"color","value":"#070614","fit":"cover"},"widgets":[{"id":"hdr_bg","type":"rect","x":16,"y":16,"w":1248,"h":64,"z":0,"props":{"fill":"#0e0c24","alpha":235,"radius":8,"outline":"#ff2bd6","border_width":2}},{"id":"cp_title","type":"text","x":40,"y":24,"w":456,"h":48,"z":1,"props":{"text":"NIGHT // TELEMETRY","size":28,"font":"ChakraPetch-Bold","color":"#00f5ff"}},{"id":"cp_date","type":"clock","x":512,"y":24,"w":256,"h":48,"z":1,"props":{"format":"%d/%m/%Y","size":22,"color":"#ff2bd6","font":"ChakraPetch-SemiBold","align":"center"}},{"id":"cp_clock","type":"clock","x":920,"y":24,"w":320,"h":48,"z":1,"props":{"format":"%H:%M:%S","size":40,"color":"#fcee0a","align":"right"}},{"id":"c1_bg","type":"rect","x":16,"y":96,"w":296,"h":304,"z":0,"props":{"fill":"#0e0c24","alpha":235,"radius":12,"outline":"#00f5ff","border_width":2}},{"id":"g_cpu","type":"gauge","x":40,"y":112,"w":248,"h":208,"z":1,"props":{"label":"CPU TEMP","thickness":26,"color":"#00f5ff","track":"#181838","warn":80,"hot":90,"decimals":1}},{"id":"v_cpu_load","type":"value","x":40,"y":328,"w":120,"h":64,"z":1,"props":{"source":"cpu_load","label":"TẢI","decimals":0,"size":32,"label_size":13,"color":"#00f5ff"}},{"id":"v_cpu_pwr","type":"value","x":168,"y":328,"w":120,"h":64,"z":1,"props":{"source":"cpu_power","label":"WATT","decimals":0,"size":32,"label_size":13,"color":"#fcee0a","align":"right"}},{"id":"c2_bg","type":"rect","x":328,"y":96,"w":296,"h":304,"z":0,"props":{"fill":"#0e0c24","alpha":235,"radius":12,"outline":"#ff2bd6","border_width":2}},{"id":"g_gpu","type":"gauge","x":352,"y":112,"w":248,"h":208,"z":1,"props":{"source":"gpu_temp","label":"GPU TEMP","thickness":26,"color":"#ff2bd6","track":"#281430","warn":75,"hot":83,"decimals":1}},{"id":"v_gpu_load","type":"value","x":352,"y":328,"w":120,"h":64,"z":1,"props":{"source":"gpu_load","label":"TẢI","decimals":0,"size":32,"label_size":13,"color":"#ff2bd6"}},{"id":"v_gpu_vram","type":"value","x":480,"y":328,"w":120,"h":64,"z":1,"props":{"source":"gpu_vram","label":"VRAM","decimals":0,"size":32,"label_size":13,"color":"#00f5ff","align":"right"}},{"id":"c3_bg","type":"rect","x":640,"y":96,"w":296,"h":304,"z":0,"props":{"fill":"#0e0c24","alpha":235,"radius":12,"outline":"#00f5ff","border_width":2}},{"id":"g_ram","type":"gauge","x":664,"y":112,"w":248,"h":208,"z":1,"props":{"source":"ram_load","label":"RAM","thickness":26,"color":"#fcee0a","track":"#242230"}},{"id":"v_ram_used","type":"value","x":664,"y":328,"w":128,"h":64,"z":1,"props":{"source":"ram_used_gb","label":"ĐÃ DÙNG","size":28,"label_size":13}},{"id":"v_ram_tmp","type":"value","x":800,"y":328,"w":112,"h":64,"z":1,"props":{"source":"ram_temp","label":"NHIỆT","size":28,"label_size":13,"color":"#00f5ff","align":"right"}},{"id":"c4_bg","type":"rect","x":952,"y":96,"w":312,"h":304,"z":0,"props":{"fill":"#0e0c24","alpha":235,"radius":12,"outline":"#ff2bd6","border_width":2}},{"id":"v_fps","type":"value","x":976,"y":112,"w":264,"h":96,"z":1,"props":{"source":"fps","label":"FPS","decimals":0,"size":64,"label_size":14,"color":"#fcee0a"}},{"id":"v_water","type":"value","x":976,"y":216,"w":128,"h":80,"z":1,"props":{"source":"water_temp","label":"NƯỚC","size":40,"label_size":13,"color":"#00f5ff","warn":38,"hot":42}},{"id":"v_flow","type":"value","x":1112,"y":216,"w":128,"h":80,"z":1,"props":{"source":"water_flow","label":"LƯU LƯỢNG","size":32,"label_size":13,"color":"#ff2bd6","align":"right"}},{"id":"v_pump","type":"value","x":976,"y":312,"w":264,"h":72,"z":1,"props":{"source":"pump_rpm","label":"BƠM","decimals":0,"size":36,"label_size":13,"color":"#00f5ff"}},{"id":"b1_bg","type":"rect","x":16,"y":416,"w":336,"h":288,"z":0,"props":{"fill":"#0e0c24","alpha":235,"radius":12,"outline":"#00f5ff","border_width":2}},{"id":"gr_cpu","type":"graph","x":32,"y":432,"w":304,"h":256,"z":1,"props":{"label":"CPU TEMP 60s","color":"#00f5ff","fill_alpha":65,"line_width":4,"glow":6,"value_size":24}},{"id":"b2_bg","type":"rect","x":368,"y":416,"w":336,"h":288,"z":0,"props":{"fill":"#0e0c24","alpha":235,"radius":12,"outline":"#ff2bd6","border_width":2}},{"id":"gr_gpu","type":"graph","x":384,"y":432,"w":304,"h":256,"z":1,"props":{"source":"gpu_temp","label":"GPU TEMP 60s","color":"#ff2bd6","fill_alpha":65,"line_width":4,"glow":6,"value_size":24}},{"id":"b3_bg","type":"rect","x":720,"y":416,"w":544,"h":288,"z":0,"props":{"fill":"#0e0c24","alpha":235,"radius":12,"outline":"#fcee0a","border_width":2}},{"id":"q_hdr","type":"text","x":736,"y":428,"w":96,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#fcee0a","letter_spacing":1}},{"id":"q_h5","type":"text","x":842,"y":428,"w":195,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#00f5ff","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":1053,"y":428,"w":195,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#00f5ff","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":736,"y":460,"w":96,"h":40,"z":1,"props":{"text":"Claude","size":17,"font":"BeVietnamPro-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":842,"y":460,"w":133,"h":40,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#f08a5d","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":983,"y":460,"w":54,"h":40,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":17,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":1053,"y":460,"w":133,"h":40,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#f08a5d","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":1194,"y":460,"w":54,"h":40,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":17,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":736,"y":508,"w":96,"h":40,"z":1,"props":{"text":"GPT Plus","size":17,"font":"BeVietnamPro-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":842,"y":508,"w":133,"h":40,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#22c55e","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":983,"y":508,"w":54,"h":40,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":17,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":1053,"y":508,"w":133,"h":40,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#22c55e","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":1194,"y":508,"w":54,"h":40,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":17,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":736,"y":556,"w":96,"h":40,"z":1,"props":{"text":"GPT Biz","size":17,"font":"BeVietnamPro-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":842,"y":556,"w":133,"h":40,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#2dd4bf","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":983,"y":556,"w":54,"h":40,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":17,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":1053,"y":556,"w":133,"h":40,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#2dd4bf","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":1194,"y":556,"w":54,"h":40,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":17,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":736,"y":604,"w":96,"h":40,"z":1,"props":{"text":"Gemini","size":17,"font":"BeVietnamPro-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":842,"y":604,"w":133,"h":40,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#60a5fa","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":983,"y":604,"w":54,"h":40,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":17,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":1053,"y":604,"w":133,"h":40,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#60a5fa","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":1194,"y":604,"w":54,"h":40,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":17,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":736,"y":652,"w":96,"h":40,"z":1,"props":{"text":"DeepSeek","size":17,"font":"BeVietnamPro-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":842,"y":652,"w":133,"h":40,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#a78bfa","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":983,"y":652,"w":54,"h":40,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":17,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":1053,"y":652,"w":133,"h":40,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#a78bfa","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":1194,"y":652,"w":54,"h":40,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":17,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}],"template":"cyberpunk","rev":4},"toigian":{"name":"Tối giản đồng hồ","orient":"landscape","background":{"type":"color","value":"#090b10","fit":"cover"},"widgets":[{"id":"clk_main","type":"clock","x":160,"y":44,"w":960,"h":224,"z":1,"props":{"size":200,"color":"#f8fafc","align":"center"}},{"id":"clk_date","type":"clock","x":320,"y":276,"w":640,"h":48,"z":1,"props":{"format":"%A, %d/%m/%Y","size":30,"color":"#8b9bb4","font":"BeVietnamPro-SemiBold","align":"center"}},{"id":"divider","type":"rect","x":160,"y":340,"w":960,"h":2,"z":0,"props":{"fill":"#252e3f","alpha":255,"radius":1,"outline":"","border_width":0}},{"id":"c1_bg","type":"rect","x":48,"y":364,"w":376,"h":144,"z":0,"props":{"fill":"#11151f","alpha":225,"outline":"#222a3a"}},{"id":"m_cpu","type":"value","x":64,"y":380,"w":344,"h":112,"z":1,"props":{"label":"CPU","size":56,"color":"#f8fafc","align":"center","warn":80,"hot":90}},{"id":"c2_bg","type":"rect","x":452,"y":364,"w":376,"h":144,"z":0,"props":{"fill":"#11151f","alpha":225,"outline":"#222a3a"}},{"id":"m_gpu","type":"value","x":468,"y":380,"w":344,"h":112,"z":1,"props":{"source":"gpu_temp","label":"GPU","size":56,"color":"#f8fafc","align":"center","warn":75,"hot":83}},{"id":"c3_bg","type":"rect","x":856,"y":364,"w":376,"h":144,"z":0,"props":{"fill":"#11151f","alpha":225,"outline":"#222a3a"}},{"id":"m_water","type":"value","x":872,"y":380,"w":344,"h":112,"z":1,"props":{"source":"water_temp","label":"NƯỚC","size":56,"color":"#38bdf8","align":"center","warn":38,"hot":42}},{"id":"q_bg","type":"rect","x":48,"y":532,"w":1184,"h":144,"z":0,"props":{"fill":"#11151f","alpha":225,"outline":"#222a3a"}},{"id":"q_hdr","type":"text","x":72,"y":546,"w":320,"h":24,"z":1,"props":{"text":"AI QUOTA · TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#8b9bb4"}},{"id":"q_claude_tuan","type":"bar","x":72,"y":582,"w":208,"h":80,"z":1,"props":{"source":"quota_claude_tuan","label":"Claude","thickness":10,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":26,"label_font":"BeVietnamPro-SemiBold","label_color":"#f08a5d"}},{"id":"q_chatgpt_tuan","type":"bar","x":304,"y":582,"w":208,"h":80,"z":1,"props":{"source":"quota_chatgpt_tuan","label":"GPT Plus","thickness":10,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":26,"label_font":"BeVietnamPro-SemiBold","label_color":"#22c55e"}},{"id":"q_chatgptbiz_tuan","type":"bar","x":536,"y":582,"w":208,"h":80,"z":1,"props":{"source":"quota_chatgptbiz_tuan","label":"GPT Biz","thickness":10,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":26,"label_font":"BeVietnamPro-SemiBold","label_color":"#2dd4bf"}},{"id":"q_gemini_tuan","type":"bar","x":768,"y":582,"w":208,"h":80,"z":1,"props":{"source":"quota_gemini_tuan","label":"Gemini","thickness":10,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":26,"label_font":"BeVietnamPro-SemiBold","label_color":"#60a5fa"}},{"id":"q_opencode_tuan","type":"bar","x":1000,"y":582,"w":208,"h":80,"z":1,"props":{"source":"quota_opencode_tuan","label":"DeepSeek","thickness":10,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":26,"label_font":"BeVietnamPro-SemiBold","label_color":"#a78bfa"}}],"template":"toigian","rev":4},"tannuoc":{"name":"Tản nước","orient":"landscape","background":{"type":"color","value":"#040b12","fit":"cover"},"widgets":[{"id":"hdr_bg","type":"rect","x":16,"y":16,"w":1248,"h":64,"z":0,"props":{"fill":"#091826","alpha":235,"radius":12,"outline":"#164e63"}},{"id":"w_title","type":"text","x":40,"y":24,"w":480,"h":48,"z":1,"props":{"text":"TẢN NHIỆT NƯỚC · CUSTOM LOOP","size":25,"font":"ChakraPetch-Bold","color":"#22d3ee"}},{"id":"w_cpu","type":"value","x":560,"y":24,"w":184,"h":48,"z":1,"props":{"label":"CPU","size":26,"label_size":11,"color":"#e0f2fe","warn":80,"hot":90}},{"id":"w_gpu","type":"value","x":760,"y":24,"w":184,"h":48,"z":1,"props":{"source":"gpu_temp","label":"GPU","size":26,"label_size":11,"color":"#e0f2fe","warn":75,"hot":83}},{"id":"w_clk","type":"clock","x":1040,"y":24,"w":200,"h":48,"z":1,"props":{"size":38,"color":"#bae6fd","align":"right"}},{"id":"wat_bg","type":"rect","x":16,"y":96,"w":368,"h":280,"z":0,"props":{"fill":"#091826","alpha":235,"radius":14,"outline":"#22d3ee","border_width":2}},{"id":"g_water","type":"gauge","x":32,"y":112,"w":208,"h":208,"z":1,"props":{"source":"water_temp","label":"NƯỚC","min":20,"max":50,"thickness":22,"color":"#22d3ee","track":"#102a3c","warn":38,"hot":42,"decimals":1}},{"id":"v_water","type":"value","x":248,"y":120,"w":120,"h":96,"z":1,"props":{"source":"water_temp","label":"HIỆN TẠI","size":42,"label_size":13,"color":"#22d3ee","align":"right","warn":38,"hot":42}},{"id":"v_delta","type":"value","x":248,"y":224,"w":120,"h":96,"z":1,"props":{"source":"water_delta","label":"DELTA CPU","size":40,"label_size":13,"color":"#38bdf8","align":"right","warn":35,"hot":45}},{"id":"wat_sub","type":"text","x":32,"y":336,"w":336,"h":24,"z":1,"props":{"text":"Chênh lệch nhiệt độ CPU - Nước","size":14,"color":"#7dd3fc","align":"center"}},{"id":"fp_bg","type":"rect","x":400,"y":96,"w":448,"h":280,"z":0,"props":{"fill":"#091826","alpha":235,"radius":14,"outline":"#164e63"}},{"id":"v_flow","type":"value","x":424,"y":112,"w":192,"h":128,"z":1,"props":{"source":"water_flow","label":"LƯU LƯỢNG","label_size":15,"color":"#34d399"}},{"id":"v_pump_rpm","type":"value","x":632,"y":112,"w":192,"h":128,"z":1,"props":{"source":"pump_rpm","label":"TỐC ĐỘ BƠM","decimals":0,"size":44,"label_size":15,"color":"#22d3ee","align":"right"}},{"id":"b_pump_pwm","type":"bar","x":424,"y":256,"w":400,"h":56,"z":1,"props":{"source":"pump_pwm","label":"CÔNG SUẤT BƠM (PWM)","thickness":14,"color":"#22d3ee","track":"#102a3c","value_size":22}},{"id":"b_delta","type":"bar","x":424,"y":320,"w":400,"h":48,"z":1,"props":{"source":"water_delta","label":"DELTA CPU–NƯỚC","max":60,"thickness":12,"color":"#38bdf8","track":"#102a3c","warn":35,"hot":45,"decimals":1,"label_size":13}},{"id":"gr_bg","type":"rect","x":864,"y":96,"w":400,"h":280,"z":0,"props":{"fill":"#091826","alpha":235,"radius":14,"outline":"#164e63"}},{"id":"gr_water","type":"graph","x":880,"y":112,"w":368,"h":248,"z":1,"props":{"source":"water_temp","label":"NHIỆT ĐỘ NƯỚC 60s","color":"#22d3ee","fill_alpha":65,"value_size":22}},{"id":"fans_bg","type":"rect","x":16,"y":392,"w":1248,"h":312,"z":0,"props":{"fill":"#091826","alpha":235,"radius":14,"outline":"#164e63"}},{"id":"fans_hdr","type":"text","x":40,"y":408,"w":480,"h":28,"z":1,"props":{"text":"7 KÊNH QUẠT HỆ THỐNG","size":18,"font":"ChakraPetch-Bold","color":"#7dd3fc"}},{"id":"fan0","type":"value","x":40,"y":448,"w":288,"h":64,"z":1,"props":{"source":"fan_0","decimals":0,"size":40,"label_size":15,"color":"#e0f2fe"}},{"id":"fan0_pwm","type":"bar","x":40,"y":520,"w":288,"h":40,"z":1,"props":{"source":"fan_0_pwm","label":"PWM","thickness":10,"color":"#38bdf8","track":"#102a3c","label_size":12,"value_size":16}},{"id":"fan1","type":"value","x":344,"y":448,"w":288,"h":64,"z":1,"props":{"source":"fan_1","decimals":0,"size":40,"label_size":15,"color":"#e0f2fe"}},{"id":"fan1_pwm","type":"bar","x":344,"y":520,"w":288,"h":40,"z":1,"props":{"source":"fan_1_pwm","label":"PWM","thickness":10,"color":"#38bdf8","track":"#102a3c","label_size":12,"value_size":16}},{"id":"fan2","type":"value","x":648,"y":448,"w":288,"h":64,"z":1,"props":{"source":"fan_2","decimals":0,"size":40,"label_size":15,"color":"#e0f2fe"}},{"id":"fan2_pwm","type":"bar","x":648,"y":520,"w":288,"h":40,"z":1,"props":{"source":"fan_2_pwm","label":"PWM","thickness":10,"color":"#38bdf8","track":"#102a3c","label_size":12,"value_size":16}},{"id":"fan3","type":"value","x":952,"y":448,"w":288,"h":64,"z":1,"props":{"source":"fan_3","decimals":0,"size":40,"label_size":15,"color":"#e0f2fe"}},{"id":"fan3_pwm","type":"bar","x":952,"y":520,"w":288,"h":40,"z":1,"props":{"source":"fan_3_pwm","label":"PWM","thickness":10,"color":"#38bdf8","track":"#102a3c","label_size":12,"value_size":16}},{"id":"fan4","type":"value","x":40,"y":576,"w":288,"h":64,"z":1,"props":{"source":"fan_4","decimals":0,"size":40,"label_size":15,"color":"#e0f2fe"}},{"id":"fan4_pwm","type":"bar","x":40,"y":648,"w":288,"h":40,"z":1,"props":{"source":"fan_4_pwm","label":"PWM","thickness":10,"color":"#38bdf8","track":"#102a3c","label_size":12,"value_size":16}},{"id":"fan5","type":"value","x":344,"y":576,"w":288,"h":64,"z":1,"props":{"source":"fan_5","decimals":0,"size":40,"label_size":15,"color":"#e0f2fe"}},{"id":"fan5_pwm","type":"bar","x":344,"y":648,"w":288,"h":40,"z":1,"props":{"source":"fan_5_pwm","label":"PWM","thickness":10,"color":"#38bdf8","track":"#102a3c","label_size":12,"value_size":16}},{"id":"fan6","type":"value","x":648,"y":576,"w":288,"h":64,"z":1,"props":{"source":"fan_6","decimals":0,"size":40,"label_size":15,"color":"#e0f2fe"}},{"id":"fan6_pwm","type":"bar","x":648,"y":648,"w":288,"h":40,"z":1,"props":{"source":"fan_6_pwm","label":"PWM","thickness":10,"color":"#38bdf8","track":"#102a3c","label_size":12,"value_size":16}},{"id":"ram_t_sum","type":"value","x":952,"y":576,"w":288,"h":112,"z":1,"props":{"source":"ram_temp","label":"NHIỆT RAM CAO NHẤT","label_size":14,"color":"#7dd3fc","warn":55,"hot":70}}],"template":"tannuoc","rev":4},"ai_quota":{"name":"AI Quota","orient":"landscape","background":{"type":"color","value":"#080c14","fit":"cover"},"widgets":[{"id":"hdr_bg","type":"rect","x":16,"y":16,"w":1248,"h":64,"z":0,"props":{"fill":"#101726","alpha":235,"radius":12,"outline":"#25334d"}},{"id":"ai_title","type":"text","x":40,"y":24,"w":380,"h":48,"z":1,"props":{"text":"AI QUOTA · CÒN LẠI","size":28,"font":"ChakraPetch-Bold"}},{"id":"ai_legend","type":"text","x":436,"y":24,"w":540,"h":48,"z":1,"props":{"text":">50% Ổn  ·  20–50% Vàng  ·  <20% Đỏ","size":16,"color":"#94a3b8","align":"center"}},{"id":"ai_clk","type":"clock","x":1040,"y":24,"w":200,"h":48,"z":1,"props":{"size":38,"align":"right"}},{"id":"claude_bg","type":"rect","x":16,"y":96,"w":240,"h":608,"z":0,"props":{"fill":"#101726","alpha":235,"outline":"#2a3b58","accent_line":"top","accent_color":"#f08a5d"}},{"id":"claude_hdr","type":"text","x":28,"y":114,"w":216,"h":34,"z":1,"props":{"text":"CLAUDE","size":22,"font":"ChakraPetch-Bold","color":"#f08a5d","align":"center","letter_spacing":1}},{"id":"claude_g5","type":"gauge","x":48,"y":160,"w":176,"h":176,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"color":"#f08a5d","track":"#1b2638","warn":50,"hot":20,"invert_threshold":true,"value_size":40}},{"id":"claude_g5_lbl","type":"text","x":32,"y":340,"w":208,"h":24,"z":1,"props":{"text":"CỬA SỔ 5H","size":16,"font":"ChakraPetch-SemiBold","color":"#8491a6","align":"center"}},{"id":"claude_b5","type":"bar","x":32,"y":376,"w":208,"h":84,"z":1,"props":{"source":"quota_claude_5h","label":"5H","thickness":14,"color":"#f08a5d","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"claude_bt","type":"bar","x":32,"y":476,"w":208,"h":84,"z":1,"props":{"source":"quota_claude_tuan","label":"TUẦN","thickness":14,"color":"#f08a5d","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"claude_vt","type":"value","x":32,"y":572,"w":208,"h":96,"z":1,"props":{"source":"quota_claude_tuan","label":"TUẦN CÒN LẠI","decimals":0,"size":46,"color":"#f08a5d","align":"center","warn":50,"hot":20,"invert_threshold":true}},{"id":"chatgpt_bg","type":"rect","x":268,"y":96,"w":240,"h":608,"z":0,"props":{"fill":"#101726","alpha":235,"outline":"#2a3b58","accent_line":"top","accent_color":"#22c55e"}},{"id":"chatgpt_hdr","type":"text","x":280,"y":114,"w":216,"h":34,"z":1,"props":{"text":"GPT PLUS","size":22,"font":"ChakraPetch-Bold","color":"#22c55e","align":"center","letter_spacing":1}},{"id":"chatgpt_g5","type":"gauge","x":300,"y":160,"w":176,"h":176,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"color":"#22c55e","track":"#1b2638","warn":50,"hot":20,"invert_threshold":true,"value_size":40}},{"id":"chatgpt_g5_lbl","type":"text","x":284,"y":340,"w":208,"h":24,"z":1,"props":{"text":"CỬA SỔ 5H","size":16,"font":"ChakraPetch-SemiBold","color":"#8491a6","align":"center"}},{"id":"chatgpt_b5","type":"bar","x":284,"y":376,"w":208,"h":84,"z":1,"props":{"source":"quota_chatgpt_5h","label":"5H","thickness":14,"color":"#22c55e","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"chatgpt_bt","type":"bar","x":284,"y":476,"w":208,"h":84,"z":1,"props":{"source":"quota_chatgpt_tuan","label":"TUẦN","thickness":14,"color":"#22c55e","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"chatgpt_vt","type":"value","x":284,"y":572,"w":208,"h":96,"z":1,"props":{"source":"quota_chatgpt_tuan","label":"TUẦN CÒN LẠI","decimals":0,"size":46,"color":"#22c55e","align":"center","warn":50,"hot":20,"invert_threshold":true}},{"id":"chatgptbiz_bg","type":"rect","x":520,"y":96,"w":240,"h":608,"z":0,"props":{"fill":"#101726","alpha":235,"outline":"#2a3b58","accent_line":"top","accent_color":"#2dd4bf"}},{"id":"chatgptbiz_hdr","type":"text","x":532,"y":114,"w":216,"h":34,"z":1,"props":{"text":"GPT BIZ","size":22,"font":"ChakraPetch-Bold","color":"#2dd4bf","align":"center","letter_spacing":1}},{"id":"chatgptbiz_g5","type":"gauge","x":552,"y":160,"w":176,"h":176,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"color":"#2dd4bf","track":"#1b2638","warn":50,"hot":20,"invert_threshold":true,"value_size":40}},{"id":"chatgptbiz_g5_lbl","type":"text","x":536,"y":340,"w":208,"h":24,"z":1,"props":{"text":"CỬA SỔ 5H","size":16,"font":"ChakraPetch-SemiBold","color":"#8491a6","align":"center"}},{"id":"chatgptbiz_b5","type":"bar","x":536,"y":376,"w":208,"h":84,"z":1,"props":{"source":"quota_chatgptbiz_5h","label":"5H","thickness":14,"color":"#2dd4bf","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"chatgptbiz_bt","type":"bar","x":536,"y":476,"w":208,"h":84,"z":1,"props":{"source":"quota_chatgptbiz_tuan","label":"TUẦN","thickness":14,"color":"#2dd4bf","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"chatgptbiz_vt","type":"value","x":536,"y":572,"w":208,"h":96,"z":1,"props":{"source":"quota_chatgptbiz_tuan","label":"TUẦN CÒN LẠI","decimals":0,"size":46,"color":"#2dd4bf","align":"center","warn":50,"hot":20,"invert_threshold":true}},{"id":"gemini_bg","type":"rect","x":772,"y":96,"w":240,"h":608,"z":0,"props":{"fill":"#101726","alpha":235,"outline":"#2a3b58","accent_line":"top","accent_color":"#60a5fa"}},{"id":"gemini_hdr","type":"text","x":784,"y":114,"w":216,"h":34,"z":1,"props":{"text":"GEMINI","size":22,"font":"ChakraPetch-Bold","color":"#60a5fa","align":"center","letter_spacing":1}},{"id":"gemini_g5","type":"gauge","x":804,"y":160,"w":176,"h":176,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"color":"#60a5fa","track":"#1b2638","warn":50,"hot":20,"invert_threshold":true,"value_size":40}},{"id":"gemini_g5_lbl","type":"text","x":788,"y":340,"w":208,"h":24,"z":1,"props":{"text":"CỬA SỔ 5H","size":16,"font":"ChakraPetch-SemiBold","color":"#8491a6","align":"center"}},{"id":"gemini_b5","type":"bar","x":788,"y":376,"w":208,"h":84,"z":1,"props":{"source":"quota_gemini_5h","label":"5H","thickness":14,"color":"#60a5fa","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"gemini_bt","type":"bar","x":788,"y":476,"w":208,"h":84,"z":1,"props":{"source":"quota_gemini_tuan","label":"TUẦN","thickness":14,"color":"#60a5fa","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"gemini_vt","type":"value","x":788,"y":572,"w":208,"h":96,"z":1,"props":{"source":"quota_gemini_tuan","label":"TUẦN CÒN LẠI","decimals":0,"size":46,"color":"#60a5fa","align":"center","warn":50,"hot":20,"invert_threshold":true}},{"id":"opencode_bg","type":"rect","x":1024,"y":96,"w":240,"h":608,"z":0,"props":{"fill":"#101726","alpha":235,"outline":"#2a3b58","accent_line":"top","accent_color":"#a78bfa"}},{"id":"opencode_hdr","type":"text","x":1036,"y":114,"w":216,"h":34,"z":1,"props":{"text":"DEEPSEEK","size":22,"font":"ChakraPetch-Bold","color":"#a78bfa","align":"center","letter_spacing":1}},{"id":"opencode_g5","type":"gauge","x":1056,"y":160,"w":176,"h":176,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"color":"#a78bfa","track":"#1b2638","warn":50,"hot":20,"invert_threshold":true,"value_size":40}},{"id":"opencode_g5_lbl","type":"text","x":1040,"y":340,"w":208,"h":24,"z":1,"props":{"text":"CỬA SỔ 5H","size":16,"font":"ChakraPetch-SemiBold","color":"#8491a6","align":"center"}},{"id":"opencode_b5","type":"bar","x":1040,"y":376,"w":208,"h":84,"z":1,"props":{"source":"quota_opencode_5h","label":"5H","thickness":14,"color":"#a78bfa","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"opencode_bt","type":"bar","x":1040,"y":476,"w":208,"h":84,"z":1,"props":{"source":"quota_opencode_tuan","label":"TUẦN","thickness":14,"color":"#a78bfa","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"opencode_bm","type":"bar","x":1040,"y":576,"w":208,"h":84,"z":1,"props":{"source":"quota_opencode_thang","label":"THÁNG","thickness":14,"color":"#a78bfa","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}}],"template":"ai_quota","rev":4},"mang_odia":{"name":"Mạng & Ổ đĩa","orient":"landscape","background":{"type":"color","value":"#090a0d","fit":"cover"},"widgets":[{"id":"hdr_bg","type":"rect","x":16,"y":16,"w":1248,"h":64,"z":0,"props":{"fill":"#12151c","alpha":235,"radius":12,"outline":"#2b3140"}},{"id":"io_title","type":"text","x":40,"y":24,"w":480,"h":48,"z":1,"props":{"text":"MẠNG & Ổ ĐĨA · I/O MONITOR","size":25,"font":"ChakraPetch-Bold","color":"#f59e0b"}},{"id":"io_max_ssd","type":"value","x":520,"y":24,"w":240,"h":48,"z":1,"props":{"source":"disk_temp","label":"SSD CAO NHẤT","decimals":0,"size":26,"label_size":11,"align":"center","warn":60,"hot":70}},{"id":"io_clk","type":"clock","x":1040,"y":24,"w":200,"h":48,"z":1,"props":{"format":"%H:%M:%S","size":36,"align":"right"}},{"id":"rx_bg","type":"rect","x":16,"y":96,"w":616,"h":288,"z":0,"props":{"fill":"#12151c","alpha":235,"radius":14,"outline":"#10b981"}},{"id":"v_rx","type":"value","x":40,"y":112,"w":240,"h":112,"z":1,"props":{"source":"net_rx","label":"TẢI XUỐNG (RX)","decimals":2,"label_size":15,"color":"#10b981"}},{"id":"rx_note","type":"text","x":40,"y":256,"w":240,"h":104,"z":1,"props":{"text":"Băng thông nhận\n60 giây gần nhất","size":16,"color":"#6b7a90"}},{"id":"gr_rx","type":"graph","x":296,"y":112,"w":320,"h":256,"z":1,"props":{"source":"net_rx","label":"MẠNG NHẬN 60s","show_value":false,"color":"#10b981","fill_alpha":65,"decimals":2}},{"id":"tx_bg","type":"rect","x":648,"y":96,"w":616,"h":288,"z":0,"props":{"fill":"#12151c","alpha":235,"radius":14,"outline":"#38bdf8"}},{"id":"v_tx","type":"value","x":672,"y":112,"w":240,"h":112,"z":1,"props":{"source":"net_tx","label":"TẢI LÊN (TX)","decimals":2,"label_size":15,"color":"#38bdf8"}},{"id":"tx_note","type":"text","x":672,"y":256,"w":240,"h":104,"z":1,"props":{"text":"Băng thông gửi\n60 giây gần nhất","size":16,"color":"#6b7a90"}},{"id":"gr_tx","type":"graph","x":928,"y":112,"w":320,"h":256,"z":1,"props":{"source":"net_tx","label":"MẠNG GỬI 60s","show_value":false,"color":"#38bdf8","fill_alpha":65,"decimals":2}},{"id":"dio_bg","type":"rect","x":16,"y":400,"w":568,"h":304,"z":0,"props":{"fill":"#12151c","alpha":235,"radius":14,"outline":"#f59e0b"}},{"id":"v_dr","type":"value","x":40,"y":416,"w":256,"h":104,"z":1,"props":{"source":"disk_read","label":"ĐỌC Ổ ĐĨA","size":44,"label_size":15,"color":"#f59e0b"}},{"id":"v_dw","type":"value","x":304,"y":416,"w":256,"h":104,"z":1,"props":{"source":"disk_write","label":"GHI Ổ ĐĨA","size":44,"label_size":15,"color":"#f97316","align":"right"}},{"id":"gr_dr","type":"graph","x":40,"y":536,"w":256,"h":152,"z":1,"props":{"source":"disk_read","label":"ĐỌC 60s","show_value":false,"color":"#f59e0b"}},{"id":"gr_dw","type":"graph","x":304,"y":536,"w":256,"h":152,"z":1,"props":{"source":"disk_write","label":"GHI 60s","show_value":false,"color":"#f97316"}},{"id":"ssd_bg","type":"rect","x":600,"y":400,"w":664,"h":304,"z":0,"props":{"fill":"#12151c","alpha":235,"radius":14,"outline":"#2b3140"}},{"id":"ssd_hdr","type":"text","x":624,"y":416,"w":400,"h":28,"z":1,"props":{"text":"NHIỆT ĐỘ 4 Ổ SSD NVME","size":18,"font":"ChakraPetch-Bold","color":"#cbd5e1"}},{"id":"s0_v","type":"value","x":624,"y":456,"w":296,"h":72,"z":1,"props":{"source":"disk_0_temp","decimals":0,"size":44,"label_size":14,"warn":60,"hot":70}},{"id":"s0_b","type":"bar","x":624,"y":536,"w":296,"h":24,"z":1,"props":{"source":"disk_0_temp","show_label":false,"show_value":false,"min":20,"max":85,"thickness":14,"color":"#f59e0b","warn":60,"hot":70}},{"id":"s1_v","type":"value","x":944,"y":456,"w":296,"h":72,"z":1,"props":{"source":"disk_1_temp","decimals":0,"size":44,"label_size":14,"warn":60,"hot":70}},{"id":"s1_b","type":"bar","x":944,"y":536,"w":296,"h":24,"z":1,"props":{"source":"disk_1_temp","show_label":false,"show_value":false,"min":20,"max":85,"thickness":14,"color":"#f59e0b","warn":60,"hot":70}},{"id":"s2_v","type":"value","x":624,"y":576,"w":296,"h":72,"z":1,"props":{"source":"disk_2_temp","decimals":0,"size":44,"label_size":14,"warn":60,"hot":70}},{"id":"s2_b","type":"bar","x":624,"y":656,"w":296,"h":24,"z":1,"props":{"source":"disk_2_temp","show_label":false,"show_value":false,"min":20,"max":85,"thickness":14,"color":"#f59e0b","warn":60,"hot":70}},{"id":"s3_v","type":"value","x":944,"y":576,"w":296,"h":72,"z":1,"props":{"source":"disk_3_temp","decimals":0,"size":44,"label_size":14,"warn":60,"hot":70}},{"id":"s3_b","type":"bar","x":944,"y":656,"w":296,"h":24,"z":1,"props":{"source":"disk_3_temp","show_label":false,"show_value":false,"min":20,"max":85,"thickness":14,"color":"#f59e0b","warn":60,"hot":70}}],"template":"mang_odia","rev":4},"hud_game":{"name":"HUD Game","orient":"landscape","background":{"type":"video","value":"bg_rog.h264","fit":"cover"},"widgets":[{"id":"fps_bg","type":"rect","x":24,"y":24,"w":384,"h":200,"z":0,"props":{"fill":"#070a10","alpha":190,"chamfer":16,"outline":"#22c55e","border_width":2}},{"id":"hud_fps","type":"value","x":40,"y":32,"w":352,"h":184,"z":1,"props":{"source":"fps","label":"FPS","decimals":0,"size":144,"label_size":18,"color":"#22c55e","align":"center"}},{"id":"clk_bg","type":"rect","x":1008,"y":24,"w":248,"h":88,"z":0,"props":{"fill":"#070a10","alpha":190,"chamfer":12}},{"id":"hud_clk","type":"clock","x":1024,"y":32,"w":216,"h":72,"z":1,"props":{"size":56,"align":"center"}},{"id":"p1_bg","type":"rect","x":24,"y":528,"w":296,"h":168,"z":0,"props":{"fill":"#070a10","alpha":195,"chamfer":14,"outline":"#00e5ff"}},{"id":"hud_gpu_t","type":"value","x":40,"y":544,"w":264,"h":136,"z":1,"props":{"source":"gpu_temp","label":"GPU","size":72,"color":"#00e5ff","align":"center","warn":75,"hot":83}},{"id":"p2_bg","type":"rect","x":336,"y":528,"w":296,"h":168,"z":0,"props":{"fill":"#070a10","alpha":195,"chamfer":14,"outline":"#00e5ff"}},{"id":"hud_gpu_l","type":"value","x":352,"y":544,"w":264,"h":96,"z":1,"props":{"source":"gpu_load","label":"GPU LOAD","decimals":0,"size":56,"label_size":14,"align":"center"}},{"id":"hud_gpu_lb","type":"bar","x":352,"y":648,"w":264,"h":24,"z":1,"props":{"source":"gpu_load","show_label":false,"show_value":false,"thickness":14,"track":"#1a2230"}},{"id":"p3_bg","type":"rect","x":648,"y":528,"w":296,"h":168,"z":0,"props":{"fill":"#070a10","alpha":195,"chamfer":14,"outline":"#a855f7"}},{"id":"hud_vram","type":"value","x":664,"y":544,"w":264,"h":96,"z":1,"props":{"source":"gpu_vram","label":"VRAM","decimals":0,"size":56,"label_size":14,"color":"#c084fc","align":"center"}},{"id":"hud_vram_b","type":"bar","x":664,"y":648,"w":264,"h":24,"z":1,"props":{"source":"gpu_vram","show_label":false,"show_value":false,"thickness":14,"color":"#a855f7","track":"#1a2230"}},{"id":"p4_bg","type":"rect","x":960,"y":528,"w":296,"h":168,"z":0,"props":{"fill":"#070a10","alpha":195,"chamfer":14,"outline":"#f59e0b"}},{"id":"hud_cpu_t","type":"value","x":976,"y":544,"w":264,"h":96,"z":1,"props":{"label":"CPU","size":56,"label_size":14,"color":"#fbbf24","align":"center","warn":80,"hot":90}},{"id":"hud_cpu_lb","type":"bar","x":976,"y":648,"w":264,"h":24,"z":1,"props":{"show_label":false,"show_value":false,"thickness":14,"color":"#f59e0b","track":"#1a2230"}}],"template":"hud_game","rev":4},"doc_tongquan2":{"name":"Dọc tổng quan 2","orient":"portrait","background":{"type":"color","value":"#060912","fit":"cover"},"widgets":[{"id":"hdr_bg","type":"rect","x":24,"y":24,"w":672,"h":96,"z":0,"props":{"fill":"#0d1322","alpha":235,"radius":14,"outline":"#253452"}},{"id":"d2_clk","type":"clock","x":48,"y":32,"w":320,"h":80,"z":1,"props":{"size":60}},{"id":"d2_date","type":"clock","x":400,"y":48,"w":272,"h":48,"z":1,"props":{"format":"%d/%m/%Y","size":24,"color":"#818cf8","font":"BeVietnamPro-SemiBold","align":"right"}},{"id":"r1_bg","type":"rect","x":24,"y":136,"w":672,"h":200,"z":0,"props":{"fill":"#0d1322","alpha":235,"outline":"#38bdf8"}},{"id":"d2_g_cpu","type":"gauge","x":40,"y":152,"w":168,"h":168,"z":1,"props":{"label":"CPU","color":"#38bdf8","track":"#172238","warn":80,"hot":90,"decimals":1}},{"id":"d2_cpu_t","type":"value","x":224,"y":152,"w":216,"h":96,"z":1,"props":{"label":"NHIỆT ĐỘ CPU","size":52,"label_size":14,"warn":80,"hot":90}},{"id":"d2_cpu_p","type":"value","x":456,"y":152,"w":216,"h":96,"z":1,"props":{"source":"cpu_power","label":"CÔNG SUẤT","size":44,"label_size":14,"align":"right"}},{"id":"d2_cpu_l","type":"bar","x":224,"y":264,"w":448,"h":56,"z":1,"props":{"label":"TẢI CPU","thickness":14,"color":"#38bdf8","track":"#172238","decimals":1,"value_size":22}},{"id":"r2_bg","type":"rect","x":24,"y":352,"w":672,"h":200,"z":0,"props":{"fill":"#0d1322","alpha":235,"outline":"#818cf8"}},{"id":"d2_g_gpu","type":"gauge","x":40,"y":368,"w":168,"h":168,"z":1,"props":{"source":"gpu_temp","label":"GPU","color":"#818cf8","track":"#1b1e38","warn":75,"hot":83,"decimals":1}},{"id":"d2_gpu_t","type":"value","x":224,"y":368,"w":216,"h":96,"z":1,"props":{"source":"gpu_temp","label":"NHIỆT ĐỘ GPU","size":52,"label_size":14,"warn":75,"hot":83}},{"id":"d2_gpu_p","type":"value","x":456,"y":368,"w":216,"h":96,"z":1,"props":{"source":"gpu_power","label":"CÔNG SUẤT","size":44,"label_size":14,"align":"right"}},{"id":"d2_gpu_l","type":"bar","x":224,"y":480,"w":216,"h":56,"z":1,"props":{"source":"gpu_load","label":"TẢI GPU","thickness":14,"color":"#818cf8","track":"#1b1e38","decimals":1}},{"id":"d2_gpu_v","type":"bar","x":456,"y":480,"w":216,"h":56,"z":1,"props":{"source":"gpu_vram","label":"VRAM","thickness":14,"color":"#a855f7","track":"#1b1e38"}},{"id":"r3_bg","type":"rect","x":24,"y":568,"w":672,"h":200,"z":0,"props":{"fill":"#0d1322","alpha":235,"outline":"#34d399"}},{"id":"d2_g_ram","type":"gauge","x":40,"y":584,"w":168,"h":168,"z":1,"props":{"source":"ram_load","label":"RAM","color":"#34d399","track":"#132a28"}},{"id":"d2_ram_u","type":"value","x":224,"y":584,"w":216,"h":96,"z":1,"props":{"source":"ram_used_gb","label":"RAM ĐÃ DÙNG","size":46,"label_size":14}},{"id":"d2_ram_t","type":"value","x":456,"y":584,"w":216,"h":96,"z":1,"props":{"source":"ram_temp","label":"NHIỆT RAM","size":46,"label_size":14,"align":"right","warn":55,"hot":70}},{"id":"d2_ram_t1","type":"value","x":224,"y":696,"w":216,"h":56,"z":1,"props":{"source":"ram_temp_1","label":"Thanh 1","size":26,"label_size":12}},{"id":"d2_ram_t2","type":"value","x":456,"y":696,"w":216,"h":56,"z":1,"props":{"source":"ram_temp_2","label":"Thanh 2","size":26,"label_size":12,"align":"right"}},{"id":"r4_bg","type":"rect","x":24,"y":784,"w":672,"h":184,"z":0,"props":{"fill":"#0d1322","alpha":235,"outline":"#22d3ee"}},{"id":"d2_g_wat","type":"gauge","x":40,"y":800,"w":152,"h":152,"z":1,"props":{"source":"water_temp","label":"NƯỚC","min":20,"max":50,"thickness":16,"color":"#22d3ee","track":"#122b38","warn":38,"hot":42,"decimals":1}},{"id":"d2_wat_f","type":"value","x":216,"y":800,"w":216,"h":72,"z":1,"props":{"source":"water_flow","label":"LƯU LƯỢNG","size":36,"label_size":13,"color":"#34d399"}},{"id":"d2_pump","type":"value","x":448,"y":800,"w":224,"h":72,"z":1,"props":{"source":"pump_rpm","label":"BƠM","decimals":0,"size":36,"label_size":13,"color":"#22d3ee","align":"right"}},{"id":"d2_delta","type":"value","x":216,"y":880,"w":216,"h":72,"z":1,"props":{"source":"water_delta","label":"DELTA CPU–NƯỚC","size":32,"label_size":12,"color":"#38bdf8"}},{"id":"d2_ssd","type":"value","x":448,"y":880,"w":224,"h":72,"z":1,"props":{"source":"disk_temp","label":"SSD CAO NHẤT","decimals":0,"size":32,"label_size":12,"align":"right","warn":60,"hot":70}},{"id":"q_bg","type":"rect","x":24,"y":984,"w":672,"h":272,"z":0,"props":{"fill":"#0d1322","alpha":235,"outline":"#253452"}},{"id":"q_hdr","type":"text","x":40,"y":996,"w":104,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#94a3b8","letter_spacing":1}},{"id":"q_h5","type":"text","x":156,"y":996,"w":251,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#cbd5e1","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":429,"y":996,"w":251,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#cbd5e1","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":40,"y":1030,"w":104,"h":36,"z":1,"props":{"text":"Claude","size":18,"font":"BeVietnamPro-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":156,"y":1030,"w":185,"h":36,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#f08a5d","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":349,"y":1030,"w":58,"h":36,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":429,"y":1030,"w":185,"h":36,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#f08a5d","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":622,"y":1030,"w":58,"h":36,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":40,"y":1074,"w":104,"h":36,"z":1,"props":{"text":"GPT Plus","size":18,"font":"BeVietnamPro-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":156,"y":1074,"w":185,"h":36,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#22c55e","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":349,"y":1074,"w":58,"h":36,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":429,"y":1074,"w":185,"h":36,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#22c55e","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":622,"y":1074,"w":58,"h":36,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":40,"y":1118,"w":104,"h":36,"z":1,"props":{"text":"GPT Biz","size":18,"font":"BeVietnamPro-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":156,"y":1118,"w":185,"h":36,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#2dd4bf","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":349,"y":1118,"w":58,"h":36,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":429,"y":1118,"w":185,"h":36,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#2dd4bf","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":622,"y":1118,"w":58,"h":36,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":40,"y":1162,"w":104,"h":36,"z":1,"props":{"text":"Gemini","size":18,"font":"BeVietnamPro-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":156,"y":1162,"w":185,"h":36,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#60a5fa","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":349,"y":1162,"w":58,"h":36,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":429,"y":1162,"w":185,"h":36,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#60a5fa","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":622,"y":1162,"w":58,"h":36,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":40,"y":1206,"w":104,"h":36,"z":1,"props":{"text":"DeepSeek","size":18,"font":"BeVietnamPro-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":156,"y":1206,"w":185,"h":36,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#a78bfa","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":349,"y":1206,"w":58,"h":36,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":429,"y":1206,"w":185,"h":36,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#a78bfa","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":622,"y":1206,"w":58,"h":36,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}],"template":"doc_tongquan2","rev":4},"doc_toigian":{"name":"Dọc tối giản","orient":"portrait","background":{"type":"color","value":"#0a0a0c","fit":"cover"},"widgets":[{"id":"dt_clk","type":"clock","x":48,"y":48,"w":624,"h":184,"z":1,"props":{"size":180,"color":"#fafafa","align":"center"}},{"id":"dt_date","type":"clock","x":48,"y":240,"w":624,"h":48,"z":1,"props":{"format":"%A, %d/%m/%Y","size":28,"color":"#8892a4","font":"BeVietnamPro-SemiBold","align":"center"}},{"id":"dt_div","type":"rect","x":160,"y":308,"w":400,"h":2,"z":0,"props":{"fill":"#272a34","alpha":255,"radius":1,"outline":"","border_width":0}},{"id":"c1_bg","type":"rect","x":48,"y":336,"w":624,"h":168,"z":0,"props":{"fill":"#12141a","alpha":235,"radius":20,"outline":"#232836"}},{"id":"dt_cpu","type":"value","x":80,"y":356,"w":360,"h":128,"z":1,"props":{"label":"CPU","size":92,"label_size":20,"color":"#f8fafc","warn":80,"hot":90}},{"id":"dt_cpu_l","type":"value","x":464,"y":372,"w":176,"h":96,"z":1,"props":{"source":"cpu_load","label":"TẢI","decimals":0,"size":42,"color":"#94a3b8","align":"right"}},{"id":"c2_bg","type":"rect","x":48,"y":524,"w":624,"h":168,"z":0,"props":{"fill":"#12141a","alpha":235,"radius":20,"outline":"#232836"}},{"id":"dt_gpu","type":"value","x":80,"y":544,"w":360,"h":128,"z":1,"props":{"source":"gpu_temp","label":"GPU","size":92,"label_size":20,"color":"#f8fafc","warn":75,"hot":83}},{"id":"dt_gpu_l","type":"value","x":464,"y":560,"w":176,"h":96,"z":1,"props":{"source":"gpu_load","label":"TẢI","decimals":0,"size":42,"color":"#94a3b8","align":"right"}},{"id":"c3_bg","type":"rect","x":48,"y":712,"w":624,"h":152,"z":0,"props":{"fill":"#12141a","alpha":235,"radius":20,"outline":"#232836"}},{"id":"dt_wat","type":"value","x":80,"y":728,"w":360,"h":120,"z":1,"props":{"source":"water_temp","label":"NƯỚC","size":88,"label_size":20,"color":"#38bdf8","warn":38,"hot":42}},{"id":"dt_pump","type":"value","x":456,"y":744,"w":184,"h":92,"z":1,"props":{"source":"pump_rpm","label":"BƠM","decimals":0,"size":36,"color":"#94a3b8","align":"right"}},{"id":"q_bg","type":"rect","x":48,"y":888,"w":624,"h":344,"z":0,"props":{"fill":"#12141a","alpha":235,"radius":20,"outline":"#232836"}},{"id":"q_hdr","type":"text","x":72,"y":906,"w":320,"h":24,"z":1,"props":{"text":"AI QUOTA · TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#8892a4"}},{"id":"q_claude_lbl","type":"text","x":72,"y":944,"w":118,"h":46,"z":1,"props":{"text":"Claude","size":20,"font":"BeVietnamPro-SemiBold","color":"#f08a5d"}},{"id":"q_claude_tuan_b","type":"bar","x":204,"y":944,"w":362,"h":46,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"thickness":14,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":580,"y":944,"w":68,"h":46,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":22,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":72,"y":1000,"w":118,"h":46,"z":1,"props":{"text":"GPT Plus","size":20,"font":"BeVietnamPro-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_tuan_b","type":"bar","x":204,"y":1000,"w":362,"h":46,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"thickness":14,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":580,"y":1000,"w":68,"h":46,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":22,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":72,"y":1056,"w":118,"h":46,"z":1,"props":{"text":"GPT Biz","size":20,"font":"BeVietnamPro-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":204,"y":1056,"w":362,"h":46,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"thickness":14,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":580,"y":1056,"w":68,"h":46,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":22,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":72,"y":1112,"w":118,"h":46,"z":1,"props":{"text":"Gemini","size":20,"font":"BeVietnamPro-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_tuan_b","type":"bar","x":204,"y":1112,"w":362,"h":46,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"thickness":14,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":580,"y":1112,"w":68,"h":46,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":22,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":72,"y":1168,"w":118,"h":46,"z":1,"props":{"text":"DeepSeek","size":20,"font":"BeVietnamPro-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_tuan_b","type":"bar","x":204,"y":1168,"w":362,"h":46,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"thickness":14,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":580,"y":1168,"w":68,"h":46,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":22,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}],"template":"doc_toigian","rev":4}}"####;
const WIDGET_TYPES_JSON: &str = r####"[{"type":"text","label":"Chữ","default_size":[240,60],"props":[{"key":"text","label":"Nội dung","kind":"text","default":"Chữ"},{"key":"size","label":"Cỡ chữ","kind":"number","default":32},{"key":"font","label":"Phông","kind":"font","default":"BeVietnamPro-Regular","options":["BeVietnamPro-Regular","BeVietnamPro-SemiBold","BeVietnamPro-Bold","ChakraPetch-SemiBold","ChakraPetch-Bold"]},{"key":"color","label":"Màu","kind":"color","default":"#f4f7fc"},{"key":"align","label":"Căn ngang","kind":"select","default":"left","options":["left","center","right"]},{"key":"valign","label":"Căn dọc","kind":"select","default":"middle","options":["top","middle","bottom"]},{"key":"glow","label":"Phát sáng (px)","kind":"number","default":0},{"key":"glow_color","label":"Màu phát sáng","kind":"color","default":""},{"key":"letter_spacing","label":"Giãn chữ (px)","kind":"number","default":0}]},{"type":"value","label":"Giá trị","default_size":[240,120],"props":[{"key":"source","label":"Nguồn","kind":"source","default":"cpu_temp"},{"key":"label","label":"Nhãn","kind":"text","default":""},{"key":"show_label","label":"Hiện nhãn","kind":"bool","default":true},{"key":"decimals","label":"Số lẻ","kind":"number","default":1},{"key":"unit","label":"Đơn vị (ghi đè)","kind":"text","default":""},{"key":"size","label":"Cỡ số","kind":"number","default":48},{"key":"label_size","label":"Cỡ nhãn","kind":"number","default":16},{"key":"font","label":"Phông số","kind":"font","default":"ChakraPetch-Bold","options":["BeVietnamPro-Regular","BeVietnamPro-SemiBold","BeVietnamPro-Bold","ChakraPetch-SemiBold","ChakraPetch-Bold"]},{"key":"label_font","label":"Phông nhãn","kind":"font","default":"BeVietnamPro-Regular","options":["BeVietnamPro-Regular","BeVietnamPro-SemiBold","BeVietnamPro-Bold","ChakraPetch-SemiBold","ChakraPetch-Bold"]},{"key":"color","label":"Màu","kind":"color","default":"#f4f7fc"},{"key":"label_color","label":"Màu nhãn","kind":"color","default":"#8491a6"},{"key":"align","label":"Căn ngang","kind":"select","default":"left","options":["left","center","right"]},{"key":"warn","label":"Ngưỡng cảnh báo","kind":"number","default":0},{"key":"hot","label":"Ngưỡng nóng","kind":"number","default":0},{"key":"warn_color","label":"Màu cảnh báo","kind":"color","default":"#ffb826"},{"key":"hot_color","label":"Màu nóng","kind":"color","default":"#ff2a5c"},{"key":"invert_threshold","label":"Đảo ngưỡng (thấp là xấu)","kind":"bool","default":false},{"key":"prism","label":"Lăng kính Astral","kind":"bool","default":false},{"key":"glow","label":"Phát sáng (px)","kind":"number","default":0}]},{"type":"gauge","label":"Đồng hồ vòng","default_size":[240,240],"props":[{"key":"source","label":"Nguồn","kind":"source","default":"cpu_temp"},{"key":"label","label":"Nhãn","kind":"text","default":""},{"key":"show_label","label":"Hiện nhãn","kind":"bool","default":true},{"key":"show_value","label":"Hiện số","kind":"bool","default":true},{"key":"min","label":"Nhỏ nhất","kind":"number","default":0},{"key":"max","label":"Lớn nhất","kind":"number","default":100},{"key":"thickness","label":"Độ dày","kind":"number","default":18},{"key":"style","label":"Kiểu vòng","kind":"select","default":"arc","options":["arc","segments"]},{"key":"segments","label":"Số đoạn","kind":"number","default":24},{"key":"glow","label":"Phát sáng (px)","kind":"number","default":0},{"key":"prism","label":"Lăng kính Astral","kind":"bool","default":false},{"key":"color","label":"Màu","kind":"color","default":"#00e5ff"},{"key":"track","label":"Màu nền vòng","kind":"color","default":"#1c222f"},{"key":"warn","label":"Ngưỡng cảnh báo","kind":"number","default":0},{"key":"hot","label":"Ngưỡng nóng","kind":"number","default":0},{"key":"warn_color","label":"Màu cảnh báo","kind":"color","default":"#ffb826"},{"key":"hot_color","label":"Màu nóng","kind":"color","default":"#ff2a5c"},{"key":"invert_threshold","label":"Đảo ngưỡng (thấp là xấu)","kind":"bool","default":false},{"key":"decimals","label":"Số lẻ","kind":"number","default":0},{"key":"unit","label":"Đơn vị (ghi đè)","kind":"text","default":""},{"key":"value_size","label":"Cỡ số (0 = tự)","kind":"number","default":0},{"key":"font","label":"Phông","kind":"font","default":"ChakraPetch-Bold","options":["BeVietnamPro-Regular","BeVietnamPro-SemiBold","BeVietnamPro-Bold","ChakraPetch-SemiBold","ChakraPetch-Bold"]},{"key":"label_font","label":"Phông nhãn","kind":"font","default":"BeVietnamPro-Regular","options":["BeVietnamPro-Regular","BeVietnamPro-SemiBold","BeVietnamPro-Bold","ChakraPetch-SemiBold","ChakraPetch-Bold"]},{"key":"start_angle","label":"Góc bắt đầu","kind":"number","default":135},{"key":"end_angle","label":"Góc kết thúc","kind":"number","default":405}]},{"type":"bar","label":"Thanh","default_size":[320,60],"props":[{"key":"source","label":"Nguồn","kind":"source","default":"cpu_load"},{"key":"label","label":"Nhãn","kind":"text","default":""},{"key":"show_label","label":"Hiện nhãn","kind":"bool","default":true},{"key":"show_value","label":"Hiện số","kind":"bool","default":true},{"key":"min","label":"Nhỏ nhất","kind":"number","default":0},{"key":"max","label":"Lớn nhất","kind":"number","default":100},{"key":"direction","label":"Hướng","kind":"select","default":"horizontal","options":["horizontal","vertical"]},{"key":"style","label":"Kiểu thanh","kind":"select","default":"solid","options":["solid","segments"]},{"key":"segments","label":"Số đoạn","kind":"number","default":16},{"key":"skew","label":"Xô ngang (px)","kind":"number","default":0},{"key":"prism","label":"Lăng kính Astral","kind":"bool","default":false},{"key":"thickness","label":"Độ dày (0 = tự)","kind":"number","default":0},{"key":"color","label":"Màu","kind":"color","default":"#00e5ff"},{"key":"track","label":"Màu nền","kind":"color","default":"#1c222f"},{"key":"radius","label":"Bo góc","kind":"number","default":8},{"key":"warn","label":"Ngưỡng cảnh báo","kind":"number","default":0},{"key":"hot","label":"Ngưỡng nóng","kind":"number","default":0},{"key":"warn_color","label":"Màu cảnh báo","kind":"color","default":"#ffb826"},{"key":"hot_color","label":"Màu nóng","kind":"color","default":"#ff2a5c"},{"key":"invert_threshold","label":"Đảo ngưỡng (thấp là xấu)","kind":"bool","default":false},{"key":"decimals","label":"Số lẻ","kind":"number","default":0},{"key":"unit","label":"Đơn vị (ghi đè)","kind":"text","default":""},{"key":"label_size","label":"Cỡ nhãn","kind":"number","default":14},{"key":"value_size","label":"Cỡ số","kind":"number","default":20},{"key":"font","label":"Phông số","kind":"font","default":"ChakraPetch-Bold","options":["BeVietnamPro-Regular","BeVietnamPro-SemiBold","BeVietnamPro-Bold","ChakraPetch-SemiBold","ChakraPetch-Bold"]},{"key":"label_font","label":"Phông nhãn","kind":"font","default":"BeVietnamPro-Regular","options":["BeVietnamPro-Regular","BeVietnamPro-SemiBold","BeVietnamPro-Bold","ChakraPetch-SemiBold","ChakraPetch-Bold"]}]},{"type":"graph","label":"Biểu đồ","default_size":[400,180],"props":[{"key":"source","label":"Nguồn","kind":"source","default":"cpu_temp"},{"key":"label","label":"Nhãn","kind":"text","default":""},{"key":"show_label","label":"Hiện nhãn","kind":"bool","default":true},{"key":"show_value","label":"Hiện số","kind":"bool","default":true},{"key":"auto_range","label":"Tự co trục","kind":"bool","default":true},{"key":"min","label":"Nhỏ nhất","kind":"number","default":0},{"key":"max","label":"Lớn nhất","kind":"number","default":100},{"key":"seconds","label":"Số giây","kind":"number","default":60},{"key":"color","label":"Màu đường","kind":"color","default":"#00e5ff"},{"key":"fill","label":"Tô dưới đường","kind":"bool","default":true},{"key":"fill_alpha","label":"Độ đục phần tô","kind":"number","default":60},{"key":"line_width","label":"Độ dày đường","kind":"number","default":3},{"key":"glow","label":"Phát sáng","kind":"number","default":0},{"key":"grid","label":"Lưới","kind":"bool","default":true},{"key":"decimals","label":"Số lẻ","kind":"number","default":1},{"key":"unit","label":"Đơn vị (ghi đè)","kind":"text","default":""},{"key":"label_size","label":"Cỡ nhãn","kind":"number","default":14},{"key":"value_size","label":"Cỡ số","kind":"number","default":18},{"key":"font","label":"Phông số","kind":"font","default":"ChakraPetch-Bold","options":["BeVietnamPro-Regular","BeVietnamPro-SemiBold","BeVietnamPro-Bold","ChakraPetch-SemiBold","ChakraPetch-Bold"]},{"key":"label_font","label":"Phông nhãn","kind":"font","default":"BeVietnamPro-Regular","options":["BeVietnamPro-Regular","BeVietnamPro-SemiBold","BeVietnamPro-Bold","ChakraPetch-SemiBold","ChakraPetch-Bold"]}]},{"type":"clock","label":"Đồng hồ","default_size":[300,100],"props":[{"key":"format","label":"Định dạng giờ","kind":"text","default":"%H:%M"},{"key":"label","label":"Nhãn","kind":"text","default":""},{"key":"show_label","label":"Hiện nhãn","kind":"bool","default":false},{"key":"size","label":"Cỡ chữ","kind":"number","default":64},{"key":"label_size","label":"Cỡ nhãn","kind":"number","default":14},{"key":"color","label":"Màu","kind":"color","default":"#f4f7fc"},{"key":"label_color","label":"Màu nhãn","kind":"color","default":"#8491a6"},{"key":"font","label":"Phông","kind":"font","default":"ChakraPetch-Bold","options":["BeVietnamPro-Regular","BeVietnamPro-SemiBold","BeVietnamPro-Bold","ChakraPetch-SemiBold","ChakraPetch-Bold"]},{"key":"label_font","label":"Phông nhãn","kind":"font","default":"BeVietnamPro-Regular","options":["BeVietnamPro-Regular","BeVietnamPro-SemiBold","BeVietnamPro-Bold","ChakraPetch-SemiBold","ChakraPetch-Bold"]},{"key":"align","label":"Căn ngang","kind":"select","default":"left","options":["left","center","right"]},{"key":"valign","label":"Căn dọc","kind":"select","default":"middle","options":["top","middle","bottom"]}]},{"type":"image","label":"Ảnh / GIF","default_size":[240,160],"props":[{"key":"path","label":"Tệp ảnh/GIF","kind":"file","default":""},{"key":"fit","label":"Khớp khung","kind":"select","default":"contain","options":["contain","cover","stretch"]},{"key":"opacity","label":"Độ đục (%)","kind":"number","default":100},{"key":"radius","label":"Bo góc","kind":"number","default":0}]},{"type":"rect","label":"Khối / kính","default_size":[300,150],"props":[{"key":"fill","label":"Màu nền","kind":"color","default":"#0b0e15"},{"key":"fill2","label":"Màu nền 2","kind":"color","default":""},{"key":"gradient","label":"Chuyển sắc","kind":"select","default":"none","options":["none","horizontal","vertical","diagonal"]},{"key":"alpha","label":"Độ đục nền (0-255)","kind":"number","default":180},{"key":"radius","label":"Bo góc","kind":"number","default":16},{"key":"chamfer","label":"Vát góc","kind":"number","default":0},{"key":"chamfer_corners","label":"Góc vát","kind":"select","default":"all","options":["all","tl_br","tr_bl","tr","bl"]},{"key":"skew","label":"Xô ngang (px)","kind":"number","default":0},{"key":"outline","label":"Màu viền","kind":"color","default":"#3e495e"},{"key":"border_width","label":"Dày viền","kind":"number","default":1},{"key":"glow","label":"Phát sáng viền (px)","kind":"number","default":0},{"key":"pattern","label":"Hoạ tiết","kind":"select","default":"none","options":["none","stripes","hex","grid","brushed"]},{"key":"pattern_color","label":"Màu hoạ tiết","kind":"color","default":"#ffffff"},{"key":"pattern_alpha","label":"Độ đục hoạ tiết (0-255)","kind":"number","default":18},{"key":"pattern_spacing","label":"Khoảng cách hoạ tiết","kind":"number","default":14},{"key":"accent_line","label":"Vạch nhấn","kind":"select","default":"none","options":["none","top","bottom","left"]},{"key":"accent_color","label":"Màu vạch nhấn","kind":"color","default":"#ff0a2b"},{"key":"blur","label":"Làm mờ nền phía sau","kind":"number","default":0}]}]"####;
const SOURCE_BASE_JSON: &str = r####"{"cpu_temp":["Nhiệt độ CPU","°C","CPU"],"cpu_load":["Tải CPU","%","CPU"],"cpu_power":["Công suất CPU","W","CPU"],"cpu_clock":["Xung nhịp CPU","MHz","CPU"],"cpu_clock_max":["Xung nhịp CPU cao nhất","MHz","CPU"],"gpu_temp":["Nhiệt độ GPU","°C","GPU"],"gpu_load":["Tải GPU","%","GPU"],"gpu_power":["Công suất GPU","W","GPU"],"gpu_clock":["Xung nhịp GPU","MHz","GPU"],"gpu_mem_clock":["Xung nhịp VRAM","MHz","GPU"],"gpu_vram":["Sử dụng VRAM","%","GPU"],"gpu_fan":["Quạt GPU","RPM","GPU"],"ram_temp":["Nhiệt độ RAM cao nhất","°C","RAM"],"ram_temp_1":["RAM thanh 1","°C","RAM"],"ram_temp_2":["RAM thanh 2","°C","RAM"],"ram_load":["Tải RAM","%","RAM"],"ram_used_gb":["RAM đã dùng","GB","RAM"],"ram_total_gb":["Tổng RAM","GB","RAM"],"fan_0":["Fan #1","RPM","Quạt"],"fan_1":["Fan #2","RPM","Quạt"],"fan_2":["Fan #3","RPM","Quạt"],"fan_3":["Fan #4","RPM","Quạt"],"fan_4":["Fan #5","RPM","Quạt"],"fan_5":["Fan #6","RPM","Quạt"],"fan_6":["Fan #7","RPM","Quạt"],"fan_0_pwm":["PWM Fan #1","%","Quạt"],"fan_1_pwm":["PWM Fan #2","%","Quạt"],"fan_2_pwm":["PWM Fan #3","%","Quạt"],"fan_3_pwm":["PWM Fan #4","%","Quạt"],"fan_4_pwm":["PWM Fan #5","%","Quạt"],"fan_5_pwm":["PWM Fan #6","%","Quạt"],"fan_6_pwm":["PWM Fan #7","%","Quạt"],"pump_rpm":["Bơm","RPM","Nước"],"pump_pwm":["PWM Bơm","%","Nước"],"water_temp":["Nhiệt độ nước","°C","Nước"],"water_flow":["Lưu lượng nước","l/h","Nước"],"water_delta":["Delta CPU–nước","°C","Nước"],"leak_pressure":["Áp suất LEAKSHIELD","mbar","Nước"],"leak_temp1":["Nhiệt độ LEAKSHIELD 1","°C","Nước"],"leak_temp2":["Nhiệt độ LEAKSHIELD 2","°C","Nước"],"leak_flow":["Lưu lượng LEAKSHIELD","l/h","Nước"],"leak_pump":["Bơm LEAKSHIELD","RPM","Nước"],"d5_pump":["Tốc độ bơm D5 NEXT","RPM","Nước"],"d5_pump_pct":["Mức bơm D5 NEXT","%","Nước"],"d5_watt":["Công suất bơm D5 NEXT","W","Nước"],"d5_temp":["Nhiệt độ nước D5 NEXT","°C","Nước"],"disk_temp":["Nhiệt độ SSD cao nhất","°C","Ổ đĩa"],"disk_0_temp":["SSD 1","°C","Ổ đĩa"],"disk_1_temp":["SSD 2","°C","Ổ đĩa"],"disk_2_temp":["SSD 3","°C","Ổ đĩa"],"disk_3_temp":["SSD 4","°C","Ổ đĩa"],"disk_read":["Đọc ổ đĩa","MB/s","Ổ đĩa"],"disk_write":["Ghi ổ đĩa","MB/s","Ổ đĩa"],"net_rx":["Mạng nhận","MB/s","Mạng"],"net_tx":["Mạng gửi","MB/s","Mạng"],"fps":["FPS","FPS","FPS"],"quota_claude":["Claude","%","AI"],"quota_claude_5h":["Claude 5h","%","AI"],"quota_claude_tuan":["Claude tuần","%","AI"],"quota_chatgpt":["GPT Plus","%","AI"],"quota_chatgpt_5h":["GPT Plus 5h","%","AI"],"quota_chatgpt_tuan":["GPT Plus tuần","%","AI"],"quota_chatgptbiz":["GPT Biz","%","AI"],"quota_chatgptbiz_5h":["GPT Biz 5h","%","AI"],"quota_chatgptbiz_tuan":["GPT Biz tuần","%","AI"],"quota_gemini":["Gemini","%","AI"],"quota_gemini_5h":["Gemini 5h","%","AI"],"quota_gemini_tuan":["Gemini tuần","%","AI"],"quota_opencode":["DeepSeek","%","AI"],"quota_opencode_5h":["DeepSeek 5h","%","AI"],"quota_opencode_tuan":["DeepSeek tuần","%","AI"],"quota_opencode_thang":["DeepSeek tháng","%","AI"]}"####;
const REV3_QUOTA_UPGRADES_JSON: &str = r####"{"goc":{"old":[{"id":"quota_bg","type":"rect","x":16,"y":528,"w":1248,"h":176,"z":0,"props":{"alpha":212,"radius":14}},{"id":"quota_title","type":"text","x":32,"y":536,"w":240,"h":24,"z":1,"props":{"text":"AI QUOTA · 5H & TUẦN","size":15,"font":"ChakraPetch-Bold","color":"#8491a6"}},{"id":"qc_lbl","type":"text","x":32,"y":560,"w":384,"h":24,"z":1,"props":{"text":"CLAUDE","size":17,"font":"ChakraPetch-Bold","color":"#e2e8f0"}},{"id":"quota_claude_5h","type":"bar","x":32,"y":592,"w":384,"h":48,"z":1,"props":{"source":"quota_claude_5h","label":"5h","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"quota_claude_tuan","type":"bar","x":32,"y":648,"w":384,"h":48,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"qg_lbl","type":"text","x":448,"y":560,"w":384,"h":24,"z":1,"props":{"text":"GEMINI","size":17,"font":"ChakraPetch-Bold","color":"#e2e8f0"}},{"id":"quota_gemini_5h","type":"bar","x":448,"y":592,"w":384,"h":48,"z":1,"props":{"source":"quota_gemini_5h","label":"5h","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"quota_gemini_tuan","type":"bar","x":448,"y":648,"w":384,"h":48,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"qo_lbl","type":"text","x":864,"y":560,"w":384,"h":24,"z":1,"props":{"text":"OPENCODE","size":17,"font":"ChakraPetch-Bold","color":"#e2e8f0"}},{"id":"quota_opencode_5h","type":"bar","x":864,"y":592,"w":384,"h":48,"z":1,"props":{"source":"quota_opencode_5h","label":"5h","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"quota_opencode_tuan","type":"bar","x":864,"y":648,"w":384,"h":48,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}}],"new":[{"id":"quota_bg","type":"rect","x":16,"y":528,"w":1248,"h":176,"z":0,"props":{"alpha":212,"radius":14}},{"id":"q_hdr","type":"text","x":32,"y":536,"w":88,"h":22,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#8491a6","letter_spacing":1}},{"id":"q_h5","type":"text","x":128,"y":536,"w":554,"h":22,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#94a3b8","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":694,"y":536,"w":554,"h":22,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#94a3b8","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":32,"y":563,"w":88,"h":23,"z":1,"props":{"text":"Claude","size":16,"font":"BeVietnamPro-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":128,"y":563,"w":498,"h":23,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"segments":20,"thickness":11,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":632,"y":563,"w":50,"h":23,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":16,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":694,"y":563,"w":498,"h":23,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"segments":20,"thickness":11,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":1198,"y":563,"w":50,"h":23,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":16,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":32,"y":590,"w":88,"h":23,"z":1,"props":{"text":"GPT Plus","size":16,"font":"BeVietnamPro-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":128,"y":590,"w":498,"h":23,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"segments":20,"thickness":11,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":632,"y":590,"w":50,"h":23,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":16,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":694,"y":590,"w":498,"h":23,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"segments":20,"thickness":11,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":1198,"y":590,"w":50,"h":23,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":16,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":32,"y":617,"w":88,"h":23,"z":1,"props":{"text":"GPT Biz","size":16,"font":"BeVietnamPro-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":128,"y":617,"w":498,"h":23,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"segments":20,"thickness":11,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":632,"y":617,"w":50,"h":23,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":16,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":694,"y":617,"w":498,"h":23,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"segments":20,"thickness":11,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":1198,"y":617,"w":50,"h":23,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":16,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":32,"y":644,"w":88,"h":23,"z":1,"props":{"text":"Gemini","size":16,"font":"BeVietnamPro-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":128,"y":644,"w":498,"h":23,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"segments":20,"thickness":11,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":632,"y":644,"w":50,"h":23,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":16,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":694,"y":644,"w":498,"h":23,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"segments":20,"thickness":11,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":1198,"y":644,"w":50,"h":23,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":16,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":32,"y":671,"w":88,"h":23,"z":1,"props":{"text":"DeepSeek","size":16,"font":"BeVietnamPro-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":128,"y":671,"w":498,"h":23,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"segments":20,"thickness":11,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":632,"y":671,"w":50,"h":23,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":16,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":694,"y":671,"w":498,"h":23,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"segments":20,"thickness":11,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":1198,"y":671,"w":50,"h":23,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":16,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}]},"tongquan":{"old":[{"id":"quota_bg","type":"rect","x":832,"y":544,"w":432,"h":160,"z":0,"props":{"alpha":190,"radius":12}},{"id":"quota_claude_5h","type":"bar","x":848,"y":560,"w":192,"h":40,"z":1,"props":{"source":"quota_claude_5h","label":"Claude 5h","thickness":10,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":16,"label_color":"#8491a6"}},{"id":"quota_claude_tuan","type":"bar","x":1056,"y":560,"w":192,"h":40,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","thickness":10,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":16,"label_color":"#8491a6"}},{"id":"quota_gemini_5h","type":"bar","x":848,"y":608,"w":192,"h":40,"z":1,"props":{"source":"quota_gemini_5h","label":"Gemini 5h","thickness":10,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":16,"label_color":"#8491a6"}},{"id":"quota_gemini_tuan","type":"bar","x":1056,"y":608,"w":192,"h":40,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","thickness":10,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":16,"label_color":"#8491a6"}},{"id":"quota_opencode_5h","type":"bar","x":848,"y":656,"w":192,"h":40,"z":1,"props":{"source":"quota_opencode_5h","label":"OpenCode 5h","thickness":10,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":12,"value_size":16,"label_color":"#8491a6"}},{"id":"quota_opencode_tuan","type":"bar","x":1056,"y":656,"w":192,"h":40,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","thickness":10,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":16,"label_color":"#8491a6"}}],"new":[{"id":"quota_bg","type":"rect","x":832,"y":544,"w":432,"h":160,"z":0,"props":{"alpha":190,"radius":12}},{"id":"q_hdr","type":"text","x":844,"y":550,"w":88,"h":20,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#8491a6","letter_spacing":1}},{"id":"q_h5","type":"text","x":940,"y":550,"w":150,"h":20,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#94a3b8","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":1102,"y":550,"w":150,"h":20,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#94a3b8","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":844,"y":574,"w":88,"h":23,"z":1,"props":{"text":"Claude","size":16,"font":"BeVietnamPro-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":940,"y":574,"w":94,"h":23,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"segments":8,"thickness":11,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":1040,"y":574,"w":50,"h":23,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":16,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":1102,"y":574,"w":94,"h":23,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"segments":8,"thickness":11,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":1202,"y":574,"w":50,"h":23,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":16,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":844,"y":599,"w":88,"h":23,"z":1,"props":{"text":"GPT Plus","size":16,"font":"BeVietnamPro-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":940,"y":599,"w":94,"h":23,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"segments":8,"thickness":11,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":1040,"y":599,"w":50,"h":23,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":16,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":1102,"y":599,"w":94,"h":23,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"segments":8,"thickness":11,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":1202,"y":599,"w":50,"h":23,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":16,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":844,"y":624,"w":88,"h":23,"z":1,"props":{"text":"GPT Biz","size":16,"font":"BeVietnamPro-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":940,"y":624,"w":94,"h":23,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"segments":8,"thickness":11,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":1040,"y":624,"w":50,"h":23,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":16,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":1102,"y":624,"w":94,"h":23,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"segments":8,"thickness":11,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":1202,"y":624,"w":50,"h":23,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":16,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":844,"y":649,"w":88,"h":23,"z":1,"props":{"text":"Gemini","size":16,"font":"BeVietnamPro-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":940,"y":649,"w":94,"h":23,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"segments":8,"thickness":11,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":1040,"y":649,"w":50,"h":23,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":16,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":1102,"y":649,"w":94,"h":23,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"segments":8,"thickness":11,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":1202,"y":649,"w":50,"h":23,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":16,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":844,"y":674,"w":88,"h":23,"z":1,"props":{"text":"DeepSeek","size":16,"font":"BeVietnamPro-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":940,"y":674,"w":94,"h":23,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"segments":8,"thickness":11,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":1040,"y":674,"w":50,"h":23,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":16,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":1102,"y":674,"w":94,"h":23,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"segments":8,"thickness":11,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":1202,"y":674,"w":50,"h":23,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":16,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}]},"game":{"old":[{"id":"quota_bg","type":"rect","x":32,"y":496,"w":496,"h":208,"z":0,"props":{"alpha":190,"radius":12}},{"id":"quota_title","type":"text","x":48,"y":504,"w":240,"h":24,"z":1,"props":{"text":"AI QUOTA · 5H & TUẦN","size":14,"font":"ChakraPetch-Bold","color":"#8491a6"}},{"id":"quota_claude_5h","type":"bar","x":48,"y":536,"w":224,"h":48,"z":1,"props":{"source":"quota_claude_5h","label":"Claude 5h","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_color":"#8491a6"}},{"id":"quota_claude_tuan","type":"bar","x":288,"y":536,"w":224,"h":48,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_color":"#8491a6"}},{"id":"quota_gemini_5h","type":"bar","x":48,"y":592,"w":224,"h":48,"z":1,"props":{"source":"quota_gemini_5h","label":"Gemini 5h","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_color":"#8491a6"}},{"id":"quota_gemini_tuan","type":"bar","x":288,"y":592,"w":224,"h":48,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_color":"#8491a6"}},{"id":"quota_opencode_5h","type":"bar","x":48,"y":648,"w":224,"h":48,"z":1,"props":{"source":"quota_opencode_5h","label":"OpenCode 5h","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":12,"value_size":18,"label_color":"#8491a6"}},{"id":"quota_opencode_tuan","type":"bar","x":288,"y":648,"w":224,"h":48,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_color":"#8491a6"}}],"new":[{"id":"quota_bg","type":"rect","x":32,"y":496,"w":496,"h":208,"z":0,"props":{"alpha":190,"radius":12}},{"id":"q_hdr","type":"text","x":44,"y":506,"w":88,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#8491a6","letter_spacing":1}},{"id":"q_h5","type":"text","x":140,"y":506,"w":182,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#94a3b8","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":334,"y":506,"w":182,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#94a3b8","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":44,"y":537,"w":88,"h":28,"z":1,"props":{"text":"Claude","size":16,"font":"BeVietnamPro-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":140,"y":537,"w":126,"h":28,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":272,"y":537,"w":50,"h":28,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":16,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":334,"y":537,"w":126,"h":28,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":466,"y":537,"w":50,"h":28,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":16,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":44,"y":569,"w":88,"h":28,"z":1,"props":{"text":"GPT Plus","size":16,"font":"BeVietnamPro-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":140,"y":569,"w":126,"h":28,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":272,"y":569,"w":50,"h":28,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":16,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":334,"y":569,"w":126,"h":28,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":466,"y":569,"w":50,"h":28,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":16,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":44,"y":601,"w":88,"h":28,"z":1,"props":{"text":"GPT Biz","size":16,"font":"BeVietnamPro-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":140,"y":601,"w":126,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":272,"y":601,"w":50,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":16,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":334,"y":601,"w":126,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":466,"y":601,"w":50,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":16,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":44,"y":633,"w":88,"h":28,"z":1,"props":{"text":"Gemini","size":16,"font":"BeVietnamPro-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":140,"y":633,"w":126,"h":28,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":272,"y":633,"w":50,"h":28,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":16,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":334,"y":633,"w":126,"h":28,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":466,"y":633,"w":50,"h":28,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":16,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":44,"y":665,"w":88,"h":28,"z":1,"props":{"text":"DeepSeek","size":16,"font":"BeVietnamPro-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":140,"y":665,"w":126,"h":28,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":272,"y":665,"w":50,"h":28,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":16,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":334,"y":665,"w":126,"h":28,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"segments":9,"thickness":14,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":466,"y":665,"w":50,"h":28,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":16,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}]},"doc":{"old":[{"id":"quota_bg","type":"rect","x":24,"y":1048,"w":672,"h":208,"z":0,"props":{"alpha":190,"radius":12}},{"id":"quota_title","type":"text","x":48,"y":1056,"w":260,"h":24,"z":1,"props":{"text":"AI QUOTA · 5H & TUẦN","size":15,"font":"ChakraPetch-Bold","color":"#8491a6"}},{"id":"qc_lbl","type":"text","x":48,"y":1088,"w":192,"h":24,"z":1,"props":{"text":"CLAUDE","size":16,"font":"ChakraPetch-Bold","color":"#e2e8f0"}},{"id":"quota_claude_5h","type":"bar","x":48,"y":1120,"w":192,"h":56,"z":1,"props":{"source":"quota_claude_5h","label":"5h","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"quota_claude_tuan","type":"bar","x":48,"y":1184,"w":192,"h":56,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"qg_lbl","type":"text","x":264,"y":1088,"w":192,"h":24,"z":1,"props":{"text":"GEMINI","size":16,"font":"ChakraPetch-Bold","color":"#e2e8f0"}},{"id":"quota_gemini_5h","type":"bar","x":264,"y":1120,"w":192,"h":56,"z":1,"props":{"source":"quota_gemini_5h","label":"5h","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"quota_gemini_tuan","type":"bar","x":264,"y":1184,"w":192,"h":56,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"qo_lbl","type":"text","x":480,"y":1088,"w":192,"h":24,"z":1,"props":{"text":"OPENCODE","size":16,"font":"ChakraPetch-Bold","color":"#e2e8f0"}},{"id":"quota_opencode_5h","type":"bar","x":480,"y":1120,"w":192,"h":56,"z":1,"props":{"source":"quota_opencode_5h","label":"5h","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}},{"id":"quota_opencode_tuan","type":"bar","x":480,"y":1184,"w":192,"h":56,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","thickness":12,"color":"#3fb950","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_color":"#8491a6"}}],"new":[{"id":"quota_bg","type":"rect","x":24,"y":1048,"w":672,"h":208,"z":0,"props":{"alpha":190,"radius":12}},{"id":"q_hdr","type":"text","x":40,"y":1058,"w":104,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#8491a6","letter_spacing":1}},{"id":"q_h5","type":"text","x":156,"y":1058,"w":251,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#94a3b8","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":429,"y":1058,"w":251,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#94a3b8","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":40,"y":1089,"w":104,"h":28,"z":1,"props":{"text":"Claude","size":18,"font":"BeVietnamPro-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":156,"y":1089,"w":185,"h":28,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":349,"y":1089,"w":58,"h":28,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":429,"y":1089,"w":185,"h":28,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":622,"y":1089,"w":58,"h":28,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":40,"y":1121,"w":104,"h":28,"z":1,"props":{"text":"GPT Plus","size":18,"font":"BeVietnamPro-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":156,"y":1121,"w":185,"h":28,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":349,"y":1121,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":429,"y":1121,"w":185,"h":28,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":622,"y":1121,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":40,"y":1153,"w":104,"h":28,"z":1,"props":{"text":"GPT Biz","size":18,"font":"BeVietnamPro-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":156,"y":1153,"w":185,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":349,"y":1153,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":429,"y":1153,"w":185,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":622,"y":1153,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":40,"y":1185,"w":104,"h":28,"z":1,"props":{"text":"Gemini","size":18,"font":"BeVietnamPro-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":156,"y":1185,"w":185,"h":28,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":349,"y":1185,"w":58,"h":28,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":429,"y":1185,"w":185,"h":28,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":622,"y":1185,"w":58,"h":28,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":40,"y":1217,"w":104,"h":28,"z":1,"props":{"text":"DeepSeek","size":18,"font":"BeVietnamPro-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":156,"y":1217,"w":185,"h":28,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":349,"y":1217,"w":58,"h":28,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":429,"y":1217,"w":185,"h":28,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":622,"y":1217,"w":58,"h":28,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}]},"rog":{"old":[{"id":"quota_bg","type":"rect","x":728,"y":460,"w":536,"h":244,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":14,"chamfer_corners":"tr_bl","outline":"#ff0a2b","accent_line":"bottom"}},{"id":"q_hdr","type":"text","x":748,"y":472,"w":340,"h":24,"z":1,"props":{"text":"AI QUOTA // 5H & TUẦN","size":15,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":2}},{"id":"quota_claude_5h","type":"bar","x":748,"y":504,"w":240,"h":58,"z":1,"props":{"source":"quota_claude_5h","label":"Claude 5h","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#c4b0b6"}},{"id":"quota_claude_tuan","type":"bar","x":1004,"y":504,"w":240,"h":58,"z":1,"props":{"source":"quota_claude_tuan","label":"Claude tuần","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#c4b0b6"}},{"id":"quota_gemini_5h","type":"bar","x":748,"y":568,"w":240,"h":58,"z":1,"props":{"source":"quota_gemini_5h","label":"Gemini 5h","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#c4b0b6"}},{"id":"quota_gemini_tuan","type":"bar","x":1004,"y":568,"w":240,"h":58,"z":1,"props":{"source":"quota_gemini_tuan","label":"Gemini tuần","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#c4b0b6"}},{"id":"quota_opencode_5h","type":"bar","x":748,"y":632,"w":240,"h":58,"z":1,"props":{"source":"quota_opencode_5h","label":"OpenCode 5h","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#c4b0b6"}},{"id":"quota_opencode_tuan","type":"bar","x":1004,"y":632,"w":240,"h":58,"z":1,"props":{"source":"quota_opencode_tuan","label":"OpenCode tuần","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":12,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#c4b0b6"}}],"new":[{"id":"quota_bg","type":"rect","x":728,"y":460,"w":536,"h":244,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":14,"chamfer_corners":"tr_bl","outline":"#ff0a2b","accent_line":"bottom"}},{"id":"q_hdr","type":"text","x":744,"y":472,"w":96,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":1}},{"id":"q_h5","type":"text","x":850,"y":472,"w":191,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#c4b0b6","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":1057,"y":472,"w":191,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#c4b0b6","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":744,"y":506,"w":96,"h":32,"z":1,"props":{"text":"Claude","size":17,"font":"ChakraPetch-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":850,"y":506,"w":129,"h":32,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"style":"segments","segments":9,"skew":6,"thickness":14,"color":"#f08a5d","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":987,"y":506,"w":54,"h":32,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":17,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":1057,"y":506,"w":129,"h":32,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"style":"segments","segments":9,"skew":6,"thickness":14,"color":"#f08a5d","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":1194,"y":506,"w":54,"h":32,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":17,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":744,"y":544,"w":96,"h":32,"z":1,"props":{"text":"GPT Plus","size":17,"font":"ChakraPetch-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":850,"y":544,"w":129,"h":32,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"style":"segments","segments":9,"skew":6,"thickness":14,"color":"#22c55e","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":987,"y":544,"w":54,"h":32,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":17,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":1057,"y":544,"w":129,"h":32,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"style":"segments","segments":9,"skew":6,"thickness":14,"color":"#22c55e","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":1194,"y":544,"w":54,"h":32,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":17,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":744,"y":582,"w":96,"h":32,"z":1,"props":{"text":"GPT Biz","size":17,"font":"ChakraPetch-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":850,"y":582,"w":129,"h":32,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"style":"segments","segments":9,"skew":6,"thickness":14,"color":"#2dd4bf","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":987,"y":582,"w":54,"h":32,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":17,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":1057,"y":582,"w":129,"h":32,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"style":"segments","segments":9,"skew":6,"thickness":14,"color":"#2dd4bf","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":1194,"y":582,"w":54,"h":32,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":17,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":744,"y":620,"w":96,"h":32,"z":1,"props":{"text":"Gemini","size":17,"font":"ChakraPetch-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":850,"y":620,"w":129,"h":32,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"style":"segments","segments":9,"skew":6,"thickness":14,"color":"#60a5fa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":987,"y":620,"w":54,"h":32,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":17,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":1057,"y":620,"w":129,"h":32,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"style":"segments","segments":9,"skew":6,"thickness":14,"color":"#60a5fa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":1194,"y":620,"w":54,"h":32,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":17,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":744,"y":658,"w":96,"h":32,"z":1,"props":{"text":"DeepSeek","size":17,"font":"ChakraPetch-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":850,"y":658,"w":129,"h":32,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"style":"segments","segments":9,"skew":6,"thickness":14,"color":"#a78bfa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":987,"y":658,"w":54,"h":32,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":17,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":1057,"y":658,"w":129,"h":32,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"style":"segments","segments":9,"skew":6,"thickness":14,"color":"#a78bfa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":1194,"y":658,"w":54,"h":32,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":17,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}]},"rog_strix":{"old":[{"id":"quota_bg","type":"rect","x":532,"y":476,"w":732,"h":228,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":14,"chamfer_corners":"tr_bl","outline":"#ff0a2b","accent_line":"left"}},{"id":"q_hdr","type":"text","x":554,"y":490,"w":420,"h":24,"z":1,"props":{"text":"AI QUOTA // 5H & TUẦN","size":15,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":2}},{"id":"qc_lbl","type":"text","x":554,"y":522,"w":218,"h":22,"z":1,"props":{"text":"CLAUDE","size":15,"font":"ChakraPetch-Bold","letter_spacing":2}},{"id":"quota_claude_5h","type":"bar","x":554,"y":550,"w":218,"h":66,"z":1,"props":{"source":"quota_claude_5h","label":"5h","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"quota_claude_tuan","type":"bar","x":554,"y":622,"w":218,"h":66,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"qg_lbl","type":"text","x":791,"y":522,"w":218,"h":22,"z":1,"props":{"text":"GEMINI","size":15,"font":"ChakraPetch-Bold","letter_spacing":2}},{"id":"quota_gemini_5h","type":"bar","x":791,"y":550,"w":218,"h":66,"z":1,"props":{"source":"quota_gemini_5h","label":"5h","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"quota_gemini_tuan","type":"bar","x":791,"y":622,"w":218,"h":66,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"qo_lbl","type":"text","x":1028,"y":522,"w":218,"h":22,"z":1,"props":{"text":"OPENCODE","size":15,"font":"ChakraPetch-Bold","letter_spacing":2}},{"id":"quota_opencode_5h","type":"bar","x":1028,"y":550,"w":218,"h":66,"z":1,"props":{"source":"quota_opencode_5h","label":"5h","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"quota_opencode_tuan","type":"bar","x":1028,"y":622,"w":218,"h":66,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}}],"new":[{"id":"quota_bg","type":"rect","x":532,"y":476,"w":732,"h":228,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":14,"chamfer_corners":"tr_bl","outline":"#ff0a2b","accent_line":"left"}},{"id":"q_hdr","type":"text","x":548,"y":488,"w":104,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":1}},{"id":"q_h5","type":"text","x":664,"y":488,"w":281,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#c4b0b6","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":967,"y":488,"w":281,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#c4b0b6","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":548,"y":521,"w":104,"h":29,"z":1,"props":{"text":"Claude","size":18,"font":"ChakraPetch-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":664,"y":521,"w":215,"h":29,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#f08a5d","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":887,"y":521,"w":58,"h":29,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":967,"y":521,"w":215,"h":29,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#f08a5d","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":1190,"y":521,"w":58,"h":29,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":548,"y":556,"w":104,"h":29,"z":1,"props":{"text":"GPT Plus","size":18,"font":"ChakraPetch-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":664,"y":556,"w":215,"h":29,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#22c55e","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":887,"y":556,"w":58,"h":29,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":967,"y":556,"w":215,"h":29,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#22c55e","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":1190,"y":556,"w":58,"h":29,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":548,"y":591,"w":104,"h":29,"z":1,"props":{"text":"GPT Biz","size":18,"font":"ChakraPetch-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":664,"y":591,"w":215,"h":29,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#2dd4bf","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":887,"y":591,"w":58,"h":29,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":967,"y":591,"w":215,"h":29,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#2dd4bf","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":1190,"y":591,"w":58,"h":29,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":548,"y":626,"w":104,"h":29,"z":1,"props":{"text":"Gemini","size":18,"font":"ChakraPetch-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":664,"y":626,"w":215,"h":29,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#60a5fa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":887,"y":626,"w":58,"h":29,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":967,"y":626,"w":215,"h":29,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#60a5fa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":1190,"y":626,"w":58,"h":29,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":548,"y":661,"w":104,"h":29,"z":1,"props":{"text":"DeepSeek","size":18,"font":"ChakraPetch-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":664,"y":661,"w":215,"h":29,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#a78bfa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":887,"y":661,"w":58,"h":29,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":967,"y":661,"w":215,"h":29,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"style":"segments","segments":15,"skew":6,"thickness":14,"color":"#a78bfa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":1190,"y":661,"w":58,"h":29,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}]},"rog_strix_doc":{"old":[{"id":"quota_bg","type":"rect","x":16,"y":1032,"w":688,"h":232,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":16,"chamfer_corners":"tr_bl","outline":"#ff0a2b","accent_line":"bottom"}},{"id":"q_hdr","type":"text","x":36,"y":1044,"w":360,"h":24,"z":1,"props":{"text":"AI QUOTA // 5H & TUẦN","size":15,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":2}},{"id":"qc_lbl","type":"text","x":36,"y":1076,"w":204,"h":22,"z":1,"props":{"text":"CLAUDE","size":15,"font":"ChakraPetch-Bold","letter_spacing":2}},{"id":"quota_claude_5h","type":"bar","x":36,"y":1104,"w":204,"h":68,"z":1,"props":{"source":"quota_claude_5h","label":"5h","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"quota_claude_tuan","type":"bar","x":36,"y":1178,"w":204,"h":68,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"qg_lbl","type":"text","x":258,"y":1076,"w":204,"h":22,"z":1,"props":{"text":"GEMINI","size":15,"font":"ChakraPetch-Bold","letter_spacing":2}},{"id":"quota_gemini_5h","type":"bar","x":258,"y":1104,"w":204,"h":68,"z":1,"props":{"source":"quota_gemini_5h","label":"5h","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"quota_gemini_tuan","type":"bar","x":258,"y":1178,"w":204,"h":68,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"qo_lbl","type":"text","x":480,"y":1076,"w":204,"h":22,"z":1,"props":{"text":"OPENCODE","size":15,"font":"ChakraPetch-Bold","letter_spacing":2}},{"id":"quota_opencode_5h","type":"bar","x":480,"y":1104,"w":204,"h":68,"z":1,"props":{"source":"quota_opencode_5h","label":"5h","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}},{"id":"quota_opencode_tuan","type":"bar","x":480,"y":1178,"w":204,"h":68,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#28141a","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#b8a0a6"}}],"new":[{"id":"quota_bg","type":"rect","x":16,"y":1032,"w":688,"h":232,"z":0,"props":{"fill":"#120a0e","alpha":228,"chamfer":16,"chamfer_corners":"tr_bl","outline":"#ff0a2b","accent_line":"bottom"}},{"id":"q_hdr","type":"text","x":32,"y":1044,"w":104,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#ff3b52","letter_spacing":1}},{"id":"q_h5","type":"text","x":148,"y":1044,"w":259,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#c4b0b6","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":429,"y":1044,"w":259,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#c4b0b6","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":32,"y":1077,"w":104,"h":30,"z":1,"props":{"text":"Claude","size":18,"font":"ChakraPetch-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":148,"y":1077,"w":193,"h":30,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#f08a5d","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":349,"y":1077,"w":58,"h":30,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":429,"y":1077,"w":193,"h":30,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#f08a5d","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":630,"y":1077,"w":58,"h":30,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":32,"y":1113,"w":104,"h":30,"z":1,"props":{"text":"GPT Plus","size":18,"font":"ChakraPetch-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":148,"y":1113,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#22c55e","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":349,"y":1113,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":429,"y":1113,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#22c55e","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":630,"y":1113,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":32,"y":1149,"w":104,"h":30,"z":1,"props":{"text":"GPT Biz","size":18,"font":"ChakraPetch-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":148,"y":1149,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#2dd4bf","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":349,"y":1149,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":429,"y":1149,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#2dd4bf","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":630,"y":1149,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":32,"y":1185,"w":104,"h":30,"z":1,"props":{"text":"Gemini","size":18,"font":"ChakraPetch-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":148,"y":1185,"w":193,"h":30,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#60a5fa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":349,"y":1185,"w":58,"h":30,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":429,"y":1185,"w":193,"h":30,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#60a5fa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":630,"y":1185,"w":58,"h":30,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":32,"y":1221,"w":104,"h":30,"z":1,"props":{"text":"DeepSeek","size":18,"font":"ChakraPetch-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":148,"y":1221,"w":193,"h":30,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#a78bfa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":349,"y":1221,"w":58,"h":30,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":429,"y":1221,"w":193,"h":30,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#a78bfa","track":"#28141a","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":630,"y":1221,"w":58,"h":30,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}]},"rog_glacial":{"old":[{"id":"quota_bg","type":"rect","x":496,"y":484,"w":768,"h":220,"z":0,"props":{"fill":"#0d1926","alpha":218,"chamfer":14,"chamfer_corners":"tr_bl","outline":"#62cefa","accent_line":"left","accent_color":"#e30019"}},{"id":"q_hdr","type":"text","x":518,"y":496,"w":420,"h":24,"z":1,"props":{"text":"AI QUOTA // 5H & TUẦN","size":15,"font":"ChakraPetch-Bold","color":"#62cefa","letter_spacing":2}},{"id":"qc_lbl","type":"text","x":518,"y":526,"w":232,"h":22,"z":1,"props":{"text":"CLAUDE","size":15,"font":"ChakraPetch-Bold","color":"#edf6fc","letter_spacing":2}},{"id":"quota_claude_5h","type":"bar","x":518,"y":554,"w":232,"h":64,"z":1,"props":{"source":"quota_claude_5h","label":"5h","style":"segments","segments":14,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"quota_claude_tuan","type":"bar","x":518,"y":624,"w":232,"h":64,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","style":"segments","segments":14,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"qg_lbl","type":"text","x":766,"y":526,"w":232,"h":22,"z":1,"props":{"text":"GEMINI","size":15,"font":"ChakraPetch-Bold","color":"#edf6fc","letter_spacing":2}},{"id":"quota_gemini_5h","type":"bar","x":766,"y":554,"w":232,"h":64,"z":1,"props":{"source":"quota_gemini_5h","label":"5h","style":"segments","segments":14,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"quota_gemini_tuan","type":"bar","x":766,"y":624,"w":232,"h":64,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","style":"segments","segments":14,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"qo_lbl","type":"text","x":1014,"y":526,"w":232,"h":22,"z":1,"props":{"text":"OPENCODE","size":15,"font":"ChakraPetch-Bold","color":"#edf6fc","letter_spacing":2}},{"id":"quota_opencode_5h","type":"bar","x":1014,"y":554,"w":232,"h":64,"z":1,"props":{"source":"quota_opencode_5h","label":"5h","style":"segments","segments":14,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"quota_opencode_tuan","type":"bar","x":1014,"y":624,"w":232,"h":64,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","style":"segments","segments":14,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}}],"new":[{"id":"quota_bg","type":"rect","x":496,"y":484,"w":768,"h":220,"z":0,"props":{"fill":"#0d1926","alpha":218,"chamfer":14,"chamfer_corners":"tr_bl","outline":"#62cefa","accent_line":"left","accent_color":"#e30019"}},{"id":"q_hdr","type":"text","x":512,"y":496,"w":104,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#62cefa","letter_spacing":1}},{"id":"q_h5","type":"text","x":628,"y":496,"w":299,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#9fd3ee","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":949,"y":496,"w":299,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#9fd3ee","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":512,"y":527,"w":104,"h":28,"z":1,"props":{"text":"Claude","size":18,"font":"ChakraPetch-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":628,"y":527,"w":233,"h":28,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#f08a5d","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":869,"y":527,"w":58,"h":28,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":949,"y":527,"w":233,"h":28,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#f08a5d","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":1190,"y":527,"w":58,"h":28,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":512,"y":561,"w":104,"h":28,"z":1,"props":{"text":"GPT Plus","size":18,"font":"ChakraPetch-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":628,"y":561,"w":233,"h":28,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#22c55e","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":869,"y":561,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":949,"y":561,"w":233,"h":28,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#22c55e","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":1190,"y":561,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":512,"y":595,"w":104,"h":28,"z":1,"props":{"text":"GPT Biz","size":18,"font":"ChakraPetch-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":628,"y":595,"w":233,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#2dd4bf","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":869,"y":595,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":949,"y":595,"w":233,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#2dd4bf","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":1190,"y":595,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":512,"y":629,"w":104,"h":28,"z":1,"props":{"text":"Gemini","size":18,"font":"ChakraPetch-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":628,"y":629,"w":233,"h":28,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#60a5fa","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":869,"y":629,"w":58,"h":28,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":949,"y":629,"w":233,"h":28,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#60a5fa","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":1190,"y":629,"w":58,"h":28,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":512,"y":663,"w":104,"h":28,"z":1,"props":{"text":"DeepSeek","size":18,"font":"ChakraPetch-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":628,"y":663,"w":233,"h":28,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#a78bfa","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":869,"y":663,"w":58,"h":28,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":949,"y":663,"w":233,"h":28,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"style":"segments","thickness":14,"color":"#a78bfa","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":1190,"y":663,"w":58,"h":28,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}]},"rog_glacial_doc":{"old":[{"id":"quota_bg","type":"rect","x":16,"y":1032,"w":688,"h":232,"z":0,"props":{"fill":"#0d1926","alpha":220,"chamfer":16,"chamfer_corners":"tr_bl","outline":"#62cefa","accent_line":"bottom","accent_color":"#3fb6e8"}},{"id":"q_hdr","type":"text","x":36,"y":1044,"w":360,"h":24,"z":1,"props":{"text":"AI QUOTA // 5H & TUẦN","size":15,"font":"ChakraPetch-Bold","color":"#62cefa","letter_spacing":2}},{"id":"qc_lbl","type":"text","x":36,"y":1076,"w":204,"h":22,"z":1,"props":{"text":"CLAUDE","size":15,"font":"ChakraPetch-Bold","color":"#edf6fc","letter_spacing":2}},{"id":"quota_claude_5h","type":"bar","x":36,"y":1104,"w":204,"h":68,"z":1,"props":{"source":"quota_claude_5h","label":"5h","style":"segments","segments":12,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"quota_claude_tuan","type":"bar","x":36,"y":1178,"w":204,"h":68,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","style":"segments","segments":12,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"qg_lbl","type":"text","x":258,"y":1076,"w":204,"h":22,"z":1,"props":{"text":"GEMINI","size":15,"font":"ChakraPetch-Bold","color":"#edf6fc","letter_spacing":2}},{"id":"quota_gemini_5h","type":"bar","x":258,"y":1104,"w":204,"h":68,"z":1,"props":{"source":"quota_gemini_5h","label":"5h","style":"segments","segments":12,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"quota_gemini_tuan","type":"bar","x":258,"y":1178,"w":204,"h":68,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","style":"segments","segments":12,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"qo_lbl","type":"text","x":480,"y":1076,"w":204,"h":22,"z":1,"props":{"text":"OPENCODE","size":15,"font":"ChakraPetch-Bold","color":"#edf6fc","letter_spacing":2}},{"id":"quota_opencode_5h","type":"bar","x":480,"y":1104,"w":204,"h":68,"z":1,"props":{"source":"quota_opencode_5h","label":"5h","style":"segments","segments":12,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}},{"id":"quota_opencode_tuan","type":"bar","x":480,"y":1178,"w":204,"h":68,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","style":"segments","segments":12,"thickness":12,"color":"#3fb950","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#8cb6ce"}}],"new":[{"id":"quota_bg","type":"rect","x":16,"y":1032,"w":688,"h":232,"z":0,"props":{"fill":"#0d1926","alpha":220,"chamfer":16,"chamfer_corners":"tr_bl","outline":"#62cefa","accent_line":"bottom","accent_color":"#3fb6e8"}},{"id":"q_hdr","type":"text","x":32,"y":1044,"w":104,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#62cefa","letter_spacing":1}},{"id":"q_h5","type":"text","x":148,"y":1044,"w":259,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#9fd3ee","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":429,"y":1044,"w":259,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#9fd3ee","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":32,"y":1077,"w":104,"h":30,"z":1,"props":{"text":"Claude","size":18,"font":"ChakraPetch-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":148,"y":1077,"w":193,"h":30,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#f08a5d","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":349,"y":1077,"w":58,"h":30,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":429,"y":1077,"w":193,"h":30,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#f08a5d","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":630,"y":1077,"w":58,"h":30,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":32,"y":1113,"w":104,"h":30,"z":1,"props":{"text":"GPT Plus","size":18,"font":"ChakraPetch-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":148,"y":1113,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#22c55e","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":349,"y":1113,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":429,"y":1113,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#22c55e","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":630,"y":1113,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":32,"y":1149,"w":104,"h":30,"z":1,"props":{"text":"GPT Biz","size":18,"font":"ChakraPetch-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":148,"y":1149,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#2dd4bf","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":349,"y":1149,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":429,"y":1149,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#2dd4bf","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":630,"y":1149,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":32,"y":1185,"w":104,"h":30,"z":1,"props":{"text":"Gemini","size":18,"font":"ChakraPetch-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":148,"y":1185,"w":193,"h":30,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#60a5fa","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":349,"y":1185,"w":58,"h":30,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":429,"y":1185,"w":193,"h":30,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#60a5fa","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":630,"y":1185,"w":58,"h":30,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":32,"y":1221,"w":104,"h":30,"z":1,"props":{"text":"DeepSeek","size":18,"font":"ChakraPetch-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":148,"y":1221,"w":193,"h":30,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#a78bfa","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":349,"y":1221,"w":58,"h":30,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":429,"y":1221,"w":193,"h":30,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"thickness":14,"color":"#a78bfa","track":"#162d40","radius":2,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":630,"y":1221,"w":58,"h":30,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}]},"rog_astral":{"old":[{"id":"quota_bg","type":"rect","x":512,"y":484,"w":752,"h":220,"z":0,"props":{"fill":"#13151c","alpha":228,"chamfer":10,"chamfer_corners":"tr_bl","outline":"#8b94ab","pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":10,"pattern_spacing":12,"accent_line":"bottom","accent_color":"prism"}},{"id":"q_hdr","type":"text","x":534,"y":496,"w":420,"h":24,"z":1,"props":{"text":"AI QUOTA // 5H & TUẦN","size":15,"font":"ChakraPetch-Bold","color":"#e2e8f6","letter_spacing":2}},{"id":"qc_lbl","type":"text","x":534,"y":526,"w":224,"h":22,"z":1,"props":{"text":"CLAUDE","size":15,"font":"ChakraPetch-Bold","color":"#f2f4f8","letter_spacing":2}},{"id":"quota_claude_5h","type":"bar","x":534,"y":554,"w":224,"h":64,"z":1,"props":{"source":"quota_claude_5h","label":"5h","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"quota_claude_tuan","type":"bar","x":534,"y":624,"w":224,"h":64,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"qg_lbl","type":"text","x":776,"y":526,"w":224,"h":22,"z":1,"props":{"text":"GEMINI","size":15,"font":"ChakraPetch-Bold","color":"#f2f4f8","letter_spacing":2}},{"id":"quota_gemini_5h","type":"bar","x":776,"y":554,"w":224,"h":64,"z":1,"props":{"source":"quota_gemini_5h","label":"5h","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"quota_gemini_tuan","type":"bar","x":776,"y":624,"w":224,"h":64,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"qo_lbl","type":"text","x":1018,"y":526,"w":224,"h":22,"z":1,"props":{"text":"OPENCODE","size":15,"font":"ChakraPetch-Bold","color":"#f2f4f8","letter_spacing":2}},{"id":"quota_opencode_5h","type":"bar","x":1018,"y":554,"w":224,"h":64,"z":1,"props":{"source":"quota_opencode_5h","label":"5h","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"quota_opencode_tuan","type":"bar","x":1018,"y":624,"w":224,"h":64,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","style":"segments","segments":14,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}}],"new":[{"id":"quota_bg","type":"rect","x":512,"y":484,"w":752,"h":220,"z":0,"props":{"fill":"#13151c","alpha":228,"chamfer":10,"chamfer_corners":"tr_bl","outline":"#8b94ab","pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":10,"pattern_spacing":12,"accent_line":"bottom","accent_color":"prism"}},{"id":"q_hdr","type":"text","x":528,"y":496,"w":104,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#e2e8f6","letter_spacing":1}},{"id":"q_h5","type":"text","x":644,"y":496,"w":291,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#a8b0c4","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":957,"y":496,"w":291,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#a8b0c4","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":528,"y":527,"w":104,"h":28,"z":1,"props":{"text":"Claude","size":18,"font":"ChakraPetch-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":644,"y":527,"w":225,"h":28,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#f08a5d","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":877,"y":527,"w":58,"h":28,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":957,"y":527,"w":225,"h":28,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#f08a5d","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":1190,"y":527,"w":58,"h":28,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":528,"y":561,"w":104,"h":28,"z":1,"props":{"text":"GPT Plus","size":18,"font":"ChakraPetch-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":644,"y":561,"w":225,"h":28,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#22c55e","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":877,"y":561,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":957,"y":561,"w":225,"h":28,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#22c55e","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":1190,"y":561,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":528,"y":595,"w":104,"h":28,"z":1,"props":{"text":"GPT Biz","size":18,"font":"ChakraPetch-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":644,"y":595,"w":225,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#2dd4bf","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":877,"y":595,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":957,"y":595,"w":225,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#2dd4bf","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":1190,"y":595,"w":58,"h":28,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":528,"y":629,"w":104,"h":28,"z":1,"props":{"text":"Gemini","size":18,"font":"ChakraPetch-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":644,"y":629,"w":225,"h":28,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#60a5fa","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":877,"y":629,"w":58,"h":28,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":957,"y":629,"w":225,"h":28,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#60a5fa","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":1190,"y":629,"w":58,"h":28,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":528,"y":663,"w":104,"h":28,"z":1,"props":{"text":"DeepSeek","size":18,"font":"ChakraPetch-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":644,"y":663,"w":225,"h":28,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#a78bfa","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":877,"y":663,"w":58,"h":28,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":957,"y":663,"w":225,"h":28,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"style":"segments","skew":6,"thickness":14,"color":"#a78bfa","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":1190,"y":663,"w":58,"h":28,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}]},"rog_astral_doc":{"old":[{"id":"quota_bg","type":"rect","x":16,"y":1032,"w":688,"h":232,"z":0,"props":{"fill":"#13151c","alpha":228,"chamfer":12,"chamfer_corners":"tr_bl","outline":"#8b94ab","pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":10,"pattern_spacing":12,"accent_line":"bottom","accent_color":"prism"}},{"id":"q_hdr","type":"text","x":36,"y":1044,"w":360,"h":24,"z":1,"props":{"text":"AI QUOTA // 5H & TUẦN","size":15,"font":"ChakraPetch-Bold","color":"#e2e8f6","letter_spacing":2}},{"id":"qc_lbl","type":"text","x":36,"y":1076,"w":204,"h":22,"z":1,"props":{"text":"CLAUDE","size":15,"font":"ChakraPetch-Bold","color":"#f2f4f8","letter_spacing":2}},{"id":"quota_claude_5h","type":"bar","x":36,"y":1104,"w":204,"h":68,"z":1,"props":{"source":"quota_claude_5h","label":"5h","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"quota_claude_tuan","type":"bar","x":36,"y":1178,"w":204,"h":68,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"qg_lbl","type":"text","x":258,"y":1076,"w":204,"h":22,"z":1,"props":{"text":"GEMINI","size":15,"font":"ChakraPetch-Bold","color":"#f2f4f8","letter_spacing":2}},{"id":"quota_gemini_5h","type":"bar","x":258,"y":1104,"w":204,"h":68,"z":1,"props":{"source":"quota_gemini_5h","label":"5h","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"quota_gemini_tuan","type":"bar","x":258,"y":1178,"w":204,"h":68,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"qo_lbl","type":"text","x":480,"y":1076,"w":204,"h":22,"z":1,"props":{"text":"OPENCODE","size":15,"font":"ChakraPetch-Bold","color":"#f2f4f8","letter_spacing":2}},{"id":"quota_opencode_5h","type":"bar","x":480,"y":1104,"w":204,"h":68,"z":1,"props":{"source":"quota_opencode_5h","label":"5h","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}},{"id":"quota_opencode_tuan","type":"bar","x":480,"y":1178,"w":204,"h":68,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","style":"segments","segments":12,"skew":6,"thickness":12,"color":"#3fb950","track":"#222532","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":18,"label_font":"ChakraPetch-SemiBold","label_color":"#a8b0c4"}}],"new":[{"id":"quota_bg","type":"rect","x":16,"y":1032,"w":688,"h":232,"z":0,"props":{"fill":"#13151c","alpha":228,"chamfer":12,"chamfer_corners":"tr_bl","outline":"#8b94ab","pattern":"brushed","pattern_color":"#e2e8f6","pattern_alpha":10,"pattern_spacing":12,"accent_line":"bottom","accent_color":"prism"}},{"id":"q_hdr","type":"text","x":32,"y":1044,"w":104,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#e2e8f6","letter_spacing":1}},{"id":"q_h5","type":"text","x":148,"y":1044,"w":259,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#a8b0c4","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":429,"y":1044,"w":259,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#a8b0c4","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":32,"y":1077,"w":104,"h":30,"z":1,"props":{"text":"Claude","size":18,"font":"ChakraPetch-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":148,"y":1077,"w":193,"h":30,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#f08a5d","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":349,"y":1077,"w":58,"h":30,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":429,"y":1077,"w":193,"h":30,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#f08a5d","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":630,"y":1077,"w":58,"h":30,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":32,"y":1113,"w":104,"h":30,"z":1,"props":{"text":"GPT Plus","size":18,"font":"ChakraPetch-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":148,"y":1113,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#22c55e","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":349,"y":1113,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":429,"y":1113,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#22c55e","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":630,"y":1113,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":32,"y":1149,"w":104,"h":30,"z":1,"props":{"text":"GPT Biz","size":18,"font":"ChakraPetch-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":148,"y":1149,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#2dd4bf","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":349,"y":1149,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":429,"y":1149,"w":193,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#2dd4bf","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":630,"y":1149,"w":58,"h":30,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":32,"y":1185,"w":104,"h":30,"z":1,"props":{"text":"Gemini","size":18,"font":"ChakraPetch-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":148,"y":1185,"w":193,"h":30,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#60a5fa","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":349,"y":1185,"w":58,"h":30,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":429,"y":1185,"w":193,"h":30,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#60a5fa","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":630,"y":1185,"w":58,"h":30,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":32,"y":1221,"w":104,"h":30,"z":1,"props":{"text":"DeepSeek","size":18,"font":"ChakraPetch-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":148,"y":1221,"w":193,"h":30,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#a78bfa","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":349,"y":1221,"w":58,"h":30,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":429,"y":1221,"w":193,"h":30,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"style":"segments","segments":13,"skew":6,"thickness":14,"color":"#a78bfa","track":"#222532","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":630,"y":1221,"w":58,"h":30,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}]},"cyberpunk":{"old":[{"id":"b3_bg","type":"rect","x":880,"y":416,"w":384,"h":288,"z":0,"props":{"fill":"#0e0c24","alpha":235,"radius":12,"outline":"#fcee0a","border_width":2}},{"id":"q_hdr","type":"text","x":896,"y":432,"w":352,"h":28,"z":1,"props":{"text":"AI QUOTA // 5H & TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#fcee0a"}},{"id":"quota_claude_5h","type":"bar","x":896,"y":472,"w":168,"h":64,"z":1,"props":{"source":"quota_claude_5h","label":"Claude 5h","thickness":14,"color":"#3fb950","track":"#1a1830","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_claude_tuan","type":"bar","x":1080,"y":472,"w":168,"h":64,"z":1,"props":{"source":"quota_claude_tuan","label":"Tuần","thickness":14,"color":"#3fb950","track":"#1a1830","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_gemini_5h","type":"bar","x":896,"y":544,"w":168,"h":64,"z":1,"props":{"source":"quota_gemini_5h","label":"Gemini 5h","thickness":14,"color":"#3fb950","track":"#1a1830","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_gemini_tuan","type":"bar","x":1080,"y":544,"w":168,"h":64,"z":1,"props":{"source":"quota_gemini_tuan","label":"Tuần","thickness":14,"color":"#3fb950","track":"#1a1830","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_opencode_5h","type":"bar","x":896,"y":616,"w":168,"h":64,"z":1,"props":{"source":"quota_opencode_5h","label":"OpenCode 5h","thickness":14,"color":"#3fb950","track":"#1a1830","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":12,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_opencode_tuan","type":"bar","x":1080,"y":616,"w":168,"h":64,"z":1,"props":{"source":"quota_opencode_tuan","label":"Tuần","thickness":14,"color":"#3fb950","track":"#1a1830","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":13,"value_size":22,"label_color":"#8491a6"}}],"new":[{"id":"b3_bg","type":"rect","x":880,"y":416,"w":384,"h":288,"z":0,"props":{"fill":"#0e0c24","alpha":235,"radius":12,"outline":"#fcee0a","border_width":2}},{"id":"q_hdr","type":"text","x":890,"y":428,"w":88,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#fcee0a","letter_spacing":1}},{"id":"q_h5","type":"text","x":986,"y":428,"w":128,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#00f5ff","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":1126,"y":428,"w":128,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#00f5ff","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":890,"y":460,"w":88,"h":40,"z":1,"props":{"text":"Claude","size":16,"font":"BeVietnamPro-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":986,"y":460,"w":72,"h":40,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"segments":8,"thickness":14,"color":"#f08a5d","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":1064,"y":460,"w":50,"h":40,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":16,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":1126,"y":460,"w":72,"h":40,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"segments":8,"thickness":14,"color":"#f08a5d","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":1204,"y":460,"w":50,"h":40,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":16,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":890,"y":508,"w":88,"h":40,"z":1,"props":{"text":"GPT Plus","size":16,"font":"BeVietnamPro-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":986,"y":508,"w":72,"h":40,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"segments":8,"thickness":14,"color":"#22c55e","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":1064,"y":508,"w":50,"h":40,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":16,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":1126,"y":508,"w":72,"h":40,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"segments":8,"thickness":14,"color":"#22c55e","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":1204,"y":508,"w":50,"h":40,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":16,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":890,"y":556,"w":88,"h":40,"z":1,"props":{"text":"GPT Biz","size":16,"font":"BeVietnamPro-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":986,"y":556,"w":72,"h":40,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"segments":8,"thickness":14,"color":"#2dd4bf","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":1064,"y":556,"w":50,"h":40,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":16,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":1126,"y":556,"w":72,"h":40,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"segments":8,"thickness":14,"color":"#2dd4bf","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":1204,"y":556,"w":50,"h":40,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":16,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":890,"y":604,"w":88,"h":40,"z":1,"props":{"text":"Gemini","size":16,"font":"BeVietnamPro-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":986,"y":604,"w":72,"h":40,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"segments":8,"thickness":14,"color":"#60a5fa","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":1064,"y":604,"w":50,"h":40,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":16,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":1126,"y":604,"w":72,"h":40,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"segments":8,"thickness":14,"color":"#60a5fa","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":1204,"y":604,"w":50,"h":40,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":16,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":890,"y":652,"w":88,"h":40,"z":1,"props":{"text":"DeepSeek","size":16,"font":"BeVietnamPro-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":986,"y":652,"w":72,"h":40,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"segments":8,"thickness":14,"color":"#a78bfa","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":1064,"y":652,"w":50,"h":40,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":16,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":1126,"y":652,"w":72,"h":40,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"segments":8,"thickness":14,"color":"#a78bfa","track":"#1a1830","radius":4,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":1204,"y":652,"w":50,"h":40,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":16,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}]},"toigian":{"old":[{"id":"c4_bg","type":"rect","x":960,"y":496,"w":272,"h":168,"z":0,"props":{"fill":"#11151f","alpha":225,"outline":"#222a3a"}},{"id":"m_claude","type":"value","x":976,"y":512,"w":240,"h":136,"z":1,"props":{"source":"quota_claude_tuan","label":"CLAUDE TUẦN","decimals":0,"size":56,"color":"#3fb950","align":"center","warn":50,"hot":20,"invert_threshold":true}}],"new":[{"id":"c4_bg","type":"rect","x":960,"y":496,"w":272,"h":168,"z":0,"props":{"fill":"#11151f","alpha":225,"outline":"#222a3a"}},{"id":"q_claude_lbl","type":"text","x":972,"y":504,"w":88,"h":27,"z":1,"props":{"text":"Claude","size":16,"font":"BeVietnamPro-SemiBold","color":"#f08a5d"}},{"id":"q_claude_tuan_b","type":"bar","x":1068,"y":504,"w":94,"h":27,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"thickness":9,"color":"#f08a5d","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":1170,"y":504,"w":50,"h":27,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":16,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":972,"y":535,"w":88,"h":27,"z":1,"props":{"text":"GPT Plus","size":16,"font":"BeVietnamPro-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_tuan_b","type":"bar","x":1068,"y":535,"w":94,"h":27,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"thickness":9,"color":"#22c55e","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":1170,"y":535,"w":50,"h":27,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":16,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":972,"y":566,"w":88,"h":27,"z":1,"props":{"text":"GPT Biz","size":16,"font":"BeVietnamPro-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":1068,"y":566,"w":94,"h":27,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"thickness":9,"color":"#2dd4bf","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":1170,"y":566,"w":50,"h":27,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":16,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":972,"y":597,"w":88,"h":27,"z":1,"props":{"text":"Gemini","size":16,"font":"BeVietnamPro-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_tuan_b","type":"bar","x":1068,"y":597,"w":94,"h":27,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"thickness":9,"color":"#60a5fa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":1170,"y":597,"w":50,"h":27,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":16,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":972,"y":628,"w":88,"h":27,"z":1,"props":{"text":"DeepSeek","size":16,"font":"BeVietnamPro-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_tuan_b","type":"bar","x":1068,"y":628,"w":94,"h":27,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"thickness":9,"color":"#a78bfa","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":1170,"y":628,"w":50,"h":27,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":16,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}]},"ai_quota":{"old":[{"id":"c_bg","type":"rect","x":16,"y":96,"w":400,"h":608,"z":0,"props":{"fill":"#101726","alpha":235,"outline":"#2a3b58"}},{"id":"c_hdr","type":"text","x":40,"y":112,"w":352,"h":40,"z":1,"props":{"text":"CLAUDE","size":28,"font":"ChakraPetch-Bold","align":"center"}},{"id":"c_g5","type":"gauge","x":80,"y":160,"w":272,"h":272,"z":1,"props":{"source":"quota_claude_5h","label":"CỬA SỔ 5H","thickness":24,"color":"#3fb950","track":"#1b2638","warn":50,"hot":20,"invert_threshold":true}},{"id":"c_b5","type":"bar","x":40,"y":448,"w":352,"h":64,"z":1,"props":{"source":"quota_claude_5h","label":"Claude 5h","thickness":18,"color":"#3fb950","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":26,"label_color":"#8491a6"}},{"id":"c_bt","type":"bar","x":40,"y":528,"w":352,"h":64,"z":1,"props":{"source":"quota_claude_tuan","label":"Claude tuần","thickness":18,"color":"#3fb950","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":26,"label_color":"#8491a6"}},{"id":"c_vt","type":"value","x":40,"y":608,"w":352,"h":80,"z":1,"props":{"source":"quota_claude_tuan","label":"TUẦN CÒN LẠI","decimals":0,"size":46,"label_size":13,"color":"#3fb950","align":"center","warn":50,"hot":20,"invert_threshold":true}},{"id":"g_bg","type":"rect","x":440,"y":96,"w":400,"h":608,"z":0,"props":{"fill":"#101726","alpha":235,"outline":"#2a3b58"}},{"id":"g_hdr","type":"text","x":464,"y":112,"w":352,"h":40,"z":1,"props":{"text":"GEMINI","size":28,"font":"ChakraPetch-Bold","align":"center"}},{"id":"g_g5","type":"gauge","x":504,"y":160,"w":272,"h":272,"z":1,"props":{"source":"quota_gemini_5h","label":"CỬA SỔ 5H","thickness":24,"color":"#3fb950","track":"#1b2638","warn":50,"hot":20,"invert_threshold":true}},{"id":"g_b5","type":"bar","x":464,"y":448,"w":352,"h":64,"z":1,"props":{"source":"quota_gemini_5h","label":"Gemini 5h","thickness":18,"color":"#3fb950","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":26,"label_color":"#8491a6"}},{"id":"g_bt","type":"bar","x":464,"y":528,"w":352,"h":64,"z":1,"props":{"source":"quota_gemini_tuan","label":"Gemini tuần","thickness":18,"color":"#3fb950","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":26,"label_color":"#8491a6"}},{"id":"g_vt","type":"value","x":464,"y":608,"w":352,"h":80,"z":1,"props":{"source":"quota_gemini_tuan","label":"TUẦN CÒN LẠI","decimals":0,"size":46,"label_size":13,"color":"#3fb950","align":"center","warn":50,"hot":20,"invert_threshold":true}},{"id":"o_bg","type":"rect","x":864,"y":96,"w":400,"h":608,"z":0,"props":{"fill":"#101726","alpha":235,"outline":"#2a3b58"}},{"id":"o_hdr","type":"text","x":888,"y":112,"w":352,"h":40,"z":1,"props":{"text":"OPENCODE","size":28,"font":"ChakraPetch-Bold","align":"center"}},{"id":"o_g5","type":"gauge","x":928,"y":160,"w":272,"h":272,"z":1,"props":{"source":"quota_opencode_5h","label":"CỬA SỔ 5H","thickness":24,"color":"#3fb950","track":"#1b2638","warn":50,"hot":20,"invert_threshold":true}},{"id":"o_b5","type":"bar","x":888,"y":448,"w":352,"h":64,"z":1,"props":{"source":"quota_opencode_5h","label":"OpenCode 5h","thickness":16,"color":"#3fb950","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_color":"#8491a6"}},{"id":"o_bt","type":"bar","x":888,"y":528,"w":352,"h":64,"z":1,"props":{"source":"quota_opencode_tuan","label":"OpenCode tuần","thickness":16,"color":"#3fb950","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_color":"#8491a6"}},{"id":"o_bm","type":"bar","x":888,"y":608,"w":352,"h":64,"z":1,"props":{"source":"quota_opencode_thang","label":"OpenCode tháng","thickness":16,"color":"#3fb950","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_color":"#8491a6"}}],"new":[{"id":"claude_bg","type":"rect","x":16,"y":96,"w":240,"h":608,"z":0,"props":{"fill":"#101726","alpha":235,"outline":"#2a3b58","accent_line":"top","accent_color":"#f08a5d"}},{"id":"claude_hdr","type":"text","x":28,"y":114,"w":216,"h":34,"z":1,"props":{"text":"CLAUDE","size":22,"font":"ChakraPetch-Bold","color":"#f08a5d","align":"center","letter_spacing":1}},{"id":"claude_g5","type":"gauge","x":48,"y":160,"w":176,"h":176,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"color":"#f08a5d","track":"#1b2638","warn":50,"hot":20,"invert_threshold":true,"value_size":40}},{"id":"claude_g5_lbl","type":"text","x":32,"y":340,"w":208,"h":24,"z":1,"props":{"text":"CỬA SỔ 5H","size":16,"font":"ChakraPetch-SemiBold","color":"#8491a6","align":"center"}},{"id":"claude_b5","type":"bar","x":32,"y":376,"w":208,"h":84,"z":1,"props":{"source":"quota_claude_5h","label":"5H","thickness":14,"color":"#f08a5d","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"claude_bt","type":"bar","x":32,"y":476,"w":208,"h":84,"z":1,"props":{"source":"quota_claude_tuan","label":"TUẦN","thickness":14,"color":"#f08a5d","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"claude_vt","type":"value","x":32,"y":572,"w":208,"h":96,"z":1,"props":{"source":"quota_claude_tuan","label":"TUẦN CÒN LẠI","decimals":0,"size":46,"color":"#f08a5d","align":"center","warn":50,"hot":20,"invert_threshold":true}},{"id":"chatgpt_bg","type":"rect","x":268,"y":96,"w":240,"h":608,"z":0,"props":{"fill":"#101726","alpha":235,"outline":"#2a3b58","accent_line":"top","accent_color":"#22c55e"}},{"id":"chatgpt_hdr","type":"text","x":280,"y":114,"w":216,"h":34,"z":1,"props":{"text":"GPT PLUS","size":22,"font":"ChakraPetch-Bold","color":"#22c55e","align":"center","letter_spacing":1}},{"id":"chatgpt_g5","type":"gauge","x":300,"y":160,"w":176,"h":176,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"color":"#22c55e","track":"#1b2638","warn":50,"hot":20,"invert_threshold":true,"value_size":40}},{"id":"chatgpt_g5_lbl","type":"text","x":284,"y":340,"w":208,"h":24,"z":1,"props":{"text":"CỬA SỔ 5H","size":16,"font":"ChakraPetch-SemiBold","color":"#8491a6","align":"center"}},{"id":"chatgpt_b5","type":"bar","x":284,"y":376,"w":208,"h":84,"z":1,"props":{"source":"quota_chatgpt_5h","label":"5H","thickness":14,"color":"#22c55e","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"chatgpt_bt","type":"bar","x":284,"y":476,"w":208,"h":84,"z":1,"props":{"source":"quota_chatgpt_tuan","label":"TUẦN","thickness":14,"color":"#22c55e","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"chatgpt_vt","type":"value","x":284,"y":572,"w":208,"h":96,"z":1,"props":{"source":"quota_chatgpt_tuan","label":"TUẦN CÒN LẠI","decimals":0,"size":46,"color":"#22c55e","align":"center","warn":50,"hot":20,"invert_threshold":true}},{"id":"chatgptbiz_bg","type":"rect","x":520,"y":96,"w":240,"h":608,"z":0,"props":{"fill":"#101726","alpha":235,"outline":"#2a3b58","accent_line":"top","accent_color":"#2dd4bf"}},{"id":"chatgptbiz_hdr","type":"text","x":532,"y":114,"w":216,"h":34,"z":1,"props":{"text":"GPT BIZ","size":22,"font":"ChakraPetch-Bold","color":"#2dd4bf","align":"center","letter_spacing":1}},{"id":"chatgptbiz_g5","type":"gauge","x":552,"y":160,"w":176,"h":176,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"color":"#2dd4bf","track":"#1b2638","warn":50,"hot":20,"invert_threshold":true,"value_size":40}},{"id":"chatgptbiz_g5_lbl","type":"text","x":536,"y":340,"w":208,"h":24,"z":1,"props":{"text":"CỬA SỔ 5H","size":16,"font":"ChakraPetch-SemiBold","color":"#8491a6","align":"center"}},{"id":"chatgptbiz_b5","type":"bar","x":536,"y":376,"w":208,"h":84,"z":1,"props":{"source":"quota_chatgptbiz_5h","label":"5H","thickness":14,"color":"#2dd4bf","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"chatgptbiz_bt","type":"bar","x":536,"y":476,"w":208,"h":84,"z":1,"props":{"source":"quota_chatgptbiz_tuan","label":"TUẦN","thickness":14,"color":"#2dd4bf","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"chatgptbiz_vt","type":"value","x":536,"y":572,"w":208,"h":96,"z":1,"props":{"source":"quota_chatgptbiz_tuan","label":"TUẦN CÒN LẠI","decimals":0,"size":46,"color":"#2dd4bf","align":"center","warn":50,"hot":20,"invert_threshold":true}},{"id":"gemini_bg","type":"rect","x":772,"y":96,"w":240,"h":608,"z":0,"props":{"fill":"#101726","alpha":235,"outline":"#2a3b58","accent_line":"top","accent_color":"#60a5fa"}},{"id":"gemini_hdr","type":"text","x":784,"y":114,"w":216,"h":34,"z":1,"props":{"text":"GEMINI","size":22,"font":"ChakraPetch-Bold","color":"#60a5fa","align":"center","letter_spacing":1}},{"id":"gemini_g5","type":"gauge","x":804,"y":160,"w":176,"h":176,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"color":"#60a5fa","track":"#1b2638","warn":50,"hot":20,"invert_threshold":true,"value_size":40}},{"id":"gemini_g5_lbl","type":"text","x":788,"y":340,"w":208,"h":24,"z":1,"props":{"text":"CỬA SỔ 5H","size":16,"font":"ChakraPetch-SemiBold","color":"#8491a6","align":"center"}},{"id":"gemini_b5","type":"bar","x":788,"y":376,"w":208,"h":84,"z":1,"props":{"source":"quota_gemini_5h","label":"5H","thickness":14,"color":"#60a5fa","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"gemini_bt","type":"bar","x":788,"y":476,"w":208,"h":84,"z":1,"props":{"source":"quota_gemini_tuan","label":"TUẦN","thickness":14,"color":"#60a5fa","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"gemini_vt","type":"value","x":788,"y":572,"w":208,"h":96,"z":1,"props":{"source":"quota_gemini_tuan","label":"TUẦN CÒN LẠI","decimals":0,"size":46,"color":"#60a5fa","align":"center","warn":50,"hot":20,"invert_threshold":true}},{"id":"opencode_bg","type":"rect","x":1024,"y":96,"w":240,"h":608,"z":0,"props":{"fill":"#101726","alpha":235,"outline":"#2a3b58","accent_line":"top","accent_color":"#a78bfa"}},{"id":"opencode_hdr","type":"text","x":1036,"y":114,"w":216,"h":34,"z":1,"props":{"text":"DEEPSEEK","size":22,"font":"ChakraPetch-Bold","color":"#a78bfa","align":"center","letter_spacing":1}},{"id":"opencode_g5","type":"gauge","x":1056,"y":160,"w":176,"h":176,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"color":"#a78bfa","track":"#1b2638","warn":50,"hot":20,"invert_threshold":true,"value_size":40}},{"id":"opencode_g5_lbl","type":"text","x":1040,"y":340,"w":208,"h":24,"z":1,"props":{"text":"CỬA SỔ 5H","size":16,"font":"ChakraPetch-SemiBold","color":"#8491a6","align":"center"}},{"id":"opencode_b5","type":"bar","x":1040,"y":376,"w":208,"h":84,"z":1,"props":{"source":"quota_opencode_5h","label":"5H","thickness":14,"color":"#a78bfa","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"opencode_bt","type":"bar","x":1040,"y":476,"w":208,"h":84,"z":1,"props":{"source":"quota_opencode_tuan","label":"TUẦN","thickness":14,"color":"#a78bfa","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}},{"id":"opencode_bm","type":"bar","x":1040,"y":576,"w":208,"h":84,"z":1,"props":{"source":"quota_opencode_thang","label":"THÁNG","thickness":14,"color":"#a78bfa","track":"#1b2638","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":16,"value_size":24,"label_font":"ChakraPetch-SemiBold","label_color":"#94a3b8"}}]},"doc_tongquan2":{"old":[{"id":"q_bg","type":"rect","x":24,"y":984,"w":672,"h":272,"z":0,"props":{"fill":"#0d1322","alpha":235,"outline":"#253452"}},{"id":"d2_q_hdr","type":"text","x":48,"y":1000,"w":320,"h":28,"z":1,"props":{"text":"AI QUOTA · 5H & TUẦN","size":18,"font":"ChakraPetch-Bold","color":"#94a3b8"}},{"id":"quota_claude_5h","type":"bar","x":48,"y":1040,"w":304,"h":64,"z":1,"props":{"source":"quota_claude_5h","label":"Claude 5h","thickness":14,"color":"#3fb950","track":"#172238","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":15,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_claude_tuan","type":"bar","x":368,"y":1040,"w":304,"h":64,"z":1,"props":{"source":"quota_claude_tuan","label":"Claude tuần","thickness":14,"color":"#3fb950","track":"#172238","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":15,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_gemini_5h","type":"bar","x":48,"y":1112,"w":304,"h":64,"z":1,"props":{"source":"quota_gemini_5h","label":"Gemini 5h","thickness":14,"color":"#3fb950","track":"#172238","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":15,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_gemini_tuan","type":"bar","x":368,"y":1112,"w":304,"h":64,"z":1,"props":{"source":"quota_gemini_tuan","label":"Gemini tuần","thickness":14,"color":"#3fb950","track":"#172238","radius":6,"warn":50,"hot":20,"invert_threshold":true,"label_size":15,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_opencode_5h","type":"bar","x":48,"y":1184,"w":304,"h":64,"z":1,"props":{"source":"quota_opencode_5h","label":"OpenCode 5h","thickness":14,"color":"#3fb950","track":"#172238","radius":6,"warn":50,"hot":20,"invert_threshold":true,"value_size":22,"label_color":"#8491a6"}},{"id":"quota_opencode_tuan","type":"bar","x":368,"y":1184,"w":304,"h":64,"z":1,"props":{"source":"quota_opencode_tuan","label":"OpenCode tuần","thickness":14,"color":"#3fb950","track":"#172238","radius":6,"warn":50,"hot":20,"invert_threshold":true,"value_size":22,"label_color":"#8491a6"}}],"new":[{"id":"q_bg","type":"rect","x":24,"y":984,"w":672,"h":272,"z":0,"props":{"fill":"#0d1322","alpha":235,"outline":"#253452"}},{"id":"q_hdr","type":"text","x":40,"y":996,"w":104,"h":24,"z":1,"props":{"text":"AI QUOTA","size":16,"font":"ChakraPetch-Bold","color":"#94a3b8","letter_spacing":1}},{"id":"q_h5","type":"text","x":156,"y":996,"w":251,"h":24,"z":1,"props":{"text":"5H","size":16,"font":"ChakraPetch-Bold","color":"#cbd5e1","align":"center","letter_spacing":1}},{"id":"q_hw","type":"text","x":429,"y":996,"w":251,"h":24,"z":1,"props":{"text":"TUẦN","size":16,"font":"ChakraPetch-Bold","color":"#cbd5e1","align":"center","letter_spacing":1}},{"id":"q_claude_lbl","type":"text","x":40,"y":1030,"w":104,"h":36,"z":1,"props":{"text":"Claude","size":18,"font":"BeVietnamPro-SemiBold","color":"#f08a5d"}},{"id":"q_claude_5h_b","type":"bar","x":156,"y":1030,"w":185,"h":36,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#f08a5d","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_5h_v","type":"value","x":349,"y":1030,"w":58,"h":36,"z":1,"props":{"source":"quota_claude_5h","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_b","type":"bar","x":429,"y":1030,"w":185,"h":36,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#f08a5d","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_claude_tuan_v","type":"value","x":622,"y":1030,"w":58,"h":36,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":18,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":40,"y":1074,"w":104,"h":36,"z":1,"props":{"text":"GPT Plus","size":18,"font":"BeVietnamPro-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_5h_b","type":"bar","x":156,"y":1074,"w":185,"h":36,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#22c55e","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_5h_v","type":"value","x":349,"y":1074,"w":58,"h":36,"z":1,"props":{"source":"quota_chatgpt_5h","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_b","type":"bar","x":429,"y":1074,"w":185,"h":36,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#22c55e","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_tuan_v","type":"value","x":622,"y":1074,"w":58,"h":36,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":18,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":40,"y":1118,"w":104,"h":36,"z":1,"props":{"text":"GPT Biz","size":18,"font":"BeVietnamPro-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_5h_b","type":"bar","x":156,"y":1118,"w":185,"h":36,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#2dd4bf","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_5h_v","type":"value","x":349,"y":1118,"w":58,"h":36,"z":1,"props":{"source":"quota_chatgptbiz_5h","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_b","type":"bar","x":429,"y":1118,"w":185,"h":36,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#2dd4bf","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":622,"y":1118,"w":58,"h":36,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":18,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":40,"y":1162,"w":104,"h":36,"z":1,"props":{"text":"Gemini","size":18,"font":"BeVietnamPro-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_5h_b","type":"bar","x":156,"y":1162,"w":185,"h":36,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#60a5fa","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_5h_v","type":"value","x":349,"y":1162,"w":58,"h":36,"z":1,"props":{"source":"quota_gemini_5h","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_b","type":"bar","x":429,"y":1162,"w":185,"h":36,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#60a5fa","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_tuan_v","type":"value","x":622,"y":1162,"w":58,"h":36,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":18,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":40,"y":1206,"w":104,"h":36,"z":1,"props":{"text":"DeepSeek","size":18,"font":"BeVietnamPro-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_5h_b","type":"bar","x":156,"y":1206,"w":185,"h":36,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#a78bfa","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_5h_v","type":"value","x":349,"y":1206,"w":58,"h":36,"z":1,"props":{"source":"quota_opencode_5h","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_b","type":"bar","x":429,"y":1206,"w":185,"h":36,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"show_value":false,"segments":13,"thickness":14,"color":"#a78bfa","track":"#172238","radius":5,"warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_tuan_v","type":"value","x":622,"y":1206,"w":58,"h":36,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":18,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}]},"doc_toigian":{"old":[{"id":"dt_cl","type":"value","x":464,"y":1016,"w":176,"h":112,"z":1,"props":{"source":"quota_claude_tuan","label":"CLAUDE TUẦN","decimals":0,"size":44,"label_size":14,"color":"#3fb950","align":"right","warn":50,"hot":20,"invert_threshold":true}}],"new":[{"id":"q_claude_lbl","type":"text","x":464,"y":1016,"w":88,"h":20,"z":1,"props":{"text":"Claude","size":16,"font":"BeVietnamPro-SemiBold","color":"#f08a5d"}},{"id":"q_claude_tuan_v","type":"value","x":590,"y":1016,"w":50,"h":20,"z":1,"props":{"source":"quota_claude_tuan","show_label":false,"decimals":0,"size":16,"color":"#f08a5d","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgpt_lbl","type":"text","x":464,"y":1039,"w":88,"h":20,"z":1,"props":{"text":"GPT Plus","size":16,"font":"BeVietnamPro-SemiBold","color":"#22c55e"}},{"id":"q_chatgpt_tuan_v","type":"value","x":590,"y":1039,"w":50,"h":20,"z":1,"props":{"source":"quota_chatgpt_tuan","show_label":false,"decimals":0,"size":16,"color":"#22c55e","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_chatgptbiz_lbl","type":"text","x":464,"y":1062,"w":88,"h":20,"z":1,"props":{"text":"GPT Biz","size":16,"font":"BeVietnamPro-SemiBold","color":"#2dd4bf"}},{"id":"q_chatgptbiz_tuan_v","type":"value","x":590,"y":1062,"w":50,"h":20,"z":1,"props":{"source":"quota_chatgptbiz_tuan","show_label":false,"decimals":0,"size":16,"color":"#2dd4bf","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_gemini_lbl","type":"text","x":464,"y":1085,"w":88,"h":20,"z":1,"props":{"text":"Gemini","size":16,"font":"BeVietnamPro-SemiBold","color":"#60a5fa"}},{"id":"q_gemini_tuan_v","type":"value","x":590,"y":1085,"w":50,"h":20,"z":1,"props":{"source":"quota_gemini_tuan","show_label":false,"decimals":0,"size":16,"color":"#60a5fa","align":"right","warn":50,"hot":20,"invert_threshold":true}},{"id":"q_opencode_lbl","type":"text","x":464,"y":1108,"w":88,"h":20,"z":1,"props":{"text":"DeepSeek","size":16,"font":"BeVietnamPro-SemiBold","color":"#a78bfa"}},{"id":"q_opencode_tuan_v","type":"value","x":590,"y":1108,"w":50,"h":20,"z":1,"props":{"source":"quota_opencode_tuan","show_label":false,"decimals":0,"size":16,"color":"#a78bfa","align":"right","warn":50,"hot":20,"invert_threshold":true}}]}}"####;

// ---------------------------------------------------------------- tien ich chung --

fn null_value() -> &'static Value {
    static N: Value = Value::Null;
    &N
}

fn py_isspace(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}

fn py_strip(s: &str) -> &str {
    s.trim_matches(py_isspace)
}

fn is_ascii_digit(c: u8) -> bool {
    c.is_ascii_digit()
}

/// Marker {"$f": "nan"|"inf"|"-inf"|"-0.0"} -> f64.
fn marker_float(value: &Value) -> Option<f64> {
    let obj = value.as_object()?;
    if obj.len() != 1 {
        return None;
    }
    let tag = obj.get("$f")?.as_str()?;
    match tag {
        "nan" => Some(f64::NAN),
        "inf" => Some(f64::INFINITY),
        "-inf" => Some(f64::NEG_INFINITY),
        "-0.0" => Some(-0.0_f64),
        _ => None,
    }
}

/// Marker {"$b": "hex"} -> chuoi hex (chua giai ma).
fn marker_bytes_hex(value: &Value) -> Option<&str> {
    let obj = value.as_object()?;
    if obj.len() != 1 {
        return None;
    }
    obj.get("$b")?.as_str()
}

fn hex_decode(h: &str) -> Option<Vec<u8>> {
    let b = h.as_bytes();
    if b.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    let mut i = 0usize;
    while i + 1 < b.len() {
        let hi = (b[i] as char).to_digit(16)?;
        let lo = (b[i + 1] as char).to_digit(16)?;
        out.push((hi * 16 + lo) as u8);
        i += 2;
    }
    Some(out)
}

/// Marker bytes -> bytes (marker khong hop le coi nhu rong).
fn marker_bytes(value: &Value) -> Option<Vec<u8>> {
    let h = marker_bytes_hex(value)?;
    Some(hex_decode(h).unwrap_or_default())
}

fn is_marker(value: &Value) -> bool {
    marker_float(value).is_some() || marker_bytes_hex(value).is_some()
}

/// Dict Python: object nhung khong phai marker.
fn as_dict(value: &Value) -> Option<&Map<String, Value>> {
    if is_marker(value) {
        None
    } else {
        value.as_object()
    }
}

/// Kieu khong hash duoc trong Python (list/dict).
fn is_unhashable(value: &Value) -> bool {
    matches!(value, Value::Array(_)) || (value.is_object() && !is_marker(value))
}

/// bool(v) cua Python.
fn py_truthy(value: &Value) -> bool {
    if let Some(f) = marker_float(value) {
        return f != 0.0;
    }
    if marker_bytes_hex(value).is_some() {
        return !marker_bytes(value).map(|b| b.is_empty()).unwrap_or(true);
    }
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|x| x != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

// -- so thuc dac biet / repr / str kieu Python ------------------------------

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
    // Rust in chuoi chu so ngan nhat, cung tap voi repr() cua Python.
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

fn py_bytes_repr(bytes: &[u8]) -> String {
    let has_sq = bytes.contains(&b'\'');
    let has_dq = bytes.contains(&b'"');
    let quote = if has_sq && !has_dq { b'"' } else { b'\'' };
    let mut out = String::new();
    out.push('b');
    out.push(quote as char);
    for &b in bytes {
        match b {
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            x if x == quote => {
                out.push('\\');
                out.push(x as char);
            }
            0x20..=0x7e => out.push(b as char),
            x => out.push_str(&format!("\\x{:02x}", x)),
        }
    }
    out.push(quote as char);
    out
}

fn py_repr(value: &Value) -> String {
    if let Some(f) = marker_float(value) {
        return py_float_repr(f);
    }
    if let Some(b) = marker_bytes(value) {
        return py_bytes_repr(&b);
    }
    match value {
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

fn py_str_value(value: &Value) -> String {
    if let Some(f) = marker_float(value) {
        return py_float_repr(f);
    }
    if let Some(b) = marker_bytes(value) {
        return py_bytes_repr(&b);
    }
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Null => "None".to_string(),
        _ => py_repr(value),
    }
}

// -- int()/float() cua Python ------------------------------------------------

// Khoi 10 chu so thap phan Unicode (Nd), Unicode 15.1.
const ND_STARTS: [u32; 64] = [
    0x30, 0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66,
    0xDE6, 0xE50, 0xED0, 0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90,
    0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0,
    0xFF10, 0x104A0, 0x10D30, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0,
    0x11650, 0x116C0, 0x11730, 0x118E0, 0x11950, 0x11C50, 0x11D50, 0x11DA0, 0x11F50, 0x16A60,
    0x16AC0, 0x16B50, 0x1D7CE, 0x1E140, 0x1E2F0, 0x1E4F0, 0x1E950, 0x1FBF0,
];

fn py_decimal_digit(c: char) -> Option<u32> {
    let u = c as u32;
    for &start in ND_STARTS.iter() {
        if u >= start && u < start + 10 {
            return Some(u - start);
        }
    }
    None
}

/// Doi chuoi thanh ASCII nhu _PyUnicode_TransformDecimalAndSpaceToASCII.
fn decimal_space_to_ascii(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if py_isspace(c) {
            out.push(' ');
        } else if let Some(d) = py_decimal_digit(c) {
            out.push((b'0' + d as u8) as char);
        } else if c.is_ascii() {
            out.push(c);
        } else {
            return None;
        }
    }
    Some(out)
}

/// float(s) cua Python; None neu sai.
fn py_float_str(s: &str) -> Option<f64> {
    let ascii = decimal_space_to_ascii(s)?;
    let body = ascii.trim_matches(|c: char| c.is_ascii_whitespace());
    if body.is_empty() {
        return None;
    }
    let bytes = body.as_bytes();
    let mut cleaned = String::with_capacity(bytes.len());
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'_' {
            let prev = if i == 0 { 0 } else { bytes[i - 1] };
            let next = if i + 1 >= bytes.len() { 0 } else { bytes[i + 1] };
            if !is_ascii_digit(prev) || !is_ascii_digit(next) {
                return None;
            }
        } else {
            cleaned.push(b as char);
        }
    }
    let cb = cleaned.as_bytes();
    let mut i = 0usize;
    if i < cb.len() && (cb[i] == b'+' || cb[i] == b'-') {
        i += 1;
    }
    let rest = &cleaned[i..];
    let lower = rest.to_ascii_lowercase();
    if lower == "inf" || lower == "infinity" || lower == "nan" {
        let neg = cleaned.starts_with('-');
        return Some(match lower.as_str() {
            "inf" | "infinity" => {
                if neg {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }
            }
            _ => {
                if neg {
                    -f64::NAN
                } else {
                    f64::NAN
                }
            }
        });
    }
    let cb2 = rest.as_bytes();
    let mut j = 0usize;
    let mut digits_before = 0usize;
    while j < cb2.len() && is_ascii_digit(cb2[j]) {
        j += 1;
        digits_before += 1;
    }
    let mut digits_after = 0usize;
    if j < cb2.len() && cb2[j] == b'.' {
        j += 1;
        while j < cb2.len() && is_ascii_digit(cb2[j]) {
            j += 1;
            digits_after += 1;
        }
    }
    if digits_before == 0 && digits_after == 0 {
        return None;
    }
    if j < cb2.len() && (cb2[j] == b'e' || cb2[j] == b'E') {
        j += 1;
        if j < cb2.len() && (cb2[j] == b'+' || cb2[j] == b'-') {
            j += 1;
        }
        let mut exp_digits = 0usize;
        while j < cb2.len() && is_ascii_digit(cb2[j]) {
            j += 1;
            exp_digits += 1;
        }
        if exp_digits == 0 {
            return None;
        }
    }
    if j != cb2.len() {
        return None;
    }
    cleaned.parse::<f64>().ok()
}

/// int(s) cua Python (co so 10).
fn py_int_str(s: &str) -> Result<i128, Error> {
    let ascii = decimal_space_to_ascii(s)
        .ok_or_else(|| Error::new("ValueError", "invalid literal for int() with base 10"))?;
    let t = ascii.trim_matches(|c: char| c.is_ascii_whitespace());
    if t.is_empty() {
        return Err(Error::new("ValueError", "invalid literal for int() with base 10"));
    }
    let bytes = t.as_bytes();
    let mut i = 0usize;
    let mut neg = false;
    if bytes[0] == b'+' {
        i = 1;
    } else if bytes[0] == b'-' {
        neg = true;
        i = 1;
    }
    let body = &bytes[i..];
    if body.is_empty() {
        return Err(Error::new("ValueError", "invalid literal for int() with base 10"));
    }
    const LIM: u128 = 1u128 << 127;
    let mut mag: u128 = 0;
    let mut overflow = false;
    let mut prev_digit = false;
    let mut saw_digit = false;
    for (j, &c) in body.iter().enumerate() {
        if c == b'_' {
            if !prev_digit {
                return Err(Error::new("ValueError", "invalid literal for int() with base 10"));
            }
            let next_ok = body.get(j + 1).map_or(false, |d| d.is_ascii_digit());
            if !next_ok {
                return Err(Error::new("ValueError", "invalid literal for int() with base 10"));
            }
            prev_digit = false;
        } else if c.is_ascii_digit() {
            if !overflow {
                let d = (c - b'0') as u128;
                match mag.checked_mul(10).and_then(|x| x.checked_add(d)) {
                    Some(v) if v <= LIM => mag = v,
                    _ => overflow = true,
                }
            }
            prev_digit = true;
            saw_digit = true;
        } else {
            return Err(Error::new("ValueError", "invalid literal for int() with base 10"));
        }
    }
    if !saw_digit {
        return Err(Error::new("ValueError", "invalid literal for int() with base 10"));
    }
    if overflow {
        return Ok(if neg { i128::MIN } else { i128::MAX });
    }
    if neg {
        if mag == LIM {
            Ok(i128::MIN)
        } else {
            Ok(-(mag as i128))
        }
    } else if mag > i128::MAX as u128 {
        Ok(i128::MAX)
    } else {
        Ok(mag as i128)
    }
}

/// int(s, 16) cua Python (dung cho nhánh hex cua parse_color).
fn py_int_base16(s: &str) -> Result<i128, Error> {
    let bad = || Error::new("ValueError", "invalid literal for int() with base 16");
    let ascii = decimal_space_to_ascii(s).ok_or_else(bad)?;
    let t = ascii.trim_matches(|c: char| c.is_ascii_whitespace());
    if t.is_empty() {
        return Err(bad());
    }
    let bytes = t.as_bytes();
    let mut i = 0usize;
    let mut neg = false;
    if bytes[0] == b'+' {
        i = 1;
    } else if bytes[0] == b'-' {
        neg = true;
        i = 1;
    }
    if i + 1 < bytes.len() && bytes[i] == b'0' && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X') {
        i += 2;
    }
    let body = &bytes[i..];
    if body.is_empty() {
        return Err(bad());
    }
    let mut val: i128 = 0;
    let mut prev_digit = false;
    let mut saw_digit = false;
    for (j, &c) in body.iter().enumerate() {
        if c == b'_' {
            if !prev_digit {
                return Err(bad());
            }
            let next_ok = body.get(j + 1).map_or(false, |d| d.is_ascii_hexdigit());
            if !next_ok {
                return Err(bad());
            }
            prev_digit = false;
        } else if let Some(d) = (c as char).to_digit(16) {
            val = val
                .checked_mul(16)
                .and_then(|x| x.checked_add(d as i128))
                .ok_or_else(|| Error::new("OverflowError", "int too large"))?;
            prev_digit = true;
            saw_digit = true;
        } else {
            return Err(bad());
        }
    }
    if !saw_digit {
        return Err(bad());
    }
    Ok(if neg { -val } else { val })
}

/// Doi f64 huu han sang i128 nhu int(float) cua Python.
fn f64_trunc_to_i128(x: f64) -> Result<i128, Error> {
    if x.is_nan() {
        return Err(Error::new("ValueError", "cannot convert float NaN to integer"));
    }
    if x.is_infinite() {
        return Err(Error::new("OverflowError", "cannot convert float infinity to integer"));
    }
    let t = x.trunc();
    const LIM: f64 = 170141183460469231731687303715884105728.0;
    if t >= LIM {
        return Ok(i128::MAX);
    }
    if t < -LIM {
        return Ok(i128::MIN);
    }
    Ok(t as i128)
}

/// int(x) cua Python.
fn py_int(value: &Value) -> Result<i128, Error> {
    if let Some(f) = marker_float(value) {
        return f64_trunc_to_i128(f);
    }
    if marker_bytes_hex(value).is_some() {
        return Err(Error::new(
            "TypeError",
            "int() argument must be a string, a bytes-like object or a real number, not 'bytes'",
        ));
    }
    match value {
        Value::Bool(b) => Ok(if *b { 1 } else { 0 }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i as i128)
            } else if let Some(u) = n.as_u64() {
                Ok(u as i128)
            } else if let Some(f) = n.as_f64() {
                f64_trunc_to_i128(f)
            } else {
                Err(Error::new("TypeError", "int() argument must be a string or a number"))
            }
        }
        Value::String(s) => py_int_str(s),
        Value::Null => Err(Error::new(
            "TypeError",
            "int() argument must be a string, a bytes-like object or a real number, not 'NoneType'",
        )),
        Value::Array(_) => Err(Error::new(
            "TypeError",
            "int() argument must be a string, a bytes-like object or a real number, not 'list'",
        )),
        Value::Object(_) => Err(Error::new(
            "TypeError",
            "int() argument must be a string, a bytes-like object or a real number, not 'dict'",
        )),
    }
}

/// float(x) cua Python.
fn py_float_of(value: &Value) -> Result<f64, Error> {
    if let Some(f) = marker_float(value) {
        return Ok(f);
    }
    if marker_bytes_hex(value).is_some() {
        return Err(Error::new("TypeError", "float() argument must be a string or a real number, not 'bytes'"));
    }
    match value {
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n
            .as_f64()
            .ok_or_else(|| Error::new("TypeError", "float() argument must be a string or a real number")),
        Value::String(s) => py_float_str(s)
            .ok_or_else(|| Error::new("ValueError", "could not convert string to float")),
        Value::Null => Err(Error::new(
            "TypeError",
            "float() argument must be a string or a real number, not 'NoneType'",
        )),
        Value::Array(_) => Err(Error::new(
            "TypeError",
            "float() argument must be a string or a real number, not 'list'",
        )),
        Value::Object(_) => Err(Error::new(
            "TypeError",
            "float() argument must be a string or a real number, not 'dict'",
        )),
    }
}

/// int(round(x)) cua Python: round() nua ve so chan.
fn py_round_to_i128(x: f64) -> Result<i128, Error> {
    if x.is_nan() {
        return Err(Error::new("ValueError", "cannot convert float NaN to integer"));
    }
    if x.is_infinite() {
        return Err(Error::new("OverflowError", "cannot convert float infinity to integer"));
    }
    let r = py_round(x);
    const LIM: f64 = 170141183460469231731687303715884105728.0;
    if r >= LIM {
        return Ok(i128::MAX);
    }
    if r < -LIM {
        return Ok(i128::MIN);
    }
    Ok(r as i128)
}

/// int(float) % m cua Python, chinh xac ca voi so thuc rat lon.
fn f64_int_mod(x: f64, m: u64) -> Result<i128, Error> {
    if x.is_nan() {
        return Err(Error::new("ValueError", "cannot convert float NaN to integer"));
    }
    if x.is_infinite() {
        return Err(Error::new("OverflowError", "cannot convert float infinity to integer"));
    }
    let t = x.trunc();
    const LIM: f64 = 170141183460469231731687303715884105728.0;
    if t >= -LIM && t < LIM {
        let v = t as i128;
        return Ok(v.rem_euclid(m as i128));
    }
    // |t| >= 2^127: t la so nguyen chinh xac mant * 2^(exp-1023-52).
    let bits = x.to_bits();
    let neg = (bits >> 63) != 0;
    let raw_exp = ((bits >> 52) & 0x7ff) as i64;
    let mant = (bits & ((1u64 << 52) - 1)) | (1u64 << 52);
    let e2 = (raw_exp - 1023 - 52) as u64;
    let mut p: u64 = 1 % m;
    let mut base: u64 = 2 % m;
    let mut exp = e2;
    while exp > 0 {
        if exp & 1 == 1 {
            p = (p * base) % m;
        }
        base = (base * base) % m;
        exp >>= 1;
    }
    let r = ((mant % m) * p) % m;
    let mut res = r as i128;
    if neg {
        res = (m as i128 - res) % m as i128;
    }
    Ok(res)
}

/// int(s) % m cua Python (chuoi so nguyen co the rat dai).
fn py_int_str_mod(s: &str, m: i128) -> Result<i128, Error> {
    let bad = || Error::new("ValueError", "invalid literal for int() with base 10");
    let ascii = decimal_space_to_ascii(s).ok_or_else(bad)?;
    let t = ascii.trim_matches(|c: char| c.is_ascii_whitespace());
    if t.is_empty() {
        return Err(bad());
    }
    let bytes = t.as_bytes();
    let mut i = 0usize;
    let mut neg = false;
    if bytes[0] == b'+' {
        i = 1;
    } else if bytes[0] == b'-' {
        neg = true;
        i = 1;
    }
    let body = &bytes[i..];
    if body.is_empty() {
        return Err(bad());
    }
    let mut val: i128 = 0;
    let mut prev_digit = false;
    let mut saw_digit = false;
    for (j, &c) in body.iter().enumerate() {
        if c == b'_' {
            if !prev_digit {
                return Err(bad());
            }
            let next_ok = body.get(j + 1).map_or(false, |d| d.is_ascii_digit());
            if !next_ok {
                return Err(bad());
            }
            prev_digit = false;
        } else if c.is_ascii_digit() {
            let d = (c - b'0') as i128;
            val = (val * 10 + d) % m;
            prev_digit = true;
            saw_digit = true;
        } else {
            return Err(bad());
        }
    }
    if !saw_digit {
        return Err(bad());
    }
    Ok(if neg { (-val).rem_euclid(m) } else { val.rem_euclid(m) })
}

/// int(v) % m cua Python (dung cho rotate).
fn py_int_mod(value: &Value, m: i128) -> Result<i128, Error> {
    if let Some(f) = marker_float(value) {
        return f64_int_mod(f, m as u64);
    }
    if marker_bytes_hex(value).is_some() {
        return Err(Error::new(
            "TypeError",
            "int() argument must be a string, a bytes-like object or a real number, not 'bytes'",
        ));
    }
    match value {
        Value::Bool(b) => Ok(if *b { 1 % m } else { 0 }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok((i as i128).rem_euclid(m))
            } else if let Some(u) = n.as_u64() {
                Ok((u as i128).rem_euclid(m))
            } else if let Some(f) = n.as_f64() {
                f64_int_mod(f, m as u64)
            } else {
                Err(Error::new("TypeError", "int() argument must be a string or a number"))
            }
        }
        Value::String(s) => py_int_str_mod(s, m),
        _ => Err(Error::new(
            "TypeError",
            "int() argument must be a string, a bytes-like object or a real number",
        )),
    }
}

fn int_value(x: i128) -> Value {
    if x >= i64::MIN as i128 && x <= i64::MAX as i128 {
        Value::Number(Number::from(x as i64))
    } else if x >= 0 && x <= u64::MAX as i128 {
        Value::Number(Number::from(x as u64))
    } else {
        match Number::from_f64(x as f64) {
            Some(n) => Value::Number(n),
            None => Value::Null,
        }
    }
}

/// int(float) thanh Value: so nguyen chinh xac neu vua i64/u64, nguoc lai xap xi f64
/// (file mau JSON doc so nguyen qua lon se thanh f64; tra f64 cho khop).
fn float_int_to_value(x: f64) -> Result<Value, Error> {
    if x.is_nan() {
        return Err(Error::new("ValueError", "cannot convert float NaN to integer"));
    }
    if x.is_infinite() {
        return Err(Error::new("OverflowError", "cannot convert float infinity to integer"));
    }
    let t = x.trunc();
    const I64_MIN_F: f64 = -9223372036854775808.0;
    const I64_MAX_EXCL_F: f64 = 9223372036854775808.0;
    const U64_MAX_EXCL_F: f64 = 18446744073709551616.0;
    if t >= I64_MIN_F && t < I64_MAX_EXCL_F {
        return Ok(Value::Number(Number::from(t as i64)));
    }
    if t >= 0.0 && t < U64_MAX_EXCL_F {
        return Ok(Value::Number(Number::from(t as u64)));
    }
    match Number::from_f64(t) {
        Some(n) => Ok(Value::Number(n)),
        None => Ok(Value::Null),
    }
}

/// int(v) thanh Value (dung cho x/y/w/h/z va rev).
fn py_int_value(v: &Value) -> Result<Value, Error> {
    if let Some(f) = marker_float(v) {
        return float_int_to_value(f);
    }
    if marker_bytes_hex(v).is_some() {
        return Err(Error::new(
            "TypeError",
            "int() argument must be a string, a bytes-like object or a real number, not 'bytes'",
        ));
    }
    match v {
        Value::Bool(b) => Ok(Value::Number(Number::from(if *b { 1 } else { 0 }))),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(Value::Number(Number::from(i)))
            } else if let Some(u) = n.as_u64() {
                Ok(Value::Number(Number::from(u)))
            } else if let Some(f) = n.as_f64() {
                float_int_to_value(f)
            } else {
                Err(Error::new("TypeError", "int() argument must be a string or a number"))
            }
        }
        Value::String(s) => {
            let iv = py_int_str(s)?;
            if iv >= i64::MIN as i128 && iv <= u64::MAX as i128 {
                if iv >= 0 {
                    Ok(Value::Number(Number::from(iv as u64)))
                } else {
                    Ok(Value::Number(Number::from(iv as i64)))
                }
            } else {
                match py_float_str(s) {
                    Some(f) if f.is_finite() => match Number::from_f64(f) {
                        Some(n) => Ok(Value::Number(n)),
                        None => Ok(int_value(iv)),
                    },
                    _ => Ok(int_value(iv)),
                }
            }
        }
        _ => Err(Error::new(
            "TypeError",
            "int() argument must be a string, a bytes-like object or a real number",
        )),
    }
}

fn clamp_i128(x: i128, lo: i128, hi: i128) -> i64 {
    x.clamp(lo, hi) as i64
}

fn clamp_i64(x: i128) -> i64 {
    clamp_i128(x, i64::MIN as i128, i64::MAX as i128)
}

fn color_value(c: [i64; 4]) -> Value {
    Value::Array(c.iter().map(|x| Value::Number(Number::from(*x))).collect())
}

// ---------------------------------------------------------------- mau sac --

fn named_color(low: &str) -> Option<[i64; 4]> {
    match low {
        "white" => Some([255, 255, 255, 255]),
        "black" => Some([0, 0, 0, 255]),
        "red" => Some([255, 0, 0, 255]),
        "green" => Some([0, 255, 0, 255]),
        "blue" => Some([0, 0, 255, 255]),
        "gray" | "grey" => Some([128, 128, 128, 255]),
        "transparent" => Some([0, 0, 0, 0]),
        _ => None,
    }
}

/// Doi #rgb/#rrggbb/#rrggbbaa, rgb(...) hoac ten mau -> RGBA.
pub fn parse_color(value: &Value, default: [i64; 4]) -> [i64; 4] {
    if let Some(arr) = value.as_array() {
        let mut nums: Vec<i128> = Vec::with_capacity(arr.len());
        for x in arr {
            match py_int(x) {
                Ok(v) => nums.push(v),
                Err(_) => return default,
            }
        }
        if nums.len() >= 4 {
            return [
                clamp_i128(nums[0], 0, 255),
                clamp_i128(nums[1], 0, 255),
                clamp_i128(nums[2], 0, 255),
                clamp_i128(nums[3], 0, 255),
            ];
        }
        if nums.len() == 3 {
            return [
                clamp_i64(nums[0]),
                clamp_i64(nums[1]),
                clamp_i64(nums[2]),
                255,
            ];
        }
        return default;
    }
    let owned = if py_truthy(value) {
        py_str_value(value)
    } else {
        String::new()
    };
    let s = py_strip(&owned);
    if s.is_empty() {
        return default;
    }
    let low = s.to_lowercase();
    if let Some(c) = named_color(&low) {
        return c;
    }
    if let Some(rest) = s.strip_prefix('#') {
        let chars: Vec<char> = rest.chars().collect();
        let h: Vec<char> = if chars.len() == 3 {
            chars.iter().flat_map(|c| [*c, *c]).collect()
        } else {
            chars
        };
        if h.len() == 6 || h.len() == 8 {
            let part = |a: usize, b: usize| -> String { h[a..b].iter().collect() };
            let r = py_int_base16(&part(0, 2));
            let g = py_int_base16(&part(2, 4));
            let b = py_int_base16(&part(4, 6));
            let a = if h.len() == 8 {
                py_int_base16(&part(6, 8))
            } else {
                Ok(255)
            };
            if let (Ok(r), Ok(g), Ok(b), Ok(a)) = (r, g, b, a) {
                return [clamp_i64(r), clamp_i64(g), clamp_i64(b), clamp_i64(a)];
            }
            return default;
        }
    }
    // rgva?\(([^)]+)\) tai dau chuoi (khong neo cuoi).
    let rgb_rest = if let Some(r) = low.strip_prefix("rgba(") {
        Some(r)
    } else {
        low.strip_prefix("rgb(")
    };
    if let Some(rest) = rgb_rest {
        if let Some(pos) = rest.find(')') {
            if pos > 0 {
                let group = &rest[..pos];
                let parts: Vec<&str> = group.split(',').map(py_strip).collect();
                if parts.len() >= 3 {
                    let mut rgb: [i128; 3] = [0, 0, 0];
                    let mut ok = true;
                    for k in 0..3 {
                        let v = match py_float_str(parts[k]) {
                            Some(f) => f64_trunc_to_i128(f),
                            None => Err(Error::new("ValueError", "could not convert string to float")),
                        };
                        match v {
                            Ok(n) => rgb[k] = n,
                            Err(_) => {
                                ok = false;
                                break;
                            }
                        }
                    }
                    if ok {
                        let mut a: i128 = 255;
                        let mut aok = true;
                        if parts.len() > 3 {
                            let p3 = parts[3].trim_end_matches('%');
                            match py_float_str(p3) {
                                Some(av) => {
                                    let val = if av <= 1.0 { av * 255.0 } else { av };
                                    match py_round_to_i128(val) {
                                        Ok(v) => a = v,
                                        Err(_) => aok = false,
                                    }
                                }
                                None => aok = false,
                            }
                        }
                        if aok {
                            return [
                                clamp_i128(rgb[0], 0, 255),
                                clamp_i128(rgb[1], 0, 255),
                                clamp_i128(rgb[2], 0, 255),
                                clamp_i128(a, 0, 255),
                            ];
                        }
                    }
                }
            }
        }
    }
    default
}

/// parse_color(value, parse_color(default_hex)) + ghi de alpha.
pub fn color_rgba(
    value: &Value,
    default_hex: &Value,
    alpha: Option<&Value>,
) -> Result<[i64; 4], Error> {
    let c = parse_color(value, parse_color(default_hex, [244, 247, 252, 255]));
    match alpha {
        None => Ok(c),
        Some(a) => {
            let ai = py_int(a)?;
            Ok([c[0], c[1], c[2], clamp_i128(ai, 0, 255)])
        }
    }
}

// ---------------------------------------------------------------- lang kinh --

const PRISM_STOPS: [[f64; 3]; 3] = [
    [255.0, 10.0, 43.0],
    [138.0, 43.0, 226.0],
    [0.0, 180.0, 255.0],
];

pub fn is_prism_str(value: &Value) -> bool {
    match value.as_str() {
        Some(s) => py_strip(s).to_lowercase() == "prism",
        None => false,
    }
}

fn dict_get<'a>(
    obj: &'a Map<String, Value>,
    key: &Value,
) -> Result<Option<&'a Value>, Error> {
    if is_unhashable(key) {
        return Err(Error::new("TypeError", "unhashable type"));
    }
    match key.as_str() {
        Some(s) => Ok(obj.get(s)),
        // JSON chi co khoa chuoi; khoa so/bool/None khong trung khoa chuoi nao.
        None => Ok(None),
    }
}

/// bool(props.get("prism")) or _is_prism_str(props.get(color_key)).
pub fn is_prism(props: &Value, color_key: &Value) -> Result<bool, Error> {
    let obj = as_dict(props)
        .ok_or_else(|| Error::new("AttributeError", "'object' object has no attribute 'get'"))?;
    let prism = obj.get("prism").unwrap_or(null_value());
    if py_truthy(prism) {
        return Ok(true);
    }
    let val = dict_get(obj, color_key)?;
    Ok(is_prism_str(val.unwrap_or(null_value())))
}

/// Mau cua gradient lang kinh ROG Astral tai vi tri t (0..1).
pub fn prism_color_at(t: &Value, alpha: Option<&Value>) -> Result<[i64; 4], Error> {
    let tf = py_float_of(t)?;
    // max(0.0, min(1.0, tf)) kieu Python; NaN -> 1.0.
    let m = if tf < 1.0 { tf } else { 1.0 };
    let t = if m > 0.0 { m } else { 0.0 };
    let (u, c0, c1) = if t <= 0.5 {
        (t * 2.0, PRISM_STOPS[0], PRISM_STOPS[1])
    } else {
        ((t - 0.5) * 2.0, PRISM_STOPS[1], PRISM_STOPS[2])
    };
    let ch = |i: usize| -> i64 { py_round(c0[i] + (c1[i] - c0[i]) * u) as i64 };
    let r = ch(0);
    let g = ch(1);
    let b = ch(2);
    let ai = match alpha {
        None => 255i128,
        Some(a) => py_int(a)?,
    };
    Ok([r, g, b, clamp_i128(ai, 0, 255)])
}

// ---------------------------------------------------------------- gia tri / don vi --

/// Lay so tu gia tri thuong / tuple (gia tri, don vi) / dict {value, unit}.
pub fn to_float(value: &Value) -> Option<f64> {
    let mut v = value;
    if is_marker(value) {
        if let Some(f) = marker_float(value) {
            return if f.is_finite() { Some(f) } else { None };
        }
        return None;
    }
    if let Some(o) = value.as_object() {
        v = o.get("value").unwrap_or(null_value());
    } else if let Some(a) = value.as_array() {
        if a.len() >= 2 && a[1].is_string() {
            v = &a[0];
        }
    }
    if let Some(f) = marker_float(v) {
        return if f.is_finite() { Some(f) } else { None };
    }
    if marker_bytes_hex(v).is_some() {
        return None;
    }
    match v {
        Value::Bool(_) | Value::Null => None,
        Value::Number(n) => {
            let f = n.as_f64()?;
            if f.is_finite() {
                Some(f)
            } else {
                None
            }
        }
        Value::String(s) => {
            let t = py_strip(s)
                .replace('%', "")
                .replace('\u{a0}', "")
                .replace(',', ".");
            match py_float_str(&t) {
                Some(f) if f.is_finite() => Some(f),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Don vi tu tuple (gia tri, don vi) hoac dict {unit}.
pub fn unit_from(value: &Value) -> String {
    if let Some(o) = as_dict(value) {
        let u = o.get("unit").unwrap_or(null_value());
        if py_truthy(u) {
            py_str_value(u)
        } else {
            String::new()
        }
    } else if let Some(a) = value.as_array() {
        if a.len() >= 2 && a[1].is_string() {
            a[1].as_str().unwrap_or("").to_string()
        } else {
            String::new()
        }
    } else {
        String::new()
    }
}

// -- source_meta ------------------------------------------------------------

fn source_base_static() -> &'static Value {
    static V: OnceLock<Value> = OnceLock::new();
    V.get_or_init(|| {
        serde_json::from_str(SOURCE_BASE_JSON).unwrap_or_else(|_| Value::Object(Map::new()))
    })
}

fn py_capitalize(s: &str) -> String {
    let mut it = s.chars();
    match it.next() {
        None => String::new(),
        Some(c) => {
            let mut out: String = c.to_uppercase().collect();
            out.push_str(&it.as_str().to_lowercase());
            out
        }
    }
}

/// Cong 1 vao chuoi chu so thap phan (khong gioi han kich thuoc int).
fn add_one_decimal(digits: &str) -> String {
    let trimmed = digits.trim_start_matches('0');
    let src: Vec<u8> = if trimmed.is_empty() {
        b"0".to_vec()
    } else {
        trimmed.bytes().collect()
    };
    let mut out: Vec<u8> = src.clone();
    let mut i = out.len();
    let mut carry = true;
    while i > 0 && carry {
        i -= 1;
        let d = out[i] - b'0';
        if d == 9 {
            out[i] = b'0';
        } else {
            out[i] = b'0' + d + 1;
            carry = false;
        }
    }
    if carry {
        out.insert(0, b'1');
    }
    String::from_utf8(out).unwrap_or_else(|_| "0".to_string())
}

fn all_ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// (nhan, don vi, nhom) cho mot key; ho tro key dong.
pub fn source_meta(key: &Value) -> Result<Value, Error> {
    let k = if py_truthy(key) {
        py_str_value(key)
    } else {
        String::new()
    };
    if let Some(hit) = source_base_static().get(&k) {
        if hit.is_array() {
            return Ok(hit.clone());
        }
    }
    // fan_(\d+)(_pwm)? - chi chu so ASCII (khac Python voi chu so Unicode).
    if let Some(rest) = k.strip_prefix("fan_") {
        let digits_len = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        let digits = &rest[..digits_len];
        let tail = &rest[digits_len..];
        if all_ascii_digits(digits) && (tail.is_empty() || tail == "_pwm") {
            let next = add_one_decimal(digits);
            let label = if tail == "_pwm" {
                format!("PWM Fan #{}", next)
            } else {
                format!("Fan #{}", next)
            };
            let unit = if tail == "_pwm" { "%" } else { "RPM" };
            return Ok(Value::Array(vec![
                Value::String(label),
                Value::String(unit.to_string()),
                Value::String("Quạt".to_string()),
            ]));
        }
    }
    // disk_(\d+)_temp
    if let Some(rest) = k.strip_prefix("disk_") {
        if let Some(digits) = rest.strip_suffix("_temp") {
            if all_ascii_digits(digits) {
                let next = add_one_decimal(digits);
                return Ok(Value::Array(vec![
                    Value::String(format!("SSD {}", next)),
                    Value::String("°C".to_string()),
                    Value::String("Ổ đĩa".to_string()),
                ]));
            }
        }
    }
    if let Some(rest) = k.strip_prefix("quota_") {
        let pool = rest.split('_').next().unwrap_or("");
        let name = match pool {
            "claude" => "Claude".to_string(),
            "chatgpt" => "GPT Plus".to_string(),
            "chatgptbiz" => "GPT Biz".to_string(),
            "gemini" => "Gemini".to_string(),
            "opencode" => "DeepSeek".to_string(),
            other => {
                let c = py_capitalize(other);
                if c.is_empty() {
                    "Quota".to_string()
                } else {
                    c
                }
            }
        };
        let suffix = rest[pool.len()..].trim_start_matches('_');
        let label = if suffix.is_empty() {
            name
        } else {
            format!("{} {}", name, suffix)
        };
        return Ok(Value::Array(vec![
            Value::String(label),
            Value::String("%".to_string()),
            Value::String("AI".to_string()),
        ]));
    }
    if k.starts_with("hwinfo_") {
        return Ok(Value::Array(vec![
            Value::String("HWiNFO".to_string()),
            Value::String(String::new()),
            Value::String("Nước".to_string()),
        ]));
    }
    let label = py_capitalize(&k.replace('_', " "));
    let label = if label.is_empty() { "Nguồn".to_string() } else { label };
    Ok(Value::Array(vec![
        Value::String(label),
        Value::String(String::new()),
        Value::String("Khác".to_string()),
    ]))
}

// ---------------------------------------------------------------- widget / bo cuc --

static WIDGET_TYPES_V: OnceLock<Value> = OnceLock::new();
static WIDGET_DEFAULTS_V: OnceLock<Value> = OnceLock::new();
static RAW_TEMPLATES_V: OnceLock<Value> = OnceLock::new();
static LAYOUT_TEMPLATES_V: OnceLock<Value> = OnceLock::new();
static REV3_QUOTA_UPGRADES_V: OnceLock<Value> = OnceLock::new();

fn widget_types_static() -> &'static Value {
    WIDGET_TYPES_V.get_or_init(|| {
        serde_json::from_str(WIDGET_TYPES_JSON).unwrap_or_else(|_| Value::Array(Vec::new()))
    })
}

fn widget_defaults_static() -> &'static Value {
    WIDGET_DEFAULTS_V.get_or_init(|| {
        let mut out = Map::new();
        if let Some(arr) = widget_types_static().as_array() {
            for w in arr {
                let mut props = Map::new();
                if let Some(pa) = w.get("props").and_then(|v| v.as_array()) {
                    for p in pa {
                        if let Some(k) = p.get("key").and_then(|v| v.as_str()) {
                            props.insert(
                                k.to_string(),
                                p.get("default").cloned().unwrap_or(Value::Null),
                            );
                        }
                    }
                }
                if let Some(t) = w.get("type").and_then(|v| v.as_str()) {
                    out.insert(t.to_string(), Value::Object(props));
                }
            }
        }
        Value::Object(out)
    })
}

fn widget_default_props(wtype: &str) -> Option<&'static Map<String, Value>> {
    widget_defaults_static().as_object()?.get(wtype)?.as_object()
}

fn widget_default_size(wtype: &str) -> Option<(i128, i128)> {
    let arr = widget_types_static().as_array()?;
    for w in arr {
        if w.get("type").and_then(|v| v.as_str()) == Some(wtype) {
            let ds = w.get("default_size")?.as_array()?;
            let dw = ds.first()?.as_i64()? as i128;
            let dh = ds.get(1)?.as_i64()? as i128;
            return Some((dw, dh));
        }
    }
    None
}

/// Danh sach kieu widget (ban sao sau).
pub fn widget_types() -> Value {
    widget_types_static().clone()
}

/// Chuan hoa nen cua bo cuc.
pub fn normalize_background(bg: &Value) -> Value {
    let o = as_dict(bg);
    let get = |name: &str| -> &Value {
        o.and_then(|m| m.get(name)).unwrap_or(null_value())
    };
    let tv = get("type");
    let btype_raw = if py_truthy(tv) {
        py_str_value(tv)
    } else {
        "color".to_string()
    };
    let mut btype = py_strip(&btype_raw).to_lowercase();
    if !BACKGROUND_TYPES.contains(&btype.as_str()) {
        btype = "color".to_string();
    }
    let fv = get("fit");
    let fit_raw = if py_truthy(fv) {
        py_str_value(fv)
    } else {
        "cover".to_string()
    };
    let mut fit = py_strip(&fit_raw).to_lowercase();
    if !FIT_VALUES.contains(&fit.as_str()) {
        fit = "cover".to_string();
    }
    let value = get("value");
    let value_v = if value.is_null() {
        Value::String(match btype.as_str() {
            "color" => "#05070c".to_string(),
            "video" => DEFAULT_VIDEO_NAME.to_string(),
            _ => String::new(),
        })
    } else {
        value.clone()
    };
    let mut value_s = py_str_value(&value_v);
    if btype == "color" && py_strip(&value_s).is_empty() {
        value_s = "#05070c".to_string();
    }
    if btype == "video" && py_strip(&value_s).is_empty() {
        value_s = DEFAULT_VIDEO_NAME.to_string();
    }
    let mut out = Map::new();
    out.insert("type".to_string(), Value::String(btype));
    out.insert("value".to_string(), Value::String(value_s));
    out.insert("fit".to_string(), Value::String(fit));
    Value::Object(out)
}

fn int_or_default(v: Option<&Value>, default: i128) -> Result<i128, Error> {
    match v {
        Some(x) => py_int(x),
        None => Ok(default),
    }
}

/// Chuan hoa mot widget; None neu khong hop le.
pub fn normalize_widget(w: &Value, fallback_id: &str) -> Result<Option<Value>, Error> {
    let o = match as_dict(w) {
        Some(o) => o,
        None => return Ok(None),
    };
    let type_v = o.get("type").unwrap_or(null_value());
    let wtype = if py_truthy(type_v) {
        py_str_value(type_v)
    } else {
        String::new()
    };
    let defaults = match widget_default_props(&wtype) {
        Some(d) => d,
        None => return Ok(None),
    };
    let (dw, dh) = match widget_default_size(&wtype) {
        Some(v) => v,
        None => return Ok(None),
    };
    let mut props = defaults.clone();
    if let Some(raw) = o.get("props") {
        if let Some(ro) = as_dict(raw) {
            for (k, v) in ro.iter() {
                props.insert(k.clone(), v.clone());
            }
        }
    }
    let inputs: [(Option<&Value>, i128); 5] = [
        (o.get("x"), 0),
        (o.get("y"), 0),
        (o.get("w"), dw),
        (o.get("h"), dh),
        (o.get("z"), 0),
    ];
    let mut ints = [0i128; 5];
    for (i, (val, def)) in inputs.into_iter().enumerate() {
        match int_or_default(val, def) {
            Ok(n) => ints[i] = n,
            Err(e) if e.kind == "TypeError" || e.kind == "ValueError" => return Ok(None),
            Err(e) => return Err(e),
        }
    }
    let (x, y, ww, hh, z) = (ints[0], ints[1], ints[2].max(1), ints[3].max(1), ints[4]);
    let out_x = match o.get("x") {
        Some(v) => py_int_value(v)?,
        None => int_value(0),
    };
    let out_y = match o.get("y") {
        Some(v) => py_int_value(v)?,
        None => int_value(0),
    };
    let out_z = match o.get("z") {
        Some(v) => py_int_value(v)?,
        None => int_value(0),
    };
    let out_w = if ints[2] < 1 {
        int_value(1)
    } else {
        match o.get("w") {
            Some(v) => py_int_value(v)?,
            None => int_value(dw),
        }
    };
    let out_h = if ints[3] < 1 {
        int_value(1)
    } else {
        match o.get("h") {
            Some(v) => py_int_value(v)?,
            None => int_value(dh),
        }
    };
    let id_v = o.get("id").unwrap_or(null_value());
    let id = if py_truthy(id_v) {
        py_str_value(id_v)
    } else {
        fallback_id.to_string()
    };
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(id));
    out.insert("type".to_string(), Value::String(wtype));
    let _ = (x, y, ww, hh, z);
    out.insert("x".to_string(), out_x);
    out.insert("y".to_string(), out_y);
    out.insert("w".to_string(), out_w);
    out.insert("h".to_string(), out_h);
    out.insert("z".to_string(), out_z);
    out.insert("props".to_string(), Value::Object(props));
    Ok(Some(Value::Object(out)))
}

/// Chuan hoa bo cuc: name, orient, background, widgets (+ template, rev, edited).
pub fn normalize_layout(layout_id: &Value, layout: &Value) -> Result<Value, Error> {
    let o = as_dict(layout);
    let get = |name: &str| -> &Value { o.and_then(|m| m.get(name)).unwrap_or(null_value()) };

    let orient_v = get("orient");
    let orient_raw = if py_truthy(orient_v) {
        py_str_value(orient_v)
    } else {
        "landscape".to_string()
    };
    let orient_norm = py_strip(&orient_raw).to_lowercase();
    let orient = if CANVAS_SIZES.contains(&orient_norm.as_str()) {
        orient_norm
    } else {
        "landscape".to_string()
    };

    let widgets_v = get("widgets");
    let widgets_iter: Vec<Value> = if py_truthy(widgets_v) {
        if let Some(a) = widgets_v.as_array() {
            a.clone()
        } else if let Some(s) = widgets_v.as_str() {
            s.chars().map(|c| Value::String(c.to_string())).collect()
        } else if let Some(vo) = as_dict(widgets_v) {
            vo.keys().map(|k| Value::String(k.clone())).collect()
        } else if marker_bytes_hex(widgets_v).is_some() {
            marker_bytes(widgets_v)
                .unwrap_or_default()
                .iter()
                .map(|b| Value::Number(Number::from(*b as u64)))
                .collect()
        } else {
            return Err(Error::new("TypeError", "object is not iterable"));
        }
    } else {
        Vec::new()
    };
    let mut widgets = Vec::new();
    for (i, w) in widgets_iter.iter().enumerate() {
        let fallback = format!("w{}", i + 1);
        if let Some(nw) = normalize_widget(w, &fallback)? {
            widgets.push(nw);
        }
    }

    let name_v = get("name");
    let name = if py_truthy(name_v) {
        py_str_value(name_v)
    } else if py_truthy(layout_id) {
        py_str_value(layout_id)
    } else {
        "Bố cục".to_string()
    };

    let template_v = get("template");
    let has_template = py_truthy(template_v);
    let template_s = if has_template {
        py_str_value(template_v)
    } else {
        String::new()
    };

    let rev_val = o.and_then(|m| m.get("rev"));
    let mut rev_out: Option<Value> = None;
    if let Some(rv) = rev_val {
        if !rv.is_null() {
            match py_int_value(rv) {
                Ok(v) => rev_out = Some(v),
                Err(e) if e.kind == "TypeError" || e.kind == "ValueError" => {}
                Err(e) => return Err(e),
            }
        }
    }
    let edited = py_truthy(get("edited"));

    let mut out = Map::new();
    out.insert("name".to_string(), Value::String(name));
    out.insert("orient".to_string(), Value::String(orient));
    out.insert(
        "background".to_string(),
        normalize_background(get("background")),
    );
    out.insert("widgets".to_string(), Value::Array(widgets));
    if has_template {
        out.insert("template".to_string(), Value::String(template_s));
    }
    if let Some(r) = rev_out {
        out.insert("rev".to_string(), r);
    }
    if edited {
        out.insert("edited".to_string(), Value::Bool(true));
    }
    Ok(Value::Object(out))
}

/// Bo cuc rong; name/orient giu nguyen kieu nhu Python.
pub fn blank_layout(name: &Value, orient: &Value) -> Value {
    let mut bg = Map::new();
    bg.insert("type".to_string(), Value::String("color".to_string()));
    bg.insert("value".to_string(), Value::String("#05070c".to_string()));
    bg.insert("fit".to_string(), Value::String("cover".to_string()));
    let mut out = Map::new();
    out.insert("name".to_string(), name.clone());
    out.insert("orient".to_string(), orient.clone());
    out.insert("background".to_string(), Value::Object(bg));
    out.insert("widgets".to_string(), Value::Array(Vec::new()));
    Value::Object(out)
}

// ---------------------------------------------------------------- mau co san --

fn raw_templates_static() -> &'static Value {
    RAW_TEMPLATES_V.get_or_init(|| {
        serde_json::from_str(RAW_TEMPLATES_JSON).unwrap_or_else(|_| Value::Object(Map::new()))
    })
}

fn layout_templates_static() -> &'static Value {
    LAYOUT_TEMPLATES_V.get_or_init(|| {
        let raw = raw_templates_static();
        let mut out = Map::new();
        if let Some(obj) = raw.as_object() {
            for (tid, r) in obj.iter() {
                let norm = normalize_layout(&Value::String(tid.clone()), r)
                    .unwrap_or_else(|_| r.clone());
                out.insert(tid.clone(), norm);
            }
        }
        Value::Object(out)
    })
}

fn layout_templates_value() -> Value {
    layout_templates_static().clone()
}

fn rev3_quota_upgrades_static() -> &'static Value {
    REV3_QUOTA_UPGRADES_V.get_or_init(|| {
        let raw: Value = serde_json::from_str(REV3_QUOTA_UPGRADES_JSON)
            .unwrap_or_else(|_| Value::Object(Map::new()));
        let mut out = Map::new();
        if let Some(obj) = raw.as_object() {
            for (tid, spec) in obj.iter() {
                let mut old_norm = Vec::new();
                if let Some(arr) = spec.get("old").and_then(|v| v.as_array()) {
                    for (i, w) in arr.iter().enumerate() {
                        if let Ok(Some(nw)) = normalize_widget(w, &format!("q{}", i + 1)) {
                            old_norm.push(nw);
                        }
                    }
                }
                let mut new_norm = Vec::new();
                if let Some(arr) = spec.get("new").and_then(|v| v.as_array()) {
                    for (i, w) in arr.iter().enumerate() {
                        if let Ok(Some(nw)) = normalize_widget(w, &format!("qn{}", i + 1)) {
                            new_norm.push(nw);
                        }
                    }
                }
                let mut m = Map::new();
                m.insert("old".to_string(), Value::Array(old_norm));
                m.insert("new".to_string(), Value::Array(new_norm));
                out.insert(tid.clone(), Value::Object(m));
            }
        }
        Value::Object(out)
    })
}

/// So sanh bang kieu Python cho gia tri JSON (bool != int; int == float khi gia tri bang nhau).
fn py_val_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => {
            if let (Some(xi), Some(yi)) = (x.as_i64(), y.as_i64()) {
                return xi == yi;
            }
            if let (Some(xu), Some(yu)) = (x.as_u64(), y.as_u64()) {
                return xu == yu;
            }
            match (x.as_f64(), y.as_f64()) {
                (Some(xf), Some(yf)) => xf == yf,
                _ => false,
            }
        }
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| py_val_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            if x.len() != y.len() {
                return false;
            }
            x.iter()
                .all(|(k, vx)| y.get(k).map_or(false, |vy| py_val_eq(vx, vy)))
        }
        _ => false,
    }
}

/// Neu nhom quota cua layout da sua con y nhu rev 3 thi thay bang khoi 5 nguon trong dung khung cu.
fn upgrade_edited_quota_widgets(tpl_id: &str, widgets: &[Value]) -> Vec<Value> {
    let spec = match rev3_quota_upgrades_static()
        .as_object()
        .and_then(|m| m.get(tpl_id))
    {
        Some(v) => v,
        None => return widgets.to_vec(),
    };
    let old_ws = match spec.get("old").and_then(|v| v.as_array()) {
        Some(a) if !a.is_empty() => a,
        _ => return widgets.to_vec(),
    };
    let new_ws = match spec.get("new").and_then(|v| v.as_array()) {
        Some(a) => a,
        None => return widgets.to_vec(),
    };

    let mut old_by_id: std::collections::HashMap<&str, &Value> = std::collections::HashMap::new();
    for w in old_ws.iter() {
        if let Some(id) = w.get("id").and_then(|v| v.as_str()) {
            old_by_id.insert(id, w);
        }
    }

    let mut found: Vec<(usize, &Value, &str)> = Vec::new();
    for (idx, w) in widgets.iter().enumerate() {
        let wid = w.get("id").and_then(|v| v.as_str()).unwrap_or("");
        if old_by_id.contains_key(wid) {
            found.push((idx, w, wid));
        } else {
            let src_v = w
                .get("props")
                .and_then(|p| p.as_object())
                .and_then(|p| p.get("source"))
                .unwrap_or(null_value());
            let src = if py_truthy(src_v) {
                py_str_value(src_v)
            } else {
                String::new()
            };
            if src.starts_with("quota_") {
                return widgets.to_vec();
            }
        }
    }
    if found.len() != old_ws.len() {
        return widgets.to_vec();
    }
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for &(_, w, wid) in found.iter() {
        if !seen.insert(wid) {
            return widgets.to_vec();
        }
        match old_by_id.get(wid) {
            Some(want) if py_val_eq(w, want) => {}
            _ => return widgets.to_vec(),
        }
    }
    if seen.len() != old_by_id.len() {
        return widgets.to_vec();
    }

    let first_idx = found[0].0;
    let mut out: Vec<Value> = Vec::with_capacity(widgets.len() - old_ws.len() + new_ws.len());
    let mut inserted = false;
    for (idx, w) in widgets.iter().enumerate() {
        if idx == first_idx {
            out.extend(new_ws.iter().cloned());
            inserted = true;
        }
        let wid = w.get("id").and_then(|v| v.as_str()).unwrap_or("");
        if old_by_id.contains_key(wid) {
            continue;
        }
        out.push(w.clone());
    }
    if !inserted {
        out.extend(new_ws.iter().cloned());
    }
    out
}

/// Ban sao 19 mau co san.
pub fn default_layouts() -> Value {
    layout_templates_value()
}

/// Danh sach mau: {id, name, orient, layout}.
pub fn templates() -> Value {
    let tpls = layout_templates_value();
    let mut out = Vec::new();
    if let Some(obj) = tpls.as_object() {
        for (tid, layout) in obj.iter() {
            let name = layout
                .get("name")
                .cloned()
                .unwrap_or_else(|| Value::String(tid.clone()));
            let orient = layout
                .get("orient")
                .cloned()
                .unwrap_or_else(|| Value::String("landscape".to_string()));
            let mut m = Map::new();
            m.insert("id".to_string(), Value::String(tid.clone()));
            m.insert("name".to_string(), name);
            m.insert("orient".to_string(), orient);
            m.insert("layout".to_string(), layout.clone());
            out.push(Value::Object(m));
        }
    }
    Value::Array(out)
}

// ---------------------------------------------------------------- id / uuid --

/// Lay uuid ke tiep tu danh sach hex da cho, chuan hoa nhu UUID(hex=h).hex.
fn next_uuid_hex(uuids: &[Value], idx: &mut usize) -> Result<String, Error> {
    if *idx >= uuids.len() {
        return Err(Error::new("StopIteration", ""));
    }
    let v = &uuids[*idx];
    *idx += 1;
    let s = match v.as_str() {
        Some(s) => s,
        None => {
            return Err(Error::new(
                "AttributeError",
                "'object' object has no attribute 'replace'",
            ))
        }
    };
    normalize_uuid_hex(s)
}

fn normalize_uuid_hex(s: &str) -> Result<String, Error> {
    let bad = || Error::new("ValueError", "badly formed hexadecimal UUID string");
    let mut h = s.replace("urn:", "").replace("uuid:", "");
    h = h
        .trim_matches(|c| c == '{' || c == '}')
        .replace('-', "");
    if h.chars().count() != 32 {
        return Err(bad());
    }
    // int(h, 16); co the co dau/khoang trang/0x/underscore nhu Python.
    let ascii = decimal_space_to_ascii(&h).ok_or_else(bad)?;
    let t = ascii.trim_matches(|c: char| c.is_ascii_whitespace());
    if t.is_empty() {
        return Err(bad());
    }
    let bytes = t.as_bytes();
    let mut i = 0usize;
    let mut neg = false;
    if bytes[0] == b'+' {
        i = 1;
    } else if bytes[0] == b'-' {
        neg = true;
        i = 1;
    }
    if i + 1 < bytes.len() && bytes[i] == b'0' && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X') {
        i += 2;
    }
    let body = &bytes[i..];
    if body.is_empty() {
        return Err(bad());
    }
    let mut val: u128 = 0;
    let mut prev_digit = false;
    let mut saw_digit = false;
    for (j, &c) in body.iter().enumerate() {
        if c == b'_' {
            if !prev_digit {
                return Err(bad());
            }
            let next_ok = body.get(j + 1).map_or(false, |d| d.is_ascii_hexdigit());
            if !next_ok {
                return Err(bad());
            }
            prev_digit = false;
        } else if let Some(d) = (c as char).to_digit(16) {
            val = val
                .checked_mul(16)
                .and_then(|x| x.checked_add(d as u128))
                .ok_or_else(|| Error::new("OverflowError", "int too large"))?;
            prev_digit = true;
            saw_digit = true;
        } else {
            return Err(bad());
        }
    }
    if !saw_digit {
        return Err(bad());
    }
    if neg && val != 0 {
        Ok(format!("-{:031x}", val))
    } else {
        Ok(format!("{:032x}", val))
    }
}

fn contains_str(layouts: &Value, s: &str) -> Result<bool, Error> {
    if let Some(m) = as_dict(layouts) {
        return Ok(m.contains_key(s));
    }
    match layouts {
        Value::Array(a) => Ok(a.iter().any(|x| x.as_str() == Some(s))),
        Value::String(t) => Ok(t.contains(s)),
        _ => Err(Error::new(
            "TypeError",
            "argument after 'in' must be a string, list, tuple or dict, not iterable",
        )),
    }
}

/// Sinh id moi "layout_<8 hex>", thu toi da 100 lan roi lay 32 hex.
/// `uuids` la danh sach hex mo phong uuid.uuid4().hex.
pub fn new_layout_id(layouts: &Value, uuids: &[Value]) -> Result<Value, Error> {
    let mut idx = 0usize;
    for _ in 0..100 {
        let full = next_uuid_hex(uuids, &mut idx)?;
        let short: String = full.chars().take(8).collect();
        let cand = format!("layout_{}", short);
        if !contains_str(layouts, &cand)? {
            return Ok(Value::String(cand));
        }
    }
    let full = next_uuid_hex(uuids, &mut idx)?;
    Ok(Value::String(format!("layout_{}", full)))
}

// ---------------------------------------------------------------- cau hinh --

fn turzx_snapshot(cfg: &Value) -> Result<Value, Error> {
    let o = cfg
        .as_object()
        .ok_or_else(|| Error::new("AttributeError", "'object' object has no attribute 'get'"))?;
    let v = o.get("turzx").unwrap_or(null_value());
    Ok(if py_truthy(v) {
        v.clone()
    } else {
        Value::Object(Map::new())
    })
}

fn cfg_turzx_mut(cfg: &mut Value) -> Option<&mut Map<String, Value>> {
    cfg.as_object_mut()?.get_mut("turzx")?.as_object_mut()
}

fn turzx_layouts_clone(cfg: &Value) -> Value {
    cfg.get("turzx")
        .and_then(|t| t.get("layouts"))
        .cloned()
        .unwrap_or(Value::Null)
}

fn error_response(msg: &str, turzx: Value) -> Value {
    let mut m = Map::new();
    m.insert("ok".to_string(), Value::Bool(false));
    m.insert("error".to_string(), Value::String(msg.to_string()));
    m.insert("turzx".to_string(), turzx);
    Value::Object(m)
}

fn success_response(id: Option<&str>, turzx: Value) -> Value {
    let mut m = Map::new();
    m.insert("ok".to_string(), Value::Bool(true));
    if let Some(id) = id {
        m.insert("id".to_string(), Value::String(id.to_string()));
    }
    m.insert("turzx".to_string(), turzx);
    Value::Object(m)
}

/// Dam bao cfg["turzx"] du truong hop le; tra ve chinh dict do.
pub fn fill_cfg(cfg: &mut Value) -> Result<Value, Error> {
    let cfg_obj = cfg
        .as_object_mut()
        .ok_or_else(|| Error::new("AttributeError", "'object' object has no attribute 'setdefault'"))?;
    if !cfg_obj.contains_key("turzx") {
        cfg_obj.insert("turzx".to_string(), Value::Object(Map::new()));
    }
    let need_reset = match cfg_obj.get("turzx") {
        Some(v) => as_dict(v).is_none(),
        None => true,
    };
    if need_reset {
        cfg_obj.insert("turzx".to_string(), Value::Object(Map::new()));
    }
    let t = cfg_obj
        .get_mut("turzx")
        .and_then(|v| v.as_object_mut())
        .ok_or_else(|| Error::new("AttributeError", "turzx khong phai dict"))?;

    // enabled
    let cur = t.get("enabled").cloned().unwrap_or(Value::Bool(true));
    t.insert("enabled".to_string(), Value::Bool(py_truthy(&cur)));

    // brightness
    let cur = t
        .get("brightness")
        .cloned()
        .unwrap_or_else(|| Value::Number(Number::from(80)));
    let brightness = match py_int(&cur) {
        Ok(v) => v.clamp(0, 100),
        Err(e) if e.kind == "TypeError" || e.kind == "ValueError" => 80,
        Err(e) => return Err(e),
    };
    t.insert("brightness".to_string(), int_value(brightness));

    // rotate
    let cur = t
        .get("rotate")
        .cloned()
        .unwrap_or_else(|| Value::Number(Number::from(0)));
    let rot = match py_int_mod(&cur, 360) {
        Ok(r) => {
            if ROTATE_VALUES.contains(&r) {
                r
            } else {
                0
            }
        }
        Err(e) if e.kind == "TypeError" || e.kind == "ValueError" => 0,
        Err(e) => return Err(e),
    };
    t.insert("rotate".to_string(), int_value(rot));

    // fps = clamp(1..FPS_MAX, int(round(float(fps))))
    let cur = t
        .get("fps")
        .cloned()
        .unwrap_or_else(|| Value::Number(Number::from(2)));
    let fps: i128 = match py_float_of(&cur) {
        Ok(f) => match py_round_to_i128(f) {
            Ok(v) => v.clamp(1, FPS_MAX),
            Err(e) if e.kind == "ValueError" => 2,
            Err(e) => return Err(e),
        },
        Err(e) if e.kind == "TypeError" || e.kind == "ValueError" => 2,
        Err(e) => return Err(e),
    };
    t.insert("fps".to_string(), int_value(fps));

    // quota_state
    let cur = t.get("quota_state").cloned().unwrap_or(Value::Null);
    let qs = if py_truthy(&cur) {
        py_str_value(&cur)
    } else {
        String::new()
    };
    t.insert("quota_state".to_string(), Value::String(qs));

    // layouts
    let layouts_v = t.get("layouts").cloned().unwrap_or(Value::Null);
    let layouts_val: Value = match as_dict(&layouts_v) {
        Some(m) if !m.is_empty() => {
            let tpls = layout_templates_value();
            let mut upgraded = Map::new();
            for (k, v) in m.iter() {
                let lid = k.clone();
                let mut norm = normalize_layout(&Value::String(lid.clone()), v)?;
                let saved_name = match as_dict(v).and_then(|vo| vo.get("name")) {
                    Some(nv) if py_truthy(nv) => py_str_value(nv),
                    _ => String::new(),
                };
                let edited = py_truthy(norm.get("edited").unwrap_or(null_value()));
                let tpl_v = norm.get("template").unwrap_or(null_value());
                let tpl_id = if py_truthy(tpl_v) {
                    py_str_value(tpl_v)
                } else {
                    String::new()
                };
                if !edited {
                    if !tpl_id.is_empty() {
                        if let Some(tpl) = as_dict(&tpls).and_then(|tm| tm.get(&tpl_id)) {
                            let rev_v = tpl.get("rev").cloned().unwrap_or(Value::Number(Number::from(1)));
                            let tpl_rev = py_int(&rev_v)?;
                            let cur_rev = norm.get("rev").cloned();
                            let upgrade = match cur_rev {
                                None => true,
                                Some(rv) => py_int(&rv)? < tpl_rev,
                            };
                            if upgrade {
                                norm = tpl.clone();
                                if !saved_name.is_empty() {
                                    if let Some(no) = norm.as_object_mut() {
                                        no.insert("name".to_string(), Value::String(saved_name));
                                    }
                                }
                            }
                        }
                    } else if !norm.as_object().map(|m| m.contains_key("rev")).unwrap_or(false)
                        && LEGACY_TEMPLATE_IDS.contains(&lid.as_str())
                    {
                        if let Some(tpl) = as_dict(&tpls).and_then(|tm| tm.get(&lid)) {
                            norm = tpl.clone();
                            if !saved_name.is_empty() {
                                if let Some(no) = norm.as_object_mut() {
                                    no.insert("name".to_string(), Value::String(saved_name));
                                }
                            }
                        }
                    }
                } else {
                    let eff_tpl_id = if !tpl_id.is_empty() {
                        tpl_id.as_str()
                    } else if as_dict(&tpls).map_or(false, |tm| tm.contains_key(&lid)) {
                        lid.as_str()
                    } else {
                        ""
                    };
                    if !eff_tpl_id.is_empty() {
                        if let Some(tpl) = as_dict(&tpls).and_then(|tm| tm.get(eff_tpl_id)) {
                            let rev_v = tpl.get("rev").cloned().unwrap_or(Value::Number(Number::from(1)));
                            let tpl_rev = py_int(&rev_v)?;
                            let cur_rev = norm.get("rev").cloned();
                            let upgrade = match cur_rev {
                                None => true,
                                Some(rv) => py_int(&rv)? < tpl_rev,
                            };
                            if upgrade {
                                let cur_ws = norm
                                    .get("widgets")
                                    .and_then(|w| w.as_array())
                                    .cloned()
                                    .unwrap_or_default();
                                let next_ws = upgrade_edited_quota_widgets(eff_tpl_id, &cur_ws);
                                if let Some(no) = norm.as_object_mut() {
                                    no.insert("widgets".to_string(), Value::Array(next_ws));
                                    no.insert("rev".to_string(), int_value(tpl_rev));
                                    no.insert("edited".to_string(), Value::Bool(true));
                                }
                            }
                        }
                    }
                }
                upgraded.insert(lid, norm);
            }
            Value::Object(upgraded)
        }
        _ => default_layouts(),
    };
    t.insert("layouts".to_string(), layouts_val);

    // active
    let cur = t.get("active").cloned().unwrap_or(Value::Null);
    let mut active = if py_truthy(&cur) {
        py_str_value(&cur)
    } else {
        String::new()
    };
    let layouts_now = t.get("layouts").and_then(|v| v.as_object());
    let contains = layouts_now.map(|m| m.contains_key(&active)).unwrap_or(false);
    if !contains {
        active = layouts_now
            .and_then(|m| m.keys().next().cloned())
            .unwrap_or_default();
    }
    t.insert("active".to_string(), Value::String(active));

    Ok(Value::Object(t.clone()))
}

// -- thao tac bo cuc (giong astryx_api.TurzxApi) ---------------------------

fn add_layout_inner(
    cfg: &mut Value,
    template_id: &Value,
    name: &Value,
    uuids: &[Value],
) -> Result<Value, Error> {
    fill_cfg(cfg)?;
    let mut layout: Value;
    if py_truthy(template_id) {
        let tid = py_str_value(template_id);
        let tpls = templates();
        let found = tpls
            .as_array()
            .and_then(|a| {
                a.iter()
                    .find(|x| x.get("id").and_then(|v| v.as_str()) == Some(tid.as_str()))
            })
            .cloned();
        match found {
            Some(tpl) => {
                layout = tpl.get("layout").cloned().unwrap_or(Value::Null);
            }
            None => {
                let snap = turzx_snapshot(cfg)?;
                return Ok(error_response("Mẫu không tồn tại.", snap));
            }
        }
    } else {
        let nm = if py_truthy(name) {
            name.clone()
        } else {
            Value::String("Bố cục mới".to_string())
        };
        layout = blank_layout(&nm, &Value::String("landscape".to_string()));
    }
    if py_truthy(name) {
        let s = py_str_value(name);
        if let Some(lo) = layout.as_object_mut() {
            lo.insert("name".to_string(), Value::String(s));
        }
    } else if py_truthy(template_id) {
        let lv = layout.get("name").cloned().unwrap_or(Value::Null);
        if py_truthy(&lv) {
            let s = py_str_value(&lv);
            if let Some(lo) = layout.as_object_mut() {
                lo.insert("name".to_string(), Value::String(s));
            }
        }
    }
    let layouts_val = turzx_layouts_clone(cfg);
    let lid = match new_layout_id(&layouts_val, uuids)? {
        Value::String(s) => s,
        other => py_str_value(&other),
    };
    let norm = normalize_layout(&Value::String(lid.clone()), &layout)?;
    {
        let tobj = cfg_turzx_mut(cfg)
            .ok_or_else(|| Error::new("AttributeError", "cfg['turzx'] khong phai dict"))?;
        let lobj = tobj
            .get_mut("layouts")
            .and_then(|v| v.as_object_mut())
            .ok_or_else(|| Error::new("KeyError", "layouts"))?;
        lobj.insert(lid.clone(), norm);
        if py_truthy(name) {
            let s = py_str_value(name);
            if let Some(nobj) = lobj.get_mut(&lid).and_then(|v| v.as_object_mut()) {
                nobj.insert("name".to_string(), Value::String(s));
            }
        }
        tobj.insert("active".to_string(), Value::String(lid.clone()));
    }
    let t = fill_cfg(cfg)?;
    Ok(success_response(Some(&lid), t))
}

fn delete_layout_inner(cfg: &mut Value, id: &Value) -> Result<Value, Error> {
    fill_cfg(cfg)?;
    let lid = py_str_value(id);
    let layouts_val = turzx_layouts_clone(cfg);
    let lb = as_dict(&layouts_val)
        .ok_or_else(|| Error::new("KeyError", "layouts khong phai dict"))?;
    if !lb.contains_key(&lid) {
        let snap = turzx_snapshot(cfg)?;
        return Ok(error_response("Bố cục không tồn tại.", snap));
    }
    if lb.len() <= 1 {
        let snap = turzx_snapshot(cfg)?;
        return Ok(error_response("Không thể xoá bố cục cuối cùng.", snap));
    }
    let active_eq = cfg
        .get("turzx")
        .and_then(|t| t.get("active"))
        .and_then(|v| v.as_str())
        == Some(lid.as_str());
    let first_after: String = {
        let tobj = cfg_turzx_mut(cfg)
            .ok_or_else(|| Error::new("AttributeError", "cfg['turzx'] khong phai dict"))?;
        let lobj = tobj
            .get_mut("layouts")
            .and_then(|v| v.as_object_mut())
            .ok_or_else(|| Error::new("KeyError", "layouts"))?;
        lobj.shift_remove(&lid);
        lobj.keys().next().cloned().unwrap_or_default()
    };
    if active_eq {
        if let Some(tobj) = cfg_turzx_mut(cfg) {
            tobj.insert("active".to_string(), Value::String(first_after));
        }
    }
    let t = fill_cfg(cfg)?;
    Ok(success_response(None, t))
}

fn duplicate_layout_inner(
    cfg: &mut Value,
    id: &Value,
    uuids: &[Value],
) -> Result<Value, Error> {
    fill_cfg(cfg)?;
    let lid = py_str_value(id);
    let layouts_val = turzx_layouts_clone(cfg);
    let src = match as_dict(&layouts_val).and_then(|m| m.get(&lid)).cloned() {
        Some(v) if !v.is_null() => v,
        _ => {
            let snap = turzx_snapshot(cfg)?;
            return Ok(error_response("Bố cục không tồn tại.", snap));
        }
    };
    let new_id = match new_layout_id(&layouts_val, uuids)? {
        Value::String(s) => s,
        other => py_str_value(&other),
    };
    if !src.is_object() {
        return Err(Error::new("AttributeError", "'object' object has no attribute 'get'"));
    }
    let mut dup = src.clone();
    let src_name_v = src.get("name").cloned().unwrap_or(Value::Null);
    let base = if py_truthy(&src_name_v) {
        py_str_value(&src_name_v)
    } else {
        lid.clone()
    };
    let new_name = format!("{} (bản sao)", base);
    if let Some(do_) = dup.as_object_mut() {
        do_.insert("name".to_string(), Value::String(new_name.clone()));
    }
    let norm = normalize_layout(&Value::String(new_id.clone()), &dup)?;
    {
        let tobj = cfg_turzx_mut(cfg)
            .ok_or_else(|| Error::new("AttributeError", "cfg['turzx'] khong phai dict"))?;
        let lobj = tobj
            .get_mut("layouts")
            .and_then(|v| v.as_object_mut())
            .ok_or_else(|| Error::new("KeyError", "layouts"))?;
        lobj.insert(new_id.clone(), norm);
        if let Some(nobj) = lobj.get_mut(&new_id).and_then(|v| v.as_object_mut()) {
            nobj.insert("name".to_string(), Value::String(new_name));
        }
        tobj.insert("active".to_string(), Value::String(new_id.clone()));
    }
    let t = fill_cfg(cfg)?;
    Ok(success_response(Some(&new_id), t))
}

fn save_patch_inner(cfg: &mut Value, patch: &Value) -> Result<Value, Error> {
    fill_cfg(cfg)?;
    if let Some(pobj) = as_dict(patch) {
        if let Some(lp) = pobj.get("layouts").and_then(|v| as_dict(v)).cloned() {
            for (lid_k, layout_v) in lp.iter() {
                if as_dict(layout_v).is_none() {
                    continue;
                }
                let lid = lid_k.clone();
                let prev = cfg
                    .get("turzx")
                    .and_then(|t| t.get("layouts"))
                    .and_then(|v| as_dict(v))
                    .and_then(|m| m.get(&lid))
                    .cloned();
                let mut norm = normalize_layout(&Value::String(lid.clone()), layout_v)?;
                if let Some(pv) = prev.as_ref().and_then(|v| as_dict(v)) {
                    let has_template = norm
                        .as_object()
                        .map(|m| m.contains_key("template"))
                        .unwrap_or(false);
                    if !has_template {
                        if let Some(tv) = pv.get("template") {
                            if py_truthy(tv) {
                                if let Some(no) = norm.as_object_mut() {
                                    no.insert("template".to_string(), tv.clone());
                                }
                            }
                        }
                    }
                    let has_rev = norm
                        .as_object()
                        .map(|m| m.contains_key("rev"))
                        .unwrap_or(false);
                    if !has_rev {
                        if let Some(rv) = pv.get("rev") {
                            if let Some(no) = norm.as_object_mut() {
                                no.insert("rev".to_string(), rv.clone());
                            }
                        }
                    }
                }
                if let Some(no) = norm.as_object_mut() {
                    no.insert("edited".to_string(), Value::Bool(true));
                }
                let tobj = cfg_turzx_mut(cfg)
                    .ok_or_else(|| Error::new("AttributeError", "cfg['turzx'] khong phai dict"))?;
                let lobj = tobj
                    .get_mut("layouts")
                    .and_then(|v| v.as_object_mut())
                    .ok_or_else(|| Error::new("KeyError", "layouts"))?;
                lobj.insert(lid, norm);
            }
        }
        for k in ["enabled", "brightness", "rotate", "fps", "active", "quota_state"] {
            if let Some(pv) = pobj.get(k).cloned() {
                let tobj = cfg_turzx_mut(cfg)
                    .ok_or_else(|| Error::new("AttributeError", "cfg['turzx'] khong phai dict"))?;
                tobj.insert(k.to_string(), pv);
            }
        }
    }
    let t = fill_cfg(cfg)?;
    Ok(success_response(None, t))
}

/// them bo cuc: {ok, id, turzx} hoac {ok, error, turzx}.
pub fn add_layout(
    cfg: &mut Value,
    template_id: &Value,
    name: &Value,
    uuids: &[Value],
) -> Result<Value, Error> {
    match add_layout_inner(cfg, template_id, name, uuids) {
        Ok(v) => Ok(v),
        Err(e) => {
            let snap = turzx_snapshot(cfg)?;
            Ok(error_response(&e.msg, snap))
        }
    }
}

/// xoa bo cuc.
pub fn delete_layout(cfg: &mut Value, id: &Value) -> Result<Value, Error> {
    match delete_layout_inner(cfg, id) {
        Ok(v) => Ok(v),
        Err(e) => {
            let snap = turzx_snapshot(cfg)?;
            Ok(error_response(&e.msg, snap))
        }
    }
}

/// nhan ban bo cuc.
pub fn duplicate_layout(
    cfg: &mut Value,
    id: &Value,
    uuids: &[Value],
) -> Result<Value, Error> {
    match duplicate_layout_inner(cfg, id, uuids) {
        Ok(v) => Ok(v),
        Err(e) => {
            let snap = turzx_snapshot(cfg)?;
            Ok(error_response(&e.msg, snap))
        }
    }
}

/// luu patch vao cfg (layouts + cac khoa cau hinh).
pub fn save_patch(cfg: &mut Value, patch: &Value) -> Result<Value, Error> {
    match save_patch_inner(cfg, patch) {
        Ok(v) => Ok(v),
        Err(e) => {
            let snap = turzx_snapshot(cfg)?;
            Ok(error_response(&e.msg, snap))
        }
    }
}

// ---------------------------------------------------------------- eval cho test parity --

fn arg<'a>(args: &'a [Value], i: usize) -> Result<&'a Value, Error> {
    args.get(i)
        .ok_or_else(|| Error::new("TypeError", format!("thieu tham so vi tri {i}")))
}

fn uuids_from(v: Option<&Value>) -> Vec<Value> {
    match v {
        Some(Value::Array(a)) => a.clone(),
        _ => Vec::new(),
    }
}

fn encode_float_result(f: f64) -> Value {
    if f == 0.0 && f.is_sign_negative() {
        let mut m = Map::new();
        m.insert("$f".to_string(), Value::String("-0.0".to_string()));
        Value::Object(m)
    } else {
        match Number::from_f64(f) {
            Some(n) => Value::Number(n),
            None => Value::Null,
        }
    }
}

/// Goi ham theo ten cho test parity. args cua ham sua tham so duoc cap nhat tai cho.
pub fn eval(name: &str, args: &mut [Value]) -> Result<Value, Error> {
    match name {
        "parse_color" => {
            let value = arg(args, 0)?.clone();
            let default = match args.get(1) {
                Some(Value::Array(a)) => {
                    let mut d = [244i64, 247, 252, 255];
                    for (i, x) in a.iter().take(4).enumerate() {
                        if let Ok(v) = py_int(x) {
                            d[i] = clamp_i64(v);
                        }
                    }
                    d
                }
                _ => [244, 247, 252, 255],
            };
            Ok(color_value(parse_color(&value, default)))
        }
        "color_rgba" => {
            let value = arg(args, 0)?.clone();
            let dh = args
                .get(1)
                .cloned()
                .unwrap_or_else(|| Value::String("#f4f7fc".to_string()));
            let alpha: Option<&Value> = match args.get(2) {
                Some(Value::Null) | None => None,
                Some(v) => Some(v),
            };
            Ok(color_value(color_rgba(&value, &dh, alpha)?))
        }
        "is_prism_str" => Ok(Value::Bool(is_prism_str(arg(args, 0)?))),
        "is_prism" => {
            let props = arg(args, 0)?.clone();
            let key = args
                .get(1)
                .cloned()
                .unwrap_or_else(|| Value::String("color".to_string()));
            Ok(Value::Bool(is_prism(&props, &key)?))
        }
        "prism_color_at" => {
            let t = arg(args, 0)?.clone();
            let alpha = args.get(1);
            Ok(color_value(prism_color_at(&t, alpha)?))
        }
        "to_float" => match to_float(arg(args, 0)?) {
            None => Ok(Value::Null),
            Some(f) => Ok(encode_float_result(f)),
        },
        "unit_from" => Ok(Value::String(unit_from(arg(args, 0)?))),
        "source_meta" => source_meta(arg(args, 0)?),
        "normalize_background" => Ok(normalize_background(arg(args, 0)?)),
        "normalize_widget" => {
            let w = arg(args, 0)?.clone();
            let fb_v = arg(args, 1)?;
            let fb = py_str_value(fb_v);
            match normalize_widget(&w, &fb)? {
                Some(v) => Ok(v),
                None => Ok(Value::Null),
            }
        }
        "normalize_layout" => {
            let lid = arg(args, 0)?.clone();
            let layout = arg(args, 1)?.clone();
            normalize_layout(&lid, &layout)
        }
        "blank_layout" => {
            let name = args
                .first()
                .cloned()
                .unwrap_or_else(|| Value::String("Bố cục mới".to_string()));
            let orient = args
                .get(1)
                .cloned()
                .unwrap_or_else(|| Value::String("landscape".to_string()));
            Ok(blank_layout(&name, &orient))
        }
        "fill_cfg" => {
            if args.is_empty() {
                return Err(Error::new("TypeError", "thieu tham so cfg"));
            }
            fill_cfg(&mut args[0])
        }
        "new_layout_id" => {
            let layouts = arg(args, 0)?.clone();
            let uuids = uuids_from(args.get(1));
            new_layout_id(&layouts, &uuids)
        }
        "add_layout" => {
            if args.len() < 2 {
                return Err(Error::new("TypeError", "thieu tham so"));
            }
            let template_id = args[1].clone();
            let name = args.get(2).cloned().unwrap_or(Value::Null);
            let uuids = uuids_from(args.get(3));
            add_layout(&mut args[0], &template_id, &name, &uuids)
        }
        "delete_layout" => {
            if args.len() < 2 {
                return Err(Error::new("TypeError", "thieu tham so"));
            }
            let id = args[1].clone();
            delete_layout(&mut args[0], &id)
        }
        "duplicate_layout" => {
            if args.len() < 2 {
                return Err(Error::new("TypeError", "thieu tham so"));
            }
            let id = args[1].clone();
            let uuids = uuids_from(args.get(2));
            duplicate_layout(&mut args[0], &id, &uuids)
        }
        "save_patch" => {
            if args.len() < 2 {
                return Err(Error::new("TypeError", "thieu tham so"));
            }
            let patch = args[1].clone();
            save_patch(&mut args[0], &patch)
        }
        "default_layouts" => Ok(default_layouts()),
        "templates" => Ok(templates()),
        "widget_types" => Ok(widget_types()),
        other => Err(Error::new(
            "AttributeError",
            format!("module 'turzx_cfg' has no attribute '{}'", other),
        )),
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn fnv(s: &str) -> (usize, u64) {
        let mut h: u64 = 0xcbf29ce484222325;
        for b in s.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        (s.len(), h)
    }

    /// Dau van tay cua du lieu chuan hoa, tinh tu ban Python.
    #[test]
    fn du_lieu_mac_dinh_giong_python() {
        let dl = serde_json::to_string(&default_layouts()).unwrap_or_default();
        assert_eq!(fnv(&dl), (382857, 0xc295853dc1b64f56));
        let tp = serde_json::to_string(&templates()).unwrap_or_default();
        assert_eq!(fnv(&tp), (384026, 0x6f7b1d7717184e58));
        let wt = serde_json::to_string(&widget_types()).unwrap_or_default();
        assert_eq!(fnv(&wt), (12179, 0xf28133a82cecb33b));
    }

    #[test]
    fn mau_va_so_dac_biet() {
        assert_eq!(parse_color(&Value::String("#abc".into()), [1, 2, 3, 4]), [170, 187, 204, 255]);
        assert_eq!(parse_color(&Value::String("rgba(1,2,3,0.5)".into()), [1, 2, 3, 4]), [1, 2, 3, 128]);
        let mut args = vec![Value::String("#fff".into())];
        assert!(eval("parse_color", &mut args).is_ok());
        let mut args = vec![serde_json::json!({"$f": "nan"})];
        assert!(eval("to_float", &mut args).is_ok());
        let mut args = vec![serde_json::json!({"value": 1})];
        assert_eq!(eval("to_float", &mut args).ok(), Some(Value::from(1.0)));
    }

    #[test]
    fn fill_cfg_va_id() {
        let mut cfg = serde_json::json!({"turzx": {"rotate": 1e308, "brightness": 1e308, "fps": 1e308}});
        let t = fill_cfg(&mut cfg);
        match t {
            Ok(v) => {
                assert_eq!(v["rotate"], serde_json::json!(0));
                assert_eq!(f64_int_mod(1e308, 360).ok(), Some(296));
                assert_eq!(f64_int_mod(-1e308, 360).ok(), Some(64));
                assert_eq!(v["brightness"], serde_json::json!(100));
                assert_eq!(v["fps"], serde_json::json!(10));
                assert!(v["active"].is_string());
            }
            Err(e) => panic!("fill_cfg loi {}", e.kind),
        }
        let uuids = vec![
            Value::String("aaaaaaaa-1111-2222-3333-444444444444".into()),
            Value::String("BBBBBBBB-1111-2222-3333-444444444444".into()),
        ];
        let id = new_layout_id(&serde_json::json!({"layout_aaaaaaaa": {}}), &uuids);
        assert_eq!(id.ok(), Some(Value::String("layout_bbbbbbbb".into())));
    }

    #[test]
    fn tat_ca_mau_trong_khung_khong_de_du_5_nguon() {
        let req10: [&str; 10] = [
            "quota_claude_5h", "quota_claude_tuan",
            "quota_chatgpt_5h", "quota_chatgpt_tuan",
            "quota_chatgptbiz_5h", "quota_chatgptbiz_tuan",
            "quota_gemini_5h", "quota_gemini_tuan",
            "quota_opencode_5h", "quota_opencode_tuan",
        ];
        let req5w: [&str; 5] = [
            "quota_claude_tuan", "quota_chatgpt_tuan", "quota_chatgptbiz_tuan",
            "quota_gemini_tuan", "quota_opencode_tuan",
        ];
        let both_ids = [
            "goc", "tongquan", "game", "doc",
            "rog", "rog_strix", "rog_strix_doc",
            "rog_glacial", "rog_glacial_doc",
            "rog_astral", "rog_astral_doc",
            "cyberpunk", "ai_quota", "doc_tongquan2",
        ];
        let weekly_ids = ["toigian", "doc_toigian"];

        for tpl in templates().as_array().unwrap() {
            let tid = tpl["id"].as_str().unwrap();
            let lay = &tpl["layout"];
            let (cw, ch) = if lay["orient"] == "portrait" { (720i64, 1280i64) } else { (1280, 720) };
            let ws = lay["widgets"].as_array().unwrap();
            let mut srcs: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for w in ws {
                let x = w["x"].as_i64().unwrap();
                let y = w["y"].as_i64().unwrap();
                let ww = w["w"].as_i64().unwrap();
                let hh = w["h"].as_i64().unwrap();
                assert!(x >= 0 && y >= 0 && x + ww <= cw && y + hh <= ch, "{tid}.{}", w["id"]);
                if let Some(s) = w["props"].get("source").and_then(|v| v.as_str()) {
                    srcs.insert(s);
                }
                for f in ["text", "label"] {
                    if let Some(txt) = w["props"].get(f).and_then(|v| v.as_str()) {
                        assert!(!txt.to_lowercase().contains("opencode"), "{tid}.{} {txt}", w["id"]);
                    }
                }
            }
            let nr: Vec<&Value> = ws.iter().filter(|w| w["type"] != "rect").collect();
            for i in 0..nr.len() {
                for j in (i + 1)..nr.len() {
                    let (a, b) = (nr[i], nr[j]);
                    if a["z"] != b["z"] && !tid.starts_with("rog") {
                        continue;
                    }
                    let ox = a["x"].as_i64().unwrap() < b["x"].as_i64().unwrap() + b["w"].as_i64().unwrap()
                        && b["x"].as_i64().unwrap() < a["x"].as_i64().unwrap() + a["w"].as_i64().unwrap();
                    let oy = a["y"].as_i64().unwrap() < b["y"].as_i64().unwrap() + b["h"].as_i64().unwrap()
                        && b["y"].as_i64().unwrap() < a["y"].as_i64().unwrap() + a["h"].as_i64().unwrap();
                    assert!(!(ox && oy), "{tid}: {} chong {}", a["id"], b["id"]);
                }
            }
            if both_ids.contains(&tid) {
                for k in req10 {
                    assert!(srcs.contains(k), "{tid} thieu {k}");
                }
            }
            if tid == "ai_quota" {
                assert!(srcs.contains("quota_opencode_thang"));
            }
            if weekly_ids.contains(&tid) {
                for k in req5w {
                    assert!(srcs.contains(k), "{tid} thieu {k}");
                }
            }
        }
        assert_eq!(source_meta(&Value::String("quota_opencode_5h".into())).unwrap()[0], "DeepSeek 5h");
        assert_eq!(source_meta(&Value::String("quota_chatgpt_5h".into())).unwrap()[0], "GPT Plus 5h");
        assert_eq!(source_meta(&Value::String("quota_chatgptbiz_tuan".into())).unwrap()[0], "GPT Biz tuần");
    }

    #[test]
    fn nang_cap_rev4_chua_sua_da_sua_va_chay_hai_lan() {
        let up = rev3_quota_upgrades_static();
        let old_astral = up["rog_astral"]["old"].as_array().unwrap().clone();
        let mut mod_goc = up["goc"]["old"].as_array().unwrap().clone();
        mod_goc[3]["x"] = serde_json::json!(mod_goc[3]["x"].as_i64().unwrap() + 4);
        let custom_w = normalize_widget(
            &serde_json::json!({"id": "my_clk", "type": "clock", "x": 100, "y": 100, "w": 200, "h": 60, "z": 3, "props": {"format": "%H:%M"}}),
            "c1",
        )
        .unwrap()
        .unwrap();

        let mut ws_intact = vec![custom_w.clone()];
        ws_intact.extend(old_astral.iter().cloned());
        let mut ws_mod = vec![custom_w.clone()];
        ws_mod.extend(mod_goc.iter().cloned());

        let mut cfg = serde_json::json!({
            "turzx": {
                "active": "my_strix",
                "layouts": {
                    "my_strix": {
                        "name": "Strix của tôi",
                        "orient": "landscape",
                        "template": "rog_strix",
                        "rev": 3,
                        "background": {"type": "color", "value": "#000000"},
                        "widgets": []
                    },
                    "my_astral": {
                        "name": "Astral riêng",
                        "orient": "landscape",
                        "template": "rog_astral",
                        "rev": 3,
                        "edited": true,
                        "background": {"type": "image", "value": "bg/rog_astral_l.png", "fit": "contain"},
                        "widgets": ws_intact
                    },
                    "my_goc": {
                        "name": "Gốc sửa quota",
                        "orient": "landscape",
                        "template": "goc",
                        "rev": 3,
                        "edited": true,
                        "background": {"type": "video", "value": "bg_rog.h264", "fit": "cover"},
                        "widgets": ws_mod
                    }
                }
            }
        });
        let t = fill_cfg(&mut cfg).unwrap();
        // 1) Chua sua: nang cap, giu ten va khoa
        assert_eq!(t["layouts"]["my_strix"]["name"], "Strix của tôi");
        assert_eq!(t["layouts"]["my_strix"]["rev"], 4);
        assert!(t["layouts"]["my_strix"].get("edited").is_none());
        // 2) Da sua khac, quota con y rev 3 -> chi thay quota trong dung khung cu
        let la = &t["layouts"]["my_astral"];
        assert_eq!(la["rev"], 4);
        assert_eq!(la["edited"], true);
        assert_eq!(la["background"]["fit"], "contain");
        assert_eq!(la["widgets"][0], custom_w);
        let a_srcs: std::collections::HashSet<&str> = la["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|w| w["props"].get("source").and_then(|v| v.as_str()))
            .collect();
        assert!(a_srcs.contains("quota_chatgpt_5h"));
        assert!(a_srcs.contains("quota_chatgptbiz_tuan"));
        let bx0 = old_astral.iter().map(|w| w["x"].as_i64().unwrap()).min().unwrap();
        let by0 = old_astral.iter().map(|w| w["y"].as_i64().unwrap()).min().unwrap();
        let bx1 = old_astral.iter().map(|w| w["x"].as_i64().unwrap() + w["w"].as_i64().unwrap()).max().unwrap();
        let by1 = old_astral.iter().map(|w| w["y"].as_i64().unwrap() + w["h"].as_i64().unwrap()).max().unwrap();
        for w in &la["widgets"].as_array().unwrap()[1..] {
            assert!(w["x"].as_i64().unwrap() >= bx0);
            assert!(w["y"].as_i64().unwrap() >= by0);
            assert!(w["x"].as_i64().unwrap() + w["w"].as_i64().unwrap() <= bx1);
            assert!(w["y"].as_i64().unwrap() + w["h"].as_i64().unwrap() <= by1);
        }
        // 3) Da sua quota -> giu nguyen ca nhom, rev=4, edited=true
        let lg = &t["layouts"]["my_goc"];
        assert_eq!(lg["rev"], 4);
        assert_eq!(lg["edited"], true);
        assert_eq!(lg["widgets"].as_array().unwrap().len(), ws_mod.len());
        assert_eq!(lg["widgets"][4]["x"], mod_goc[3]["x"]);
        // 4) Chay lan 2 khong doi gi them
        let snap = cfg.clone();
        fill_cfg(&mut cfg).unwrap();
        assert_eq!(cfg, snap);

        // 5) Layout cu co edited:true nhung khong co truong template, khoa trung ten mau (goc, doc)
        let old_goc = up["goc"]["old"].as_array().unwrap().clone();
        let mut mod_doc = up["doc"]["old"].as_array().unwrap().clone();
        mod_doc[1]["x"] = serde_json::json!(mod_doc[1]["x"].as_i64().unwrap() + 6);
        let mut ws_goc_intact = vec![custom_w.clone()];
        ws_goc_intact.extend(old_goc.iter().cloned());
        let mut ws_doc_mod = vec![custom_w.clone()];
        ws_doc_mod.extend(mod_doc.iter().cloned());

        let mut cfg_legacy = serde_json::json!({
            "turzx": {
                "active": "goc",
                "layouts": {
                    "goc": {
                        "name": "Gốc cũ không template",
                        "orient": "landscape",
                        "edited": true,
                        "background": {"type": "video", "value": "bg_rog.h264", "fit": "cover"},
                        "widgets": ws_goc_intact
                    },
                    "doc": {
                        "name": "Dọc cũ sửa quota",
                        "orient": "portrait",
                        "edited": true,
                        "background": {"type": "color", "value": "#05070c", "fit": "cover"},
                        "widgets": ws_doc_mod
                    }
                }
            }
        });
        let tl = fill_cfg(&mut cfg_legacy).unwrap();
        let lg_ok = &tl["layouts"]["goc"];
        assert_eq!(lg_ok["rev"], 4);
        assert_eq!(lg_ok["edited"], true);
        assert_eq!(lg_ok["widgets"][0], custom_w);
        let g_srcs: std::collections::HashSet<&str> = lg_ok["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|w| w["props"].get("source").and_then(|v| v.as_str()))
            .collect();
        assert!(g_srcs.contains("quota_chatgpt_5h"));
        assert!(g_srcs.contains("quota_chatgptbiz_tuan"));

        let ld_keep = &tl["layouts"]["doc"];
        assert_eq!(ld_keep["rev"], 4);
        assert_eq!(ld_keep["edited"], true);
        assert_eq!(ld_keep["widgets"].as_array().unwrap().len(), ws_doc_mod.len());
        assert_eq!(ld_keep["widgets"][2]["x"], mod_doc[1]["x"]);
        let d_srcs: std::collections::HashSet<&str> = ld_keep["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|w| w["props"].get("source").and_then(|v| v.as_str()))
            .collect();
        assert!(!d_srcs.contains("quota_chatgpt_5h"));

        let snap_legacy = cfg_legacy.clone();
        fill_cfg(&mut cfg_legacy).unwrap();
        assert_eq!(cfg_legacy, snap_legacy);

        // 6) Cac theme ROG dung font ChakraPetch cho nhan va so quota
        for tpl in templates().as_array().unwrap() {
            let tid = tpl["id"].as_str().unwrap();
            if !tid.starts_with("rog") {
                continue;
            }
            for w in tpl["layout"]["widgets"].as_array().unwrap() {
                let wid = w["id"].as_str().unwrap_or("");
                let src = w["props"].get("source").and_then(|v| v.as_str()).unwrap_or("");
                if wid.starts_with("q_") || src.starts_with("quota_") {
                    if matches!(w["type"].as_str(), Some("text") | Some("value")) {
                        let font = w["props"].get("font").and_then(|v| v.as_str()).unwrap_or("");
                        assert!(font.starts_with("ChakraPetch"), "{tid}.{wid} dung font {font}");
                    }
                }
            }
        }
    }

    #[test]
    fn nang_cap_layout_that_rev3_tu_fixture() {
        use std::collections::HashSet;

        let fx: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/turzx_layouts_rev3.json"
        )))
        .unwrap();
        let orig_layouts = fx["turzx"]["layouts"].as_object().unwrap().clone();
        assert_eq!(orig_layouts.len(), 5);
        let edited_ids: HashSet<&str> = orig_layouts
            .iter()
            .filter(|(_, v)| v["edited"].as_bool().unwrap_or(false))
            .map(|(k, _)| k.as_str())
            .collect();
        assert_eq!(edited_ids, HashSet::from(["layout_f8e11dca", "layout_b65a9cb4"]));
        let up = rev3_quota_upgrades_static();
        let pools_order = [
            "quota_claude", "quota_chatgpt", "quota_chatgptbiz", "quota_gemini", "quota_opencode",
        ];
        let mut cfg = fx.clone();
        let t = fill_cfg(&mut cfg).unwrap();
        for (lid, orig_raw) in orig_layouts.iter() {
            let orig = normalize_layout(&Value::String(lid.clone()), orig_raw).unwrap();
            let lay = &t["layouts"][lid];
            assert_eq!(lay["name"], orig["name"], "{lid}");
            assert_eq!(lay["rev"], 4, "{lid}");
            assert_eq!(
                lay["edited"].as_bool().unwrap_or(false),
                orig_raw["edited"].as_bool().unwrap_or(false),
                "{lid}"
            );
            let tid = orig_raw["template"].as_str().unwrap();
            let spec = &up[tid];
            let old_ids: HashSet<&str> = spec["old"]
                .as_array()
                .unwrap()
                .iter()
                .map(|w| w["id"].as_str().unwrap())
                .collect();
            let new_ids: HashSet<&str> = spec["new"]
                .as_array()
                .unwrap()
                .iter()
                .map(|w| w["id"].as_str().unwrap())
                .collect();
            if edited_ids.contains(lid.as_str()) {
                let kept: Vec<Value> = orig["widgets"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|w| !old_ids.contains(w["id"].as_str().unwrap()))
                    .cloned()
                    .collect();
                let out: Vec<Value> = lay["widgets"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|w| !new_ids.contains(w["id"].as_str().unwrap()))
                    .cloned()
                    .collect();
                assert!(!kept.is_empty(), "{lid}");
                assert_eq!(out, kept, "{lid}");
            }
            let mut pools: Vec<String> = Vec::new();
            let mut qsrcs: HashSet<String> = HashSet::new();
            for w in lay["widgets"].as_array().unwrap() {
                if let Some(src) = w["props"].get("source").and_then(|v| v.as_str()) {
                    if src.starts_with("quota_") {
                        qsrcs.insert(src.to_string());
                        let pool = src.rsplit_once('_').map(|(p, _)| p).unwrap_or(src);
                        if !pools.iter().any(|p| p == pool) {
                            pools.push(pool.to_string());
                        }
                    }
                }
            }
            let want: Vec<String> = pools_order.iter().map(|s| s.to_string()).collect();
            assert_eq!(pools, want, "{lid}");
            for pool in pools_order {
                assert!(qsrcs.contains(&format!("{pool}_5h")), "{lid} thieu {pool}_5h");
                assert!(qsrcs.contains(&format!("{pool}_tuan")), "{lid} thieu {pool}_tuan");
            }
        }
        let snap = cfg.clone();
        fill_cfg(&mut cfg).unwrap();
        assert_eq!(cfg, snap);
    }
}
