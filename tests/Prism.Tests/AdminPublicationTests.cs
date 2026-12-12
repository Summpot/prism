using System.Text.Json;
using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class AdminPublicationTests
{
    [Fact]
    public Task Connections() => CheckAsync(api => new ConnectedPages.Connections(api),
        page => Assert.Single(page.Connections).Id);

    [Fact]
    public Task Connectors() => CheckAsync(api => new ConnectedPages.Connectors(api),
        page => Assert.Single(page.Connectors).ClientId);

    [Fact]
    public Task Services() => CheckAsync(api => new ConnectedPages.Services(api),
        page => Assert.Single(page.Services).Name);

    [Fact]
    public Task Accounts() => CheckAsync(api => new ConnectedPages.Accounts(api),
        page => Assert.Single(page.Users).Id);

    [Fact]
    public Task Overview() => CheckAsync(api => new ConnectedPages.Overview(api), page => page.ConfigPath);

    [Fact]
    public Task Runtime() => CheckAsync(api => new ConnectedPages.Runtime(api), page => page.ConfigPath);

    [Fact]
    public Task Traffic() => CheckAsync(api => new ConnectedPages.Traffic(api), page => page.RawBytesText, "2 B");

    private static async Task CheckAsync<T>(Func<AdminApiClient, T> create, Func<T, string> displayed,
        string expected = "current") where T : AdminRefreshViewModel
    {
        var first = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        var reply = first.Task;
        var api = new AdminApiClient(() => null, async request => Response(request.Method, await reply));
        var page = create(api);

        void CheckCurrent()
        {
            Assert.Null(page.ErrorMessage);
            Assert.False(page.IsLoading);
            Assert.Equal(expected, displayed(page));
        }

        // A newer refresh finishes before the first one.
        var earlier = page.RefreshAsync();
        Assert.False(earlier.IsCompleted);
        reply = Task.FromResult(true);
        await page.RefreshAsync();
        CheckCurrent();
        first.SetResult(false);
        await earlier;
        CheckCurrent();

        // This time the poll is still the latest, but its connection is gone.
        var delayed = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        reply = delayed.Task;
        var previousConnection = page.RefreshAsync();
        Assert.False(previousConnection.IsCompleted);
        api.ChangeSessionContext();
        delayed.SetResult(false);
        await previousConnection;
        CheckCurrent();
    }

    private static AdminRpcResponse Response(string method, bool current)
    {
        var name = current ? "current" : "old";
        var body = method switch
        {
            "connections" => JsonSerializer.Serialize(new[] { new { id = name } }),
            "tunnel_services" => JsonSerializer.Serialize(new[] { new { service = new { name }, client_id = name } }),
            "auth.users" => JsonSerializer.Serialize(new[] { new { id = name, username = name } }),
            "auth.tokens.list" => "[]",
            "auth.session" => "{}",
            "config_path" => JsonSerializer.Serialize(new { path = name }),
            "health" => """{"ok":true}""",
            "optimizer_stats" => JsonSerializer.Serialize(new { global = new { raw_bytes = current ? 2 : 1 } }),
            _ => throw new InvalidOperationException(method)
        };
        return new AdminRpcResponse(true, 200, body, new(), null, null);
    }
}
