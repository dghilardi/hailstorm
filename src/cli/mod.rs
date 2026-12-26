//! The `hailstorm` program, to build your own version of it.
//!
//! It runs an agent and its controller in one process, with the HTTP API that the
//! [desktop app](https://github.com/dghilardi/hailstorm-app) calls. Add your functions to the
//! scripts, and you have a program that can take the place of the official one:
//!
//! ```rust,no_run
//! use hailstorm::cli::{run, Build};
//!
//! fn main() {
//!     run(Build::new("hailstorm-shop", env!("CARGO_PKG_VERSION")), |agent| {
//!         // Scripts call this as shop::coupon()
//!         let mut shop = rune::Module::with_crate("shop")?;
//!         shop.function("coupon", || String::from("SAVE10")).build()?;
//!         agent.context.install(shop)
//!     })
//! }
//! ```

mod expression;
mod info;
mod simulation;

use crate::agent::builder::{AgentBuilder, SimulationParams};
use crate::controller::actor::ControllerActor;
use crate::controller::embedded::{EmbeddedUpstream, StartEmbeddedController};
use crate::simulation::actor::simulation::SimulationActor;
use crate::simulation::rune::extension::env::{self, EnvModuleConf};
use crate::simulation::rune::extension::storage::initializer::empty::EmptyInitializer;
use crate::simulation::rune::extension::storage::{self, StorageModuleArgs};
use actix::Addr;
use axum::extract::Request;
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Router};
use clap::{CommandFactory, FromArgMatches, Parser};
use rune::ContextError;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::PathBuf;
use std::{io, process, thread};
use tower_http::cors::{AllowOrigin, CorsLayer};

const AGENT_ID: u32 = 1998186;

/// First port to try when no address is given: 18515, the letters HS in ASCII.
const FIRST_PORT: u16 = u16::from_be_bytes(*b"HS");

/// Name and version of a program, for the apps that connect to it.
#[derive(Clone, Copy, Debug)]
pub struct Build {
    name: &'static str,
    version: &'static str,
}

impl Build {
    /// Describe your own program.
    pub const fn new(name: &'static str, version: &'static str) -> Self {
        Self { name, version }
    }
}

impl Default for Build {
    /// The official program.
    fn default() -> Self {
        Self::new("hailstorm", env!("CARGO_PKG_VERSION"))
    }
}

/// The agent that is about to start.
#[non_exhaustive]
pub struct AgentSetup {
    /// What scripts can use. Install your modules here, next to the ones of the official program.
    pub context: rune::Context,
    /// For modules that change the state of a bot or call the functions of its script.
    pub simulation: Addr<SimulationActor>,
    /// Number of the agent.
    pub agent_id: u32,
}

/// Runs an agent and its controller, with the HTTP API of the desktop app.
///
/// Prints its address first, then what the scripts print.
#[derive(Parser)]
struct Args {
    /// Address and port of the HTTP API. It has no password: use it on a private network only
    /// [default: 127.0.0.1, on the first free port from 18515]
    #[arg(long, value_name = "IP:PORT")]
    address: Option<SocketAddr>,

    /// Folder with the programs to offer to the apps that connect
    ///
    /// One for each system, named like `linux-x86_64`, `macos-aarch64` and `windows-x86_64.exe`.
    /// Each needs its minisign signature next to it, and the folder the public key, `minisign.pub`.
    #[arg(long, value_name = "FOLDER")]
    downloads: Option<PathBuf>,

    /// Stop when the standard input closes, to end together with the program that started this one
    #[arg(long)]
    exit_with_stdin: bool,
}

/// Run the program with the arguments of the command line.
///
/// `setup` adds your modules to the scripts.
pub fn run<Setup>(build: Build, setup: Setup) -> !
where
    Setup: FnOnce(&mut AgentSetup) -> Result<(), ContextError> + Send + 'static,
{
    env_logger::init();
    let command = Args::command().name(build.name).version(build.version);
    let args = Args::from_arg_matches(&command.get_matches()).unwrap_or_else(|err| err.exit());
    if args.exit_with_stdin {
        thread::spawn(|| {
            let _ = io::copy(&mut io::stdin(), &mut io::sink());
            process::exit(0);
        });
    }
    if let Err(err) = actix::System::new().block_on(serve(build, args, setup)) {
        eprintln!("{}: {err}", build.name);
        process::exit(1);
    }
    process::exit(0)
}

