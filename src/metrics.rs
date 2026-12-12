use crate::collect::{Dataset, Key, Sample, Series, Snapshot};
use prometheus::{GaugeVec, IntCounterVec, Opts, Registry, TextEncoder};

fn gauge(reg: &Registry, name: &str, help: &str, labels: &[&str]) -> GaugeVec {
    let metric = GaugeVec::new(Opts::new(format!("cloudflare_r2_{name}"), help), labels).unwrap();
    reg.register(Box::new(metric.clone())).unwrap();
    metric
}
fn counter(reg: &Registry, name: &str, help: &str, labels: &[&str]) -> IntCounterVec {
    let metric = IntCounterVec::new(
        Opts::new(format!("cloudflare_r2_{name}_total"), help),
        labels,
    )
    .unwrap();
    reg.register(Box::new(metric.clone())).unwrap();
    metric
}

pub fn render(series: &Series) -> String {
    let r = Registry::new();
    let labels = &["bucket", "storage_class"];
    let storage = gauge(
        &r,
        "storage_bytes",
        "Latest reported R2 object payload size in bytes.",
        labels,
    );
    let metadata = gauge(
        &r,
        "metadata_bytes",
        "Latest reported object metadata size in bytes.",
        labels,
    );
    let objects = gauge(&r, "objects", "Latest reported number of objects.", labels);
    let pending = gauge(
        &r,
        "pending_multipart_uploads",
        "Latest reported number of pending multipart uploads.",
        labels,
    );
    let snapshot = gauge(
        &r,
        "storage_snapshot_timestamp_seconds",
        "Unix timestamp of the storage observation.",
        labels,
    );
    let operations = counter(
        &r,
        "operations",
        "Operations reported by analytics, not billing records.",
        &[
            "bucket",
            "operation",
            "operation_class",
            "storage_class",
            "status",
            "status_code",
        ],
    );
    let upload = counter(
        &r,
        "upload_bytes",
        "Reported uploaded bytes excluding transfers under 100 KiB.",
        &["bucket"],
    );
    let download = counter(
        &r,
        "download_bytes",
        "Reported downloaded bytes excluding transfers under 100 KiB.",
        &["bucket"],
    );
    for (key, value) in series {
        match (key, value) {
            (Key::Storage(bucket, class), Sample::Gauge(time, s)) => {
                let labels = &[bucket, class];
                storage.with_label_values(labels).set(s.payload_size as f64);
                metadata
                    .with_label_values(labels)
                    .set(s.metadata_size as f64);
                objects.with_label_values(labels).set(s.object_count as f64);
                pending.with_label_values(labels).set(s.upload_count as f64);
                snapshot
                    .with_label_values(labels)
                    .set(time.as_second() as f64);
            }
            (
                Key::Operation {
                    bucket,
                    operation,
                    storage_class,
                    class,
                    status,
                    code,
                },
                Sample::Counts(_, requests, _),
            ) => {
                operations
                    .with_label_values(&[
                        bucket.as_str(),
                        operation,
                        class,
                        storage_class,
                        status,
                        &code.to_string(),
                    ])
                    .inc_by(*requests);
            }
            (Key::Bandwidth(bucket), Sample::Counts(_, up, down)) => {
                upload.with_label_values(&[bucket]).inc_by(*up);
                download.with_label_values(&[bucket]).inc_by(*down);
            }
            _ => unreachable!("inconsistent series key"),
        }
    }
    TextEncoder::new().encode_to_string(&r.gather()).unwrap()
}

pub fn expose(snapshots: [Snapshot; 3]) -> String {
    let r = Registry::new();
    #[cfg(target_os = "linux")]
    r.register(Box::new(
        prometheus::process_collector::ProcessCollector::for_self(),
    ))
    .unwrap();
    gauge(
        &r,
        "build_info",
        "Exporter build information.",
        &["version"],
    )
    .with_label_values(&[env!("CARGO_PKG_VERSION")])
    .set(1.0);
    let labels = &["dataset"];
    let success = gauge(
        &r,
        "collection_success",
        "Whether the last collection cycle succeeded.",
        labels,
    );
    let last = gauge(
        &r,
        "last_success_timestamp_seconds",
        "Unix time of the last committed window.",
        labels,
    );
    let watermark = gauge(
        &r,
        "window_end_timestamp_seconds",
        "Exclusive Unix end time of the last committed analytics window.",
        labels,
    );
    let duration = gauge(
        &r,
        "collection_duration_seconds",
        "Duration of the latest collection cycle including retries.",
        labels,
    );
    let windows = counter(
        &r,
        "collected_windows",
        "Successfully committed windows.",
        labels,
    );
    let failures = counter(
        &r,
        "collection_failures",
        "Failed collection cycles.",
        labels,
    );
    let skipped = counter(
        &r,
        "skipped_windows",
        "Unprocessed windows dropped beyond the catch-up or dataset retention limit.",
        labels,
    );
    let requests = counter(
        &r,
        "api_requests",
        "Cloudflare API request attempts including retries and settings.",
        labels,
    );
    let errors = counter(
        &r,
        "api_request_failures",
        "Failed or invalid Cloudflare API responses and transport failures.",
        labels,
    );
    let limits = counter(
        &r,
        "rate_limits",
        "Cloudflare rate limit responses.",
        labels,
    );
    for (dataset, snapshot) in Dataset::ALL.iter().zip(&snapshots) {
        let d = &[dataset.name()];
        let s = &snapshot.stats;
        success.with_label_values(d).set(f64::from(s.success));
        if let Some(t) = s.last_success {
            last.with_label_values(d).set(t as f64);
        }
        if let Some(t) = s.through {
            watermark.with_label_values(d).set(t as f64);
        }
        duration.with_label_values(d).set(s.duration);
        windows.with_label_values(d).inc_by(s.successes);
        failures.with_label_values(d).inc_by(s.failures);
        skipped.with_label_values(d).inc_by(s.skipped);
        requests.with_label_values(d).inc_by(s.requests.attempts);
        errors.with_label_values(d).inc_by(s.requests.failures);
        limits.with_label_values(d).inc_by(s.requests.limited);
    }
    let mut text = TextEncoder::new().encode_to_string(&r.gather()).unwrap();
    for snapshot in snapshots {
        text.push_str(&snapshot.text)
    }
    text
}
