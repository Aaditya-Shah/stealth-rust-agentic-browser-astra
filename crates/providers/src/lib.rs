//! aster-providers: a catalog of AI providers (OpenAI, Anthropic, Google, Mistral, Groq, Ollama,
//! OpenRouter, ... 200+), a local store for per-provider API keys / endpoint overrides / model,
//! and a blocking chat client. Keys live in <data_dir>/providers.json (local only, never sent
//! anywhere but the provider's own endpoint).
//!
//! PUBLIC API CONTRACT — the app crate and the agent bridge code against these signatures. Add
//! items freely; do not change the signatures below.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod catalog;
mod chat;

/// How a provider's HTTP API is shaped. Most hosted providers are OpenAI-compatible.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ApiStyle {
    /// POST {base}/chat/completions, OpenAI JSON. Covers the large majority of providers.
    OpenAI,
    /// POST {base}/messages, Anthropic JSON + x-api-key header.
    Anthropic,
    /// Google Generative Language API (generateContent).
    Google,
    /// Local Ollama (POST {base}/api/chat), no key.
    Ollama,
}

/// A built-in provider definition (no secrets).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDef {
    pub id: String,
    pub name: String,
    pub api_style: ApiStyle,
    /// Default base URL (no trailing slash, no path beyond the API root).
    pub base_url: String,
    /// A few well-known model ids for the picker (not exhaustive).
    pub models: Vec<String>,
    /// Environment variable people usually keep this provider's key in (hint only).
    pub env_key: String,
    /// True if the provider needs no API key (e.g. a local runtime).
    pub keyless: bool,
}

/// The user's saved configuration for one provider.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderConfig {
    pub enabled: bool,
    /// Stored locally. Empty = not set.
    pub api_key: String,
    /// Overrides the built-in base_url when non-empty (for self-hosted / proxies).
    pub endpoint: String,
    /// Chosen model id; empty = provider's first model.
    pub model: String,
}

/// A provider as shown to the UI: definition + the user's config, secrets masked.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderView {
    #[serde(flatten)]
    pub def: ProviderDef,
    pub enabled: bool,
    pub configured: bool,
    /// e.g. "sk-…abcd" — never the full key.
    pub key_hint: String,
    pub endpoint: String,
    pub model: String,
    /// True for a user-added custom provider (removable).
    pub custom: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    /// "system" | "user" | "assistant"
    pub role: String,
    pub content: String,
}

/// The built-in catalog. Guaranteed to contain at least 200 providers.
pub fn catalog() -> &'static [ProviderDef] {
    catalog::catalog_impl()
}

/// On-disk shape of `providers.json`. Private: callers never see raw keys.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Store {
    /// Per-provider config, keyed by provider id (built-in or custom).
    configs: BTreeMap<String, ProviderConfig>,
    /// User-defined providers not present in the built-in catalog.
    custom: Vec<ProviderDef>,
}

pub struct Providers {
    path: PathBuf,
}

impl Providers {
    /// Opens <data_dir>/providers.json (created on first save).
    pub fn open(data_dir: &Path) -> Self {
        Providers { path: data_dir.join("providers.json") }
    }

    /// Every built-in provider plus any custom ones, merged with the user's config.
    pub fn list(&self) -> Vec<ProviderView> {
        let store = self.load();
        let mut out = Vec::with_capacity(catalog().len() + store.custom.len());
        for def in catalog() {
            let cfg = store.configs.get(&def.id).cloned().unwrap_or_default();
            out.push(make_view(def, &cfg, false));
        }
        for def in &store.custom {
            let cfg = store.configs.get(&def.id).cloned().unwrap_or_default();
            out.push(make_view(def, &cfg, true));
        }
        out
    }

    pub fn get(&self, id: &str) -> Option<ProviderView> {
        let store = self.load();
        let (def, custom) = resolve_def(&store, id)?;
        let cfg = store.configs.get(id).cloned().unwrap_or_default();
        Some(make_view(&def, &cfg, custom))
    }

    /// The raw stored config for a provider (including the key), for merging partial updates.
    /// Returns the default (all-empty) config when nothing is stored. Callers must not leak the
    /// key; this exists so a partial `set_config` can keep the existing key when one is omitted.
    pub fn config(&self, id: &str) -> ProviderConfig {
        self.load().configs.get(id).cloned().unwrap_or_default()
    }

    /// Sets api key / endpoint / model / enabled for a provider (built-in or custom).
    pub fn set_config(&mut self, id: &str, cfg: ProviderConfig) -> Result<(), String> {
        let mut store = self.load();
        if resolve_def(&store, id).is_none() {
            return Err(format!("unknown provider id: {id}"));
        }
        store.configs.insert(id.to_string(), cfg);
        self.save(&store)
    }

