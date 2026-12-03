use crate::{db_to_lin, lin_to_db};

/// Noise Gate with hysteresis + attack/release smoothing.
#[derive(Debug, Clone)]
pub struct NoiseGate {
    sample_rate: f32,
    threshold_db: f32,
    attack_coeff: f32,
    release_coeff: f32,
    env: f32,
    gain: f32,
    open: bool,
}

impl NoiseGate {
    pub fn new(sample_rate: f32) -> Self {
        let mut g = Self {
            sample_rate: sample_rate.max(8000.0),
            threshold_db: -42.0,
            attack_coeff: 0.01,
            release_coeff: 0.001,
            env: 0.0,
            gain: 0.0,
            open: false,
        };
        g.configure(-42.0, 5.0, 120.0);
        g
    }

    pub fn configure(&mut self, threshold_db: f32, attack_ms: f32, release_ms: f32) {
        self.threshold_db = threshold_db;
        self.attack_coeff = (-1.0 / (attack_ms.max(0.5) * 0.001 * self.sample_rate)).exp();
        self.release_coeff = (-1.0 / (release_ms.max(5.0) * 0.001 * self.sample_rate)).exp();
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let abs_x = x.abs();
        self.env = 0.995 * self.env + 0.005 * abs_x;
        let level_db = lin_to_db(self.env);

        let close_db = self.threshold_db - 4.0; // 4 dB hysteresis
        if self.open {
            if level_db < close_db {
                self.open = false;
            }
        } else if level_db > self.threshold_db {
            self.open = true;
        }

        let target = if self.open { 1.0 } else { 0.0 };
        let coeff = if target > self.gain {
            self.attack_coeff
        } else {
            self.release_coeff
        };
        self.gain = coeff * self.gain + (1.0 - coeff) * target;
        x * self.gain
    }
}

/// Feed-forward RMS/Peak Compressor for voice leveling.
#[derive(Debug, Clone)]
pub struct Compressor {
    threshold_db: f32,
    ratio: f32,
    makeup_lin: f32,
    attack_coeff: f32,
    release_coeff: f32,
    env_db: f32,
}

impl Compressor {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8000.0);
        Self {
            threshold_db: -18.0,
            ratio: 3.0,
            makeup_lin: db_to_lin(3.0),
            attack_coeff: (-1.0 / (0.008 * sr)).exp(),
            release_coeff: (-1.0 / (0.120 * sr)).exp(),
            env_db: -90.0,
        }
    }

    pub fn configure(&mut self, threshold_db: f32, ratio: f32, makeup_db: f32) {
        self.threshold_db = threshold_db;
        self.ratio = ratio.clamp(1.0, 20.0);
        self.makeup_lin = db_to_lin(makeup_db);
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let input_db = lin_to_db(x.abs());
        let coeff = if input_db > self.env_db {
            self.attack_coeff
        } else {
            self.release_coeff
        };
        self.env_db = coeff * self.env_db + (1.0 - coeff) * input_db;

        let over_db = (self.env_db - self.threshold_db).max(0.0);
        let gain_reduction_db = over_db * (1.0 - 1.0 / self.ratio);
        x * db_to_lin(-gain_reduction_db) * self.makeup_lin
    }
}

/// Soft-clipping brickwall limiter to prevent digital clipping (> -0.3 dBFS).
#[inline]
pub fn soft_limit(x: f32) -> f32 {
    const CEIL: f32 = 0.966; // ~ -0.3 dBFS
    if x.abs() <= 0.85 {
        x
    } else {
        CEIL * (x / CEIL).tanh()
    }
}
