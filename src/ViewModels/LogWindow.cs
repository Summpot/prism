using System.Collections.ObjectModel;
using Prism.Native;

namespace Prism.ViewModels;

internal sealed class LogWindow
{
    private const int Capacity = 400;
    private string _level = "";
    private string _search = "";

    internal ObservableCollection<ClientLogEntry> Entries { get; } = new();

    internal void Update(IReadOnlyList<ClientLogEntry> page, string level, string search)
    {
        var filtered = Filter(page, level, search);
        var overlap = _level == level && _search == search ? Overlap(filtered) : 0;
        _level = level;
        _search = search;

        if (overlap == 0) Entries.Clear();
        for (var i = overlap; i < filtered.Count; i++)
            Entries.Add(filtered[i]);
        while (Entries.Count > Capacity) Entries.RemoveAt(0);
    }

    // Polls return the newest rows in order. A timestamp can contain multiple
    // identical events. Reuse only a full suffix that starts the next page.
    private int Overlap(IReadOnlyList<ClientLogEntry> page)
    {
        for (var length = Math.Min(Entries.Count, page.Count); length > 0; length--)
        {
            if (Entries[^1] != page[length - 1]) continue;

            var start = Entries.Count - length;
            var i = 0;
            while (i < length && Entries[start + i] == page[i]) i++;
            if (i == length) return length;
        }
        return 0;
    }

    private static IReadOnlyList<ClientLogEntry> Filter(
        IReadOnlyList<ClientLogEntry> page, string level, string search)
    {
        var allLevels = level == "ALL";
        var allText = string.IsNullOrWhiteSpace(search);
        if (allLevels && allText) return page;

        const StringComparison comparison = StringComparison.OrdinalIgnoreCase;
        return page.Where(row =>
            (allLevels || string.Equals(row.Level, level, comparison)) &&
            (allText || row.Message.Contains(search, comparison) ||
             row.Target.Contains(search, comparison) || row.Level.Contains(search, comparison))).ToList();
    }
}
