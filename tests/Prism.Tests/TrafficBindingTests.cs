using Avalonia.Controls;
using Avalonia.Threading;
using Avalonia.VisualTree;
using Prism.Services;
using Prism.ViewModels;
using Prism.Views;
using Xunit;

namespace Prism.Tests;

[Collection(nameof(HeadlessViews))]
[Trait("Category", "Contract")]
public class TrafficBindingTests
{
    [Fact]
    public Task BothTrafficPagesRenderEachDirectionAndTrackChanges() =>
        HeadlessViews.RunAsync(() =>
        {
            var native = new NativeClientService(() => throw new NotSupportedException(),
                _ => throw new NotSupportedException(), () => throw new NotSupportedException());
            var client = new ClientTrafficViewModel(native)
            {
                HasTrafficData = true, ShowEmptyState = false, IsConnected = true
            };
            Check(new ClientTrafficView(), client);
            var admin = new AdminApiClient(() => null, _ => throw new NotSupportedException());
            Check(new AdminTrafficView(), new AdminTrafficViewModel(admin) { IsReady = true });
        });

    private static void Check(UserControl view, ViewModelBase page)
    {
        view.DataContext = page;
        var window = new Window { Width = 1200, Height = 1200, Content = view };
        try
        {
            window.Show();
            var fields = TrafficDirectionTests.DirectionFields(page);
            Assert.NotEmpty(fields);
            foreach (var suffix in new[] { "1", "2" })
            {
                foreach (var field in fields) field.SetValue(page, field.Name + suffix);
                Dispatcher.UIThread.RunJobs();
                window.UpdateLayout();
                var text = view.GetVisualDescendants().OfType<TextBlock>()
                    .Where(label => label.IsEffectivelyVisible).Select(label => label.Text).ToList();
                foreach (var field in fields)
                {
                    var expected = field.Name + suffix;
                    Assert.Contains(expected, text);
                    Assert.Single(text, value => value == expected);
                }
            }
        }
        finally
        {
            window.Close();
        }
    }
}
