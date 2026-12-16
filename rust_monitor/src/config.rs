use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// Color palette matching the original GitHub-dark HUD design tokens (COLORREF: 0x00BBGGRR).
pub const COLOR_BG: u32 = 0x0017110D;      // #0d1117
pub const COLOR_SETTINGS_BG: u32 = 0x00221B16; // #161b22
pub const COLOR_BORDER: u32 = 0x003D3630;  // #30363d
pub const COLOR_SEP: u32 = 0x00584F48;     // #484f58
pub const COLOR_DIM: u32 = 0x009E948B;     // #8b949e
pub const COLOR_NET: u32 = 0x00FFA658;     // #58a6ff
pub const COLOR_CHG: u32 = 0x0050B93F;     // #3fb950
pub const COLOR_TEMP_WARM: u32 = 0x0041B3E3; // #e3b341
pub const COLOR_TEMP_HOT: u32 = 0x004951F8;  // #f85149
pub const COLOR_WHITE: u32 = 0x00FFFFFF;

pub fn temp_color(celsius: f32) -> u32 {
    if celsius < 60.0 {
        COLOR_CHG
    } else if celsius < 80.0 {
        COLOR_TEMP_WARM
    } else {
        COLOR_TEMP_HOT
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WidgetConfig {
    pub x: i32,
    pub y: i32,
    pub font_size: i32,
    pub opacity: f32,
}

impl Default for WidgetConfig {
    fn default() -> Self {
        Self {
            x: 100,
            y: 40,
            font_size: 12,
            opacity: 0.92,
        }
    }
}

impl WidgetConfig {
    pub fn config_path() -> PathBuf {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                return dir.join("widget_config.json");
            }
        }
        PathBuf::from("widget_config.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(content) = fs::read_to_string(&path) {
            if let Ok(mut cfg) = serde_json::from_str::<WidgetConfig>(&content) {
                cfg.font_size = cfg.font_size.clamp(8, 20);
                cfg.opacity = cfg.opacity.clamp(0.2, 1.0);
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let path = Self::config_path();
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }
}
