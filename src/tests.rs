use crate::{
    api::Client,
    collect::{Collector, Dataset::*},
    *,
};
use axum::{Json, http::HeaderMap, routing::post};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};

fn config(extra: &[&str]) -> Config {
    Config::try_parse_from(
        [
            "test",
            "--account-id",
            "0123456789abcdef0123456789abcdef",
            "--api-token",
            "test-only",
            "--request-timeout",
            "1",
        ]
        .into_iter()
        .chain(extra.iter().copied()),
    )
    .unwrap()
}

#[test]
fn configuration_and_filters() {
    let c = config(&[
        "--bucket-include",
        "logs,eu_logs,fedramp_logs,us_logs",
        "--bucket-exclude",
        "logs",
    ]);
    assert!(c.authorization().unwrap().is_sensitive());
    assert!(c.accepts("eu_logs") && c.accepts("fedramp_logs") && c.accepts("us_logs"));
    assert!(!c.accepts("logs") && !c.accepts("other"));
    assert!(!config::valid_bucket("us_ab"));
    assert!(!config::valid_bucket("us_eu_logs"));
    assert!(
        Config::try_parse_from([
            "test",
            "--account-id",
            "a",
            "--api-token",
            "x",
            "--api-token-file",
            "y"
        ])
        .is_err()
    );
    assert!(
        Config::try_parse_from([
            "test",
            "--account-id",
            "a",
            "--api-token",
            "x",
            "--collect-interval",
            "0"
        ])
        .is_err()
    );
    assert!(
        config(&["--bucket-include", "bad/label"])
            .authorization()
            .is_err()
    );
    let mut c = config(&[]);
    c.account_id.clear();
    assert!(c.authorization().is_err());
}

fn response(account: Value) -> Value {
    json!({"data":{"viewer":{"accounts":[account]}},"errors":null})
}
fn settings(limit: usize) -> Value {
    response(json!({"settings":{"node":{
        "enabled":true, "maxDuration":86400, "notOlderThan":2678400,
        "maxPageSize":limit, "availableFields":["dimensions_storageClass"]
    }}}))
}
fn rows(values: Vec<Value>) -> Value {
    response(json!({"rows":values}))
}
fn operation(name: &str, n: u64) -> Value {
    json!({
        "dimensions":{
            "bucketName":"eu_logs", "actionType":name, "storageClass":"Standard",
            "actionStatus":"success", "responseStatusCode":200
        },
        "sum":{"requests":n}
    })
}
fn bandwidth(n: u64) -> Value {
    json!({"dimensions":{"bucketName":"logs"},"sum":{"bytesUpload":n,"bytesDownload":0}})
}
fn storage(bucket: &str, class: &str, t: i64, n: u64) -> Value {
    json!({
        "dimensions":{
            "bucketName":bucket, "datetime":jiff::Timestamp::from_second(t).unwrap(),
            "storageClass":class
        },
        "max":{"payloadSize":n,"metadataSize":1,"objectCount":2,"uploadCount":0}
    })
}

