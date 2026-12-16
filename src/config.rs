use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_MODEL: &str = "gemini-3.8-flash";
pub const DEFAULT_SYSTEM_PROMPT: &str = "You are a helpful, concise assistant running on a Kobo Elipsa 2E e-reader. Keep answers clear, well-structured, and easy to read on an E-Ink screen.";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub api_key: String,
    #[serde(default = "default_model")]
    pub model: String,
    #[serde(default = "default_system_prompt")]
    pub system_prompt: String,
    #[serde(default = "default_max_output_tokens")]
    pub max_output_tokens: u32,
    #[serde(default = "default_temperature")]
    pub temperature: f32,
}

fn default_model() -> String {
    DEFAULT_MODEL.to_string()
}

fn default_system_prompt() -> String {
    DEFAULT_SYSTEM_PROMPT.to_string()
}

fn default_max_output_tokens() -> u32 {
    1024
}

fn default_temperature() -> f32 {
    0.7
}

impl Default for Config {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            model: default_model(),
            system_prompt: default_system_prompt(),
            max_output_tokens: default_max_output_tokens(),
            temperature: default_temperature(),
        }
    }
}

impl Config {
    /// Candidate config paths in priority order (local directory first, then Kobo onboard storage).
    pub fn candidate_paths() -> Vec<PathBuf> {
        vec![
            PathBuf::from("config.json"),
            PathBuf::from("/mnt/onboard/.adds/kobo-gemini/config.json"),
        ]
    }

    /// Loads config from `GEMINI_API_KEY` env var or the first existing `config.json`.
    pub fn load() -> Result<(Self, Option<PathBuf>)> {
        let env_key = std::env::var("GEMINI_API_KEY").ok().filter(|k| !k.trim().is_empty());

        for path in Self::candidate_paths() {
            if path.exists() {
                let raw = fs::read_to_string(&path)
                    .with_context(|| format!("Failed to read {}", path.display()))?;
                let mut cfg: Config = serde_json::from_str(&raw)
                    .with_context(|| format!("Failed to parse {}", path.display()))?;
                if let Some(key) = env_key {
                    cfg.api_key = key;
                }
                return Ok((cfg, Some(path)));
            }
        }

        let mut cfg = Config::default();
        if let Some(key) = env_key {
            cfg.api_key = key;
        }
        Ok((cfg, None))
    }

    /// Writes a template config file if none exists at `path`.
    pub fn write_template(path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let template = Config {
            api_key: "PASTE_YOUR_GEMINI_API_KEY_HERE".to_string(),
            ..Config::default()
        };
        let json = serde_json::to_string_pretty(&template)?;
        fs::write(path, json)?;
        Ok(())
    }
}
