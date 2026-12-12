using System;
using Avalonia.Threading;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.Native;
using Prism.Services;

namespace Prism.ViewModels;

public partial class ClientOptimizerViewModel : ViewModelBase, INavigationAware
{
    private readonly IClientConfigStore _client;
    private readonly Func<Action, TimeSpan, IDisposable> _schedule;
    private IDisposable? _saveTimer;
    private IDisposable? _noticeTimer;
    private bool _isLoading;

    [ObservableProperty]
    private bool _optimizerEnabled = true;

    [ObservableProperty]
    private int _optimizerZstdLevel = OptimizerTuning.Default.ZstdLevel;

    [ObservableProperty]
    private bool _optimizerAdaptiveFlush = OptimizerTuning.Default.AdaptiveFlush;

    [ObservableProperty]
    private int _optimizerFlushIntervalMs = OptimizerTuning.Default.FlushIntervalMs;

    [ObservableProperty]
    private int _optimizerBufferThreshold = OptimizerTuning.Default.BufferThreshold;

    [ObservableProperty]
    private string _activePreset = OptimizerTuning.DefaultPreset;

    [ObservableProperty]
    private bool _savedNotice;

    public ClientOptimizerViewModel()
        : this(NativeClientService.Instance, (action, delay) => DispatcherTimer.RunOnce(action, delay))
    {
    }

    internal ClientOptimizerViewModel(IClientConfigStore client, Func<Action, TimeSpan, IDisposable> schedule)
    {
        _client = client;
        _schedule = schedule;
        LoadConfig();
    }

    public void OnNavigatedTo() => LoadConfig();
    public void OnNavigatedFrom() => FlushPending();

    private OptimizerTuning Tuning => new(OptimizerZstdLevel, OptimizerAdaptiveFlush,
        OptimizerFlushIntervalMs, OptimizerBufferThreshold);

    private void LoadConfig()
    {
        try
        {
            var cfg = _client.GetConfig().ActiveConfig;
            SetTuning(cfg.OptimizerEnabled, new OptimizerTuning(cfg.OptimizerZstdLevel,
                cfg.OptimizerAdaptiveFlush, (int)cfg.OptimizerFlushIntervalMs, (int)cfg.OptimizerBufferThreshold));
        }
        catch
        {
        }
    }

    private void SetTuning(bool enabled, OptimizerTuning tuning)
    {
        _isLoading = true;
        try
        {
            OptimizerEnabled = enabled;
            OptimizerZstdLevel = tuning.ZstdLevel;
            OptimizerAdaptiveFlush = tuning.AdaptiveFlush;
            OptimizerFlushIntervalMs = tuning.FlushIntervalMs;
            OptimizerBufferThreshold = tuning.BufferThreshold;
            ActivePreset = tuning.PresetName();
        }
        finally
        {
            _isLoading = false;
        }
    }

    private ClientConfigPatch? _pending;
    private ClientConfigPatch Edits => _pending ?? ClientConfigChanges.Empty;

    private void Edit(ClientConfigPatch change)
    {
        if (_isLoading) return;
        ActivePreset = Tuning.PresetName();
        _pending = change;
        _saveTimer?.Dispose();
        _saveTimer = _schedule(FlushPending, TimeSpan.FromMilliseconds(300));
    }

    private void FlushPending()
    {
        if (_pending is { } patch) SaveConfig(patch);
    }

    private void SaveConfig(ClientConfigPatch patch)
    {
        _saveTimer?.Dispose();
        _saveTimer = null;
        _pending = null;
        try
        {
            _client.SaveConfig(new SaveConfigRequest(null, patch));
            _noticeTimer?.Dispose();
            SavedNotice = true;
            _noticeTimer = _schedule(() => SavedNotice = false, TimeSpan.FromSeconds(2));
        }
        catch
        {
        }
    }

    [RelayCommand]
    public void ApplyPreset(string preset)
    {
        if (OptimizerTuning.TryGet(preset, out var tuning))
            SetTuning(true, tuning);

        // Presets replace all tuning values together, including any pending edits.
        SaveConfig(ClientConfigChanges.Empty with
        {
            OptimizerEnabled = OptimizerEnabled,
            OptimizerZstdLevel = OptimizerZstdLevel,
            OptimizerAdaptiveFlush = OptimizerAdaptiveFlush,
            OptimizerFlushIntervalMs = (ulong)OptimizerFlushIntervalMs,
            OptimizerBufferThreshold = (ulong)OptimizerBufferThreshold
        });
    }

    [RelayCommand]
    public void GoToTraffic()
    {
        NavigationService.Instance.NavigateTo(DesktopRoutes.ClientTraffic);
    }

    [RelayCommand]
    public void SetLevel(object? param)
    {
        if (param is int lvl)
        {
            OptimizerZstdLevel = lvl;
        }
        else if (param != null && int.TryParse(param.ToString(), out var parsed))
        {
            OptimizerZstdLevel = parsed;
        }
        SaveConfig(Edits with { OptimizerZstdLevel = OptimizerZstdLevel });
    }

    [RelayCommand]
    public void ResetDefaults()
    {
        ApplyPreset(OptimizerTuning.DefaultPreset);
    }

    partial void OnOptimizerEnabledChanged(bool value) =>
        Edit(Edits with { OptimizerEnabled = value });

    partial void OnOptimizerZstdLevelChanged(int value) =>
        Edit(Edits with { OptimizerZstdLevel = value });

    partial void OnOptimizerAdaptiveFlushChanged(bool value) =>
        Edit(Edits with { OptimizerAdaptiveFlush = value });

    partial void OnOptimizerFlushIntervalMsChanged(int value) =>
        Edit(Edits with { OptimizerFlushIntervalMs = (ulong)value });

    partial void OnOptimizerBufferThresholdChanged(int value) =>
        Edit(Edits with { OptimizerBufferThreshold = (ulong)value });
}
