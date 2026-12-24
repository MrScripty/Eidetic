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

    pub async fn health_check(&self, config: &AiConfig) -> Result<BackendStatus, Error> {
        match self {
            Backend::LlamaCpp(b) => b.health_check(config).await,
            Backend::OpenRouter(b) => b.health_check(config).await,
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
    /// Tokens the served model's context holds, when the server states it.
    pub context_tokens: Option<usize>,
}

/// What a `/v1/models` entry says the served context holds. vLLM and OpenRouter
/// state it. The size a model was trained with is not what it is served with,
/// so llama.cpp's `n_ctx_train` is never used.
fn context_from_models(body: &serde_json::Value, model: &str) -> Option<usize> {
    let entry = body["data"]
        .as_array()?
        .iter()
        .find(|entry| entry["id"] == model)?;
    [
        &entry["max_model_len"],
        &entry["context_length"],
        &entry["meta"]["n_ctx"],
    ]
    .into_iter()
    .find_map(tokens)
}

/// What llama.cpp's `/props` says one request may use.
fn context_from_props(body: &serde_json::Value) -> Option<usize> {
    tokens(&body["default_generation_settings"]["n_ctx"])
}

fn tokens(value: &serde_json::Value) -> Option<usize> {
    value
        .as_u64()
        .filter(|tokens| *tokens > 0)
        .and_then(|tokens| usize::try_from(tokens).ok())
}

#[cfg(test)]
pub(crate) mod transport_tests;

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{context_from_models, context_from_props};

    #[test]
    fn a_context_size_is_only_what_the_server_states_it_serves() {
        let models = json!({"data": [
            {"id": "vllm", "max_model_len": 32768},
            {"id": "router", "context_length": 131072},
            {"id": "llama", "meta": {"n_ctx_train": 262144}},
            {"id": "zero", "context_length": 0}
        ]});
        for (model, size) in [
            ("vllm", Some(32768)),
            ("router", Some(131072)),
            ("llama", None),
            ("zero", None),
            ("missing", None),
        ] {
            assert_eq!(context_from_models(&models, model), size, "{model}");
        }
        let props = json!({"default_generation_settings": {"n_ctx": 8192}});
        assert_eq!(context_from_props(&props), Some(8192));
        assert_eq!(context_from_props(&json!({})), None);
    }
}
