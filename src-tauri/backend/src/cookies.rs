//! Gestión de cookies de YouTube (Ola B). Stub con error controlado.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::contracts::CookiesService;
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;

fn no_impl<T>(op: &str) -> ApiResult<T> {
    Err(AppError::unimplemented(format!("cookies.{op}")))
}

/// Gestor de `cookies.txt` (de momento stub).
pub struct CookiesManager {
    #[allow(dead_code)]
    pub(crate) deps: Arc<ServiceRegistry>,
}

impl CookiesManager {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self { deps }
    }
}

#[async_trait]
impl CookiesService for CookiesManager {
    async fn status(&self) -> ApiResult<Value> {
        no_impl("status")
    }
    async fn save(&self, _content: String) -> ApiResult<Value> {
        no_impl("save")
    }
    async fn check_saved(&self) -> ApiResult<Value> {
        no_impl("check_saved")
    }
    async fn delete(&self) -> ApiResult<Value> {
        no_impl("delete")
    }
    async fn cookie_file(&self) -> ApiResult<Option<PathBuf>> {
        no_impl("cookie_file")
    }
    async fn auth_variants(&self) -> ApiResult<Vec<Value>> {
        no_impl("auth_variants")
    }
}
