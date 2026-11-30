use serde::{Deserialize, Serialize};

/// Magnetic material transfer model.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MagneticModel {
    Linear,
    #[default]
    Tanh,
    JilesAtherton,
}

/// Solver used for stateful Jiles-Atherton RF recording.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum JaSolver {
    #[default]
    Table,
    Exact,
}

/// Magnetic tape media profile used to select Jiles-Atherton coefficients.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MagneticMedia {
    #[default]
    Cobalt,
    HighCobalt,
    MetalParticle,
    FerricAudio,
}
