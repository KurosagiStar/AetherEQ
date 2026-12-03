use crate::config::{EqBand, FilterType, IemConfig, MAX_EQ_BANDS};

/// Parses Equalizer APO / AutoEQ `.txt` OR Peace `.peace` preset files.
pub fn parse_autoeq_txt(input: &str) -> IemConfig {
    if input.contains("[Frequencies]") || input.contains("[Gains]") {
        return parse_peace_ini(input);
    }

    let mut cfg = IemConfig {
        enabled: true,
        preamp_db: 0.0,
        balance: 0.0,
        limiter_enabled: true,
        bands: Vec::new(),
    };

    for raw_line in input.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        if let Some(rest) = line.strip_prefix("Preamp:") {
            let val_str = rest.trim().trim_end_matches("dB").trim();
            if let Ok(db) = val_str.parse::<f32>() {
                cfg.preamp_db = db.clamp(-30.0, 20.0);
            }
            continue;
        }

        if line.starts_with("Filter") && cfg.bands.len() < MAX_EQ_BANDS {
            if let Some(band) = parse_filter_line(line) {
                cfg.bands.push(band);
            }
        }
    }

    cfg
}

fn parse_filter_line(line: &str) -> Option<EqBand> {
    let after_colon = line.split_once(':')?.1.trim();
    let tokens: Vec<&str> = after_colon.split_whitespace().collect();
    if tokens.len() < 4 {
        return None;
    }

    let enabled = tokens[0].eq_ignore_ascii_case("ON");
    let filter_type = match tokens[1].to_ascii_uppercase().as_str() {
        "PK" | "PEQ" => FilterType::Peaking,
        "LS" | "LSC" => FilterType::LowShelf,
        "HS" | "HSC" => FilterType::HighShelf,
        "LP" | "LPQ" => FilterType::LowPass,
        "HP" | "HPQ" => FilterType::HighPass,
        _ => return None,
    };

    let mut freq_hz = 1000.0f32;
    let mut gain_db = 0.0f32;
    let mut q = 1.41f32;

    let mut i = 2;
    while i + 1 < tokens.len() {
        match tokens[i].to_ascii_uppercase().as_str() {
            "FC" => {
                if let Ok(v) = tokens[i + 1].parse::<f32>() {
                    freq_hz = v.clamp(10.0, 24000.0);
                }
                i += 2;
            }
            "GAIN" => {
                if let Ok(v) = tokens[i + 1].parse::<f32>() {
                    gain_db = v.clamp(-30.0, 30.0);
                }
                i += 2;
            }
            "Q" => {
                if let Ok(v) = tokens[i + 1].parse::<f32>() {
                    q = v.clamp(0.1, 20.0);
                }
                i += 2;
            }
            _ => i += 1,
        }
    }

    Some(EqBand {
        enabled,
        filter_type,
        freq_hz,
        gain_db,
        q,
    })
}

/// Parses Peace `.peace` INI preset files (`C:\Program Files\EqualizerAPO\config\*.peace`).
fn parse_peace_ini(input: &str) -> IemConfig {
    let mut cfg = IemConfig {
        enabled: true,
        preamp_db: 0.0,
        balance: 0.0,
        limiter_enabled: true,
        bands: Vec::new(),
    };

    let mut freqs = [0.0_f32; MAX_EQ_BANDS];
    let mut gains = [0.0_f32; MAX_EQ_BANDS];
    let mut qs = [1.41_f32; MAX_EQ_BANDS];
    let mut max_idx = 0usize;
    let mut section = String::new();

    for raw in input.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            section = line.to_ascii_lowercase();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim();
        if k.eq_ignore_ascii_case("PreAmp") && (section == "[general]" || section == "[preamplifying]" || section.is_empty()) {
            if let Ok(db) = v.parse::<f32>() {
                cfg.preamp_db = db.clamp(-30.0, 30.0);
            }
        } else if section == "[frequencies]" {
            if let Some(n) = k.strip_prefix("Frequency").and_then(|s| s.parse::<usize>().ok()) {
                if n >= 1 && n <= MAX_EQ_BANDS {
                    if let Ok(f) = v.parse::<f32>() {
                        freqs[n - 1] = f.clamp(10.0, 24000.0);
                        max_idx = max_idx.max(n);
                    }
                }
            }
        } else if section == "[gains]" {
            if let Some(n) = k.strip_prefix("Gain").and_then(|s| s.parse::<usize>().ok()) {
                if n >= 1 && n <= MAX_EQ_BANDS {
                    if let Ok(g) = v.parse::<f32>() {
                        gains[n - 1] = g.clamp(-30.0, 30.0);
                        max_idx = max_idx.max(n);
                    }
                }
            }
        } else if section == "[qualities]" {
            if let Some(n) = k.strip_prefix("Quality").and_then(|s| s.parse::<usize>().ok()) {
                if n >= 1 && n <= MAX_EQ_BANDS {
                    if let Ok(q) = v.parse::<f32>() {
                        qs[n - 1] = q.clamp(0.1, 20.0);
                    }
                }
            }
        }
    }

    for i in 0..max_idx {
        if freqs[i] > 0.0 {
            cfg.bands.push(EqBand {
                enabled: true,
                filter_type: FilterType::Peaking,
                freq_hz: freqs[i],
                gain_db: gains[i],
                q: qs[i],
            });
        }
    }
    cfg
}

/// Exports `IemConfig` to standard AutoEQ / Equalizer APO `.txt` format.
pub fn export_autoeq_txt(cfg: &IemConfig) -> String {
    let mut out = format!("Preamp: {:.1} dB\n", cfg.preamp_db);
    for (i, b) in cfg.bands.iter().enumerate() {
        let state = if b.enabled { "ON" } else { "OFF" };
        let ft = match b.filter_type {
            FilterType::Peaking => "PK",
            FilterType::LowShelf => "LSC",
            FilterType::HighShelf => "HSC",
            FilterType::LowPass => "LPQ",
            FilterType::HighPass => "HPQ",
        };
        out.push_str(&format!(
            "Filter {}: {} {} Fc {:.0} Hz Gain {:.1} dB Q {:.2}\n",
            i + 1,
            state,
            ft,
            b.freq_hz,
            b.gain_db,
            b.q
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_autoeq() {
        let sample = "\
Preamp: -6.4 dB
Filter 1: ON LSC Fc 105 Hz Gain 4.2 dB Q 0.71
Filter 2: ON PK Fc 2500 Hz Gain -3.1 dB Q 2.40
Filter 3: OFF HSC Fc 10000 Hz Gain 1.5 dB Q 0.71
";
        let cfg = parse_autoeq_txt(sample);
        assert!((cfg.preamp_db - (-6.4)).abs() < 1e-4);
        assert_eq!(cfg.bands.len(), 3);
        assert_eq!(cfg.bands[0].filter_type, FilterType::LowShelf);
        assert_eq!(cfg.bands[1].filter_type, FilterType::Peaking);
        assert!(!cfg.bands[2].enabled);
    }
}
