![Hailstorm](https://raw.githubusercontent.com/dghilardi/hailstorm/main/.github/banner.svg)

[![crates.io](https://img.shields.io/crates/v/hailstorm.svg)](https://crates.io/crates/hailstorm)
[![docs.rs](https://docs.rs/hailstorm/badge.svg)](https://docs.rs/hailstorm)
[![Tests](https://github.com/dghilardi/hailstorm/actions/workflows/tests.yml/badge.svg)](https://github.com/dghilardi/hailstorm/actions/workflows/tests.yml)

Distributed load testing in Rust, inspired by [Locust](https://locust.io). Script your bots, shape the load with a formula, and run it on one machine or across a fleet.

**[Quick start](https://hailstorm-rs.github.io/docs/quick-start/) | [Docs](https://hailstorm-rs.github.io/docs/) | [Rust API](https://docs.rs/hailstorm) | [Desktop app](https://github.com/dghilardi/hailstorm-app/releases/latest)**

A [Rune](https://rune-rs.github.io) script says what one bot does:

```rust
use hailstorm::bot::ActionTrigger;
use hailstorm::metrics::PerformanceRegistry;

struct Shopper { perf }

impl Shopper {
    pub fn new(bot) {
        Self { perf: PerformanceRegistry::new("Shopper") }
    }

    pub fn register_bot(bot) {
        bot.register_action(ActionTrigger::alive(1.0), Self::browse);
    }

    pub async fn browse(self) {
        self.perf.observe("browse", async || {
            http::get("http://localhost:7878").await?.status().as_u16()
        }).await;
    }
}
```

A formula says how many bots are alive `t` seconds after the start. This one climbs to 900 in 90 seconds, holds for two minutes, then fades out:

```text
900*costrapz((t-150)/300, 1, 0.4)
```

## Get started

- **On your desktop.** Download the [app](https://github.com/dghilardi/hailstorm-app/releases/latest), write a test and start it.
- **Across machines.** Clone this repository, start `cargo run --example controller`, then `cargo run --example agent` as many times as you need.
- **On another machine, from the app.** Run `cargo install hailstorm --features cli` there, then `hailstorm --address 0.0.0.0:18515`, and [add its address to the app](https://hailstorm-rs.github.io/docs/desktop-app/#control-other-agents). It has no password: use it on a private network only.
- **Inside your Rust code.** Run `cargo add hailstorm`, or add your functions to the `hailstorm` program with its [`cli` module](https://docs.rs/hailstorm/latest/hailstorm/cli/).

Building it needs [`protoc`](https://protobuf.dev/installation/).

The [quick start](https://hailstorm-rs.github.io/docs/quick-start/) walks you through the first two.

There is no built-in dashboard. The example controller prints bots and latency, and the app shows how the run is going. To keep the numbers, connect your own storage in Rust.

## License

[MIT](LICENSE)
