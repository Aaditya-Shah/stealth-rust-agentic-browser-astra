//! The built-in provider catalog.
//!
//! Every entry names a real provider / gateway / local runtime and some of its
//! commonly-hosted models. Most of the ecosystem is OpenAI-compatible, so the
//! bulk of these share [`ApiStyle::OpenAI`]; Anthropic, Google Gemini and local
//! Ollama use their own wire formats.
//!
//! Base URLs point at each provider's documented API root (no trailing slash).
//! Where a provider is account- or region-scoped (Azure, Bedrock, Vertex,
//! Databricks, Cloudflare, Snowflake, watsonx, ...) the base URL carries an
//! obvious UPPER_CASE placeholder the user overrides via `ProviderConfig`.
//!
//! Note on the mega multi-vendor clouds: AWS Bedrock and Google Vertex host
//! many distinct foundation models that users pick individually, so they appear
//! here as one entry per model family. Native Bedrock uses AWS SigV4 + the
//! Converse API, which none of the four [`ApiStyle`]s speak; those entries are
//! catalogued for discovery and expect an OpenAI-compatible gateway endpoint
//! override (e.g. the bedrock-access-gateway project) to actually chat.

use crate::{ApiStyle, ProviderDef};
use std::sync::OnceLock;

use ApiStyle::{Anthropic, Google, Ollama, OpenAI};

fn def(
    id: &str,
    name: &str,
    api_style: ApiStyle,
    base_url: &str,
    env_key: &str,
    keyless: bool,
    models: &[&str],
) -> ProviderDef {
    ProviderDef {
        id: id.to_string(),
        name: name.to_string(),
        api_style,
        base_url: base_url.to_string(),
        models: models.iter().map(|s| s.to_string()).collect(),
        env_key: env_key.to_string(),
        keyless,
    }
}

/// Builds the full catalog once and caches it for the process lifetime.
pub(crate) fn catalog_impl() -> &'static [ProviderDef] {
    static CATALOG: OnceLock<Vec<ProviderDef>> = OnceLock::new();
    CATALOG.get_or_init(build).as_slice()
}

