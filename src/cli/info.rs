//! What this program is, and the programs it offers to the apps that connect.

use super::Build;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use std::path::Path;
use std::{fs, io};
use tower_http::services::ServeDir;

/// Version of the HTTP API. Raise it when an app written for the previous one would stop working.
const API_VERSION: u32 = 1;

const PUBLIC_KEY: &str = "minisign.pub";
const SIGNATURE: &str = ".minisig";

#[derive(Clone, Serialize)]
struct Info {
    name: &'static str,
    version: &'static str,
    api: u32,
    /// Checks the signatures of the downloads.
    public_key: Option<String>,
    downloads: Vec<Download>,
}

#[derive(Clone, Serialize)]
struct Download {
    /// System and processor, as in `linux-x86_64`.
    platform: String,
    /// Name to ask for under `/hailstorm/download/`.
    file: String,
    size: u64,
    signature: String,
}

pub fn routes(build: Build, folder: Option<&Path>) -> io::Result<Router> {
    let mut info = Info {
        name: build.name,
        version: build.version,
        api: API_VERSION,
        public_key: None,
        downloads: Vec::new(),
    };
    let mut routes = Router::new();
    if let Some(folder) = folder {
        info.public_key = Some(read(&folder.join(PUBLIC_KEY))?);
        info.downloads = downloads(folder)?;
        routes = routes.nest_service("/hailstorm/download", ServeDir::new(folder));
    }
    Ok(routes.route("/hailstorm/info", get(|| async { Json(info) })))
}

/// A program without a signature is an error: no app would accept it, and nobody would know why.
fn downloads(folder: &Path) -> io::Result<Vec<Download>> {
    let mut downloads = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let file = entry.file_name().to_string_lossy().into_owned();
        if file == PUBLIC_KEY || file.ends_with(SIGNATURE) {
            continue;
        }
        downloads.push(Download {
            platform: file.trim_end_matches(".exe").to_string(),
            size: entry.metadata()?.len(),
            signature: read(&folder.join(format!("{file}{SIGNATURE}")))?,
            file,
        });
    }
    Ok(downloads)
}

fn read(path: &Path) -> io::Result<String> {
    fs::read_to_string(path)
        .map_err(|err| io::Error::new(err.kind(), format!("{}: {err}", path.display())))
}