type Calls = Arc<Mutex<Vec<Value>>>;
async fn serve(app: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}
async fn mock(responses: Vec<Value>) -> (Client, Calls) {
    let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
    let calls = Calls::default();
    let log = calls.clone();
    let app = Router::new().route(
        "/",
        post(move |headers: HeaderMap, Json(body): Json<Value>| {
            assert_eq!(headers["authorization"], "Bearer test-only");
            log.lock().unwrap().push(body);
            let reply = queue
                .lock()
                .unwrap()
                .pop_front()
                .expect("unexpected request");
            async move {
                if reply == "timeout" {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
                let code = reply.as_u64().unwrap_or(200) as u16;
                let mut headers = HeaderMap::new();
                if code == 429 {
                    headers.insert(header::RETRY_AFTER, "30".parse().unwrap());
                }
                (StatusCode::from_u16(code).unwrap(), headers, Json(reply))
            }
        }),
    );
    let mut api = Client::new(&config(&[])).unwrap();
    api.endpoint = serve(app).await;
    (api, calls)
}
const NOW: i64 = 1_800_000_000;

#[tokio::test]
async fn delayed_aligned_windows_recover_without_replay() {
    let mut partial = rows(vec![operation("PutObject", 999)]);
    partial["errors"] = json!([{"message":"partial"}]);
    let (api, calls) = mock(vec![
        settings(10),
        rows(vec![operation("PutObject", 7)]),
        settings(10),
        partial,
        settings(10),
        rows(vec![operation("PutObject", 2)]),
        rows(vec![
            operation("GetObject", 4),
            operation("DeleteObject", 5),
            operation("arbitrary", 1),
        ]),
    ])
    .await;
    let mut c = Collector::default();
    let cfg = config(&[]);
    for t in [NOW + 17, NOW + 25, NOW - 60] {
        c.update(&api, &cfg, Operations, t).await.unwrap();
    }
    assert_eq!(c.stats.through, Some(NOW - 300));
    assert!(c.update(&api, &cfg, Operations, NOW + 60).await.is_err());
    assert_eq!(c.stats.through, Some(NOW - 300));
    c.update(&api, &cfg, Operations, NOW + 120).await.unwrap();
    assert_eq!(c.stats.successes, 3);
    let text = metrics::render(&c.series);
    for (class, n) in [("A", 9), ("B", 4), ("free", 5), ("unknown", 1)] {
        assert!(
            text.lines()
                .any(|l| l.contains(&format!("operation_class=\"{class}\""))
                    && l.ends_with(&format!(" {n}"))),
            "{text}"
        );
    }
    let calls = calls.lock().unwrap();
    let query = calls[1]["query"].as_str().unwrap();
    assert!(
        query.contains("r2OperationsAdaptiveGroups")
            && query.contains("datetime_lt:")
            && !query.contains("objectName")
    );
    assert_eq!(calls[1]["variables"]["start"], "2027-01-15T07:54:00Z");
    assert_eq!(calls[1]["variables"]["end"], "2027-01-15T07:55:00Z");
    assert_eq!(calls[1]["variables"]["end"], calls[3]["variables"]["start"]);
    assert_eq!(calls[3], calls[5]);
    assert_eq!(calls[5]["variables"]["end"], calls[6]["variables"]["start"]);
}

#[tokio::test]
async fn catch_up_skips_expired_intervals_once_even_if_retry_fails() {
    let hour = 3600;
    let cfg = config(&["--collect-interval", "3600", "--collect-delay", "64800"]);
    let mut limits = settings(10);
    limits["data"]["viewer"]["accounts"][0]["settings"]["node"]["notOlderThan"] = json!(86400);
    let (api, calls) = mock(vec![
        limits.clone(),
        rows(vec![bandwidth(1)]),
        limits.clone(),
        json!(403),
        limits,
        rows(vec![bandwidth(2)]),
        rows(vec![]),
        rows(vec![]),
    ])
    .await;
    let mut c = Collector::default();
    c.update(&api, &cfg, Bandwidth, NOW).await.unwrap();
    let first = NOW - 18 * hour;
    // Of 13 pending intervals only five fit inside retention, not the partial sixth.
    let recovery = NOW + 13 * hour + 17;
    assert!(c.update(&api, &cfg, Bandwidth, recovery).await.is_err());
    assert_eq!(c.stats.through, Some(first));
    assert_eq!(c.stats.skipped, 8);
    c.update(&api, &cfg, Bandwidth, recovery).await.unwrap();
    assert_eq!(c.stats.skipped, 8);
    assert_eq!(c.stats.through, Some(first + 11 * hour));
    let calls = calls.lock().unwrap();
    assert_eq!(calls[3], calls[5]);
    assert_eq!(
        calls[5]["variables"]["start"],
        json!(jiff::Timestamp::from_second(first + 8 * hour).unwrap())
    );
    assert_eq!(calls[5]["variables"]["end"], calls[6]["variables"]["start"]);
}

#[tokio::test]
async fn storage_requires_one_full_interval_in_retention() {
    let mut limits = settings(10);
    limits["data"]["viewer"]["accounts"][0]["settings"]["node"]["notOlderThan"] = json!(360);
    let (api, calls) = mock(vec![limits.clone(), limits, rows(vec![])]).await;
    let mut c = Collector::default();
    let cfg = config(&[]);
    assert!(c.update(&api, &cfg, Storage, NOW + 1).await.is_err());
    assert_eq!(c.stats.through, None);
    assert_eq!(c.stats.requests.attempts, 1);
    c.update(&api, &cfg, Storage, NOW + 60).await.unwrap();
    assert_eq!(c.stats.skipped, 1);
    assert_eq!(c.stats.through, Some(NOW - 240));
    assert_eq!(
        calls.lock().unwrap()[2]["variables"]["start"],
        "2027-01-15T07:55:00Z"
    );
}

#[tokio::test]
async fn split_full_pages_atomically_and_preserve_explicit_zero() {
    let (api, calls) = mock(vec![
        settings(2),
        rows(vec![bandwidth(99); 2]),
        rows(vec![bandwidth(3)]),
        rows(vec![json!({})]),
        settings(2),
        rows(vec![bandwidth(99); 2]),
        rows(vec![bandwidth(3)]),
        rows(vec![bandwidth(4)]),
    ])
    .await;
    let mut c = Collector::default();
    assert!(c.update(&api, &config(&[]), Bandwidth, NOW).await.is_err());
    assert!(c.series.is_empty());
    c.update(&api, &config(&[]), Bandwidth, NOW).await.unwrap();
    let text = metrics::render(&c.series);
    assert!(text.contains("upload_bytes_total{bucket=\"logs\"} 7"));
    assert!(text.contains("download_bytes_total{bucket=\"logs\"} 0"));
    let calls = calls.lock().unwrap();
    assert_eq!(calls[2]["variables"]["end"], calls[3]["variables"]["start"]);
    assert!(calls[1]["query"].as_str().unwrap().contains("limit: 2"));
}

#[tokio::test]
async fn unsplittable_page_fails_closed() {
    let mut replies = vec![settings(1)];
    replies.extend(vec![rows(vec![bandwidth(1)]); 6]);
    let (api, _) = mock(replies).await;
    let mut c = Collector::default();
    let e = c
        .update(&api, &config(&[]), Bandwidth, NOW)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("one second"));
    assert_eq!(c.stats.through, None);
}

