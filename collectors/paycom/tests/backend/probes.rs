//! Paycom's live probes that need Paycom alone, ignored: an operator runs one at a time
//! against a copy of a DSP, with the `operator-probes` feature. Never run by CI or print
//! provider records. Each installs a registry of Paycom, as the app installs its own.
use super::*;
use dispatch_core::collection::{browser::http::Http, metrics::Recorder};

fn concurrency_levels(value: &str) -> Result<Vec<usize>> {
    let levels: Vec<usize> = value
        .split(',')
        .map(|part| {
            part.trim()
                .parse::<usize>()
                .map_err(|_| Error::new("benchmark_configuration_required", 400))
        })
        .collect::<Result<_>>()?;
    ensure(
        !levels.is_empty() && levels.iter().all(|n| *n > 0),
        "benchmark_configuration_required",
        400,
    )?;
    Ok(levels)
}
/// Where two sets of cards differ, as field paths without values or indexes.
fn differences(a: &Value, b: &Value, path: &str, out: &mut std::collections::BTreeSet<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for key in x.keys().chain(y.keys()) {
                differences(
                    x.get(key).unwrap_or(&Value::Null),
                    y.get(key).unwrap_or(&Value::Null),
                    &format!("{path}.{key}"),
                    out,
                );
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (p, q) in x.iter().zip(y) {
                differences(p, q, &format!("{path}[]"), out);
            }
        }
        _ if a != b => {
            out.insert(path.to_owned());
        }
        _ => {}
    }
}
/// The driver, signed in as a job's is, on the copy of the DSP the operator named.
async fn signed_in() -> Result<Driver> {
    dispatch_core::testing::install(&[&crate::COLLECTOR], &[]);
    let dsp = env_path("DISPATCH_BENCHMARK_DSP")?;
    let profile = dsp.join("state/browsers/paycom-browseros");
    let runtime = browseros::Runtime::new(
        std::path::Path::new("/opt/dispatch-browseros/0.50.5/browseros"),
        std::path::Path::new("/usr/local/libexec/dispatch-dev/bwrap"),
        &env_path("DISPATCH_BENCHMARK_WORKER")?,
        &env_path("DISPATCH_BENCHMARK_RUNS")?,
        1,
    )?;
    let browser = runtime
        .start(
            &profile,
            browseros::Mode::Windowed,
            browseros::NetworkPolicy::Hosts(&crate::BROWSER_HOSTS),
        )
        .await?;
    let mut driver = Driver::new(browser, &profile, None).await?;
    let secrets = dsp.join("secrets");
    let ready = async {
        let credentials = dispatch_core::foundation::crypto::decrypt(
            &db::key_file(&secrets.join("vault.key"))?,
            &format!("{}:paycom:2", dsp.file_name().unwrap().to_str().unwrap()),
            &std::fs::read_to_string(secrets.join("paycom.enc"))?,
        )?;
        let auth = driver.authenticate(credentials, false).await?;
        ensure(
            auth["type"] == "ready",
            "benchmark_verification_required",
            409,
        )
    }
    .await;
    if let Err(error) = ready {
        driver.browser.close().await;
        return Err(error);
    }
    driver.credentials = Value::Null;
    Ok(driver)
}
/// One employee's timecard over HTTP, as a collection reads it: its cards, or why not.
async fn read_here(
    http: &Http,
    origin: &str,
    employee: &Value,
    period: &Value,
) -> std::result::Result<Vec<Value>, String> {
    let metrics = Recorder::new(&json!({}));
    let card = collection::Card {
        origin,
        employee,
        period,
        ordinal: 0,
        metrics: &metrics,
    };
    collection::read_http(http, &card, true)
        .await
        .map_err(|error| metrics.snapshot().detail.unwrap_or(error.code))
}

