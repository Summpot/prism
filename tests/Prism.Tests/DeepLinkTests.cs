using Prism.Services;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class DeepLinkTests
{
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

    [Fact]
    public void TokenWinsOverCodeOnlyInsideACallback()
    {
        var link = PrismLinkService.ParseDeepLink("prism://auth?user_id=old&code=abc#token=x&username=m&role=user");
        Assert.Equal("auth", link.Kind);
        Assert.Equal("x", link.Token);
        Assert.Equal("m", link.Username);
        Assert.Equal("user", link.Role);
        Assert.Null(link.Code);
        Assert.Null(link.Profile);
        Assert.Equal("id", PrismLinkService.ParseDeepLink("prism://oauth?token=x&user_id=id").Username);
    }

    [Theory]
    [InlineData("https://example.org/auth?token=x", "example.org")]
    [InlineData("http://example.org/oauth?code=x", "example.org")]
    [InlineData("https://example.org/login#token=x", "example.org")]
    [InlineData("prism://auth/callback?token=%20", "auth/callback")]
    [InlineData("prism://login.example.org?code=x", "login.example.org")]
    [InlineData("tcp://login?token=x", "login")]
    public void NonCallbacksAndMissingCredentialsRetainProfileFallback(string raw, string expected)
    {
        var link = PrismLinkService.ParseDeepLink(raw);
        Assert.Equal("profile", link.Kind);
        Assert.Equal(expected, link.Profile?.ServerAddr);
        Assert.Null(link.Token);
        Assert.Null(link.Code);
    }

    [Theory]
    [InlineData("https://example.org/OAuth/Callback/?code=c#token=x", null)]
    [InlineData("http://example.org/login?token=%20&code=c&state=s", "s")]
    [InlineData("prism://AUTH/?code=c#state=s", "s")]
    public void WebCallbacksUsePathAndQueryAndPrismAlsoReadsTheFragment(string raw, string? expectedState)
    {
        var link = PrismLinkService.ParseDeepLink(raw);
        Assert.Equal("auth-code", link.Kind);
        Assert.Equal("c", link.Code);
        Assert.Equal(expectedState, link.State);
        Assert.Null(link.Token);
    }
}
