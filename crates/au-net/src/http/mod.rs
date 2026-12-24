//! The one door to the network.

/// Every request of the app goes through it. A copy is cheap and means the same one. SRC-01 fills it.
#[derive(Clone, Debug)]
pub struct Net;
