using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class AdminRefreshTests
{
    private sealed class Page : AdminRefreshViewModel
    {
        public Page() : base(new AdminApiClient(() => null, _ => throw new InvalidOperationException())) { }

        public bool Connected { get; set; }
        public bool Editing { get; set; }
        public int Loads { get; private set; }
        public int Clears { get; private set; }
        public Func<Task> Load { get; set; } = () => Task.CompletedTask;

        protected override bool IsConnected => Connected;
        protected override bool PauseAutoRefresh => Editing;
        protected override TimeSpan RefreshInterval => TimeSpan.FromMinutes(1);

        protected override Task ClearWhenNotReadyAsync()
        {
            Clears++;
            Displayed = 0;
            return Task.CompletedTask;
        }

        public int Displayed { get; private set; }

        protected override async Task RefreshCoreAsync()
        {
            var refresh = CurrentRefresh;
            var load = ++Loads;
            await Load();
            if (!CanPublish(refresh)) return;
            Displayed = load;
        }
    }

    [Fact]
    public async Task ManualRefreshClearsStaleDataAfterDisconnect()
    {
        var page = new Page { Connected = true };
        await page.RefreshCommand.ExecuteAsync(null);
        Assert.True(page.IsReady);
        Assert.Equal(AdminReadyState.Ready, page.ReadyState);

        page.Connected = false;
        page.ErrorMessage = "stale";
        await page.RefreshAsync();

        Assert.Null(page.ErrorMessage);
        Assert.False(page.IsReady);
        Assert.Equal(AdminReadyState.Disconnected, page.ReadyState);
        Assert.Equal(1, page.Clears);
        Assert.Equal(1, page.Loads);
    }

    [Fact]
    public async Task FailedLoadCanBeRetried()
    {
        var page = new Page { Connected = true, Load = () => throw new InvalidOperationException("bad response") };
        await page.RefreshAsync();
        Assert.Contains("bad response", page.ErrorMessage);
        Assert.False(page.IsLoading);

        page.Load = () => Task.CompletedTask;
        await page.RefreshAsync();
        Assert.Null(page.ErrorMessage);
        Assert.Equal(2, page.Loads);
    }

    [Fact]
    public async Task QueuedTicksRespectNavigationCancellationDialogsAndInFlightLoads()
    {
        var pending = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var page = new Page { Load = () => pending.Task };
        await page.PollOnceAsync(default);
        page.Connected = true;
        await page.PollOnceAsync(new CancellationToken(canceled: true));
        page.Editing = true;
        await page.PollOnceAsync(default);
        Assert.Equal(0, page.Loads);

        page.Editing = false;
        var active = page.PollOnceAsync(default);
        Assert.True(page.IsLoading);
        var overlap = page.PollOnceAsync(default);
        Assert.True(overlap.IsCompletedSuccessfully);
        pending.SetResult();
        await active;
        Assert.False(page.IsLoading);
        Assert.Equal(1, page.Loads);
    }

    [Fact]
    public void NavigationRefreshesConnectedPagesEvenWhenPollingIsOff()
    {
        var page = new Page();
        page.ToggleAutoRefreshCommand.Execute(null);
        Assert.False(page.AutoRefresh);
        page.OnNavigatedTo();
        Assert.Equal(0, page.Clears);
        page.OnNavigatedFrom();

        page.Connected = true;
        page.OnNavigatedTo();
        Assert.Equal(1, page.Loads);
        page.OnNavigatedFrom();
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task AnOlderRefreshCannotReplaceNewerDataOrErrors(bool failOld)
    {
        var first = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var page = new Page { Connected = true, Load = () => first.Task };
        var older = page.RefreshAsync();
        page.Load = () => Task.CompletedTask;
        await page.RefreshAsync();
        Assert.Equal(2, page.Displayed);

        if (failOld) first.SetException(new IOException("obsolete"));
        else first.SetResult();
        await older;
        Assert.Equal(2, page.Displayed);
        Assert.Null(page.ErrorMessage);
        Assert.False(page.IsLoading);
    }

    [Fact]
    public async Task EndingAnOlderRefreshDoesNotAllowTheTimerToStartAThird()
    {
        var first = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var second = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var page = new Page { Connected = true, Load = () => first.Task };
        var older = page.PollOnceAsync(default);
        page.Load = () => second.Task;
        var current = page.RefreshAsync();
        first.SetResult();
        await older;
        Assert.True(page.IsLoading);
        Assert.True(page.PollOnceAsync(default).IsCompletedSuccessfully);
        Assert.Equal(2, page.Loads);
        second.SetException(new IOException("current"));
        await current;
        Assert.Contains("current", page.ErrorMessage);
        Assert.False(page.IsLoading);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task DataReceivedAfterDisconnectStaysCleared(bool refreshAgain)
    {
        var pending = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var page = new Page { Connected = true, Load = () => pending.Task };
        var read = page.RefreshAsync();
        page.Connected = false;
        if (refreshAgain) await page.RefreshAsync();
        pending.SetResult();
        await read;
        Assert.Equal(0, page.Displayed);
        Assert.False(page.IsLoading);
        Assert.False(page.IsReady);
        Assert.Equal(AdminReadyState.Disconnected, page.ReadyState);
        Assert.Equal(1, page.Clears);
    }
}
