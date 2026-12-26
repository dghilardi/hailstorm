//! Loads a test on every agent that connects, starts it, and prints bots and latency.
//!
//! Run it from the repository root with `cargo run --example controller`. It reads
//! `config/hailstorm-controller.toml`, and `hs_address` or `hs_script_path` override it.

use actix::{Actor, Addr, AsyncContext, Context, Handler};
use config::{Config, ConfigError, Environment, File};
use hailstorm::controller::actor::ControllerActor;
use hailstorm::controller::builder::ControllerBuilder;
use hailstorm::controller::message::{
    GetSimulationStatus, LoadSimulation, SimulationOutcome, StartSimulation,
};
use hailstorm::controller::model::simulation::{BotDef, SimulationDef};
use hailstorm::MultiAgentUpdateMessage;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::error::Error;
use std::fs;
use std::hash::Hash;
use std::time::{Duration, Instant, SystemTime};

/// State id of the bots that are alive and running their actions.
const RUNNING: u32 = 2;

/// The latest numbers sent by the agents. Send them to your own storage instead of printing them.
///
/// Agents send only the values that changed, and their histograms keep growing, so every
/// value replaces the previous one from the same agent.
#[derive(Default)]
struct Report {
    last_seen: HashMap<u32, Instant>,
    /// Bots running, by agent and bot name.
    running: HashMap<(u32, String), Latest<u32>>,
    /// Latency histograms, by agent, bot name, action and outcome.
    calls: HashMap<(u32, String, String, i64), Latest<Vec<u64>>>,
}

/// A value and the time the agent measured it, in seconds and nanoseconds.
type Latest<T> = ((i64, i32), T);

/// Updates can arrive in any order, so an older value never replaces a newer one.
fn keep_latest<K: Eq + Hash, V>(values: &mut HashMap<K, Latest<V>>, key: K, value: Latest<V>) {
    match values.get(&key) {
        Some((time, _)) if *time > value.0 => {}
        _ => {
            values.insert(key, value);
        }
    }
}

impl Actor for Report {
    type Context = Context<Self>;

    fn started(&mut self, ctx: &mut Self::Context) {
        ctx.run_interval(Duration::from_secs(5), |report, _ctx| report.print());
    }
}

impl Handler<MultiAgentUpdateMessage> for Report {
    type Result = ();

    fn handle(&mut self, msg: MultiAgentUpdateMessage, _ctx: &mut Self::Context) {
        for update in msg.0 {
            let agent = update.agent_id;
            self.last_seen.insert(agent, Instant::now());
            for stats in update.stats {
                let bot = stats.model;
                for snapshot in stats.states {
                    let time = snapshot.timestamp.map_or((0, 0), |t| (t.seconds, t.nanos));
                    for state in snapshot.states {
                        if state.state_id == RUNNING {
                            let key = (agent, bot.clone());
                            keep_latest(&mut self.running, key, (time, state.count));
                        }
                    }
                }
                for snapshot in stats.performance {
                    let time = snapshot.timestamp.map_or((0, 0), |t| (t.seconds, t.nanos));
                    for histogram in snapshot.histograms {
                        let action = snapshot.action.clone();
                        let key = (agent, bot.clone(), action, histogram.status);
                        keep_latest(&mut self.calls, key, (time, histogram.buckets));
                    }
                }
            }
        }
    }
}

impl Report {
    fn print(&mut self) {
        // An agent that has been silent for this long is gone, and so are its bots.
        self.last_seen
            .retain(|_agent, seen| seen.elapsed() < Duration::from_secs(30));
        self.running
            .retain(|(agent, _bot), _count| self.last_seen.contains_key(agent));
        if self.last_seen.is_empty() {
            return;
        }

        let bots: u32 = self.running.values().map(|(_, count)| count).sum();
        println!("agents: {}, bots running: {bots}", self.last_seen.len());

        let mut totals = BTreeMap::<_, [u64; 20]>::new();
        for ((_agent, bot, action, outcome), (_, buckets)) in &self.calls {
            let total = totals.entry((bot, action, outcome)).or_default();
            for (sum, count) in total.iter_mut().zip(buckets) {
                *sum += count;
            }
        }
        for ((bot, action, outcome), buckets) in totals {
            println!(
                "  {bot} {action}, outcome {outcome}: {} calls, half within {}, 95% within {}",
                buckets.iter().sum::<u64>(),
                within(&buckets, 0.5),
                within(&buckets, 0.95),
            );
        }
    }
}

/// Upper bound of the bucket reached by the given share of the calls.
/// Bucket `i` ends at `10 * 2^i` milliseconds and the last one has no end.
fn within(buckets: &[u64; 20], share: f64) -> String {
    let wanted = (buckets.iter().sum::<u64>() as f64 * share).ceil() as u64;
    let mut seen = 0;
    let bucket = buckets.iter().position(|count| {
        seen += count;
        seen >= wanted
    });
    match bucket {
        Some(index) if index < 19 => format!("{} ms", 10u64 << index),
        _ => String::from("more than 43 minutes"),
    }
}

/// Starts the test five seconds after the first agent is ready, so that others can join.
async fn start_when_ready(controller: Addr<ControllerActor>) -> Result<(), Box<dyn Error>> {
    loop {
        actix::clock::sleep(Duration::from_secs(1)).await;
        let status = controller.send(GetSimulationStatus).await?;
        match status.outcome() {
            SimulationOutcome::Ready => break,
            SimulationOutcome::Failed => {
                let agent = status.agents.into_iter().find_map(|a| a.simulation_error);
                return Err(agent.unwrap_or_default().into());
            }
            _ => {}
        }
    }
    println!("Agents ready, the test starts in 5 seconds");
    let start = SystemTime::now() + Duration::from_secs(5);
    controller.send(StartSimulation::at(start)).await??;
    Ok(())
}

#[derive(Deserialize)]
struct ControllerConfig {
    address: String,
    /// Load curve of each bot in the script.
    clients_distribution: HashMap<String, String>,
    script_path: String,
}

fn compose_config<'de, CFG: Deserialize<'de>>(external_path: &str) -> Result<CFG, ConfigError> {
    Config::builder()
        // Start off by local configuration file
        .add_source(File::with_name(external_path).required(false))
        // Add in settings from the environment (with a prefix of hs)
        .add_source(Environment::with_prefix("hs"))
        .build()?
        .try_deserialize()
}

#[actix::main]
async fn main() -> Result<(), Box<dyn Error>> {
    env_logger::init();
    let config: ControllerConfig = compose_config("config/hailstorm-controller")?;
    let bots = config
        .clients_distribution
        .iter()
        .map(|(model, shape)| BotDef::default().model(model).shape(shape))
        .collect();
    let test = SimulationDef::default()
        .bots(bots)
        .script(fs::read_to_string(&config.script_path)?);

    let app = ControllerBuilder::default()
        .metrics_storage(Report::default().start())
        .build()
        .await;
    let controller = app.controller_addr();
    controller.send(LoadSimulation::new(test)).await??;
    actix::spawn(async move {
        if let Err(err) = start_when_ready(controller).await {
            eprintln!("The test cannot start - {err}");
            std::process::exit(1);
        }
    });

    println!("Waiting for agents on {}", config.address);
    app.launch(config.address.parse()?).await?;
    Ok(())
}
