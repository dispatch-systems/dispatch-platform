//! What `dispatchdev test` runs, as values: a command of the plan, made of the steps a run takes
//! in turn, each knowing whether it builds and whether it runs tests.
use crate::Result;
use serde::{Serialize, Serializer};
use std::fmt;

/// Packages the runtime for the browser tests with the debug backend, which the run's own Rust
/// builds share or the build cache holds, where a release build takes minutes. A PR's checks do
/// the same; main's test the release build.
const PACKAGE: &str = "npm run build -- --debug";
/// Builds or reuses the browser tests' assessment fixture. It runs as the running dispatchdev, so
/// a checkout whose own copy predates `--fixture` still gets it.
const FIXTURE: &str = "dispatchdev build --fixture";
/// Builds or reuses the debug backend the API and native tests run against.
const BUILD: &str = "tooling/cli/dispatchdev build";

/// What a step does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Builds the debug backend.
    Build,
    /// Packages the browser tests' runtime, whose fixture is made after it.
    Package,
    /// Makes the browser tests' assessment fixture.
    Fixture,
    /// Builds Rust tests and runs them.
    Rust,
    /// Runs tests against what the steps before it built.
    Tests,
}
impl Kind {
    /// The kind `tooling/testing/owner-tests.ts --list` calls `name`.
    pub fn named(name: &str) -> Result<Self> {
        Ok(match name {
            "build" => Self::Build,
            "package" => Self::Package,
            "rust" => Self::Rust,
            "tests" => Self::Tests,
            _ => {
                return Err(format!("owner-tests.ts lists an unknown kind of step: {name}").into());
            }
        })
    }
    /// Whether it builds, and so waits its turn for a build slot (`crate::slot`).
    pub fn builds(self) -> bool {
        match self {
            Self::Build | Self::Package | Self::Fixture | Self::Rust => true,
            Self::Tests => false,
        }
    }
    /// Whether it runs tests, and so waits its turn for the test slot.
    pub fn tests(self) -> bool {
        match self {
            Self::Rust | Self::Tests => true,
            Self::Build | Self::Package | Self::Fixture => false,
        }
    }
}

/// One step of a run, in the run's build folder.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Step {
    #[serde(skip)]
    pub kind: Kind,
    pub command: String,
}
impl Step {
    pub fn new(kind: Kind, command: impl Into<String>) -> Self {
        Self {
            kind,
            command: command.into(),
        }
    }
    pub fn build() -> Self {
        Self::new(Kind::Build, BUILD)
    }
    pub fn package() -> Self {
        Self::new(Kind::Package, PACKAGE)
    }
    pub fn fixture() -> Self {
        Self::new(Kind::Fixture, FIXTURE)
    }
    pub fn rust(command: impl Into<String>) -> Self {
        Self::new(Kind::Rust, command)
    }
    pub fn tests(command: impl Into<String>) -> Self {
        Self::new(Kind::Tests, command)
    }
    /// The step an older checkout's `owner-tests.ts --list` gives by its command alone.
    pub fn unnamed(command: &str) -> Self {
        let kind = match command {
            BUILD => Kind::Build,
            PACKAGE => Kind::Package,
            _ if command.starts_with("cargo ") => Kind::Rust,
            _ => Kind::Tests,
        };
        Self::new(kind, command)
    }
}

/// A command of the plan: tests with the build they need before them, or a step alone. It is
/// shown as one shell line.
#[derive(Clone, Debug, PartialEq)]
pub struct Command(pub Vec<Step>);
impl Command {
    /// The steps a run takes for it: its own, and the fixture once the runtime is packaged.
    pub fn steps(&self) -> impl Iterator<Item = Step> {
        self.0.iter().flat_map(|step| {
            let fixture = (step.kind == Kind::Package).then(Step::fixture);
            [step.clone()].into_iter().chain(fixture)
        })
    }
}
impl From<Step> for Command {
    fn from(step: Step) -> Self {
        Self(vec![step])
    }
}
impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let steps: Vec<&str> = self.0.iter().map(|step| step.command.as_str()).collect();
        f.write_str(&steps.join(" && "))
    }
}
impl Serialize for Command {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}
/// The steps of `commands`, in the order a run takes them.
pub fn steps(commands: &[Command]) -> Vec<Step> {
    commands.iter().flat_map(Command::steps).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packaging_the_runtime_is_followed_by_its_fixture_and_each_build_is_a_step_of_its_own() {
        let specs = || Step::tests("npm run test:ui -- app/tests/browser/a.spec.ts");
        let rust = || Step::rust("cargo test --locked -p dispatch-core");
        let run = |commands: &[Command]| -> Vec<(String, bool, bool)> {
            steps(commands)
                .into_iter()
                .map(|step| (step.command, step.kind.builds(), step.kind.tests()))
                .collect()
        };
        let packaged = [
            ("cargo test --locked -p dispatch-core".into(), true, true),
            ("npm run build -- --debug".into(), true, false),
            ("dispatchdev build --fixture".into(), true, false),
            (
                "npm run test:ui -- app/tests/browser/a.spec.ts".into(),
                false,
                true,
            ),
        ];
        let changed = [rust().into(), Command(vec![Step::package(), specs()])];
        assert_eq!(run(&changed), packaged);
        // The fixture is a run's own step: the command shown leaves it out.
        assert_eq!(
            changed[1].to_string(),
            "npm run build -- --debug && npm run test:ui -- app/tests/browser/a.spec.ts"
        );
        // An owner's tests list the packaging as a command of its own.
        let owned = [rust().into(), Step::package().into(), specs().into()];
        assert_eq!(run(&owned), packaged);
        // The debug build before API tests is a step of its own too, so it waits for a build
        // slot where the run says so.
        let api = Command(vec![Step::build(), Step::tests("npx tsx --test a.test.ts")]);
        assert_eq!(
            run(&[api]),
            [
                ("tooling/cli/dispatchdev build".into(), true, false),
                ("npx tsx --test a.test.ts".into(), false, true),
            ]
        );
    }
}
