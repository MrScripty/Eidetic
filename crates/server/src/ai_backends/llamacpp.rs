use reqwest::{Client, RequestBuilder};

use crate::prompt_format::ChatPrompt;
use crate::state::{AiConfig, BackendType};
use eidetic_core::ai::backend::GenerateStream;
use eidetic_core::error::Error;

use super::BackendStatus;
use super::chat::{self, ChatError, ChatReply, ChatRequest, ToolSupport};

/// A server without `/props` may hold the request open instead of refusing it.
const PROPS_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

pub(crate) struct LlamaCppBackend {
    client: Client,
    base_url: String,
}

impl LlamaCppBackend {
    pub fn new(config: &AiConfig) -> Self {
        Self {
            client: Client::new(),
            base_url: config.base_url.trim_end_matches('/').to_owned(),
        }
    }

    pub async fn generate(
        &self,
        prompt: &ChatPrompt,
        config: &AiConfig,
    ) -> Result<GenerateStream, Error> {
        let model = self.effective_model(config).await?;
        let body = serde_json::json!({
            "model": model,
            "messages": [
                { "role": "system", "content": prompt.system },
                { "role": "user", "content": prompt.user }
            ],
            "stream": true,
            "temperature": config.temperature,
            "max_tokens": config.max_tokens,
        });

        let response = self
            .authorized(self.client.post(self.chat_completions_url()), config)
            .json(&body)
            .send()
            .await
            .map_err(|e| Error::AiBackend(format!("llama.cpp request failed: {e}")))?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_else(|_| "unknown".into());
            return Err(Error::AiBackend(format!(
                "llama.cpp returned {status}: {body}"
            )));
        }

