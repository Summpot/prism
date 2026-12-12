using System.Globalization;
using Avalonia.Controls.Primitives;
using Avalonia.Data.Converters;
using Avalonia.Media;
using Prism.Common;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class LogDisplayTests
{
    private static object? Convert(IValueConverter converter, object input) =>
        converter.Convert(input, typeof(object), null, CultureInfo.InvariantCulture);

    [Theory]
    [InlineData(true, TextWrapping.Wrap, ScrollBarVisibility.Disabled)]
    [InlineData(false, TextWrapping.NoWrap, ScrollBarVisibility.Auto)]
    public void WrapAndHorizontalScrollChangeTogether(bool wrap, TextWrapping text, ScrollBarVisibility scroll)
    {
        Assert.Equal(text, Convert(Converters.BoolToTextWrapping, wrap));
        Assert.Equal(scroll, Convert(Converters.BoolToHorizontalScrollBarVisibility, wrap));
    }

    [Theory]
    [InlineData("ERROR", "#ef4444", "#23ef4444")]
    [InlineData("Warn", "#f59e0b", "#23f59e0b")]
    [InlineData("debug", "#6b7280", "#196b7280")]
    [InlineData("INFO", "#10b981", "#2310b981")]
    [InlineData("custom", "#10b981", "#2310b981")]
    public void LevelBadgeFallbackUsesMatchingColors(string level, string text, string background)
    {
        var fg = Convert(Converters.LogLevelToBrush, level);
        var bg = Convert(Converters.LogLevelToBackgroundBrush, level);
        Assert.Equal(Color.Parse(text), Assert.IsAssignableFrom<ISolidColorBrush>(fg).Color);
        Assert.Equal(Color.Parse(background), Assert.IsAssignableFrom<ISolidColorBrush>(bg).Color);
    }

    [Theory]
    [InlineData("2026-03-01T00:01:02.444Z", "[00:01:02]")]
    [InlineData(" 2026-03-01 23:15:16+00:00 ", "[23:15:16]")]
    [InlineData("07:08:09", "[07:08:09]")]
    [InlineData("", "")]
    public void TimeShowsSecondsWithoutChangingZones(string value, string display) =>
        Assert.Equal(display, Convert(Converters.TimestampToTimeStr, value));

    [Theory]
    [InlineData("prism_native::prism::test", "test:")]
    [InlineData(" PRISM::tunnel::client::session ", "client::session:")]
    [InlineData("other::a::b", "a::b:")]
    [InlineData("prism_native::", "")]
    [InlineData(" ", "")]
    public void TargetKeepsAtMostTheLastTwoSegments(string value, string display) =>
        Assert.Equal(display, Convert(Converters.LogTargetToShortStr, value));
}
