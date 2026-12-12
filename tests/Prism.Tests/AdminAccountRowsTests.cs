using Prism.I18n;
using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class AdminAccountRowsTests
{
    private sealed class Page(AdminApiClient api) : AdminUsersViewModel(api)
    {
        protected override bool IsConnected => true;
    }

    private string _users = """[{"id":"a","username":"one","display_name":"First","role":"member"}]""";
    private string _tokens = """[{"id":"entry","name":"home","token_type":"client"}]""";

    private Page Create() => new(new AdminApiClient(() => null, request =>
    {
        string body = request.Method switch
        {
            "auth.users" => _users,
            "auth.tokens.list" => _tokens,
            "auth.session" => "{}",
            _ => throw new InvalidOperationException(request.Method)
        };
        return Task.FromResult(new AdminRpcResponse(true, 200, body, new(), null, null));
    }));

    [Fact]
    public async Task DisplayAndSearchUseTheSameFormattedRows()
    {
        var page = Create();
        await page.RefreshAsync();
        Assert.Null(page.ErrorMessage);
        var user = Assert.Single(page.Users);
        Assert.Equal("a", page.SelectedUserId);
        Assert.Equal("First (one)", user.Username);
        Assert.Equal("MEMBER", user.Role);
        Assert.Equal("", user.CreatedAt);
        var token = Assert.Single(page.Tokens);
        Assert.Equal("CLIENT", token.TokenType);
        Assert.Equal("", token.CreatedAt);
        Assert.Equal(Messages.CommonNever(), token.ExpiresAt);
        Assert.Equal(Messages.UsersNever(), token.LastUsed);

        page.SearchQuery = " MEMBER ";
        Assert.Same(user, Assert.Single(page.Users));
        Assert.Empty(page.Tokens);
        page.SearchQuery = "clie";
        Assert.Empty(page.Users);
        Assert.Same(token, Assert.Single(page.Tokens));
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task ChangingConnectionAfterTheSessionReplyInvalidatesRemainingReads(bool fail)
    {
        var users = new TaskCompletionSource<AdminRpcResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        var api = new AdminApiClient(() => null, request => request.Method switch
        {
            "auth.users" => users.Task,
            "auth.tokens.list" => Task.FromResult(new AdminRpcResponse(true, 200, _tokens, new(), null, null)),
            "auth.session" => Task.FromResult(new AdminRpcResponse(true, 200, "{}", new(), null, null)),
            _ => throw new InvalidOperationException(request.Method)
        });
        var page = new Page(api);
        var pending = page.RefreshAsync();
        var session = Assert.IsType<AdminSessionResponse>(api.CurrentSession);
        api.ChangeSessionContext();
        Assert.Same(session, api.CurrentSession);

        if (fail) users.SetException(new IOException("old connection"));
        else users.SetResult(new AdminRpcResponse(true, 200, _users, new(), null, null));
        await pending;

        Assert.False(page.IsLoading);
        Assert.Null(page.ErrorMessage);
        Assert.Empty(page.Users);
        Assert.Empty(page.Tokens);
        Assert.Empty(page.SelectedUserId);

        users = new(TaskCreationOptions.RunContinuationsAsynchronously);
        var current = page.RefreshAsync();
        users.SetResult(new AdminRpcResponse(true, 200, _users, new(), null, null));
        await current;
        Assert.Single(page.Users);
        Assert.Single(page.Tokens);
    }

    [Fact]
    public async Task AFailedRowConversionKeepsThePreviousSnapshotForTheNextSearch()
    {
        var page = Create();
        await page.RefreshAsync();
        var user = Assert.Single(page.Users);
        var token = Assert.Single(page.Tokens);
        _users = """[{"id":"b","username":"other"}]""";
        _tokens = """[{"name":"invalid","expires_at_unix_ms":9223372036854775807}]""";
        await page.RefreshAsync();
        Assert.NotNull(page.ErrorMessage);

        page.SearchQuery = "o";
        Assert.Same(user, Assert.Single(page.Users));
        Assert.Same(token, Assert.Single(page.Tokens));
        _tokens = "[]";
        await page.RefreshAsync();
        Assert.Null(page.ErrorMessage);
        Assert.Equal("other", Assert.Single(page.Users).Username);
        Assert.Empty(page.Tokens);
    }

    [Fact]
    public void OnlyNewRowsMayFallBackToTheRequestedType()
    {
        var record = new AdminTokenRecord { TokenType = "" };
        Assert.Equal("", AccountRows.Token(record).TokenType);
        Assert.Equal("CLIENT", AccountRows.Token(record, "client").TokenType);
        record.TokenType = "client";
        Assert.Equal("CLIENT", AccountRows.Token(record, "connector").TokenType);
    }

    [Fact]
    public void AllDatesUseLocalTimeButOnlyMissingExpiryMeansNever()
    {
        const long timestamp = 1234567890000;
        var user = AccountRows.User(new AdminUserRecord { Username = "name", CreatedAtUnixMs = timestamp });
        var token = AccountRows.Token(new AdminTokenRecord
        {
            CreatedAtUnixMs = timestamp, ExpiresAtUnixMs = 0, LastUsedUnixMs = timestamp
        });
        Assert.Equal("name", user.GithubId);
        Assert.Equal("name", user.Username);
        var created = DateTimeOffset.FromUnixTimeMilliseconds(timestamp).ToLocalTime().ToString("yyyy-MM-dd HH:mm");
        Assert.Equal(created, user.CreatedAt);
        Assert.Equal(created, token.CreatedAt);
        Assert.Equal(created, token.LastUsed);
        Assert.Equal(DateTimeOffset.UnixEpoch.ToLocalTime().ToString("yyyy-MM-dd HH:mm"), token.ExpiresAt);
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task CompletingAnEditCannotChangeOrDismissADifferentDraft(bool succeeds)
    {
        var reply = new TaskCompletionSource<AdminRpcResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        var page = new Page(new AdminApiClient(() => null, _ => reply.Task));
        var first = new UserRowItem { Id = "a", Username = "first", Role = "MEMBER" };
        var second = new UserRowItem { Id = "b", Username = "second", Role = "MEMBER" };
        page.EditingUser = first;
        page.EditRole = "disabled";
        page.EditServiceRules = " one \r\n\r\n two ";
        page.ShowEditUserDialog = true;
        var submitted = page.SaveUserChangesAsync();

        page.CloseEditUserDialog();
        page.EditingUser = second;
        page.EditRole = "member";
        page.EditServiceRules = "three";
        page.ShowEditUserDialog = true;
        page.ErrorMessage = "second draft";
        if (succeeds) reply.SetResult(new AdminRpcResponse(true, 200, "{}", new(), null, null));
        else reply.SetException(new IOException("first draft"));
        await submitted;

        Assert.Same(second, page.EditingUser);
        Assert.True(page.ShowEditUserDialog);
        Assert.Equal("second draft", page.ErrorMessage);
        Assert.Equal("three", page.EditServiceRules);
        Assert.Empty(second.ServiceRules);
        Assert.Equal(succeeds ? "DISABLED" : "MEMBER", first.Role);
        Assert.Equal(succeeds ? new[] { "one", "two" } : Array.Empty<string>(), first.ServiceRules);
    }

    [Fact]
    public async Task SavingTheOpenDraftStillClosesIt()
    {
        var page = new Page(new AdminApiClient(() => null,
            _ => Task.FromResult(new AdminRpcResponse(true, 200, "{}", new(), null, null))));
        var current = new UserRowItem { Id = "a", Username = "current" };
        page.EditingUser = current;
        page.ShowEditUserDialog = true;
        page.EditRole = "member";
        await page.SaveUserChangesAsync();
        Assert.Null(page.EditingUser);
        Assert.False(page.ShowEditUserDialog);
        Assert.Equal("MEMBER", current.Role);
    }
}
