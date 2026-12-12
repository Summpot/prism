use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use arc_swap::ArcSwap;
use rand::{RngExt, rng};
use regex::Regex;

use crate::prism::config;
use crate::prism::middleware::{MiddlewareError, SharedMiddlewareChain};

#[derive(Clone)]
pub struct Resolution {
    pub host: String,
    pub upstreams: Vec<String>,
    #[allow(dead_code)]
    pub matched_host: String,
    pub captures: Vec<String>,
    pub middleware: SharedMiddlewareChain,
    pub prelude_override: Option<Vec<u8>>,
}

pub struct Router {
    compiled: ArcSwap<CompiledRoutes>,
}

#[derive(Default)]
struct CompiledRoutes {
    routes: Vec<CompiledRoute>,
}

struct CompiledRoute {
    patterns: Vec<CompiledPattern>,
    upstreams: Vec<String>,
    strategy: Strategy,
    rr: AtomicU64,
    middleware: SharedMiddlewareChain,
}

#[derive(Debug)]
struct CompiledPattern {
    pattern: String,
    wildcard: Option<Regex>,
}

#[derive(Debug, Clone, Copy)]
enum Strategy {
    Sequential,
    Random,
    RoundRobin,
}

impl Router {
    pub fn new(routes: Vec<(config::RouteConfig, SharedMiddlewareChain)>) -> Self {
        let r = Self {
            compiled: ArcSwap::from_pointee(CompiledRoutes::default()),
        };
        r.update(routes);
        r
    }

    pub fn update(&self, routes: Vec<(config::RouteConfig, SharedMiddlewareChain)>) {
        let mut out = Vec::new();
        let mut skipped = 0usize;
        for (rt, middleware) in routes {
            match compile_route(&rt, middleware) {
                Ok(c) => {
                    tracing::info!(
                        patterns = ?c.patterns.iter().map(|p| p.pattern.as_str()).collect::<Vec<_>>(),
                        upstreams = ?c.upstreams,
                        strategy = ?c.strategy,
                        "router: loaded route"
                    );
                    out.push(c);
                }
                Err(err) => {
                    skipped += 1;
                    tracing::warn!(
                        err = %err,
                        hosts = ?rt.host,
                        upstreams = ?rt.upstreams,
                        "router: skipping invalid route"
                    );
                }
            }
        }
        tracing::info!(routes = out.len(), skipped, "router: route table updated");
        self.compiled
            .store(Arc::new(CompiledRoutes { routes: out }));
    }

    /// Resolve an incoming connection by repeatedly trying each route's configured parser chain.
    ///
    /// Returns:
    /// - Ok(Some(resolution)) when a route parses and matches
    /// - Ok(None) when no routes can match this prelude (and no route needs more data)
    /// - Err(NeedMoreData) when at least one route needs more bytes to decide
    pub fn resolve_prelude(&self, prelude: &[u8]) -> Result<Option<Resolution>, MiddlewareError> {
        let cr = self.compiled.load();
        if cr.routes.is_empty() {
            tracing::debug!(prelude_len = prelude.len(), "router: no routes configured");
            return Ok(None);
        }

        let mut need_more = false;
        let mut last_parsed_host: Option<String> = None;
        let mut parse_hits = 0usize;
        let mut pattern_misses = 0usize;

        for (idx, rt) in cr.routes.iter().enumerate() {
            match rt.middleware.parse(prelude) {
                Ok((host, prelude_override)) => {
                    parse_hits += 1;
                    let host = normalize_routing_host(&host);
                    if host.is_empty() {
                        tracing::debug!(
                            route_index = idx,
                            "router: middleware returned empty host"
                        );
                        continue;
                    }
                    last_parsed_host = Some(host.clone());

                    if let Some(mut res) = resolve_route_for_host(rt, &host) {
                        res.prelude_override = prelude_override;
                        tracing::info!(
                            route_index = idx,
                            host = %res.host,
                            matched_host = %res.matched_host,
                            captures = ?res.captures,
                            upstreams = ?res.upstreams,
                            prelude_len = prelude.len(),
                            "router: matched route"
                        );
                        return Ok(Some(res));
                    }

                    pattern_misses += 1;
                    tracing::debug!(
                        route_index = idx,
                        host = %host,
                        patterns = ?rt.patterns.iter().map(|p| p.pattern.as_str()).collect::<Vec<_>>(),
                        "router: parsed host did not match route patterns"
                    );
                }
                Err(MiddlewareError::NeedMoreData) => {
                    need_more = true;
                    tracing::trace!(
                        route_index = idx,
                        prelude_len = prelude.len(),
                        "router: middleware needs more data"
                    );
                }
                Err(MiddlewareError::NoMatch) => {
                    tracing::trace!(
                        route_index = idx,
                        prelude_len = prelude.len(),
                        "router: middleware no-match"
                    );
                }
                Err(MiddlewareError::Fatal(err)) => {
                    // Treat per-route middleware failures as non-matches so other routes can still win.
                    tracing::debug!(
                        route_index = idx,
                        err = %err,
                        "router: middleware fatal error treated as non-match"
                    );
                }
            }
        }

        if need_more {
            Err(MiddlewareError::NeedMoreData)
        } else {
            if let Some(host) = last_parsed_host.as_deref() {
                tracing::debug!(
                    host = %host,
                    routes = cr.routes.len(),
                    parse_hits,
                    pattern_misses,
                    prelude_len = prelude.len(),
                    "router: no route matched parsed host"
                );
            } else {
                tracing::debug!(
                    routes = cr.routes.len(),
                    parse_hits,
                    prelude_len = prelude.len(),
                    "router: no middleware produced a routing host"
                );
            }
            Ok(None)
        }
    }

