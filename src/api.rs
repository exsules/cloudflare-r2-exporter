use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};

use anyhow::{Result, ensure};
use jiff::Timestamp;
use reqwest::{
    StatusCode,
    header::{AUTHORIZATION, HeaderMap, RETRY_AFTER},
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};

use crate::{collect::Dataset, config::Config};

#[derive(Default, Clone)]
pub struct Requests {
    pub attempts: u64,
    pub failures: u64,
    pub limited: u64,
}

#[derive(Default)]
struct Budget {
    calls: VecDeque<Instant>,
    cooldown: Option<(Instant, Duration)>,
}
impl Budget {
    fn reserve(&mut self) -> Result<()> {
        let now = Instant::now();
        ensure!(
            !self
                .cooldown
                .is_some_and(|(start, wait)| now - start < wait),
            "Cloudflare cooldown active"
        );
        while self
            .calls
            .front()
            .is_some_and(|t| now - *t >= Duration::from_secs(300))
        {
            self.calls.pop_front();
        }
        ensure!(
            self.calls.len() < 270,
            "local five-minute request budget exhausted"
        );
        self.calls.push_back(now);
        Ok(())
    }

    fn defer(&mut self, delay: Duration) {
        let now = Instant::now();
        if self
            .cooldown
            .is_none_or(|(start, wait)| wait.saturating_sub(now - start) < delay)
        {
            self.cooldown = Some((now, delay));
        }
    }
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    account: String,
    budget: Arc<Mutex<Budget>>,
    pub(crate) endpoint: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    enabled: bool,
    pub max_page_size: usize,
    pub max_duration: i64,
    pub not_older_than: i64,
    available_fields: Vec<String>,
}
impl Settings {
    pub fn classes(&self) -> bool {
        self.available_fields
            .iter()
            .any(|f| f == "dimensions_storageClass")
    }
    pub fn limit(&self) -> usize {
        self.max_page_size.min(10_000)
    }
}

#[derive(Debug)]
enum Failure {
    Transient,
    Http(u16),
    Graphql,
    Invalid,
    Limited(Option<Duration>),
    Deferred(u16, Duration),
}

fn retry_after(headers: &HeaderMap, now: SystemTime) -> Option<Duration> {
    let value = headers.get(RETRY_AFTER)?.to_str().ok()?;
    if let Ok(seconds) = value.parse() {
        return Some(Duration::from_secs(seconds));
    }
    Some(
        httpdate::parse_http_date(value)
            .ok()?
            .duration_since(now)
            .unwrap_or_default(),
    )
}

fn account(mut body: Value) -> Result<Value, Failure> {
    if let Some(errors) = body
        .get("errors")
        .filter(|e| !e.is_null() && !e.as_array().is_some_and(Vec::is_empty))
    {
        if errors.as_array().is_some_and(|es| {
            es.iter().any(|e| {
                let msg = e["message"]
                    .as_str()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                msg.contains("rate limit") || msg.contains("too many requests") || e["code"] == 429
            })
        }) {
            return Err(Failure::Limited(None));
        }
        return Err(Failure::Graphql);
    }
    let accounts = body
        .pointer_mut("/data/viewer/accounts")
        .and_then(Value::as_array_mut)
        .ok_or(Failure::Invalid)?;
    if accounts.len() != 1 || !accounts[0].is_object() {
        return Err(Failure::Invalid);
    }
    Ok(accounts.pop().unwrap())
}

