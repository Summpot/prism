using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.RegularExpressions;
using System.Web;

namespace Prism.Services;

public class ParsedPrismLink
{
    public string Name { get; set; } = "";
    public string ServerAddr { get; set; } = "";
    public string Transport { get; set; } = "auto";
    public string AuthToken { get; set; } = "";
    public string ListenAddr { get; set; } = PrismLinkService.DefaultListenAddress;
    public bool FakeLanBroadcast { get; set; } = true;
}

public static partial class PrismLinkService
{
    internal const string DefaultListenAddress = "127.0.0.1:25565";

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
        if (!string.IsNullOrWhiteSpace(listenAddr) && !listenAddr.Equals(DefaultListenAddress, StringComparison.OrdinalIgnoreCase))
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

        // 0. Base64 encoded JSON link
        if (trimmed.StartsWith("prism://base64/", StringComparison.OrdinalIgnoreCase))
        {
            try
            {
                var b64 = trimmed.Substring("prism://base64/".Length);
                var json = System.Text.Encoding.UTF8.GetString(Convert.FromBase64String(b64));
                var serverMatch = Regex.Match(json, @"""server_addr""\s*:\s*""([^""]+)""");
                if (serverMatch.Success)
                {
                    var nameMatch = Regex.Match(json, @"""name""\s*:\s*""([^""]+)""");
                    var transMatch = Regex.Match(json, @"""transport""\s*:\s*""([^""]+)""");
                    var tokenMatch = Regex.Match(json, @"""auth_token""\s*:\s*""([^""]+)""");
                    var listenMatch = Regex.Match(json, @"""listen_addr""\s*:\s*""([^""]+)""");
                    return new ParsedPrismLink
                    {
                        Name = nameMatch.Success ? nameMatch.Groups[1].Value : serverMatch.Groups[1].Value,
                        ServerAddr = serverMatch.Groups[1].Value,
                        Transport = transMatch.Success ? NormalizeTransport(transMatch.Groups[1].Value) : "auto",
                        AuthToken = tokenMatch.Success ? tokenMatch.Groups[1].Value : "",
                        ListenAddr = listenMatch.Success ? listenMatch.Groups[1].Value : DefaultListenAddress,
                        FakeLanBroadcast = !json.Contains(@"""fake_lan_broadcast"":false")
                    };
                }
            }
            catch { }
        }

        // 1. prism:// or scheme:// link
        var match = Regex.Match(trimmed, ProfilePattern, RegexOptions.IgnoreCase);
        if (match.Success)
        {
            var rest = match.Groups["rest"].Value;

            string hostAndPort = rest;
            string queryString = "";
            int qIndex = rest.IndexOf('?');
            if (qIndex >= 0)
            {
                hostAndPort = rest.Substring(0, qIndex).TrimEnd('/');
                queryString = rest.Substring(qIndex + 1);
            }
            else
            {
                hostAndPort = rest.TrimEnd('/');
            }

            var query = HttpUtility.ParseQueryString(queryString);

            var transport = NormalizeTransport(query["transport"] ?? match.Groups[1].Value);
            var name = query["name"] ?? hostAndPort;
            var listen = query["listen"] ?? DefaultListenAddress;
            var token = query["token"] ?? "";
            var fakeLanStr = query["fake_lan"];
            bool fakeLan = fakeLanStr != "0" && !string.Equals(fakeLanStr, "false", StringComparison.OrdinalIgnoreCase);

            return new ParsedPrismLink
            {
                Name = name,
                ServerAddr = hostAndPort,
                Transport = transport,
                AuthToken = token,
                ListenAddr = listen,
                FakeLanBroadcast = fakeLan
            };
        }

        // 2. http:// or https:// URL
        if (IsWebAddress(trimmed))
        {
            try
            {
                var uri = new Uri(trimmed);
                return new ParsedPrismLink
                {
                    Name = uri.Host,
                    ServerAddr = uri.Host
                };
            }
            catch
            {
                return null;
            }
        }

        // 3. raw host:port or host
        if (!trimmed.Contains(' '))
        {
            return new ParsedPrismLink
            {
                Name = trimmed,
                ServerAddr = trimmed
            };
        }

        return null;
    }

    private static bool IsWebAddress(string value) =>
        value.StartsWith("http://", StringComparison.OrdinalIgnoreCase) ||
        value.StartsWith("https://", StringComparison.OrdinalIgnoreCase);
}
