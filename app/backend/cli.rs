use dispatch_core::{
    Changes, Error, Result, State,
    accounts::browser::{self, Access},
    backups::{
        self, Vault,
        restore::{self, Refusal},
    },
    cancelled,
    collection::{browser::browseros, jobs, readers, verification},
    ensure,
    foundation::{config::Config, observability},
    manifest::{commands::Commands, registry},
    server::{
        http, mail,
        operations::{self, Lock},
        startup,
    },
    supervise,
};
use std::{future::Future, io::Read, path::Path};
use tokio::{sync::watch, task::JoinHandle};

/// Runs the command the process was given, `serve` without one.
pub async fn run() -> Result<()> {
    crate::install();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(String::as_str).unwrap_or("serve");
    match command {
        // Needs nothing but its arguments.
        "browseros-worker" => browser_worker(&args).await,
        "restore" => restore_copy(&args),

        // Needs the configuration, and leaves alone the lock a running server holds.
        "observation-session" => mint_session(&Config::load()?, &args, Access::Read),
        // It acts as the platform owner, and only on Dev: mint refuses it elsewhere.
        "agent-session" => mint_session(&Config::load()?, &args, Access::Write),
        "support-provider-egress" => provider_egress(Config::load()?, &args).await,
        "status" => {
            println!("{}", operations::status(&Config::load()?)?);
            Ok(())
        }
        "upgrade-check" => upgrade_check(&Config::load()?, &args),
        // Each family of commands says why it needs no lock.
        _ if let Some(family) = family(command) => {
            println!("{}", (family.run)(&Config::load()?, &args)?);
            Ok(())
        }

        // Needs the configuration and the platform's lock.
        "support-verify-collection" => verify_collection(Config::load()?, &args).await,
        "serve" => {
            let (config, _lock) = locked()?;
            serve(config).await
        }
        "bootstrap" => {
            let (config, _lock) = locked()?;
            bootstrap(config, &args)
        }
        "seed" => {
            let (config, _lock) = locked()?;
            operations::seed(&startup::prepare_storage(config)?)
        }
        // The backups' bucket: what it holds, and putting one back.
        "backups" => stored(&args).await,
        "backup" => {
            let (config, _lock) = locked()?;
            backup(&config, &args)
        }
        // A missing configuration or a held lock is answered before a name nothing has.
        _ => {
            let _locked = locked()?;
            Err(Error::new(
                "usage_serve_bootstrap_seed_status_backup_restore_backups",
                400,
            ))
        }
    }
}

fn family(command: &str) -> Option<&'static Commands> {
    registry()
        .features
        .iter()
        .filter_map(|feature| feature.commands.as_ref())
        .find(|family| command.starts_with(family.prefix))
}

/// The configuration, and the platform's lock for as long as the caller keeps it.
fn locked() -> Result<(Config, Lock)> {
    let config = Config::load()?;
    let lock = Lock::acquire(&config.root)?;
    Ok((config, lock))
}

async fn browser_worker(args: &[String]) -> Result<()> {
    ensure(args.len() == 2, "invalid_browser_worker_arguments", 400)?;
    browseros::worker_main(&args[1]).await
}

fn restore_copy(args: &[String]) -> Result<()> {
    ensure(args.len() == 3, "usage_restore_backup_empty_target", 400)?;
    println!(
        "{}",
        operations::restore(Path::new(&args[1]), Path::new(&args[2]))?
    );
    Ok(())
}

fn mint_session(config: &Config, args: &[String], access: Access) -> Result<()> {
    ensure(
        (2..=3).contains(&args.len()),
        "usage_session_output_optional_owner",
        400,
    )?;
    println!(
        "{}",
        browser::mint(
            config,
            Path::new(&args[1]),
            args.get(2).map(String::as_str),
            access
        )?
    );
    Ok(())
}

async fn provider_egress(config: Config, args: &[String]) -> Result<()> {
    ensure(args.len() == 3, "invalid_verification_arguments", 400)?;
    verification::provider_egress(config, &args[1], Path::new(&args[2])).await
}

/// Starts a restored copy at the root it names, never the configured one, and fails as that
/// start fails.
fn upgrade_check(config: &Config, args: &[String]) -> Result<()> {
    ensure(args.len() == 2, "usage_upgrade_check_restored_root", 400)?;
    let (report, started) = operations::upgrade_check(config, Path::new(&args[1]))?;
    println!("{report}");
    started
}

async fn verify_collection(config: Config, args: &[String]) -> Result<()> {
    ensure(args.len() == 1, "invalid_verification_arguments", 400)?;
    let _lock = Lock::acquire(&config.root)?;
    let mut input = Vec::new();
    std::io::stdin().take(16385).read_to_end(&mut input)?;
    let authority = browseros::VerificationAuthority::load(&config)?;
    println!("{}", verification::run(config, &input, authority).await?);
    Ok(())
}

