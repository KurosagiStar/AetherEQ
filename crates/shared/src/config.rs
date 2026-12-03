use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

pub const MAX_EQ_BANDS: usize = 32;
pub const MAX_MIC_EQ_BANDS: usize = 32;

/// COM CLSIDs for our APO (Render = Output/IEMs, Capture = Microphone/Sonar)
pub const APO_CLSID_STR: &str = "{7E4B2A91-3C8F-4D5A-9B12-6F0E8A4C1D23}";
pub const APO_MIC_CLSID_STR: &str = "{7E4B2A91-3C8F-4D5A-9B12-6F0E8A4C1D24}";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterType {
    Peaking,
    LowShelf,
    HighShelf,
    LowPass,
    HighPass,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EqBand {
    pub enabled: bool,
    pub filter_type: FilterType,
    pub freq_hz: f32,
    pub gain_db: f32,
    pub q: f32,
}

impl Default for EqBand {
    fn default() -> Self {
        Self {
            enabled: false,
            filter_type: FilterType::Peaking,
            freq_hz: 1000.0,
            gain_db: 0.0,
            q: 1.41,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IemConfig {
    pub enabled: bool,
    pub preamp_db: f32,
    pub balance: f32, // -1.0 (L) .. 0.0 (C) .. +1.0 (R)
    pub limiter_enabled: bool,
    pub bands: Vec<EqBand>,
}

impl Default for IemConfig {
    fn default() -> Self {
        let freqs = [
            20.0, 40.0, 80.0, 125.0, 200.0, 315.0, 500.0, 800.0,
            1250.0, 2000.0, 3150.0, 5000.0, 8000.0, 10000.0, 12500.0, 16000.0,
        ];
        let bands = freqs
            .iter()
            .map(|&f| EqBand {
                enabled: true,
                filter_type: FilterType::Peaking,
                freq_hz: f,
                gain_db: 0.0,
                q: 1.41,
            })
            .collect();
        Self {
            enabled: true,
            preamp_db: 0.0,
            balance: 0.0,
            limiter_enabled: true,
            bands,
        }
    }
}

fn default_vad_threshold() -> f32 {
    0.45
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MicConfig {
    pub enabled: bool,
    pub high_pass_enabled: bool,
    pub high_pass_hz: f32,
    pub ai_noise_suppression: bool,
    pub ai_strength: f32, // 0.0 .. 1.0
    #[serde(default)]
    pub ai_dual_pass: bool,
    #[serde(default)]
    pub vad_gate_enabled: bool,
    #[serde(default = "default_vad_threshold")]
    pub vad_threshold: f32,
    pub gate_enabled: bool,
    pub gate_threshold_db: f32,
    pub gate_attack_ms: f32,
    pub gate_release_ms: f32,
    pub compressor_enabled: bool,
    pub comp_threshold_db: f32,
    pub comp_ratio: f32,
    pub comp_makeup_db: f32,
    pub limiter_enabled: bool,
    pub bands: Vec<EqBand>,
}

impl Default for MicConfig {
    fn default() -> Self {
        let freqs = [
            20.0, 40.0, 80.0, 125.0, 200.0, 315.0, 500.0, 800.0,
            1250.0, 2000.0, 3150.0, 5000.0, 8000.0, 10000.0, 12500.0, 16000.0,
        ];
        let bands = freqs
            .iter()
            .map(|&f| EqBand {
                enabled: true,
                filter_type: FilterType::Peaking,
                freq_hz: f,
                gain_db: 0.0,
                q: 1.41,
            })
            .collect();
        Self {
            enabled: true,
            high_pass_enabled: true,
            high_pass_hz: 80.0,
            ai_noise_suppression: true,
            ai_strength: 1.0,
            ai_dual_pass: false,
            vad_gate_enabled: true,
            vad_threshold: 0.45,
            gate_enabled: true,
            gate_threshold_db: -42.0,
            gate_attack_ms: 5.0,
            gate_release_ms: 120.0,
            compressor_enabled: true,
            comp_threshold_db: -18.0,
            comp_ratio: 3.0,
            comp_makeup_db: 3.0,
            limiter_enabled: true,
            bands,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct AppConfig {
    pub iem: IemConfig,
    pub mic: MicConfig,
    #[serde(default)]
    pub selected_output: String,
    #[serde(default)]
    pub selected_mic: String,
    #[serde(default)]
    pub active_preset: String,
    #[serde(default)]
    pub active_mic_preset: String,
}

impl AppConfig {
    /// Portable data directory next to `AetherEQ.exe` (`<exe_dir>\data`),
    /// falling back to `%ProgramData%\NewAPO` when called from `audiodg.exe`.
    pub fn portable_data_dir() -> PathBuf {
        if let Ok(exe) = std::env::current_exe() {
            let is_audiodg = exe
                .file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("audiodg.exe"))
                .unwrap_or(false);
            if !is_audiodg {
                if let Some(dir) = exe.parent() {
                    return dir.join("data");
                }
            }
        }
        Self::system_data_dir()
    }

    /// System-wide mirror readable by `audiodg.exe` (LOCAL SERVICE).
    pub fn system_data_dir() -> PathBuf {
        let base = std::env::var("ProgramData")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from(r"C:\ProgramData"));
        base.join("NewAPO")
    }

    pub fn config_path() -> PathBuf {
        Self::portable_data_dir().join("config.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(data) = fs::read_to_string(&path) {
            if let Ok(cfg) = serde_json::from_str::<AppConfig>(&data) {
                return cfg;
            }
        }
        // Fallback to ProgramData mirror (for audiodg.exe or first-run migration)
        let sys_path = Self::system_data_dir().join("config.json");
        if let Ok(data) = fs::read_to_string(&sys_path) {
            if let Ok(cfg) = serde_json::from_str::<AppConfig>(&data) {
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;

        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, &json)?;

        // Mirror to %ProgramData%\NewAPO\config.json so audiodg.exe always has read access
        let sys_dir = Self::system_data_dir();
        if sys_dir != path.parent().unwrap_or(&sys_dir) {
            let _ = fs::create_dir_all(&sys_dir);
            let _ = fs::write(sys_dir.join("config.json"), &json);
        }
        Ok(())
    }

    pub fn presets_dir() -> PathBuf {
        Self::portable_data_dir().join("presets")
    }

    pub fn list_presets() -> Vec<String> {
        let dir = Self::presets_dir();
        let mut names = Vec::new();
        if let Ok(entries) = fs::read_dir(dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.extension().and_then(|s| s.to_str()) == Some("json") {
                    if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                        names.push(stem.to_string());
                    }
                }
            }
        }
        names.sort_by_key(|s| s.to_lowercase());
        names
    }

    pub fn save_preset(name: &str, iem: &IemConfig) -> std::io::Result<()> {
        let clean: String = name
            .trim()
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-' || *c == '_')
            .collect();
        if clean.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Nombre de preset vacío",
            ));
        }
        let dir = Self::presets_dir();
        fs::create_dir_all(&dir)?;
        let json = serde_json::to_string_pretty(iem)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        fs::write(dir.join(format!("{clean}.json")), json)
    }

    pub fn load_preset(name: &str) -> std::io::Result<IemConfig> {
        let path = Self::presets_dir().join(format!("{name}.json"));
        let data = fs::read_to_string(path)?;
        serde_json::from_str(&data)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }

    pub fn delete_preset(name: &str) -> std::io::Result<()> {
        let path = Self::presets_dir().join(format!("{name}.json"));
        fs::remove_file(path)
    }

    pub fn mic_presets_dir() -> PathBuf {
        Self::portable_data_dir().join("mic_presets")
    }

    pub fn list_mic_presets() -> Vec<String> {
        let dir = Self::mic_presets_dir();
        let mut names = Vec::new();
        if let Ok(entries) = fs::read_dir(dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.extension().and_then(|s| s.to_str()) == Some("json") {
                    if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                        names.push(stem.to_string());
                    }
                }
            }
        }
        names.sort_by_key(|s| s.to_lowercase());
        names
    }

    pub fn save_mic_preset(name: &str, mic: &MicConfig) -> std::io::Result<()> {
        let clean: String = name
            .trim()
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-' || *c == '_')
            .collect();
        if clean.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Nombre de preset vacío",
            ));
        }
        let dir = Self::mic_presets_dir();
        fs::create_dir_all(&dir)?;
        let json = serde_json::to_string_pretty(mic)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        fs::write(dir.join(format!("{clean}.json")), json)
    }

    pub fn load_mic_preset(name: &str) -> std::io::Result<MicConfig> {
        let path = Self::mic_presets_dir().join(format!("{name}.json"));
        let data = fs::read_to_string(path)?;
        serde_json::from_str(&data)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }

    pub fn delete_mic_preset(name: &str) -> std::io::Result<()> {
        let path = Self::mic_presets_dir().join(format!("{name}.json"));
        fs::remove_file(path)
    }
}