impl Client {
    pub fn new(config: &Config) -> Result<Self> {
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, config.authorization()?);
        let http = reqwest::Client::builder()
            .default_headers(headers)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .user_agent(concat!(
                env!("CARGO_PKG_NAME"),
                "/",
                env!("CARGO_PKG_VERSION")
            ))
            .timeout(config.timeout())
            .build()?;
        Ok(Self {
            http,
            account: config.account_id.clone(),
            budget: Arc::default(),
            endpoint: "https://api.cloudflare.com/client/v4/graphql".into(),
        })
    }

    async fn attempt(&self, body: &Value) -> Result<Value, Failure> {
        let mut response = self
            .http
            .post(&self.endpoint)
            .json(body)
            .send()
            .await
            .map_err(|_| Failure::Transient)?;
        let status = response.status();
        let wait = retry_after(response.headers(), SystemTime::now());
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(Failure::Limited(wait));
        }
        if !status.is_success() {
            if let Some(delay) = wait {
                return Err(Failure::Deferred(status.as_u16(), delay));
            }
            return Err(Failure::Http(status.as_u16()));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Failure::Transient)? {
            if bytes.len() + chunk.len() > 8 * 1024 * 1024 {
                return Err(Failure::Invalid);
            }
            bytes.extend_from_slice(&chunk);
        }
        match account(serde_json::from_slice(&bytes).map_err(|_| Failure::Invalid)?) {
            Err(Failure::Limited(_)) => Err(Failure::Limited(wait)),
            other => other,
        }
    }

    async fn request(&self, stats: &mut Requests, body: Value) -> Result<Value> {
        for retry in 0..3 {
            self.budget.lock().unwrap().reserve()?;
            stats.attempts += 1;
            let error = match self.attempt(&body).await {
                Ok(v) => return Ok(v),
                Err(e) => e,
            };
            stats.failures += 1;
            let delay = match error {
                Failure::Limited(wait) => {
                    stats.limited += 1;
                    Some(wait.unwrap_or(Duration::from_secs(300)))
                }
                Failure::Deferred(_, wait) => Some(wait),
                _ => None,
            };
            if let Some(delay) = delay {
                self.budget.lock().unwrap().defer(delay);
            }
            match error {
                Failure::Transient | Failure::Http(408 | 500..=599) if retry < 2 => {
                    let base = 500 << retry;
                    sleep(Duration::from_millis(fastrand::u64(base..=base * 2))).await;
                }
                Failure::Http(code) | Failure::Deferred(code, _) => {
                    anyhow::bail!("Cloudflare HTTP {code}")
                }
                _ => anyhow::bail!("Cloudflare request failed: {error:?}"),
            }
        }
        unreachable!()
    }

    pub async fn settings(&self, dataset: Dataset, stats: &mut Requests) -> Result<Settings> {
        let query = format!(
            r#"query Settings($account: string!) {{
              viewer {{ accounts(filter: {{accountTag: $account}}) {{
                settings {{ node: {} {{ enabled maxPageSize maxDuration notOlderThan availableFields }} }}
              }} }} }}"#,
            dataset.node()
        );
        let mut account = self
            .request(
                stats,
                json!({"query":query,"variables":{"account":self.account}}),
            )
            .await?;
        let settings: Settings = serde_json::from_value(
            account
                .pointer_mut("/settings/node")
                .map(Value::take)
                .unwrap_or_default(),
        )
        .map_err(|_| {
            stats.failures += 1;
            anyhow::anyhow!("invalid dataset settings")
        })?;
        ensure!(
            settings.enabled
                && settings.limit() > 0
                && settings.max_duration > 0
                && settings.not_older_than > 0,
            "dataset disabled or unusable; check account plan and token"
        );
        Ok(settings)
    }

    pub async fn page(
        &self,
        stats: &mut Requests,
        dataset: Dataset,
        settings: &Settings,
        start: i64,
        end: i64,
    ) -> Result<Vec<Value>> {
        let fields = match dataset {
            Dataset::Storage if settings.classes() => {
                "dimensions { bucketName datetime storageClass } max { payloadSize metadataSize objectCount uploadCount }"
            }
            Dataset::Storage => {
                "dimensions { bucketName datetime } max { payloadSize metadataSize objectCount uploadCount }"
            }
            Dataset::Operations if settings.classes() => {
                "dimensions { bucketName actionType actionStatus responseStatusCode storageClass } sum { requests }"
            }
            Dataset::Operations => {
                "dimensions { bucketName actionType actionStatus responseStatusCode } sum { requests }"
            }
            Dataset::Bandwidth => "dimensions { bucketName } sum { bytesUpload bytesDownload }",
        };
        let query = format!(
            r#"query R2($account: string!, $start: Time!, $end: Time!) {{
          viewer {{ accounts(filter: {{accountTag: $account}}) {{
            rows: {}(limit: {}, filter: {{datetime_geq: $start, datetime_lt: $end}}) {{ {} }}
          }} }} }}"#,
            dataset.node(),
            settings.limit(),
            fields
        );
        let variables = json!({
            "account":self.account,
            "start":Timestamp::from_second(start)?,
            "end":Timestamp::from_second(end)?,
        });
        let mut account = self
            .request(stats, json!({"query":query,"variables":variables}))
            .await?;
        match account.get_mut("rows").map(Value::take) {
            Some(Value::Array(rows)) => Ok(rows),
            _ => {
                stats.failures += 1;
                anyhow::bail!("missing dataset rows")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn request_budget_and_longest_retry_after_win() {
        let mut budget = Budget::default();
        for _ in 0..270 {
            budget.reserve().unwrap();
        }
        assert!(budget.reserve().is_err());
        tokio::time::advance(Duration::from_secs(300)).await;
        budget.reserve().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            RETRY_AFTER,
            "Thu, 01 Jan 1970 00:01:00 GMT".parse().unwrap(),
        );
        budget.defer(retry_after(&headers, SystemTime::UNIX_EPOCH).unwrap());
        budget.defer(Duration::from_secs(5));
        tokio::time::advance(Duration::from_secs(59)).await;
        assert!(budget.reserve().is_err());
        tokio::time::advance(Duration::from_secs(1)).await;
        budget.reserve().unwrap();
    }
}
