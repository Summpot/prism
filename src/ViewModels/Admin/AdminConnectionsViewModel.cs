using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.Common;
using Prism.I18n;
using Prism.Services;

namespace Prism.ViewModels;

public class ConnectionItem : ObservableObject
{
    internal AdminTarget Target { get; init; }
    public string Id { get; set; } = "";
    public string Client { get; set; } = "";
    public string Host { get; set; } = "";
    public string Upstream { get; set; } = "";
    public string PeerAddr { get; set; } = "";
    public string Proto { get; set; } = "";
    public string Duration { get; set; } = "0s";
    public string StartedAt { get; set; } = "";
    public string RawBytes { get; set; } = "0 B";
    public string WireBytes { get; set; } = "0 B";
    public string UplinkText { get; set; } = "";
    public string DownlinkText { get; set; } = "";
    public string OptimizerText { get; set; } = "";
}

public partial class AdminConnectionsViewModel : AdminRefreshViewModel
{
    private readonly List<ConnectionItem> _allConnections = new();
    public ObservableCollection<ConnectionItem> Connections { get; } = new();

    [ObservableProperty]
    private string _searchQuery = "";

    internal AdminConnectionsViewModel(AdminApiClient api) : base(api) { }

    public AdminConnectionsViewModel() : this(AdminApiClient.Instance)
    {
        _ = RefreshAsync();
    }

    protected override TimeSpan RefreshInterval => TimeSpan.FromSeconds(3);
    protected override string FormatLoadError(Exception error) => error.Message;

    partial void OnSearchQueryChanged(string value)
    {
        ApplyFilter();
    }

    private void ApplyFilter()
    {
        Connections.Clear();
        var q = SearchQuery.Trim();
        var matches = string.IsNullOrWhiteSpace(q)
            ? _allConnections
            : _allConnections.Where(c => c.Id.Contains(q, StringComparison.OrdinalIgnoreCase) ||
                                         c.PeerAddr.Contains(q, StringComparison.OrdinalIgnoreCase) ||
                                         c.Client.Contains(q, StringComparison.OrdinalIgnoreCase) ||
                                         c.Host.Contains(q, StringComparison.OrdinalIgnoreCase) ||
                                         c.Upstream.Contains(q, StringComparison.OrdinalIgnoreCase) ||
                                         c.Proto.Contains(q, StringComparison.OrdinalIgnoreCase));
        foreach (var c in matches)
        {
            Connections.Add(c);
        }
    }

    protected override Task ClearWhenNotReadyAsync()
    {
        _allConnections.Clear();
        Connections.Clear();
        return Task.CompletedTask;
    }

    protected override async Task RefreshCoreAsync()
    {
        var refresh = CurrentRefresh;
        var target = new AdminTarget(Management);
        var list = await Management.GetConnectionsAsync();
        if (!CanPublish(refresh)) return;

        _allConnections.Clear();
        long nowMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();

        foreach (var r in list)
        {
            long durMs = Math.Max(0, nowMs - r.StartedAtUnixMs);
            var duration = Formatters.FormatUptime((ulong)(durMs / 1000));
            var raw = Formatters.FormatBytes(r.RawBytes);
            var wire = Formatters.FormatBytes(r.WireBytes);
            string started = r.StartedAtUnixMs > 0
                ? DateTimeOffset.FromUnixTimeMilliseconds(r.StartedAtUnixMs).ToLocalTime().ToString("HH:mm:ss")
                : "";

            _allConnections.Add(new ConnectionItem
            {
                Target = target,
                Id = r.Id,
                Client = r.Client,
                Host = r.Host,
                Upstream = r.Upstream,
                PeerAddr = string.IsNullOrWhiteSpace(r.Client) ? r.Host : r.Client,
                Proto = "",
                Duration = duration,
                StartedAt = started,
                RawBytes = raw,
                WireBytes = wire,
                OptimizerText = r.RawBytes == 0
                    ? "—"
                    : Formatters.FormatPercentage(r.RawBytes > r.WireBytes
                        ? (double)(r.RawBytes - r.WireBytes) / r.RawBytes
                        : 0),
                UplinkText = $"{Formatters.FormatBytes(r.UplinkRawBytes)} → {Formatters.FormatBytes(r.UplinkWireBytes)}",
                DownlinkText = $"{Formatters.FormatBytes(r.DownlinkRawBytes)} → {Formatters.FormatBytes(r.DownlinkWireBytes)}"
            });
        }

        ApplyFilter();
    }

    [RelayCommand]
    public async Task DisconnectAsync(ConnectionItem? item)
    {
        if (item == null || !item.Target.CanSubmit(Management)) return;
        try
        {
            if (!await ConfirmAndRemoveAsync(Messages.ConfirmDisconnectSession(), Messages.SessionDisconnect(),
                    () => Management.CloseConnectionAsync(item.Id))) return;

            _allConnections.Remove(item);
            Connections.Remove(item);
            AppServices.ShowSuccess(item.Id);
        }
        catch (Exception ex)
        {
            ErrorMessage = ex.Message;
            AppServices.ShowError(ex.Message);
        }
    }
}
