using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class ClientConfigChangesTests
{
    [Fact]
    public void EmptyDoesNotWriteAnySetting()
    {
        foreach (var field in typeof(ClientConfigPatch).GetProperties())
            Assert.Null(field.GetValue(ClientConfigChanges.Empty));
    }

    [Fact]
    public void SelectingAProfileKeepsGlobalPreferencesUnlessExplicitlySet()
    {
        var profile = new ClientProfile("p1", "Profile", "host:7000", "tcp", "test", ":1234", false);
        var selected = ClientConfigChanges.SelectProfile(profile);
        Assert.Equal("p1", selected.ActiveProfileId);
        Assert.Equal(ClientConfigChanges.Empty with
        {
            ProfileName = "Profile",
            ServerAddr = "host:7000",
            Transport = "tcp",
            AuthToken = "test",
            ListenAddr = ":1234",
            FakeLanBroadcast = false
        }, selected.ActiveConfig);
        Assert.Equal(selected.ActiveConfig! with { AutoConnect = false },
            ClientConfigChanges.SelectProfile(profile, false).ActiveConfig);
    }

    [Fact]
    public void EditingADraftLeavesTheStoredProfileAloneUntilCommit()
    {
        var original = new EditableProfile
        {
            Id = "first", Name = "Profile", Transport = "wt", ServerAddr = "host",
            ListenAddr = ":4000", FakeLanBroadcast = false, AuthToken = "test",
            AutoConnect = true, IsActive = true
        };
        var copy = original.Clone();
        Assert.Equal(original.ToNative(), copy.ToNative());
        Assert.True(copy.AutoConnect && copy.IsActive);
        copy.ServerAddr = "changed";
        Assert.Equal("host", original.ServerAddr);
        original.CopyFrom(copy);
        Assert.Equal("changed", original.ToNative().ServerAddr);
    }
}
