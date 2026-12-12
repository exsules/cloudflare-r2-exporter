use std::{net::SocketAddr, path::PathBuf, time::Duration};

use anyhow::{Context, Result, ensure};
use clap::{Parser, ValueEnum};
use reqwest::header::HeaderValue;

#[derive(Clone, Copy, ValueEnum)]
pub enum Format {
    Text,
    Json,
}

#[derive(Parser)]
#[command(version, about)]
pub struct Config {
    #[arg(long, env = "CLOUDFLARE_ACCOUNT_ID")]
    pub account_id: String,
    /// Prefer a file: command line arguments can be visible to other users.
    #[arg(
        long,
        env = "CLOUDFLARE_API_TOKEN",
        hide_env_values = true,
        conflicts_with = "api_token_file",
        required_unless_present = "api_token_file"
    )]
    api_token: Option<String>,
    #[arg(long, env = "CLOUDFLARE_API_TOKEN_FILE")]
    api_token_file: Option<PathBuf>,
    #[arg(
        long,
        env = "R2_EXPORTER_LISTEN_ADDRESS",
        default_value = "0.0.0.0:10492"
    )]
    pub listen_address: SocketAddr,
    /// Whole seconds (60–3600).
    #[arg(long, env="R2_EXPORTER_COLLECT_INTERVAL", default_value="60", value_parser=clap::value_parser!(i64).range(60..=3600))]
    pub collect_interval: i64,
    /// Whole seconds behind wall time (0–86400).
    #[arg(long, env="R2_EXPORTER_COLLECT_DELAY", default_value="300", value_parser=clap::value_parser!(i64).range(0..=86400))]
    pub collect_delay: i64,
    /// Whole seconds per attempt.
    #[arg(long, env="R2_EXPORTER_REQUEST_TIMEOUT", default_value="15", value_parser=clap::value_parser!(u64).range(1..=120))]
    request_timeout: u64,
    #[arg(long, env = "R2_EXPORTER_BUCKET_INCLUDE", value_delimiter = ',')]
    bucket_include: Vec<String>,
    #[arg(long, env = "R2_EXPORTER_BUCKET_EXCLUDE", value_delimiter = ',')]
    bucket_exclude: Vec<String>,
    #[arg(long, env = "R2_EXPORTER_LOG_LEVEL", default_value = "info")]
    pub log_level: tracing::Level,
    #[arg(
        long,
        env = "R2_EXPORTER_LOG_FORMAT",
        default_value = "text",
        value_enum
    )]
    pub log_format: Format,
}

impl Config {
    pub fn authorization(&self) -> Result<HeaderValue> {
        ensure!(
            self.account_id.len() == 32 && self.account_id.bytes().all(|b| b.is_ascii_hexdigit()),
            "account ID must be 32 hexadecimal characters"
        );
        for id in self.bucket_include.iter().chain(&self.bucket_exclude) {
            ensure!(
                valid_bucket(id),
                "filters must contain comma-separated bucket identifiers, without spaces"
            );
        }
        let token = match &self.api_token_file {
            Some(path) => std::fs::read_to_string(path).context("cannot read API token file")?,
            None => self
                .api_token
                .clone()
                .context("provide API token or token file")?,
        };
        let token = token.trim_end_matches(['\r', '\n']);
        ensure!(
            !token.is_empty() && token.bytes().all(|b| b.is_ascii_graphic()),
            "API token must be a nonempty single value without whitespace"
        );
        let mut header = HeaderValue::from_str(&format!("Bearer {token}"))?;
        header.set_sensitive(true);
        Ok(header)
    }
    pub fn timeout(&self) -> Duration {
        Duration::from_secs(self.request_timeout)
    }
    pub fn accepts(&self, bucket: &str) -> bool {
        (self.bucket_include.is_empty() || self.bucket_include.iter().any(|b| b == bucket))
            && !self.bucket_exclude.iter().any(|b| b == bucket)
    }
}

pub fn valid_bucket(s: &str) -> bool {
    let name = s
        .strip_prefix("eu_")
        .or_else(|| s.strip_prefix("fedramp_"))
        .or_else(|| s.strip_prefix("us_"))
        .unwrap_or(s);
    (3..=63).contains(&name.len())
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
