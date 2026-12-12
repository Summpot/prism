using Prism.Common;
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
        Assert.Equal("client_update_channel_" + id, selected.MessageKey);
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
