use super::*;

const PLAIN: Frame = Frame {
    entry: "puzzles.word_search",
    title: "Word Search",
    allows: &[],
};

#[test]
fn a_frame_is_allowed_only_what_it_declares_beyond_the_dashboards_rules() {
    assert_eq!(
        PLAIN.policy(false),
        "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
         img-src 'self' data: blob:; media-src 'self' blob:; connect-src 'self'; \
         font-src 'self'; worker-src 'self'; object-src 'none'; base-uri 'none'; \
         frame-ancestors 'self'; form-action 'none'"
    );
    let engine = Frame {
        allows: &[
            ("script-src", "'wasm-unsafe-eval'"),
            ("worker-src", "blob:"),
        ],
        ..PLAIN
    };
    let policy = engine.policy(false);
    assert!(policy.contains("script-src 'self' 'wasm-unsafe-eval';"));
    assert!(policy.contains("worker-src 'self' blob:;"));
    // Every other rule is as the plain frame's.
    assert_eq!(
        policy
            .replace(" 'wasm-unsafe-eval'", "")
            .replace("worker-src 'self' blob:", "worker-src 'self'"),
        PLAIN.policy(false)
    );
}

#[test]
#[should_panic(expected = "a frame may not add to frame-ancestors")]
fn a_frame_cannot_let_another_address_show_it() {
    Frame {
        allows: &[("frame-ancestors", "https://elsewhere.example.com")],
        ..PLAIN
    }
    .check("/api/dsp/puzzles/frames/{frame}");
}

#[test]
#[should_panic(expected = "takes sources alone")]
fn a_frame_cannot_slip_another_rule_in_with_its_sources() {
    Frame {
        allows: &[("script-src", "'self'; frame-ancestors *")],
        ..PLAIN
    }
    .check("/api/dsp/puzzles/frames/{frame}");
}
