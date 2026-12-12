using Prism.Native;
using Prism.Services;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class AdminApiClientTests
{
    private static AdminRpcResponse Reply(string body) => new(true, 200, body, new(), null, null);

    private static Task<AdminRpcResponse> Success(string body) => Task.FromResult(Reply(body));

    private static string SessionJson =>
        File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "contracts", "auth_session.json"));

    [Fact]
    public async Task SessionRecoveryPublishesOnlyTheAuthenticatedResponse()
    {
        var calls = new List<AdminRpcRequest>();
        var client = new AdminApiClient(() => "  saved-value  ", request =>
        {
            calls.Add(request);
            return Success(request.Method == "auth.session" ? "{\"authenticated\":false}" : SessionJson);
        });
        var changes = new List<AdminSessionResponse?>();
        client.SessionUpdated += changes.Add;
        var result = await client.GetSessionAsync();

        Assert.Equal(new[] { "auth.session", "authenticate" }, calls.Select(r => r.Method));
        Assert.All(calls, r => Assert.Equal("saved-value", r.Token));
        Assert.Equal("saved-value", calls[1].Params["token"]);
        Assert.True(result.Authenticated);
        Assert.Same(result, client.CurrentSession);
        Assert.Same(result, Assert.Single(changes));
        client.ClearSession();
        Assert.Null(client.CurrentSession);
        Assert.Null(changes[1]);
    }

    [Theory]
    [InlineData(null)]
    [InlineData(" ")]
    [InlineData("***tail")]
    public async Task EmptyOrMaskedValuesDoNotAuthenticate(string? value)
    {
        var calls = new List<AdminRpcRequest>();
        var client = new AdminApiClient(() => value, request =>
        {
            calls.Add(request);
            return Success("{}");
        });
        Assert.False((await client.GetSessionAsync()).Authenticated);
        var sent = Assert.Single(calls);
        Assert.Equal("auth.session", sent.Method);
        Assert.Null(sent.Token);
        await Assert.ThrowsAsync<ArgumentException>(() => client.AuthenticateAsync(value ?? ""));
        Assert.Single(calls);
    }

    [Fact]
    public async Task FailedSessionLookupClearsPreviousStateAndPreservesTheServerError()
    {
        var client = new AdminApiClient(() => null, request =>
            request.Method == "authenticate" ? Success(SessionJson) :
                Task.FromResult(new AdminRpcResponse(false, 403, "", new(), "Forbidden", "denied")));
        await client.AuthenticateAsync("value");
        var changes = new List<AdminSessionResponse?>();
        client.SessionUpdated += changes.Add;
        var error = await Assert.ThrowsAsync<Exception>(() => client.GetSessionAsync());
        Assert.Equal("denied", error.Message);
        Assert.Null(Assert.Single(changes));
        Assert.Null(client.CurrentSession);
    }

    [Fact]
    public async Task MissingStorageDoesNotPreventPublicCalls()
    {
        var client = new AdminApiClient(() => throw new IOException("no storage"), request =>
        {
            Assert.Equal("health", request.Method);
            Assert.Null(request.Token);
            Assert.Empty(request.Params);
            return Success("{\"ok\":true}");
        });
        Assert.True((await client.GetHealthAsync()).Ok);
    }

    [Fact]
    public async Task CloseRetainsItsSeparateMethodAndAcceptsAnEmptySuccessBody()
    {
        var client = new AdminApiClient(() => "  saved-value  ", request =>
        {
            Assert.Equal("connections.close", request.Method);
            Assert.Equal("local", request.Params["id"]);
            Assert.Equal("saved-value", request.Token);
            return Success("");
        });
        await client.CloseConnectionAsync("local");
    }

    [Fact]
    public async Task NestedAndNumericParametersMatchTheNativeParserExamples()
    {
        var sent = new Dictionary<string, Dictionary<string, string>>();
        var client = new AdminApiClient(() => null, request =>
        {
            sent.Add(request.Method, request.Params);
            return Success("{}");
        });
        await client.CreateTokenAsync("build", "user-a", " Connector ", 14);
        await client.PutUserAsync("user-a", "member", ["site-*", "tools"]);
        await client.ExchangeGitHubCodeAsync("abc123", "prism_dev_test");
        await client.UpdateMiddlewareConfigAsync("example", new() { ["limit"] = "256", ["enabled"] = "true" });

        var path = Path.Combine(AppContext.BaseDirectory, "contracts", "admin_requests.json");
        using var expected = System.Text.Json.JsonDocument.Parse(await File.ReadAllTextAsync(path));
        Assert.Equal(expected.RootElement.EnumerateObject().Count(), sent.Count);
        foreach (var entry in expected.RootElement.EnumerateObject())
        {
            var actual = sent[entry.Name];
            Assert.Equal(entry.Value.EnumerateObject().Count(), actual.Count);
            foreach (var param in entry.Value.EnumerateObject())
                Assert.Equal(param.Value.GetString(), actual[param.Name]);
        }
    }

    private static TaskCompletionSource<AdminRpcResponse> Pending() =>
        new(TaskCreationOptions.RunContinuationsAsynchronously);

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task LateReadReturnsItsOwnOutcomeWithoutOverwritingTheNewerSession(bool fail)
    {
        var first = Pending();
        var calls = 0;
        var api = new AdminApiClient(() => null, _ =>
            ++calls == 1 ? first.Task : Success("""{"authenticated":true,"username":"new"}"""));
        var updates = new List<AdminSessionResponse?>();
        api.SessionUpdated += updates.Add;
        var late = api.GetSessionAsync();
        var current = await api.GetSessionAsync();
        if (fail)
        {
            first.SetException(new IOException("old error"));
            await Assert.ThrowsAsync<IOException>(() => late);
        }
        else
        {
            first.SetResult(Reply("""{"authenticated":true,"username":"old"}"""));
            Assert.Equal("old", (await late).Username);
        }

        Assert.Same(current, api.CurrentSession);
        Assert.Same(current, Assert.Single(updates));
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task ClearInvalidatesAnOutstandingReadOrLogin(bool login)
    {
        var reply = Pending();
        var api = new AdminApiClient(() => null, _ => reply.Task);
        var updates = new List<AdminSessionResponse?>();
        api.SessionUpdated += updates.Add;
        var pending = login ? api.AuthenticateAsync("fixture") : api.GetSessionAsync();
        api.ClearSession();
        reply.SetResult(Reply(SessionJson));
        Assert.True((await pending).Authenticated);
        Assert.Null(api.CurrentSession);
        Assert.Null(Assert.Single(updates));
    }

    [Fact]
    public async Task PreClearLookupCannotStartAFallbackAfterClear()
    {
        var reply = Pending();
        var calls = new List<string>();
        var api = new AdminApiClient(() => "fixture", request =>
        {
            calls.Add(request.Method);
            return request.Method == "auth.session" ? reply.Task : Success(SessionJson);
        });
        var pending = api.GetSessionAsync();
        api.ClearSession();
        reply.SetResult(Reply("""{"authenticated":false}"""));
        Assert.False((await pending).Authenticated);
        Assert.Equal(["auth.session"], calls);
        Assert.Null(api.CurrentSession);
    }

    [Fact]
    public async Task RecoveryInProgressBelongsToTheOriginalRead()
    {
        var reply = Pending();
        var api = new AdminApiClient(() => "fixture", request =>
            request.Method == "auth.session" ? Success("""{"authenticated":false}""") : reply.Task);
        var pending = api.GetSessionAsync();
        Assert.False(pending.IsCompleted);
        api.ClearSession();
        reply.SetResult(Reply(SessionJson));
        Assert.True((await pending).Authenticated);
        Assert.Null(api.CurrentSession);
    }
}
