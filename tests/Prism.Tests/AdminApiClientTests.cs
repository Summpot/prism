using Prism.Native;
using Prism.Services;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class AdminApiClientTests
{
    private static Task<AdminRpcResponse> Success(string body) =>
        Task.FromResult(new AdminRpcResponse(true, 200, body, new(), null, null));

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
}
