using Prism.Common;
using Prism.I18n;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class UpdateChannelTests
{
    [Theory]
    [InlineData(null, "release")]
    [InlineData("preview", "release")]
    [InlineData(" dev ", "release")]
    [InlineData("DEV", "dev")]
    [InlineData("release", "release")]
    public void StoredValueSelectsOneOptionAndItsLabel(string? stored, string id)
    {
        var selected = UpdateChannelOption.Resolve(stored);
        Assert.Equal(id, selected.Id);
        var key = "client_update_channel_" + id;
        var expected = Messages.GetString(key);
        Assert.NotEqual(key, expected);
        Assert.Equal(expected, selected.Label());
        Assert.Contains(selected.Id, SettingsViewModel.AvailableUpdateChannels);
    }

    [Fact]
    public void MenuValuesHaveUniqueRoundTripsAndDefaultToRelease()
    {
        Assert.Equal(["release", "dev"], SettingsViewModel.AvailableUpdateChannels);
        Assert.Equal("release", UpdateChannelOption.Default.Id);
        foreach (var option in UpdateChannelOption.All)
            Assert.Same(option, UpdateChannelOption.Resolve(option.Id));
    }
}
