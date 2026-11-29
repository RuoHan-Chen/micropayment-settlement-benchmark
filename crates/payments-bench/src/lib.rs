//! Finite-trace completion benchmark harness.
//!
//! It measures how long a fixed trace takes to complete. It does not measure sustainable
//! ingress throughput; that needs the open-loop saturation harness.

#![deny(unsafe_code)]

pub mod config;
pub mod environment;
pub mod finite;
pub mod output;
pub mod watchdog;
