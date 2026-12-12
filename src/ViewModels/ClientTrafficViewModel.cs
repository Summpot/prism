using System;
using System.Collections.ObjectModel;
using System.Threading.Tasks;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.Common;
using Prism.I18n;
using Prism.Native;
using Prism.Services;

namespace Prism.ViewModels;

public partial class ClientTrafficViewModel : ViewModelBase, INavigationAware
{
    private readonly NativeClientService _client;
    private bool _isNavigatedTo;

    [ObservableProperty]
    private string _statsViewMode = "session";

    [ObservableProperty]
    private bool _isConnected;

    [ObservableProperty]
    private bool _hasTrafficData;

    [ObservableProperty]
    private bool _showEmptyState = true;

    [ObservableProperty]
    private string _metric1Title = "";

    [ObservableProperty]
    private string _metric1Value = "0s";

    [ObservableProperty]
    private string _rawBytesText = "0 B";

    [ObservableProperty]
    private string _wireBytesText = "0 B";

    [ObservableProperty]
    private string _savedRatioText = "0.0%";

    [ObservableProperty]
    private string _currentThroughputText = "0 B/s";

    [ObservableProperty]
    private string _sectionTitle = "";

    [ObservableProperty]
    private string? _actualTransport;

    [ObservableProperty]
    private bool _hasTransport;

    [ObservableProperty]
    private bool _isSessionMode = true;

    [ObservableProperty]
    private bool _isLifetimeMode;

    // Session stats
    [ObservableProperty]
    private string _sessionRawBytes = "0 B";

    [ObservableProperty]
    private string _sessionWireBytes = "0 B";

    [ObservableProperty]
    private string _sessionSavedText = "0 B (0.0%)";

    [ObservableProperty]
    private string _sessionLinkRate = "0 bps";

    [ObservableProperty]
    private string _urgentBatchesText = "0";

    [ObservableProperty]
    private string _timerBatchesText = "0";

    [ObservableProperty]
    private string _thresholdBatchesText = "0";

    internal ClientTrafficDirection Uplink { get; } = new();
    internal ClientTrafficDirection Downlink { get; } = new();

    // Preserve the public flat properties and notifications for existing bindings.
    public string UplinkRawWireText { get => Uplink.RawWireText; set => Uplink.RawWireText = value; }
    public string UplinkSavedRatio { get => Uplink.SavedRatio; set => Uplink.SavedRatio = value; }
    public string UplinkBatches { get => Uplink.Batches; set => Uplink.Batches = value; }
    public string UplinkBatchingP50 { get => Uplink.BatchingP50; set => Uplink.BatchingP50 = value; }
    public string UplinkBatchingP90 { get => Uplink.BatchingP90; set => Uplink.BatchingP90 = value; }
    public string UplinkBatchingP99 { get => Uplink.BatchingP99; set => Uplink.BatchingP99 = value; }
    public string UplinkBatchingMax { get => Uplink.BatchingMax; set => Uplink.BatchingMax = value; }
    public string UplinkCompP50 { get => Uplink.CompP50; set => Uplink.CompP50 = value; }
    public string UplinkCompP90 { get => Uplink.CompP90; set => Uplink.CompP90 = value; }
    public string UplinkCompP99 { get => Uplink.CompP99; set => Uplink.CompP99 = value; }
    public string UplinkCompMax { get => Uplink.CompMax; set => Uplink.CompMax = value; }

    public string DownlinkRawWireText { get => Downlink.RawWireText; set => Downlink.RawWireText = value; }
    public string DownlinkSavedRatio { get => Downlink.SavedRatio; set => Downlink.SavedRatio = value; }
    public string DownlinkBatches { get => Downlink.Batches; set => Downlink.Batches = value; }
    public string DownlinkBatchingP50 { get => Downlink.BatchingP50; set => Downlink.BatchingP50 = value; }
    public string DownlinkBatchingP90 { get => Downlink.BatchingP90; set => Downlink.BatchingP90 = value; }
    public string DownlinkBatchingP99 { get => Downlink.BatchingP99; set => Downlink.BatchingP99 = value; }
    public string DownlinkBatchingMax { get => Downlink.BatchingMax; set => Downlink.BatchingMax = value; }
    public string DownlinkCompP50 { get => Downlink.CompP50; set => Downlink.CompP50 = value; }
    public string DownlinkCompP90 { get => Downlink.CompP90; set => Downlink.CompP90 = value; }
    public string DownlinkCompP99 { get => Downlink.CompP99; set => Downlink.CompP99 = value; }
    public string DownlinkCompMax { get => Downlink.CompMax; set => Downlink.CompMax = value; }

    private void Observe(ClientTrafficDirection direction, string prefix)
    {
        direction.PropertyChanging += (_, e) => OnPropertyChanging(prefix + e.PropertyName);
        direction.PropertyChanged += (_, e) => OnPropertyChanged(prefix + e.PropertyName);
    }

    // Lifetime stats
    [ObservableProperty]
    private string _lifetimeRawText = "0 B";

    [ObservableProperty]
    private string _lifetimeWireText = "0 B";

    [ObservableProperty]
    private string _lifetimeSavedText = "0 B (0.0%)";

