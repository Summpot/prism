using System.Collections.ObjectModel;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.Common;
using Prism.Native;

namespace Prism.ViewModels;

public partial class ClientOverviewViewModel
{
    [ObservableProperty]
    private bool _hasCumulativeHistory;

    [ObservableProperty]
    private string _cumulativeHistoryText = "";

    [ObservableProperty]
    private string _statsViewMode = "session"; // "session" or "lifetime"

    [ObservableProperty]
    private string _uptimeText = "0s";

    [ObservableProperty]
    private string _rawBytesText = "0 B";

    [ObservableProperty]
    private string _wireBytesText = "0 B";

    [ObservableProperty]
    private string _savedRatioText = "0.0%";

    [ObservableProperty]
    private string _uplinkStatsText = "0 B (0%)";

    [ObservableProperty]
    private string _downlinkStatsText = "0 B (0%)";

    [ObservableProperty]
    private string _throughputText = "0 B/s";

    public ObservableCollection<ulong> ThroughputSamples { get; } = new();

    private void OnThroughputSample(ulong bps)
    {
        ThroughputText = $"{Formatters.FormatBytes(bps)}/s";
        Avalonia.Threading.Dispatcher.UIThread.Post(() =>
        {
            ThroughputSamples.Add(bps);
            while (ThroughputSamples.Count > 30)
            {
                ThroughputSamples.RemoveAt(0);
            }
        });
    }

    [RelayCommand]
    public void SetStatsMode(string mode)
    {
        StatsViewMode = mode;
        if (_client.CurrentStatus != null)
        {
            OnStatusUpdated(_client.CurrentStatus);
        }
    }

    [RelayCommand]
    public void ResetStats()
    {
        _client.ResetStats();
    }

    private void UpdateTraffic(ClientStatusResponse status)
    {
        if (StatsViewMode != "session" && TrafficTotals.ForOverview(status) is { } total)
        {
            UptimeText = $"{total.Sessions}";
            RawBytesText = Formatters.FormatBytes(total.RawBytes);
            WireBytesText = Formatters.FormatBytes(total.WireBytes);
            SavedRatioText = Formatters.FormatPercentage(total.SavedRatio);
        }
        else
        {
            UptimeText = Formatters.FormatUptime(_client.UptimeSeconds);
            RawBytesText = Formatters.FormatBytes(status.Stats.RawBytes);
            WireBytesText = Formatters.FormatBytes(status.Stats.WireBytes);
            SavedRatioText = Formatters.FormatPercentage(status.Stats.SavedRatio);
        }

        UplinkStatsText = $"{Formatters.FormatBytes(status.Stats.Uplink.WireBytes)} ({Formatters.FormatPercentage(status.Stats.Uplink.SavedRatio)})";
        DownlinkStatsText = $"{Formatters.FormatBytes(status.Stats.Downlink.WireBytes)} ({Formatters.FormatPercentage(status.Stats.Downlink.SavedRatio)})";

        // Update cumulative history for disconnected state
        var cumStat = status.CumulativeStats;
        if (!IsConnected && cumStat != null && cumStat.RawBytes > 0)
        {
            HasCumulativeHistory = true;
            CumulativeHistoryText = $"{Formatters.FormatBytes(cumStat.RawBytes)} 原始 • {Formatters.FormatBytes(cumStat.WireBytes)} 线路 • {Formatters.FormatPercentage(cumStat.SavedRatio)} 节省 ({cumStat.SessionsCount} 会话)";
        }
        else
        {
            HasCumulativeHistory = false;
        }
    }
}
