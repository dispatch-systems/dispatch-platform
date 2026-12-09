use super::*;

#[test]
fn missing_notes_are_generated_from_the_merged_prs() {
    for served in [true, false] {
        let f = Fixture::new();
        git(
            &f.root,
            &["tag", "v0.9.0", &format!("{}^1", f.system.commit)],
        );
        f.system.listed.replace(vec![
            json!({"tag_name":"v0.9.0","draft":false,"prerelease":false}),
        ]);
        if served {
            f.system.pulls.borrow_mut().insert(
                8,
                json!({"title":"feat(communications): accept the change",
                    "body":"Problem\n\nIt broke.\n\nChange\n\nThe accepted change.\nIn one paragraph.\n\nMore.\n\nVerification\n\nTests.\n"}),
            );
        }
        let release = f.release();
        io::private_directory(&release.directory).unwrap();
        let prepared = release.prepare(&f.system.commit).unwrap();
        release.ensure_draft(&prepared).unwrap();
        let notes = fs::read_to_string(&release.notes).unwrap();
        // GitHub's title and body, or without them the title the merge commit names.
        assert_eq!(
            notes,
            if served {
                "## Communications\n\n- The accepted change. In one paragraph.\n\nIncludes [#8](https://github.com/dispatch-systems/dispatch-platform/pull/8).\n"
            } else {
                "## General\n\n- Accepted.\n\nIncludes [#8](https://github.com/dispatch-systems/dispatch-platform/pull/8).\n"
            }
        );
        assert_eq!(
            fs::read_to_string(release.output.join("notes.md")).unwrap(),
            notes
        );
    }
    // Notes already written are kept.
    let f = Fixture::new();
    let prepared = f.prepare();
    f.release().ensure_draft(&prepared).unwrap();
    assert_eq!(
        fs::read_to_string(&f.release().notes).unwrap(),
        "Release notes\n"
    );
}

#[test]
fn notes_fetch_their_prs_a_hundred_to_a_query() {
    let f = Fixture::new();
    git(&f.root, &["tag", "v0.9.0", "main"]);
    f.system.listed.replace(vec![
        json!({"tag_name":"v0.9.0","draft":false,"prerelease":false}),
    ]);
    let titles: Vec<_> = (1..=250)
        .map(|n| format!("feat(slack): change {n}"))
        .collect();
    let head = squash_merges(&f.root, &titles);
    for n in 1..=250 {
        f.system.pulls.borrow_mut().insert(
            n,
            json!({"title":titles[n as usize - 1],"body":format!("## Summary\n\nSummary {n}.\n")}),
        );
    }
    let release = f.release();
    io::private_directory(&release.directory).unwrap();
    release.generate_notes(&head).unwrap();
    assert_eq!(f.system.count(&["gh", "api", "graphql"]), 3);
    let lines: Vec<_> = (1..=250).rev().map(|n| format!("- Summary {n}.")).collect();
    assert!(
        fs::read_to_string(&release.notes)
            .unwrap()
            .starts_with(&format!("## Slack\n\n{}\n\nIncludes ", lines.join("\n")))
    );
}
