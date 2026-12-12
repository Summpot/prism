using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.Services;

namespace Prism.ViewModels;

public partial class AdminTunnelServicesViewModel : AdminRefreshViewModel
{
    private List<ServiceRowItem> _allServices = new();
    public ObservableCollection<ServiceRowItem> Services { get; } = new();

    [ObservableProperty] private string _searchQuery = "";
    [ObservableProperty] private bool _primaryOnly;

    internal AdminTunnelServicesViewModel(AdminApiClient api) : base(api) { }

    public AdminTunnelServicesViewModel() : this(AdminApiClient.Instance)
    {
        _ = RefreshAsync();
    }

    protected override TimeSpan RefreshInterval => TimeSpan.FromSeconds(5);

    [RelayCommand]
    public void TogglePrimaryOnly() => PrimaryOnly = !PrimaryOnly;

    partial void OnSearchQueryChanged(string value) => ApplyFilter();
    partial void OnPrimaryOnlyChanged(bool value) => ApplyFilter();

    private void ApplyFilter()
    {
        Services.Clear();
        var q = SearchQuery.Trim();
        foreach (var row in _allServices)
        {
            if (PrimaryOnly && !row.Primary) continue;
            if (!string.IsNullOrWhiteSpace(q) &&
                !row.Name.Contains(q, StringComparison.OrdinalIgnoreCase) &&
                !row.ClientDisplay.Contains(q, StringComparison.OrdinalIgnoreCase) &&
                !row.Remote.Contains(q, StringComparison.OrdinalIgnoreCase) &&
                !row.LocalAddr.Contains(q, StringComparison.OrdinalIgnoreCase) &&
                !row.RemoteAddr.Contains(q, StringComparison.OrdinalIgnoreCase))
            {
                continue;
            }
            Services.Add(row);
        }
    }

    protected override Task ClearWhenNotReadyAsync()
    {
        _allServices.Clear();
        Services.Clear();
        return Task.CompletedTask;
    }

    protected override async Task RefreshCoreAsync()
    {
        var refresh = CurrentRefresh;
        var list = await Management.GetTunnelServicesAsync();
        if (!CanPublish(refresh)) return;

        _allServices = list.ConvertAll(ServiceRowItem.FromSnapshot);
        ApplyFilter();
    }
}
