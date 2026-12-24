//! Types and traits that every part of Aurestia shares.
//!
//! `plan/contracts/` explains them, but this crate is what counts. After the freeze it changes only through `CCR-` tasks,
//! and only by adding.

pub mod error;
pub mod ids;
pub mod json;
pub mod lyrics;
pub mod nav;
pub mod rt;
pub mod theme;

/// Goes up by one with every change after the freeze.
pub const CONTRACT_REV: u32 = 1;
