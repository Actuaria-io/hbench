//! How each agent is pointed at a self-hosted, OpenAI-compatible model server (llama.cpp, vLLM, LM Studio…): what
//! New run and the `hbench run` wizard answer for "self-hosted".

use serde::Serialize;

/// The model name, env and options that point an agent at a server.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ServerSetup {
    /// Goes before the server's model id to make the agent's model name.
    pub model_prefix: &'static str,
    /// Env that takes the server's URL.
    pub base_url_env: &'static str,
    /// Whether that URL ends in `/v1`.
    pub v1: bool,
    pub api_key_env: &'static str,
    /// Agent options the server needs, as `(key, value)`.
    pub kwargs: &'static [(&'static str, &'static str)],
    /// The agent calls the model from this machine, not from the task's container.
    pub from_host: bool,
}

/// OpenAI's API, as most agents reach it: they take `openai/` off the model name themselves.
const OPENAI: ServerSetup = ServerSetup {
    model_prefix: "openai/",
    base_url_env: "OPENAI_BASE_URL",
    v1: true,
    api_key_env: "OPENAI_API_KEY",
    kwargs: &[],
    from_host: false,
};
/// How `agent` is pointed at a server, or `None` when it can't be: it runs no model, or only its maker's service.
pub fn server_setup(agent: &str) -> Option<ServerSetup> {
    Some(match agent {
        // claude-code speaks Anthropic's API, and sends its model name to a custom base URL as it is.
        "claude-code" => {
            ServerSetup { model_prefix: "", base_url_env: "ANTHROPIC_BASE_URL", v1: false, api_key_env: "ANTHROPIC_API_KEY", ..OPENAI }
        }
        "cline-cli" => ServerSetup { model_prefix: "openai:", ..OPENAI },
        "nemo-agent" => ServerSetup { kwargs: &[("llm_type", "openai")], ..OPENAI },
        "pi" => ServerSetup { kwargs: &[("model_api", "openai-completions")], ..OPENAI },
        "vibe" => ServerSetup { kwargs: &[("backend", "generic")], ..OPENAI },
        "terminus" | "terminus-1" | "terminus-2" | "computer-1" | "dspy-rlm" => ServerSetup { from_host: true, ..OPENAI },
        "oracle" | "nop" => return None,
        "gemini-cli" | "antigravity-cli" | "antigravity-sdk" => return None,
        "cursor-cli" | "copilot-cli" | "devin" | "cortex-code" | "rovodev-cli" | "muse-code" | "junie" | "fx" | "fx-dev" => return None,
        // kimi-cli is no longer maintained and exits at once; kimi-code takes only Kimi's own credentials.
        "kimi-cli" | "kimi-code" => return None,
        // deepseek-harness runs only the models its own catalog lists.
        "deepseek-harness" => return None,
        _ => OPENAI,
    })
}

impl ServerSetup {
    /// The agent's model name for the server's model `id`.
    pub fn model_name(&self, id: &str) -> String {
        format!("{}{id}", self.model_prefix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_agent_is_pointed_at_a_server_its_own_way() {
        let name = |agent: &str, id: &str| server_setup(agent).unwrap().model_name(id);
        assert_eq!(name("claude-code", "deepseek-v41-flash"), "deepseek-v41-flash");
        assert_eq!(name("claude-code", "mlx-community/Qwen3"), "mlx-community/Qwen3");
        assert_eq!(name("opencode", "deepseek-v41-flash"), "openai/deepseek-v41-flash");
        assert_eq!(name("cline-cli", "qwen3"), "openai:qwen3");
        let claude = server_setup("claude-code").unwrap();
        assert_eq!((claude.base_url_env, claude.v1, claude.api_key_env), ("ANTHROPIC_BASE_URL", false, "ANTHROPIC_API_KEY"));
        let codex = server_setup("codex").unwrap();
        assert_eq!((codex.base_url_env, codex.v1, codex.api_key_env, codex.from_host), ("OPENAI_BASE_URL", true, "OPENAI_API_KEY", false));
        assert!(server_setup("terminus-2").unwrap().from_host);
        assert_eq!(server_setup("nemo-agent").unwrap().kwargs, [("llm_type", "openai")]);
        for agent in ["oracle", "nop", "gemini-cli", "cursor-cli", "copilot-cli", "devin", "deepseek-harness"] {
            assert!(server_setup(agent).is_none(), "{agent}");
        }
    }

    #[test]
    fn every_agent_named_here_exists() {
        let known = crate::agents::agent_names();
        let named = "claude-code deepseek-harness cline-cli nemo-agent pi vibe terminus terminus-1 terminus-2 computer-1 dspy-rlm \
                     oracle nop gemini-cli antigravity-cli antigravity-sdk cursor-cli copilot-cli devin cortex-code rovodev-cli \
                     muse-code junie fx fx-dev kimi-cli kimi-code";
        for agent in named.split_whitespace() {
            assert!(known.contains(&agent), "{agent}");
        }
    }
}
