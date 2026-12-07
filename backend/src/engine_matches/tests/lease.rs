use super::super::{Competitor, DiceMode, DuelFormat, SeriesConfig, SeriesEngines, dice, runner};
use crate::{engines::NeonGammonSnapshot, settings::EngineSnapshot};
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use sqlx::PgPool;
use std::{os::unix::fs::PermissionsExt, process::Stdio, time::Duration};
use tokio::{
    process::Command,
    time::{sleep, timeout},
};
use tower::ServiceExt;
use uuid::Uuid;

// Run both profile workers through begin_batch and then stall GNUbg inside
// the opening request. This leaves the GNUbg child and both NeonGammon
// workers owned by the game.

