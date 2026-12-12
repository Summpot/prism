namespace Prism.Services;

// One instance per desktop process. Startup accepts only the registered scheme.
// Later launches can forward other recognized URLs as well.
internal sealed class DesktopActivation
{
    private readonly object _sync = new();
    private readonly HashSet<string> _consumed = new(StringComparer.OrdinalIgnoreCase);
    private readonly List<string> _pending = [];
    private Action<string>? _received;

    internal event Action<string>? Received
    {
        add
        {
            string[] replay;
            lock (_sync)
            {
                _received += value;
                replay = [.. _pending];
                _pending.Clear();
            }
            // As for live notifications, never run application code under the lock.
            foreach (var uri in replay) value?.Invoke(uri);
        }
        remove
        {
            lock (_sync) _received -= value;
        }
    }

    internal void PublishArguments(string[] args, bool forwarded)
    {
        foreach (var arg in args)
        {
            if (arg.StartsWith("prism://", StringComparison.OrdinalIgnoreCase) ||
                (forwarded && arg.Contains("://", StringComparison.Ordinal) &&
                 PrismLinkService.ParseDeepLink(arg).Kind != "unknown"))
            {
                Publish(arg);
            }
        }
    }

    internal void Publish(string uri)
    {
        if (string.IsNullOrWhiteSpace(uri)) return;
        uri = uri.Trim();

        Action<string>? handler;
        lock (_sync)
        {
            if (!_consumed.Add(uri)) return;
            handler = _received;
            if (handler == null) _pending.Add(uri);
        }
        handler?.Invoke(uri);
    }
}
