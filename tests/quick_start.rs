//! Runs the example programs and files the way the quick start tells readers to.

use actix::Actor;
use config::{Config, File};
use hailstorm::agent::metrics::manager::actor::MetricsManagerActor;
use hailstorm::grpc::hailstorm_service_client::HailstormServiceClient;
use hailstorm::grpc::{
    AgentMessage, AgentUpdate, ClientGroupStates, ModelStateSnapshot, ModelStats,
};
use hailstorm::simulation::bot::registry::BotRegistry;
use hailstorm::simulation::shape::parse_shape_fun;
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use tokio_stream::StreamExt;

const SAMPLE_TARGET: &str = "localhost:7878";

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Builds the examples and asks cargo where it put them.
fn examples_dir() -> PathBuf {
    let build = Command::new(env!("CARGO"))
        .args(["build", "--examples", "--message-format=json"])
        .output()
        .unwrap();
    assert!(build.status.success());
    String::from_utf8(build.stdout)
        .unwrap()
        .split("\"executable\":\"")
        .filter_map(|message| message.split('"').next())
        .map(|path| PathBuf::from(path.replace("\\\\", "\\")))
        .find(|path| path.file_stem().is_some_and(|name| name == "controller"))
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .expect("cargo built no controller example")
}

fn program(examples: &Path, name: &str, dir: &Path) -> Command {
    let mut command =
        Command::new(examples.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)));
    command.current_dir(dir);
    command
}

fn free_address() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().to_string()
}

/// Answers 200 to `/products` and 404 to anything else.
fn start_target() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let answer = |mut stream: TcpStream| {
        let mut request = [0; 1024];
        let read = stream.read(&mut request).unwrap_or(0);
        let status = match request[..read].starts_with(b"GET /products ") {
            true => "200 OK",
            false => "404 Not Found",
        };
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
        );
    };
    thread::spawn(move || listener.incoming().flatten().for_each(answer));
    address
}

