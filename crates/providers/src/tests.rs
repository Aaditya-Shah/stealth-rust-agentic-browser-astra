use super::*;
use crate::chat;
use serde_json::json;
use std::collections::HashSet;

// ---------------------------------------------------------------------------
// Catalog
// ---------------------------------------------------------------------------

#[test]
fn catalog_has_at_least_200_entries() {
    assert!(
        catalog().len() >= 200,
        "catalog should have 200+ entries, has {}",
        catalog().len()
    );
}

#[test]
fn catalog_ids_are_unique() {
    let mut seen = HashSet::new();
    for d in catalog() {
        assert!(seen.insert(d.id.as_str()), "duplicate catalog id: {}", d.id);
    }
}

#[test]
fn catalog_entries_are_well_formed() {
    for d in catalog() {
        assert!(!d.id.trim().is_empty(), "empty id");
        assert!(!d.name.trim().is_empty(), "empty name for {}", d.id);
        assert!(!d.base_url.trim().is_empty(), "empty base_url for {}", d.id);
        assert!(!d.models.is_empty(), "no models for {}", d.id);
        assert!(
            !d.models.iter().any(|m| m.trim().is_empty()),
            "blank model id for {}",
            d.id
        );
        // Keyed providers must advertise an env var hint; keyless ones must not
        // require one.
        if d.keyless {
            assert!(d.env_key.is_empty(), "keyless {} should have no env_key", d.id);
        } else {
            assert!(!d.env_key.trim().is_empty(), "keyed {} needs an env_key", d.id);
        }
    }
}

#[test]
fn catalog_covers_the_major_providers() {
    let ids: HashSet<&str> = catalog().iter().map(|d| d.id.as_str()).collect();
    for want in [
        "openai", "anthropic", "google-gemini", "mistral", "cohere", "groq", "together",
        "fireworks", "openrouter", "perplexity", "deepseek", "xai", "ollama", "lmstudio",
        "azure-openai",
    ] {
        assert!(ids.contains(want), "catalog missing major provider {want}");
    }
}

#[test]
fn catalog_has_every_api_style() {
    let has = |s: ApiStyle| catalog().iter().any(|d| d.api_style == s);
    assert!(has(ApiStyle::OpenAI));
    assert!(has(ApiStyle::Anthropic));
    assert!(has(ApiStyle::Google));
    assert!(has(ApiStyle::Ollama));
}

#[test]
fn local_providers_are_keyless() {
    let ollama = catalog().iter().find(|d| d.id == "ollama").unwrap();
    assert!(ollama.keyless);
    assert_eq!(ollama.api_style, ApiStyle::Ollama);
    let lmstudio = catalog().iter().find(|d| d.id == "lmstudio").unwrap();
    assert!(lmstudio.keyless);
}

// ---------------------------------------------------------------------------
// Store round-trips
// ---------------------------------------------------------------------------

fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().expect("tempdir")
}

#[test]
fn config_round_trips_through_json() {
    let dir = tmp();
    // Use a nested path to prove parent dirs are created.
    let data_dir = dir.path().join("nested").join("data");
    {
        let mut p = Providers::open(&data_dir);
        let cfg = ProviderConfig {
            enabled: true,
            api_key: "sk-test-1234567890abcd".to_string(),
            endpoint: "https://proxy.example/v1".to_string(),
            model: "gpt-4o-mini".to_string(),
        };
        p.set_config("openai", cfg).expect("set_config");
    }
    assert!(data_dir.join("providers.json").exists());

    // Reopen fresh and confirm persistence.
    let p = Providers::open(&data_dir);
    let view = p.get("openai").expect("get openai");
    assert!(view.enabled);
    assert!(view.configured);
    assert_eq!(view.endpoint, "https://proxy.example/v1");
    assert_eq!(view.model, "gpt-4o-mini");
    // The raw key must never be surfaced.
    assert_ne!(view.key_hint, "sk-test-1234567890abcd");
    assert!(view.key_hint.starts_with("sk-"));
    assert!(view.key_hint.ends_with("abcd"));
    assert!(!view.key_hint.contains("test"));
}

