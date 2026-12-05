#![forbid(unsafe_code)]
//! Cloudflare Email Sending REST API transport and transactional client for Laravel for Rust.
//!
//! Register [`CloudflareEmailServiceProvider`] in `src/app.rs` and set `MAIL_MAILER=cloudflare`,
//! `CLOUDFLARE_ACCOUNT_ID=...`, and `CLOUDFLARE_EMAIL_API_TOKEN=...` to route all Laravel
//! mailables through Cloudflare Email Sending
//! (`POST /client/v4/accounts/{account_id}/email/sending/send`).

pub mod client;
pub mod config;
pub mod transport;
pub mod types;

use laravel::config::mail::MailerConfig;
use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

pub use crate::client::CloudflareEmailClient;
pub use crate::config::{
    CloudflareEmailConfig, DEFAULT_CLOUDFLARE_API_BASE_URL, DEFAULT_CLOUDFLARE_EMAIL_TIMEOUT_SECS,
    MAX_CLOUDFLARE_EMAIL_TIMEOUT_SECS, MIN_CLOUDFLARE_EMAIL_TIMEOUT_SECS,
};
pub use crate::transport::CloudflareMailTransport;
pub use crate::types::{
    CloudflareApiErrorDetail, CloudflareEmailError, CloudflareEmailMessage, CloudflareEmailSender,
    CloudflareRecipients, CloudflareSendResult, CloudflareSendStatus,
};

/// Registers the `"cloudflare"` mail driver, `"cloudflare"` mailer definition, and
/// [`CloudflareEmailClient`] singleton.
pub struct CloudflareEmailServiceProvider;

impl ServiceProvider for CloudflareEmailServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
        let mailer_name = config
            .section::<CloudflareEmailConfig>()
            .normalized_mailer_name()
            .to_owned();
        config
            .mail
            .add_mailer(mailer_name, MailerConfig::custom("cloudflare"));
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(async |app| {
            let config = app.config().section::<CloudflareEmailConfig>().clone();
            Ok(CloudflareEmailClient::new(config))
        });

        app.mail().extend("cloudflare", async |app, _definition| {
            let client = app.resolve::<CloudflareEmailClient>().await?;
            Ok(CloudflareMailTransport::new((*client).clone()))
        });
    }
}
