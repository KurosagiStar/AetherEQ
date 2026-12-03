//! Lock-free shared-memory layout name & version stamp.
//! Both GUI and APO use `Global\NewAPO_Config_v1` (with fallback to `Local\NewAPO_Config_v1`)
//! or file timestamp polling on `%ProgramData%\NewAPO\config.json`.

pub const SHM_NAME_GLOBAL: &str = "Global\\NewAPO_Config_v1";
pub const SHM_NAME_LOCAL: &str = "Local\\NewAPO_Config_v1";
