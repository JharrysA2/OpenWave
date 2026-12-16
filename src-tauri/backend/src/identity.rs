//! Identidad de paquete sparse de Windows (Ola B). Stub con error controlado.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::contracts::IdentityService;
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;

fn no_impl<T>(op: &str) -> ApiResult<T> {
    Err(AppError::unimplemented(format!("identity.{op}")))
}

/// Gestor de identidad (de momento stub).
pub struct IdentityManager {
    #[allow(dead_code)]
    pub(crate) deps: Arc<ServiceRegistry>,
}

impl IdentityManager {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self { deps }
    }
}

#[async_trait]
impl IdentityService for IdentityManager {
    async fn status(&self, _force: bool) -> ApiResult<Value> {
        no_impl("status")
    }
    async fn repair(&self) -> ApiResult<Value> {
        no_impl("repair")
    }
}
