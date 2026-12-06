use std::fmt;
use std::sync::LazyLock;

use laravel::http::client::{Client, Response};
use serde::{Deserialize, Serialize};

use crate::config::CloudflareEmailConfig;
use crate::types::{
    CloudflareApiErrorDetail, CloudflareEmailError, CloudflareEmailMessage, CloudflareEmailSender,
    CloudflareRecipients, CloudflareSendResult,
};

static HTTP_CLIENT: LazyLock<Client> = LazyLock::new(Client::for_provider);

#[derive(Debug, Serialize)]
struct CloudflareWirePayload<'a> {
    from: CloudflareEmailSender,
    #[serde(skip_serializing_if = "Option::is_none")]
    html: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to: Option<&'a str>,
    subject: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<&'a str>,
    to: &'a CloudflareRecipients,
}

#[derive(Debug, Deserialize)]
struct CloudflareEnvelope {
    #[serde(default)]
    success: Option<bool>,
    #[serde(default)]
    result: Option<serde_json::Value>,
    #[serde(default)]
    errors: Vec<CloudflareApiErrorDetail>,
}

/// Async HTTP client for Cloudflare Email Sending REST API
/// (`POST /client/v4/accounts/{account_id}/email/sending/send`).
///
/// Uses `laravel::http::client::Client::for_provider()`, so redirects are disabled (matching
/// `redirect: 'error'`) and `laravel::http::client::fake()` works automatically in tests.
#[derive(Clone)]
pub struct CloudflareEmailClient {
    config: CloudflareEmailConfig,
}

impl fmt::Debug for CloudflareEmailClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CloudflareEmailClient")
            .field("config", &self.config)
            .finish()
    }
}

impl CloudflareEmailClient {
    #[must_use]
    pub fn new(config: CloudflareEmailConfig) -> Self {
        Self { config }
    }

    #[must_use]
    pub fn config(&self) -> &CloudflareEmailConfig {
        &self.config
    }

    /// Returns `true` when both `CLOUDFLARE_ACCOUNT_ID` and `CLOUDFLARE_EMAIL_API_TOKEN` are set.
    #[must_use]
    pub fn is_configured(&self) -> bool {
        self.config.is_configured()
    }

    /// Sends one transactional email through Cloudflare Email Sending.
    ///
    /// Matches `sendCloudflareEmail` in `cloudflare-email.ts`: when credentials are not configured
    /// (`!is_configured()`), logs and returns `Ok(CloudflareSendResult::skipped())` without making
    /// any network request.
    pub async fn send(
        &self,
        message: &CloudflareEmailMessage,
    ) -> Result<CloudflareSendResult, CloudflareEmailError> {
        if !self.config.is_configured() {
            let recipients = match &message.to {
                CloudflareRecipients::Single(_) => 1,
                CloudflareRecipients::Multiple(list) => list.len(),
            };
            tracing::warn!(
                recipients,
                "Cloudflare Email Sending not configured; skipping delivery"
            );
            return Ok(CloudflareSendResult::skipped());
        }
        self.send_configured(message).await
    }

    /// Sends one transactional email, returning [`CloudflareEmailError::InvalidConfig`] instead of
    /// skipping when Cloudflare credentials are missing.
    pub async fn send_strict(
        &self,
        message: &CloudflareEmailMessage,
    ) -> Result<CloudflareSendResult, CloudflareEmailError> {
        self.send_configured(message).await
    }

    async fn send_configured(
        &self,
        message: &CloudflareEmailMessage,
    ) -> Result<CloudflareSendResult, CloudflareEmailError> {
        if message.to.is_empty_or_blank() {
            return Err(CloudflareEmailError::InvalidRequest(
                "At least one non-empty recipient email is required.".into(),
            ));
        }
        if message.to.has_control_chars() {
            return Err(CloudflareEmailError::InvalidRequest(
                "Recipient addresses must not contain control characters.".into(),
            ));
        }
        if message.subject.bytes().any(|b| b.is_ascii_control()) {
            return Err(CloudflareEmailError::InvalidRequest(
                "Subject must not contain control characters.".into(),
            ));
        }

        let html = message.html.as_deref().filter(|s| !s.trim().is_empty());
        let text = message.text.as_deref().filter(|s| !s.trim().is_empty());
        if html.is_none() && text.is_none() {
            return Err(CloudflareEmailError::InvalidRequest(
                "Email must have an HTML or plain-text body.".into(),
            ));
        }

        let from = resolve_sender(message.from.as_ref(), &self.config)?;
        let reply_to = message
            .reply_to
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| self.config.default_reply_to());
        if let Some(reply) = reply_to
            && reply.bytes().any(|b| b.is_ascii_control())
        {
            return Err(CloudflareEmailError::InvalidRequest(
                "Reply-To address must not contain control characters.".into(),
            ));
        }