    #[allow(dead_code)]
    pub fn resolve(&self, host: &str) -> Option<Resolution> {
        let cr = self.compiled.load();
        if cr.routes.is_empty() {
            return None;
        }

        let host = normalize_routing_host(host);
        if host.is_empty() {
            return None;
        }

        for rt in &cr.routes {
            if let Some(res) = resolve_route_for_host(rt, &host) {
                return Some(res);
            }
        }

        None
    }
}

fn compile_route(
    rt: &config::RouteConfig,
    middleware: SharedMiddlewareChain,
) -> anyhow::Result<CompiledRoute> {
    let mut patterns = Vec::new();
    for h in &rt.host {
        let h = normalize_routing_host(h);
        if h.is_empty() {
            continue;
        }
        let wildcard = if h.contains(['*', '?']) {
            let re = compile_wildcard_pattern(&h)?;
            tracing::debug!(
                pattern = %h,
                regex = %re.as_str(),
                "router: compiled wildcard pattern"
            );
            Some(re)
        } else {
            None
        };
        patterns.push(CompiledPattern {
            pattern: h,
            wildcard,
        });
    }
    if patterns.is_empty() {
        anyhow::bail!("router: route missing host patterns");
    }

    let upstreams: Vec<String> = rt
        .upstreams
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if upstreams.is_empty() {
        anyhow::bail!("router: route missing upstreams");
    }

    Ok(CompiledRoute {
        patterns,
        upstreams,
        strategy: parse_strategy(&rt.strategy),
        rr: AtomicU64::new(0),
        middleware,
    })
}

fn resolve_route_for_host(rt: &CompiledRoute, host: &str) -> Option<Resolution> {
    let host = normalize_routing_host(host);
    if host.is_empty() {
        return None;
    }

    for p in &rt.patterns {
        let Some(groups) = p.captures(&host) else {
            continue;
        };

        return Some(Resolution {
            host: host.to_string(),
            upstreams: rt.candidates(&groups),
            matched_host: p.pattern.clone(),
            captures: groups,
            middleware: rt.middleware.clone(),
            prelude_override: None,
        });
    }

    None
}

