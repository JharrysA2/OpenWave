//! Resolución del videoclip oficial (Ola B). Stub compilable.

use std::sync::Arc;

use async_trait::async_trait;

use crate::contracts::VideoClipResolver;
use crate::security::{ApiResult, AppError};
use crate::state::ServiceRegistry;

fn no_impl<T>(op: &str) -> ApiResult<T> {
    Err(AppError::unimplemented(format!("videoclip.{op}")))
}

/// Resolver de videoclip oficial (de momento stub).
pub struct VideoclipResolver {
    #[allow(dead_code)]
    pub(crate) deps: Arc<ServiceRegistry>,
}

impl VideoclipResolver {
    pub fn new(deps: Arc<ServiceRegistry>) -> Self {
        Self { deps }
    }
}

#[async_trait]
impl VideoClipResolver for VideoclipResolver {
    async fn resolve_videoclip(
        &self,
        _video_id: &str,
        _use_cache: bool,
    ) -> ApiResult<Option<String>> {
        no_impl("resolve_videoclip")
    }
}
