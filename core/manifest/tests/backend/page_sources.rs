use super::{host_alone, local};

#[test]
fn an_address_is_a_host_alone() {
    for origin in ["https://games.example.test", "https://a-1.example.test"] {
        assert!(host_alone(origin), "{origin}");
        assert!(!local(origin), "{origin}");
    }
    for origin in [
        "https://games.example.test/",
        "https://games.example.test:8443",
        "https://games.example.test; script-src *",
        "https://user@example.test",
        "https://localhost",
        "http://games.example.test",
        "",
    ] {
        assert!(!host_alone(origin) && !local(origin), "{origin}");
    }
    assert!(local("http://localhost:8787"));
    for origin in [
        "http://localhost",
        "http://localhost:0",
        "http://localhost:+80",
        "http://localhost:80/",
    ] {
        assert!(!local(origin), "{origin}");
    }
}
