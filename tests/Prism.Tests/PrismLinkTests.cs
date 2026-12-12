using Prism.Services;
using Xunit;

namespace Prism.Tests;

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
    [InlineData("prism://auth/github/callback?code=abc#state=s%2B1")]
    [InlineData("prism://oauth?state=s%2B1&code=abc")]
    [InlineData("https://example.org/auth/callback?code=abc&state=s%2B1")]
    public void LoginCallbacksKeepEncodedState(string raw)
    {
        var link = PrismLinkService.ParseDeepLink(raw);
        Assert.Equal("auth-code", link.Kind);
        Assert.Equal("abc", link.Code);
        Assert.Equal("s+1", link.State);
        Assert.Null(link.Profile);
    }
}
