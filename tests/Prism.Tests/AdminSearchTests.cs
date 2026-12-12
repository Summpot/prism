using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class AdminSearchTests
{
    private sealed class Connections(AdminApiClient api) : AdminConnectionsViewModel(api)
    {
        protected override bool IsConnected => true;
    }

    private sealed class Services(AdminApiClient api) : AdminTunnelServicesViewModel(api)
    {
        protected override bool IsConnected => true;
    }

    private sealed class Connectors(AdminApiClient api) : AdminConnectorsViewModel(api)
    {
        protected override bool IsConnected => true;
    }

    private sealed class Accounts(AdminApiClient api) : AdminUsersViewModel(api)
    {
        protected override bool IsConnected => true;
    }

    private readonly AdminApiClient _api = new(() => null, request =>
    {
        var body = request.Method switch
        {
            "tunnel_services" => """
                [{"client_id":"node","remote":null,"primary":true,"service":{"name":"game","local_addr":null}},
                 {"client_id":"other","service":{"name":"ς"}},
                 {"client_id":"node","service":null}]
                """,
            "connections" => """[{"id":"row","client":null,"host":"game","upstream":"next"}]""",
            "auth.users" => """[{"id":"row","username":null,"role":"member"}]""",
            "auth.tokens.list" => """[{"id":"row","name":null,"token_type":"client"}]""",
            "auth.session" => "{}",
            _ => throw new InvalidOperationException(request.Method)
        };
        return Task.FromResult(new AdminRpcResponse(true, 200, body, new(), null, null));
    });

    [Fact]
    public async Task NullPeerLabelsDoNotHideAnUpstreamMatch()
    {
        var page = new Connections(_api);
        await page.RefreshAsync();
        page.SearchQuery = " NEXT ";
        Assert.Equal("row", Assert.Single(page.Connections).Id);
        page.SearchQuery = "absent";
        Assert.Empty(page.Connections);
        page.SearchQuery = null!;
        Assert.Single(page.Connections);
    }

    [Fact]
    public async Task MissingAddressesStillRespectThePrimaryFilter()
    {
        var page = new Services(_api);
        await page.RefreshAsync();
        page.SearchQuery = "absent";
        Assert.Empty(page.Services);
        page.TogglePrimaryOnly();
        page.SearchQuery = null!;
        Assert.Equal(1, page.Services.Count(s => s.Name == "game"));
        Assert.All(page.Services, s => Assert.True(s.Primary));
        page.SearchQuery = "σ";
        Assert.Empty(page.Services);
        page.TogglePrimaryOnly();
        Assert.Equal("ς", Assert.Single(page.Services).Name);
    }

    [Fact]
    public async Task ConnectorsRetainInvariantLowercaseMatchingAcrossMissingRows()
    {
        var page = new Connectors(_api);
        await page.RefreshAsync();
        page.SearchQuery = " GAME ";
        Assert.Equal(2, Assert.Single(page.Connectors).ServiceCount);
        page.SearchQuery = "σ";
        Assert.Empty(page.Connectors);
        page.SearchQuery = null!;
        Assert.Equal(2, page.Connectors.Count);
    }

    [Fact]
    public async Task RolesAndTypesRemainSearchableWhenUserAndTokenLabelsAreMissing()
    {
        var page = new Accounts(_api);
        await page.RefreshAsync();
        page.SearchQuery = " MEMBER ";
        Assert.Single(page.Users);
        Assert.Empty(page.Tokens);
        page.SearchQuery = "client";
        Assert.Empty(page.Users);
        Assert.Single(page.Tokens);
        page.SearchQuery = null!;
        Assert.Single(page.Users);
        Assert.Single(page.Tokens);
    }
}
