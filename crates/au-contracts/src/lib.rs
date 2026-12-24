//! Types and traits that every part of Aurestia shares.
//!
//! `plan/contracts/` explains them, but this crate is what counts. After the freeze it changes only through `CCR-` tasks,
//! and only by adding.

#[macro_use]
mod macros;

pub mod audio;
pub mod engine;
pub mod error;
pub mod home;
pub mod ids;
pub mod json;
pub mod library;
pub mod lyrics;
pub mod model;
pub mod nav;
pub mod platform;
pub mod provider;
pub mod rt;
pub mod theme;
pub mod widget;

/// Goes up by one with every change after the freeze.
pub const CONTRACT_REV: u32 = 1;
