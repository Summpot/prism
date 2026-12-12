using Prism.Native;
using Prism.Services;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class NativeMonitorTests
{
    private static ClientStatusResponse Status(bool running)
    {
        var times = new DirectionQuantiles(0, 0, 0, 0);
        var direction = new DirectionStatsSnapshotFfi(0, 0, 0, 0, 0, 0, 0, 0, 0, times, times);
        var stats = new ClientOptimizerStats(0, 0, 0, 0, 0, 0, 0, 0, 0, false, 0, 0, 0, 0, 0, direction, direction);
        return new(running, "", "", "tcp", null, "", false, [], stats, null, null);
    }

    private static ClientLogEntry Entry(string text) => new("00:00", "INFO", "test", text);

    [Fact]
    public async Task ManualStatusReadsPopulateTheCacheAndOnlyPollsPublish()
    {
        var snapshot = Status(true);
        var client = new NativeClientService(() => Task.FromResult(snapshot),
            _ => Task.FromResult<List<ClientLogEntry>>([]), () => Task.CompletedTask);
        var updates = new List<ClientStatusResponse>();
        client.StatusUpdated += updates.Add;

        Assert.Same(snapshot, await client.GetStatusAsync());
        Assert.Same(snapshot, client.CurrentStatus);
        Assert.Empty(updates);
        await client.PollAsync();
        snapshot = Status(false);
        await client.PollAsync();
        Assert.Equal([true, false], updates.Select(status => status.Running));
        Assert.Same(snapshot, client.CurrentStatus);
        Assert.Equal(0UL, client.UptimeSeconds);
    }

    [Fact]
    public async Task LogSubscriptionPopulatesEmptyCacheAndClearNotifiesWithTheSameList()
    {
        var limits = new List<uint?>();
        var cleared = false;
        var client = new NativeClientService(
            () => Task.FromResult(Status(false)),
            limit =>
            {
                limits.Add(limit);
                return Task.FromResult<List<ClientLogEntry>>([Entry("hello")]);
            },
            () =>
            {
                cleared = true;
                return Task.CompletedTask;
            });

        await client.PollAsync();
        Assert.Empty(limits);
        var events = new List<int>();
        client.LogsUpdated += logs => events.Add(logs.Count);
        await client.PollAsync();
        var cached = client.CurrentLogs;
        Assert.Equal("hello", Assert.Single(cached).Message);
        await client.GetLogsAsync(4);
        await client.GetLogsAsync(null);
        Assert.Equal(new uint?[] { 200, 4, null }, limits);
        Assert.Equal([1], events);

        await client.ClearLogsAsync();
        Assert.True(cleared);
        Assert.Same(cached, client.CurrentLogs);
        Assert.Empty(cached);
        Assert.Equal([1, 0], events);
    }

    [Fact]
    public async Task SourceFailuresStayVisibleToDirectRequestsAndDoNotTerminatePolling()
    {
        var failed = true;
        var client = new NativeClientService(
            () => failed ? Task.FromException<ClientStatusResponse>(new IOException()) : Task.FromResult(Status(false)),
            _ => Task.FromException<List<ClientLogEntry>>(new IOException()),
            () => Task.FromException(new IOException()));

        await client.PollAsync();
        await client.RefreshLogsAsync();
        Assert.Null(client.CurrentStatus);
        await Assert.ThrowsAsync<IOException>(client.GetStatusAsync);
        await Assert.ThrowsAsync<IOException>(() => client.GetLogsAsync());
        await Assert.ThrowsAsync<IOException>(client.ClearLogsAsync);
        failed = false;
        await client.PollAsync();
        Assert.False(client.CurrentStatus!.Running);
    }
}
