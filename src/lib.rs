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
use laravel::mail::Address;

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
        let cf_config = config.section::<CloudflareEmailConfig>().clone();
        let mailer_name = cf_config.normalized_mailer_name().to_owned();
        config
            .mail
            .add_mailer(mailer_name, MailerConfig::custom("cloudflare"));

        // Propagate SPONSOR_EMAIL_FROM / SPONSOR_EMAIL_FROM_NAME into Laravel's default mail
        // sender when MAIL_FROM_ADDRESS / MAIL_FROM_NAME were not explicitly configured so the
        // Laravel mail transport honors the same sponsor fallback as CloudflareEmailClient.
        let has_mail_from_address = env
            .get::<String>("MAIL_FROM_ADDRESS")
            .is_some_and(|v| !v.trim().is_empty());
        let has_mail_from_name = env
            .get::<String>("MAIL_FROM_NAME")
            .is_some_and(|v| !v.trim().is_empty());

        let effective_address = if !has_mail_from_address
            && config.mail.from.email() == "hello@example.com"
            && !cf_config.from_address.trim().is_empty()
        {
            cf_config.from_address.trim().to_owned()
        } else {
            config.mail.from.email().to_owned()
        };

        let effective_name = if !has_mail_from_name {
            cf_config
                .default_from_name()
                .map(str::to_owned)
                .or_else(|| config.mail.from.name().map(str::to_owned))
        } else {
            config.mail.from.name().map(str::to_owned)
        };

        let mut updated_from = Address::new(effective_address);
        if let Some(name) = effective_name {
            updated_from = updated_from.with_name(name);
        }
        config.mail.from = updated_from;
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
