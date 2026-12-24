pub(crate) mod chat;
pub(crate) mod llamacpp;
pub(crate) mod openrouter;
mod sse;

use serde::Serialize;

use crate::prompt_format::ChatPrompt;
use crate::state::{AiConfig, BackendType};
use eidetic_core::ai::backend::GenerateStream;
use eidetic_core::error::Error;

/// Unified backend that dispatches to the configured implementation.
pub(crate) enum Backend {
    LlamaCpp(llamacpp::LlamaCppBackend),
    OpenRouter(openrouter::OpenRouterBackend),
}

impl Backend {
    pub fn from_config(config: &AiConfig) -> Self {
        match config.backend_type {
            BackendType::LlamaCpp => Backend::LlamaCpp(llamacpp::LlamaCppBackend::new(config)),
            BackendType::OpenRouter => {
                Backend::OpenRouter(openrouter::OpenRouterBackend::new(config))
            }
        }
    }

    pub async fn generate(
        &self,
        prompt: &ChatPrompt,
        config: &AiConfig,
    ) -> Result<GenerateStream, Error> {
        match self {
            Backend::LlamaCpp(b) => b.generate(prompt, config).await,
            Backend::OpenRouter(b) => b.generate(prompt, config).await,
        }
    }

    /// Generate and collect the full response into a single string.
    pub async fn generate_full(
        &self,
        prompt: &ChatPrompt,
        config: &AiConfig,
    ) -> Result<String, Error> {
        use futures::StreamExt;
        let mut stream = self.generate(prompt, config).await?;
        let mut full = String::new();
        while let Some(item) = stream.next().await {
            full.push_str(&item?);
        }
        Ok(full)
    }

    /// Non-streaming generation with JSON mode — constrains the model to
    /// produce valid JSON output.  Used for structured extraction results.
    pub async fn generate_json(
        &self,
        prompt: &ChatPrompt,
        config: &AiConfig,
    ) -> Result<String, Error> {
        match self {
            Backend::LlamaCpp(b) => b.generate_json(prompt, config).await,
            Backend::OpenRouter(b) => b.generate_json(prompt, config).await,
        }
    }

    /// One whole reply that may hold tool calls.
    pub async fn chat(
        &self,
        request: &chat::ChatRequest<'_>,
        config: &AiConfig,
    ) -> Result<chat::ChatReply, chat::ChatError> {
        match self {
            Backend::LlamaCpp(b) => b.chat(request, config).await,
            Backend::OpenRouter(b) => b.chat(request, config).await,
        }
    }

    pub async fn tool_support(&self, config: &AiConfig) -> chat::ToolSupport {
        match self {
            Backend::LlamaCpp(b) => b.tool_support(config).await,
            Backend::OpenRouter(_) => chat::ToolSupport::Unknown,
        }
    }

    pub async fn health_check(&self) -> Result<BackendStatus, Error> {
        match self {
            Backend::LlamaCpp(b) => b.health_check().await,
            Backend::OpenRouter(b) => b.health_check().await,
        }
    }
}

/// Status of a backend connection.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct BackendStatus {
    pub connected: bool,
    pub model: String,
    pub backend_type: BackendType,
    pub message: String,
}

#[cfg(test)]
pub(crate) mod transport_tests;
