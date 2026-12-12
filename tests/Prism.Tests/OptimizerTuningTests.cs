using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class OptimizerTuningTests
{
    [Theory]
    [InlineData("gaming", 1, false, 5, 16384)]
    [InlineData("low_latency", 1, true, 10, 32768)]
    [InlineData("balanced", 3, true, 20, 65536)]
    [InlineData("max_compression", 9, true, 50, 131072)]
    public void PresetsRoundTrip(string name, int level, bool adaptive, int interval, int threshold)
    {
        Assert.True(OptimizerTuning.TryGet(name.ToUpperInvariant(), out var tuning));
        Assert.Equal(new OptimizerTuning(level, adaptive, interval, threshold), tuning);
        Assert.Equal(name, tuning.PresetName());
        Assert.Equal("custom", (tuning with { FlushIntervalMs = interval + 1 }).PresetName());
    }

    [Fact]
    public void DefaultsAreBalancedAndCustomIsNotAnApplicablePreset()
    {
        Assert.Equal("balanced", OptimizerTuning.Default.PresetName());
        Assert.False(OptimizerTuning.TryGet("custom", out _));
    }
}
