using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class OverviewAddressTests
{
    private readonly RecordingConfigStore _store = new();

    private ClientOverviewViewModel Create() => new(
        new NativeClientService(() => throw new NotSupportedException(),
            _ => throw new NotSupportedException(), () => throw new NotSupportedException()),
        new AdminApiClient(() => null, _ => throw new NotSupportedException()), _store);

    [Theory]
    [InlineData("tcp://host:123", "tcp://", "host:123")]
    [InlineData("wt://relay:7000?name=Home", "wt://", "relay:7000?name=Home")]
    [InlineData("wss://host", "wss://", "host")]
    [InlineData("TCP://host", "quic://", "TCP://host")]
    [InlineData("webtransport://host", "quic://", "webtransport://host")]
    [InlineData("unknown://relay", "quic://", "unknown://relay")]
    [InlineData("relay:123", "quic://", "relay:123")]
    [InlineData("://host", "quic://", "://host")]
    public void TypedAddressesRecognizeOnlyVisibleShortcuts(string value, string protocol, string input)
    {
        var page = Create();
        page.SelectedProtocol = "quic://";
        page.RemoteLinkInput = value;
        Assert.Equal(protocol, page.SelectedProtocol);
        Assert.Equal(input, page.RemoteLinkInput);
        Assert.Empty(_store.Changes);
    }

    [Theory]
    [InlineData("WSS://relay", "WSS://", "relay")]
    [InlineData("webtransport://relay:7000", "webtransport://", "relay:7000")]
    [InlineData("custom://relay:7000", "custom://", "relay:7000")]
    [InlineData("relay", "tcp://", "relay")]
    [InlineData("", "tcp://", "previous")]
    public void StoredProfilesKeepCustomSchemesAndPreserveEmptyInputs(string address, string protocol, string input)
    {
        var page = Create();
        page.RemoteLinkInput = "tcp://previous";
        var profile = new ClientProfile("p", "Test", address, "quic", "", ":5000", false);
        page.SelectedProfile = profile;
        Assert.Equal(protocol, page.SelectedProtocol);
        Assert.Equal(input, page.RemoteLinkInput);
        Assert.Equal(address, page.ServerAddress);
        Assert.Equal("QUIC", page.ActiveTransport);
        Assert.Equal(":5000", page.ListenAddress);
        Assert.Equal(ClientConfigChanges.SelectProfile(profile), Assert.Single(_store.Changes));
    }

    [Fact]
    public void NewProfilesLinksAndOverviewUseTheSameLocalDefault()
    {
        var page = Create();
        Assert.Equal("auto://", page.SelectedProtocol);
        Assert.Equal(["auto://", "prism://", "wt://", "quic://", "tcp://", "kcp://", "ws://", "wss://"],
            page.SupportedProtocols);
        Assert.Equal("127.0.0.1:25565", page.ListenAddress);
        Assert.Equal(page.ListenAddress, EditableProfile.Create().ListenAddr);
        Assert.Equal(page.ListenAddress, PrismLinkService.Parse("prism://relay")!.ListenAddr);
        page.ListenAddress = "";
        page.UpdateComputedProperties();
        Assert.EndsWith(" -> 127.0.0.1:25565", page.MappingText);
    }

    [Theory]
    [InlineData("raw://example", "raw://example")]
    [InlineData("wss://host", "wss://host")]
    [InlineData("host:7000", "tcp://host:7000")]
    public void CopyAndConnectUseTheSameAddress(string raw, string expected)
    {
        var page = Create();
        page.SelectedProtocol = "tcp://";
        page.RemoteLinkInput = raw;
        Assert.Equal(expected, page.ConnectionAddress);
    }
}