#[allow(clippy::too_many_lines)]
fn build() -> Vec<ProviderDef> {
    let mut v: Vec<ProviderDef> = Vec::new();

    // ---------------------------------------------------------------------
    // First-party frontier labs
    // ---------------------------------------------------------------------
    v.push(def("openai", "OpenAI", OpenAI, "https://api.openai.com/v1", "OPENAI_API_KEY", false,
        &["gpt-4o", "gpt-4o-mini", "gpt-4.1", "gpt-4.1-mini", "o3", "o4-mini", "o1", "gpt-3.5-turbo"]));
    v.push(def("anthropic", "Anthropic", Anthropic, "https://api.anthropic.com/v1", "ANTHROPIC_API_KEY", false,
        &["claude-opus-4-20250514", "claude-sonnet-4-20250514", "claude-3-7-sonnet-latest",
          "claude-3-5-sonnet-latest", "claude-3-5-haiku-latest", "claude-3-opus-latest"]));
    v.push(def("google-gemini", "Google Gemini", Google, "https://generativelanguage.googleapis.com/v1beta", "GOOGLE_API_KEY", false,
        &["gemini-2.5-pro", "gemini-2.5-flash", "gemini-2.0-flash", "gemini-1.5-pro", "gemini-1.5-flash"]));
    v.push(def("google-vertex-gemini", "Google Vertex AI (Gemini)", Google, "https://us-central1-aiplatform.googleapis.com/v1", "GOOGLE_VERTEX_API_KEY", false,
        &["gemini-2.0-flash-001", "gemini-1.5-pro-002", "gemini-1.5-flash-002"]));
    v.push(def("xai", "xAI (Grok)", OpenAI, "https://api.x.ai/v1", "XAI_API_KEY", false,
        &["grok-4", "grok-3", "grok-3-mini", "grok-2-1212", "grok-2-vision-1212"]));
    v.push(def("mistral", "Mistral AI", OpenAI, "https://api.mistral.ai/v1", "MISTRAL_API_KEY", false,
        &["mistral-large-latest", "mistral-small-latest", "ministral-8b-latest", "codestral-latest", "pixtral-large-latest"]));
    v.push(def("mistral-codestral", "Mistral Codestral", OpenAI, "https://codestral.mistral.ai/v1", "MISTRAL_API_KEY", false,
        &["codestral-latest"]));
    v.push(def("cohere", "Cohere", OpenAI, "https://api.cohere.ai/compatibility/v1", "COHERE_API_KEY", false,
        &["command-a-03-2025", "command-r-plus", "command-r", "command-r7b"]));
    v.push(def("deepseek", "DeepSeek", OpenAI, "https://api.deepseek.com", "DEEPSEEK_API_KEY", false,
        &["deepseek-chat", "deepseek-reasoner"]));
    v.push(def("ai21", "AI21 Labs", OpenAI, "https://api.ai21.com/studio/v1", "AI21_API_KEY", false,
        &["jamba-1.5-large", "jamba-1.5-mini"]));
    v.push(def("reka", "Reka AI", OpenAI, "https://api.reka.ai/v1", "REKA_API_KEY", false,
        &["reka-core", "reka-flash", "reka-edge"]));
    v.push(def("writer", "Writer (Palmyra)", OpenAI, "https://api.writer.com/v1", "WRITER_API_KEY", false,
        &["palmyra-x5", "palmyra-x-004"]));
    v.push(def("upstage", "Upstage (Solar)", OpenAI, "https://api.upstage.ai/v1/solar", "UPSTAGE_API_KEY", false,
        &["solar-pro", "solar-mini"]));
    v.push(def("meta-llama-api", "Meta Llama API", OpenAI, "https://api.llama.com/compat/v1", "LLAMA_API_KEY", false,
        &["Llama-4-Maverick-17B-128E-Instruct-FP8", "Llama-4-Scout-17B-16E-Instruct-FP8", "Llama-3.3-70B-Instruct"]));
    v.push(def("perplexity", "Perplexity", OpenAI, "https://api.perplexity.ai", "PERPLEXITY_API_KEY", false,
        &["sonar", "sonar-pro", "sonar-reasoning", "sonar-reasoning-pro"]));
    v.push(def("inception", "Inception Labs (Mercury)", OpenAI, "https://api.inceptionlabs.ai/v1", "INCEPTION_API_KEY", false,
        &["mercury-coder-small", "mercury-coder"]));

    // ---------------------------------------------------------------------
    // Fast inference clouds / serverless GPU
    // ---------------------------------------------------------------------
    v.push(def("groq", "Groq", OpenAI, "https://api.groq.com/openai/v1", "GROQ_API_KEY", false,
        &["llama-3.3-70b-versatile", "llama-3.1-8b-instant", "mixtral-8x7b-32768", "gemma2-9b-it", "deepseek-r1-distill-llama-70b"]));
    v.push(def("cerebras", "Cerebras", OpenAI, "https://api.cerebras.ai/v1", "CEREBRAS_API_KEY", false,
        &["llama-3.3-70b", "llama3.1-8b"]));
    v.push(def("sambanova", "SambaNova Cloud", OpenAI, "https://api.sambanova.ai/v1", "SAMBANOVA_API_KEY", false,
        &["Meta-Llama-3.3-70B-Instruct", "Meta-Llama-3.1-405B-Instruct", "Qwen2.5-72B-Instruct"]));
    v.push(def("together", "Together AI", OpenAI, "https://api.together.xyz/v1", "TOGETHER_API_KEY", false,
        &["meta-llama/Llama-3.3-70B-Instruct-Turbo", "meta-llama/Meta-Llama-3.1-405B-Instruct-Turbo",
          "mistralai/Mixtral-8x7B-Instruct-v0.1", "Qwen/Qwen2.5-72B-Instruct-Turbo", "deepseek-ai/DeepSeek-V3"]));
    v.push(def("fireworks", "Fireworks AI", OpenAI, "https://api.fireworks.ai/inference/v1", "FIREWORKS_API_KEY", false,
        &["accounts/fireworks/models/llama-v3p3-70b-instruct", "accounts/fireworks/models/deepseek-v3",
          "accounts/fireworks/models/qwen2p5-72b-instruct"]));
    v.push(def("deepinfra", "DeepInfra", OpenAI, "https://api.deepinfra.com/v1/openai", "DEEPINFRA_API_KEY", false,
        &["meta-llama/Meta-Llama-3.1-70B-Instruct", "mistralai/Mixtral-8x7B-Instruct-v0.1", "Qwen/Qwen2.5-72B-Instruct"]));
    v.push(def("hyperbolic", "Hyperbolic", OpenAI, "https://api.hyperbolic.xyz/v1", "HYPERBOLIC_API_KEY", false,
        &["meta-llama/Meta-Llama-3.1-70B-Instruct", "deepseek-ai/DeepSeek-V3", "Qwen/Qwen2.5-72B-Instruct"]));
    v.push(def("novita", "Novita AI", OpenAI, "https://api.novita.ai/v3/openai", "NOVITA_API_KEY", false,
        &["meta-llama/llama-3.3-70b-instruct", "deepseek/deepseek-v3", "qwen/qwen-2.5-72b-instruct"]));
    v.push(def("nebius", "Nebius AI Studio", OpenAI, "https://api.studio.nebius.ai/v1", "NEBIUS_API_KEY", false,
        &["meta-llama/Meta-Llama-3.1-70B-Instruct", "deepseek-ai/DeepSeek-V3", "Qwen/Qwen2.5-72B-Instruct"]));
    v.push(def("lambda", "Lambda Inference", OpenAI, "https://api.lambda.ai/v1", "LAMBDA_API_KEY", false,
        &["llama3.3-70b-instruct-fp8", "deepseek-v3-0324", "qwen25-coder-32b-instruct"]));
    v.push(def("kluster", "Kluster AI", OpenAI, "https://api.kluster.ai/v1", "KLUSTER_API_KEY", false,
        &["klusterai/Meta-Llama-3.3-70B-Instruct-Turbo", "deepseek-ai/DeepSeek-V3"]));
    v.push(def("baseten", "Baseten", OpenAI, "https://inference.baseten.co/v1", "BASETEN_API_KEY", false,
        &["deepseek-ai/DeepSeek-V3", "meta-llama/Llama-3.3-70B-Instruct"]));
    v.push(def("runpod", "RunPod", OpenAI, "https://api.runpod.ai/v2", "RUNPOD_API_KEY", false,
        &["llama-3.3-70b-instruct"]));
    v.push(def("featherless", "Featherless AI", OpenAI, "https://api.featherless.ai/v1", "FEATHERLESS_API_KEY", false,
        &["meta-llama/Meta-Llama-3.1-8B-Instruct", "Qwen/Qwen2.5-72B-Instruct"]));
    v.push(def("friendli", "FriendliAI", OpenAI, "https://api.friendli.ai/serverless/v1", "FRIENDLI_TOKEN", false,
        &["meta-llama-3.3-70b-instruct", "deepseek-r1"]));
    v.push(def("targon", "Targon", OpenAI, "https://api.targon.com/v1", "TARGON_API_KEY", false,
        &["deepseek-ai/DeepSeek-V3", "meta-llama/Llama-3.3-70B-Instruct"]));
    v.push(def("inference-net", "Inference.net", OpenAI, "https://api.inference.net/v1", "INFERENCE_API_KEY", false,
        &["meta-llama/llama-3.3-70b-instruct/fp-8"]));
    v.push(def("chutes", "Chutes AI", OpenAI, "https://llm.chutes.ai/v1", "CHUTES_API_KEY", false,
        &["deepseek-ai/DeepSeek-V3-0324", "Qwen/Qwen2.5-72B-Instruct"]));
    v.push(def("parasail", "Parasail", OpenAI, "https://api.parasail.io/v1", "PARASAIL_API_KEY", false,
        &["parasail-deepseek-r1"]));
    v.push(def("avian", "Avian", OpenAI, "https://api.avian.io/v1", "AVIAN_API_KEY", false,
        &["Meta-Llama-3.3-70B-Instruct"]));
    v.push(def("predibase", "Predibase", OpenAI, "https://serving.app.predibase.com/v1", "PREDIBASE_API_KEY", false,
        &["solar-1-mini-chat-240612", "llama-3-1-8b-instruct"]));
    v.push(def("nscale", "nscale", OpenAI, "https://inference.api.nscale.com/v1", "NSCALE_API_KEY", false,
        &["meta-llama/Llama-3.3-70B-Instruct", "Qwen/Qwen2.5-Coder-32B-Instruct"]));
    v.push(def("centml", "CentML", OpenAI, "https://api.centml.com/openai/v1", "CENTML_API_KEY", false,
        &["meta-llama/Llama-3.3-70B-Instruct", "deepseek-ai/DeepSeek-V3"]));
    v.push(def("gmi", "GMI Cloud", OpenAI, "https://api.gmi-serving.com/v1", "GMI_API_KEY", false,
        &["deepseek-ai/DeepSeek-R1", "meta-llama/Llama-3.3-70B-Instruct"]));
    v.push(def("lepton", "Lepton AI", OpenAI, "https://api.lepton.ai/api/v1", "LEPTON_API_KEY", false,
        &["llama3-1-70b", "mixtral-8x7b"]));
    v.push(def("nous", "Nous Research (Hermes)", OpenAI, "https://inference-api.nousresearch.com/v1", "NOUS_API_KEY", false,
        &["Hermes-3-Llama-3.1-70B", "Hermes-3-Llama-3.1-405B"]));
    v.push(def("galadriel", "Galadriel", OpenAI, "https://api.galadriel.com/v1", "GALADRIEL_API_KEY", false,
        &["llama3.1:70b", "llama3.1:8b"]));
    v.push(def("monsterapi", "MonsterAPI", OpenAI, "https://llm.monsterapi.ai/v1", "MONSTER_API_KEY", false,
        &["meta-llama/Meta-Llama-3.1-8B-Instruct"]));
    v.push(def("arliai", "ArliAI", OpenAI, "https://api.arliai.com/v1", "ARLIAI_API_KEY", false,
        &["Meta-Llama-3.1-8B-Instruct", "Mistral-Nemo-12B-Instruct-2407"]));
    v.push(def("synthetic", "Synthetic", OpenAI, "https://api.synthetic.new/v1", "SYNTHETIC_API_KEY", false,
        &["hf:meta-llama/Llama-3.3-70B-Instruct", "hf:deepseek-ai/DeepSeek-V3"]));
    v.push(def("venice", "Venice AI", OpenAI, "https://api.venice.ai/api/v1", "VENICE_API_KEY", false,
        &["llama-3.3-70b", "qwen-2.5-coder-32b"]));
    v.push(def("morph", "Morph", OpenAI, "https://api.morphllm.com/v1", "MORPH_API_KEY", false,
        &["morph-v3-large", "morph-v3-fast"]));

    // ---------------------------------------------------------------------
    // Hyperscaler / enterprise platforms
    // ---------------------------------------------------------------------
    v.push(def("azure-openai", "Azure OpenAI", OpenAI, "https://YOUR-RESOURCE.openai.azure.com/openai/v1", "AZURE_OPENAI_API_KEY", false,
        &["gpt-4o", "gpt-4o-mini", "gpt-4.1", "o3-mini"]));
    v.push(def("azure-ai-foundry", "Azure AI Foundry", OpenAI, "https://YOUR-RESOURCE.services.ai.azure.com/models", "AZURE_AI_API_KEY", false,
        &["Phi-4", "Mistral-large-2411", "Llama-3.3-70B-Instruct", "DeepSeek-R1"]));
    v.push(def("databricks", "Databricks", OpenAI, "https://YOUR-WORKSPACE.cloud.databricks.com/serving-endpoints", "DATABRICKS_TOKEN", false,
        &["databricks-meta-llama-3-3-70b-instruct", "databricks-dbrx-instruct", "databricks-claude-3-7-sonnet"]));
    v.push(def("snowflake", "Snowflake Cortex", OpenAI, "https://YOUR-ACCOUNT.snowflakecomputing.com/api/v2/cortex", "SNOWFLAKE_TOKEN", false,
        &["mistral-large2", "llama3.1-70b", "claude-3-5-sonnet"]));
    v.push(def("watsonx", "IBM watsonx.ai", OpenAI, "https://us-south.ml.cloud.ibm.com", "WATSONX_API_KEY", false,
        &["ibm/granite-3-8b-instruct", "meta-llama/llama-3-3-70b-instruct", "mistralai/mistral-large"]));
    v.push(def("cloudflare", "Cloudflare Workers AI", OpenAI, "https://api.cloudflare.com/client/v4/accounts/ACCOUNT_ID/ai/v1", "CLOUDFLARE_API_KEY", false,
        &["@cf/meta/llama-3.3-70b-instruct-fp8-fast", "@cf/mistral/mistral-7b-instruct-v0.1", "@cf/qwen/qwen2.5-coder-32b-instruct"]));
    v.push(def("nvidia", "NVIDIA NIM", OpenAI, "https://integrate.api.nvidia.com/v1", "NVIDIA_API_KEY", false,
        &["meta/llama-3.3-70b-instruct", "nvidia/llama-3.1-nemotron-70b-instruct", "mistralai/mixtral-8x22b-instruct-v0.1", "deepseek-ai/deepseek-r1"]));
    v.push(def("github-models", "GitHub Models", OpenAI, "https://models.github.ai/inference", "GITHUB_TOKEN", false,
        &["gpt-4o", "gpt-4o-mini", "Phi-3.5-MoE-instruct", "Mistral-large"]));
    v.push(def("github-copilot", "GitHub Copilot", OpenAI, "https://api.githubcopilot.com", "GITHUB_COPILOT_TOKEN", false,
        &["gpt-4o", "claude-3.5-sonnet", "o3-mini"]));
    v.push(def("huggingface", "Hugging Face Inference Providers", OpenAI, "https://router.huggingface.co/v1", "HF_TOKEN", false,
        &["meta-llama/Llama-3.3-70B-Instruct", "deepseek-ai/DeepSeek-V3", "Qwen/Qwen2.5-72B-Instruct"]));
    v.push(def("wandb", "Weights & Biases Inference", OpenAI, "https://api.inference.wandb.ai/v1", "WANDB_API_KEY", false,
        &["meta-llama/Llama-3.3-70B-Instruct", "deepseek-ai/DeepSeek-V3-0324"]));
    v.push(def("heroku", "Heroku Managed Inference", OpenAI, "https://us.inference.heroku.com/v1", "INFERENCE_KEY", false,
        &["claude-3-5-sonnet-latest", "claude-3-haiku"]));
    v.push(def("clarifai", "Clarifai", OpenAI, "https://api.clarifai.com/v2/ext/openai/v1", "CLARIFAI_PAT", false,
        &["https://clarifai.com/meta/Llama-3/models/Llama-3_3-70B-Instruct"]));
    v.push(def("vultr", "Vultr Serverless Inference", OpenAI, "https://api.vultrinference.com/v1", "VULTR_API_KEY", false,
        &["llama-3.3-70b-instruct-fp8", "deepseek-r1-distill-llama-70b"]));
    v.push(def("scaleway", "Scaleway Generative APIs", OpenAI, "https://api.scaleway.ai/v1", "SCW_SECRET_KEY", false,
        &["llama-3.3-70b-instruct", "mistral-nemo-instruct-2407", "qwen2.5-coder-32b-instruct"]));
    v.push(def("ovhcloud", "OVHcloud AI Endpoints", OpenAI, "https://oai.endpoints.kepler.ai.cloud.ovh.net/v1", "OVH_AI_ENDPOINTS_ACCESS_TOKEN", false,
        &["Meta-Llama-3_3-70B-Instruct", "Mixtral-8x7B-Instruct-v0.1"]));
    v.push(def("ionos", "IONOS AI Model Hub", OpenAI, "https://openai.inference.de-txl.ionos.com/v1", "IONOS_API_TOKEN", false,
        &["meta-llama/Llama-3.3-70B-Instruct", "mistralai/Mixtral-8x7B-Instruct-v0.1"]));
    v.push(def("digitalocean", "DigitalOcean GenAI (Gradient)", OpenAI, "https://inference.do-ai.run/v1", "DIGITALOCEAN_INFERENCE_KEY", false,
        &["llama3.3-70b-instruct", "deepseek-r1-distill-llama-70b"]));
    v.push(def("v0", "Vercel v0", OpenAI, "https://api.v0.dev/v1", "V0_API_KEY", false,
        &["v0-1.5-md", "v0-1.0-md"]));

    // ---------------------------------------------------------------------
    // Routers / aggregator gateways
    // ---------------------------------------------------------------------
    v.push(def("openrouter", "OpenRouter", OpenAI, "https://openrouter.ai/api/v1", "OPENROUTER_API_KEY", false,
        &["openai/gpt-4o", "anthropic/claude-3.5-sonnet", "google/gemini-2.0-flash-001",
          "meta-llama/llama-3.3-70b-instruct", "deepseek/deepseek-chat"]));
    v.push(def("vercel", "Vercel AI Gateway", OpenAI, "https://ai-gateway.vercel.sh/v1", "AI_GATEWAY_API_KEY", false,
        &["openai/gpt-4o", "anthropic/claude-3.5-sonnet", "xai/grok-3"]));
    v.push(def("requesty", "Requesty Router", OpenAI, "https://router.requesty.ai/v1", "REQUESTY_API_KEY", false,
        &["openai/gpt-4o", "anthropic/claude-3-5-sonnet"]));
    v.push(def("portkey", "Portkey Gateway", OpenAI, "https://api.portkey.ai/v1", "PORTKEY_API_KEY", false,
        &["gpt-4o", "claude-3-5-sonnet"]));
    v.push(def("helicone", "Helicone AI Gateway", OpenAI, "https://oai.helicone.ai/v1", "HELICONE_API_KEY", false,
        &["gpt-4o", "gpt-4o-mini"]));
    v.push(def("litellm", "LiteLLM Proxy", OpenAI, "http://localhost:4000/v1", "LITELLM_API_KEY", false,
        &["gpt-4o", "claude-3-5-sonnet"]));
    v.push(def("unify", "Unify", OpenAI, "https://api.unify.ai/v0", "UNIFY_API_KEY", false,
        &["gpt-4o@openai", "llama-3.3-70b-chat@together-ai"]));
    v.push(def("openpipe", "OpenPipe", OpenAI, "https://api.openpipe.ai/api/v1", "OPENPIPE_API_KEY", false,
        &["gpt-4o-mini", "mistral-7b"]));
    v.push(def("glama", "Glama Gateway", OpenAI, "https://glama.ai/api/gateway/openai/v1", "GLAMA_API_KEY", false,
        &["gpt-4o", "claude-3-5-sonnet"]));
    v.push(def("nanogpt", "NanoGPT", OpenAI, "https://nano-gpt.com/api/v1", "NANOGPT_API_KEY", false,
        &["chatgpt-4o-latest", "deepseek-v3"]));
    v.push(def("shuttleai", "ShuttleAI", OpenAI, "https://api.shuttleai.com/v1", "SHUTTLEAI_API_KEY", false,
        &["shuttle-3.5", "gpt-4o"]));
    v.push(def("langdb", "LangDB", OpenAI, "https://api.us-east-1.langdb.ai/v1", "LANGDB_API_KEY", false,
        &["gpt-4o", "claude-3-5-sonnet"]));
    v.push(def("braintrust", "Braintrust Proxy", OpenAI, "https://api.braintrust.dev/v1/proxy", "BRAINTRUST_API_KEY", false,
        &["gpt-4o", "claude-3-5-sonnet"]));
    v.push(def("cloudflare-gateway", "Cloudflare AI Gateway", OpenAI, "https://gateway.ai.cloudflare.com/v1/ACCOUNT/GATEWAY/compat", "CLOUDFLARE_API_KEY", false,
        &["openai/gpt-4o", "anthropic/claude-3-5-sonnet"]));
    v.push(def("aiml", "AI/ML API", OpenAI, "https://api.aimlapi.com/v1", "AIML_API_KEY", false,
        &["gpt-4o", "claude-3-5-sonnet-20241022", "meta-llama/Llama-3.3-70B-Instruct-Turbo"]));
    v.push(def("abacus", "Abacus.AI (RouteLLM)", OpenAI, "https://routellm.abacus.ai/v1", "ABACUS_API_KEY", false,
        &["route-llm", "gpt-4o"]));
    v.push(def("llmgateway", "LLMGateway", OpenAI, "https://api.llmgateway.io/v1", "LLMGATEWAY_API_KEY", false,
        &["gpt-4o", "claude-3-5-sonnet"]));
    v.push(def("cometapi", "CometAPI", OpenAI, "https://api.cometapi.com/v1", "COMETAPI_KEY", false,
        &["gpt-4o", "claude-3-7-sonnet", "gemini-2.0-flash"]));
    v.push(def("apipie", "APIpie", OpenAI, "https://apipie.ai/v1", "APIPIE_API_KEY", false,
        &["gpt-4o", "claude-3-5-sonnet"]));
    v.push(def("aihubmix", "AiHubMix", OpenAI, "https://aihubmix.com/v1", "AIHUBMIX_API_KEY", false,
        &["gpt-4o", "claude-3-5-sonnet"]));
    v.push(def("ai302", "302.AI", OpenAI, "https://api.302.ai/v1", "AI302_API_KEY", false,
        &["gpt-4o", "claude-3-5-sonnet", "deepseek-chat"]));
    v.push(def("ohmygpt", "OhMyGPT", OpenAI, "https://api.ohmygpt.com/v1", "OHMYGPT_API_KEY", false,
        &["gpt-4o", "claude-3-5-sonnet"]));
    v.push(def("deepbricks", "DeepBricks", OpenAI, "https://api.deepbricks.ai/v1", "DEEPBRICKS_API_KEY", false,
        &["gpt-4o", "gpt-4o-mini"]));
    v.push(def("thebai", "TheB.AI", OpenAI, "https://api.theb.ai/v1", "THEB_API_KEY", false,
        &["gpt-4o", "claude-3-5-sonnet"]));
    v.push(def("redpill", "RedPill", OpenAI, "https://api.red-pill.ai/v1", "REDPILL_API_KEY", false,
        &["gpt-4o", "claude-3-5-sonnet"]));
    v.push(def("electronhub", "ElectronHub", OpenAI, "https://api.electronhub.ai/v1", "ELECTRONHUB_API_KEY", false,
        &["gpt-4o", "claude-3-5-sonnet"]));
    v.push(def("poe", "Poe", OpenAI, "https://api.poe.com/v1", "POE_API_KEY", false,
        &["GPT-4o", "Claude-Sonnet-4", "Gemini-2.0-Flash"]));
    v.push(def("opencode-zen", "OpenCode Zen", OpenAI, "https://opencode.ai/zen/v1", "OPENCODE_API_KEY", false,
        &["claude-sonnet-4", "gpt-4o", "grok-code"]));

    // ---------------------------------------------------------------------
    // China / APAC / regional providers
    // ---------------------------------------------------------------------
    v.push(def("moonshot", "Moonshot AI (Kimi)", OpenAI, "https://api.moonshot.cn/v1", "MOONSHOT_API_KEY", false,
        &["moonshot-v1-8k", "moonshot-v1-32k", "moonshot-v1-128k", "kimi-latest"]));
    v.push(def("moonshot-global", "Moonshot AI (Global)", OpenAI, "https://api.moonshot.ai/v1", "MOONSHOT_API_KEY", false,
        &["kimi-k2-0711-preview", "moonshot-v1-8k"]));
    v.push(def("zhipu", "Zhipu AI (GLM)", OpenAI, "https://open.bigmodel.cn/api/paas/v4", "ZHIPUAI_API_KEY", false,
        &["glm-4-plus", "glm-4-air", "glm-4-flash", "glm-4v-plus"]));
    v.push(def("zai", "Z.ai (GLM Global)", OpenAI, "https://api.z.ai/api/paas/v4", "ZHIPUAI_API_KEY", false,
        &["glm-4.5", "glm-4.5-air"]));
    v.push(def("dashscope", "Alibaba DashScope (Qwen)", OpenAI, "https://dashscope.aliyuncs.com/compatible-mode/v1", "DASHSCOPE_API_KEY", false,
        &["qwen-max", "qwen-plus", "qwen-turbo", "qwen2.5-72b-instruct"]));
    v.push(def("dashscope-intl", "Alibaba DashScope (International)", OpenAI, "https://dashscope-intl.aliyuncs.com/compatible-mode/v1", "DASHSCOPE_API_KEY", false,
        &["qwen-max", "qwen-plus"]));
    v.push(def("baichuan", "Baichuan AI", OpenAI, "https://api.baichuan-ai.com/v1", "BAICHUAN_API_KEY", false,
        &["Baichuan4", "Baichuan3-Turbo"]));
    v.push(def("minimax", "MiniMax", OpenAI, "https://api.minimax.chat/v1", "MINIMAX_API_KEY", false,
        &["abab6.5s-chat", "MiniMax-Text-01"]));
    v.push(def("stepfun", "StepFun", OpenAI, "https://api.stepfun.com/v1", "STEPFUN_API_KEY", false,
        &["step-1-8k", "step-2-16k"]));
    v.push(def("yi", "01.AI (Yi)", OpenAI, "https://api.lingyiwanwu.com/v1", "YI_API_KEY", false,
        &["yi-large", "yi-medium", "yi-lightning"]));
    v.push(def("sensenova", "SenseNova", OpenAI, "https://api.sensenova.cn/compatible-mode/v1", "SENSENOVA_API_KEY", false,
        &["SenseChat-5"]));
    v.push(def("hunyuan", "Tencent Hunyuan", OpenAI, "https://api.hunyuan.cloud.tencent.com/v1", "HUNYUAN_API_KEY", false,
        &["hunyuan-turbo", "hunyuan-large"]));
    v.push(def("doubao", "ByteDance Doubao (Volcengine Ark)", OpenAI, "https://ark.cn-beijing.volces.com/api/v3", "ARK_API_KEY", false,
        &["doubao-pro-32k", "doubao-lite-4k"]));
    v.push(def("spark", "iFlytek Spark", OpenAI, "https://spark-api-open.xf-yun.com/v1", "SPARK_API_KEY", false,
        &["4.0Ultra", "generalv3.5"]));
    v.push(def("siliconflow", "SiliconFlow", OpenAI, "https://api.siliconflow.cn/v1", "SILICONFLOW_API_KEY", false,
        &["deepseek-ai/DeepSeek-V3", "Qwen/Qwen2.5-72B-Instruct"]));
    v.push(def("ppio", "PPIO", OpenAI, "https://api.ppinfra.com/v3/openai", "PPIO_API_KEY", false,
        &["deepseek/deepseek-v3", "meta-llama/llama-3.3-70b-instruct"]));
    v.push(def("gitee-ai", "Gitee AI", OpenAI, "https://ai.gitee.com/v1", "GITEE_AI_API_KEY", false,
        &["Qwen2.5-72B-Instruct", "DeepSeek-V3"]));
    v.push(def("infini", "Infini-AI (Infinigence)", OpenAI, "https://cloud.infini-ai.com/maas/v1", "INFINI_API_KEY", false,
        &["deepseek-v3", "qwen2.5-72b-instruct"]));
    v.push(def("modelscope", "ModelScope", OpenAI, "https://api-inference.modelscope.cn/v1", "MODELSCOPE_API_KEY", false,
        &["Qwen/Qwen2.5-72B-Instruct", "deepseek-ai/DeepSeek-V3"]));
    v.push(def("sarvam", "Sarvam AI", OpenAI, "https://api.sarvam.ai/v1", "SARVAM_API_KEY", false,
        &["sarvam-m"]));
    v.push(def("krutrim", "Ola Krutrim", OpenAI, "https://cloud.olakrutrim.com/v1", "KRUTRIM_API_KEY", false,
        &["Krutrim-spectre-v2", "Meta-Llama-3.3-70B-Instruct"]));
    v.push(def("twoai", "Two AI (SUTRA)", OpenAI, "https://api.two.ai/v2", "TWO_API_KEY", false,
        &["sutra-v2"]));
    v.push(def("yandex", "Yandex GPT", OpenAI, "https://llm.api.cloud.yandex.net/v1", "YANDEX_API_KEY", false,
        &["yandexgpt", "yandexgpt-lite"]));
    v.push(def("gigachat", "Sber GigaChat", OpenAI, "https://gigachat.devices.sberbank.ru/api/v1", "GIGACHAT_API_KEY", false,
        &["GigaChat", "GigaChat-Pro"]));

    // ---------------------------------------------------------------------
    // Local / self-hosted runtimes (keyless unless noted)
    // ---------------------------------------------------------------------
    v.push(def("ollama", "Ollama", Ollama, "http://localhost:11434", "", true,
        &["llama3.2", "llama3.1", "qwen2.5", "mistral", "gemma2", "phi3", "deepseek-r1"]));
    v.push(def("lmstudio", "LM Studio", OpenAI, "http://localhost:1234/v1", "", true,
        &["local-model", "llama-3.2-3b-instruct", "qwen2.5-7b-instruct"]));
    v.push(def("jan", "Jan", OpenAI, "http://localhost:1337/v1", "", true,
        &["llama3.2-3b-instruct", "mistral-7b-instruct"]));
    v.push(def("llamafile", "llamafile", OpenAI, "http://localhost:8080/v1", "", true,
        &["LLaMA_CPP"]));
    v.push(def("llamacpp", "llama.cpp server", OpenAI, "http://localhost:8080/v1", "", true,
        &["default"]));
    v.push(def("vllm", "vLLM", OpenAI, "http://localhost:8000/v1", "", true,
        &["meta-llama/Llama-3.3-70B-Instruct", "Qwen/Qwen2.5-7B-Instruct"]));
    v.push(def("localai", "LocalAI", OpenAI, "http://localhost:8080/v1", "", true,
        &["gpt-4", "llama-3.2-3b-instruct"]));
    v.push(def("koboldcpp", "KoboldCpp", OpenAI, "http://localhost:5001/v1", "", true,
        &["koboldcpp"]));
    v.push(def("oobabooga", "Text Generation WebUI", OpenAI, "http://localhost:5000/v1", "", true,
        &["default"]));
    v.push(def("tabbyapi", "TabbyAPI", OpenAI, "http://localhost:5000/v1", "", true,
        &["default"]));
    v.push(def("gpt4all", "GPT4All", OpenAI, "http://localhost:4891/v1", "", true,
        &["Llama 3 8B Instruct"]));
    v.push(def("cortex", "Cortex (Jan)", OpenAI, "http://localhost:39281/v1", "", true,
        &["llama3.2:3b-gguf", "qwen2.5:7b-gguf"]));
    v.push(def("ramalama", "RamaLama", OpenAI, "http://localhost:8080/v1", "", true,
        &["default"]));
    v.push(def("xinference", "Xinference", OpenAI, "http://localhost:9997/v1", "", true,
        &["qwen2.5-instruct", "llama-3.3-instruct"]));
    v.push(def("gpustack", "GPUStack", OpenAI, "http://localhost:80/v1", "GPUSTACK_API_KEY", false,
        &["llama-3.3-70b-instruct", "qwen2.5-72b-instruct"]));
    v.push(def("openllm", "OpenLLM (BentoML)", OpenAI, "http://localhost:3000/v1", "", true,
        &["meta-llama/Llama-3.2-3B-Instruct"]));
    v.push(def("mlx", "MLX Server (mlx-lm)", OpenAI, "http://localhost:8081/v1", "", true,
        &["mlx-community/Llama-3.3-70B-Instruct-4bit"]));
    v.push(def("sglang", "SGLang", OpenAI, "http://localhost:30000/v1", "", true,
        &["meta-llama/Llama-3.3-70B-Instruct"]));
    v.push(def("lorax", "LoRAX", OpenAI, "http://localhost:8080/v1", "", true,
        &["mistralai/Mistral-7B-Instruct-v0.3"]));
    v.push(def("aphrodite", "Aphrodite Engine", OpenAI, "http://localhost:2242/v1", "", true,
        &["meta-llama/Llama-3.3-70B-Instruct"]));
    v.push(def("tgi", "HF Text Generation Inference", OpenAI, "http://localhost:3000/v1", "", true,
        &["tgi"]));

    // ---------------------------------------------------------------------
    // AWS Bedrock foundation models (one entry per model family).
    // Claude on Bedrock speaks the Anthropic messages schema; the rest use the
    // OpenAI shape and expect a bedrock-access-gateway endpoint override.
    // ---------------------------------------------------------------------
    v.push(def("bedrock-claude-opus-4", "AWS Bedrock: Claude Opus 4", Anthropic, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["anthropic.claude-opus-4-20250514-v1:0"]));
    v.push(def("bedrock-claude-sonnet-4", "AWS Bedrock: Claude Sonnet 4", Anthropic, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["anthropic.claude-sonnet-4-20250514-v1:0"]));
    v.push(def("bedrock-claude-3-7-sonnet", "AWS Bedrock: Claude 3.7 Sonnet", Anthropic, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["anthropic.claude-3-7-sonnet-20250219-v1:0"]));
    v.push(def("bedrock-claude-3-5-sonnet", "AWS Bedrock: Claude 3.5 Sonnet", Anthropic, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["anthropic.claude-3-5-sonnet-20241022-v2:0"]));
    v.push(def("bedrock-claude-3-5-haiku", "AWS Bedrock: Claude 3.5 Haiku", Anthropic, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["anthropic.claude-3-5-haiku-20241022-v1:0"]));
    v.push(def("bedrock-claude-3-opus", "AWS Bedrock: Claude 3 Opus", Anthropic, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["anthropic.claude-3-opus-20240229-v1:0"]));
    v.push(def("bedrock-claude-3-haiku", "AWS Bedrock: Claude 3 Haiku", Anthropic, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["anthropic.claude-3-haiku-20240307-v1:0"]));
    v.push(def("bedrock-llama-3-3-70b", "AWS Bedrock: Llama 3.3 70B", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["meta.llama3-3-70b-instruct-v1:0"]));
    v.push(def("bedrock-llama-3-1-405b", "AWS Bedrock: Llama 3.1 405B", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["meta.llama3-1-405b-instruct-v1:0"]));
    v.push(def("bedrock-llama-3-1-70b", "AWS Bedrock: Llama 3.1 70B", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["meta.llama3-1-70b-instruct-v1:0"]));
    v.push(def("bedrock-llama-3-1-8b", "AWS Bedrock: Llama 3.1 8B", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["meta.llama3-1-8b-instruct-v1:0"]));
    v.push(def("bedrock-mistral-large", "AWS Bedrock: Mistral Large", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["mistral.mistral-large-2407-v1:0"]));
    v.push(def("bedrock-mixtral-8x7b", "AWS Bedrock: Mixtral 8x7B", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["mistral.mixtral-8x7b-instruct-v0:1"]));
    v.push(def("bedrock-mistral-7b", "AWS Bedrock: Mistral 7B", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["mistral.mistral-7b-instruct-v0:2"]));
    v.push(def("bedrock-nova-pro", "AWS Bedrock: Amazon Nova Pro", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["amazon.nova-pro-v1:0"]));
    v.push(def("bedrock-nova-lite", "AWS Bedrock: Amazon Nova Lite", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["amazon.nova-lite-v1:0"]));
    v.push(def("bedrock-nova-micro", "AWS Bedrock: Amazon Nova Micro", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["amazon.nova-micro-v1:0"]));
    v.push(def("bedrock-titan-text-premier", "AWS Bedrock: Titan Text Premier", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["amazon.titan-text-premier-v1:0"]));
    v.push(def("bedrock-command-r-plus", "AWS Bedrock: Command R+", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["cohere.command-r-plus-v1:0"]));
    v.push(def("bedrock-command-r", "AWS Bedrock: Command R", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["cohere.command-r-v1:0"]));
    v.push(def("bedrock-jamba-1-5-large", "AWS Bedrock: Jamba 1.5 Large", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["ai21.jamba-1-5-large-v1:0"]));
    v.push(def("bedrock-jamba-1-5-mini", "AWS Bedrock: Jamba 1.5 Mini", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["ai21.jamba-1-5-mini-v1:0"]));
    v.push(def("bedrock-deepseek-r1", "AWS Bedrock: DeepSeek-R1", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["deepseek.r1-v1:0"]));

    // ---------------------------------------------------------------------
    // Google Vertex AI Model Garden (OpenAI-compatible endpoint).
    // ---------------------------------------------------------------------
    v.push(def("vertex-claude-opus-4", "Vertex AI: Claude Opus 4", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["claude-opus-4@20250514"]));
    v.push(def("vertex-claude-sonnet-4", "Vertex AI: Claude Sonnet 4", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["claude-sonnet-4@20250514"]));
    v.push(def("vertex-claude-3-7-sonnet", "Vertex AI: Claude 3.7 Sonnet", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["claude-3-7-sonnet@20250219"]));
    v.push(def("vertex-claude-3-5-sonnet", "Vertex AI: Claude 3.5 Sonnet v2", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["claude-3-5-sonnet-v2@20241022"]));
    v.push(def("vertex-claude-3-5-haiku", "Vertex AI: Claude 3.5 Haiku", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["claude-3-5-haiku@20241022"]));
    v.push(def("vertex-llama-3-3-70b", "Vertex AI: Llama 3.3 70B", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["meta/llama-3.3-70b-instruct-maas"]));
    v.push(def("vertex-llama-3-1-405b", "Vertex AI: Llama 3.1 405B", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["meta/llama-3.1-405b-instruct-maas"]));
    v.push(def("vertex-llama-4-maverick", "Vertex AI: Llama 4 Maverick", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["meta/llama-4-maverick-17b-128e-instruct-maas"]));
    v.push(def("vertex-gemma-2-27b", "Vertex AI: Gemma 2 27B", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["google/gemma-2-27b-it"]));
    v.push(def("vertex-gemma-3-27b", "Vertex AI: Gemma 3 27B", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["google/gemma-3-27b-it"]));
    v.push(def("vertex-mistral-large", "Vertex AI: Mistral Large", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["mistral-large-2411"]));
    v.push(def("vertex-codestral", "Vertex AI: Codestral", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["codestral-2501"]));
    v.push(def("vertex-jamba-1-5-large", "Vertex AI: Jamba 1.5 Large", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["jamba-1.5-large"]));
    v.push(def("vertex-deepseek-r1", "Vertex AI: DeepSeek-R1", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["deepseek-ai/deepseek-r1-maas"]));
    v.push(def("vertex-qwen-3-235b", "Vertex AI: Qwen3 235B", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["qwen/qwen3-235b-a22b-instruct-2507-maas"]));

    // ---------------------------------------------------------------------
    // Azure AI Foundry hosted models (one entry per model).
    // ---------------------------------------------------------------------
    v.push(def("azure-gpt-4o", "Azure OpenAI: GPT-4o", OpenAI, "https://YOUR-RESOURCE.openai.azure.com/openai/v1", "AZURE_OPENAI_API_KEY", false,
        &["gpt-4o"]));
    v.push(def("azure-gpt-4o-mini", "Azure OpenAI: GPT-4o mini", OpenAI, "https://YOUR-RESOURCE.openai.azure.com/openai/v1", "AZURE_OPENAI_API_KEY", false,
        &["gpt-4o-mini"]));
    v.push(def("azure-gpt-4-1", "Azure OpenAI: GPT-4.1", OpenAI, "https://YOUR-RESOURCE.openai.azure.com/openai/v1", "AZURE_OPENAI_API_KEY", false,
        &["gpt-4.1"]));
    v.push(def("azure-o3-mini", "Azure OpenAI: o3-mini", OpenAI, "https://YOUR-RESOURCE.openai.azure.com/openai/v1", "AZURE_OPENAI_API_KEY", false,
        &["o3-mini"]));
    v.push(def("azure-o1", "Azure OpenAI: o1", OpenAI, "https://YOUR-RESOURCE.openai.azure.com/openai/v1", "AZURE_OPENAI_API_KEY", false,
        &["o1"]));
    v.push(def("azure-phi-4", "Azure AI Foundry: Phi-4", OpenAI, "https://YOUR-RESOURCE.services.ai.azure.com/models", "AZURE_AI_API_KEY", false,
        &["Phi-4"]));
    v.push(def("azure-phi-3-5-moe", "Azure AI Foundry: Phi-3.5-MoE", OpenAI, "https://YOUR-RESOURCE.services.ai.azure.com/models", "AZURE_AI_API_KEY", false,
        &["Phi-3.5-MoE-instruct"]));
    v.push(def("azure-mistral-large", "Azure AI Foundry: Mistral Large", OpenAI, "https://YOUR-RESOURCE.services.ai.azure.com/models", "AZURE_AI_API_KEY", false,
        &["Mistral-large-2411"]));
    v.push(def("azure-ministral-3b", "Azure AI Foundry: Ministral 3B", OpenAI, "https://YOUR-RESOURCE.services.ai.azure.com/models", "AZURE_AI_API_KEY", false,
        &["Ministral-3B"]));
    v.push(def("azure-llama-3-3-70b", "Azure AI Foundry: Llama 3.3 70B", OpenAI, "https://YOUR-RESOURCE.services.ai.azure.com/models", "AZURE_AI_API_KEY", false,
        &["Llama-3.3-70B-Instruct"]));
    v.push(def("azure-cohere-command-r-plus", "Azure AI Foundry: Command R+", OpenAI, "https://YOUR-RESOURCE.services.ai.azure.com/models", "AZURE_AI_API_KEY", false,
        &["Cohere-command-r-plus-08-2024"]));
    v.push(def("azure-jamba-1-5-large", "Azure AI Foundry: Jamba 1.5 Large", OpenAI, "https://YOUR-RESOURCE.services.ai.azure.com/models", "AZURE_AI_API_KEY", false,
        &["AI21-Jamba-1.5-Large"]));
    v.push(def("azure-deepseek-r1", "Azure AI Foundry: DeepSeek-R1", OpenAI, "https://YOUR-RESOURCE.services.ai.azure.com/models", "AZURE_AI_API_KEY", false,
        &["DeepSeek-R1"]));
    v.push(def("azure-deepseek-v3", "Azure AI Foundry: DeepSeek-V3", OpenAI, "https://YOUR-RESOURCE.services.ai.azure.com/models", "AZURE_AI_API_KEY", false,
        &["DeepSeek-V3-0324"]));
    v.push(def("azure-gpt-4-1-mini", "Azure OpenAI: GPT-4.1 mini", OpenAI, "https://YOUR-RESOURCE.openai.azure.com/openai/v1", "AZURE_OPENAI_API_KEY", false,
        &["gpt-4.1-mini"]));
    v.push(def("azure-o4-mini", "Azure OpenAI: o4-mini", OpenAI, "https://YOUR-RESOURCE.openai.azure.com/openai/v1", "AZURE_OPENAI_API_KEY", false,
        &["o4-mini"]));

    // ---------------------------------------------------------------------
    // Additional entries
    // ---------------------------------------------------------------------
    // More Bedrock model families.
    v.push(def("bedrock-llama-3-2-90b", "AWS Bedrock: Llama 3.2 90B", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["meta.llama3-2-90b-instruct-v1:0"]));
    v.push(def("bedrock-llama-3-2-11b", "AWS Bedrock: Llama 3.2 11B", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["meta.llama3-2-11b-instruct-v1:0"]));
    v.push(def("bedrock-llama-3-2-3b", "AWS Bedrock: Llama 3.2 3B", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["meta.llama3-2-3b-instruct-v1:0"]));
    v.push(def("bedrock-llama-3-2-1b", "AWS Bedrock: Llama 3.2 1B", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["meta.llama3-2-1b-instruct-v1:0"]));
    v.push(def("bedrock-nova-premier", "AWS Bedrock: Amazon Nova Premier", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["amazon.nova-premier-v1:0"]));
    v.push(def("bedrock-titan-text-express", "AWS Bedrock: Titan Text Express", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["amazon.titan-text-express-v1"]));
    v.push(def("bedrock-pixtral-large", "AWS Bedrock: Pixtral Large", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["mistral.pixtral-large-2502-v1:0"]));
    v.push(def("bedrock-command", "AWS Bedrock: Cohere Command", OpenAI, "https://bedrock-runtime.us-east-1.amazonaws.com", "AWS_BEARER_TOKEN_BEDROCK", false,
        &["cohere.command-text-v14"]));
    // More Vertex Model Garden entries.
    v.push(def("vertex-mistral-small", "Vertex AI: Mistral Small", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["mistral-small-2503"]));
    v.push(def("vertex-gemma-3-12b", "Vertex AI: Gemma 3 12B", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["google/gemma-3-12b-it"]));
    v.push(def("vertex-gemma-2-9b", "Vertex AI: Gemma 2 9B", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["google/gemma-2-9b-it"]));
    v.push(def("vertex-llama-4-scout", "Vertex AI: Llama 4 Scout", OpenAI, "https://us-central1-aiplatform.googleapis.com/v1/projects/PROJECT/locations/us-central1/endpoints/openapi", "GOOGLE_VERTEX_API_KEY", false,
        &["meta/llama-4-scout-17b-16e-instruct-maas"]));
    // More bittensor / serverless inference.
    v.push(def("nineteen", "Nineteen (Rayon Labs)", OpenAI, "https://api.nineteen.ai/v1", "NINETEEN_API_KEY", false,
        &["chat-llama-3-2-3b", "chat-llama-3-1-70b"]));
    // More local / self-hosted runtimes.
    v.push(def("mistral-rs", "mistral.rs server", OpenAI, "http://localhost:1234/v1", "", true,
        &["default"]));
    v.push(def("ipex-llm", "IPEX-LLM (Intel)", OpenAI, "http://localhost:8000/v1", "", true,
        &["default"]));
    v.push(def("nexa", "Nexa SDK", OpenAI, "http://localhost:8000/v1", "", true,
        &["default"]));

    v
}
