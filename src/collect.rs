use std::{collections::BTreeMap, sync::Arc, time::Duration};

use anyhow::{Result, ensure};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::Value;
use tokio::{
    sync::watch,
    time::{Instant, sleep},
};

use crate::{
    api::{Client, Requests, Settings},
    config::{Config, valid_bucket},
    metrics,
};

const STORAGE_TTL: i64 = 6 * 3600;
const COUNTER_TTL: i64 = 86400;
const MAX_WINDOWS: i64 = 12;
const MAX_KEYS: usize = 25_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dataset {
    Storage,
    Operations,
    Bandwidth,
}
impl Dataset {
    pub const ALL: [Self; 3] = [Self::Storage, Self::Operations, Self::Bandwidth];
    pub fn name(self) -> &'static str {
        match self {
            Self::Storage => "storage",
            Self::Operations => "operations",
            Self::Bandwidth => "bandwidth",
        }
    }
    pub fn node(self) -> &'static str {
        match self {
            Self::Storage => "r2StorageAdaptiveGroups",
            Self::Operations => "r2OperationsAdaptiveGroups",
            Self::Bandwidth => "r2BandwidthUsageAdaptiveGroups",
        }
    }
}

#[derive(Default, Clone)]
pub struct Stats {
    pub requests: Requests,
    pub successes: u64,
    pub failures: u64,
    pub skipped: u64,
    pub success: bool,
    pub last_success: Option<i64>,
    pub through: Option<i64>,
    pub duration: f64,
}
#[derive(Default, Clone)]
pub struct Snapshot {
    pub stats: Stats,
    pub text: Arc<str>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Dimensions {
    bucket_name: String,
    datetime: Option<Timestamp>,
    storage_class: Option<String>,
    action_type: Option<String>,
    action_status: Option<String>,
    response_status_code: Option<u16>,
}
#[derive(Deserialize)]
struct Row<T> {
    dimensions: Dimensions,
    #[serde(rename = "max", alias = "sum")]
    aggregate: T,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Storage {
    pub payload_size: u64,
    pub metadata_size: u64,
    pub object_count: u64,
    pub upload_count: u64,
}
#[derive(Deserialize)]
struct Operations {
    requests: u64,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Bandwidth {
    bytes_upload: u64,
    bytes_download: u64,
}

// Only the documented vocabulary is exported. Classification is not billability.
fn operation(name: String) -> (String, &'static str) {
    let class = match name.as_str() {
        "ListBuckets"
        | "PutBucket"
        | "ListObjects"
        | "PutObject"
        | "CopyObject"
        | "CompleteMultipartUpload"
        | "CreateMultipartUpload"
        | "LifecycleStorageTierTransition"
        | "ListMultipartUploads"
        | "UploadPart"
        | "UploadPartCopy"
        | "ListParts"
        | "PutBucketEncryption"
        | "PutBucketCors"
        | "PutBucketLifecycleConfiguration" => "A",
        "HeadBucket"
        | "HeadObject"
        | "GetObject"
        | "UsageSummary"
        | "GetBucketEncryption"
        | "GetBucketLocation"
        | "GetBucketCors"
        | "GetBucketLifecycleConfiguration" => "B",
        "DeleteObject" | "DeleteBucket" | "AbortMultipartUpload" => "free",
        _ => return ("other".into(), "unknown"),
    };
    (name, class)
}

#[derive(Clone, PartialOrd, Ord, PartialEq, Eq)]
pub enum Key {
    Storage(String, String),
    Operation {
        bucket: String,
        operation: String,
        storage_class: String,
        class: &'static str,
        status: &'static str,
        code: u16,
    },
    Bandwidth(String),
}
#[derive(Clone)]
pub enum Sample {
    Gauge(Timestamp, Storage),
    Counts(i64, u64, u64),
}
pub type Series = BTreeMap<Key, Sample>;

fn decode<T: serde::de::DeserializeOwned>(value: Value) -> Result<(Dimensions, T)> {
    let row: Row<T> =
        serde_json::from_value(value).map_err(|_| anyhow::anyhow!("malformed analytics row"))?;
    Ok((row.dimensions, row.aggregate))
}

fn merge(series: &mut Series, key: Key, mut new: Sample) -> Result<()> {
    if let Some(old) = series.get(&key) {
        match (old, &mut new) {
            (Sample::Gauge(a, _), Sample::Gauge(b, _)) if a >= b => return Ok(()),
            (Sample::Counts(t, a, b), Sample::Counts(u, c, d)) => {
                *u = (*u).max(*t);
                *c = c
                    .checked_add(*a)
                    .ok_or_else(|| anyhow::anyhow!("counter overflow"))?;
                *d = d
                    .checked_add(*b)
                    .ok_or_else(|| anyhow::anyhow!("counter overflow"))?;
            }
            _ => (),
        }
    } else {
        ensure!(series.len() < MAX_KEYS, "dataset key budget exhausted");
    }
    series.insert(key, new);
    Ok(())
}

struct Window {
    dataset: Dataset,
    start: i64,
    end: i64,
    classes: bool,
}
impl Window {
    fn storage_class(&self, value: Option<String>) -> Result<String> {
        if !self.classes {
            return Ok("unavailable".into());
        }
        let class = value.unwrap_or_default();
        ensure!(
            !class.is_empty()
                && class.len() <= 40
                && class
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b' ')),
            "invalid storage class"
        );
        Ok(class)
    }

