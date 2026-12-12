using Prism.Native;

namespace Prism.Services;

public partial class NativeClientService
{
    private readonly Func<Task<ClientStatusResponse>> _readStatus;
    private readonly Func<uint?, Task<List<ClientLogEntry>>> _readLogs;
    private readonly Func<Task> _clearLogs;
    private readonly NavigationService _navigation;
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
        Func<Task> clearLogs,
        NavigationService? navigation = null)
    {
        _readStatus = readStatus;
        _readLogs = readLogs;
        _clearLogs = clearLogs;
        _navigation = navigation ?? NavigationService.Instance;
    }

    private readonly object _snapshotSync = new();
    private long _statusRequest;
    private long _publishedStatus;
    private int _pollingStatus;
    private DateTime? _startedAt;
    public ulong UptimeSeconds => _startedAt.HasValue && CurrentStatus?.Running == true ? (ulong)(DateTime.UtcNow - _startedAt.Value).TotalSeconds : 0;

    internal async Task PollAsync()
    {
        if (Interlocked.Exchange(ref _pollingStatus, 1) != 0) return;
        try
        {
            await ReadStatusAsync(notify: true);
        }
        catch
        {
            // A failed poll must not stop subsequent ticks.
            return;
        }
        finally
        {
            Volatile.Write(ref _pollingStatus, 0);
        }

        // Slow log reads must not hold up the next connection update.
        if (LogsUpdated != null && (_navigation.CurrentRoute == DesktopRoutes.ClientLogs || CurrentLogs.Count == 0))
            await RefreshLogsAsync(background: true);
    }

    public Task<ClientStatusResponse> GetStatusAsync() => ReadStatusAsync(notify: false);

    private async Task<ClientStatusResponse> ReadStatusAsync(bool notify)
    {
        var request = Interlocked.Increment(ref _statusRequest);
        var status = await _readStatus();
        lock (_snapshotSync)
        {
            // A start or stop also requests fresh status. Its successful response
            // supersedes an earlier poll, even if the poll completes last.
            if (request <= _publishedStatus) return status;
            _publishedStatus = request;
            CurrentStatus = status;
        }

        if (notify)
        {
            _startedAt = status.Running ? _startedAt ?? DateTime.UtcNow : null;
            StatusUpdated?.Invoke(status);
            if (_throughput.Observe(DateTime.UtcNow, status.Running ? status.Stats.WireBytes : null) is { } rate)
                ThroughputSampleAdded?.Invoke(rate);
        }
        return status;
    }

    private long _logRequest;
    private long _publishedLogs;
    private bool _refreshingLogs;

    // Clear preserves the identity of the public list. A dispatcher callback
    // needs a stable copy of the latest page even if the list is cleared again.
    internal ClientLogEntry[] GetLogSnapshot()
    {
        lock (_snapshotSync) return CurrentLogs.ToArray();
    }

    public Task RefreshLogsAsync() => RefreshLogsAsync(background: false);

    private async Task RefreshLogsAsync(bool background)
    {
        long request;
        lock (_snapshotSync)
        {
            if (background && _refreshingLogs) return;
            request = ++_logRequest;
            _refreshingLogs = true;
        }

        try
        {
            var logs = await GetLogsAsync();
            lock (_snapshotSync)
            {
                if (request <= _publishedLogs) return;
                _publishedLogs = request;
                CurrentLogs = logs;
            }
            LogsUpdated?.Invoke(logs);
        }
        catch { }
        finally
        {
            lock (_snapshotSync)
            {
                if (request == _logRequest) _refreshingLogs = false;
            }
        }
    }

    public async Task<List<ClientLogEntry>> GetLogsAsync(uint? limit = 200)
    {
        return await _readLogs(limit);
    }

    public async Task ClearLogsAsync()
    {
        await _clearLogs();
        List<ClientLogEntry> logs;
        lock (_snapshotSync)
        {
            // Invalidate pending reads only after the native clear succeeds.
            _publishedLogs = ++_logRequest;
            _refreshingLogs = false;
            logs = CurrentLogs;
            logs.Clear();
        }
        LogsUpdated?.Invoke(logs);
    }
}
