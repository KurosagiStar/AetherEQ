pub mod biquad;
pub mod dynamics;
pub mod iem;
#[cfg(feature = "mic")]
pub mod mic;

pub use iem::IemProcessor;
#[cfg(feature = "mic")]
pub use mic::MicProcessor;

#[inline]
pub fn db_to_lin(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

#[inline]
pub fn lin_to_db(lin: f32) -> f32 {
    20.0 * lin.max(1e-9).log10()
}
