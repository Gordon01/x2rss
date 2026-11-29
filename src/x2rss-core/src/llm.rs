use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::process::{Child, Command};

/// How to start `llama-server`.
#[derive(Debug, Clone)]
pub struct LlmConfig {
    /// `llama-server` executable.
    pub server: PathBuf,
    /// GGUF model file.
    pub model: PathBuf,
    pub threads: usize,
    /// Context size in tokens.
    pub context: usize,
}

/// LLM errors.
#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("failed to start {path}")]
    Spawn {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("llama-server exited before becoming ready ({0})")]
    Exited(std::process::ExitStatus),
    #[error("llama-server not ready after {0:?}")]
    StartTimeout(Duration),
    #[error("no free local port")]
    Port(#[source] std::io::Error),
    #[error(transparent)]
    Http(#[from] reqwest::Error),
    #[error("unexpected llama-server response: {0}")]
    Response(String),
}

const START_TIMEOUT: Duration = Duration::from_secs(300);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(600);

/// One chat request.
#[derive(Debug, Clone)]
pub struct ChatRequest {
    pub system: Option<String>,
    pub user: String,
    /// JSON schema constraining the output.
    pub schema: Option<Value>,
    pub temperature: f32,
    pub max_tokens: u32,
}

/// A running `llama-server` child process, stopped on drop.
pub struct LlamaServer {
    child: Child,
    base: String,
    http: reqwest::Client,
    model_name: String,
}

impl LlamaServer {
    /// Starts the server on a free local port and waits until it is ready.
    pub async fn start(config: &LlmConfig) -> Result<Self, LlmError> {
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map_err(LlmError::Port)?
            .port();
        let mut child = Command::new(&config.server)
            .arg("--model")
            .arg(&config.model)
            .args(["--threads", &config.threads.to_string()])
            .args(["--ctx-size", &config.context.to_string()])
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|source| LlmError::Spawn {
                path: config.server.clone(),
                source,
            })?;
        let base = format!("http://127.0.0.1:{port}");
        let http = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()?;

        let deadline = tokio::time::Instant::now() + START_TIMEOUT;
        loop {
            if let Some(status) = child.try_wait().ok().flatten() {
                return Err(LlmError::Exited(status));
            }
            let ready = http
                .get(format!("{base}/health"))
                .send()
                .await
                .is_ok_and(|r| r.status().is_success());
            if ready {
                break;
            }
            if tokio::time::Instant::now() > deadline {
                return Err(LlmError::StartTimeout(START_TIMEOUT));
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }

        let model_name = config
            .model
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(Self {
            child,
            base,
            http,
            model_name,
        })
    }

    /// Model file name without extension, stored alongside results.
    pub fn model_name(&self) -> &str {
        &self.model_name
    }

    /// Runs a chat completion with thinking disabled and returns the message text.
    pub async fn chat(&self, req: &ChatRequest) -> Result<String, LlmError> {
        let mut messages = Vec::new();
        if let Some(system) = &req.system {
            messages.push(json!({"role": "system", "content": system}));
        }
        messages.push(json!({"role": "user", "content": req.user}));
        let mut body = json!({
            "messages": messages,
            "temperature": req.temperature,
            "max_tokens": req.max_tokens,
            "chat_template_kwargs": {"enable_thinking": false},
        });
        if let Some(schema) = &req.schema {
            body["response_format"] =
                json!({"type": "json_schema", "json_schema": {"schema": schema}});
        }
        let text = self
            .http
            .post(format!("{}/v1/chat/completions", self.base))
            .header("content-type", "application/json")
            .body(body.to_string())
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        let resp: Value = serde_json::from_str(&text)
            .map_err(|_| LlmError::Response(text.chars().take(300).collect()))?;
        resp["choices"][0]["message"]["content"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| LlmError::Response(resp.to_string().chars().take(300).collect()))
    }

    /// Stops the server.
    pub async fn stop(mut self) {
        let _ = self.child.kill().await;
    }
}