async fn serve<Setup>(build: Build, args: Args, setup: Setup) -> io::Result<()>
where
    Setup: FnOnce(&mut AgentSetup) -> Result<(), ContextError> + Send + 'static,
{
    let listener = bind(args.address)?;
    let info = info::routes(build, args.downloads.as_deref())?;
    // The bots have a thread of their own, so that a busy test does not delay the answers.
    let (_exit, exit_signal) = tokio::sync::oneshot::channel();
    let agent = AgentBuilder::default()
        .agent_id(AGENT_ID)
        .upstream([(String::from("embedded"), ())].into())
        .simulation_params(SimulationParams::default().max_running(1000).max_rate(100))
        .rune_context_builder(|simulation| {
            script_context(simulation, setup).expect("Error installing the script modules")
        })
        .spawn::<EmbeddedUpstream>(exit_signal);
    let controller = agent.runtime.clients_ref()[0]
        .send(StartEmbeddedController)
        .await
        .map_err(io::Error::other)?;

    println!("http://{}", listener.local_addr()?);
    axum::serve(listener, for_the_app(api(controller).merge(info))).await
}

/// Every program gets a port of its own, unless it is told which one to use.
fn bind(address: Option<SocketAddr>) -> io::Result<tokio::net::TcpListener> {
    let listener = match address {
        Some(address) => TcpListener::bind(address)
            .map_err(|err| io::Error::new(err.kind(), format!("{address}: {err}")))?,
        None => (FIRST_PORT..=u16::MAX)
            .find_map(|port| TcpListener::bind((Ipv4Addr::LOCALHOST, port)).ok())
            .ok_or_else(|| io::Error::other("no free local port"))?,
    };
    listener.set_nonblocking(true)?;
    tokio::net::TcpListener::from_std(listener)
}

/// Everything a script can use.
fn script_context<Setup>(
    simulation: Addr<SimulationActor>,
    setup: Setup,
) -> Result<rune::Context, ContextError>
where
    Setup: FnOnce(&mut AgentSetup) -> Result<(), ContextError>,
{
    let mut context = rune::Context::with_default_modules()?;
    let storage = StorageModuleArgs::default().with_initializer(EmptyInitializer);
    context.install(storage::module(storage)?)?;
    context.install(env::module(EnvModuleConf::default().with_prefix("hsa"))?)?;
    context.install(rune_modules::http::module(true)?)?;
    context.install(rune_modules::json::module(true)?)?;

    let mut agent = AgentSetup {
        context,
        simulation,
        agent_id: AGENT_ID,
    };
    setup(&mut agent)?;
    Ok(agent.context)
}

fn api(controller: Addr<ControllerActor>) -> Router {
    Router::new()
        .route("/hailstorm/shape/compute", post(expression::compute_shape))
        .route("/hailstorm/simulation/load", post(simulation::load))
        .route("/hailstorm/simulation/start", post(simulation::start))
        .route("/hailstorm/simulation/stop", post(simulation::stop))
        .route("/hailstorm/simulation/status", get(simulation::status))
        .layer(Extension(controller))
}

/// Among the pages open in a browser, only the desktop app may use the API.
fn for_the_app(routes: Router) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(app_origins()))
        .allow_methods([Method::GET, Method::POST])
        .allow_headers([header::CONTENT_TYPE]);
    routes
        .layer(middleware::from_fn(reject_foreign_origins))
        .layer(cors)
}

/// Origins of the desktop app (Linux and macOS, Windows) and, in debug builds, of `tauri dev`.
fn app_origins() -> Vec<HeaderValue> {
    let mut origins = vec![
        "tauri://localhost",
        "http://tauri.localhost",
        "https://tauri.localhost",
    ];
    if cfg!(debug_assertions) {
        origins.push("http://localhost:3000");
    }
    origins.into_iter().map(HeaderValue::from_static).collect()
}

/// CORS headers alone do not stop simple cross-site requests, such as a bodiless POST to stop,
/// sent by other pages open in a browser.
async fn reject_foreign_origins(request: Request, next: Next) -> Result<Response, StatusCode> {
    match request.headers().get(header::ORIGIN) {
        Some(origin) if !app_origins().contains(origin) => Err(StatusCode::FORBIDDEN),
        _ => Ok(next.run(request).await),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::metrics::manager::actor::MetricsManagerActor;
    use crate::simulation::bot::registry::BotRegistry;
    use actix::{Actor, AsyncContext, Context};

    #[actix::test]
    async fn scripts_can_use_the_official_modules_and_the_added_ones() {
        let context = script_context(Context::new().address(), |agent| {
            let mut shop = rune::Module::with_crate("shop")?;
            shop.function("coupon", || String::from("SAVE10")).build()?;
            agent.context.install(shop)
        })
        .unwrap();
        let mut registry = BotRegistry::new(context, MetricsManagerActor::start_default()).unwrap();
        registry
            .load_script(
                r#"
                struct Shopper;
                impl Shopper {
                    pub fn new(bot) { Self }
                    pub fn register_bot(bot) {
                        bot.register_action(hailstorm::bot::ActionTrigger::alive(1.0), Self::browse);
                    }
                    pub async fn browse(self) {
                        let base = hailstorm::env::read("BASE_URL");
                        let user = hailstorm::storage::get_bot_storage("users", 1);
                        let response = http::get("http://localhost:7878/products").await?;
                        json::from_string(response.text().await?)?;
                        shop::coupon()
                    }
                }
                "#,
            )
            .unwrap();
    }
}
