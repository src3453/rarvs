pub mod demod;
pub mod fm;
pub mod head;

pub use crate::Dropout;

/// Number of samples used to ramp spacing loss at a dropout edge.
/// Where intervals touch or overlap the deeper one wins, so a flaw can be given as a staircase of intervals.
pub const DROPOUT_EDGE: usize = 6;
