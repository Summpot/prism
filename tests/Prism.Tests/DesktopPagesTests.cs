using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class DesktopPagesTests
{
    private sealed class Page : ViewModelBase { }

    [Fact]
    public void AliasesReuseTheExistingPageWithoutRewritingTheRoute()
    {
        var pages = new DesktopPages(new Dictionary<string, ViewModelBase>
        {
            ["client.overview"] = new Page(),
            ["client.middleware"] = new Page(),
            ["settings"] = new Page(),
            ["admin.middleware"] = new Page()
        });
        var navigation = new NavigationService();
        Assert.Same(pages.Home, pages.Resolve(navigation.CurrentRoute));
        Assert.Same(pages.Home, pages.Resolve(null));
        Assert.Same(pages.Home, pages.Resolve("unknown"));
        Assert.Same(pages.Home, pages.Resolve("SETTINGS"));
        Assert.NotSame(pages.Home, pages.Resolve("settings"));
        Assert.Same(pages.Resolve("settings"), pages.Resolve("client.settings"));
        Assert.Same(pages.Resolve("client.middleware"), pages.Resolve("client.middlewares"));
        Assert.NotSame(pages.Resolve("admin.middleware"), pages.Resolve("client.middleware"));

        var visited = new List<string>();
        navigation.Navigated += visited.Add;
        navigation.NavigateTo("client.settings");
        navigation.NavigateTo("client.settings");
        navigation.NavigateTo("settings");
        Assert.Equal(["client.settings", "settings"], visited);
    }
}
