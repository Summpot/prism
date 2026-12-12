using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class OverviewSessionTests
{
    private static AdminRpcResponse Reply(string body) => new(true, 200, body, new(), null, null);

    private static ClientOverviewViewModel Overview(AdminApiClient api) => new(
        new NativeClientService(() => throw new NotSupportedException(),
            _ => throw new NotSupportedException(), () => throw new NotSupportedException()), api);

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
}
