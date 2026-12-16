//! Shared parser for Quick Connect, imports, command-line activations and OAuth.
//! A callback must never fall through to the profile parser.

use std::collections::HashMap;
use std::net::IpAddr;

use base64::{Engine, engine::general_purpose as b64};
use prism_native::prism::{
    net::normalize_bind_addr, storage::ClientProfile, tunnel::transport::yggdrasil,
};
use serde::Deserialize;
use url::{Url, form_urlencoded};

pub const LISTEN: &str = "127.0.0.1:25565";
pub const TRANSPORTS: [(&str, &str); 8] = [
    ("auto", "Auto"),
    ("webtransport", "WebTransport"),
    ("quic", "QUIC"),
    ("tcp", "TCP"),
    ("udp", "KCP / UDP"),
    ("websocket", "WebSocket"),
    ("wss", "WSS"),
    ("yggdrasil", "Yggdrasil"),
];
pub const MAX_IMPORT: usize = 1 << 20;

pub fn transport(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "wt" | "webtransport" => "webtransport",
        "ws" | "websocket" => "websocket",
        "wss" => "wss",
        "quic" => "quic",
        "yggdrasil" => "yggdrasil",
        "tcp" => "tcp",
        "kcp" | "udp" => "udp",
        _ => "auto",
    }
}

