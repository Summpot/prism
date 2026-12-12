using Prism.Services;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public sealed class DesktopPreferencesTests : IDisposable
{
    private readonly DirectoryInfo _folder = Directory.CreateTempSubdirectory("prism-ui-");

    public void Dispose() => _folder.Delete(recursive: true);

    [Fact]
    public void MissingFileUsesDefaultsAndSingleFieldUpdatesKeepTheFileLayout()
    {
        var path = Path.Combine(_folder.FullName, "prism", "desktop_ui.json");
        var settings = new DesktopPreferences(path);
        Assert.Equal(("Default", "zh-CN"), settings.Read());
        Assert.False(File.Exists(path));

        settings.SetLocale("en");
        Assert.Equal(("Default", "en"), settings.Read());
        settings.SetTheme("Dark");
        var bytes = System.Text.Encoding.UTF8.GetBytes("{\n  \"theme\": \"Dark\",\n  \"locale\": \"en\"\n}");
        Assert.Equal(bytes, File.ReadAllBytes(path));
        Assert.Equal(("Dark", "en"), new DesktopPreferences(path).Read());
    }

    [Theory]
    [InlineData("bad", "Default", "zh-CN")]
    [InlineData("\"locale\" : \"en\",", "Default", "en")]
    [InlineData("{\"Theme\":\"Dark\",\"locale\":\"\"}", "Default", "zh-CN")]
    [InlineData("{\"theme\":\"custom\",\"theme\":\"Light\",\"locale\":\"unlisted\"}", "custom", "unlisted")]
    public void ExistingFieldsRemainIndependentEvenInPartialFiles(string text, string theme, string locale)
    {
        var path = Path.Combine(_folder.FullName, "desktop_ui.json");
        var settings = new DesktopPreferences(path);
        File.WriteAllText(path, text);
        Assert.Equal((theme, locale), settings.Read());
        File.WriteAllText(path, """{"theme":"Light","locale":"en"}""");
        settings.SetLocale("other");
        Assert.Equal(("Light", "other"), settings.Read());
    }

    [Fact]
    public async Task ConcurrentUpdatesPreserveBothFields()
    {
        var settings = new DesktopPreferences(Path.Combine(_folder.FullName, "desktop_ui.json"));
        var start = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        async Task Update(Action assign)
        {
            await start.Task.ConfigureAwait(false);
            assign();
        }

        var theme = Update(() => settings.SetTheme("Light"));
        var locale = Update(() => settings.SetLocale("en"));
        start.SetResult();
        await Task.WhenAll(theme, locale);
        Assert.Equal(("Light", "en"), settings.Read());
    }
}
