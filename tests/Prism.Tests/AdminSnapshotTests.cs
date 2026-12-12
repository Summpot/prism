using Prism.Common;
using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class AdminSnapshotTests
{
    private sealed class Connections(AdminApiClient api) : AdminConnectionsViewModel(api)
    {
        protected override bool IsConnected => true;
    }

    private sealed class Services(AdminApiClient api) : AdminTunnelServicesViewModel(api)
    {
        protected override bool IsConnected => true;
    }

    private sealed class Overview(AdminApiClient api) : AdminOverviewViewModel(api,
        new NativeClientService(() => throw new NotSupportedException(),
            _ => throw new NotSupportedException(), () => throw new NotSupportedException()))
    {
        protected override bool IsConnected => true;
    }

    private sealed class Traffic(AdminApiClient api) : AdminTrafficViewModel(api)
    {
        protected override bool IsConnected => true;
    }

    private readonly AdminApiClient _api;
    private string _services = """[{"service":{"name":"original"},"primary":true}]""";
    private string _connections = """[{"id":"original","host":"host","raw_bytes":1024,"wire_bytes":768}]""";
    private string _stats = """{"global":{"raw_bytes":1024}}""";

    public AdminSnapshotTests()
    {
        _api = new AdminApiClient(() => null, request =>
        {
            var body = request.Method switch
            {
                "tunnel_services" => _services,
                "connections" => _connections,
                "optimizer_stats" => _stats,
                "health" => """{"ok":true}""",
                "config_path" => "{}",
                _ => throw new InvalidOperationException(request.Method)
            };
            return Task.FromResult(new AdminRpcResponse(true, 200, body, new(), null, null));
        });
    }

    [Fact]
    public async Task InvalidTimestampsCannotReplaceSearchableConnectionsWithAPartialList()
    {
        var page = new Connections(_api);
        await page.RefreshAsync();
        var row = Assert.Single(page.Connections);
        Assert.Equal("host", row.PeerAddr);
        Assert.Equal("1 KB", row.RawBytes);
        Assert.Equal(Formatters.FormatPercentage(0.25), row.OptimizerText);
        _connections = """[{"id":"different"},{"started_at_unix_ms":9223372036854775807}]""";
        await page.RefreshAsync();
        Assert.NotNull(page.ErrorMessage);
        page.SearchQuery = " ORIGIN ";
        Assert.Same(row, Assert.Single(page.Connections));
        _connections = "[]";
        await page.RefreshAsync();
        Assert.Null(page.ErrorMessage);
        page.SearchQuery = "";
        Assert.Empty(page.Connections);
    }

    [Fact]
    public async Task InvalidServiceRowsDoNotAppearAfterChangingTheFilter()
    {
        var page = new Services(_api);
        await page.RefreshAsync();
        var row = Assert.Single(page.Services);
        _services = """[{"service":{"name":"different"}},null]""";
        await page.RefreshAsync();
        Assert.NotNull(page.ErrorMessage);
        page.TogglePrimaryOnly();
        Assert.Same(row, Assert.Single(page.Services));
    }

    [Fact]
    public async Task CountsAndPreviewKeepTheirLastConsistentSnapshotOnConversionFailure()
    {
        var page = new Overview(_api);
        await page.RefreshAsync();
        var row = Assert.Single(page.PreviewServices);
        _services = """[{"service":{"name":"different"}},null]""";
        _connections = "[]";
        await page.RefreshAsync();
        Assert.NotNull(page.ErrorMessage);
        Assert.Same(row, Assert.Single(page.PreviewServices));
        Assert.Equal(1, page.ServiceCount);
        Assert.Equal(1, page.ConnectionCount);
        _services = "[{},{},{},{},{},{},{}]";
        await page.RefreshAsync();
        Assert.Null(page.ErrorMessage);
        Assert.Equal(7, page.ServiceCount);
        Assert.Equal(6, page.PreviewServices.Count);
        Assert.Equal(0, page.ConnectionCount);
    }

    [Fact]
    public async Task BadConnectionDataDoesNotMixNewTotalsAndPreviousTraffic()
    {
        var page = new Traffic(_api);
        await page.RefreshAsync();
        Assert.Equal("1 KB", page.RawBytesText);
        Assert.Equal("1 KB -> 768 B", page.LiveThroughputText);
        _connections = """[{"raw_bytes":4},null]""";
        _stats = """{"global":{"raw_bytes":128}}""";
        await page.RefreshAsync();
        Assert.NotNull(page.ErrorMessage);
        Assert.Equal("1 KB", page.RawBytesText);
        Assert.Equal(1, page.LiveSessionsCount);
        Assert.Equal("1 KB -> 768 B", page.LiveThroughputText);
    }
}
