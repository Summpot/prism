using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class SettingsChangesTests
{
    [Fact]
    public void ReloadUsesEffectiveStartupStateWithoutSaving()
    {
        var store = new RecordingConfigStore();
        var startup = new List<(bool, bool)>();
        var settings = new SettingsViewModel(store, (enabled, silent) => startup.Add((enabled, silent)));
        settings.LoadPreferences(systemAutostart: true);
        Assert.True(settings.Autostart && settings.SilentAutostart);
        Assert.True(settings.AutoConnect && settings.FakeLanBroadcast);
        Assert.False(settings.AutoCheckUpdate);
        Assert.Equal("dev", settings.UpdateChannel);
        Assert.Equal("device-test", settings.DeviceId);
        settings.LoadPreferences(systemAutostart: false);
        Assert.False(settings.Autostart);
        Assert.Empty(store.Changes);
        Assert.Empty(startup);
    }

    [Fact]
    public void ChangingChannelDoesNotWriteBackStaleProfileAndAccountFields()
    {
        var store = new RecordingConfigStore();
        var settings = new SettingsViewModel(store, (_, _) => { });
        settings.LoadPreferences(systemAutostart: true);
        store.State = store.State with { FakeLanBroadcast = false, AutoConnect = false };
        settings.UpdateChannel = "release";

        var change = Assert.Single(store.Changes);
        Assert.Equal(ClientConfigChanges.Empty with { UpdateChannel = "release" }, change.ActiveConfig);
        Assert.Null(change.ActiveProfileId);
        Assert.Equal(1, store.Reads);
    }

    [Fact]
    public void IndividualTogglesHaveIndependentPatches()
    {
        var store = new RecordingConfigStore();
        var settings = new SettingsViewModel(store, (_, _) => { });
        settings.LoadPreferences(systemAutostart: false);
        settings.AutoConnect = false;
        settings.FakeLanBroadcast = false;
        settings.AutoCheckUpdate = true;
        Assert.Equal(
            new SaveConfigRequest[]
            {
                new(null, ClientConfigChanges.Empty with { AutoConnect = false }),
                new(null, ClientConfigChanges.Empty with { FakeLanBroadcast = false }),
                new(null, ClientConfigChanges.Empty with { AutoCheckUpdate = true })
            }, store.Changes);
        Assert.Equal(1, store.Reads);
    }

    [Fact]
    public void StartupCommandAndPersistedPairStayInStep()
    {
        var store = new RecordingConfigStore();
        var startup = new List<(bool, bool)>();
        var settings = new SettingsViewModel(store, (enabled, silent) => startup.Add((enabled, silent)));
        settings.LoadPreferences(systemAutostart: false);
        settings.Autostart = true;
        settings.SilentAutostart = false;
        settings.Autostart = false;
        settings.SilentAutostart = true;
        Assert.Equal(new[] { (true, true), (true, false), (false, false) }, startup);
        Assert.Equal(new[] { (true, true), (true, false), (false, false), (false, true) }
            .Select(pair => new SaveConfigRequest(null, ClientConfigChanges.Empty with
            {
                Autostart = pair.Item1, SilentAutostart = pair.Item2
            })), store.Changes);
    }
}
