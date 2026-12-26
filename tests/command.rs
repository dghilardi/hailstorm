//! Runs the `hailstorm` program and talks to it the way the desktop app does.

#![cfg(feature = "cli")]

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use std::{fs, thread};

struct Hailstorm {
    process: Child,
    address: String,
}

impl Drop for Hailstorm {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

struct Answer {
    code: u16,
    /// In lower case.
    headers: String,
    body: Vec<u8>,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("the answer is not JSON")
    }
}

fn command(arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hailstorm"));
    command.args(arguments);
    command
}

impl Hailstorm {
    fn start(arguments: &[&str]) -> Self {
        let mut process = command(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut url = String::new();
        BufReader::new(process.stdout.as_mut().unwrap())
            .read_line(&mut url)
            .unwrap();
        let address = url
            .trim()
            .strip_prefix("http://")
            .expect("the first line must be the address")
            .to_string();
        Self { process, address }
    }

    fn request(&self, method: &str, path: &str, headers: &str, body: &str) -> Answer {
        let mut stream = TcpStream::connect(&self.address).unwrap();
        write!(
            stream,
            "{method} /hailstorm/{path} HTTP/1.1\r\nhost: {}\r\nconnection: close\r\n{headers}content-length: {}\r\n\r\n{body}",
            self.address,
            body.len()
        )
        .unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        let end = answer
            .windows(4)
            .position(|bytes| bytes == b"\r\n\r\n")
            .unwrap();
        let headers = String::from_utf8_lossy(&answer[..end]).to_lowercase();
        Answer {
            code: headers.split(' ').nth(1).unwrap().parse().unwrap(),
            headers,
            body: answer.split_off(end + 4),
        }
    }

    fn get(&self, path: &str) -> Answer {
        self.request("GET", path, "", "")
    }

    fn post(&self, path: &str) -> Answer {
        self.request("POST", path, "", "")
    }

    fn load(&self, script: &str, shape: &str) -> Answer {
        let test = json!({ "script": script, "users": [{ "model": "Shopper", "shape": shape }] });
        let json = "content-type: application/json\r\n";
        self.request("POST", "simulation/load", json, &test.to_string())
    }

    fn wait_for(&self, outcome: &str) -> Value {
        let start = Instant::now();
        loop {
            let status = self.get("simulation/status").json();
            if status["outcome"] == outcome {
                return status;
            }
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "still waiting for {outcome}: {status}"
            );
            thread::sleep(Duration::from_millis(100));
        }
    }

    fn ends_within(&mut self, time: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < time {
            if self.process.try_wait().unwrap().is_some() {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        false
    }
}

/// A service for the bots, and a message for each call it receives.
fn start_target() -> (String, Receiver<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let (sender, calls) = mpsc::channel();
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.read(&mut [0; 1024]);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}");
            let _ = sender.send(());
        }
    });
    (address, calls)
}

fn shopper(address: &str) -> String {
    format!(
        r#"
        use hailstorm::bot::ActionTrigger;

        struct Shopper;

        impl Shopper {{
            pub fn new(bot) {{ Self }}

            pub fn register_bot(bot) {{
                bot.set_interval_millis(50);
                bot.register_action(ActionTrigger::alive(1.0), Self::browse);
            }}

            pub async fn browse(self) {{
                let response = http::get("http://{address}/products").await?;
                json::from_string(response.text().await?)?;
            }}
        }}
        "#
    )
}

#[test]
fn loads_starts_and_stops_a_test() {
    let (target, calls) = start_target();
    let hailstorm = Hailstorm::start(&[]);
    hailstorm.wait_for("idle");

    let too_early = hailstorm.post("simulation/start");
    assert_eq!(too_early.code, 409);
    assert_eq!(
        too_early.json()["errorCode"],
        "HAILSTORM:SIMULATION:NOT_LOADED"
    );
    let bad_curve = hailstorm.load(&shopper(&target), "10 *");
    assert_eq!(bad_curve.code, 400);
    assert_eq!(
        bad_curve.json()["errorCode"],
        "HAILSTORM:SIMULATION:INVALID"
    );

    let loaded = hailstorm.load(&shopper(&target), "1");
    assert_eq!(loaded.code, 200);
    let ready = hailstorm.wait_for("ready");
    assert_eq!(ready["simulation_id"], loaded.json()["simulation_id"]);
    assert!(calls.try_recv().is_err(), "loading must not start the bot");

    assert_eq!(
        hailstorm.post("simulation/start").json(),
        json!({ "outcome": "ok" })
    );
    hailstorm.wait_for("running");
    calls
        .recv_timeout(Duration::from_secs(20))
        .expect("the bot must call the service");

    assert_eq!(hailstorm.post("simulation/stop").code, 200);
    hailstorm.wait_for("idle");
}