    fn add(&self, series: &mut Series, config: &Config, value: Value) -> Result<()> {
        let bucket = value
            .pointer("/dimensions/bucketName")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("missing bucket identifier"))?;
        ensure!(
            valid_bucket(bucket) || (bucket.is_empty() && self.dataset == Dataset::Operations),
            "invalid bucket identifier"
        );
        if !config.accepts(bucket) {
            return Ok(());
        }
        let (key, sample) = match self.dataset {
            Dataset::Storage => {
                let (d, s) = decode::<Storage>(value)?;
                let time = d
                    .datetime
                    .ok_or_else(|| anyhow::anyhow!("missing snapshot time"))?;
                ensure!(
                    (self.start..self.end).contains(&time.as_second()),
                    "snapshot outside requested window"
                );
                let class = self.storage_class(d.storage_class)?;
                (Key::Storage(d.bucket_name, class), Sample::Gauge(time, s))
            }
            Dataset::Operations => {
                let (d, s) = decode::<Operations>(value)?;
                let (Some(action), Some(status), Some(code)) =
                    (d.action_type, d.action_status, d.response_status_code)
                else {
                    anyhow::bail!("missing operation dimension")
                };
                ensure!(code <= 599, "invalid response code");
                let status = match status.as_str() {
                    "success" => "success",
                    "userError" => "userError",
                    "internalError" => "internalError",
                    _ => "unknown",
                };
                let (operation, class) = operation(action);
                (
                    Key::Operation {
                        bucket: d.bucket_name,
                        storage_class: self.storage_class(d.storage_class)?,
                        operation,
                        class,
                        status,
                        code,
                    },
                    Sample::Counts(self.end, s.requests, 0),
                )
            }
            Dataset::Bandwidth => {
                let (d, s) = decode::<Bandwidth>(value)?;
                (
                    Key::Bandwidth(d.bucket_name),
                    Sample::Counts(self.end, s.bytes_upload, s.bytes_download),
                )
            }
        };
        merge(series, key, sample)
    }
}

#[derive(Default)]
pub struct Collector {
    pub stats: Stats,
    pub series: Series,
    cursor: Option<i64>,
    classes: Option<bool>,
}

impl Collector {
    // Cursor is the first uncommitted second. Skips never advance the success watermark.
    fn plan(&mut self, cutoff: i64, step: i64, windows: i64) -> Option<(i64, i64)> {
        let cursor = self.cursor.get_or_insert(cutoff - step);
        let earliest = cutoff - windows * step;
        if *cursor < earliest {
            self.stats.skipped += ((earliest - *cursor) / step) as u64;
            *cursor = earliest;
        }
        (*cursor < cutoff).then_some((*cursor, *cursor + step))
    }

