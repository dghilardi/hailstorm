//! The official `hailstorm` program.

use hailstorm::cli::{run, Build};

fn main() {
    run(Build::default(), |_agent| Ok(()))
}
