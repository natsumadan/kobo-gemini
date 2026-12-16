use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;

use crate::config::Config;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Role {
    User,
    Model,
    /// Local-only status/welcome/error notice (never sent to the Gemini API).
    Notice,
}

impl Role {
    pub fn as_api_str(&self) -> Option<&'static str> {
        match self {
            Role::User => Some("user"),
            Role::Model => Some("model"),
            Role::Notice => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub role: Role,
    pub text: String,
}

#[derive(Debug, Serialize)]
struct GenerateContentRequest<'a> {
    #[serde(rename = "systemInstruction", skip_serializing_if = "Option::is_none")]
    system_instruction: Option<ApiContent<'a>>,
    contents: Vec<ApiContent<'a>>,
    #[serde(rename = "generationConfig")]
    generation_config: GenerationConfig,
}

#[derive(Debug, Serialize)]
struct ApiContent<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<&'a str>,
    parts: Vec<ApiPart<'a>>,
}

#[derive(Debug, Serialize)]
struct ApiPart<'a> {
    text: &'a str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GenerationConfig {
    temperature: f32,
    max_output_tokens: u32,
}

#[derive(Debug, Deserialize)]
struct GenerateContentResponse {
    #[serde(default)]
    candidates: Vec<Candidate>,
    error: Option<ApiError>,
}

#[derive(Debug, Deserialize)]
struct Candidate {
    content: Option<CandidateContent>,
    #[serde(rename = "finishReason")]
    finish_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CandidateContent {
    #[serde(default)]
    parts: Vec<ResponsePart>,
}

#[derive(Debug, Deserialize)]
struct ResponsePart {
    text: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiError {
    code: Option<u16>,
    message: Option<String>,
}

pub struct GeminiClient {
    agent: ureq::Agent,
    config: Config,
}

impl GeminiClient {
    pub fn new(config: Config) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(15))
            .timeout(Duration::from_secs(60))
            .build();
        Self { agent, config }
    }

    pub fn model(&self) -> &str {
        &self.config.model
    }

    pub fn has_api_key(&self) -> bool {
        let k = self.config.api_key.trim();
        !k.is_empty() && k != "PASTE_YOUR_GEMINI_API_KEY_HERE"
    }

    /// Sends the full conversation history to Gemini `generateContent` and returns the model reply.
    pub fn send_chat(&self, history: &[ChatMessage]) -> Result<String> {
        if !self.has_api_key() {
            return Err(anyhow!(
                "Missing Gemini API key. Set GEMINI_API_KEY or edit config.json."
            ));
        }

        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
            self.config.model
        );

        let payload = build_request_payload(&self.config, history);

        let response = self
            .agent
            .post(&url)
            .set("x-goog-api-key", self.config.api_key.trim())
            .set("Content-Type", "application/json")
            .send_json(&payload);

        match response {
            Ok(resp) => {
                let body: GenerateContentResponse = resp
                    .into_json()
                    .context("Failed to decode Gemini JSON response")?;
                extract_reply_text(&body)
            }
            Err(ureq::Error::Status(status, resp)) => {
                let raw = resp.into_string().unwrap_or_default();
                if let Ok(parsed) = serde_json::from_str::<GenerateContentResponse>(&raw) {
                    if let Some(err) = parsed.error {
                        return Err(anyhow!(
                            "Gemini API error ({}): {}",
                            err.code.unwrap_or(status),
                            err.message.unwrap_or_else(|| "Unknown error".to_string())
                        ));
                    }
                }
                Err(anyhow!("HTTP {} from Gemini API: {}", status, raw))
            }
            Err(ureq::Error::Transport(err)) => {
                Err(anyhow!("Network error (check Kobo Wi-Fi): {}", err))
            }
        }
    }
}

fn build_request_payload<'a>(
    config: &'a Config,
    history: &'a [ChatMessage],
) -> GenerateContentRequest<'a> {
    let system_instruction = if config.system_prompt.trim().is_empty() {
        None
    } else {
        Some(ApiContent {
            role: None,
            parts: vec![ApiPart {
                text: config.system_prompt.trim(),
            }],
        })
    };

    let mut contents: Vec<ApiContent<'a>> = history
        .iter()
        .filter_map(|msg| {
            msg.role.as_api_str().map(|role| ApiContent {
                role: Some(role),
                parts: vec![ApiPart { text: &msg.text }],
            })
        })
        .collect();

    // Keep the most recent 20 turns so payloads stay fast over Kobo Wi-Fi
    const MAX_API_TURNS: usize = 20;
    if contents.len() > MAX_API_TURNS {
        let drop_count = contents.len() - MAX_API_TURNS;
        contents.drain(..drop_count);
    }

    GenerateContentRequest {
        system_instruction,
        contents,
        generation_config: GenerationConfig {
            temperature: config.temperature,
            max_output_tokens: config.max_output_tokens,
        },
    }
}

fn extract_reply_text(resp: &GenerateContentResponse) -> Result<String> {
    if let Some(err) = &resp.error {
        return Err(anyhow!(
            "Gemini API error ({}): {}",
            err.code.unwrap_or(0),
            err.message.as_deref().unwrap_or("Unknown error")
        ));
    }

    let candidate = resp
        .candidates
        .first()
        .ok_or_else(|| anyhow!("Gemini returned no candidates"))?;

    let mut out = String::new();
    if let Some(content) = &candidate.content {
        for part in &content.parts {
            if let Some(text) = &part.text {
                out.push_str(text);
            }
        }
    }

    if out.trim().is_empty() {
        let reason = candidate.finish_reason.as_deref().unwrap_or("UNKNOWN");
        return Err(anyhow!("Empty response from Gemini (finishReason: {})", reason));
    }

    Ok(out.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_chat_request() {
        let cfg = Config {
            api_key: "test-key".into(),
            ..Config::default()
        };
        let history = vec![
            ChatMessage {
                role: Role::User,
                text: "Hello".into(),
            },
            ChatMessage {
                role: Role::Model,
                text: "Hi there!".into(),
            },
        ];
        let payload = build_request_payload(&cfg, &history);
        let json = serde_json::to_value(&payload).unwrap();
        assert_eq!(json["contents"][0]["role"], "user");
        assert_eq!(json["contents"][1]["role"], "model");
        assert!(json["systemInstruction"]["parts"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Kobo Elipsa 2E"));
    }

    #[test]
    fn parses_valid_response() {
        let raw = r#"{
            "candidates": [{
                "content": {
                    "parts": [{"text": "Hello from Gemini!"}]
                },
                "finishReason": "STOP"
            }]
        }"#;
        let parsed: GenerateContentResponse = serde_json::from_str(raw).unwrap();
        let reply = extract_reply_text(&parsed).unwrap();
        assert_eq!(reply, "Hello from Gemini!");
    }
}
