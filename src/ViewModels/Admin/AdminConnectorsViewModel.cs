using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using Prism.Services;

namespace Prism.ViewModels;

public class ConnectorGroupItem : ObservableObject
{
    public string ClientId { get; set; } = "";
    public string RemoteAddr { get; set; } = "";
    public bool Primary { get; set; }
    public List<AdminRegisteredService> Services { get; set; } = new();
    public int ServiceCount => Services.Count;
}

public partial class AdminConnectorsViewModel : AdminRefreshViewModel
{
    private readonly List<ConnectorGroupItem> _allConnectors = new();
    public ObservableCollection<ConnectorGroupItem> Connectors { get; } = new();
    public ObservableCollection<ServiceRowItem> Unattached { get; } = new();

    [ObservableProperty] private string _searchQuery = "";

    internal AdminConnectorsViewModel(AdminApiClient api) : base(api) { }

    public AdminConnectorsViewModel() : this(AdminApiClient.Instance)
    {
        _ = RefreshAsync();
    }

    protected override TimeSpan RefreshInterval => TimeSpan.FromSeconds(4);

    partial void OnSearchQueryChanged(string value) => ApplyFilter();

    private void ApplyFilter()
    {
        Connectors.Clear();
        // Historically this page lowercases both sides. OrdinalIgnoreCase
        // would also equate the two lowercase forms of Greek sigma.
        var query = SearchQuery?.Trim().ToLowerInvariant() ?? "";
        bool Matches(string? text) => text?.ToLowerInvariant().Contains(query) == true;
        foreach (var row in _allConnectors)
        {
            if (query.Length == 0 || Matches(row.ClientId) || Matches(row.RemoteAddr) ||
                row.Services.Any(service => Matches(service?.Name)))
                Connectors.Add(row);
        }
    }

    protected override Task ClearWhenNotReadyAsync()
    {
        Connectors.Clear();
        _allConnectors.Clear();
        Unattached.Clear();
        return Task.CompletedTask;
    }

    protected override async Task RefreshCoreAsync()
    {
        var refresh = CurrentRefresh;
        var snapshots = await Management.GetTunnelServicesAsync();
        if (!CanPublish(refresh)) return;

        var groups = new Dictionary<string, ConnectorGroupItem>();
        var unattached = new List<ServiceRowItem>();
        foreach (var s in snapshots)
        {
            if (string.IsNullOrWhiteSpace(s.ClientId))
            {
                unattached.Add(ServiceRowItem.FromSnapshot(s));
                continue;
            }
            if (!groups.TryGetValue(s.ClientId, out var grp))
            {
                grp = new ConnectorGroupItem
                {
                    ClientId = s.ClientId,
                    RemoteAddr = s.Remote,
                    Primary = s.Primary,
                    Services = new List<AdminRegisteredService>()
                };
                groups[s.ClientId] = grp;
            }
            grp.Services.Add(s.Service);
        }

        _allConnectors.Clear();
        _allConnectors.AddRange(groups.Values);
        Unattached.Clear();
        foreach (var row in unattached)
        {
            Unattached.Add(row);
        }
        ApplyFilter();
    }
}