        Ok(super::sse::tokens(response, "llama.cpp"))
    }

    pub async fn generate_json(
        &self,
        prompt: &ChatPrompt,
        config: &AiConfig,
    ) -> Result<String, Error> {
        let model = self.effective_model(config).await?;
        let body = serde_json::json!({
            "model": model,
            "messages": [
                { "role": "system", "content": prompt.system },
                { "role": "user", "content": prompt.user }
            ],
            "stream": false,
            "temperature": config.temperature,
            "max_tokens": config.max_tokens,
            "response_format": { "type": "json_object" },
        });

        let response = self
            .authorized(self.client.post(self.chat_completions_url()), config)
            .json(&body)
            .send()
            .await
            .map_err(|e| Error::AiBackend(format!("llama.cpp request failed: {e}")))?;

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_else(|_| "unknown".into());
            return Err(Error::AiBackend(format!(
                "llama.cpp returned {status}: {text}"
            )));
        }

        let value: serde_json::Value = response
            .json()
            .await
            .map_err(|e| Error::AiBackend(format!("llama.cpp response parse error: {e}")))?;

        Ok(value
            .get("choices")
            .and_then(|c| c.get(0))
            .and_then(|c| c.get("message"))
            .and_then(|m| m.get("content"))
            .and_then(|c| c.as_str())
            .unwrap_or("")
            .to_owned())
    }

    pub async fn chat(
        &self,
        request: &ChatRequest<'_>,
        config: &AiConfig,
    ) -> Result<ChatReply, ChatError> {
        let model = self
            .effective_model(config)
            .await
            .map_err(|error| ChatError::Unreachable(error.to_string()))?;
        let body = chat::body(request, &model, config);
        let post = self.client.post(self.chat_completions_url()).json(&body);
        chat::send(self.authorized(post, config)).await
    }

    /// Ask the server, trusting only what it states. An old or strict server
    /// that answers neither question is `Unknown`.
    pub async fn tool_support(&self, config: &AiConfig) -> ToolSupport {
        let Ok(model) = self.effective_model(config).await else {
            return ToolSupport::Unknown;
        };
        let ask = async |url: String| {
            let response = self.authorized(self.client.get(url), config).send().await;
            let response = response.ok().filter(|reply| reply.status().is_success())?;
            response.json::<serde_json::Value>().await.ok()
        };
        let stated = ask(self.models_url())
            .await
            .map_or(ToolSupport::Unknown, |body| {
                chat::support_from_models(&body, &model)
            });
        if stated != ToolSupport::Unknown {
            return stated;
        }
        self.props(config)
            .await
            .map_or(ToolSupport::Unknown, |body| chat::support_from_props(&body))
    }

    /// What llama.cpp says about itself. Other servers have no such page.
    async fn props(&self, config: &AiConfig) -> Option<serde_json::Value> {
        let root = self.base_url.trim_end_matches("/v1");
        let get = self.client.get(format!("{root}/props")).timeout(PROPS_WAIT);
        let reply = self.authorized(get, config).send().await.ok()?;
        reply.error_for_status().ok()?.json().await.ok()
    }

    pub async fn health_check(&self, config: &AiConfig) -> Result<BackendStatus, Error> {
        match self.client.get(self.models_url()).send().await {
            Ok(resp) if resp.status().is_success() => {
                let body: serde_json::Value = resp.json().await.unwrap_or(serde_json::Value::Null);
                let model = first_model_id(&body).unwrap_or_default();
                let served = match config.model.as_str() {
                    "" => &model,
                    auto if auto.eq_ignore_ascii_case("auto") => &model,
                    chosen => chosen,
                };
                let context_tokens = match super::context_from_models(&body, served) {
                    Some(tokens) => Some(tokens),
                    None => self
                        .props(config)
                        .await
                        .and_then(|props| super::context_from_props(&props)),
                };
                let message = if model.is_empty() {
                    "Connected to llama.cpp".to_owned()
                } else {
                    format!("Connected to llama.cpp, model {model}")
                };

                Ok(BackendStatus {
                    connected: true,
                    model,
                    backend_type: BackendType::LlamaCpp,
                    message,
                    context_tokens,
                })
            }
            Ok(resp) => Ok(BackendStatus {
                connected: false,
                model: String::new(),
                backend_type: BackendType::LlamaCpp,
                message: format!("llama.cpp returned {}", resp.status()),
                context_tokens: None,
            }),
            Err(e) => Ok(BackendStatus {
                connected: false,
                model: String::new(),
                backend_type: BackendType::LlamaCpp,
                message: format!("Cannot reach llama.cpp: {e}"),
                context_tokens: None,
            }),
        }
    }

    async fn effective_model(&self, config: &AiConfig) -> Result<String, Error> {
        if !config.model.is_empty() && !config.model.eq_ignore_ascii_case("auto") {
            return Ok(config.model.clone());
        }

        let response = self
            .client
            .get(self.models_url())
            .send()
            .await
            .map_err(|e| Error::AiBackend(format!("Cannot reach llama.cpp: {e}")))?;

        if !response.status().is_success() {
            return Err(Error::AiBackend(format!(
                "llama.cpp returned {}",
                response.status()
            )));
        }

        let body: serde_json::Value = response
            .json()
            .await
            .map_err(|e| Error::AiBackend(format!("Failed to parse llama.cpp models: {e}")))?;

        first_model_id(&body)
            .ok_or_else(|| Error::AiBackend("No models available in llama.cpp".into()))
    }

    fn authorized(&self, request: RequestBuilder, config: &AiConfig) -> RequestBuilder {
        match config.api_key.as_deref().filter(|key| !key.is_empty()) {
            Some(api_key) => request.bearer_auth(api_key),
            None => request,
        }
    }

    fn chat_completions_url(&self) -> String {
        format!("{}/chat/completions", self.base_url)
    }

    fn models_url(&self) -> String {
        format!("{}/models", self.base_url)
    }
}

fn first_model_id(body: &serde_json::Value) -> Option<String> {
    body.get("data")
        .and_then(|data| data.as_array())
        .and_then(|models| models.first())
        .and_then(|model| model.get("id"))
        .and_then(|id| id.as_str())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::first_model_id;

    #[test]
    fn first_model_id_reads_openai_compatible_model_list() {
        let body = json!({
            "data": [
                { "id": "local-model", "object": "model" }
            ]
        });

        assert_eq!(first_model_id(&body), Some("local-model".to_owned()));
    }
}
