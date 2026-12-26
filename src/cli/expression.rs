//! Compute the points of load curves, to draw them.

use crate::simulation::error::SimulationError;
use crate::simulation::shape::parse_shape_fun;
use axum::Json;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use super::simulation::ApiError;

/// Upper bound on the sampled points, so a request cannot allocate unbounded memory.
const MAX_RESOLUTION: u32 = 10_000;

#[derive(Deserialize)]
pub struct ComputeShapeReq {
    xmax: u32,
    resolution: u32,
    models: HashMap<String, String>,
}

#[derive(Serialize)]
pub struct ComputeShapeRes {
    x: Vec<u32>,
    y: HashMap<String, Vec<u32>>,
    /// Models whose expression could not be parsed, with the reason.
    errors: HashMap<String, String>,
}

pub async fn compute_shape(
    Json(payload): Json<ComputeShapeReq>,
) -> Result<Json<ComputeShapeRes>, ApiError> {
    if !(2..=MAX_RESOLUTION).contains(&payload.resolution) {
        return Err(ApiError::bad_request(
            "HAILSTORM:SHAPE:INVALID_RESOLUTION",
            format!("resolution must be between 2 and {MAX_RESOLUTION}"),
        ));
    }
    let step = payload.xmax as f64 / (payload.resolution - 1) as f64;
    let xs = (0..payload.resolution)
        .map(|idx| (step * idx as f64) as u32)
        .collect::<Vec<_>>();
    let mut y = HashMap::new();
    let mut errors = HashMap::new();
    for (name, expression) in payload.models {
        match evaluate_shape(&xs, expression) {
            Ok(ys) => {
                y.insert(name, ys);
            }
            Err(error) => {
                errors.insert(name, error.to_string());
            }
        }
    }
    Ok(Json(ComputeShapeRes { x: xs, y, errors }))
}

fn evaluate_shape(xs: &[u32], expression: String) -> Result<Vec<u32>, SimulationError> {
    let shape_fun = parse_shape_fun(expression)?;
    let res = xs.iter().map(|x| shape_fun(*x as f64) as u32).collect();
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(resolution: u32, models: &[(&str, &str)]) -> Json<ComputeShapeReq> {
        Json(ComputeShapeReq {
            xmax: 10,
            resolution,
            models: models
                .iter()
                .map(|(name, expr)| (name.to_string(), expr.to_string()))
                .collect(),
        })
    }

    #[actix::test]
    async fn reports_invalid_expressions_next_to_valid_shapes() {
        let Ok(Json(res)) = compute_shape(request(3, &[("Bot", "2"), ("Broken", "10 *")])).await
        else {
            panic!("compute failed")
        };
        assert_eq!(res.x, vec![0, 5, 10]);
        assert_eq!(res.y["Bot"], vec![2, 2, 2]);
        assert!(res.errors.contains_key("Broken"));
        assert!(!res.y.contains_key("Broken"));
    }

    #[actix::test]
    async fn rejects_resolutions_outside_the_supported_range() {
        for resolution in [0, 1, MAX_RESOLUTION + 1] {
            assert!(
                compute_shape(request(resolution, &[])).await.is_err(),
                "resolution {resolution} must be rejected"
            );
        }
    }
}
