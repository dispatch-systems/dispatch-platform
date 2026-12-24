//! A command's line: its flags, options and arguments, read as its `Spec` takes them.
use crate::commands::Spec;
use dispatchdev_cli::{Native, Result, Runner};
use std::{collections::BTreeMap, path::PathBuf};

/// A command's line: its flags, each option's values in order, and its other arguments, in
/// order.
pub struct Line {
    spec: &'static Spec,
    flags: Vec<String>,
    options: BTreeMap<String, Vec<String>>,
    pub arguments: Vec<String>,
}
/// Reads `args` as `spec` takes them, refusing what it doesn't take.
pub fn parse(spec: &'static Spec, args: Vec<String>) -> Result<Line> {
    let refuse = |what: &str| {
        format!(
            "{} takes no {what}. Run dispatchdev {} --help.",
            spec.name, spec.name
        )
    };
    let (mut flags, mut options, mut arguments) = (vec![], BTreeMap::new(), vec![]);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if !arg.starts_with("--") {
            arguments.push(arg);
            continue;
        }
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) => (name.to_owned(), Some(value.to_owned())),
            None => (arg.clone(), None),
        };
        if name == "--root" || spec.options.contains(&name.as_str()) {
            let value = match inline {
                Some(value) => value,
                None => args.next().ok_or_else(|| format!("{name} needs a value"))?,
            };
            options.entry(name).or_insert_with(Vec::new).push(value);
        } else if spec.flags.contains(&name.as_str()) && inline.is_none() {
            flags.push(name);
        } else {
            return Err(refuse(&arg).into());
        }
    }
    if let Some(extra) = arguments.get(spec.arguments) {
        return Err(refuse(extra).into());
    }
    Ok(Line {
        spec,
        flags,
        options,
        arguments,
    })
}
impl Line {
    pub fn flag(&self, name: &str) -> bool {
        self.flags.iter().any(|flag| flag == name)
    }
    /// The option's value, the last given.
    pub fn option(&self, name: &str) -> Option<&str> {
        self.values(name).last().copied()
    }
    /// Each value the option was given, in order: an option given more than once.
    pub fn values(&self, name: &str) -> Vec<&str> {
        self.options
            .get(name)
            .map(|values| values.iter().map(String::as_str).collect())
            .unwrap_or_default()
    }
    pub fn usage(&self) -> Box<dyn std::error::Error + Send + Sync> {
        format!("Usage: dispatchdev {}", self.spec.line()).into()
    }
    /// The one argument a command takes.
    pub fn name(&self) -> Result<&str> {
        self.arguments
            .first()
            .map(String::as_str)
            .ok_or_else(|| self.usage())
    }
    /// Refuses any option or flag but those `allowed` for `action`, one of the command's own.
    pub fn only(&self, action: &str, allowed: &[&str]) -> Result<()> {
        let mut given = self.options.keys().chain(&self.flags);
        match given.find(|name| *name != "--root" && !allowed.contains(&name.as_str())) {
            Some(name) => Err(format!("{} {action} takes no {name}.", self.spec.name).into()),
            None => Ok(()),
        }
    }
    /// The checkout to work on: `--root`, or the one the current directory is in.
    pub fn root(&self) -> Result<PathBuf> {
        checkout(self.option("--root"))
    }
}
/// The checkout to work on: `root`, or the one the current directory is in, by its real path, as
/// git reports it.
pub fn checkout(root: Option<&str>) -> Result<PathBuf> {
    if let Some(root) = root {
        return Ok(std::fs::canonicalize(root).unwrap_or_else(|_| PathBuf::from(root)));
    }
    let here = std::env::current_dir()?;
    Ok(Native
        .command(&["git", "rev-parse", "--show-toplevel"], Some(&here), 30)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .map(|top| PathBuf::from(top.trim()))
        .filter(|top| top.is_dir())
        .unwrap_or(here))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::find;
    #[test]
    fn options_take_their_value_after_them_or_after_an_equals_sign() {
        let browser = find("browser").unwrap();
        for args in [vec!["dev", "--out", "/x"], vec!["dev", "--out=/x"]] {
            let line = parse(browser, args.into_iter().map(String::from).collect()).unwrap();
            assert_eq!(line.option("--out"), Some("/x"));
            assert_eq!(line.name().unwrap(), "dev");
        }
        let refused = |args: &[&str]| {
            parse(browser, args.iter().map(|arg| arg.to_string()).collect())
                .err()
                .unwrap()
                .to_string()
        };
        assert!(refused(&["dev", "--keep"]).starts_with("browser takes no --keep"));
        assert!(refused(&["dev", "more"]).starts_with("browser takes no more"));
        assert_eq!(refused(&["dev", "--out"]), "--out needs a value");
    }
}