#[tokio::test]
async fn latest_snapshot_per_class_and_bucket_then_expiry() {
    let end = NOW - 300;
    let (api, calls) = mock(vec![
        settings(50),
        rows(vec![
            storage("logs", "Standard", end - 1, 4),
            storage("logs", "Standard", end - 2, 88),
            storage("eu_logs", "Standard", end - 3, 0),
            storage("us_logs", "Standard", end - 4, 8),
            storage("logs", "InfrequentAccess", end - 5, 7),
        ]),
        settings(50),
        rows(vec![]),
        settings(50),
        rows(vec![]),
        rows(vec![]),
        rows(vec![]),
    ])
    .await;
    let mut c = Collector::default();
    for t in [NOW, NOW + 60] {
        c.update(&api, &config(&[]), Storage, t).await.unwrap();
        let text = metrics::render(&c.series);
        assert_eq!(c.series.len(), 4);
        assert!(text.contains("storage_bytes{bucket=\"us_logs\",storage_class=\"Standard\"} 8"));
        assert!(text.contains("storage_bytes{bucket=\"logs\",storage_class=\"Standard\"} 4"));
        assert!(!text.contains(" 88\n"));
    }
    c.update(&api, &config(&[]), Storage, NOW + 7 * 3600)
        .await
        .unwrap();
    assert!(c.series.is_empty());
    assert_eq!(c.stats.skipped, 407);
    assert!(
        calls.lock().unwrap()[1]["query"]
            .as_str()
            .unwrap()
            .contains("storageClass")
    );
}

#[tokio::test]
async fn no_class_is_not_standard() {
    let mut s = settings(10);
    s["data"]["viewer"]["accounts"][0]["settings"]["node"]["availableFields"] = json!([]);
    let (api, calls) = mock(vec![s, rows(vec![storage("logs", "", NOW - 350, 1)])]).await;
    let mut c = Collector::default();
    c.update(&api, &config(&[]), Storage, NOW).await.unwrap();
    assert!(metrics::render(&c.series).contains("unavailable"));
    assert!(
        !calls.lock().unwrap()[1]["query"]
            .as_str()
            .unwrap()
            .contains("storageClass")
    );
}

