namespace Prism.ViewModels;

internal static class AutoRefreshHelper
{
    public static CancellationTokenSource? Start(Func<Task> action, TimeSpan interval, Func<bool> canRun)
    {
        var cts = new CancellationTokenSource();
        var token = cts.Token;
        _ = Task.Run(async () =>
        {
            using var timer = new PeriodicTimer(interval);
            try
            {
                while (await timer.WaitForNextTickAsync(token))
                {
                    if (canRun())
                    {
                        await Avalonia.Threading.Dispatcher.UIThread.InvokeAsync(async () =>
                        {
                            try
                            {
                                await action();
                            }
                            catch { }
                        });
                    }
                }
            }
            catch (OperationCanceledException) { }
        }, token);
        return cts;
    }

    public static void Stop(ref CancellationTokenSource? cts)
    {
        cts?.Cancel();
        cts?.Dispose();
        cts = null;
    }
}