/// Normalize a host used for route matching.
///
/// - trim + lowercase
/// - strip trailing FQDN dots
/// - strip a trailing `:port` when the port is all digits
/// - unwrap `[ipv6]:port` / `[ipv6]` brackets
pub(crate) fn normalize_routing_host(host: &str) -> String {
    let mut h = host.trim().trim_matches('\0').to_ascii_lowercase();
    while h.len() > 1 && h.ends_with('.') {
        h.pop();
    }
    if h.is_empty() {
        return h;
    }

    // Bracketed IPv6, optionally with :port.
    if h.starts_with('[') {
        if let Some(end) = h.find(']') {
            let inner = h[1..end].to_string();
            let rest = &h[end + 1..];
            if rest.is_empty() {
                return inner;
            }
            if let Some(port) = rest.strip_prefix(':')
                && !port.is_empty()
                && port.chars().all(|c| c.is_ascii_digit())
            {
                return inner;
            }
        }
        return h;
    }

    // host:port (not bare IPv6, which contains multiple colons)
    if let Some((name, port)) = h.rsplit_once(':')
        && !name.is_empty()
        && !name.contains(':')
        && !port.is_empty()
        && port.chars().all(|c| c.is_ascii_digit())
    {
        return name.to_string();
    }

    h
}

fn parse_strategy(s: &str) -> Strategy {
    let mut s = s.trim().to_ascii_lowercase();
    s = s.replace(['_', ' '], "-");
    while s.contains("--") {
        s = s.replace("--", "-");
    }

    match s.as_str() {
        "" | "sequential" => Strategy::Sequential,
        "random" => Strategy::Random,
        "round-robin" | "roundrobin" => Strategy::RoundRobin,
        _ => Strategy::Sequential,
    }
}

fn compile_wildcard_pattern(pattern: &str) -> anyhow::Result<Regex> {
    let pattern = pattern.trim().to_ascii_lowercase();
    if pattern.is_empty() {
        anyhow::bail!("router: empty pattern");
    }
    if pattern.len() > 256 {
        anyhow::bail!("router: pattern exceeds maximum length of 256 characters");
    }
    let star_count = pattern.chars().filter(|&c| c == '*').count();
    if star_count > 8 {
        anyhow::bail!("router: pattern contains too many wildcards (max 8)");
    }

    let mut out = String::with_capacity(pattern.len() + 16);
    out.push('^');

    let mut escape_next = false;
    for ch in pattern.chars() {
        if escape_next {
            out.push(ch);
            escape_next = false;
            continue;
        }
        match ch {
            // Non-greedy so multi-star patterns behave predictably; a single leading
            // `*.example.com` still captures the full left-hand label group.
            '*' => out.push_str("(.*?)"),
            '?' => out.push_str("(.)"),
            '\\' => {
                escape_next = true;
                out.push('\\');
            }
            '.' | '^' | '$' | '+' | '(' | ')' | '[' | ']' | '{' | '}' | '|' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    if escape_next {
        out.push('\\');
    }
    out.push('$');

    Regex::new(&out).map_err(|e| anyhow::anyhow!("router: invalid wildcard pattern '{pattern}': {e}"))
}

impl CompiledPattern {
    fn captures(&self, host: &str) -> Option<Vec<String>> {
        let Some(re) = &self.wildcard else {
            return (host == self.pattern).then(Vec::new);
        };
        let captures = re.captures(host)?;
        Some(
            captures
                .iter()
                .skip(1)
                .flatten()
                .map(|group| group.as_str().to_owned())
                .collect(),
        )
    }
}

pub(crate) fn substitute_params(template: &str, groups: &[String]) -> String {
    if groups.is_empty() || !template.contains('$') {
        return template.to_string();
    }

    // Replace from the end so $10 doesn't interfere with $1.
    let mut res = template.to_string();
    for i in (1..=groups.len()).rev() {
        let clean_group: String = groups[i - 1]
            .chars()
            .filter(|&c| c.is_alphanumeric() || c == '.' || c == '-' || c == '_')
            .collect();
        res = res.replace(&format!("${i}"), &clean_group);
    }
    res
}

impl CompiledRoute {
    fn candidates(&self, groups: &[String]) -> Vec<String> {
        let mut candidates: Vec<_> = self
            .upstreams
            .iter()
            .map(|template| substitute_params(template, groups))
            .collect();
        let count = candidates.len();
        if count > 1 {
            // Only the first choice varies. Failover follows configuration order.
            let start = match self.strategy {
                Strategy::Sequential => 0,
                Strategy::Random => rng().random_range(0..count),
                Strategy::RoundRobin => (self.rr.fetch_add(1, Ordering::Relaxed) as usize) % count,
            };
            candidates.rotate_left(start);
        }
        candidates
    }
}

#[cfg(test)]
mod tests;
