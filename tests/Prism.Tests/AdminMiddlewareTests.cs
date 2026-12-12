using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class AdminMiddlewareTests
{
    private bool _running = true;
    private readonly List<TaskCompletionSource<AdminRpcResponse>> _requests = [];
    private readonly AdminMiddlewareViewModel _page;

    public AdminMiddlewareTests()
    {
        var api = new AdminApiClient(() => null, request =>
        {
            Assert.Equal("middlewares.list", request.Method);
            return DelayReply();
        });
        _page = new(api, () => _running);
    }

    private Task<AdminRpcResponse> DelayReply()
    {
        var reply = new TaskCompletionSource<AdminRpcResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        _requests.Add(reply);
        return reply.Task;
    }

    private void Respond(int index) =>
        _requests[index].SetResult(new AdminRpcResponse(true, 200, """
            [{"name":"first"},{"name":"Second","schema":{"fields":[{"key":"limit","field_type":"number","default_value":42}]}}]
            """, new(), null, null));

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task LateRepliesCannotDuplicateRowsOrReplaceTheCurrentSelection(bool fail)
    {
        var older = _page.LoadDataAsync("first");
        var current = _page.LoadDataAsync("second");
        Respond(1);
        await current;
        var selection = _page.SelectedMiddleware;
        Assert.Equal("Second", selection?.Name);
        var field = Assert.Single(_page.ConfigFields);
        field.SetStringValue("58");
        if (fail) _requests[0].SetException(new IOException("late"));
        else Respond(0);
        await older;

        Assert.Equal(["first", "Second"], _page.Middlewares.Select(m => m.Name));
        Assert.Same(selection, _page.SelectedMiddleware);
        Assert.Same(field, Assert.Single(_page.ConfigFields));
        Assert.Equal("58", field.GetStringValue());
        Assert.Null(_page.StatusMessage);
        Assert.False(_page.IsLoading);
    }

    [Fact]
    public async Task SupersededSuccessCannotEndANewerLoadOrHideItsFailure()
    {
        var older = _page.LoadDataAsync();
        var current = _page.LoadDataAsync();
        Respond(0);
        await older;
        Assert.True(_page.IsLoading);
        Assert.Empty(_page.Middlewares);
        _requests[1].SetException(new IOException("current"));
        await current;
        Assert.Equal("current", _page.StatusMessage);
        Assert.False(_page.IsLoading);

        var retry = _page.LoadDataAsync("not-found");
        Respond(2);
        await retry;
        Assert.Equal("first", _page.SelectedMiddleware?.Name);
        Assert.Null(_page.StatusMessage);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task DisconnectDuringLoadKeepsTheEditorEmpty(bool refresh)
    {
        var pending = _page.LoadDataAsync("second");
        _running = false;
        if (refresh) await _page.LoadDataAsync();
        Respond(0);
        await pending;

        Assert.Equal(AdminReadyState.Disconnected, _page.ReadyState);
        Assert.False(_page.IsReady);
        Assert.False(_page.IsLoading);
        Assert.Empty(_page.Middlewares);
        Assert.Null(_page.SelectedMiddleware);
        Assert.Empty(_page.ConfigFields);
        Assert.Single(_requests);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task FinishingAPostWriteReloadDoesNotEndANewerLoad(bool reset)
    {
        var calls = new List<AdminRpcRequest>();
        var api = new AdminApiClient(() => null, request =>
        {
            calls.Add(request);
            if (request.Method != "middlewares.list")
                return Task.FromResult(new AdminRpcResponse(true, 200, "{}", new(), null, null));
            return DelayReply();
        });
        var page = new AdminMiddlewareViewModel(api, () => true)
        {
            SelectedMiddleware = new AdminMiddlewareItem { Name = "first" }
        };

        var write = reset ? page.ResetConfigAsync() : page.SaveConfigAsync();
        var current = page.LoadDataAsync("Second");
        Assert.Equal([reset ? "middlewares.config.reset" : "middlewares.config.put",
            "middlewares.list", "middlewares.list"], calls.Select(c => c.Method));
        Assert.Equal("first", calls[0].Params["name"]);
        if (reset)
            Assert.Single(calls[0].Params);
        else
            Assert.Equal("""{"enabled":"true"}""", calls[0].Params["config"]);

        Respond(0);
        await write;
        Assert.True(page.IsLoading);
        Respond(1);
        await current;
        Assert.False(page.IsLoading);
        Assert.Equal("Second", page.SelectedMiddleware?.Name);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task ANewConnectionRejectsThePreviousCatalogAndErrors(bool fail)
    {
        var api = new AdminApiClient(() => null, _ => DelayReply());
        var page = new AdminMiddlewareViewModel(api, () => true);
        var old = page.LoadDataAsync();
        api.ChangeSessionContext();
        if (fail) _requests[0].SetException(new IOException("old connection"));
        else Respond(0);
        await old;

        Assert.False(page.IsLoading);
        Assert.Empty(page.Middlewares);
        Assert.Null(page.SelectedMiddleware);
        Assert.Null(page.StatusMessage);
        var current = page.LoadDataAsync("second");
        Respond(1);
        await current;
        Assert.Equal("Second", page.SelectedMiddleware?.Name);
    }

    [Theory]
    [InlineData(false, false)]
    [InlineData(false, true)]
    [InlineData(true, false)]
    [InlineData(true, true)]
    public async Task FinishingAWriteCannotReloadAnotherConnection(bool reset, bool fail)
    {
        var calls = new List<string>();
        var api = new AdminApiClient(() => null, request =>
        {
            calls.Add(request.Method);
            return request.Method == "middlewares.list"
                ? Task.FromResult(new AdminRpcResponse(true, 200, """[{"name":"active"}]""", new(), null, null))
                : DelayReply();
        });
        var page = new AdminMiddlewareViewModel(api, () => true)
        {
            SelectedMiddleware = new AdminMiddlewareItem { Name = "old" }
        };
        var write = reset ? page.ResetConfigAsync() : page.SaveConfigAsync();
        api.ChangeSessionContext();
        await page.LoadDataAsync();
        var selected = page.SelectedMiddleware;
        Assert.Equal("active", selected?.Name);
        Assert.True(page.IsLoading);

        if (fail) _requests[0].SetException(new IOException("old connection"));
        else _requests[0].SetResult(new AdminRpcResponse(true, 200, "{}", new(), null, null));
        await write;

        Assert.Equal([reset ? "middlewares.config.reset" : "middlewares.config.put", "middlewares.list"], calls);
        Assert.Same(selected, page.SelectedMiddleware);
        Assert.Null(page.StatusMessage);
        Assert.False(page.IsLoading);
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task APreviousCatalogCannotSaveOrResetAnEquallyNamedMiddleware(bool reset)
    {
        var calls = new List<string>();
        var api = new AdminApiClient(() => null, request =>
        {
            calls.Add(request.Method);
            var body = request.Method == "middlewares.list" ? """[{"name":"same"}]""" : "{}";
            return Task.FromResult(new AdminRpcResponse(true, 200, body, new(), null, null));
        });
        var page = new AdminMiddlewareViewModel(api, () => true);
        await page.LoadDataAsync();
        api.ChangeSessionContext();
        await (reset ? page.ResetConfigAsync() : page.SaveConfigAsync());
        Assert.Equal(["middlewares.list"], calls);
        Assert.False(page.IsLoading);
        await page.LoadDataAsync();
        await (reset ? page.ResetConfigAsync() : page.SaveConfigAsync());
        Assert.Equal(["middlewares.list", "middlewares.list",
            reset ? "middlewares.config.reset" : "middlewares.config.put", "middlewares.list"], calls);
    }

    [Fact]
    public async Task AFailedChangeDoesNotEndAnotherChangeOrReloadTheList()
    {
        var api = new AdminApiClient(() => null, _ => DelayReply());
        var page = new AdminMiddlewareViewModel(api, () => true);
        await page.SaveConfigAsync();
        await page.ResetConfigAsync();
        Assert.Empty(_requests);

        page.SelectedMiddleware = new AdminMiddlewareItem { Name = "mod" };
        var saving = page.SaveConfigAsync();
        var resetting = page.ResetConfigAsync();
        _requests[0].SetException(new IOException("save"));
        await saving;
        Assert.True(page.IsLoading);
        Assert.Equal("save", page.StatusMessage);
        _requests[1].SetException(new IOException("reset"));
        await resetting;
        Assert.Equal("reset", page.StatusMessage);
        Assert.False(page.IsLoading);
        Assert.Equal(2, _requests.Count);
    }
}
