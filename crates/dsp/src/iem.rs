use crate::biquad::Biquad;
use crate::db_to_lin;
use crate::dynamics::soft_limit;
use shared::{IemConfig, MAX_EQ_BANDS};

/// Real-time IEM (Peace-style) processor. Zero allocations in `process_interleaved`.
pub struct IemProcessor {
    sample_rate: f64,
    enabled: bool,
    preamp_lin: f32,
    gain_l: f32,
    gain_r: f32,
    limiter_enabled: bool,
    band_count: usize,
    // Up to 2 channels (stereo) x MAX_EQ_BANDS
    filters_l: [Biquad; MAX_EQ_BANDS],
    filters_r: [Biquad; MAX_EQ_BANDS],
}

impl IemProcessor {
    pub fn new(sample_rate: f64) -> Self {
        Self {
            sample_rate: sample_rate.max(8000.0),
            enabled: true,
            preamp_lin: 1.0,
            gain_l: 1.0,
            gain_r: 1.0,
            limiter_enabled: true,
            band_count: 0,
            filters_l: [Biquad::identity(); MAX_EQ_BANDS],
            filters_r: [Biquad::identity(); MAX_EQ_BANDS],
        }
    }

    pub fn update_config(&mut self, cfg: &IemConfig) {
        self.enabled = cfg.enabled;
        self.preamp_lin = db_to_lin(cfg.preamp_db);
        self.limiter_enabled = cfg.limiter_enabled;

        let bal = cfg.balance.clamp(-1.0, 1.0);
        self.gain_l = if bal > 0.0 { 1.0 - bal } else { 1.0 };
        self.gain_r = if bal < 0.0 { 1.0 + bal } else { 1.0 };

        self.band_count = cfg.bands.len().min(MAX_EQ_BANDS);
        for (i, band) in cfg.bands.iter().take(MAX_EQ_BANDS).enumerate() {
            self.filters_l[i].update_from_band(band, self.sample_rate);
            self.filters_r[i].update_from_band(band, self.sample_rate);
        }
    }

    /// Processes interleaved float32 samples in-place (zero allocations).
    pub fn process_interleaved(&mut self, samples: &mut [f32], channels: usize) {
        if !self.enabled || channels == 0 {
            return;
        }

        if channels == 2 {
            for frame in samples.chunks_exact_mut(2) {
                let mut l = frame[0] * self.preamp_lin * self.gain_l;
                let mut r = frame[1] * self.preamp_lin * self.gain_r;
                for i in 0..self.band_count {
                    l = self.filters_l[i].process(l);
                    r = self.filters_r[i].process(r);
                }
                if self.limiter_enabled {
                    l = soft_limit(l);
                    r = soft_limit(r);
                }
                frame[0] = l;
                frame[1] = r;
            }
        } else {
            for frame in samples.chunks_exact_mut(channels) {
                let mut s = frame[0] * self.preamp_lin;
                for i in 0..self.band_count {
                    s = self.filters_l[i].process(s);
                }
                if self.limiter_enabled {
                    s = soft_limit(s);
                }
                for ch in frame.iter_mut() {
                    *ch = s;
                }
            }
        }
    }

    /// Combined magnitude response (dB) at `freq_hz` for plotting in GUI.
    pub fn response_db(&self, freq_hz: f64, preamp_db: f32) -> f64 {
        let mut total = preamp_db as f64;
        for i in 0..self.band_count {
            total += self.filters_l[i].magnitude_db(freq_hz, self.sample_rate);
        }
        total
    }
}
