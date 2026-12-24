//! The `dispatchdev` executable: it finds the command its first argument names and runs it.
mod commands;
mod line;

use commands::{Run, find, help, scaffold, unknown};
use dispatchdev_cli::Result;

fn run() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut command = args.next().ok_or_else(help)?;
    let mut rest: Vec<String> = args.collect();
    if matches!(command.as_str(), "help" | "--help" | "-h") {
        command = "help".to_owned();
        rest.retain(|arg| !matches!(arg.as_str(), "--help" | "-h"));
    }
    let spec = find(&command).ok_or_else(|| unknown(&command))?;
    match spec.run {
        Run::Scaffolder => scaffold(spec.name, rest),
        Run::Here(_) if rest.iter().any(|arg| arg == "--help" || arg == "-h") => {
            println!("{}", spec.help());
            Ok(())
        }
        Run::Here(run) => run(&line::parse(spec, rest)?),
    }
}
fn main() {
    // A reader that stops early, as `| head` does, ends it quietly, as other commands end.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    let result = dispatchdev_cli::signals::install().and_then(|()| run());
    dispatchdev_cli::signals::finish();
    if let Err(error) = result {
        let message = error.to_string();
        if !message.is_empty() {
            eprintln!("{message}");
        }
        std::process::exit(1);
    }
}
