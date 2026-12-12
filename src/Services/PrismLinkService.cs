using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.RegularExpressions;
using System.Web;

namespace Prism.Services;

// The profile editor binds this field with x:Static.
internal static class ProfileDefaults
{
    public const string ListenAddress = "127.0.0.1:25565";
}

public class ParsedPrismLink
{
    public string Name { get; set; } = "";
    public string ServerAddr { get; set; } = "";
    public string Transport { get; set; } = "auto";
    public string AuthToken { get; set; } = "";
    public string ListenAddr { get; set; } = ProfileDefaults.ListenAddress;
    public bool FakeLanBroadcast { get; set; } = true;
}

public static partial class PrismLinkService
{
    // Profile choices are ordered. The overview only offers selected URI shortcuts.
    private static readonly (string Id, string[] Aliases)[] Transports =
    [
        ("auto", ["prism"]),
        ("webtransport", ["wt"]),
        ("tcp", []),
        ("kcp", []),
        ("quic", []),
        ("websocket", ["ws", "wss"])
    ];

    private static readonly string ProfilePattern =
        "^(" + string.Join('|', Transports.SelectMany(t => t.Aliases.Prepend(t.Id)).Select(Regex.Escape))
        + ")://(?<rest>.+)$";

    internal static List<string> ProfileTransports() => [.. Transports.Select(t => t.Id)];

    public static string NormalizeTransport(string? transport)
    {
        var name = transport?.ToLowerInvariant().Trim();
        foreach (var (id, aliases) in Transports)
        {
            if (name == id || aliases.Contains(name)) return id;
        }
        return "auto";
    }

    // The optional credential remains part of the public signature. Shared links omit it.
    public static string Encode(string name, string serverAddr, string transport, string listenAddr, bool fakeLanBroadcast, string? authToken = null)
    {
        var server = string.IsNullOrWhiteSpace(serverAddr) ? "127.0.0.1:7000" : serverAddr.Trim();
        var query = HttpUtility.ParseQueryString(string.Empty);

        if (!string.IsNullOrWhiteSpace(name))
        {
            query["name"] = name.Trim();
        }
        if (!string.IsNullOrWhiteSpace(transport) && !transport.Equals("auto", StringComparison.OrdinalIgnoreCase))
        {
            query["transport"] = transport.ToLowerInvariant();
        }
        if (!string.IsNullOrWhiteSpace(listenAddr) && !listenAddr.Equals(ProfileDefaults.ListenAddress, StringComparison.OrdinalIgnoreCase))
        {
            query["listen"] = listenAddr.Trim();
        }
        if (!fakeLanBroadcast)
        {
            query["fake_lan"] = "0";
        }

        var qs = query.ToString();
        return string.IsNullOrEmpty(qs) ? $"prism://{server}" : $"prism://{server}?{qs}";
    }

    public static ParsedPrismLink? Parse(string raw)
    {
        if (string.IsNullOrWhiteSpace(raw)) return null;
        var trimmed = raw.Trim();

        const string legacyPrefix = "prism://base64/";
        if (trimmed.StartsWith(legacyPrefix, StringComparison.OrdinalIgnoreCase) &&
            ParseLegacy(trimmed[legacyPrefix.Length..]) is { } legacy)
        {
            return legacy;
        }

        var match = Regex.Match(trimmed, ProfilePattern, RegexOptions.IgnoreCase);
        if (match.Success)
        {
            var parts = match.Groups["rest"].Value.Split('?', 2);
            var address = parts[0].TrimEnd('/');
            var query = HttpUtility.ParseQueryString(parts.Length == 2 ? parts[1] : "");
            var lan = query["fake_lan"];
            return new ParsedPrismLink
            {
                Name = query["name"] ?? address,
                ServerAddr = address,
                Transport = NormalizeTransport(query["transport"] ?? match.Groups[1].Value),
                AuthToken = query["token"] ?? "",
                ListenAddr = query["listen"] ?? ProfileDefaults.ListenAddress,
                FakeLanBroadcast = lan != "0" && !string.Equals(lan, "false", StringComparison.OrdinalIgnoreCase)
            };
        }

        if (IsWebAddress(trimmed))
        {
            if (!Uri.TryCreate(trimmed, UriKind.Absolute, out var uri)) return null;
            return new ParsedPrismLink { Name = uri.Host, ServerAddr = uri.Host };
        }

        return trimmed.Contains(' ') ? null : new ParsedPrismLink { Name = trimmed, ServerAddr = trimmed };
    }

    // Legacy links also accept incomplete JSON fragments. An invalid payload
    // falls through to regular prism:// parsing, including the base64/ prefix.
    private static ParsedPrismLink? ParseLegacy(string payload)
    {
        try
        {
            var text = System.Text.Encoding.UTF8.GetString(Convert.FromBase64String(payload));

            string? Field(string key)
            {
                var match = Regex.Match(text, $@"""{key}""\s*:\s*""([^""]+)""");
                return match.Success ? match.Groups[1].Value : null;
            }

            var address = Field("server_addr");
            if (address == null) return null;
            return new ParsedPrismLink
            {
                Name = Field("name") ?? address,
                ServerAddr = address,
                Transport = NormalizeTransport(Field("transport")),
                AuthToken = Field("auth_token") ?? "",
                ListenAddr = Field("listen_addr") ?? ProfileDefaults.ListenAddress,
                FakeLanBroadcast = !text.Contains(@"""fake_lan_broadcast"":false")
            };
        }
        catch (FormatException)
        {
            return null;
        }
        catch (RegexMatchTimeoutException)
        {
            return null;
        }
    }

    private static bool IsWebAddress(string value) =>
        value.StartsWith("http://", StringComparison.OrdinalIgnoreCase) ||
        value.StartsWith("https://", StringComparison.OrdinalIgnoreCase);
}
