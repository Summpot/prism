using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class AdminRemovalTests
{
    private sealed class Users(AdminApiClient api, Task<bool> answer) : AdminUsersViewModel(api)
    {
        private protected override Task<bool> ConfirmRemovalAsync(string message, string confirmText) => answer;
    }

    private sealed class Connections(AdminApiClient api, Task<bool> answer) : AdminConnectionsViewModel(api)
    {
        protected override bool IsConnected => true;
        private protected override Task<bool> ConfirmRemovalAsync(string message, string confirmText) => answer;
    }

    [Fact]
    public async Task EqualConnectionIdsOnTwoServersDoNotMakeRowsInterchangeable()
    {
        var calls = new List<string>();
        var api = new AdminApiClient(() => null, request =>
        {
            calls.Add(request.Method);
            return Task.FromResult(new AdminRpcResponse(true, 200, """[{"id":"same-id"}]""", new(), null, null));
        });
        var page = new Connections(api, Task.FromResult(true));
        await page.RefreshAsync();
        var previous = Assert.Single(page.Connections);
        api.ChangeSessionContext();
        await page.RefreshAsync();
        await page.DisconnectAsync(previous);
        Assert.Equal(["connections", "connections"], calls);
        await page.DisconnectAsync(Assert.Single(page.Connections));
        Assert.Equal(["connections", "connections", "connections.close"], calls);
        Assert.Empty(page.Connections);
    }

    private readonly List<AdminRpcRequest> _calls = [];
    private readonly AdminApiClient _api;
    private readonly TaskCompletionSource<bool> _confirmation = new();
    private readonly TaskCompletionSource<AdminRpcResponse> _reply = new();

    public AdminRemovalTests()
    {
        _api = new AdminApiClient(() => null, request =>
        {
            _calls.Add(request);
            return _reply.Task;
        });
    }

    private (AdminRefreshViewModel Page, Task Completion, Func<int> Remaining) Begin(bool token)
    {
        if (token)
        {
            var page = new Users(_api, _confirmation.Task);
            var item = new TokenRowItem { Id = "old-row" };
            page.Tokens.Add(item);
            return (page, page.RevokeTokenAsync(item), () => page.Tokens.Count);
        }
        else
        {
            var page = new Connections(_api, _confirmation.Task);
            var item = new ConnectionItem { Id = "old-row" };
            page.Connections.Add(item);
            return (page, page.DisconnectAsync(item), () => page.Connections.Count);
        }
    }

    private void Succeed() => _reply.SetResult(new AdminRpcResponse(true, 200, "{}", new(), null, null));

    [Theory]
    [InlineData(false, false, false)]
    [InlineData(true, false, false)]
    [InlineData(false, true, true)]
    [InlineData(true, true, true)]
    public async Task CancelledOrSupersededPromptsNeverSend(bool token, bool change, bool confirm)
    {
        var (_, pending, remaining) = Begin(token);
        Assert.Empty(_calls);
        if (change) _api.ChangeSessionContext();
        Succeed();
        _confirmation.SetResult(confirm);
        await pending;
        Assert.Empty(_calls);
        Assert.Equal(1, remaining());
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task ConfirmedRemovalSendsTheOriginalIdentifierOnce(bool token)
    {
        var (_, pending, remaining) = Begin(token);
        _confirmation.SetResult(true);
        Succeed();
        await pending;
        var sent = Assert.Single(_calls);
        Assert.Equal(token ? "auth.tokens.revoke" : "connections.close", sent.Method);
        Assert.Equal("old-row", sent.Params[token ? "token_id" : "id"]);
        Assert.Equal(0, remaining());
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task AnErrorOnTheOriginalConnectionStillReachesThePage(bool token)
    {
        _confirmation.SetResult(true);
        var (page, pending, remaining) = Begin(token);
        _reply.SetException(new IOException("failed request"));
        await pending;
        Assert.Contains("failed request", page.ErrorMessage);
        Assert.Equal(1, remaining());
    }

    [Theory]
    [InlineData(false, false)]
    [InlineData(false, true)]
    [InlineData(true, false)]
    [InlineData(true, true)]
    public async Task AResponseAfterSwitchingCannotChangeThePage(bool token, bool fail)
    {
        _confirmation.SetResult(true);
        var (page, pending, remaining) = Begin(token);
        Assert.Single(_calls);
        _api.ChangeSessionContext();
        page.ErrorMessage = "current";
        if (fail) _reply.SetException(new IOException("old connection"));
        else Succeed();
        await pending;
        Assert.Equal("current", page.ErrorMessage);
        Assert.Equal(1, remaining());
    }
}
