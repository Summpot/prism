//! Browser response for the desktop OAuth redirect.

use axum::{extract::Query, http::header, response::IntoResponse};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct GitHubCallbackQuery {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
    pub error_description: Option<String>,
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

pub(super) async fn auth_github_callback(
    Query(query): Query<GitHubCallbackQuery>,
) -> impl IntoResponse {
    let content = if let Some(code) = query.code.as_deref() {
        let clean_code = code.trim();
        let mut pairs = vec![("code", clean_code)];
        if let Some(s) = query.state.as_deref() {
            pairs.push(("state", s.trim()));
        }
        let query_str = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(pairs)
            .finish();
        let deep_link = format!("prism://auth/callback?{query_str}");
        let escaped_deep_link = html_escape(&deep_link);
        let escaped_code = html_escape(clean_code);
        format!(
            r#"<!DOCTYPE html>
<html lang="zh-CN">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>Prism - GitHub 授权完成</title>
    <style>
        body {{
            font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif;
            background: #090d16;
            color: #e2e8f0;
            display: flex;
            align-items: center;
            justify-content: center;
            min-height: 100vh;
            margin: 0;
            padding: 20px;
            box-sizing: border-box;
        }}
        .card {{
            background: #111827;
            border: 1px solid #1f2937;
            border-radius: 16px;
            padding: 32px;
            max-width: 480px;
            width: 100%;
            text-align: center;
            box-shadow: 0 20px 25px -5px rgba(0, 0, 0, 0.5);
        }}
        .icon {{
            width: 48px;
            height: 48px;
            margin: 0 auto 16px;
            background: #0284c7;
            border-radius: 50%;
            display: flex;
            align-items: center;
            justify-content: center;
            color: white;
            font-size: 24px;
            font-weight: bold;
        }}
        h2 {{ margin: 0 0 12px; font-size: 20px; font-weight: 600; color: #f8fafc; }}
        p {{ margin: 0 0 24px; font-size: 14px; color: #94a3b8; line-height: 1.5; }}
        .btn {{
            display: inline-block;
            background: #0284c7;
            color: white;
            padding: 10px 20px;
            border-radius: 8px;
            text-decoration: none;
            font-size: 14px;
            font-weight: 500;
            margin: 4px;
            cursor: pointer;
            border: none;
            transition: background 0.2s;
        }}
        .btn:hover {{ background: #0369a1; }}
        .btn-secondary {{
            background: #1f2937;
            color: #cbd5e1;
        }}
        .btn-secondary:hover {{ background: #374151; }}
        .code-box {{
            margin-top: 20px;
            padding: 12px;
            background: #030712;
            border: 1px solid #1f2937;
            border-radius: 8px;
            font-family: monospace;
            font-size: 13px;
            word-break: break-all;
            color: #38bdf8;
            user-select: all;
        }}
        .tip {{
            margin-top: 16px;
            font-size: 12px;
            color: #64748b;
        }}
    </style>
</head>
<body>
    <div class="card">
        <div class="icon">✓</div>
        <h2>GitHub 授权成功</h2>
        <p>正在自动唤起 Prism 客户端完成登录...</p>
        <div>
            <a id="deep-link-btn" href="{escaped_deep_link}" data-deep-link="{escaped_deep_link}" class="btn">打开 Prism 客户端</a>
            <button id="copy-btn" class="btn btn-secondary">复制授权码</button>
        </div>
        <div class="code-box" id="code-display" data-code="{escaped_code}">{escaped_code}</div>
        <div class="tip">如未自动打开客户端，可点击上方按钮唤起，或复制授权码粘贴到客户端</div>
    </div>
    <script>
        (function() {{
            var btn = document.getElementById("deep-link-btn");
            if (btn && btn.dataset && btn.dataset.deepLink) {{
                window.location.href = btn.dataset.deepLink;
            }}
            var copyBtn = document.getElementById("copy-btn");
            var codeDisplay = document.getElementById("code-display");
            if (copyBtn && codeDisplay) {{
                copyBtn.addEventListener("click", function() {{
                    var text = (codeDisplay.dataset && codeDisplay.dataset.code) || codeDisplay.textContent || "";
                    navigator.clipboard.writeText(text).then(function() {{
                        copyBtn.innerText = "已复制！";
                        setTimeout(function() {{ copyBtn.innerText = "复制授权码"; }}, 2000);
                    }});
                }});
            }}
        }})();
    </script>
</body>
</html>"#
        )
    } else {
        let err_raw = query
            .error_description
            .as_deref()
            .or(query.error.as_deref())
            .unwrap_or("未获得有效授权码");
        let err_msg = html_escape(err_raw);
        format!(
            r#"<!DOCTYPE html>
<html lang="zh-CN">
<head>
    <meta charset="UTF-8">
    <title>Prism - 授权失败</title>
    <style>
        body {{ font-family: sans-serif; background: #090d16; color: #e2e8f0; display: flex; align-items: center; justify-content: center; min-height: 100vh; margin: 0; }}
        .card {{ background: #111827; border: 1px solid #ef4444; border-radius: 16px; padding: 32px; max-width: 480px; width: 100%; text-align: center; }}
        h2 {{ color: #ef4444; }}
        p {{ color: #94a3b8; }}
    </style>
</head>
<body>
    <div class="card">
        <h2>GitHub 授权失败</h2>
        <p>{err_msg}</p>
    </div>
</body>
</html>"#
        )
    };

    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'none';",
            ),
            (
                header::HeaderName::from_static("x-content-type-options"),
                "nosniff",
            ),
            (header::HeaderName::from_static("x-frame-options"), "DENY"),
        ],
        content,
    )
}
