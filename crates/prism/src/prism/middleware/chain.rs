//! Each phase borrows the prelude until a stage replaces it, even with empty bytes.
//! Only a parser may end a chain early with a host.

use super::MiddlewareError;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MiddlewarePhase {
    /// Extract routing host (and optionally normalize/strip custom headers).
    Parse = 0,
    /// Rewrite the captured prelude before proxying upstream.
    Rewrite = 1,
}

#[derive(Debug, Clone)]
pub struct MiddlewareCtx {
    pub phase: MiddlewarePhase,
    /// The selected upstream label (after any default port fill) for rewrite.
    ///
    /// For direct upstreams this is typically a dial address like `host:port`.
    /// For tunnel upstreams (`tunnel:<service>`), Prism skips rewrite unless a configured
    /// masquerade host (see `tunnel.services[].masquerade_host`) provides a real protocol host.
    #[allow(dead_code)]
    pub selected_upstream: Option<String>,
}

impl MiddlewareCtx {
    pub fn parse() -> Self {
        Self {
            phase: MiddlewarePhase::Parse,
            selected_upstream: None,
        }
    }

    pub fn rewrite(selected_upstream: &str) -> Self {
        Self {
            phase: MiddlewarePhase::Rewrite,
            selected_upstream: Some(selected_upstream.trim().to_string()),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct MiddlewareOutput {
    /// Routing host extracted by this middleware (lowercased by the host runtime).
    pub host: Option<String>,
    /// Replacement bytes for the captured prelude.
    pub rewrite: Option<Vec<u8>>,
}

pub trait Middleware: Send + Sync {
    fn name(&self) -> &str;
    fn apply(
        &self,
        prelude: &[u8],
        ctx: &MiddlewareCtx,
    ) -> Result<MiddlewareOutput, MiddlewareError>;
}

pub type SharedMiddleware = Arc<dyn Middleware>;

pub trait MiddlewareProvider: Send + Sync {
    fn get(&self, name: &str) -> anyhow::Result<SharedMiddleware>;

    fn chain(&self, names: &[String]) -> anyhow::Result<SharedMiddlewareChain> {
        let mut out: Vec<SharedMiddleware> = Vec::with_capacity(names.len());
        for n in names {
            out.push(self.get(n)?);
        }
        Ok(Arc::new(ChainMiddleware::new(out)))
    }
}

pub type SharedMiddlewareChain = Arc<dyn MiddlewareChain>;

pub trait MiddlewareChain: Send + Sync {
    #[allow(dead_code)]
    fn name(&self) -> &str;

    /// Apply middleware chain in parse mode.
    ///
    /// On success returns (host, maybe_rewritten_prelude).
    fn parse(&self, prelude: &[u8]) -> Result<(String, Option<Vec<u8>>), MiddlewareError>;

    /// Apply middleware chain in rewrite mode.
    ///
    /// Returns Some(new_prelude) if any middleware rewrote the buffer.
    fn rewrite(&self, prelude: &[u8], selected_upstream: &str) -> Option<Vec<u8>>;
}

pub struct ChainMiddleware {
    middlewares: Vec<SharedMiddleware>,
}

impl ChainMiddleware {
    pub fn new(middlewares: Vec<SharedMiddleware>) -> Self {
        let middlewares = middlewares
            .into_iter()
            .filter(|m| !m.name().trim().is_empty())
            .collect();
        Self { middlewares }
    }
}

impl MiddlewareChain for ChainMiddleware {
    fn name(&self) -> &str {
        "chain"
    }

    fn parse(&self, prelude: &[u8]) -> Result<(String, Option<Vec<u8>>), MiddlewareError> {
        let ctx = MiddlewareCtx::parse();

        let mut need_more = false;
        let mut rewritten: Option<Vec<u8>> = None;

        for m in &self.middlewares {
            let input = rewritten.as_deref().unwrap_or(prelude);
            match m.apply(input, &ctx) {
                Ok(out) => {
                    rewritten = out.rewrite.or(rewritten);

                    if let Some(host) = out.host {
                        let h = host.trim().to_ascii_lowercase();
                        if h.is_empty() {
                            continue;
                        }
                        return Ok((h, rewritten));
                    }
                }
                Err(MiddlewareError::NeedMoreData) => need_more = true,
                // A failed parser does not prevent later parsers from matching.
                Err(MiddlewareError::NoMatch | MiddlewareError::Fatal(_)) => {}
            }
        }

        if need_more {
            Err(MiddlewareError::NeedMoreData)
        } else {
            Err(MiddlewareError::NoMatch)
        }
    }

    fn rewrite(&self, prelude: &[u8], selected_upstream: &str) -> Option<Vec<u8>> {
        let ctx = MiddlewareCtx::rewrite(selected_upstream);

        let mut rewritten: Option<Vec<u8>> = None;
        for m in &self.middlewares {
            let input = rewritten.as_deref().unwrap_or(prelude);
            if let Ok(out) = m.apply(input, &ctx) {
                rewritten = out.rewrite.or(rewritten);
            }
        }
        rewritten
    }
}
