using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

public class ProfileEditingTests
{
    private sealed class Store : IProfileStore
    {
        public List<ClientProfile> Profiles { get; private set; } =
        [
            new("a", "First", "one.test", "wt", "first-test", ":1111", false),
            new("b", "Second", "two.test", "tcp", "second-test", ":2222", true)
        ];
        public List<SaveConfigRequest> Changes { get; } = [];
        public int ListWrites { get; private set; }

        public (List<ClientProfile> Profiles, string? ActiveId, bool AutoConnect) LoadProfiles()
            => (Profiles, "b", true);

        public void SaveProfiles(List<ClientProfile> profiles)
        {
            ListWrites++;
            Profiles = profiles;
        }

        public void SaveConfig(SaveConfigRequest request) => Changes.Add(request);
    }

    [Fact]
    public void ReloadKeepsSelectionAndReadsGlobalAutoConnect()
    {
        var store = new Store();
        var page = new ClientProfilesViewModel(store);
        Assert.Equal("b", page.SelectedProfile?.Id);
        Assert.All(page.Profiles, p => Assert.True(p.AutoConnect));
        Assert.Equal(store.Profiles, page.Profiles.Select(p => p.ToNative()));
        page.SelectedProfile = page.Profiles[0];
        page.OnNavigatedTo();
        Assert.Equal("a", page.SelectedProfile?.Id);
        Assert.Equal("wt", page.DraftProfile?.Transport);
        Assert.False(page.IsDirty);
        Assert.Empty(store.Changes);
    }

    [Fact]
    public void OnlyActiveProfileWritesGlobalPreferences()
    {
        var store = new Store();
        var page = new ClientProfilesViewModel(store);
        page.DraftProfile!.AutoConnect = false;
        page.DraftProfile.Name = "Changed";
        Assert.True(page.IsDirty);
        Assert.Equal("Second", store.Profiles[1].Name);
        page.SaveSelectedProfile();
        Assert.Equal("Changed", store.Profiles[1].Name);
        Assert.Equal(ClientConfigChanges.SelectProfile(store.Profiles[1], false), Assert.Single(store.Changes));
        Assert.False(page.IsDirty);

        page.SelectedProfile = page.Profiles[0];
        page.DraftProfile!.Name = "New first";
        page.SaveSelectedProfile();
        Assert.Equal("New first", store.Profiles[0].Name);
        Assert.Equal("first-test", store.Profiles[0].AuthToken);
        Assert.Equal(2, store.ListWrites);
        Assert.Equal(2, store.Changes.Count);
        Assert.Equal(new SaveConfigRequest(null, ClientConfigChanges.Empty), store.Changes[1]);
    }
}
