using CommunityToolkit.Mvvm.ComponentModel;
using Prism.Native;
using Prism.Services;

namespace Prism.ViewModels;

public partial class EditableProfile : ObservableObject
{
    public string Id { get; set; } = "";

    [ObservableProperty]
    private string _name = "New Profile";

    [ObservableProperty]
    private string _serverAddr = "relay.example.com:443";

    [ObservableProperty]
    private string _transport = "auto";

    [ObservableProperty]
    private string _listenAddr = ProfileDefaults.ListenAddress;

    [ObservableProperty]
    private bool _fakeLanBroadcast = true;

    [ObservableProperty]
    private bool _autoConnect = false;

    [ObservableProperty]
    private string _authToken = "";

    [ObservableProperty]
    private bool _isActive;

    internal static EditableProfile FromNative(ClientProfile profile, string? activeId, bool autoConnect) =>
        new()
        {
            Id = profile.Id,
            Name = profile.Name,
            ServerAddr = profile.ServerAddr,
            Transport = profile.Transport,
            AuthToken = profile.AuthToken,
            ListenAddr = profile.ListenAddr,
            FakeLanBroadcast = profile.FakeLanBroadcast,
            AutoConnect = autoConnect,
            IsActive = profile.Id == activeId
        };

    private static string NewId() => $"profile-{DateTimeOffset.UtcNow.ToUnixTimeMilliseconds()}";

    // The New command historically shows a host without the example port.
    internal static EditableProfile Create() => new() { Id = NewId(), ServerAddr = "relay.example.com" };

    internal static EditableProfile Import(ParsedPrismLink link) => new()
    {
        Id = NewId(),
        Name = string.IsNullOrWhiteSpace(link.Name) ? link.ServerAddr : link.Name,
        ServerAddr = link.ServerAddr,
        Transport = link.Transport,
        AuthToken = link.AuthToken ?? "",
        ListenAddr = link.ListenAddr,
        FakeLanBroadcast = link.FakeLanBroadcast
    };

    internal string ShareLink() =>
        PrismLinkService.Encode(Name, ServerAddr, Transport, ListenAddr, FakeLanBroadcast);

    internal ClientProfile ToNative() =>
        new(Id: Id, Name: Name, ServerAddr: ServerAddr, Transport: Transport,
            AuthToken: AuthToken ?? "", ListenAddr: ListenAddr, FakeLanBroadcast: FakeLanBroadcast);

    public EditableProfile Clone()
    {
        var copy = new EditableProfile();
        copy.CopyFrom(this);
        return copy;
    }

    public void CopyFrom(EditableProfile other)
    {
        Id = other.Id;
        ApplyDraft(other);
        IsActive = other.IsActive;
    }

    // The selected row owns its identity and activation, even if the user
    // switched the active profile while this draft was open.
    internal void ApplyDraft(EditableProfile other)
    {
        ApplyProfileFields(other);
        AutoConnect = other.AutoConnect;
    }

    // These fields belong to the profile list. AutoConnect is stored with app settings.
    internal void ApplyProfileFields(EditableProfile other)
    {
        Name = other.Name;
        ServerAddr = other.ServerAddr;
        Transport = other.Transport;
        ListenAddr = other.ListenAddr;
        FakeLanBroadcast = other.FakeLanBroadcast;
        AuthToken = other.AuthToken;
    }
}
