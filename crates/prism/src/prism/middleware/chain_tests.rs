use super::*;

type Step = fn(&[u8], &MiddlewareCtx) -> Result<MiddlewareOutput, MiddlewareError>;

struct Stage(&'static str, Step);

impl Middleware for Stage {
    fn name(&self) -> &str {
        self.0
    }

    fn apply(&self, data: &[u8], ctx: &MiddlewareCtx) -> Result<MiddlewareOutput, MiddlewareError> {
        (self.1)(data, ctx)
    }
}

fn stage(step: Step) -> SharedMiddleware {
    Arc::new(Stage("stage", step))
}

#[test]
fn parse_keeps_the_latest_rewrite_as_input_until_a_nonblank_host_wins() {
    let chain = ChainMiddleware::new(vec![
        Arc::new(Stage(" ", |_, _| panic!("blank names are ignored"))),
        stage(|data, ctx| {
            assert_eq!(ctx.phase, MiddlewarePhase::Parse);
            assert_eq!(data, b"original");
            Err(MiddlewareError::NeedMoreData)
        }),
        stage(|_, _| {
            Ok(MiddlewareOutput {
                host: Some(" ".into()),
                rewrite: Some(b"replacement".to_vec()),
            })
        }),
        stage(|data, _| {
            assert_eq!(data, b"replacement");
            Err(MiddlewareError::Fatal("ignored".into()))
        }),
        stage(|data, _| {
            assert_eq!(data, b"replacement");
            Ok(MiddlewareOutput {
                host: Some(" Host.TEST ".into()),
                rewrite: Some(vec![]),
            })
        }),
        stage(|_, _| panic!("first host wins")),
    ]);

    assert_eq!(
        chain.parse(b"original").unwrap(),
        ("host.test".into(), Some(vec![]))
    );
}

#[test]
fn a_partial_parse_only_wins_when_no_host_matches() {
    let mut stages = vec![
        stage(|_, _| Err(MiddlewareError::NoMatch)),
        stage(|_, _| Err(MiddlewareError::Fatal("ignored".into()))),
    ];
    assert!(matches!(
        ChainMiddleware::new(stages.clone()).parse(b""),
        Err(MiddlewareError::NoMatch)
    ));
    stages.push(stage(|_, _| Err(MiddlewareError::NeedMoreData)));
    assert!(matches!(
        ChainMiddleware::new(stages).parse(b""),
        Err(MiddlewareError::NeedMoreData)
    ));
}

#[test]
fn rewrite_forwards_empty_replacements_and_ignores_errors_and_hosts() {
    let noop = ChainMiddleware::new(vec![stage(|_, _| Ok(MiddlewareOutput::default()))]);
    assert!(noop.rewrite(b"input", "upstream").is_none());
    let chain = ChainMiddleware::new(vec![
        stage(|data, ctx| {
            assert_eq!(data, b"input");
            assert_eq!(ctx.phase, MiddlewarePhase::Rewrite);
            assert_eq!(ctx.selected_upstream.as_deref(), Some("upstream"));
            Ok(MiddlewareOutput {
                host: Some("ignored".into()),
                rewrite: Some(vec![]),
            })
        }),
        stage(|_, _| Err(MiddlewareError::NeedMoreData)),
        stage(|data, _| {
            assert!(data.is_empty());
            Ok(MiddlewareOutput {
                host: None,
                rewrite: Some(b"output".to_vec()),
            })
        }),
        stage(|_, _| Err(MiddlewareError::Fatal("ignored".into()))),
    ]);
    assert_eq!(
        chain.rewrite(b"input", " upstream "),
        Some(b"output".to_vec())
    );
}
