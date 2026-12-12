using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class OverviewSessionTests
{
    private static AdminRpcResponse Reply(string body) => new(true, 200, body, new(), null, null);

    private static ClientOverviewViewModel Overview(AdminApiClient api, RecordingConfigStore? store = null) => new(
        new NativeClientService(() => throw new NotSupportedException(),
            _ => throw new NotSupportedException(), () => throw new NotSupportedException()), api, store ?? new RecordingConfigStore());

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task SupersededSessionCannotRestoreTheOverviewCard(bool replace)
    {
        var first = new TaskCompletionSource<AdminRpcResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        var calls = new List<string>();
        var api = new AdminApiClient(() => null, request =>
        {
            calls.Add(request.Method);
            if (calls.Count == 1) return first.Task;
            return Task.FromResult(Reply(request.Method == "auth.session"
                ? """{"authenticated":true,"username":"current"}""" : "{}"));
        });
        var page = Overview(api);
        var old = page.RefreshControlSessionAsync();
        if (replace) await page.RefreshControlSessionAsync();
        else api.ClearSession();

        first.SetResult(Reply("""{"authenticated":true,"username":"stale","is_admin":true}"""));
        await old;

        Assert.False(page.SessionIsAdmin);
        Assert.Equal(replace, page.IsSessionAuthenticated);
        Assert.Equal(replace ? "current" : "", page.SessionUsername);
        Assert.Equal(replace ? 1 : 0, calls.Count(name => name == "auth.providers"));
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task ChangingContextDuringTheLinkDelayCannotRefreshThePreviousSession(bool select)
    {
        var calls = new List<string>();
        var api = new AdminApiClient(() => null, request =>
        {
            calls.Add(request.Method);
            return Task.FromResult(Reply("""{"authenticated":true,"is_admin":true}"""));
        });
        var store = new RecordingConfigStore();
        var page = Overview(api, store);
        var delay = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var pending = page.RefreshControlSessionAsync(delay.Task);
        Assert.Empty(calls);

        var profile = new ClientProfile("second", "Second", "host:7000", "tcp", "", ":25565", false);
        if (select) page.SelectedProfile = profile;
        else await page.SignOutAsync();

        Assert.Equal(select
            ? ClientConfigChanges.SelectProfile(profile)
            : new SaveConfigRequest(null, ClientConfigChanges.Empty with { AuthToken = "", Username = "" }),
            Assert.Single(store.Changes));
        delay.SetResult();
        await pending;
        Assert.Empty(calls);
        Assert.False(page.IsSessionAuthenticated);
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task LateProviderRepliesCannotReplaceNewerOptionsOrErrors(bool fails)
    {
        var first = new TaskCompletionSource<AdminRpcResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        int calls = 0;
        var api = new AdminApiClient(() => null, request =>
        {
            if (request.Method == "auth.session") return Task.FromResult(Reply("{}"));
            return ++calls == 1 ? first.Task : Task.FromResult(Reply("""{"github_enabled":true}"""));
        });
        var page = Overview(api);
        var prior = page.RefreshControlSessionAsync();
        await page.RefreshControlSessionAsync(Task.CompletedTask);
        if (fails) first.SetException(new IOException("old options failed"));
        else first.SetResult(Reply("""{"github_enabled":false}"""));
        await prior;
        Assert.Equal(2, calls);
        Assert.True(page.IsGithubAuthAvailable);
        Assert.Null(page.ProvidersError);
    }

    [Fact]
    public async Task ProfileChangeInvalidatesThePendingCacheUpdateToo()
    {
        var reply = new TaskCompletionSource<AdminRpcResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        var api = new AdminApiClient(() => null, _ => reply.Task);
        var page = Overview(api);
        var pending = page.RefreshControlSessionAsync();
        page.SelectedProfile = new ClientProfile("second", "Second", "host:7000", "tcp", "", ":25565", false);
        reply.SetResult(Reply("""{"authenticated":true,"is_admin":true}"""));
        await pending;

        Assert.Null(api.CurrentSession);
        Assert.False(page.IsSessionAuthenticated);
    }

    [Fact]
    public async Task ExplicitClearWhileLoadingProvidersDiscardsOptions()
    {
        var reply = new TaskCompletionSource<AdminRpcResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        var api = new AdminApiClient(() => null, request =>
            request.Method == "auth.session" ? Task.FromResult(Reply("{}")) : reply.Task);
        var page = Overview(api);
        var pending = page.RefreshControlSessionAsync();
        api.ClearSession();
        reply.SetResult(Reply("""{"github_enabled":true}"""));
        await pending;

        Assert.False(page.IsGithubAuthAvailable);
    }

    [Fact]
    public async Task SelectingAProfileKeepsTheLastCompletedSessionUntilAReplacementArrives()
    {
        var calls = 0;
        var api = new AdminApiClient(() => null, _ => Task.FromResult(Reply(
            ++calls == 1 ? """{"authenticated":true,"username":"first"}""" : """{"authenticated":true,"username":"last"}""")));
        var page = Overview(api);
        var initial = await api.GetSessionAsync();
        page.SelectedProfile = new ClientProfile("second", "Second", "host:7000", "tcp", "", ":25565", false);
        Assert.Same(initial, api.CurrentSession);
        await api.GetSessionAsync();
        Assert.Equal("last", api.CurrentSession?.Username);
    }

    [Fact]
    public async Task FailedLookupStillChecksProviderAvailabilityForTheActiveConnection()
    {
        var api = new AdminApiClient(() => null, request => request.Method == "auth.session"
            ? Task.FromException<AdminRpcResponse>(new IOException("still opening"))
            : Task.FromResult(Reply("""{"providers":["github"]}""")));
        var page = Overview(api);
        await page.RefreshControlSessionAsync();
        Assert.True(page.IsGithubAuthAvailable);
        Assert.Null(page.ProvidersError);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task StartingAConnectionChangeInvalidatesPendingSessionReadsEvenOnFailure(bool fail)
    {
        var read = new TaskCompletionSource<AdminRpcResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        var change = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var api = new AdminApiClient(() => null, _ => read.Task);
        var pending = api.GetSessionAsync();
        var previous = api.SessionContext;
        var changing = DesktopConnection.ChangeAsync(api, () => change.Task);

        Assert.NotEqual(previous, api.SessionContext);
        read.SetResult(Reply("""{"authenticated":true,"username":"previous"}"""));
        Assert.Equal("previous", (await pending).Username);
        Assert.Null(api.CurrentSession);

        if (fail)
        {
            change.SetException(new IOException("connection failed"));
            var error = await Assert.ThrowsAsync<IOException>(() => changing);
            Assert.Equal("connection failed", error.Message);
        }
        else
        {
            change.SetResult();
            Assert.Equal(api.SessionContext, await changing);
        }
    }

    [Fact]
    public async Task ADelayedConnectCannotAdoptTheSessionOfANewerCommand()
    {
        var api = new AdminApiClient(() => null, _ => throw new NotSupportedException());
        var first = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var initial = DesktopConnection.ChangeAsync(api, () => first.Task);
        var latest = await DesktopConnection.ChangeAsync(api, () => Task.CompletedTask);
        first.SetResult();
        Assert.NotEqual(latest, await initial);
        Assert.Equal(latest, api.SessionContext);
    }
}
