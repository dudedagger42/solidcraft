//! The tests' stand-in for CamCraft as a program, for a host test that runs the real add-in program:
//! `cargo build --example camcraft-cli`. It has CamCraft's file name because the add-in starts nothing else.

// Test code, though not a test function.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, dead_code)]

#[path = "../tests/fake/mod.rs"]
mod fake;

fn main() {
    fake::Fake::new(fake::Manner::default(), fake::Log::default()).serve(std::io::stdin(), std::io::stdout());
}
