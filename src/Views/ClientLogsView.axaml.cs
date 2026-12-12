using System.Collections.Specialized;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Interactivity;
using Avalonia.Threading;
using Prism.ViewModels;

namespace Prism.Views;

public partial class ClientLogsView : UserControl
{
    private ClientLogsViewModel? _currentVm;
    private DispatcherOperation? _pendingScroll;

    public ClientLogsView()
    {
        InitializeComponent();
        LogsList.AddHandler(ScrollViewer.ScrollChangedEvent, OnLogsScrollChanged,
            RoutingStrategies.Bubble, handledEventsToo: true);
    }

    private void OnLogsScrollChanged(object? sender, ScrollChangedEventArgs e)
    {
        if (e.Source is ScrollViewer sv && _currentVm != null)
        {
            double remaining = sv.Extent.Height - (sv.Offset.Y + sv.Viewport.Height);
            _currentVm.IsAtBottom = remaining <= 24 || sv.Extent.Height <= sv.Viewport.Height;
        }
    }

    private void OnScrollToBottomRequested() => QueueScroll(requested: true);

    private void OnFilteredLogsChanged(object? sender, NotifyCollectionChangedEventArgs e) =>
        QueueScroll(requested: false);

    private void QueueScroll(bool requested)
    {
        if (_currentVm is not { } vm || vm.FilteredLogs.Count == 0) return;
        if (!requested && (!vm.AutoScroll || _pendingScroll != null)) return;

        // One poll can add and evict hundreds of rows. Keep one scroll and let
        // an explicit request take priority over following new entries.
        _pendingScroll?.Abort();
        _pendingScroll = Dispatcher.UIThread.InvokeAsync(() =>
        {
            _pendingScroll = null;
            if ((requested || vm.AutoScroll) && vm.FilteredLogs.Count > 0)
                LogsList.ScrollIntoView(vm.FilteredLogs.Count - 1);
        });
    }

    private void SetViewModel(ClientLogsViewModel? vm)
    {
        if (ReferenceEquals(_currentVm, vm)) return;
        _pendingScroll?.Abort();
        _pendingScroll = null;
        if (_currentVm != null)
        {
            _currentVm.FilteredLogs.CollectionChanged -= OnFilteredLogsChanged;
            _currentVm.ScrollToBottomRequested -= OnScrollToBottomRequested;
        }

        _currentVm = vm;
        if (vm != null)
        {
            vm.FilteredLogs.CollectionChanged += OnFilteredLogsChanged;
            vm.ScrollToBottomRequested += OnScrollToBottomRequested;
        }
    }

    private void OnDataContextChanged(object? sender, EventArgs e) =>
        SetViewModel(DataContext as ClientLogsViewModel);

    protected override void OnAttachedToVisualTree(VisualTreeAttachmentEventArgs e)
    {
        base.OnAttachedToVisualTree(e);
        DataContextChanged += OnDataContextChanged;
        SetViewModel(DataContext as ClientLogsViewModel);
    }

    protected override void OnDetachedFromVisualTree(VisualTreeAttachmentEventArgs e)
    {
        DataContextChanged -= OnDataContextChanged;
        SetViewModel(null);
        base.OnDetachedFromVisualTree(e);
    }
}
