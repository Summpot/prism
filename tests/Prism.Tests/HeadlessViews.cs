using Avalonia;
using Avalonia.Headless;
using Xunit;

namespace Prism.Tests;

[CollectionDefinition(nameof(HeadlessViews), DisableParallelization = true)]
public sealed class HeadlessViews
{
    // Load the production resources without starting the desktop, native
    // polling, tray commands or single-instance activation.
    private sealed class TestApp : App
    {
        public override void OnFrameworkInitializationCompleted() { }
    }

    internal static async Task RunAsync(Action check)
    {
        using var session = HeadlessUnitTestSession.StartNew(typeof(HeadlessViews), AvaloniaTestIsolationLevel.PerTest);
        await session.Dispatch(check, CancellationToken.None);
    }

    public static AppBuilder BuildAvaloniaApp() =>
        AppBuilder.Configure<TestApp>().UseHeadless(new AvaloniaHeadlessPlatformOptions());
}
