# laravel-rust-cloudflare-email

Cloudflare Email Sending REST API transport and transactional client for **Laravel for Rust** (`laravel-rust >= 0.2.0`).

## Features

- Native `laravel::mail::Transport` (`CloudflareMailTransport`) registered under the `"cloudflare"` driver — set `MAIL_MAILER=cloudflare` to deliver Laravel mailables through Cloudflare Email Sending (`POST /client/v4/accounts/{account_id}/email/sending/send`).
- Exact Cloudflare Email Sending JSON payload (`from: { address, name }`, `to`, `reply_to`, `subject`, `html`, `text`), `Authorization: Bearer <token>` authentication, redirect blocking (`Policy::none()`), and 15-second default timeout.
- Safe unconfigured behavior: `CloudflareEmailClient::send` returns `CloudflareSendStatus::Skipped` (no HTTP call) when `CLOUDFLARE_ACCOUNT_ID` or `CLOUDFLARE_EMAIL_API_TOKEN` is unset, while `send_strict` returns `CloudflareEmailError::InvalidConfig`.
- Compatible with both `CLOUDFLARE_API_BASE_URL=https://api.cloudflare.com/client/v4` (default) and origin-only `https://api.cloudflare.com`.
- Supports `MAIL_FROM_ADDRESS` / `SPONSOR_EMAIL_FROM`, `MAIL_FROM_NAME` / `SPONSOR_EMAIL_FROM_NAME`, and `SPONSOR_REPLY_TO` / `MAIL_REPLY_TO`.
- Redacted `Debug` implementations and `#![forbid(unsafe_code)]`.

## Install

```toml
[dependencies]
laravel-rust-cloudflare-email = { git = "https://github.com/kitze/laravel-rust-cloudflare-email", tag = "v0.2.0" }
```

Register `CloudflareEmailServiceProvider` in `src/app.rs`:

```rust
Application::configure()
    .with_providers(|providers| {
        providers.add(laravel_rust_cloudflare_email::CloudflareEmailServiceProvider);
    })
```

Then configure your environment:

```env
MAIL_MAILER=cloudflare
MAIL_FROM_ADDRESS=hi@kitze.io
MAIL_FROM_NAME="Kitze"
SPONSOR_REPLY_TO=hi@kitze.io
CLOUDFLARE_ACCOUNT_ID=0123456789abcdef0123456789abcdef
CLOUDFLARE_EMAIL_API_TOKEN=your-cloudflare-token
```

## Configuration

| Variable | Default | Notes |
| --- | --- | --- |
| `CLOUDFLARE_ACCOUNT_ID` | — | Cloudflare account ID for `/accounts/{account_id}/email/sending/send`. |
| `CLOUDFLARE_EMAIL_API_TOKEN` | — | Cloudflare Email Sending API token (`Authorization: Bearer`). |
| `CLOUDFLARE_API_BASE_URL` | `https://api.cloudflare.com/client/v4` | HTTPS API base URL (origin-only URLs automatically append `/client/v4`). |
| `MAIL_FROM_ADDRESS` / `SPONSOR_EMAIL_FROM` | — | Default sender email address. |
| `MAIL_FROM_NAME` / `SPONSOR_EMAIL_FROM_NAME` | — | Default sender display name. |
| `SPONSOR_REPLY_TO` / `MAIL_REPLY_TO` | — | Default Reply-To email address. |
| `CLOUDFLARE_EMAIL_ALLOW_INSECURE_API_URL` | `false` | Allow `http://` only for loopback hosts in local dev/tests. |
| `CLOUDFLARE_EMAIL_TIMEOUT_SECS` | `15` | Request timeout in seconds (`1..=120`). |
| `CLOUDFLARE_EMAIL_MAILER_NAME` | `cloudflare` | Mailer key registered automatically on `config.mail`. |

## License

MIT — see [LICENSE](LICENSE).
