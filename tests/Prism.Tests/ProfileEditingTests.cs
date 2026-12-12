using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

public class ProfileEditingTests
{
    private static AdminApiClient NoRpc => new(() => null, _ => throw new NotSupportedException());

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
            if (FailList) throw new IOException("list failed");
            ListWrites++;
            Profiles = profiles;
        }

        public bool FailList { get; set; }
        public bool FailSettings { get; set; }

        public void SaveConfig(SaveConfigRequest request)
        {
            if (FailSettings) throw new IOException("settings failed");
            Changes.Add(request);
        }
    }

    [Fact]
    public void ReloadKeepsSelectionAndReadsGlobalAutoConnect()
    {
        var store = new Store();
        var page = new ClientProfilesViewModel(store, NoRpc);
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
        var page = new ClientProfilesViewModel(store, NoRpc);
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

    [Fact]
    public void ActivatingAnEditedProfileSurvivesTheNextSave()
    {
        var store = new Store();
        var page = new ClientProfilesViewModel(store, NoRpc);
        page.SelectedProfile = page.Profiles[0];
        page.DraftProfile!.Name = "First edited";
        page.DraftProfile.AutoConnect = false;
        page.SetActiveProfile();
        Assert.True(page.SelectedProfile.IsActive);
        Assert.False(page.Profiles[1].IsActive);
        Assert.Equal("First", Assert.Single(store.Changes).ActiveConfig!.ProfileName);

        page.SaveSelectedProfile();
        Assert.True(page.SelectedProfile.IsActive);
        Assert.Equal("a", page.SelectedProfile.Id);
        Assert.Equal("First edited", store.Profiles[0].Name);
        Assert.Equal(ClientConfigChanges.SelectProfile(store.Profiles[0], false), store.Changes[1]);
    }

    [Fact]
    public void APreviousDraftCannotDirtyANewSelection()
    {
        var page = new ClientProfilesViewModel(new Store(), NoRpc);
        var stale = page.DraftProfile!;
        page.SelectedProfile = page.Profiles[0];
        stale.Name = "Old selection";
        Assert.False(page.IsDirty);
        Assert.Equal("First", page.DraftProfile!.Name);
        page.DraftProfile.Name = "Current selection";
        Assert.True(page.IsDirty);
    }

    [Fact]
    public void RevertRestoresTheTitleAndStopsListeningToDiscardedEdits()
    {
        var page = new ClientProfilesViewModel(new Store(), NoRpc);
        var original = page.EditProfileTitle;
        var discarded = page.DraftProfile!;
        discarded.Name = "Temporary";
        page.RevertDraft();
        Assert.Equal(original, page.EditProfileTitle);
        Assert.Equal("Second", page.DraftProfile!.Name);
        discarded.ServerAddr = "stale.test";
        Assert.False(page.IsDirty);
        page.DraftProfile.FakeLanBroadcast = false;
        Assert.True(page.IsDirty);
    }

    [Fact]
    public void NewAndImportedRowsKeepTheirDistinctDefaults()
    {
        var store = new Store();
        var page = new ClientProfilesViewModel(store, NoRpc);
        Assert.Equal(["auto", "webtransport", "tcp", "kcp", "quic", "websocket"], page.AvailableTransports);
        Assert.Equal("relay.example.com:443", new EditableProfile().ServerAddr);
        page.NewProfile();
        var row = page.SelectedProfile!;
        Assert.StartsWith("profile-", row.Id);
        Assert.Equal("New Profile", row.Name);
        Assert.Equal("relay.example.com", row.ServerAddr);
        Assert.Equal("auto", row.Transport);
        Assert.Equal("127.0.0.1:25565", row.ListenAddr);
        Assert.True(row.FakeLanBroadcast);
        Assert.False(row.AutoConnect);
        Assert.False(row.IsActive);
        Assert.Equal(0, store.ListWrites);

        // Import on a separate page so the timestamp-based IDs cannot collide.
        var imported = new ClientProfilesViewModel(store, NoRpc)
        {
            ImportInputText = "wss://sample.test:443?name=&token=import-test&listen=:9000&fake_lan=0"
        };
        imported.ImportLink();
        var profile = imported.SelectedProfile!;
        Assert.Equal("sample.test:443", profile.Name);
        Assert.Equal("websocket", profile.Transport);
        Assert.Equal("import-test", profile.AuthToken);
        Assert.Equal(":9000", profile.ListenAddr);
        Assert.False(profile.FakeLanBroadcast);
        Assert.Equal(profile.ToNative(), store.Profiles[^1]);
        Assert.DoesNotContain("import-test", profile.ShareLink());
        Assert.Equal("sample.test:443", PrismLinkService.Parse(profile.ShareLink())?.ServerAddr);
        Assert.False(imported.IsDirty);
        Assert.Equal("", imported.ImportInputText);
    }

    [Theory]
    [InlineData(false, false)]
    [InlineData(true, false)]
    [InlineData(false, true)]
    public async Task SavingAnActiveSelectionInvalidatesPreviousSessionReads(bool edit, bool fail)
    {
        var reply = new TaskCompletionSource<AdminRpcResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        var api = new AdminApiClient(() => null, _ => reply.Task);
        var store = new Store { FailSettings = fail };
        var page = new ClientProfilesViewModel(store, api);
        var read = api.GetSessionAsync();

        if (edit)
        {
            page.DraftProfile!.ServerAddr = "edited.test";
            page.SaveSelectedProfile();
        }
        else
        {
            page.SelectedProfile = page.Profiles[0];
            page.SetActiveProfile();
        }

        reply.SetResult(new AdminRpcResponse(true, 200, """{"username":"earlier"}""", new(), null, null));
        var old = await read;
        Assert.Equal("earlier", old.Username);
        Assert.Equal(edit || fail ? "b" : "a", Assert.Single(page.Profiles, p => p.IsActive).Id);
        if (fail)
        {
            Assert.Same(old, api.CurrentSession);
            Assert.Equal("settings failed", page.StatusMessage);
        }
        else Assert.Null(api.CurrentSession);
    }

    [Fact]
    public void SavingAnInactiveEditDoesNotInvalidateTheCurrentSession()
    {
        var api = NoRpc;
        var page = new ClientProfilesViewModel(new Store(), api);
        var original = api.SessionContext;
        page.SelectedProfile = page.Profiles[0];
        page.DraftProfile!.ServerAddr = "edit.test";
        page.SaveSelectedProfile();
        Assert.Equal(original, api.SessionContext);
    }

    [Theory]
    [InlineData(false, false)]
    [InlineData(false, true)]
    [InlineData(true, false)]
    [InlineData(true, true)]
    public void AFailedSaveRetainsTheDraftAndAllowsRetry(bool active, bool failSettings)
    {
        var store = new Store { FailSettings = failSettings, FailList = !failSettings };
        var page = new ClientProfilesViewModel(store, NoRpc);
        var index = active ? 1 : 0;
        page.SelectedProfile = page.Profiles[index];
        var original = page.SelectedProfile.Name;
        var draft = page.DraftProfile!;
        draft.Name = "Pending change";
        draft.Id = "stale";
        draft.AutoConnect = false;
        page.SaveSelectedProfile();

        Assert.Equal(failSettings ? "settings failed" : "list failed", page.StatusMessage);
        Assert.True(page.IsDirty);
        Assert.Same(draft, page.DraftProfile);
        Assert.Equal("Pending change", draft.Name);
        Assert.Equal(failSettings ? draft.Name : original, store.Profiles[index].Name);
        Assert.Equal(store.Profiles[index].Name, page.Profiles[index].Name);
        Assert.Equal(active, page.Profiles[index].IsActive);
        Assert.True(page.Profiles[index].AutoConnect);
        Assert.False(draft.AutoConnect);
        Assert.Empty(store.Changes);

        store.FailSettings = store.FailList = false;
        page.SaveSelectedProfile();
        Assert.False(page.IsDirty);
        Assert.Equal(active ? "b" : "a", store.Profiles[index].Id);
        Assert.Equal("Pending change", store.Profiles[index].Name);
        Assert.Equal(active ? "b" : null, Assert.Single(store.Changes).ActiveProfileId);
    }

    [Fact]
    public void AnImportCannotReportSuccessAfterAFailedListWrite()
    {
        var store = new Store { FailList = true };
        var page = new ClientProfilesViewModel(store, NoRpc) { ImportInputText = "tcp://new.test:9000" };
        page.ImportLink();
        Assert.Equal("list failed", page.StatusMessage);
        Assert.True(page.IsDirty);
        Assert.Equal(2, store.Profiles.Count);
        store.FailList = false;
        page.SaveSelectedProfile();
        Assert.Equal("new.test:9000", store.Profiles[^1].ServerAddr);
        Assert.False(page.IsDirty);
    }
}