    /// Adds a user-defined provider. id must be unique and not collide with a built-in.
    pub fn add_custom(&mut self, def: ProviderDef, cfg: ProviderConfig) -> Result<(), String> {
        if def.id.trim().is_empty() {
            return Err("custom provider id must not be empty".into());
        }
        let mut store = self.load();
        if catalog().iter().any(|d| d.id == def.id) {
            return Err(format!("id collides with a built-in provider: {}", def.id));
        }
        if store.custom.iter().any(|d| d.id == def.id) {
            return Err(format!("custom provider already exists: {}", def.id));
        }
        let id = def.id.clone();
        store.custom.push(def);
        store.configs.insert(id, cfg);
        self.save(&store)
    }

    pub fn remove_custom(&mut self, id: &str) -> Result<(), String> {
        let mut store = self.load();
        let before = store.custom.len();
        store.custom.retain(|d| d.id != id);
        if store.custom.len() == before {
            return Err(format!("no such custom provider: {id}"));
        }
        store.configs.remove(id);
        self.save(&store)
    }

    /// Blocking chat call to a configured provider. Returns the assistant's text.
    /// Network-live; errors on a missing key, bad endpoint, or HTTP failure.
    pub fn chat(&self, id: &str, messages: &[ChatMessage]) -> Result<String, String> {
        let store = self.load();
        let (def, _custom) =
            resolve_def(&store, id).ok_or_else(|| format!("unknown provider id: {id}"))?;
        let cfg = store.configs.get(id).cloned().unwrap_or_default();

        let endpoint = if cfg.endpoint.is_empty() {
            def.base_url.clone()
        } else {
            cfg.endpoint.clone()
        };
        if endpoint.is_empty() {
            return Err(format!("no endpoint configured for provider {id}"));
        }
        let model = if cfg.model.is_empty() {
            def.models
                .first()
                .cloned()
                .ok_or_else(|| format!("no model configured for provider {id}"))?
        } else {
            cfg.model.clone()
        };
        if !def.keyless && cfg.api_key.is_empty() {
            return Err(format!("missing API key for provider {id}"));
        }
        if messages.is_empty() {
            return Err("no messages to send".into());
        }

        chat::execute(def.api_style, &endpoint, &cfg.api_key, &model, messages)
    }

    // --- private store helpers -------------------------------------------

    /// Reads the store, treating a missing or unreadable/corrupt file as empty
    /// so read paths never fail or panic.
    fn load(&self) -> Store {
        match std::fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
            Err(_) => Store::default(),
        }
    }

    /// Persists the store as pretty JSON, creating parent directories.
    fn save(&self, store: &Store) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("could not create data dir {}: {e}", parent.display()))?;
            }
        }
        let json = serde_json::to_vec_pretty(store).map_err(|e| format!("serialize failed: {e}"))?;
        std::fs::write(&self.path, json)
            .map_err(|e| format!("could not write {}: {e}", self.path.display()))
    }
}

/// Finds a provider definition by id (custom takes precedence), returning
/// `(def, is_custom)`.
fn resolve_def(store: &Store, id: &str) -> Option<(ProviderDef, bool)> {
    if let Some(d) = store.custom.iter().find(|d| d.id == id) {
        return Some((d.clone(), true));
    }
    catalog().iter().find(|d| d.id == id).map(|d| (d.clone(), false))
}

/// Builds the redacted UI view for a provider + its config.
fn make_view(def: &ProviderDef, cfg: &ProviderConfig, custom: bool) -> ProviderView {
    let configured = def.keyless || !cfg.api_key.is_empty();
    let endpoint = if cfg.endpoint.is_empty() {
        def.base_url.clone()
    } else {
        cfg.endpoint.clone()
    };
    let model = if cfg.model.is_empty() {
        def.models.first().cloned().unwrap_or_default()
    } else {
        cfg.model.clone()
    };
    ProviderView {
        def: def.clone(),
        enabled: cfg.enabled,
        configured,
        key_hint: mask_key(&cfg.api_key),
        endpoint,
        model,
        custom,
    }
}

/// Redacts an API key to a short hint (never the full key). Empty stays empty.
fn mask_key(key: &str) -> String {
    if key.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = key.chars().collect();
    if chars.len() <= 8 {
        return "…".to_string();
    }
    let head: String = chars.iter().take(3).collect();
    let tail: String = chars.iter().skip(chars.len() - 4).collect();
    format!("{head}…{tail}")
}

#[cfg(test)]
mod tests;
