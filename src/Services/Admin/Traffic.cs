using System.Text.Json.Serialization;

namespace Prism.Services;

public class Quantiles
{
    [JsonPropertyName("p50_us")] public ulong P50Us { get; set; }
    [JsonPropertyName("p90_us")] public ulong P90Us { get; set; }
    [JsonPropertyName("p99_us")] public ulong P99Us { get; set; }
    [JsonPropertyName("max_us")] public ulong MaxUs { get; set; }
}

public class DirectionStatsSnapshot
{
    [JsonPropertyName("raw_bytes")] public ulong RawBytes { get; set; }
    [JsonPropertyName("wire_bytes")] public ulong WireBytes { get; set; }
    [JsonPropertyName("saved_bytes")] public ulong SavedBytes { get; set; }
    [JsonPropertyName("saved_ratio")] public double SavedRatio { get; set; }
    [JsonPropertyName("batches")] public ulong Batches { get; set; }
    [JsonPropertyName("batching_delay_us")] public ulong BatchingDelayUs { get; set; }
    [JsonPropertyName("compression_time_us")] public ulong CompressionTimeUs { get; set; }
    [JsonPropertyName("decompression_time_us")] public ulong DecompressionTimeUs { get; set; }
    [JsonPropertyName("link_rate_bps")] public double LinkRateBps { get; set; }
    [JsonPropertyName("batching_delay")] public Quantiles? BatchingDelay { get; set; }
    [JsonPropertyName("compression_time")] public Quantiles? CompressionTime { get; set; }
    [JsonPropertyName("window")] public WindowSnapshot? Window { get; set; }
}

public class WindowSnapshot
{
    [JsonPropertyName("window_ms")] public ulong WindowMs { get; set; }
    [JsonPropertyName("raw_bytes")] public ulong RawBytes { get; set; }
    [JsonPropertyName("wire_bytes")] public ulong WireBytes { get; set; }
    [JsonPropertyName("saved_bytes")] public ulong SavedBytes { get; set; }
    [JsonPropertyName("saved_ratio")] public double SavedRatio { get; set; }
    [JsonPropertyName("batches")] public ulong Batches { get; set; }
}

public class OptimizerStatsSnapshot
{
    [JsonPropertyName("raw_bytes")] public ulong RawBytes { get; set; }
    [JsonPropertyName("wire_bytes")] public ulong WireBytes { get; set; }
    [JsonPropertyName("saved_bytes")] public ulong SavedBytes { get; set; }
    [JsonPropertyName("saved_ratio")] public double SavedRatio { get; set; }
    [JsonPropertyName("urgent_batches")] public ulong UrgentBatches { get; set; }
    [JsonPropertyName("timer_batches")] public ulong TimerBatches { get; set; }
    [JsonPropertyName("threshold_batches")] public ulong ThresholdBatches { get; set; }
    [JsonPropertyName("link_rate_bps")] public double LinkRateBps { get; set; }
    [JsonPropertyName("link_rate_measured")] public bool LinkRateMeasured { get; set; }
    [JsonPropertyName("link_rate_bytes")] public ulong LinkRateBytes { get; set; }
    [JsonPropertyName("link_rate_busy_us")] public ulong LinkRateBusyUs { get; set; }
    [JsonPropertyName("batching_delay_us")] public ulong BatchingDelayUs { get; set; }
    [JsonPropertyName("compression_time_us")] public ulong CompressionTimeUs { get; set; }
    [JsonPropertyName("decompression_time_us")] public ulong DecompressionTimeUs { get; set; }
    [JsonPropertyName("uplink")] public DirectionStatsSnapshot? Uplink { get; set; }
    [JsonPropertyName("downlink")] public DirectionStatsSnapshot? Downlink { get; set; }
    [JsonPropertyName("window")] public WindowSnapshot? Window { get; set; }
}

public class AdminOptimizerOverviewResponse
{
    [JsonPropertyName("global")] public OptimizerStatsSnapshot Global { get; set; } = new();
    [JsonPropertyName("services")] public Dictionary<string, OptimizerStatsSnapshot> Services { get; set; } = new();
}

public partial class AdminApiClient
{
    public async Task<AdminOptimizerOverviewResponse> GetOptimizerStatsAsync()
    {
        return await InvokeControlRpcAsync("optimizer_stats", null, AdminJsonContext.Default.AdminOptimizerOverviewResponse);
    }
}