#[tokio::test]
async fn authentication_graphql_and_missing_data_fail_without_leaking_details() {
    for reply in [
        json!(401),
        json!(403),
        json!({"errors":[{"message":"private"}]}),
        json!({"data":{"viewer":{"accounts":[]}}}),
        response(json!({"rows":null})),
    ] {
        let (api, _) = mock(vec![reply]).await;
        let mut c = Collector::default();
        let e = c
            .update(&api, &config(&[]), Operations, NOW)
            .await
            .unwrap_err();
        assert!(!e.to_string().contains("private"));
        assert_eq!(c.stats.requests.attempts, 1);
        assert!(c.stats.last_success.is_none());
    }
}

#[tokio::test]
async fn cooldown_is_shared_across_datasets() {
    let (api, calls) = mock(vec![json!(429), settings(10), rows(vec![])]).await;
    let mut c = Collector::default();
    assert!(c.update(&api, &config(&[]), Operations, NOW).await.is_err());
    assert_eq!(c.stats.requests.limited, 1);
    let mut other = Collector::default();
    assert!(
        other
            .update(&api, &config(&[]), Storage, NOW)
            .await
            .is_err()
    );
    assert_eq!(calls.lock().unwrap().len(), 1);
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(31)).await;
    tokio::time::resume();
    other
        .update(&api, &config(&[]), Storage, NOW)
        .await
        .unwrap();
    assert_eq!(other.stats.through, Some(NOW - 300));
}

#[tokio::test]
async fn transient_retries_are_bounded() {
    let (api, _) = mock(vec![json!(503), json!("timeout"), json!(500)]).await;
    let mut c = Collector::default();
    assert!(c.update(&api, &config(&[]), Bandwidth, NOW).await.is_err());
    assert_eq!(c.stats.requests.attempts, 3);
    assert_eq!(c.stats.requests.failures, 3);
}

#[tokio::test]
async fn http_serves_only_cache() {
    let (tx, rx) = watch::channel(Snapshot::default());
    let url = serve(router([
        rx,
        watch::channel(Snapshot::default()).1,
        watch::channel(Snapshot::default()).1,
    ]))
    .await;
    let get = |path: &str| reqwest::get(format!("{url}/{path}"));
    assert_eq!(get("readyz").await.unwrap().status(), 503);
    assert_eq!(get("healthz").await.unwrap().status(), 200);
    assert!(
        get("")
            .await
            .unwrap()
            .text()
            .await
            .unwrap()
            .contains("/metrics")
    );
    tx.send_modify(|s| s.stats.last_success = Some(NOW));
    assert_eq!(get("readyz").await.unwrap().status(), 200);
    for _ in 0..2 {
        let text = get("metrics").await.unwrap().text().await.unwrap();
        assert!(text.contains("# TYPE cloudflare_r2_api_requests_total counter"));
        assert!(text.contains("# HELP cloudflare_r2_build_info"));
        assert!(text.contains("api_requests_total{dataset=\"operations\"} 0"));
        assert!(!text.contains("cloudflare_r2_storage_bytes"));
    }
}

#[tokio::test]
#[ignore = "requires explicit R2_LIVE_ACCOUNT_ID and R2_LIVE_TOKEN_FILE"]
async fn live_cloudflare() {
    let config = Config::try_parse_from([
        "test",
        "--account-id",
        &std::env::var("R2_LIVE_ACCOUNT_ID").unwrap(),
        "--api-token-file",
        &std::env::var("R2_LIVE_TOKEN_FILE").unwrap(),
    ])
    .unwrap();
    let api = Client::new(&config).unwrap();
    for dataset in Dataset::ALL {
        let mut c = Collector::default();
        c.update(&api, &config, dataset, jiff::Timestamp::now().as_second())
            .await
            .unwrap();
        println!("{}: {} series keys", dataset.name(), c.series.len());
    }
}

#[tokio::test]
async fn error_keeps_counters_but_successful_silence_expires_them() {
    let (api, _) = mock(vec![
        settings(10),
        rows(vec![bandwidth(42)]),
        json!({"errors":[{"message":"rate limiter budget depleted"}]}),
        settings(10),
        rows(vec![]),
        rows(vec![]),
        rows(vec![]),
    ])
    .await;
    let mut c = Collector::default();
    let cfg = config(&[]);
    c.update(&api, &cfg, Bandwidth, NOW).await.unwrap();
    let before = metrics::render(&c.series);
    assert!(c.update(&api, &cfg, Bandwidth, NOW + 60).await.is_err());
    assert_eq!(c.stats.requests.limited, 1);
    assert_eq!(before, metrics::render(&c.series));
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(300)).await;
    tokio::time::resume();
    c.update(&api, &cfg, Bandwidth, NOW + 90000).await.unwrap();
    assert!(c.series.is_empty());
}

