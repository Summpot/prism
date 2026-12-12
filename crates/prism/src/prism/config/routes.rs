//! Strict listener and route input, including the legacy alias precedence.

use super::{ProxyListenerConfig, RouteConfig, StringOrVec, normalize_middleware_ref};
use anyhow::Context;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FileProxyListener {
    listen_addr: String,
    #[serde(default)]
    protocol: String,
    #[serde(default)]
    upstream: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FileRoute {
    host: Option<StringOrVec>,
    hosts: Option<StringOrVec>,
    upstream: Option<StringOrVec>,
    upstreams: Option<StringOrVec>,
    backend: Option<StringOrVec>,
    backends: Option<StringOrVec>,

    middlewares: Option<StringOrVec>,
    // Back-compat alias (deprecated): `parsers`.
    parsers: Option<StringOrVec>,

    strategy: Option<String>,
}

impl From<FileProxyListener> for ProxyListenerConfig {
    fn from(listener: FileProxyListener) -> Self {
        let protocol = listener.protocol.trim();
        Self {
            listen_addr: listener.listen_addr.trim().to_string(),
            protocol: if protocol.is_empty() {
                "tcp".into()
            } else {
                protocol.to_ascii_lowercase()
            },
            upstream: listener.upstream.trim().to_string(),
        }
    }
}

// Empty lists allow the next alias to win. A nonempty list containing only
// whitespace is selected first and fails the later validation.
fn first_list(aliases: impl IntoIterator<Item = Option<StringOrVec>>) -> Vec<String> {
    aliases
        .into_iter()
        .flatten()
        .map(StringOrVec::into_vec)
        .find(|values| !values.is_empty())
        .unwrap_or_default()
}

impl FileRoute {
    pub(super) fn into_route(self, index: usize) -> anyhow::Result<RouteConfig> {
        let host: Vec<_> = first_list([self.host, self.hosts])
            .into_iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        if host.is_empty() {
            anyhow::bail!("config: routes[{index}] missing host");
        }

        let upstreams: Vec<_> =
            first_list([self.upstreams, self.upstream, self.backends, self.backend])
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        if upstreams.is_empty() {
            anyhow::bail!("config: routes[{index}] missing upstreams");
        }

        // Even an empty explicit middlewares list takes precedence over parsers.
        let middlewares = self
            .middlewares
            .or(self.parsers)
            .map(StringOrVec::into_vec)
            .unwrap_or_default()
            .into_iter()
            .map(|s| normalize_middleware_ref(&s))
            .collect::<anyhow::Result<Vec<_>>>()
            .with_context(|| format!("config: routes[{index}] invalid middlewares"))?;
        if middlewares.is_empty() {
            anyhow::bail!("config: routes[{index}] missing middlewares (set routes[].middlewares)");
        }

        Ok(RouteConfig {
            host,
            upstreams,
            middlewares,
            strategy: self
                .strategy
                .as_deref()
                .unwrap_or("sequential")
                .trim()
                .to_ascii_lowercase(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::files::load_fixture as load;

    #[test]
    fn route_aliases_select_before_trimming_and_keep_order() {
        let config = load(
            r#"
[[listeners]]
listen_addr = " :7000 "
protocol = "  "
upstream = " Destination "
[[listeners]]
listen_addr = ":7001"
protocol = " UDP "
[[routes]]
host = [" Foo.EXAMPLE ", "", "Bar"]
hosts = ["shadow"]
upstreams = []
upstream = [" First ", "Second"]
backends = ["shadow"]
backend = "fallback"
middlewares = " My-Mod "
parsers = "ignored.wat"
strategy = " Round_Robin "

[[routes]]
host = []
hosts = "Fallback"
backends = [" Real ", "Other"]
backend = "ignored"
parsers = ["old-one", "old-two"]

[[routes]]
host = "third"
backend = "Last"
middlewares = ["tls_sni"]
"#,
        )
        .unwrap();
        assert_eq!(config.listeners[0].listen_addr, ":7000");
        assert_eq!(config.listeners[0].upstream, "Destination");
        assert_eq!(config.listeners[0].protocol, "tcp");
        assert_eq!(config.listeners[1].protocol, "udp");
        let routes = config.routes;
        assert_eq!(routes.len(), 3);
        assert_eq!(routes[0].host, ["foo.example", "bar"]);
        assert_eq!(routes[0].upstreams, ["First", "Second"]);
        assert_eq!(routes[0].middlewares, ["my_mod"]);
        assert_eq!(routes[0].strategy, "round_robin");
        assert_eq!(routes[1].host, ["fallback"]);
        assert_eq!(routes[1].upstreams, ["Real", "Other"]);
        assert_eq!(routes[1].middlewares, ["old_one", "old_two"]);
        assert_eq!(routes[1].strategy, "sequential");
        assert_eq!(routes[2].upstreams, ["Last"]);
    }

    #[test]
    fn empty_arrays_and_blank_aliases_keep_distinct_validation_rules() {
        for (body, expected) in [
            ("host = ' '\nhosts = 'other'", "missing host"),
            (
                "host = 'ok'\nupstreams = [' ']\nbackend = 'other'",
                "missing upstreams",
            ),
            (
                "host = 'ok'\nbackend = 'other'\nmiddlewares = []\nparsers = 'valid'",
                "missing middlewares",
            ),
            (
                "host = 'ok'\nbackend = 'other'\nparsers = '../bad'",
                "invalid middlewares",
            ),
        ] {
            let error = load(&format!(
                "[[routes]]\nhost = 'first'\nupstream = 'a'\nmiddlewares = 'ok'\n[[routes]]\n{body}"
            ))
            .unwrap_err();
            assert!(
                format!("{error:#}").contains(&format!("routes[1] {expected}")),
                "{error:#}"
            );
        }
    }

    #[test]
    fn route_middlewares_required() {
        let toml = r#"
[[routes]]
host = "example.com"
upstreams = ["127.0.0.1:1234"]
"#;

        let err = load(toml).unwrap_err();
        let s = err.to_string().to_ascii_lowercase();
        assert!(s.contains("missing middlewares"));
    }

    #[test]
    fn route_middlewares_normalize_and_reject_extensions() {
        let toml = r#"
[[routes]]
host = "example.com"
upstreams = ["127.0.0.1:1234"]
middlewares = ["Foo-Bar", "baz_qux"]
"#;

        let cfg = load(toml).expect("load_config");
        assert_eq!(
            cfg.routes[0].middlewares,
            vec!["foo_bar".to_string(), "baz_qux".to_string()]
        );

        let toml_bad = r#"
[[routes]]
host = "example.com"
upstreams = ["127.0.0.1:1234"]
middlewares = ["bad.wat"]
"#;

        let err = load(toml_bad).unwrap_err();
        let s = err.to_string();
        assert!(s.contains("invalid middlewares") || s.to_ascii_lowercase().contains("middleware"));
    }

    #[test]
    fn legacy_parsers_alias_still_works() {
        let toml = r#"
[[routes]]
host = "example.com"
upstreams = ["127.0.0.1:1234"]
parsers = ["Foo-Bar"]
"#;

        let cfg = load(toml).expect("load_config");
        assert_eq!(cfg.routes[0].middlewares, vec!["foo_bar".to_string()]);
    }
}
