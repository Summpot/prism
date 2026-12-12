use super::*;
use std::sync::Arc;

fn noop_router(cfg: config::RouteConfig) -> Router {
    struct NoopChain;
    impl crate::prism::middleware::MiddlewareChain for NoopChain {
        fn name(&self) -> &str {
            "noop"
        }

        fn parse(
            &self,
            _prelude: &[u8],
        ) -> Result<(String, Option<Vec<u8>>), crate::prism::middleware::MiddlewareError> {
            Err(crate::prism::middleware::MiddlewareError::NoMatch)
        }

        fn rewrite(&self, _prelude: &[u8], _selected_upstream: &str) -> Option<Vec<u8>> {
            None
        }
    }

    let chain = Arc::new(NoopChain) as crate::prism::middleware::SharedMiddlewareChain;
    Router::new(vec![(cfg, chain)])
}

#[test]
fn wildcard_substitution() {
    let cfg = config::RouteConfig {
        host: vec!["*.labs.example.com".into()],
        upstreams: vec!["$1.backend:25565".into()],
        strategy: "sequential".into(),
        middlewares: vec!["noop".into()],
    };

    let r = noop_router(cfg);
    let res = r.resolve("play.labs.example.com").expect("match");
    assert_eq!(res.upstreams[0], "play.backend:25565");
    assert_eq!(res.captures, vec!["play".to_string()]);
}

#[test]
fn wildcard_tunnel_service_substitution() {
    let cfg = config::RouteConfig {
        host: vec!["*.example.com".into()],
        upstreams: vec!["tunnel:$1".into()],
        strategy: "sequential".into(),
        middlewares: vec!["noop".into()],
    };

    let r = noop_router(cfg);
    let res = r.resolve("atm10sky.example.com").expect("match");
    assert_eq!(res.upstreams[0], "tunnel:atm10sky");
    assert_eq!(res.captures, vec!["atm10sky".to_string()]);

    let res = r.resolve("gto.example.com").expect("match");
    assert_eq!(res.upstreams[0], "tunnel:gto");
}

#[test]
fn wildcard_strips_handshake_port_suffix() {
    let cfg = config::RouteConfig {
        host: vec!["*.example.com".into()],
        upstreams: vec!["tunnel:$1".into()],
        strategy: "sequential".into(),
        middlewares: vec!["noop".into()],
    };

    let r = noop_router(cfg);
    // Minecraft clients sometimes embed host:port in the handshake address string.
    let res = r
        .resolve("atm10sky.example.com:25565")
        .expect("match with port");
    assert_eq!(res.host, "atm10sky.example.com");
    assert_eq!(res.upstreams[0], "tunnel:atm10sky");
}

#[test]
fn normalize_routing_host_variants() {
    assert_eq!(
        normalize_routing_host(" ATM10Sky.Example.COM. "),
        "atm10sky.example.com"
    );
    assert_eq!(
        normalize_routing_host("atm10sky.example.com:25565"),
        "atm10sky.example.com"
    );
    assert_eq!(normalize_routing_host("[::1]:25565"), "::1");
    assert_eq!(normalize_routing_host("2001:db8::1"), "2001:db8::1");
}

fn route(patterns: &[&str], strategy: &str) -> config::RouteConfig {
    config::RouteConfig {
        host: patterns.iter().map(|s| s.to_string()).collect(),
        upstreams: vec!["a".into(), "tunnel:$1".into(), "c".into()],
        strategy: strategy.into(),
        middlewares: vec![],
    }
}

#[test]
fn exact_and_wildcard_patterns_share_one_match_order_and_round_robin_cursor() {
    let router = noop_router(route(&["api.test", "*.test"], " Round__ Robin "));
    let first = router.resolve("api.test").unwrap();
    assert_eq!(first.matched_host, "api.test");
    assert!(first.captures.is_empty());
    assert_eq!(first.upstreams, ["a", "tunnel:$1", "c"]);
    assert!(router.resolve("elsewhere").is_none());
    let second = router.resolve("Game.Test").unwrap();
    assert_eq!(second.captures, ["game"]);
    assert_eq!(second.upstreams, ["tunnel:game", "c", "a"]);
    assert_eq!(
        router.resolve("b.test").unwrap().upstreams,
        ["c", "a", "tunnel:b"]
    );
    assert_eq!(
        router.resolve("api.test").unwrap().upstreams,
        first.upstreams
    );
}

#[test]
fn random_candidates_keep_cyclic_failover_order_and_unknown_strategies_are_sequential() {
    let original = ["a", "tunnel:name", "c"];
    for strategy in ["", "unknown", "sequential", "random"] {
        let router = noop_router(route(&["*.test"], strategy));
        for _ in 0..16 {
            let actual = router.resolve("name.test").unwrap().upstreams;
            if strategy == "random" {
                assert_eq!(actual.len(), original.len());
                assert!(original.repeat(2).windows(3).any(|w| w == actual));
            } else {
                assert_eq!(actual, original);
            }
        }
    }
}

#[test]
fn captures_keep_raw_text_but_substitution_sanitizes_in_descending_index_order() {
    let router = noop_router(route(&["??????????.test", "*.test"], "sequential"));
    let many = router.resolve("abcdefghij.test").unwrap();
    assert_eq!(substitute_params("$10:$1:$09", &many.captures), "j:a:$09");
    let one = router.resolve("☀é-a_b.c.test").unwrap();
    assert_eq!(one.captures, ["☀é-a_b.c"]);
    assert_eq!(
        substitute_params("$1/$10/$2", &one.captures),
        "é-a_b.c/é-a_b.c0/$2"
    );
    assert_eq!(one.upstreams[1], "tunnel:é-a_b.c");
}

#[test]
fn direct_and_parsed_hosts_keep_the_second_cleanup_after_port_or_brackets() {
    use crate::prism::middleware::{ChainMiddleware, Middleware, MiddlewareCtx, MiddlewareOutput};
    struct Echo;
    impl Middleware for Echo {
        fn name(&self) -> &str {
            "echo"
        }
        fn apply(
            &self,
            bytes: &[u8],
            _: &MiddlewareCtx,
        ) -> Result<MiddlewareOutput, MiddlewareError> {
            Ok(MiddlewareOutput {
                host: Some(String::from_utf8(bytes.to_vec()).unwrap()),
                rewrite: Some(b"forward".to_vec()),
            })
        }
    }
    let chain = Arc::new(ChainMiddleware::new(vec![Arc::new(Echo)]));
    let router = Router::new(vec![(route(&["api.test", "::1", "."], ""), chain)]);
    for (input, expected) in [
        (" Api.Test.:443 ", "api.test"),
        ("[API.TEST.]:123", "api.test"),
        ("\0 API.TEST.\0", "api.test"),
        ("[::1]:120", "::1"),
        ("...", "."),
    ] {
        assert_eq!(router.resolve(input).unwrap().host, expected);
        let parsed = router.resolve_prelude(input.as_bytes()).unwrap().unwrap();
        assert_eq!(parsed.host, expected);
        assert_eq!(parsed.prelude_override, Some(b"forward".to_vec()));
    }
    // Callers outside route matching still consume a single pass.
    assert_eq!(normalize_routing_host("Api.Test.:443"), "api.test.");
    for input in ["", "\0", "[::1]:", "api.test:service", "APi.test:12:34"] {
        assert!(router.resolve(input).is_none());
    }
}