#[test]
fn defaults_apply_when_no_config() {
    let dir = tmp();
    let p = Providers::open(dir.path());
    let view = p.get("openai").expect("openai present");
    let def = catalog().iter().find(|d| d.id == "openai").unwrap();
    assert_eq!(view.endpoint, def.base_url);
    assert_eq!(view.model, def.models[0]);
    assert!(!view.configured); // no key yet
    assert!(view.key_hint.is_empty());
    assert!(!view.custom);
}

#[test]
fn keyless_provider_is_configured_without_a_key() {
    let dir = tmp();
    let p = Providers::open(dir.path());
    let view = p.get("ollama").expect("ollama present");
    assert!(view.configured);
    assert!(view.key_hint.is_empty());
}

#[test]
fn set_config_rejects_unknown_id() {
    let dir = tmp();
    let mut p = Providers::open(dir.path());
    let err = p.set_config("no-such-provider", ProviderConfig::default());
    assert!(err.is_err());
}

#[test]
fn list_includes_catalog_and_custom() {
    let dir = tmp();
    let mut p = Providers::open(dir.path());
    let base = p.list().len();
    assert_eq!(base, catalog().len());

    let def = ProviderDef {
        id: "my-proxy".to_string(),
        name: "My Proxy".to_string(),
        api_style: ApiStyle::OpenAI,
        base_url: "http://localhost:9999/v1".to_string(),
        models: vec!["local".to_string()],
        env_key: "MY_PROXY_KEY".to_string(),
        keyless: false,
    };
    p.add_custom(def, ProviderConfig { api_key: "abcd1234efgh5678".into(), ..Default::default() })
        .expect("add_custom");

    assert_eq!(p.list().len(), base + 1);
    let v = p.get("my-proxy").expect("custom present");
    assert!(v.custom);
    assert!(v.configured);
}

#[test]
fn add_custom_rejects_builtin_collision_and_duplicates() {
    let dir = tmp();
    let mut p = Providers::open(dir.path());
    let collide = ProviderDef {
        id: "openai".to_string(),
        name: "Fake".to_string(),
        api_style: ApiStyle::OpenAI,
        base_url: "http://x/v1".to_string(),
        models: vec!["m".to_string()],
        env_key: "K".to_string(),
        keyless: false,
    };
    assert!(p.add_custom(collide, ProviderConfig::default()).is_err());

    let def = ProviderDef {
        id: "dup".to_string(),
        name: "Dup".to_string(),
        api_style: ApiStyle::OpenAI,
        base_url: "http://x/v1".to_string(),
        models: vec!["m".to_string()],
        env_key: "K".to_string(),
        keyless: false,
    };
    assert!(p.add_custom(def.clone(), ProviderConfig::default()).is_ok());
    assert!(p.add_custom(def, ProviderConfig::default()).is_err());
}

#[test]
fn remove_custom_round_trips() {
    let dir = tmp();
    let mut p = Providers::open(dir.path());
    let def = ProviderDef {
        id: "temp".to_string(),
        name: "Temp".to_string(),
        api_style: ApiStyle::OpenAI,
        base_url: "http://x/v1".to_string(),
        models: vec!["m".to_string()],
        env_key: "K".to_string(),
        keyless: false,
    };
    p.add_custom(def, ProviderConfig::default()).unwrap();
    assert!(p.get("temp").is_some());
    p.remove_custom("temp").unwrap();
    assert!(p.get("temp").is_none());
    // Removing again is an error.
    assert!(p.remove_custom("temp").is_err());
    // Cannot remove a built-in.
    assert!(p.remove_custom("openai").is_err());
}

// ---------------------------------------------------------------------------
// Key masking
// ---------------------------------------------------------------------------

#[test]
fn mask_key_behaviour() {
    assert_eq!(mask_key(""), "");
    assert_eq!(mask_key("short"), "…");
    assert_eq!(mask_key("12345678"), "…");
    assert_eq!(mask_key("sk-proj-abcdEFGH"), "sk-…EFGH");
}

// ---------------------------------------------------------------------------
// Body builders (pure, no network)
// ---------------------------------------------------------------------------

fn sample() -> Vec<ChatMessage> {
    vec![
        ChatMessage { role: "system".into(), content: "be terse".into() },
        ChatMessage { role: "user".into(), content: "hello".into() },
        ChatMessage { role: "assistant".into(), content: "hi".into() },
        ChatMessage { role: "user".into(), content: "again".into() },
    ]
}

