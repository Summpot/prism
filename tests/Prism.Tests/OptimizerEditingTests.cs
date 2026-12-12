using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class OptimizerEditingTests
{
    private sealed class Tick(Action callback, TimeSpan delay) : IDisposable
    {
        public TimeSpan Delay { get; } = delay;
        public bool Cancelled { get; private set; }
        public void Dispose() => Cancelled = true;
        public void Fire()
        {
            if (Cancelled) return;
            Dispose();
            callback();
        }
    }

    private readonly RecordingConfigStore _store = new();
    private readonly List<Tick> _ticks = [];
    private readonly ClientOptimizerViewModel _page;

    public OptimizerEditingTests()
    {
        _page = new(_store, (callback, delay) =>
        {
            var tick = new Tick(callback, delay);
            _ticks.Add(tick);
            return tick;
        });
    }

    private void Advance(int ms)
    {
        foreach (var tick in _ticks.Where(t => t.Delay == TimeSpan.FromMilliseconds(ms)).ToArray())
            tick.Fire();
    }

    [Fact]
    public void ReloadSchedulesNoWriteAndUsesStoredValues()
    {
        _store.State = _store.State with { OptimizerEnabled = false, OptimizerZstdLevel = 19 };
        _page.OnNavigatedTo();
        Assert.False(_page.OptimizerEnabled);
        Assert.Equal(19, _page.OptimizerZstdLevel);
        Assert.Equal("custom", _page.ActivePreset);
        Assert.Empty(_ticks);
        Assert.Empty(_store.Changes);
    }

    [Fact]
    public void SlidersCoalesceOnlyEditedValuesFromTheBurst()
    {
        _page.OptimizerFlushIntervalMs = 22;
        _page.OptimizerZstdLevel = 4;
        _page.OptimizerFlushIntervalMs = 23;
        Assert.Empty(_store.Changes);
        Assert.Equal("custom", _page.ActivePreset);
        Advance(300);
        Assert.Equal(new SaveConfigRequest(null, ClientConfigChanges.Empty with
        {
            OptimizerFlushIntervalMs = 23, OptimizerZstdLevel = 4
        }), Assert.Single(_store.Changes));
        Assert.Equal(1, _store.Reads);
    }

    [Fact]
    public void LevelButtonIncludesEarlierEditsWithoutSavingTwice()
    {
        _page.OptimizerAdaptiveFlush = false;
        _page.SetLevel("9");
        Assert.True(_page.SavedNotice);
        Assert.Single(_store.Changes);
        Advance(300);
        Assert.Equal(new SaveConfigRequest(null, ClientConfigChanges.Empty with
        {
            OptimizerZstdLevel = 9, OptimizerAdaptiveFlush = false
        }), Assert.Single(_store.Changes));
    }

    [Fact]
    public void PresetSupersedesPendingSliderAndResetsAllTuningFieldsTogether()
    {
        _page.OptimizerEnabled = false;
        _page.OptimizerBufferThreshold = 8192;
        _page.ApplyPreset("gaming");
        Assert.Equal("gaming", _page.ActivePreset);
        Assert.True(_page.OptimizerEnabled);
        Advance(300);
        Assert.Equal(new SaveConfigRequest(null, ClientConfigChanges.Empty with
        {
            OptimizerEnabled = true, OptimizerZstdLevel = 1, OptimizerAdaptiveFlush = false,
            OptimizerFlushIntervalMs = 5, OptimizerBufferThreshold = 16384
        }), Assert.Single(_store.Changes));
    }

    [Fact]
    public void LeavingCommitsThePendingEditBeforeAnotherLoad()
    {
        _page.OptimizerEnabled = false;
        _page.OnNavigatedFrom();
        Assert.Equal(new SaveConfigRequest(null, ClientConfigChanges.Empty with { OptimizerEnabled = false }),
            Assert.Single(_store.Changes));

        _store.State = _store.State with { OptimizerEnabled = true, OptimizerZstdLevel = 17 };
        _page.OnNavigatedTo();
        Advance(300);
        Assert.Single(_store.Changes);
        Assert.True(_page.OptimizerEnabled);
        Assert.Equal(17, _page.OptimizerZstdLevel);
    }

    [Fact]
    public void EarlierNoticeCannotHideANewerSave()
    {
        _page.SetLevel(9);
        var first = Assert.Single(_ticks, t => t.Delay == TimeSpan.FromSeconds(2));
        _page.ResetDefaults();
        Assert.Equal("balanced", _page.ActivePreset);
        first.Fire();
        Assert.True(_page.SavedNotice);
        Advance(2000);
        Assert.False(_page.SavedNotice);
    }
}
