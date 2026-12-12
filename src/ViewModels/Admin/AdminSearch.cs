namespace Prism.ViewModels;

// An empty filter shows every row. A missing label cannot match a nonempty
// filter but must not prevent a match in another column.
internal readonly struct AdminSearch(string? input)
{
    private readonly string _query = input?.Trim() ?? "";

    internal bool Matches(string? value) =>
        _query.Length == 0 || value?.Contains(_query, StringComparison.OrdinalIgnoreCase) == true;
}
