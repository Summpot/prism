using Prism.Native;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

public class TrafficTotalsTests
{
    private static ClientStatusResponse Sample(bool running, CumulativeStats? history)
    {
        var quantiles = new DirectionQuantiles(0, 0, 0, 0);
        var direction = new DirectionStatsSnapshotFfi(0, 0, 0, 0, 0, 0, 0, 0, 0, quantiles, quantiles);
        var stats = new ClientOptimizerStats(
            100, 90, 10, .1, 0, 0, 0, 0, 0, false, 0, 0, 0, 0, 0, direction, direction);
        return new ClientStatusResponse(running, "", "", "", null, "", false, [], stats, null, history);
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public void OverviewRetainsTheHistoricalRatioAndIncludesTheLatestSample(bool running)
    {
        var status = Sample(running, new CumulativeStats(100, 50, 50, .5, 3, null));
        Assert.Equal(new TrafficTotals(200, 140, 4, .5), TrafficTotals.ForOverview(status));
        var expected = running
            ? new TrafficTotals(200, 140, 4, .3)
            : new TrafficTotals(100, 50, 3, .5);
        Assert.Equal(expected, TrafficTotals.ForTraffic(status));
    }

    [Fact]
    public void MissingHistoryFallsBackToSessionOnlyOnOverview()
    {
        var status = Sample(true, null);
        Assert.Null(TrafficTotals.ForOverview(status));
        Assert.Equal(new TrafficTotals(100, 90, 1, .1), TrafficTotals.ForTraffic(status));
        Assert.Equal(default, TrafficTotals.ForTraffic(null));
    }

    [Theory]
    [InlineData(0, 0)]
    [InlineData(20, 30)]
    public void ExpansionDoesNotUnderflowOrProduceNegativeSavings(int raw, int wire)
    {
        var status = Sample(false, new CumulativeStats((ulong)raw, (ulong)wire, 0, .9, 1, null));
        var total = TrafficTotals.ForTraffic(status);
        Assert.Equal(0UL, total.SavedBytes);
        Assert.Equal(0d, total.SavedRatio);
    }
}
