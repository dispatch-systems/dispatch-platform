use crate::{
    Result, artifact,
    io::Native,
    management, require,
    updater::{Environment, Updater},
};
use serde_json::{Value, json};
use std::path::Path;

pub fn run(args: &[String]) -> Result<()> {
    if args.first().is_some_and(|s| s == "setup") {
        return crate::setup::run(&args[1..], &Native);
    }
    if args.first().is_some_and(|s| s == "ci") {
        return crate::ci::run(&args[1..]);
    }
    if args.first().is_some_and(|s| s == "release") {
        let result = crate::release::run(&args[1..], &Native)?;
        if !result.is_null() {
            println!("{result}");
        }
        return Ok(());
    }
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "Dispatch host management: capabilities | release --help | artifact <inventory|write|verify|unpack> ... | <dev|production> --root PATH [--verify|--verify-management|--install-management] | production --root PATH [--release VERSION|--rollback] | dev --root PATH --wait COMMIT [--timeout SECONDS]"
        );
        return Ok(());
    }
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let output = match args.as_slice() {
        ["capabilities"] => json!({"hostManagement":1,"artifactFormat":3}),
        ["artifact", "inventory", root] => {
            serde_json::to_value(artifact::inventory(Path::new(root))?)?
        }
        ["artifact", "write", root, version] => {
            serde_json::to_value(artifact::write_manifest(Path::new(root), version)?)?
        }
        ["artifact", "verify", root] => {
            serde_json::to_value(artifact::verify(Path::new(root), None)?)?
        }
        ["artifact", "verify", root, commit] => {
            serde_json::to_value(artifact::verify(Path::new(root), Some(commit))?)?
        }
        ["artifact", "unpack", archive, destination] => {
            artifact::unpack(Path::new(archive), Path::new(destination))?;
            Value::Null
        }
        [environment, rest @ ..] if matches!(*environment, "dev" | "production") => {
            let environment = if *environment == "dev" {
                Environment::Dev
            } else {
                Environment::Production
            };
            let mut root = None;
            let mut mode = "update";
            let (mut commit, mut timeout, mut release) = (None, None, None);
            let mut iter = rest.iter();
            while let Some(arg) = iter.next() {
                match *arg {
                    "--root" => {
                        require(root.is_none(), "Duplicate root")?;
                        root = Some(*iter.next().ok_or("Root required")?);
                    }
                    "--verify" | "--verify-management" | "--install-management" | "--rollback" => {
                        require(mode == "update", "Choose one operation")?;
                        mode = arg;
                    }
                    "--wait" => {
                        require(mode == "update", "Choose one operation")?;
                        mode = arg;
                        commit = Some(*iter.next().ok_or("Commit required")?);
                    }
                    "--release" => {
                        require(mode == "update", "Choose one operation")?;
                        mode = arg;
                        release = Some(*iter.next().ok_or("Version required")?);
                    }
                    "--timeout" => {
                        require(timeout.is_none(), "Duplicate timeout")?;
                        timeout = Some(iter.next().ok_or("Timeout required")?.parse::<u64>()?);
                    }
                    _ => return Err("Unknown updater argument".into()),
                }
            }
            require(
                timeout.is_none() || mode == "--wait",
                "A timeout applies only to --wait",
            )?;
            let updater = Updater::new(
                Path::new(root.ok_or("Root required")?),
                environment,
                &Native,
            )?;
            match mode {
                "--wait" => updater.wait(commit.unwrap_or(""), timeout.unwrap_or(900))?,
                "--rollback" => updater.rollback()?,
                "--release" => {
                    updater.install_release(release.unwrap_or(""))?;
                    Value::Null
                }
                "--verify" => {
                    updater.verify()?;
                    Value::Null
                }
                "--verify-management" => {
                    updater.verify()?;
                    require(
                        !management::drift(&updater)?,
                        "Installed host updater differs from the active runtime",
                    )?;
                    Value::Null
                }
                "--install-management" => {
                    management::install_bundle(&updater)?;
                    Value::Null
                }
                _ => {
                    updater.run_locked()?;
                    Value::Null
                }
            }
        }
        _ => return Err("Unknown host command; use --help".into()),
    };
    println!("{output}");
    Ok(())
}