// Each employee's timecard read two ways at about the same moment: over HTTP and rendered in
// the signed-in tab, for the period holding `DISPATCH_BENCHMARK_DATE` (today's when unset) and
// the first `DISPATCH_BENCHMARK_SAMPLES` employees (all when unset). Prints counts and
// differing field paths only, never values.
#[tokio::test]
#[ignore = "requires an explicitly selected DSP and authenticated provider profile"]
async fn http_extraction_parity() -> Result<()> {
    let invalid = || Error::new("benchmark_configuration_required", 400);
    let timezone = std::env::var("DISPATCH_BENCHMARK_TIMEZONE").map_err(|_| invalid())?;
    let date = match std::env::var("DISPATCH_BENCHMARK_DATE") {
        Ok(date) => Some(date.parse().map_err(|_| invalid())?),
        Err(_) => None,
    };
    let samples = match std::env::var("DISPATCH_BENCHMARK_SAMPLES") {
        Ok(samples) => samples
            .parse::<std::num::NonZeroUsize>()
            .map_err(|_| invalid())?
            .get(),
        Err(_) => usize::MAX,
    };
    let mut driver = signed_in().await?;
    let result = async {
        let metrics = Recorder::new(&json!({}));
        let roster = driver.roster(&timezone, date, true, &metrics).await?;
        let http = roster
            .http
            .ok_or_else(|| Error::new("benchmark_http_unavailable", 502))?;
        let (mut equal, mut punched, mut mismatched) = (0, 0, 0);
        for (index, employee) in roster.employees.iter().take(samples).enumerate() {
            let mut here = read_here(&http, &driver.origin, employee, &roster.period).await;
            let rendered = collection::read_rendered(
                &mut driver.page,
                &collection::Card {
                    origin: &driver.origin,
                    employee,
                    period: &roster.period,
                    ordinal: index + 1,
                    metrics: &metrics,
                },
                false,
            )
            .await?;
            // A punch can land between the two reads.
            if here.as_ref().ok() != Some(&rendered) {
                here = read_here(&http, &driver.origin, employee, &roster.period).await;
            }
            punched += usize::from(
                rendered
                    .iter()
                    .any(|card| card["punches"].as_array().is_some_and(|p| !p.is_empty())),
            );
            if here.as_ref().ok() == Some(&rendered) {
                equal += 1;
                continue;
            }
            mismatched += 1;
            let mut paths = std::collections::BTreeSet::new();
            if let Ok(here) = &here {
                differences(&json!(here), &json!(rendered), "", &mut paths);
            }
            eprintln!(
                "PARITY {}",
                json!({"ordinal":index+1,"refused":here.err(),"differs":paths})
            );
        }
        eprintln!(
            "PARITY {}",
            json!({"employees":roster.employees.len(),"equal":equal,"withPunches":punched,
                "mismatched":mismatched})
        );
        ensure(mismatched == 0, "benchmark_parity_failed", 409)
    }
    .await;
    driver.browser.close().await;
    result
}

// Every employee's timecard over HTTP at each of several concurrency levels, with one
// session for all of them. Prints timings and refusal labels only. Stops raising the
// level as soon as Paycom throttles or fails a request.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires an explicitly selected DSP and authenticated provider profile"]
async fn http_concurrency() -> Result<()> {
    let levels = concurrency_levels(
        &std::env::var("DISPATCH_BENCHMARK_LEVELS").unwrap_or_else(|_| "2,4,6".into()),
    )?;
    let mut driver = signed_in().await?;
    let roster = async {
        let timezone = std::env::var("DISPATCH_BENCHMARK_TIMEZONE")
            .map_err(|_| Error::new("benchmark_configuration_required", 400))?;
        let metrics = Recorder::new(&json!({}));
        driver.roster(&timezone, None, true, &metrics).await
    }
    .await;
    driver.browser.close().await;
    let roster = roster?;
    let http = Arc::new(
        roster
            .http
            .ok_or_else(|| Error::new("benchmark_http_unavailable", 502))?,
    );
    let employees = Arc::new(roster.employees);
    let period = Arc::new(roster.period);
    let origin = driver.origin.clone();
    for (step, lanes) in levels.into_iter().enumerate() {
        if step > 0 {
            sleep(Duration::from_secs(15)).await;
        }
        let next = Arc::new(AtomicU64::new(0));
        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let started = Instant::now();
        let mut tasks = tokio::task::JoinSet::new();
        for _ in 0..lanes {
            let (http, employees, period, next, origin, stopped) = (
                http.clone(),
                employees.clone(),
                period.clone(),
                next.clone(),
                origin.clone(),
                stopped.clone(),
            );
            tasks.spawn(async move {
                let mut reads = Vec::new();
                loop {
                    if stopped.load(Ordering::SeqCst) {
                        break;
                    }
                    let index = next.fetch_add(1, Ordering::SeqCst) as usize;
                    let Some(employee) = employees.get(index) else {
                        break;
                    };
                    let fetched = Instant::now();
                    let outcome = read_here(&http, &origin, employee, &period).await;
                    let ms = fetched.elapsed().as_millis();
                    if outcome.is_err() {
                        stopped.store(true, Ordering::SeqCst);
                    }
                    reads.push((ms, outcome));
                }
                reads
            });
        }
        let mut reads = Vec::new();
        while let Some(lane) = tasks.join_next().await {
            reads.extend(lane.unwrap());
        }
        let elapsed = started.elapsed().as_millis();
        let mut times = reads.iter().map(|(ms, _)| *ms).collect::<Vec<_>>();
        times.sort();
        let mut refusals = std::collections::BTreeMap::<String, usize>::new();
        for (_, outcome) in &reads {
            if let Err(label) = outcome {
                *refusals.entry(label.clone()).or_default() += 1;
            }
        }
        let valid = reads.iter().filter(|(_, o)| o.is_ok()).count();
        eprintln!(
            "LEVEL {}",
            json!({"lanes":lanes,"reads":reads.len(),"valid":valid,"elapsedMs":elapsed,
                "p50Ms":times.get(times.len()/2),"p90Ms":times.get(times.len()*9/10),
                "maxMs":times.last(),"refusals":refusals})
        );
        if !refusals.is_empty() {
            eprintln!("LEVEL {}", json!({"stopped":"request_refused"}));
            break;
        }
    }
    Ok(())
}
