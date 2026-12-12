//! Outgoing management requests. The HTTP panel has a separate inbound adapter.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::Value;

use super::{AdminHttpRequest, AdminHttpResponse, AdminRpcRequest, AdminRpcResponse};
use crate::prism::control::{ControlMethod, ControlRpcResponse};
use crate::prism::tunnel::client::ClientController;

pub(super) async fn http_request(payload: AdminHttpRequest) -> Result<AdminHttpResponse, String> {
    let method = payload.method.trim();
    let method = if method.is_empty() { "GET" } else { method };
    let path = if payload.path.starts_with('/') {
        payload.path.clone()
    } else if payload.path.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", payload.path.trim())
    };

    let base = payload.base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("admin request: missing base_url".into());
    }
    let url = format!("{base}{path}");
    let parsed_url = url::Url::parse(&url).map_err(|e| format!("invalid url: {e}"))?;
    let scheme = parsed_url.scheme();
    if scheme != "http" && scheme != "https" {
        return Err(format!(
            "unsupported URL scheme '{scheme}': only http and https are permitted"
        ));
    }
    if let Some(host) = parsed_url.host_str() {
        let clean_host = host.trim_start_matches('[').trim_end_matches(']');
        if let Ok(ip) = clean_host.parse::<std::net::IpAddr>() {
            if crate::prism::net::is_forbidden_ssrf_ip(ip) {
                return Err(format!("requests to address '{ip}' are forbidden"));
            }
        } else {
            let port = parsed_url.port_or_known_default().unwrap_or(80);
            let target = format!("{host}:{port}");
            if let Ok(addrs) = tokio::net::lookup_host(&target).await {
                for sa in addrs {
                    if crate::prism::net::is_forbidden_ssrf_ip(sa.ip()) {
                        return Err(format!(
                            "host '{host}' resolved to forbidden address '{}'",
                            sa.ip()
                        ));
                    }
                }
            }
        }
    }
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|err| err.to_string())?;
    let parsed_method: reqwest::Method = method.parse().map_err(|err| format!("{err}"))?;
    let mut builder = http.request(parsed_method, &url);
    for (k, v) in &payload.headers {
        builder = builder.header(k.as_str(), v.as_str());
    }
    if let Some(ref body) = payload.body {
        builder = builder.body(body.clone());
    }
    let res = builder.send().await.map_err(|err| err.to_string())?;
    let status = res.status().as_u16();
    let body = res.text().await.map_err(|err| err.to_string())?;
    Ok(AdminHttpResponse { status, body })
}

// String parameters can carry a JSON number, list or nested object. Retain plain text
// when it cannot be parsed. Method-specific validation belongs to the control protocol.
fn decode_method(name: &str, params: HashMap<String, String>) -> Result<ControlMethod, String> {
    let payload = Value::Object(
        params
            .into_iter()
            .map(|(key, value)| (key, super::parse_value(value)))
            .collect(),
    );
    ControlMethod::from_rpc(name, &payload).map_err(|err| err.to_string())
}

pub(super) async fn control_rpc(
    client: &ClientController,
    payload: AdminRpcRequest,
) -> Result<AdminRpcResponse, String> {
    let method = decode_method(&payload.method, payload.params)?;
    let reply = match client.control_rpc(method, payload.token.as_deref()).await {
        Ok(body) => ControlRpcResponse {
            ok: true,
            body: body.to_json_value(),
            status: 200,
            code: None,
            message: None,
        },
        Err(err) => ControlRpcResponse {
            ok: false,
            body: serde_json::json!({ "error": err.message }),
            status: err.http_status(),
            code: Some(format!("{:?}", err.code)),
            message: Some(err.message),
        },
    };
    Ok(AdminRpcResponse::from_native(reply))
}

impl AdminRpcResponse {
    fn from_native(res: ControlRpcResponse) -> Self {
        let body_str = res.body.to_string();
        let result_map = match res.body {
            Value::Object(map) => map
                .into_iter()
                .map(|(key, value)| (key, super::value_string(value)))
                .collect(),
            Value::Null => HashMap::new(),
            _ => HashMap::from([("value".into(), body_str.clone())]),
        };
        Self {
            ok: res.ok,
            status: res.status,
            body: body_str,
            result: result_map,
            code: res.code,
            message: res.message,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prism::auth::{TokenType, UserRole};
    use serde_json::json;

    #[test]
    fn desktop_parameters_reach_the_typed_control_methods() {
        let cases: HashMap<String, HashMap<String, String>> = serde_json::from_str(include_str!(
            "../../../../tests/contracts/admin_requests.json"
        ))
        .unwrap();
        let method = |name: &str| decode_method(name, cases[name].clone()).unwrap();
        assert_eq!(
            method("auth.tokens.create"),
            ControlMethod::AuthCreateToken {
                name: "build".into(),
                user_id: "user-a".into(),
                token_type: TokenType::Connector,
                expires_in_days: Some(14)
            }
        );
        assert_eq!(
            method("auth.user.put"),
            ControlMethod::PutAuthUser {
                user_id: "user-a".into(),
                role: UserRole::Member,
                service_rules: vec!["site-*".into(), "tools".into()]
            }
        );
        assert_eq!(
            method("auth.github.exchange"),
            ControlMethod::AuthGithubExchange {
                code: "abc123".into(),
                device_id: Some("prism_dev_test".into())
            }
        );
        assert_eq!(
            method("middlewares.config.put"),
            ControlMethod::PutMiddlewareConfig {
                name: "example".into(),
                config: HashMap::from([
                    ("limit".into(), json!("256")),
                    ("enabled".into(), json!("true"))
                ])
            }
        );
    }

    #[test]
    fn response_preserves_json_body_and_legacy_string_map() {
        let convert = |body| {
            AdminRpcResponse::from_native(ControlRpcResponse {
                ok: true,
                body,
                status: 200,
                code: None,
                message: None,
            })
        };
        let json = json!({"plain":"abc", "list":[1,2], "enabled":false});
        let projected = convert(json.clone());
        assert_eq!(
            serde_json::from_str::<Value>(&projected.body).unwrap(),
            json
        );
        assert_eq!(projected.result["plain"], "abc");
        assert_eq!(projected.result["list"], "[1,2]");
        assert_eq!(projected.result["enabled"], "false");
        assert_eq!(convert(json!([1])).result["value"], "[1]");
        assert!(convert(Value::Null).result.is_empty());
        assert_eq!(convert(json!("text")).result["value"], r#""text""#);
    }

    #[tokio::test]
    async fn http_validation_rejects_before_sending() {
        for (base, message) in [
            ("  ", "missing base_url"),
            ("file:///local", "unsupported URL scheme"),
            ("http://0.0.0.0", "are forbidden"),
            ("http://[::]", "are forbidden"),
        ] {
            let error = http_request(AdminHttpRequest {
                base_url: base.into(),
                path: String::new(),
                method: String::new(),
                headers: HashMap::new(),
                body: None,
            })
            .await
            .unwrap_err();
            assert!(error.contains(message), "{error}");
        }
    }
}
