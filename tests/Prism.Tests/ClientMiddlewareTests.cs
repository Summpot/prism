using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

internal sealed class LocalMiddlewareStore : IMiddlewareStore
{
    internal List<MiddlewareItem> Catalog { get; set; } = [
        new("first", null, new()),
        new("Second", new MiddlewareConfigSchema([new("limit", "Limit", "u16", "3", "")]), new())
    ];
    internal List<string> ReadsAndWrites { get; } = [];
    internal Dictionary<string, string>? LastConfig { get; private set; }
    internal bool FailWrite { get; set; }
    internal bool FailRead { get; set; }

    public List<MiddlewareItem> ListMiddlewares()
    {
        ReadsAndWrites.Add("list");
        if (FailRead) throw new IOException("failed to list");
        return Catalog.ToList();
    }

    public MiddlewareItem UpdateMiddlewareConfig(string name, Dictionary<string, string> config)
    {
        ReadsAndWrites.Add("save " + name);
        if (FailWrite) throw new IOException("failed to save");
        LastConfig = config;
        return Catalog.Single(item => item.Name == name);
    }

    public MiddlewareItem ResetMiddlewareConfig(string name)
    {
        ReadsAndWrites.Add("reset " + name);
        return Catalog.Single(item => item.Name == name);
    }
}

[Trait("Category", "Contract")]
public class ClientMiddlewareTests
{
    private sealed class Page(LocalMiddlewareStore store, Task<bool> answer) : ClientMiddlewareViewModel(store)
    {
        private protected override Task<bool> ConfirmResetAsync() => answer;
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task ApprovalCannotResetAnotherSelection(bool clear)
    {
        var store = new LocalMiddlewareStore();
        var answer = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        var page = new Page(store, answer.Task);
        var pending = page.ResetConfigAsync();
        page.SelectedMiddleware = clear ? null : store.Catalog[1];
        answer.SetResult(true);
        await pending;
        Assert.Equal(["list"], store.ReadsAndWrites);
        Assert.Null(page.StatusMessage);
        Assert.Equal(clear ? null : "Second", page.SelectedMiddleware?.Name);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task ResetReloadsTheConfirmedSelectionOnlyAfterApproval(bool confirm)
    {
        var store = new LocalMiddlewareStore();
        var page = new Page(store, Task.FromResult(confirm)) { SelectedMiddleware = store.Catalog[1] };
        await page.ResetConfigAsync();
        Assert.Equal(confirm ? new[] { "list", "reset Second", "list" } : new[] { "list" }, store.ReadsAndWrites);
        Assert.Equal("Second", page.SelectedMiddleware?.Name);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task FailedReadAfterAWriteKeepsTheCurrentFormAndReportsTheReadError(bool reset)
    {
        var store = new LocalMiddlewareStore();
        var page = new Page(store, Task.FromResult(true)) { SelectedMiddleware = store.Catalog[1] };
        var field = Assert.Single(page.ConfigFields);
        store.FailRead = true;
        if (reset) await page.ResetConfigAsync();
        else page.SaveConfig();
        Assert.Equal(["list", reset ? "reset Second" : "save Second", "list"], store.ReadsAndWrites);
        Assert.Equal("failed to list", page.StatusMessage);
        Assert.Equal(2, page.Middlewares.Count);
        Assert.Same(field, Assert.Single(page.ConfigFields));
    }

    [Theory]
    [InlineData(null, "first")]
    [InlineData(" ", "first")]
    [InlineData("unlisted", "first")]
    [InlineData("second", "Second")]
    [InlineData(" second ", "first")]
    public void ReloadKeepsACaseInsensitiveMatchOrFallsBackToTheFirstRow(string? requested, string expected)
    {
        var store = new LocalMiddlewareStore();
        var page = new ClientMiddlewareViewModel(store);
        page.LoadData(requested);
        Assert.Equal(expected, page.SelectedMiddleware?.Name);
        page.OnNavigatedTo();
        Assert.Equal(expected, page.SelectedMiddleware?.Name);
        store.Catalog.Clear();
        page.OnNavigatedTo();
        Assert.Null(page.SelectedMiddleware);
        Assert.Empty(page.ConfigFields);
        page.SaveConfig();
        Assert.Equal(["list", "list", "list", "list"], store.ReadsAndWrites);
    }

    [Fact]
    public void FailedSaveKeepsTheDraftAndSuccessfulRetryReloadsTheSameName()
    {
        var store = new LocalMiddlewareStore { FailWrite = true };
        var page = new ClientMiddlewareViewModel(store);
        page.LoadData("second");
        var field = Assert.Single(page.ConfigFields);
        field.SetStringValue("17");
        page.IsMiddlewareEnabled = false;
        page.SaveConfig();
        Assert.Equal("failed to save", page.StatusMessage);
        Assert.Same(field, Assert.Single(page.ConfigFields));
        Assert.Equal("17", field.GetStringValue());
        store.FailWrite = false;
        page.SaveConfig();
        Assert.Equal(["list", "list", "save Second", "save Second", "list"], store.ReadsAndWrites);
        Assert.Equal("Second", page.SelectedMiddleware?.Name);
        Assert.Equal(new Dictionary<string, string> { ["limit"] = "17", ["enabled"] = "false" }, store.LastConfig);
    }
}