#[tokio::test]
async fn operations_preserve_status_and_apply_local_filters() {
    let mut denied = operation("GetObject", 5);
    denied["dimensions"]["actionStatus"] = json!("userError");
    denied["dimensions"]["responseStatusCode"] = json!(403);
    let mut server = operation("PutObject", 3);
    server["dimensions"]["actionStatus"] = json!("internalError");
    server["dimensions"]["responseStatusCode"] = json!(503);
    let mut excluded = operation("HeadBucket", 7);
    excluded["dimensions"]["bucketName"] = json!("us_logs");
    let (api, _) = mock(vec![settings(10), rows(vec![denied, server, excluded])]).await;
    let mut collector = Collector::default();
    collector
        .update(
            &api,
            &config(&["--bucket-include", "eu_logs"]),
            Operations,
            NOW,
        )
        .await
        .unwrap();
    let text = metrics::render(&collector.series);
    assert!(
        text.contains("status=\"userError\",status_code=\"403\",storage_class=\"Standard\"} 5")
    );
    assert!(
        text.contains("status=\"internalError\",status_code=\"503\",storage_class=\"Standard\"} 3")
    );
    assert!(!text.contains("HeadBucket"));
}

#[tokio::test]
async fn operations_use_storage_class_only_when_advertised() {
    let standard = operation("GetObject", 3);
    let mut infrequent = operation("GetObject", 4);
    infrequent["dimensions"]["storageClass"] = json!("InfrequentAccess");
    let mut unknown = operation("GetObject", 7);
    unknown["dimensions"]
        .as_object_mut()
        .unwrap()
        .remove("storageClass");
    let mut no_classes = settings(10);
    no_classes["data"]["viewer"]["accounts"][0]["settings"]["node"]["availableFields"] = json!([]);
    let (api, calls) = mock(vec![
        settings(10),
        rows(vec![standard, infrequent]),
        settings(10),
        rows(vec![unknown.clone()]),
        no_classes,
        rows(vec![unknown]),
    ])
    .await;
    let cfg = config(&[]);
    let mut collector = Collector::default();
    collector.update(&api, &cfg, Operations, NOW).await.unwrap();
    let text = metrics::render(&collector.series);
    assert!(text.contains("storage_class=\"Standard\"} 3"));
    assert!(text.contains("storage_class=\"InfrequentAccess\"} 4"));
    assert!(
        collector
            .update(&api, &cfg, Operations, NOW + 60)
            .await
            .is_err()
    );
    assert_eq!(collector.stats.through, Some(NOW - 300));
    let mut other = Collector::default();
    other.update(&api, &cfg, Operations, NOW).await.unwrap();
    assert!(metrics::render(&other.series).contains("storage_class=\"unavailable\"} 7"));
    let calls = calls.lock().unwrap();
    assert!(calls[1]["query"].as_str().unwrap().contains("storageClass"));
    assert!(!calls[5]["query"].as_str().unwrap().contains("storageClass"));
}

#[tokio::test]
async fn storage_recovers_late_and_corrected_snapshots_without_regression() {
    let early = NOW - 3600;
    let late = NOW - 46 * 60;
    let mut replies = Vec::new();
    for (timestamp, payload) in [(early, 100), (late, 50), (late, 40), (early, 100)] {
        replies.push(settings(10));
        replies.push(rows(vec![storage("logs", "Standard", timestamp, payload)]));
    }
    let (api, calls) = mock(replies).await;
    let cfg = config(&[]);
    let mut c = Collector::default();
    for (i, expected) in [100, 50, 40, 40].into_iter().enumerate() {
        c.update(&api, &cfg, Storage, NOW + i as i64 * 60)
            .await
            .unwrap();
        assert!(metrics::render(&c.series).contains(&format!(
            "storage_bytes{{bucket=\"logs\",storage_class=\"Standard\"}} {expected}\n"
        )));
    }
    let calls = calls.lock().unwrap();
    assert_eq!(calls[3]["variables"]["start"], "2027-01-15T01:56:00Z");
    assert_eq!(calls[3]["variables"]["end"], "2027-01-15T07:56:00Z");
}
