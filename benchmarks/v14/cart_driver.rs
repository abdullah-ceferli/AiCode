//! Replace only the CLI in a freshly exported Rust project.
#![forbid(unsafe_code)]
#![allow(dead_code, unused_imports, unused_variables, unused_mut, unreachable_code)]
mod common;
mod data;
mod database;
mod document;
mod engine;
mod files;
mod generated;
mod json_input;
mod network;

use common::*;
use std::hint::black_box;
use std::time::{Duration, Instant};

fn main() {
    let input = serde_json::json!({"price":250,"qty":3});
    for _ in 0..100 {
        assert_eq!(generated::run(black_box(&input)).unwrap(), 750);
    }
    let start = Instant::now();
    let mut n = 0u64;
    while start.elapsed() < Duration::from_millis(150) {
        for _ in 0..32 {
            black_box(generated::run(black_box(&input)).unwrap());
        }
        n += 32;
    }
    println!("{}", start.elapsed().as_secs_f64() * 1e9 / n as f64);
}
