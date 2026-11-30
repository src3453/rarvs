pub mod fm;
pub mod head;

pub use crate::Dropout;

/// Number of samples used to ramp spacing loss at a dropout edge.
pub const DROPOUT_EDGE: usize = 6;
