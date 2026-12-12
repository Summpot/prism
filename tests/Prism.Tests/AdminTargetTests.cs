using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class AdminTargetTests
{
    private sealed class Accounts(AdminApiClient api) : AdminUsersViewModel(api)
    {
        protected override bool IsConnected => true;
        private protected override Task<bool> ConfirmRemovalAsync(string message, string confirmText) =>
            Task.FromResult(true);
    }

    private string _users = """[{"id":"same-id","username":"name","role":"member"}]""";
    private readonly List<string> _writes = [];
    private readonly AdminApiClient _api;
    private readonly TaskCompletionSource<AdminRpcResponse> _reply = new(TaskCreationOptions.RunContinuationsAsynchronously);

    public AdminTargetTests()
    {
        _api = new AdminApiClient(() => null, request =>
        {
            string? body = request.Method switch
            {
                "auth.users" => _users,
                "auth.tokens.list" => """[{"id":"same-id","name":"name"}]""",
                "auth.session" => "{}",
                _ => null
            };
            if (body != null) return Task.FromResult(Response(body));
            _writes.Add(request.Method);
            return _reply.Task;
        });
    }

    private static AdminRpcResponse Response(string body) => new(true, 200, body, new(), null, null);

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task OldAccountRowsCannotTargetTheNextConnectionEvenWithTheSameIds(bool refresh)
    {
        var page = new Accounts(_api);
        await page.RefreshAsync();
        var user = Assert.Single(page.Users);
        var token = Assert.Single(page.Tokens);
        page.EditingUser = user;
        page.EditRole = "disabled";

        _api.ChangeSessionContext();
        if (refresh) await page.RefreshAsync();
        _reply.SetResult(Response("{}"));
        await page.ToggleUserRoleAsync(user);
        await page.RevokeTokenAsync(token);
        await page.SaveUserChangesAsync();
        Assert.Empty(_writes);
        Assert.Equal("MEMBER", user.Role);
        Assert.Same(user, page.EditingUser);

        if (!refresh) await page.RefreshAsync();
        await page.ToggleUserRoleAsync(Assert.Single(page.Users));
        await page.RevokeTokenAsync(Assert.Single(page.Tokens));
        Assert.Equal(["auth.user.put", "auth.tokens.revoke"], _writes);
    }

    [Fact]
    public async Task EmptyAccountsAfterASwitchCannotKeepThePreviousTokenRecipient()
    {
        var page = new Accounts(_api);
        await page.RefreshAsync();
        Assert.Equal("same-id", page.SelectedUserId);
        _api.ChangeSessionContext();
        _users = "[]";
        await page.RefreshAsync();
        page.NewTokenName = "draft";
        _reply.SetResult(Response("{}"));
        await page.SubmitCreateTokenAsync();
        Assert.Empty(_writes);
        Assert.Empty(page.SelectedUserId);
        _users = """[{"id":"current"}]""";
        await page.RefreshAsync();
        Assert.Equal("current", page.SelectedUserId);
    }

    [Fact]
    public async Task AnOldAccountListCannotSupplyTheTargetForANewToken()
    {
        var page = new Accounts(_api);
        await page.RefreshAsync();
        page.NewTokenName = "draft";
        _api.ChangeSessionContext();
        _reply.SetResult(Response("{}"));
        await page.SubmitCreateTokenAsync();
        Assert.Empty(_writes);
        Assert.Null(page.CreatedRawToken);
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task ATokenReplyCannotInsertRowsIntoADifferentAccountList(bool fail)
    {
        var page = new Accounts(_api);
        await page.RefreshAsync();
        page.NewTokenName = "draft";
        var pending = page.SubmitCreateTokenAsync();
        Assert.Equal(["auth.tokens.create"], _writes);
        _api.ChangeSessionContext();
        await page.RefreshAsync();
        page.ErrorMessage = "current";
        if (fail) _reply.SetException(new IOException("old connection"));
        else _reply.SetResult(Response("""{"token":{"id":"old","name":"draft"}}"""));
        await pending;
        Assert.Equal("current", page.ErrorMessage);
        Assert.Equal("same-id", Assert.Single(page.Tokens).Id);
    }

    [Fact]
    public async Task LocallyAddedTokenRowsHaveTheSameOriginAsFetchedRows()
    {
        var page = new Accounts(_api);
        await page.RefreshAsync();
        page.NewTokenName = "draft";
        _reply.SetResult(Response("""{"token":{"id":"created","name":"draft"}}"""));
        await page.SubmitCreateTokenAsync();
        var created = page.Tokens[0];
        Assert.Equal("created", created.Id);
        _api.ChangeSessionContext();
        await page.RevokeTokenAsync(created);
        Assert.Equal(["auth.tokens.create"], _writes);
    }

    [Theory]
    [InlineData(false, false)]
    [InlineData(false, true)]
    [InlineData(true, false)]
    [InlineData(true, true)]
    public async Task AnOldRoleChangeCannotCloseOrReportOnTheNewPage(bool edit, bool fail)
    {
        var page = new Accounts(_api);
        await page.RefreshAsync();
        var user = Assert.Single(page.Users);
        page.EditingUser = user;
        page.EditRole = "disabled";
        page.ShowEditUserDialog = true;
        var pending = edit ? page.SaveUserChangesAsync() : page.ToggleUserRoleAsync(user);
        Assert.Equal(["auth.user.put"], _writes);
        _api.ChangeSessionContext();
        page.ErrorMessage = "current";
        if (fail) _reply.SetException(new IOException("old connection"));
        else _reply.SetResult(Response("{}"));
        await pending;
        Assert.Equal("MEMBER", user.Role);
        Assert.True(page.ShowEditUserDialog);
        Assert.Equal("current", page.ErrorMessage);
    }
}