#[test]
fn three_agents_share_the_bots_and_the_report_follows_the_curve() {
    let examples = examples_dir();
    let dir = tempfile::tempdir().unwrap();
    let target = start_target();
    let controller_address = free_address();
    let script = fs::read_to_string("examples/shopper.rn").unwrap();
    assert!(script.contains(SAMPLE_TARGET));
    fs::write(
        dir.path().join("shopper.rn"),
        script.replace(SAMPLE_TARGET, &target),
    )
    .unwrap();
    fs::create_dir(dir.path().join("config")).unwrap();
    fs::write(
        dir.path().join("config/hailstorm-controller.toml"),
        format!("address = '{controller_address}'\nscript_path = 'shopper.rn'\n[clients_distribution]\nShopper = '7*rect((t-10)/20)'\n"),
    )
    .unwrap();
    fs::write(
        dir.path().join("config/hailstorm-agent.toml"),
        format!("[upstream]\ncontroller = 'http://{controller_address}'\n[simulation]\n"),
    )
    .unwrap();

    let mut controller = Running(
        program(&examples, "controller", dir.path())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let _agents = (0..3)
        .map(|_| {
            let mut agent = program(&examples, "agent", dir.path());
            Running(agent.env("hs_address", free_address()).spawn().unwrap())
        })
        .collect::<Vec<_>>();

    let (sender, lines) = mpsc::channel();
    let stdout = BufReader::new(controller.0.stdout.take().unwrap());
    thread::spawn(move || {
        for line in stdout.lines().map_while(Result::ok) {
            let _ = sender.send(line);
        }
    });

    // Three agents that ignored each other would run 21 bots, never 7. Every step has to show
    // up twice in a row, because agents report one at a time.
    let full = "agents: 3, bots running: 7";
    let empty = "agents: 3, bots running: 0";
    let mut steps = vec![full, full, empty, empty];
    let mut outcomes = vec![
        "Shopper browse, outcome 200: ",
        "Shopper checkout, outcome 404: ",
    ];
    let mut output = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(120);
    while !steps.is_empty() || !outcomes.is_empty() {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok(line) = lines.recv_timeout(left) else {
            panic!("missing {steps:?} {outcomes:?} in:\n{}", output.join("\n"));
        };
        outcomes.retain(|expected| !line.contains(expected));
        if let Some((_, bots)) = line.split_once("bots running: ") {
            assert!(bots.parse::<u32>().unwrap() <= 7, "too many bots: {line}");
        }
        if steps.first() == Some(&line.as_str()) {
            steps.remove(0);
        } else if line.starts_with("agents: ") && steps.len() % 2 == 1 {
            let interrupted = steps[0];
            steps.insert(0, interrupted);
        }
        output.push(line);
    }
}

#[actix::test]
async fn an_older_update_never_replaces_a_newer_one() {
    let examples = examples_dir();
    let dir = tempfile::tempdir().unwrap();
    let address = free_address();
    fs::copy("examples/shopper.rn", dir.path().join("shopper.rn")).unwrap();
    fs::create_dir(dir.path().join("config")).unwrap();
    fs::write(
        dir.path().join("config/hailstorm-controller.toml"),
        format!("address = '{address}'\nscript_path = 'shopper.rn'\n[clients_distribution]\nShopper = '7'\n"),
    )
    .unwrap();
    let mut controller = Running(
        program(&examples, "controller", dir.path())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );

    // An agent whose two updates arrive in one message, the latest one first.
    let update = |seconds, bots| AgentUpdate {
        agent_id: 1,
        update_id: seconds as u64,
        timestamp: Some(SystemTime::now().into()),
        stats: vec![ModelStats {
            model: String::from("Shopper"),
            states: vec![ModelStateSnapshot {
                timestamp: Some(prost_types::Timestamp { seconds, nanos: 0 }),
                states: vec![ClientGroupStates {
                    state_id: 2,
                    count: bots,
                }],
            }],
            performance: vec![],
        }],
        ..Default::default()
    };
    let message = AgentMessage {
        updates: vec![update(20, 3), update(10, 7)],
    };
    let url = format!("http://{address}");
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut agent = loop {
        match HailstormServiceClient::connect(url.clone()).await {
            Ok(agent) => break agent,
            Err(err) => assert!(Instant::now() < deadline, "no controller at {url}: {err}"),
        }
        actix::clock::sleep(Duration::from_millis(100)).await;
    };
    let messages = tokio_stream::iter([message]).chain(tokio_stream::pending());
    let answer = tokio::time::timeout(Duration::from_secs(20), agent.join(messages));
    let _commands = answer
        .await
        .expect("the controller never answered")
        .unwrap();

    let stdout = BufReader::new(controller.0.stdout.take().unwrap());
    let first_report = move || {
        let mut lines = stdout.lines().map_while(Result::ok);
        lines.find(|line| line.starts_with("agents: "))
    };
    // Reading blocks, and the agent needs this thread to send its message.
    let report = tokio::time::timeout(
        Duration::from_secs(20),
        tokio::task::spawn_blocking(first_report),
    );
    let report = report
        .await
        .expect("the controller never reported")
        .unwrap();
    assert_eq!(report.as_deref(), Some("agents: 1, bots running: 3"));
}

#[test]
fn the_shipped_settings_match_the_shipped_script() {
    let settings = Config::builder()
        .add_source(File::with_name("config/hailstorm-controller"))
        .build()
        .unwrap();
    let script = fs::read_to_string(settings.get_string("script_path").unwrap()).unwrap();
    let curves: HashMap<String, String> = settings.get("clients_distribution").unwrap();
    assert!(!curves.is_empty());
    for (bot, curve) in curves {
        assert!(script.contains(&format!("struct {bot}")), "no bot {bot}");
        assert!(parse_shape_fun(curve).is_ok(), "wrong curve for {bot}");
    }
}

#[actix::test]
async fn the_readme_script_loads() {
    let readme = fs::read_to_string("README.md").unwrap();
    let script = readme.split("```rune\n").nth(1).unwrap();
    let script = script.split("```").next().unwrap();
    let mut context = rune::Context::with_default_modules().unwrap();
    context
        .install(rune_modules::http::module(true).unwrap())
        .unwrap();
    let metrics = MetricsManagerActor::start_default();
    BotRegistry::new(context, metrics)
        .unwrap()
        .load_script(script)
        .unwrap();
}
