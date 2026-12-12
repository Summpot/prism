namespace Prism.ViewModels;

// Enabling the optimizer is independent of the selected tuning.
internal readonly record struct OptimizerTuning(
    int ZstdLevel,
    bool AdaptiveFlush,
    int FlushIntervalMs,
    int BufferThreshold)
{
    public const string DefaultPreset = "balanced";

    private static readonly Dictionary<string, OptimizerTuning> Presets = new(StringComparer.OrdinalIgnoreCase)
    {
        ["gaming"] = new(1, false, 5, 16 * 1024),
        ["low_latency"] = new(1, true, 10, 32 * 1024),
        [DefaultPreset] = new(3, true, 20, 64 * 1024),
        ["max_compression"] = new(9, true, 50, 128 * 1024)
    };

    public static OptimizerTuning Default => Presets[DefaultPreset];

    public static bool TryGet(string name, out OptimizerTuning tuning) =>
        Presets.TryGetValue(name, out tuning);

    public string PresetName()
    {
        foreach (var (name, tuning) in Presets)
            if (tuning == this) return name;
        return "custom";
    }
}
