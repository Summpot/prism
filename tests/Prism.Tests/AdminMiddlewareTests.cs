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
            var reply = new TaskCompletionSource<AdminRpcResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
            _requests.Add(reply);
            return reply.Task;
        });
        _page = new(api, () => _running);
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
}
