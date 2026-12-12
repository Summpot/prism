using Prism.Native;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class LogWindowTests
{
    private static ClientLogEntry Row(string message, string level = "INFO", string target = "client") =>
        new("06:30:00.111", level, target, message);

    [Theory]
    [InlineData("a", "aa", "aa")]
    [InlineData("ab", "abxb", "abxb")]
    [InlineData("ab", "bxb", "abxb")]
    [InlineData("baa", "aax", "baax")]
    [InlineData("ab", "xb", "xb")]
    [InlineData("ab", "xy", "xy")]
    [InlineData("ab", "", "")]
    public void RepeatedMessagesReuseOnlyTheLongestOverlap(string first, string next, string expected)
    {
        static ClientLogEntry[] Page(string messages) => messages.Select(c => Row(c.ToString())).ToArray();
        var window = new LogWindow();
        window.Update(Page(first), "ALL", "");
        window.Update(Page(next), "ALL", "");
        Assert.Equal(Page(expected), window.Entries);
    }

    [Fact]
    public void LevelIsPartOfRowIdentityEvenAtTheSameMillisecond()
    {
        var window = new LogWindow();
        window.Update([Row("a")], "ALL", "");
        window.Update([Row("a"), Row("a", "WARN")], "ALL", "");
        Assert.Equal(["INFO", "WARN"], window.Entries.Select(e => e.Level));
        window.Update([Row("a", "ERROR")], "ALL", "");
        Assert.Equal("ERROR", Assert.Single(window.Entries).Level);
    }

    [Fact]
    public void EqualPageDoesNotRecreateRowsOrRaiseChangeEvents()
    {
        var window = new LogWindow();
        var original = Row("a");
        window.Update([original, Row("b")], "ALL", "");
        var changes = 0;
        window.Entries.CollectionChanged += (_, _) => changes++;
        window.Update([Row("a"), Row("b")], "ALL", "");
        Assert.Equal(0, changes);
        Assert.Same(original, window.Entries[0]);
        window.Update([Row("b"), Row("c")], "ALL", "");
        Assert.Equal(1, changes);
    }

    [Fact]
    public void FilterAndSearchChangesRebuildFromTheCurrentPage()
    {
        var window = new LogWindow();
        var a = Row("a", "WARN");
        var b = Row("b", "INFO", "server");
        var c = Row("c", "WARN", "server");
        window.Update([a, b], "ALL", "");
        window.Update([b, c], "ALL", "");
        Assert.Equal([a, b, c], window.Entries);
        window.Update([b, c], "ALL", "SERVER");
        Assert.Equal([b, c], window.Entries);
        window.Update([b, c], "warn", "SERVER");
        Assert.Equal([c], window.Entries);
        window.Update([a, b, c], "ALL", "wArN");
        Assert.Equal([a, c], window.Entries);
        window.Update([a, b, c], "INFO", "B");
        Assert.Equal([b], window.Entries);
        window.Update([a, b, c], "ALL", "  ");
        Assert.Equal([a, b, c], window.Entries);
    }

    [Fact]
    public void HistoryKeepsUpToFourHundredVisibleRowsAcrossTwoHundredRowPolls()
    {
        var window = new LogWindow();
        var rows = Enumerable.Range(0, 525).Select(i => Row(i.ToString())).ToArray();
        for (int end = 200; end <= rows.Length; end += 25)
            window.Update(rows[(end - 200)..end], "ALL", "");
        Assert.Equal(rows[^400..], window.Entries);
    }
}
