using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

public class SessionRefreshTests
{
    private static readonly DateTime Start = new(2026, 1, 1, 0, 0, 0, DateTimeKind.Utc);

    [Fact]
    public void FirstRunningStatusAndRestartRefreshImmediately()
    {
        var schedule = new SessionRefreshSchedule();
        Assert.False(schedule.OnStatus(false, false, null, Start));
        Assert.True(schedule.OnStatus(true, false, null, Start));
        Assert.False(schedule.OnStatus(true, false, null, Start));
        Assert.False(schedule.OnStatus(false, false, "unavailable", Start));
        Assert.True(schedule.OnStatus(true, true, null, Start));
    }

    [Fact]
    public void TokenReconnectCanRefreshWithoutAnInterveningStoppedStatus()
    {
        var schedule = new SessionRefreshSchedule();
        Assert.True(schedule.OnStatus(true, false, null, Start));
        schedule.Reset();
        Assert.True(schedule.OnStatus(true, true, null, Start));
        Assert.False(schedule.OnStatus(true, true, null, Start));
    }

    [Theory]
    [InlineData(false, "network", 3)]
    [InlineData(false, "", 30)]
    [InlineData(false, "  ", 30)]
    [InlineData(false, null, 30)]
    [InlineData(true, "network", 30)]
    public void OnlyUnauthenticatedProviderFailuresHaveAShortRetry(
        bool authenticated, string? error, int seconds)
    {
        var schedule = new SessionRefreshSchedule();
        Assert.True(schedule.OnStatus(true, authenticated, error, Start));
        var boundary = Start.AddSeconds(seconds);
        Assert.False(schedule.OnStatus(true, authenticated, error, boundary));
        Assert.True(schedule.OnStatus(true, authenticated, error, boundary.AddMilliseconds(1)));
        Assert.False(schedule.OnStatus(true, authenticated, error, boundary.AddSeconds(1)));
    }
}