    public ObservableCollection<ulong> ThroughputSeries { get; } = new();

    public ClientTrafficViewModel() : this(NativeClientService.Instance) { }

    internal ClientTrafficViewModel(NativeClientService client)
    {
        Observe(Uplink, nameof(Uplink));
        Observe(Downlink, nameof(Downlink));
        _client = client;
        _client.StatusUpdated += OnStatusUpdated;
        _client.ThroughputSampleAdded += OnThroughputSample;

        foreach (var sample in _client.ThroughputHistory)
        {
            ThroughputSeries.Add(sample);
        }

        // Initialize state
        if (_client.CurrentStatus != null)
        {
            OnStatusUpdated(_client.CurrentStatus);
        }
        else
        {
            UpdateProperties(null);
        }
    }

    protected override void OnLocaleChanged()
    {
        base.OnLocaleChanged();
        UpdateProperties(_client.CurrentStatus);
    }

    public void OnNavigatedTo()
    {
        _isNavigatedTo = true;
        if (_client.CurrentStatus != null)
        {
            OnStatusUpdated(_client.CurrentStatus);
        }
    }

    public void OnNavigatedFrom()
    {
        _isNavigatedTo = false;
    }

    private void OnThroughputSample(ulong bps)
    {
        if (!_isNavigatedTo) return;
        CurrentThroughputText = $"{Formatters.FormatBytes(bps)}/s";
        ThroughputSeries.Add(bps);
        if (ThroughputSeries.Count > 60)
        {
            ThroughputSeries.RemoveAt(0);
        }
    }

    private void OnStatusUpdated(ClientStatusResponse status)
    {
        UpdateProperties(status);
    }

    private void UpdateProperties(ClientStatusResponse? status)
    {
        IsConnected = status?.Running == true;
        HasTrafficData = IsConnected || status?.CumulativeStats?.RawBytes > 0;
        ShowEmptyState = !HasTrafficData;

        ActualTransport = status?.ActualTransport ?? status?.Transport;
        HasTransport = IsConnected && !string.IsNullOrEmpty(ActualTransport);

        ulong currentRaw = status?.Stats.RawBytes ?? 0;
        ulong currentWire = status?.Stats.WireBytes ?? 0;
        double currentSavedRatio = status?.Stats.SavedRatio ?? 0;

        var lifetime = TrafficTotals.ForTraffic(status);

        IsSessionMode = StatsViewMode == "session";
        IsLifetimeMode = StatsViewMode == "lifetime";

        if (IsSessionMode)
        {
            Metric1Title = Messages.ClientUptime();
            Metric1Value = Formatters.FormatUptime(_client.UptimeSeconds);
            RawBytesText = Formatters.FormatBytes(currentRaw);
            WireBytesText = Formatters.FormatBytes(currentWire);
            SavedRatioText = Formatters.FormatPercentage(currentSavedRatio);
            SectionTitle = Messages.ClientCurrentSession();
        }
        else
        {
            Metric1Title = Messages.ClientSessions();
            Metric1Value = $"{lifetime.Sessions}";
            RawBytesText = Formatters.FormatBytes(lifetime.RawBytes);
            WireBytesText = Formatters.FormatBytes(lifetime.WireBytes);
            SavedRatioText = Formatters.FormatPercentage(lifetime.SavedRatio);
            SectionTitle = Messages.ClientCumulativeLifetime();
        }

        if (status != null)
        {
            var opt = status.Stats;
            SessionRawBytes = Formatters.FormatBytes(opt.RawBytes);
            SessionWireBytes = Formatters.FormatBytes(opt.WireBytes);
            SessionSavedText = $"{Formatters.FormatBytes(opt.SavedBytes)} ({Formatters.FormatPercentage(opt.SavedRatio)})";

            string rateMode = opt.LinkRateMeasured
                ? Messages.TrafficLinkMeasured()
                : Messages.TrafficLinkEstimated();
            SessionLinkRate = $"{Formatters.FormatBitsPerSecond(opt.LinkRateBps)} ({rateMode})";

            UrgentBatchesText = $"{opt.UrgentBatches}";
            TimerBatchesText = $"{opt.TimerBatches}";
            ThresholdBatchesText = $"{opt.ThresholdBatches}";

            Uplink.Update(opt.Uplink);
            Downlink.Update(opt.Downlink);
        }

        LifetimeRawText = Formatters.FormatBytes(lifetime.RawBytes);
        LifetimeWireText = Formatters.FormatBytes(lifetime.WireBytes);
        LifetimeSavedText = $"{Formatters.FormatBytes(lifetime.SavedBytes)} ({Formatters.FormatPercentage(lifetime.SavedRatio)})";
    }

    [RelayCommand]
    public void SetStatsMode(string mode)
    {
        StatsViewMode = mode;
        UpdateProperties(_client.CurrentStatus);
    }

    [RelayCommand]
    public async Task ResetStatsAsync()
    {
        if (!await AppServices.ConfirmAsync(
                Messages.CommonConfirm(),
                Messages.ConfirmResetStats(),
                Messages.ClientReset()))
        {
            return;
        }
        _client.ResetStats();
        UpdateProperties(_client.CurrentStatus);
    }
}