#[test]
fn reports_the_mistakes_in_a_script() {
    let hailstorm = Hailstorm::start(&[]);
    hailstorm.load("struct Shopper { ", "1");
    let failed = hailstorm.wait_for("failed");
    let error = failed["agents"][0]["error"].as_str().unwrap();
    assert!(error.contains("Invalid script"), "{error}");
}

#[test]
fn ends_with_the_program_that_started_it_only_if_asked() {
    let mut engine = Hailstorm::start(&["--exit-with-stdin"]);
    drop(engine.process.stdin.take());
    assert!(engine.ends_within(Duration::from_secs(10)));

    // A service has no standard input, and must stay up.
    let mut service = Hailstorm::start(&[]);
    drop(service.process.stdin.take());
    assert!(!service.ends_within(Duration::from_millis(500)));
    assert_eq!(service.get("simulation/status").code, 200);
}

#[test]
fn takes_a_port_of_its_own_or_the_one_it_is_given() {
    let (first, second) = (Hailstorm::start(&[]), Hailstorm::start(&[]));
    assert_ne!(first.address, second.address);

    let taken = command(&["--address", &first.address]).output().unwrap();
    assert_eq!(taken.status.code(), Some(1));
    let error = String::from_utf8_lossy(&taken.stderr).into_owned();
    assert!(error.contains(&first.address), "{error}");
    assert!(taken.stdout.is_empty());
}

#[test]
fn among_browser_pages_only_the_app_can_use_it() {
    let hailstorm = Hailstorm::start(&[]);
    for origin in ["https://example.com", "null"] {
        let headers = format!("origin: {origin}\r\n");
        for (method, path) in [("GET", "simulation/status"), ("POST", "simulation/stop")] {
            assert_eq!(hailstorm.request(method, path, &headers, "").code, 403);
        }
    }

    let app = "origin: tauri://localhost\r\n";
    let status = hailstorm.request("GET", "simulation/status", app, "");
    assert_eq!(status.code, 200);
    let allowed = "access-control-allow-origin: tauri://localhost";
    assert!(status.headers.contains(allowed), "{}", status.headers);
    let preflight = format!("{app}access-control-request-method: POST\r\n");
    let load = hailstorm.request("OPTIONS", "simulation/load", &preflight, "");
    assert!(load.headers.contains(allowed), "{}", load.headers);
}

#[test]
fn says_what_it_is() {
    assert_eq!(
        Hailstorm::start(&[]).get("info").json(),
        json!({
            "name": "hailstorm",
            "version": env!("CARGO_PKG_VERSION"),
            "api": 1,
            "public_key": null,
            "downloads": [],
        })
    );
}

fn write(folder: &Path, file: &str, content: &str) {
    fs::write(folder.join(file), content).unwrap();
}

#[test]
fn offers_the_signed_programs_of_a_folder() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_str().unwrap();
    write(folder.path(), "minisign.pub", "the key");
    write(folder.path(), "windows-x86_64.exe", "a program");
    write(
        folder.path(),
        "windows-x86_64.exe.minisig",
        "its\nsignature\n",
    );

    let hailstorm = Hailstorm::start(&["--downloads", path]);
    let info = hailstorm.get("info").json();
    assert_eq!(info["public_key"], "the key");
    assert_eq!(
        info["downloads"],
        json!([{
            "platform": "windows-x86_64",
            "file": "windows-x86_64.exe",
            "size": 9,
            "signature": "its\nsignature\n",
        }])
    );
    let program = hailstorm.get("download/windows-x86_64.exe");
    assert_eq!((program.code, &program.body[..]), (200, &b"a program"[..]));
    assert_eq!(hailstorm.get("download/linux-x86_64").code, 404);

    // Without its signature no app would accept it.
    write(folder.path(), "linux-x86_64", "another program");
    let unsigned = command(&["--downloads", path]).output().unwrap();
    assert_eq!(unsigned.status.code(), Some(1));
    let error = String::from_utf8_lossy(&unsigned.stderr).into_owned();
    assert!(error.contains("linux-x86_64.minisig"), "{error}");
}
