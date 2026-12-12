using Prism.Services;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class PrismLinkTests
{
    [Theory]
    [InlineData("example.org:7000", "example.org:7000", "auto")]
    [InlineData("https://example.org:443/path", "example.org", "auto")]
    [InlineData("prism://example.org:7000", "example.org:7000", "auto")]
    [InlineData("wt://example.org", "example.org", "webtransport")]
    [InlineData("WSS://example.org", "example.org", "websocket")]
    [InlineData("kcp://example.org", "example.org", "kcp")]
    [InlineData("tcp://example.org?transport=QUIC", "example.org", "quic")]
    public void ProfileLinksKeepDesktopTransportAliases(string raw, string address, string transport)
    {
        var link = PrismLinkService.ParseDeepLink(raw);
        Assert.Equal("profile", link.Kind);
        Assert.NotNull(link.Profile);
        Assert.Equal(address, link.Profile.ServerAddr);
        Assert.Equal(transport, link.Profile.Transport);
        Assert.Equal("127.0.0.1:25565", link.Profile.ListenAddr);
        Assert.True(link.Profile.FakeLanBroadcast);
    }

    [Fact]
    public void ShareLinkRoundTripsPreferencesWithoutCredentials()
    {
        var encoded = PrismLinkService.Encode("A & B", "localhost:1234", "quic", ":9000", false, "private");
        Assert.DoesNotContain("private", encoded);
        var decoded = PrismLinkService.Parse(encoded);
        Assert.NotNull(decoded);
        Assert.Equal("A & B", decoded.Name);
        Assert.Equal("localhost:1234", decoded.ServerAddr);
        Assert.Equal("quic", decoded.Transport);
        Assert.Equal(":9000", decoded.ListenAddr);
        Assert.False(decoded.FakeLanBroadcast);
        Assert.Empty(decoded.AuthToken);
    }

    [Theory]
    [InlineData("prism", "auto")]
    [InlineData("auto", "auto")]
    [InlineData("wt", "webtransport")]
    [InlineData("webtransport", "webtransport")]
    [InlineData("quic", "quic")]
    [InlineData("tcp", "tcp")]
    [InlineData("kcp", "kcp")]
    [InlineData("ws", "websocket")]
    [InlineData("wss", "websocket")]
    [InlineData("websocket", "websocket")]
    public void ProfileSchemesAndQueryOverridesUseTheSameNames(string scheme, string expected)
    {
        var upper = scheme.ToUpperInvariant();
        Assert.Equal(expected, PrismLinkService.NormalizeTransport($" {upper} "));
        Assert.Equal(expected, PrismLinkService.Parse($"{scheme}://relay.test/")!.Transport);
        Assert.Equal(expected, PrismLinkService.Parse($"tcp://relay.test/?transport={upper}")!.Transport);
    }

    [Fact]
    public void UnrecognizedSchemesAndLegacyBase64KeepTheirOriginalFallbacks()
    {
        var unknown = PrismLinkService.Parse("future://relay.test?transport=wt")!;
        Assert.Equal("future://relay.test?transport=wt", unknown.ServerAddr);
        Assert.Equal("auto", unknown.Transport);
        Assert.Equal("auto", PrismLinkService.Parse("wt://relay.test?transport=future")!.Transport);
        Assert.Equal("auto", PrismLinkService.Parse("wss://relay.test?transport=")!.Transport);
        var invalid = PrismLinkService.Parse("prism://base64/not-valid")!;
        Assert.Equal("base64/not-valid", invalid.ServerAddr);
        var json = """{"server_addr":"legacy","transport":"wss","fake_lan_broadcast":false}""";
        var encoded = Convert.ToBase64String(System.Text.Encoding.UTF8.GetBytes(json));
        var link = PrismLinkService.Parse("prism://base64/" + encoded)!;
        Assert.Equal("legacy", link.Name);
        Assert.Equal("websocket", link.Transport);
        Assert.False(link.FakeLanBroadcast);
        Assert.Equal("127.0.0.1:25565", link.ListenAddr);
    }

    [Fact]
    public void LegacyFormatReadsTheFirstNonEmptyMatchAndUsesItsLiteralBooleanSpelling()
    {
        // Legacy links may contain fragments that are not a complete JSON document.
        const string fields = """
            "server_addr":"", "server_addr" : "one", "server_addr":"two",
            "name": "label", "transport":"wt", "listen_addr":"localhost:10",
            "auth_token":"sample", "fake_lan_broadcast": false
            """;
        var encoded = Convert.ToBase64String(System.Text.Encoding.UTF8.GetBytes(fields));
        var profile = PrismLinkService.Parse("PRISM://BASE64/" + encoded)!;
        Assert.Equal("one", profile.ServerAddr);
        Assert.Equal("label", profile.Name);
        Assert.Equal("webtransport", profile.Transport);
        Assert.Equal("localhost:10", profile.ListenAddr);
        Assert.Equal("sample", profile.AuthToken);
        Assert.True(profile.FakeLanBroadcast);
    }
}
