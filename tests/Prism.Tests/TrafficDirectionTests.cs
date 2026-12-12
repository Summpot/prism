using Prism.Native;
using Prism.Services;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class TrafficDirectionTests
{
    private sealed class Traffic(AdminApiClient api) : AdminTrafficViewModel(api)
    {
        protected override bool IsConnected => true;
    }

    private static ClientStatusResponse Sample(ulong number)
    {
        static DirectionQuantiles Times(ulong first) => new(first, first + 1, first + 2, first + 3);
        static DirectionStatsSnapshotFfi Direction(ulong value) =>
            new(1024, 64, 960, .25, value, 0, 0, 0, 0, Times(value), Times(value + 10));
        var stats = new ClientOptimizerStats(
            0, 0, 0, 0, 0, 0, 0, 0, 0, false, 0, 0, 0, 0, 0, Direction(number), Direction(number + 20));
        return new ClientStatusResponse(true, "", "", "tcp", null, "", false, [], stats, null, null);
    }

    [Fact]
    public async Task LocalCardsKeepMicrosecondsAndAllQuantilesInDirectionOrder()
    {
        ulong number = 1;
        var client = new NativeClientService(() => Task.FromResult(Sample(number)),
            _ => throw new NotSupportedException(), () => throw new NotSupportedException());
        var vm = new ClientTrafficViewModel(client);
        Assert.Equal("0µs", vm.UplinkBatchingP50);
        Assert.Equal("0.0%", vm.DownlinkSavedRatio);
        await client.PollAsync();
        Assert.Equal("1 KB → 64 B", vm.UplinkRawWireText);
        Assert.Equal("1 KB → 64 B", vm.DownlinkRawWireText);
        Assert.Equal("25%", vm.UplinkSavedRatio);
        Assert.Equal("25%", vm.DownlinkSavedRatio);
        Assert.Equal("1", vm.UplinkBatches);
        Assert.Equal("21", vm.DownlinkBatches);
        Assert.Equal(["1µs", "2µs", "3µs", "4µs"],
            new[] { vm.UplinkBatchingP50, vm.UplinkBatchingP90, vm.UplinkBatchingP99, vm.UplinkBatchingMax });
        Assert.Equal(["11µs", "12µs", "13µs", "14µs"],
            new[] { vm.UplinkCompP50, vm.UplinkCompP90, vm.UplinkCompP99, vm.UplinkCompMax });
        Assert.Equal(["21µs", "22µs", "23µs", "24µs"],
            new[] { vm.DownlinkBatchingP50, vm.DownlinkBatchingP90, vm.DownlinkBatchingP99, vm.DownlinkBatchingMax });
        Assert.Equal(["31µs", "32µs", "33µs", "34µs"],
            new[] { vm.DownlinkCompP50, vm.DownlinkCompP90, vm.DownlinkCompP99, vm.DownlinkCompMax });
        number = 101;
        await client.PollAsync();
        Assert.Equal("101µs", vm.UplinkBatchingP50);
        Assert.Equal("134µs", vm.DownlinkCompMax);
    }

    [Fact]
    public async Task RemoteCardsKeepMillisecondsAndDistinguishMissingQuantilesFromAbsentDirections()
    {
        string stats = """
            {"global":{
                "uplink":{"raw_bytes":1024,"wire_bytes":64,"saved_ratio":0.25,
                    "compression_time":{"p50_us":1200,"p90_us":2300,"p99_us":3400,"max_us":4500},
                    "batching_delay":{"p50_us":1500,"p99_us":3600}},
                "downlink":{"raw_bytes":1024,"wire_bytes":1024}}}
            """;
        var vm = new Traffic(new AdminApiClient(() => null, request => Task.FromResult(
            new AdminRpcResponse(true, 200, request.Method == "optimizer_stats" ? stats : "[]", new(), null, null))));
        Assert.Equal("0 ms", vm.DownlinkP50);
        await vm.RefreshAsync();
        Assert.Null(vm.ErrorMessage);
        Assert.Equal("1 KB / 64 B (25%)", vm.UplinkRawWire);
        Assert.Equal("1 KB / 1 KB (0%)", vm.DownlinkRawWire);
        Assert.Equal([$"{1.2} ms", $"{2.3} ms", $"{3.4} ms", $"{4.5} ms"],
            new[] { vm.UplinkP50, vm.UplinkP90, vm.UplinkP99, vm.UplinkMax });
        Assert.Equal($"{1.5} / {3.6} ms", vm.UplinkBatching);
        Assert.Equal(" ms", vm.DownlinkP50);
        Assert.Equal("—", vm.DownlinkBatching);
        stats = """{"global":{"downlink":{"compression_time":{"max_us":5500}}}}""";
        await vm.RefreshAsync();
        Assert.Equal($"{4.5} ms", vm.UplinkMax);
        Assert.Equal($"{5.5} ms", vm.DownlinkMax);
    }

    [Fact]
    public void ExistingFlatPropertiesStillNotifyOnceAroundEachChangedValue()
    {
        var client = new NativeClientService(() => throw new NotSupportedException(),
            _ => throw new NotSupportedException(), () => throw new NotSupportedException());
        Check(new ClientTrafficViewModel(client), 22);
        Check(new Traffic(new AdminApiClient(() => null, _ => throw new NotSupportedException())), 12);
    }

    internal static System.Reflection.PropertyInfo[] DirectionFields(ViewModelBase page) =>
        page.GetType().GetProperties().Where(p => p.PropertyType == typeof(string) &&
            (p.Name.StartsWith("Uplink", StringComparison.Ordinal) ||
             p.Name.StartsWith("Downlink", StringComparison.Ordinal))).ToArray();

    private static void Check(ViewModelBase page, int count)
    {
        var changes = new List<string>();
        page.PropertyChanging += (_, e) => changes.Add("before " + e.PropertyName);
        page.PropertyChanged += (_, e) => changes.Add("after " + e.PropertyName);
        var fields = DirectionFields(page);
        Assert.Equal(count, fields.Length);
        foreach (var field in fields)
        {
            changes.Clear();
            field.SetValue(page, field.Name);
            field.SetValue(page, field.Name);
            Assert.Equal(field.Name, field.GetValue(page));
            Assert.Equal(["before " + field.Name, "after " + field.Name], changes);
        }
        foreach (var field in fields) Assert.Equal(field.Name, field.GetValue(page));
    }
}
