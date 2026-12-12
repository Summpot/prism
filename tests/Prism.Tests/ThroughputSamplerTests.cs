using Prism.Services;
using Xunit;

namespace Prism.Tests;

public class ThroughputSamplerTests
{
    private static readonly DateTime Start = DateTime.UnixEpoch;

    [Fact]
    public void CountsDeltasOnlyForComparableSamples()
    {
        var samples = new ThroughputSampler(Start);
        Assert.Null(samples.Observe(Start.AddMilliseconds(100), 5));
        Assert.Equal(0UL, samples.Observe(Start.AddSeconds(1), 10));
        Assert.Null(samples.Observe(Start.AddMilliseconds(1050), 20));
        Assert.Equal(5UL, samples.Observe(Start.AddSeconds(3), 21));
        Assert.Equal(0UL, samples.Observe(Start.AddSeconds(4), 2));
        Assert.Null(samples.Observe(Start.AddSeconds(5), null));
        Assert.Equal(0UL, samples.Observe(Start.AddSeconds(6), 300));
        Assert.Equal([0UL, 5UL, 0UL, 0UL], samples.History);
    }

    [Fact]
    public void RetainsTheLastThirtySamples()
    {
        var samples = new ThroughputSampler(Start);
        for (ulong i = 1; i <= 32; i++)
            samples.Observe(Start.AddSeconds(i), i * i);
        Assert.Equal(30, samples.History.Count);
        Assert.Equal(5UL, samples.History[0]);
        Assert.Equal(63UL, samples.History[^1]);
    }
}
