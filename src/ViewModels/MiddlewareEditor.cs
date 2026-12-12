using Prism.Native;
using Prism.Services;

namespace Prism.ViewModels;

internal static class MiddlewareEditor
{
    // Callers decide when to clear their displayed catalog. Preserve listing
    // order and match the requested name without trimming it.
    internal static T? FillCatalog<T>(
        ICollection<T> rows, IEnumerable<T> items, string? preserveName, Func<T, string> name) where T : class
    {
        foreach (var item in items) rows.Add(item);
        return (!string.IsNullOrWhiteSpace(preserveName)
            ? rows.FirstOrDefault(item => string.Equals(name(item), preserveName, StringComparison.OrdinalIgnoreCase))
            : null) ?? rows.FirstOrDefault();
    }

    private readonly record struct Field(string Key, string Label, string Description, string Type, string Default);

    internal static bool Populate(ICollection<MiddlewareFieldViewModel> fields, MiddlewareItem item) =>
        Populate(fields, item.EffectiveConfig, item.Schema?.Fields.Select(f =>
            new Field(f.Key, f.Label, f.Description, f.FieldType, f.DefaultValue)));

    internal static bool Populate(ICollection<MiddlewareFieldViewModel> fields, AdminMiddlewareItem item) =>
        Populate(fields, item.EffectiveConfig, item.Schema?.Fields.Select(f =>
            new Field(f.Key, f.Label, f.Description, f.FieldType, f.DefaultValue?.ToString() ?? "")));

    private static bool Populate<T>(
        ICollection<MiddlewareFieldViewModel> fields,
        IReadOnlyDictionary<string, T> config,
        IEnumerable<Field>? schema)
    {
        // The enabled switch is independent of the schema and has its own control.
        foreach (var field in schema ?? [])
        {
            if (field.Key.Equals("enabled", StringComparison.OrdinalIgnoreCase)) continue;
            var value = config.TryGetValue(field.Key, out var current)
                ? current?.ToString() ?? ""
                : field.Default;
            fields.Add(MiddlewareFieldViewModel.Create(
                field.Key,
                string.IsNullOrWhiteSpace(field.Label) ? field.Key : field.Label,
                field.Description, field.Type, value, field.Default));
        }

        return !config.TryGetValue("enabled", out var enabled)
            || !string.Equals(enabled?.ToString(), "false", StringComparison.OrdinalIgnoreCase);
    }

    internal static Dictionary<string, string> ToConfig(IEnumerable<MiddlewareFieldViewModel> fields, bool enabled)
    {
        var config = fields.ToDictionary(f => f.Key, f => f.GetStringValue());
        config["enabled"] = enabled ? "true" : "false";
        return config;
    }
}
