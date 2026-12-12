using System;
using System.Web;

namespace Prism.Services;

public static partial class PrismLinkService
{
    public static DeepLinkResult ParseDeepLink(string rawUrl)
    {
        if (string.IsNullOrWhiteSpace(rawUrl)) return new();
        var trimmed = rawUrl.Trim();

        if (CallbackTarget(trimmed) is { } target)
        {
            var parts = target.Split('#', 2);
            var start = parts[0].IndexOf('?');
            var queryString = start < 0 ? "" : parts[0][(start + 1)..];
            if (parts.Length == 2 && parts[1].Length != 0)
            {
                queryString = queryString.Length == 0 ? parts[1] : queryString + "&" + parts[1];
            }

            var query = HttpUtility.ParseQueryString(queryString);
            var token = query["token"];
            if (!string.IsNullOrWhiteSpace(token))
            {
                return new DeepLinkResult
                {
                    Kind = "auth",
                    Token = token,
                    Username = query["username"] ?? query["user_id"],
                    Role = query["role"]
                };
            }

            var code = query["code"];
            if (!string.IsNullOrWhiteSpace(code))
            {
                return new DeepLinkResult { Kind = "auth-code", Code = code, State = query["state"] };
            }
        }

        var profile = Parse(trimmed);
        return string.IsNullOrWhiteSpace(profile?.ServerAddr)
            ? new DeepLinkResult()
            : new DeepLinkResult { Kind = "profile", Profile = profile };
    }

    // Only the custom scheme accepts bare auth/oauth and credentials in the fragment.
    private static string? CallbackTarget(string value)
    {
        const string scheme = "prism://";
        if (value.StartsWith(scheme, StringComparison.OrdinalIgnoreCase))
        {
            var rest = value[scheme.Length..];
            var path = rest.Split(['?', '#'], 2)[0].TrimEnd('/').ToLowerInvariant();
            return path is "auth" or "oauth" || IsCallbackPath(path) ? rest : null;
        }

        if (!IsWebAddress(value) || !Uri.TryCreate(value, UriKind.Absolute, out var web)) return null;
        return IsCallbackPath(web.AbsolutePath.Trim('/').ToLowerInvariant()) ? web.PathAndQuery : null;
    }

    private static bool IsCallbackPath(string path) =>
        path is "auth/callback" or "auth/github/callback" or "oauth/callback" or "login";
}

public class DeepLinkResult
{
    public string Kind { get; set; } = "unknown";
    public string? Token { get; set; }
    public string? Code { get; set; }
    public string? State { get; set; }
    public string? Username { get; set; }
    public string? Role { get; set; }
    public ParsedPrismLink? Profile { get; set; }
}
