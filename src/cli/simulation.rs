//! Load, start and stop tests over HTTP.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::controller::actor::ControllerActor;
use crate::controller::message::{
    GetSimulationStatus, LoadSimulation, SimulationControlError, SimulationOutcome,
    SimulationPhase, SimulationStatus, StartSimulation, StopSimulation,
};
use crate::controller::model::simulation::{BotDef, SimulationDef};
use actix::{Addr, MailboxError};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
pub struct SimulationUser {
    pub model: String,
    pub shape: String,
}

impl From<SimulationUser> for BotDef {
    fn from(dto: SimulationUser) -> Self {
        Self::default().model(&dto.model).shape(&dto.shape)
    }
}

#[derive(Deserialize)]
pub struct LoadSimulationReqJson {
    pub users: Vec<SimulationUser>,
    pub script: String,
}

impl From<LoadSimulationReqJson> for SimulationDef {
    fn from(req: LoadSimulationReqJson) -> Self {
        Self::default()
            .bots(req.users.into_iter().map(Into::into).collect())
            .script(req.script)
    }
}

#[derive(Serialize)]
pub struct OperationResultJson {
    pub outcome: ActionOutcome,
}

#[derive(Serialize)]
pub enum ActionOutcome {
    #[serde(rename = "ok")]
    Ok,
}

#[derive(Serialize)]
pub struct LoadSimulationResJson {
    pub simulation_id: String,
}

#[derive(Serialize)]
pub struct AgentStatusJson {
    pub agent_id: u32,
    pub state: String,
    pub simulation_id: String,
    pub error: Option<String>,
    pub last_update_ms: u64,
}

#[derive(Serialize)]
pub struct SimulationStatusJson {
    pub outcome: String,
    pub simulation_id: Option<String>,
    pub start_ts_ms: Option<u64>,
    pub agents: Vec<AgentStatusJson>,
}

fn epoch_millis(ts: SystemTime) -> u64 {
    ts.duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

impl From<SimulationStatus> for SimulationStatusJson {
    fn from(status: SimulationStatus) -> Self {
        let outcome = match status.outcome() {
            SimulationOutcome::Idle => "idle",
            SimulationOutcome::Pending => "pending",
            SimulationOutcome::Ready => "ready",
            SimulationOutcome::Running => "running",
            SimulationOutcome::Failed => "failed",
        };
        Self {
            outcome: outcome.to_string(),
            start_ts_ms: match status.phase {
                SimulationPhase::Launched { start_ts } => Some(epoch_millis(start_ts)),
                _ => None,
            },
            simulation_id: status.simulation_id,
            agents: status
                .agents
                .into_iter()
                .map(|agent| AgentStatusJson {
                    agent_id: agent.agent_id,
                    state: agent.state.as_str_name().to_lowercase(),
                    simulation_id: agent.simulation_id,
                    error: agent.simulation_error,
                    last_update_ms: epoch_millis(agent.last_update),
                })
                .collect(),
        }
    }
}

/// Error body matching the hailstorm service responses.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorJson {
    error_code: &'static str,
    error_message: String,
}

pub struct ApiError(StatusCode, ErrorJson);

impl ApiError {
    pub fn bad_request(error_code: &'static str, error_message: String) -> Self {
        Self(
            StatusCode::BAD_REQUEST,
            ErrorJson {
                error_code,
                error_message,
            },
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(self.1)).into_response()
    }
}

impl From<SimulationControlError> for ApiError {
    fn from(error: SimulationControlError) -> Self {
        let (status, code) = match &error {
            SimulationControlError::InvalidSimulation(_) => {
                (StatusCode::BAD_REQUEST, "HAILSTORM:SIMULATION:INVALID")
            }
            SimulationControlError::NotLoaded => {
                (StatusCode::CONFLICT, "HAILSTORM:SIMULATION:NOT_LOADED")
            }
        };
        Self(
            status,
            ErrorJson {
                error_code: code,
                error_message: error.to_string(),
            },
        )
    }
}

impl From<MailboxError> for ApiError {
    fn from(error: MailboxError) -> Self {
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorJson {
                error_code: "COMMON:CORE:INTERNAL_ERROR",
                error_message: format!("Controller unavailable - {error}"),
            },
        )
    }
}

pub async fn load(
    Extension(controller): Extension<Addr<ControllerActor>>,
    Json(req): Json<LoadSimulationReqJson>,
) -> Result<Json<LoadSimulationResJson>, ApiError> {
    let simulation_id = controller.send(LoadSimulation::new(req.into())).await??;
    Ok(Json(LoadSimulationResJson { simulation_id }))
}

pub async fn start(
    Extension(controller): Extension<Addr<ControllerActor>>,
) -> Result<Json<OperationResultJson>, ApiError> {
    controller
        .send(StartSimulation::at(SystemTime::now()))
        .await??;
    Ok(Json(OperationResultJson {
        outcome: ActionOutcome::Ok,
    }))
}

pub async fn stop(
    Extension(controller): Extension<Addr<ControllerActor>>,
) -> Result<Json<OperationResultJson>, ApiError> {
    controller.send(StopSimulation).await?;
    Ok(Json(OperationResultJson {
        outcome: ActionOutcome::Ok,
    }))
}

pub async fn status(
    Extension(controller): Extension<Addr<ControllerActor>>,
) -> Result<Json<SimulationStatusJson>, ApiError> {
    Ok(Json(controller.send(GetSimulationStatus).await?.into()))
}
