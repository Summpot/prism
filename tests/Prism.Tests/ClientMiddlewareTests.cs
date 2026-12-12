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

    public List<MiddlewareItem> ListMiddlewares()
    {
        ReadsAndWrites.Add("list");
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
