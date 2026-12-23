//! Tests for the C++ client in `cpp/trace_client.hpp`; the crate itself is empty.
//!
//! `build.rs` compiles the C++ test programs with the C++ compiler the `cc` crate finds, with
//! warnings as errors; `tests/` runs them and reads their traces with the Rust crates.
