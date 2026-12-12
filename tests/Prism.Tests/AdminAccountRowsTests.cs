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
}