fn bootstrap(config: Config, args: &[String]) -> Result<()> {
    ensure(args.len() == 4, "usage_bootstrap_email_first_last", 400)?;
    ensure(
        unsafe { libc::isatty(libc::STDIN_FILENO) } == 0,
        "password_required_on_stdin",
        400,
    )?;
    let mut password = String::new();
    std::io::stdin().take(1024).read_to_string(&mut password)?;
    let db = startup::prepare_storage(config)?;
    println!(
        "{}",
        operations::bootstrap(
            &db,
            &args[1],
            &args[2],
            &args[3],
            password.trim_end_matches(['\r', '\n'])
        )?
    );
    Ok(())
}

fn backup(config: &Config, args: &[String]) -> Result<()> {
    ensure(args.len() == 2, "usage_backup_destination", 400)?;
    println!("{}", operations::backup(config, Path::new(&args[1]))?);
    Ok(())
}

/// `backups list`, and `backups restore <id>` with the server stopped: an operator reads them, so
/// each says what it did, or what's wrong and what to do, in plain lines.
async fn stored(args: &[String]) -> Result<()> {
    let args: Vec<&str> = args[1..].iter().map(String::as_str).collect();
    let config = Config::load()?;
    let done = match (args.as_slice(), &config.backups) {
        (["list"] | ["restore", _], None) => Err(Refusal(format!(
            "Set {} and its other four BACKUPS_ settings first: the bucket, its token and the key.",
            config.setting_variable("BACKUPS_KEY")
        ))),
        (["list"], Some(store)) => restore::list(&Vault::new(store)?).await,
        (["restore", id], Some(store)) => match Lock::acquire(&config.root) {
            Ok(_lock) => restore::restore(&config, &Vault::new(store)?, id).await,
            Err(error) if error.code == "stop_services_before_operation" => Err(Refusal(
                "Stop the server first, then run this again.".into(),
            )),
            Err(error) => Err(error.into()),
        },
        _ => Err(Refusal(
            "Use `dispatch-backend backups list` or `dispatch-backend backups restore <id>`."
                .into(),
        )),
    };
    if let Err(refusal) = done {
        eprintln!("{refusal}");
        std::process::exit(1);
    }
    Ok(())
}

async fn serve(config: Config) -> Result<()> {
    ensure(
        config.platform().join("accounts.sqlite").is_file(),
        "run_bootstrap_before_starting",
        503,
    )?;
    let state = State::new(config.clone())?;
    state.write(Changes::Everything, startup::recover).await?;
    let listener =
        tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, config.port)).await?;
    let stop = state.stopping.clone();
    let mailer = {
        let (state, stopping) = (state.clone(), stop.subscribe());
        async move {
            mail::mailer(state, stopping).await;
            Ok(())
        }
    };
    // Each with the code for its supervisor failing; `supervise` answers for the task itself.
    // Where several fail, the first here is the one reported.
    let tasks = [
        (
            "scheduler_failed",
            start(jobs::start(state.clone(), stop.subscribe()), &stop),
        ),
        (
            "readers_failed",
            start(readers::start(state.clone(), stop.subscribe()), &stop),
        ),
        ("mailer_failed", start(mailer, &stop)),
        (
            "backups_failed",
            start(backups::keeper(state.clone(), stop.subscribe()), &stop),
        ),
    ];
    observability::event(
        "info",
        "core.started",
        serde_json::json!({"environment":config.environment.as_str(),"port":config.port,"release":config.release}),
    );
    let served = axum::serve(
        listener,
        http::router(state.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown(stop.clone()))
    .await;
    stop.send_replace(true);
    state.browsers.close().await;
    // Every task ends before any failure is answered.
    let mut ended = Vec::new();
    for (failure, task) in tasks {
        ended.push(task.await.unwrap_or_else(|_| Err(Error::new(failure, 500))));
    }
    ended.into_iter().collect::<Result<()>>()?;
    Ok(served?)
}

fn start(
    task: impl Future<Output = Result<()>> + Send + 'static,
    stop: &watch::Sender<bool>,
) -> JoinHandle<Result<()>> {
    tokio::spawn(supervise(task, stop.clone()))
}

/// Waits for a signal to stop, or for the platform stopping on its own, and tells every task.
async fn shutdown(stop: watch::Sender<bool>) {
    let mut stopping = stop.subscribe();
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("SIGTERM handler");
    tokio::select! {_=tokio::signal::ctrl_c()=>{},_=term.recv()=>{},_=cancelled(&mut stopping)=>{}};
    stop.send_replace(true);
}