#[test]
fn openai_body_shape() {
    let body = chat::build_openai_body("gpt-4o", &sample());
    assert_eq!(body["model"], "gpt-4o");
    assert_eq!(body["stream"], json!(false));
    let msgs = body["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 4);
    assert_eq!(msgs[0]["role"], "system");
    assert_eq!(msgs[0]["content"], "be terse");
    assert_eq!(msgs[3]["role"], "user");
}

#[test]
fn anthropic_body_hoists_system() {
    let body = chat::build_anthropic_body("claude-3-5-sonnet-latest", &sample());
    assert_eq!(body["model"], "claude-3-5-sonnet-latest");
    assert_eq!(body["system"], "be terse");
    assert!(body["max_tokens"].as_u64().unwrap() > 0);
    let msgs = body["messages"].as_array().unwrap();
    // System removed -> 3 messages, none with role "system".
    assert_eq!(msgs.len(), 3);
    assert!(msgs.iter().all(|m| m["role"] != "system"));
    assert_eq!(msgs[0]["role"], "user");
    assert_eq!(msgs[1]["role"], "assistant");
}

#[test]
fn anthropic_body_without_system_has_no_system_field() {
    let msgs = vec![ChatMessage { role: "user".into(), content: "yo".into() }];
    let body = chat::build_anthropic_body("claude-3-5-haiku-latest", &msgs);
    assert!(body.get("system").is_none());
}

#[test]
fn google_body_maps_roles_and_system() {
    let body = chat::build_google_body(&sample());
    assert_eq!(body["systemInstruction"]["parts"][0]["text"], "be terse");
    let contents = body["contents"].as_array().unwrap();
    assert_eq!(contents.len(), 3);
    assert_eq!(contents[0]["role"], "user");
    assert_eq!(contents[1]["role"], "model"); // assistant -> model
    assert_eq!(contents[0]["parts"][0]["text"], "hello");
}

#[test]
fn ollama_body_shape() {
    let body = chat::build_ollama_body("llama3.2", &sample());
    assert_eq!(body["model"], "llama3.2");
    assert_eq!(body["stream"], json!(false));
    assert_eq!(body["messages"].as_array().unwrap().len(), 4);
}

// ---------------------------------------------------------------------------
// Response parsers
// ---------------------------------------------------------------------------

#[test]
fn parse_openai_response() {
    let v = json!({ "choices": [ { "message": { "role": "assistant", "content": "answer" } } ] });
    assert_eq!(chat::parse_openai(&v).as_deref(), Some("answer"));
    assert_eq!(chat::parse_openai(&json!({})), None);
}

#[test]
fn parse_anthropic_response() {
    let v = json!({ "content": [ { "type": "text", "text": "a" }, { "type": "text", "text": "b" } ] });
    assert_eq!(chat::parse_anthropic(&v).as_deref(), Some("ab"));
}

#[test]
fn parse_google_response() {
    let v = json!({ "candidates": [ { "content": { "parts": [ { "text": "g1" }, { "text": "g2" } ] } } ] });
    assert_eq!(chat::parse_google(&v).as_deref(), Some("g1g2"));
}

#[test]
fn parse_ollama_response() {
    let v = json!({ "message": { "role": "assistant", "content": "local" } });
    assert_eq!(chat::parse_ollama(&v).as_deref(), Some("local"));
}

// ---------------------------------------------------------------------------
// chat() pre-flight validation (no network reached)
// ---------------------------------------------------------------------------

#[test]
fn chat_errors_on_missing_key_before_network() {
    let dir = tmp();
    let p = Providers::open(dir.path());
    let msgs = vec![ChatMessage { role: "user".into(), content: "hi".into() }];
    let err = p.chat("openai", &msgs).unwrap_err();
    assert!(err.contains("missing API key"), "got: {err}");
}

#[test]
fn chat_errors_on_unknown_provider() {
    let dir = tmp();
    let p = Providers::open(dir.path());
    let msgs = vec![ChatMessage { role: "user".into(), content: "hi".into() }];
    assert!(p.chat("nope", &msgs).unwrap_err().contains("unknown provider"));
}

#[test]
fn chat_errors_on_empty_messages_for_keyless() {
    let dir = tmp();
    let p = Providers::open(dir.path());
    let err = p.chat("ollama", &[]).unwrap_err();
    assert!(err.contains("no messages"), "got: {err}");
}
