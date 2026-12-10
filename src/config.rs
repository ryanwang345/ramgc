use crate::ui::i18n::Lang;
use crate::ui::theme::ThemeKind;
use std::path::PathBuf;

/// Persistent user configuration stored at `~/.config/vitals/config.toml` (zero extra crates).
#[derive(Debug, Clone, PartialEq)]
pub struct AppConfig {
    pub theme: ThemeKind,
    pub lang: Lang,
    pub interval_ms: u64,
    pub compact: bool,
    pub alert_ram_gb: Option<f64>,
    pub alert_temp_c: Option<f32>,
    pub protected_names: Vec<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: ThemeKind::Glass,
            lang: Lang::Zh,
            interval_ms: 1000,
            compact: false,
            alert_ram_gb: None,
            alert_temp_c: None,
            protected_names: Vec::new(),
        }
    }
}

impl AppConfig {
    pub fn config_path() -> Option<PathBuf> {
        let home = std::env::var("HOME").ok()?;
        Some(PathBuf::from(home).join(".config/vitals/config.toml"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        Self::parse_toml(&raw)
    }

    pub fn save(&self) -> Result<PathBuf, String> {
        let Some(path) = Self::config_path() else {
            return Err("HOME environment variable is not set".to_string());
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create config dir: {}", e))?;
        }
        std::fs::write(&path, self.to_toml_string())
            .map_err(|e| format!("Failed to write {}: {}", path.display(), e))?;
        Ok(path)
    }

    pub fn to_toml_string(&self) -> String {
        let theme_s = match self.theme {
            ThemeKind::Glass => "glass",
            ThemeKind::MacDark => "dark",
            ThemeKind::TokyoNight => "tokyo",
            ThemeKind::Nord => "nord",
        };
        let lang_s = match self.lang {
            Lang::Zh => "zh",
            Lang::En => "en",
        };
        let mut out = String::new();
        out.push_str("# vitals configuration (~/.config/vitals/config.toml)\n");
        out.push_str(&format!("theme = \"{}\"\n", theme_s));
        out.push_str(&format!("lang = \"{}\"\n", lang_s));
        out.push_str(&format!("interval_ms = {}\n", self.interval_ms));
        out.push_str(&format!("compact = {}\n", self.compact));
        if let Some(gb) = self.alert_ram_gb {
            out.push_str(&format!("alert_ram_gb = {:.1}\n", gb));
        } else {
            out.push_str("# alert_ram_gb = 20.0\n");
        }
        if let Some(c) = self.alert_temp_c {
            out.push_str(&format!("alert_temp_c = {:.1}\n", c));
        } else {
            out.push_str("# alert_temp_c = 85.0\n");
        }
        if self.protected_names.is_empty() {
            out.push_str("protected_names = []\n");
        } else {
            let items: Vec<String> = self
                .protected_names
                .iter()
                .map(|s| format!("\"{}\"", s.replace('"', "")))
                .collect();
            out.push_str(&format!("protected_names = [{}]\n", items.join(", ")));
        }
        out
    }

    pub fn parse_toml(raw: &str) -> Self {
        let mut cfg = Self::default();
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') {
                continue;
            }
            // Strip trailing inline comments outside quotes
            let clean = strip_inline_comment(trimmed);
            let Some((k, v)) = clean.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim();
            match key {
                "theme" => {
                    let s = unquote(val).to_ascii_lowercase();
                    cfg.theme = match s.as_str() {
                        "dark" | "macdark" | "macos" => ThemeKind::MacDark,
                        "tokyo" | "tokyonight" => ThemeKind::TokyoNight,
                        "nord" => ThemeKind::Nord,
                        _ => ThemeKind::Glass,
                    };
                }
                "lang" => {
                    let s = unquote(val).to_ascii_lowercase();
                    cfg.lang = match s.as_str() {
                        "en" | "english" => Lang::En,
                        _ => Lang::Zh,
                    };
                }
                "interval_ms" => {
                    if let Ok(ms) = val.parse::<u64>() {
                        cfg.interval_ms = ms.clamp(250, 60_000);
                    }
                }
                "compact" => {
                    cfg.compact = matches!(val, "true" | "1");
                }
                "alert_ram_gb" => {
                    if let Ok(gb) = val.parse::<f64>() {
                        if gb > 0.0 && gb < 4096.0 {
                            cfg.alert_ram_gb = Some(gb);
                        }
                    }
                }
                "alert_temp_c" => {
                    if let Ok(c) = val.parse::<f32>() {
                        if c > 20.0 && c < 130.0 {
                            cfg.alert_temp_c = Some(c);
                        }
                    }
                }
                "protected_names" => {
                    if let Some(inner) = val.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                        cfg.protected_names = inner
                            .split(',')
                            .map(|item| unquote(item.trim()).to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                    }
                }
                _ => {}
            }
        }
        cfg
    }
}

fn strip_inline_comment(s: &str) -> &str {
    let mut in_quotes = false;
    for (idx, ch) in s.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return &s[..idx],
            _ => {}
        }
    }
    s
}

fn unquote(s: &str) -> &str {
    s.trim()
        .strip_prefix('"')
        .and_then(|x| x.strip_suffix('"'))
        .or_else(|| s.trim().strip_prefix('\'').and_then(|x| x.strip_suffix('\'')))
        .unwrap_or(s.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_preserves_all_fields() {
        let orig = AppConfig {
            theme: ThemeKind::TokyoNight,
            lang: Lang::En,
            interval_ms: 500,
            compact: true,
            alert_ram_gb: Some(18.5),
            alert_temp_c: Some(82.0),
            protected_names: vec!["postgres".to_string(), "redis-server".to_string()],
        };
        let toml = orig.to_toml_string();
        let parsed = AppConfig::parse_toml(&toml);
        assert_eq!(parsed, orig);
    }
}