    async fn fetch(
        &mut self,
        api: &Client,
        config: &Config,
        dataset: Dataset,
        settings: &Settings,
        range: (i64, i64),
    ) -> Result<Series> {
        let mut pending = vec![range];
        let mut pages = 0;
        let mut staged = Series::new();
        while let Some((start, end)) = pending.pop() {
            let width = end - start;
            if width <= settings.max_duration {
                pages += 1;
                ensure!(pages <= 31, "split request budget exhausted");
                let rows = api
                    .page(&mut self.stats.requests, dataset, settings, start, end)
                    .await?;
                if rows.len() < settings.limit() {
                    let window = Window {
                        dataset,
                        start,
                        end,
                        classes: settings.classes(),
                    };
                    for row in rows {
                        if let Err(e) = window.add(&mut staged, config, row) {
                            self.stats.requests.failures += 1;
                            return Err(e);
                        }
                    }
                    continue;
                }
            }
            ensure!(
                width > 1,
                "page still full at one second; refusing incomplete window"
            );
            let mid = start + width / 2;
            pending.extend([(mid, end), (start, mid)]);
        }
        Ok(staged)
    }

    pub(crate) async fn update(
        &mut self,
        api: &Client,
        config: &Config,
        dataset: Dataset,
        now: i64,
    ) -> Result<()> {
        let step = config.collect_interval;
        let cutoff = (now - config.collect_delay).div_euclid(step) * step;
        if self.plan(cutoff, step, MAX_WINDOWS).is_none() {
            return Ok(());
        }
        let settings = api.settings(dataset, &mut self.stats.requests).await?;
        if dataset != Dataset::Bandwidth {
            ensure!(
                *self.classes.get_or_insert(settings.classes()) == settings.classes(),
                "storage class availability changed; restart exporter"
            );
        }
        // Count only whole aligned intervals: never truncate the first counter window.
        let oldest = now - settings.not_older_than;
        let retained = ((cutoff - oldest) / step).min(MAX_WINDOWS);
        ensure!(retained > 0, "window outside dataset retention");
        for _ in 0..3 {
            let Some((mut start, end)) = self.plan(cutoff, step, retained) else {
                break;
            };
            // Snapshots can appear long after their timestamp. Re-read the gauge
            // horizon, never the counter windows, so late rows can replace older ones.
            if dataset == Dataset::Storage {
                start = (end - STORAGE_TTL).max(oldest + 1).min(start);
            }
            let staged = self
                .fetch(api, config, dataset, &settings, (start, end))
                .await?;
            // Commit only after every page, row and counter addition has validated.
            let mut next = staged;
            for (key, sample) in &self.series {
                let expired = match sample {
                    Sample::Gauge(time, _) => time.as_second() < end - STORAGE_TTL,
                    Sample::Counts(t, ..) => *t < end - COUNTER_TTL,
                };
                if !expired {
                    merge(&mut next, key.clone(), sample.clone())?;
                }
            }
            self.series = next;
            self.cursor = Some(end);
            self.stats.through = Some(end);
            self.stats.successes += 1;
            self.stats.last_success = Some(Timestamp::now().as_second());
        }
        Ok(())
    }
}

pub async fn run(dataset: Dataset, api: Client, config: Arc<Config>, tx: watch::Sender<Snapshot>) {
    let mut collector = Collector::default();
    loop {
        let started = Instant::now();
        let now = Timestamp::now().as_second();
        let result = collector.update(&api, &config, dataset, now).await;
        collector.stats.duration = started.elapsed().as_secs_f64();
        collector.stats.success = result.is_ok();
        if let Err(error) = result {
            collector.stats.failures += 1;
            tracing::warn!(dataset=dataset.name(),%error,"collection failed");
        }
        tx.send_replace(Snapshot {
            stats: collector.stats.clone(),
            text: metrics::render(&collector.series).into(),
        });
        let step = config.collect_interval;
        let remaining =
            step - (Timestamp::now().as_second() - config.collect_delay).rem_euclid(step);
        sleep(Duration::from_secs(remaining as u64)).await;
    }
}
