namespace Prism.Services;

/// <summary>Derive the desktop's rolling bytes-per-second samples from a session counter.</summary>
internal sealed class ThroughputSampler(DateTime started)
{
    internal const int HistorySize = 30;

    private ulong _previousBytes;
    private DateTime _lastSample = started;

    internal List<ulong> History { get; } = new();

    internal ulong? Observe(DateTime now, ulong? wireBytes)
    {
        if (wireBytes is not { } current)
        {
            _previousBytes = 0;
            return null;
        }

        var elapsed = (now - _lastSample).TotalSeconds;
        if (elapsed <= 0.1) return null;

        // The first sample after connecting or a counter reset has no usable delta.
        var delta = _previousBytes > 0 && current >= _previousBytes ? current - _previousBytes : 0;
        _previousBytes = current;
        _lastSample = now;

        var rate = (ulong)(delta / elapsed);
        History.Add(rate);
        if (History.Count > HistorySize) History.RemoveAt(0);
        return rate;
    }
}
