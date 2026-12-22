use super::*;

#[test]
fn release_origins_are_required_canonical_distinct_and_overridable() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let args = vec![
        "status".into(),
        "--root".into(),
        root.to_str().unwrap().into(),
    ];
    assert!(Options::parse(&args).is_err());
    io::private_directory(&root.join("config")).unwrap();
    let config = root.join("config/release.json");
    for origin in [
        "",
        "http://dev.dispatch.test",
        "https://dev.dispatch.test/",
        "https://dev.dispatch.test/path",
        "https://dev.dispatch.test?query=1",
        "https://dev.dispatch.test#fragment",
        "https://user:password@dev.dispatch.test",
        PRODUCTION,
    ] {
        io::write_json(
            &config,
            &json!({"devOrigin":origin,"productionOrigin":PRODUCTION}),
        )
        .unwrap();
        assert!(Options::parse(&args).is_err(), "invalid origin accepted");
    }
    io::write_json(
        &config,
        &json!({"devOrigin":DEV,"productionOrigin":PRODUCTION}),
    )
    .unwrap();
    let options = Options::parse(&args).unwrap();
    assert_eq!(options.origins.dev, DEV);
    assert_eq!(options.origins.production, PRODUCTION);
    let mut override_args = args.clone();
    override_args.extend(["--dev-origin", "https://other-dev.example.test"].map(String::from));
    assert_eq!(
        Options::parse(&override_args).unwrap().origins.dev,
        "https://other-dev.example.test"
    );
    override_args.extend(["--dev-origin", DEV].map(String::from));
    assert!(Options::parse(&override_args).is_err());
    fs::remove_file(&config).unwrap();
    let mut explicit = args.clone();
    explicit.extend(["--dev-origin", DEV, "--production-origin", PRODUCTION].map(String::from));
    assert!(Options::parse(&explicit).is_ok());
    io::write_json(
        &config,
        &json!({"devOrigin":DEV,"productionOrigin":PRODUCTION,"extra":true}),
    )
    .unwrap();
    assert!(Options::parse(&args).is_err());
}