        let endpoint = self
            .config
            .send_endpoint()
            .map_err(CloudflareEmailError::InvalidConfig)?;
        let token = self
            .config
            .validated_api_token()
            .map_err(CloudflareEmailError::InvalidConfig)?;

        let payload = CloudflareWirePayload {
            from,
            html,
            reply_to,
            subject: &message.subject,
            text,
            to: &message.to,
        };

        let response = HTTP_CLIENT
            .post(&endpoint)
            .token(token)
            .timeout(self.config.timeout())
            .json(&payload)
            .send()
            .await
            .map_err(|err| CloudflareEmailError::Http(err.to_string()))?;

        parse_response(response)
    }
}

fn resolve_sender(
    override_sender: Option<&CloudflareEmailSender>,
    config: &CloudflareEmailConfig,
) -> Result<CloudflareEmailSender, CloudflareEmailError> {
    let mut sender = match override_sender {
        Some(s) => s.clone(),
        None => config.default_sender().ok_or_else(|| {
            CloudflareEmailError::InvalidConfig(
                "Sender address is not configured (set MAIL_FROM_ADDRESS / SPONSOR_EMAIL_FROM or pass message.from)."
                    .into(),
            )
        })?,
    };
    sender.address = sender.address.trim().to_owned();
    if sender.address.is_empty() || sender.address.bytes().any(|b| b.is_ascii_control()) {
        return Err(CloudflareEmailError::InvalidRequest(
            "Sender address must be non-empty and free of control characters.".into(),
        ));
    }
    sender.name = sender
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .or_else(|| config.default_from_name())
        .map(str::to_owned);
    if let Some(name) = &sender.name
        && name.bytes().any(|b| b.is_ascii_control())
    {
        return Err(CloudflareEmailError::InvalidRequest(
            "Sender display name must not contain control characters.".into(),
        ));
    }
    Ok(sender)
}

fn parse_response(response: Response) -> Result<CloudflareSendResult, CloudflareEmailError> {
    let status = response.status().as_u16();
    let body = response.text();
    let parsed = serde_json::from_str::<CloudflareEnvelope>(&body);

    if (200..300).contains(&status) {
        let env = parsed.map_err(|_| CloudflareEmailError::Api {
            status_code: status,
            message: format!("Unexpected non-JSON response: {}", truncate_body(&body, status)),
            errors: Vec::new(),
        })?;
        if env.success != Some(true) {
            let message = format_error_message(&env.errors, &body, status);
            return Err(CloudflareEmailError::Api {
                status_code: status,
                message,
                errors: env.errors,
            });
        }
        let message_id = env
            .result
            .as_ref()
            .and_then(|value| value.as_object())
            .and_then(|obj| {
                obj.get("message_id")
                    .and_then(serde_json::Value::as_str)
                    .or_else(|| obj.get("id").and_then(serde_json::Value::as_str))
            })
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty());
        return Ok(CloudflareSendResult::sent(message_id));
    }

    let (errors, message) = match parsed {
        Ok(env) => {
            let msg = format_error_message(&env.errors, &body, status);
            (env.errors, msg)
        }
        Err(_) => (Vec::new(), truncate_body(&body, status)),
    };

    Err(CloudflareEmailError::Api {
        status_code: status,
        message,
        errors,
    })
}

fn format_error_message(errors: &[CloudflareApiErrorDetail], body: &str, status: u16) -> String {
    if !errors.is_empty() {
        return errors
            .iter()
            .map(|e| match e.code {
                Some(code) => format!("[{code}] {}", e.message),
                None => e.message.clone(),
            })
            .collect::<Vec<_>>()
            .join("; ");
    }
    truncate_body(body, status)
}

fn truncate_body(body: &str, status: u16) -> String {
    const LIMIT: usize = 240;
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return format!("HTTP {status}");
    }
    if trimmed.chars().count() <= LIMIT {
        trimmed.to_owned()
    } else {
        let mut out: String = trimmed.chars().take(LIMIT).collect();
        out.push('…');
        out
    }
}
