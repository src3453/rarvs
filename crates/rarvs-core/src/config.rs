use serde::{Deserialize, Serialize};

/// Black-level setup used by composite video standards.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Setup {
    /// Standard setup for the selected television system.
    #[default]
    Auto,
    /// 7.5 IRE setup used by North American NTSC.
    Ire7_5,
    /// Zero IRE setup used by Japanese NTSC and PAL.
    Ire0,
}

impl Setup {
    pub fn ire(self) -> Option<f32> {
        match self {
            Self::Auto => None,
            Self::Ire7_5 => Some(7.5),
            Self::Ire0 => Some(0.0),
        }
    }
}
