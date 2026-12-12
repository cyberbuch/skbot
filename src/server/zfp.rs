#![cfg(feature = "server")]

//! Re-export of the shared Tremol ZFP client library (workspace crate `zfp`),
//! also used by the local fiscal-agent binary.
pub use zfp::*;
