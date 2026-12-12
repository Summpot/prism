using Avalonia.Styling;
using Prism.Common;
using Prism.I18n;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class DesktopOptionsTests
{
    [Fact]
    public void BothSelectorsExposeTheSameCatalogsInDesktopOrderWithIndependentRows()
    {
        var main = MainWindowViewModel.AvailableLocales;
        var settings = SettingsViewModel.AvailableLanguages;
        Assert.Equal(["zh-CN", "en"], main.Select(row => row.Key));
        Assert.Equal(["简体中文", "English"], main.Select(row => row.Value));
        Assert.Equal(Messages.SupportedLocales.Order(), main.Select(row => row.Key).Order());
        Assert.Equal(main.Select(row => (row.Key, row.Value)), settings.Select(row => (row.Key, row.Value)));
        foreach (var (left, right) in main.Zip(settings)) Assert.NotSame(left, right);
    }

    [Fact]
    public void ThemeNamesKeepTheStoredSpellingAndUnknownValuesUseTheSystemSetting()
    {
        Assert.Equal(["Default", "Light", "Dark"], SettingsViewModel.AvailableThemes);
        Assert.Same(ThemeVariant.Default, DesktopTheme.Resolve("Default"));
        Assert.Same(ThemeVariant.Light, DesktopTheme.Resolve("Light"));
        Assert.Same(ThemeVariant.Dark, DesktopTheme.Resolve("Dark"));
        Assert.Same(ThemeVariant.Default, DesktopTheme.Resolve("dark"));
        Assert.Same(ThemeVariant.Default, DesktopTheme.Resolve("future"));
    }
}