pub fn transport_name(value: &str, auto: &'static str) -> &'static str {
    let normalized = transport(value);
    TRANSPORTS[1..]
        .iter()
        .find(|pair| pair.0 == normalized)
        .map_or(auto, |pair| pair.1)
}

pub fn new_profile() -> ClientProfile {
    ClientProfile {
        id: format!("profile-{:032x}", rand::random::<u128>()),
        name: String::new(),
        server_addr: String::new(),
        transport: "auto".into(),
        auth_token: String::new(),
        listen_addr: LISTEN.into(),
        fake_lan_broadcast: true,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    Address,
    Listen,
    Callback,
    State,
    Denied,
    Token,
    File,
}

/// Retain IPv6 brackets in profiles and remove them only for tuple-based dialing.
pub fn endpoint(addr: &str) -> Result<(String, Option<u16>), Invalid> {
    let addr = addr.trim();
    if addr.is_empty()
        || addr
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "/\\?#@%".contains(c))
    {
        return Err(Invalid::Address);
    }
    if let Ok(ip) = addr.parse::<IpAddr>() {
        return Ok((ip.to_string(), None));
    }
    let url = Url::parse(&format!("prism://{addr}")).map_err(|_| Invalid::Address)?;
    let host = url
        .host_str()
        .ok_or(Invalid::Address)?
        .trim_matches(['[', ']']);
    if host.is_empty()
        || addr.ends_with(':')
        || url.port() == Some(0)
        || (host.parse::<IpAddr>().is_err()
            && host.trim_end_matches('.').split('.').any(|label| {
                label.is_empty()
                    || !label
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
            }))
    {
        return Err(Invalid::Address);
    }
    Ok((host.to_owned(), url.port()))
}

fn normalize(mut p: ClientProfile) -> Result<ClientProfile, Invalid> {
    p.server_addr = p.server_addr.trim().to_owned();
    let (host, port) = endpoint(&p.server_addr)?;
    if host.contains(':') && port.is_none() {
        p.server_addr = format!("[{host}]");
    }
    p.name = p.name.trim().to_owned();
    if p.name.is_empty() {
        p.name.clone_from(&p.server_addr);
    }
    p.transport = transport(&p.transport).into();
    yggdrasil::target(&p.server_addr, &p.transport).map_err(|_| Invalid::Address)?;
    p.listen_addr = p.listen_addr.trim().to_owned();
    if p.listen_addr.is_empty() {
        p.listen_addr = LISTEN.into();
    }
    let bind = normalize_bind_addr(&p.listen_addr);
    if !matches!(endpoint(&bind), Ok((_, Some(_)))) {
        return Err(Invalid::Listen);
    }
    p.auth_token = p.auth_token.trim().to_owned();
    if p.auth_token.starts_with("***") || p.auth_token.chars().any(char::is_control) {
        return Err(Invalid::Token);
    }
    Ok(p)
}

pub fn validate(mut profile: ClientProfile) -> Result<ClientProfile, Invalid> {
    if profile.server_addr.contains("://") || profile.server_addr.contains('?') {
        let parsed = parse_profile(&profile.server_addr)?;
        profile.server_addr = parsed.server_addr;
        if parsed.transport != "auto" {
            profile.transport = parsed.transport;
        }
        if !parsed.auth_token.is_empty() {
            profile.auth_token = parsed.auth_token;
        }
        if profile.name.is_empty() {
            profile.name = parsed.name;
        }
        if parsed.listen_addr != LISTEN {
            profile.listen_addr = parsed.listen_addr;
        }
        if !parsed.fake_lan_broadcast {
            profile.fake_lan_broadcast = false;
        }
    }
    normalize(profile)
}

#[derive(Deserialize)]
struct Imported {
    #[serde(alias = "serverAddr")]
    server_addr: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    transport: String,
    #[serde(default, alias = "authToken")]
    auth_token: String,
    #[serde(default, alias = "listenAddr")]
    listen_addr: String,
    #[serde(default, alias = "fakeLanBroadcast")]
    fake_lan_broadcast: Option<bool>,
}

fn from_import(p: Imported) -> Result<ClientProfile, Invalid> {
    normalize(ClientProfile {
        name: p.name,
        server_addr: p.server_addr,
        transport: p.transport,
        auth_token: p.auth_token,
        listen_addr: p.listen_addr,
        fake_lan_broadcast: p.fake_lan_broadcast.unwrap_or(true),
        ..new_profile()
    })
}

fn profile_list(raw: &str) -> bool {
    raw.strip_prefix('[')
        .is_some_and(|rest| rest.trim_start().starts_with('{') || rest.trim() == "]")
}

/// Explicit links and bulk imports describe their own transports. A bracketed
/// IPv6 socket address still needs the user's selection.
pub fn explicit_input(raw: &str) -> bool {
    let raw = raw.trim();
    raw.contains("://") || raw.starts_with('{') || profile_list(raw) || raw.contains('\n')
}

pub fn connection_input(raw: &str, protocol: &str) -> String {
    let raw = raw.trim();
    if protocol == "auto" || explicit_input(raw) {
        raw.to_owned()
    } else {
        format!("{protocol}://{raw}")
    }
}

/// Compare a profile edit with the endpoint used by its latency probe.
pub fn matches_address(raw: &str, addr: &str) -> bool {
    let raw = raw.trim();
    let host = raw.split_once("://").map_or(raw, |(_, rest)| rest);
    let host = host.split_once('?').map_or(host, |(host, _)| host);
    host.trim_end_matches('/') == addr
}

pub fn import(raw: &str) -> Result<Vec<ClientProfile>, Invalid> {
    if raw.len() > MAX_IMPORT {
        return Err(Invalid::File);
    }
    let raw = raw.trim_start_matches('\u{feff}').trim();
    let items = if profile_list(raw) {
        serde_json::from_str::<Vec<Imported>>(raw)
            .map_err(|_| Invalid::File)?
            .into_iter()
            .map(from_import)
            .collect::<Result<Vec<_>, _>>()?
    } else if raw.starts_with('{') {
        vec![parse_profile(raw)?]
    } else {
        raw.lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(parse_profile)
            .collect::<Result<Vec<_>, _>>()?
    };
    if items.is_empty() || items.len() > 500 {
        return Err(Invalid::File);
    }
    Ok(items)
}

fn parameters(raw: &str) -> HashMap<String, String> {
    form_urlencoded::parse(raw.as_bytes())
        .map(|(k, v)| (k.to_ascii_lowercase(), v.into_owned()))
        .collect()
}

pub fn parse_profile(raw: &str) -> Result<ClientProfile, Invalid> {
    let raw = raw.trim();
    if raw.len() > MAX_IMPORT || callback_path(raw).is_some() {
        return Err(Invalid::Address);
    }
    if raw.starts_with('{') {
        return from_import(serde_json::from_str(raw).map_err(|_| Invalid::File)?);
    }
    if raw
        .get(..15)
        .is_some_and(|s| s.eq_ignore_ascii_case("prism://base64/"))
    {
        let bytes = [
            b64::STANDARD,
            b64::STANDARD_NO_PAD,
            b64::URL_SAFE,
            b64::URL_SAFE_NO_PAD,
        ]
        .iter()
        .find_map(|e| e.decode(&raw[15..]).ok())
        .ok_or(Invalid::File)?;
        return from_import(serde_json::from_slice(&bytes).map_err(|_| Invalid::File)?);
    }
    let (scheme, rest) = raw.split_once("://").unwrap_or(("auto", raw));
    let scheme = scheme.to_ascii_lowercase();
    let mut p = new_profile();
    if matches!(scheme.as_str(), "http" | "https") {
        let uri = Url::parse(raw).map_err(|_| Invalid::Address)?;
        p.server_addr = uri.host_str().ok_or(Invalid::Address)?.to_owned();
        return normalize(p);
    }
    if !matches!(scheme.as_str(), "auto" | "prism") && transport(&scheme) == "auto" {
        return Err(Invalid::Address);
    }
    let (host, query) = rest.split_once('?').unwrap_or((rest, ""));
    let mut params = parameters(query);
    p.server_addr = host.trim_end_matches('/').to_owned();
    p.name = params.remove("name").unwrap_or_default();
    p.transport = transport(params.get("transport").unwrap_or(&scheme)).to_owned();
    if (scheme == "yggdrasil" && p.transport != "yggdrasil")
        || (p.transport == "yggdrasil"
            && !matches!(scheme.as_str(), "yggdrasil" | "prism" | "auto"))
    {
        return Err(Invalid::Address);
    }
    p.listen_addr = params.remove("listen").unwrap_or_default();
    p.auth_token = params.remove("token").unwrap_or_default();
    p.fake_lan_broadcast = !params
        .get("fake_lan")
        .is_some_and(|s| s == "0" || s.eq_ignore_ascii_case("false"));
    normalize(p)
}

pub fn connection_uri(profile: &ClientProfile) -> String {
    let scheme = match transport(&profile.transport) {
        "websocket" => "ws",
        "udp" => "kcp",
        other => other,
    };
    format!("{scheme}://{}", profile.server_addr)
}

/// Deliberately omit credentials, even from links imported with a token.
pub fn share(p: &ClientProfile) -> String {
    let mut query = form_urlencoded::Serializer::new(String::new());
    if !p.name.trim().is_empty() {
        query.append_pair("name", p.name.trim());
    }
    let protocol = transport(&p.transport);
    if protocol != "auto" {
        query.append_pair(
            "transport",
            if protocol == "udp" { "kcp" } else { protocol },
        );
    }
    if !p.listen_addr.is_empty() && p.listen_addr != LISTEN {
        query.append_pair("listen", &p.listen_addr);
    }
    if !p.fake_lan_broadcast {
        query.append_pair("fake_lan", "0");
    }
    let q = query.finish();
    format!(
        "prism://{}{}{q}",
        p.server_addr,
        if q.is_empty() { "" } else { "?" }
    )
}

#[derive(Clone, PartialEq, Eq)]
pub enum Callback {
    Code(String),
    Token {
        token: String,
        username: Option<String>,
    },
}

fn callback_path(raw: &str) -> Option<&str> {
    let (scheme, rest) = raw.split_once("://")?;
    let path = rest.split(['?', '#']).next()?.trim_matches('/');
    let path = match scheme.to_ascii_lowercase().as_str() {
        "prism" => path,
        "https" | "http" => path.split_once('/')?.1,
        _ => return None,
    };
    matches!(
        path.to_ascii_lowercase().as_str(),
        "auth" | "auth/callback" | "auth/github/callback" | "oauth" | "oauth/callback" | "login"
    )
    .then_some(rest)
}

pub fn is_callback(raw: &str) -> bool {
    callback_path(raw.trim()).is_some()
}

/// Only a user-pasted bare code may omit the state of the browser request.
/// A legacy token link requires explicit acceptance when no sign-in is pending.
pub fn callback(raw: &str, pending: Option<&str>, manual: bool) -> Result<Callback, Invalid> {
    let raw = raw.trim();
    if manual
        && pending.is_some()
        && (16..=64).contains(&raw.len())
        && raw.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Ok(Callback::Code(raw.into()));
    }
    let rest = callback_path(raw).ok_or(Invalid::Callback)?;
    let (_, fields) = rest.split_once(['?', '#']).ok_or(Invalid::Callback)?;
    let mut params = parameters(&fields.replace('#', "&"));
    if params.contains_key("error") {
        return Err(Invalid::Denied);
    }
    let state = params.remove("state");
    let value = |v: &String| !v.trim().is_empty() && !v.chars().any(char::is_control);
    if let Some(token) = params.remove("token").filter(value) {
        if state.is_some() && state.as_deref() != pending {
            return Err(Invalid::State);
        }
        return Ok(Callback::Token {
            token,
            username: params
                .remove("username")
                .or_else(|| params.remove("user_id")),
        });
    }
    let code = params
        .remove("code")
        .filter(value)
        .ok_or(Invalid::Callback)?;
    if pending.is_none() || state.as_deref() != pending {
        return Err(Invalid::State);
    }
    Ok(Callback::Code(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yggdrasil_links_preserve_the_overlay_and_never_share_credentials() {
        let p = parse_profile("yggdrasil://[201::1]:7000?token=private").unwrap();
        assert_eq!(p.transport, "yggdrasil");
        assert_eq!(connection_uri(&p), "yggdrasil://[201::1]:7000");
        let link = share(&p);
        assert!(!link.contains("private"));
        let q = parse_profile(&link).unwrap();
        assert_eq!(q.server_addr, p.server_addr);
        assert_eq!(q.transport, p.transport);
        for invalid in [
            "yggdrasil://127.0.0.1:7000",
            "yggdrasil://[201::1]",
            "prism://[::1]:7000?transport=yggdrasil",
            "yggdrasil://[201::1]:7000?transport=tcp",
        ] {
            assert!(parse_profile(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn share_roundtrip_is_credential_free() {
        let mut p = parse_profile(
            "KCP://[::1]:7000/?name=主机+%26+one&listen=127.0.0.1%3A25566&token=abc&fake_lan=FALSE",
        )
        .unwrap();
        assert_eq!(p.transport, "udp");
        assert_eq!(p.name, "主机 & one");
        assert!(!p.fake_lan_broadcast);
        let link = share(&p);
        assert!(!link.contains("abc"));
        p.auth_token.clear();
        let q = parse_profile(&link).unwrap();
        p.id.clone_from(&q.id);
        assert_eq!(p, q);
        assert_eq!(
            endpoint(&p.server_addr).unwrap(),
            ("::1".into(), Some(7000))
        );
    }

    #[test]
    fn handles_legacy_and_file_formats() {
        let json = r#"{"id":"x","server_addr":"example.org","fake_lan_broadcast": false,"auth_token":"abc","transport":"wt"}"#;
        let link = format!("prism://base64/{}", b64::STANDARD.encode(json));
        let p = parse_profile(&link).unwrap();
        assert!(!p.fake_lan_broadcast);
        assert_eq!(p.transport, "webtransport");
        assert_eq!(p.auth_token, "abc");
        assert_ne!(p.id, "x");
        assert_eq!(import(&format!("[{json},{json}]")).unwrap().len(), 2);
        assert_eq!(import("tcp://one\nws://two").unwrap().len(), 2);
        assert_eq!(
            parse_profile("https://web.example:1234/one")
                .unwrap()
                .server_addr,
            "web.example"
        );
        assert_eq!(parse_profile("wss://relay").unwrap().transport, "wss");
        for bad in [
            "",
            "two words",
            "ftp://bad",
            "prism://",
            "prism://base64/bad!",
            "abc:65536",
            "abc?listen=x",
            "abc?listen=127.0.0.1:0",
            "prism://auth?token=secret",
        ] {
            assert!(parse_profile(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn callback_does_not_grant_a_role_or_become_a_profile() {
        for path in [
            "auth",
            "auth/callback",
            "auth/github/callback",
            "login",
            "oauth",
            "oauth/callback",
        ] {
            let raw = format!("Prism://{path}/?state=S#code=abc%2Bdef");
            assert!(callback(&raw, Some("S"), false) == Ok(Callback::Code("abc+def".into())));
            assert!(matches!(
                callback(&raw, Some("s"), false),
                Err(Invalid::State)
            ));
            assert!(matches!(callback(&raw, None, false), Err(Invalid::State)));
            assert!(parse_profile(&raw).is_err());
        }
        assert!(
            matches!(callback("https://a/login#token=x&user_id=y&role=admin", None,false),
            Ok(Callback::Token{username:Some(name),..}) if name == "y")
        );
        assert!(callback("abc1234567890xyz", Some("s"), true).is_ok());
        assert!(callback("abc1234567890xyz", Some("s"), false).is_err());
    }
}
