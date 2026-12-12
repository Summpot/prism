using Prism.I18n;
using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class AdminReloadTests
{
    private sealed class Runtime(AdminApiClient api) : AdminRuntimeViewModel(api)
    {
        protected override bool IsConnected => true;
    }

    private readonly List<string> _calls = [];
    private readonly TaskCompletionSource<AdminRpcResponse> _reply = new(TaskCreationOptions.RunContinuationsAsynchronously);
    private readonly AdminApiClient _api;

    public AdminReloadTests()
    {
        _api = new AdminApiClient(() => null, request =>
        {
            _calls.Add(request.Method);
            return request.Method switch
            {
                "reload" => _reply.Task,
                "config_path" => Task.FromResult(Response("""{"path":"current"}""")),
                "health" => Task.FromResult(Response("""{"ok":true}""")),
                _ => throw new InvalidOperationException(request.Method)
            };
        });
    }

    private static AdminOverviewViewModel Overview(AdminApiClient api) => new(api,
        new NativeClientService(() => throw new NotSupportedException(),
            _ => throw new NotSupportedException(), () => throw new NotSupportedException()));

    [Fact]
    public async Task ThePublicRpcStillReturnsTheOriginalReply()
    {
        var pending = _api.TriggerReloadAsync();
        _api.ChangeSessionContext();
        Reply(false);
        Assert.Equal(42, (await pending).Seq);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task APreviousCompletionCannotClearANewerReload(bool fail)
    {
        var api = new AdminApiClient(() => null, request =>
        {
            _calls.Add(request.Method);
            return _calls.Count == 1 ? _reply.Task : Task.FromResult(Response("""{"seq":43}"""));
        });
        var page = Overview(api);
        var old = page.ReloadServerAsync();
        api.ChangeSessionContext();
        await page.ReloadServerAsync();
        Reply(fail);
        await old;
        Assert.Equal(["reload", "reload"], _calls);
        Assert.Equal(Messages.ReloadOk(43), page.ReloadMessage);
    }

    private static AdminRpcResponse Response(string body) => new(true, 200, body, new(), null, null);

    private void Reply(bool fail)
    {
        if (fail) _reply.SetException(new IOException("failed reload"));
        else _reply.SetResult(Response("""{"seq":42}"""));
    }

    [Theory]
    [InlineData(false, false)]
    [InlineData(false, true)]
    [InlineData(true, false)]
    [InlineData(true, true)]
    public async Task RuntimeFollowsUpOnlyOnTheServerThatAcceptedReload(bool switchServer, bool fail)
    {
        var page = new Runtime(_api);
        var pending = page.TriggerReloadAsync();
        if (switchServer) _api.ChangeSessionContext();
        Reply(fail);
        await pending;

        if (!switchServer && !fail)
        {
            Assert.Equal(["reload", "health", "config_path"], _calls);
            Assert.Equal("current", page.ConfigPath);
            Assert.True(page.IsHealthy);
            Assert.Equal(Messages.AdminReloadSent(42), page.ReloadResult);
        }
        else
        {
            Assert.Equal(["reload"], _calls);
            Assert.Empty(page.ConfigPath);
            Assert.Equal(switchServer ? null : Messages.AdminReloadFailed("failed reload"), page.ReloadResult);
        }
    }

    [Theory]
    [InlineData(false, false)]
    [InlineData(false, true)]
    [InlineData(true, false)]
    [InlineData(true, true)]
    public async Task OverviewReleasesTheLoadingMessageAndReportsOnlyItsOwnReply(bool switchServer, bool fail)
    {
        var page = Overview(_api);
        var pending = page.ReloadServerAsync();
        Assert.Equal(Messages.CommonLoading(), page.ReloadMessage);
        if (switchServer) _api.ChangeSessionContext();
        Reply(fail);
        await pending;

        Assert.Equal(["reload"], _calls);
        Assert.Equal(switchServer ? null : fail ? "failed reload" : Messages.ReloadOk(42), page.ReloadMessage);
    }
}
