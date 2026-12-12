using Prism.Native;

namespace Prism.Services;

public partial class NativeClientService
{
    private readonly Func<Task<ClientStatusResponse>> _readStatus;
    private readonly Func<uint?, Task<List<ClientLogEntry>>> _readLogs;
    private readonly Func<Task> _clearLogs;
    private readonly ThroughputSampler _throughput = new(DateTime.UtcNow);

    public ClientStatusResponse? CurrentStatus { get; private set; }
    public List<ClientLogEntry> CurrentLogs { get; private set; } = new();
    public List<ulong> ThroughputHistory => _throughput.History;

    public event Action<ClientStatusResponse>? StatusUpdated;
    public event Action<List<ClientLogEntry>>? LogsUpdated;
    public event Action<ulong>? ThroughputSampleAdded;

    // Monitoring can run against a controlled source without initializing the
    // native runtime or creating a dispatcher timer.
    internal NativeClientService(
        Func<Task<ClientStatusResponse>> readStatus,
        Func<uint?, Task<List<ClientLogEntry>>> readLogs,
        Func<Task> clearLogs)
    {
        _readStatus = readStatus;
        _readLogs = readLogs;
        _clearLogs = clearLogs;
    }

    private DateTime? _startedAt;
    public ulong UptimeSeconds => _startedAt.HasValue && CurrentStatus?.Running == true ? (ulong)(DateTime.UtcNow - _startedAt.Value).TotalSeconds : 0;

    internal async Task PollAsync()
    {
        try
        {
            var status = await GetStatusAsync();
            _startedAt = status.Running ? _startedAt ?? DateTime.UtcNow : null;
            StatusUpdated?.Invoke(status);

            if (_throughput.Observe(DateTime.UtcNow, status.Running ? status.Stats.WireBytes : null) is { } rate)
                ThroughputSampleAdded?.Invoke(rate);

            if (LogsUpdated != null && (NavigationService.Instance.CurrentRoute == "client.logs" || CurrentLogs.Count == 0))
                await RefreshLogsAsync();
        }
        catch
        {
            // Suppress background poll errors
        }
    }

    public async Task RefreshLogsAsync()
    {
        try
        {
            var logs = await GetLogsAsync();
            CurrentLogs = logs;
            LogsUpdated?.Invoke(logs);
        }
        catch { }
    }

    public async Task<ClientStatusResponse> GetStatusAsync()
    {
        var s = await _readStatus();
        CurrentStatus = s;
        return s;
    }

    public async Task<List<ClientLogEntry>> GetLogsAsync(uint? limit = 200)
    {
        return await _readLogs(limit);
    }

    public async Task ClearLogsAsync()
    {
        await _clearLogs();
        CurrentLogs.Clear();
        LogsUpdated?.Invoke(CurrentLogs);
    }
}
