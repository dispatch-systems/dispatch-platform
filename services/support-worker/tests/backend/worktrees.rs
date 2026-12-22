use super::{add, ticket, whole};
use std::path::{Path, PathBuf};

const NAME: &str = "support-dev-0123456789abcdef0123456789abcdef";

/// Git's answer to `args` in `at`, which must succeed: as an author of the test's own, who signs
/// nothing, whatever this machine's Git is set to.
fn git(at: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@dispatch.test",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .current_dir(at)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// A throwaway clone beside where its worktree goes, and two commits of it: one whose packages
/// install, as it has none, and one that has no lockfile to install from.
struct Clone {
    _root: tempfile::TempDir,
    at: PathBuf,
    worktree: PathBuf,
    installs: String,
    fails: String,
}
impl Clone {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        // As Git names it: on a Mac the temporary folder is a link.
        let home = root.path().canonicalize().unwrap();
        let at = home.join("clone");
        std::fs::create_dir(&at).unwrap();
        git(&at, &["init", "-q", "-b", "main"]);
        let package = r#"{"name":"clone","version":"1.0.0"}"#;
        let lock = r#"{"name":"clone","version":"1.0.0","lockfileVersion":3,"requires":true,"packages":{"":{"name":"clone","version":"1.0.0"}}}"#;
        std::fs::write(at.join(".gitignore"), "node_modules\n").unwrap();
        std::fs::write(at.join("package.json"), package).unwrap();
        std::fs::write(at.join("package-lock.json"), lock).unwrap();
        git(&at, &["add", "."]);
        git(&at, &["commit", "-q", "-m", "installs"]);
        let installs = git(&at, &["rev-parse", "HEAD"]);
        std::fs::remove_file(at.join("package-lock.json")).unwrap();
        git(&at, &["commit", "-q", "-am", "fails"]);
        let fails = git(&at, &["rev-parse", "HEAD"]);
        Self {
            worktree: home.join(NAME),
            _root: root,
            at,
            installs,
            fails,
        }
    }

    /// A worktree as a claim cut off during its install leaves it: added, with some of its
    /// packages, and no branch.
    fn cut_off(&self) {
        self.cut_off_at(&self.worktree);
    }

    fn cut_off_at(&self, path: &Path) {
        let at = path.to_str().unwrap();
        git(
            &self.at,
            &["worktree", "add", "-q", "--detach", at, &self.installs],
        );
        std::fs::create_dir_all(path.join("node_modules/half")).unwrap();
    }

    fn worktrees(&self) -> usize {
        git(&self.at, &["worktree", "list"]).lines().count()
    }

    fn branched(&self) -> bool {
        !git(&self.at, &["for-each-ref", &format!("refs/heads/{NAME}")]).is_empty()
    }
}

#[tokio::test]
async fn a_worktree_has_its_branch_only_once_its_packages_are_in() {
    let clone = Clone::new();
    assert!(!whole(&clone.at, &clone.worktree, NAME).await.unwrap());
    // An install that fails leaves no folder, no branch and nothing Git lists, so the next
    // claim starts from nothing.
    let failed = add(&clone.at, &clone.worktree, NAME, &clone.fails).await;
    assert!(failed.unwrap_err().to_string().starts_with("npm failed"));
    assert!(!clone.worktree.exists() && !clone.branched());
    assert_eq!(clone.worktrees(), 1);
    assert!(!whole(&clone.at, &clone.worktree, NAME).await.unwrap());

    add(&clone.at, &clone.worktree, NAME, &clone.installs)
        .await
        .unwrap();
    assert_eq!(git(&clone.worktree, &["branch", "--show-current"]), NAME);
    assert_eq!(git(&clone.worktree, &["rev-parse", "HEAD"]), clone.installs);
    assert_eq!(git(&clone.worktree, &["status", "--porcelain"]), "");
    // Made whole, it is reused as it is, with what an agent has written in it.
    std::fs::write(clone.worktree.join("work"), "kept").unwrap();
    assert!(whole(&clone.at, &clone.worktree, NAME).await.unwrap());
    assert_eq!(
        std::fs::read_to_string(clone.worktree.join("work")).unwrap(),
        "kept"
    );
}

#[tokio::test]
async fn a_worktree_a_claim_left_unfinished_is_made_afresh() {
    let clone = Clone::new();
    clone.cut_off();
    assert!(!whole(&clone.at, &clone.worktree, NAME).await.unwrap());
    assert!(!clone.worktree.exists());
    assert_eq!(clone.worktrees(), 1);

    // One whose removal was cut off too: its folder gone, and Git still listing it.
    clone.cut_off();
    std::fs::remove_dir_all(&clone.worktree).unwrap();
    assert_eq!(clone.worktrees(), 2);
    assert!(!whole(&clone.at, &clone.worktree, NAME).await.unwrap());
    add(&clone.at, &clone.worktree, NAME, &clone.installs)
        .await
        .unwrap();
    assert_eq!(git(&clone.worktree, &["branch", "--show-current"]), NAME);
    assert_eq!(clone.worktrees(), 2);
    assert!(whole(&clone.at, &clone.worktree, NAME).await.unwrap());
}

#[tokio::test]
async fn a_folder_that_may_hold_work_is_never_removed() {
    // An unfinished worktree that holds a change.
    let clone = Clone::new();
    clone.cut_off();
    std::fs::write(clone.worktree.join("work"), "kept").unwrap();
    let refused = whole(&clone.at, &clone.worktree, NAME).await;
    assert!(refused.unwrap_err().to_string().starts_with("git failed"));
    assert_eq!(
        std::fs::read_to_string(clone.worktree.join("work")).unwrap(),
        "kept"
    );

    // Another clone's worktree at the path, as a clone replaced while its worktrees were kept
    // finds it: unchanged, and not this clone's to remove.
    let other = Clone::new();
    clone.cut_off_at(&other.worktree);
    let refused = whole(&other.at, &other.worktree, NAME).await;
    assert!(refused.unwrap_err().to_string().starts_with("git failed"));
    assert!(other.worktree.join("package.json").exists());

    // A branch whose folder is gone may hold an implementation's commits.
    let alone = Clone::new();
    git(&alone.at, &["branch", NAME]);
    let refused = whole(&alone.at, &alone.worktree, NAME).await;
    assert_eq!(
        refused.unwrap_err().to_string(),
        "A support branch of this name exists without its worktree"
    );
    assert!(alone.branched());
}

#[test]
fn a_worktree_is_named_only_by_an_id_its_cleanup_finds_again() {
    let own = "0123456789abcdef0123456789abcdef";
    assert_eq!(ticket(&format!("support_{own}")), Some(own));
    // One short of what the platform gives, one past it, none at all, another prefix, and
    // characters no id holds.
    for id in [
        format!("support_{}", &own[1..]),
        format!("support_{own}0"),
        "support_".to_owned(),
        format!("ticket_{own}"),
        format!("support_{}", own.replace('0', "g")),
    ] {
        assert_eq!(ticket(&id), None, "{id}");
    }
}
