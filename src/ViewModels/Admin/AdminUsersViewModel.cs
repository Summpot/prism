using System.Collections.ObjectModel;
using Avalonia;
using Avalonia.Input.Platform;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.I18n;
using Prism.Services;
using Prism.Views;
using ShadUI;

namespace Prism.ViewModels;

public class UserRowItem : ObservableObject
{
    public string Id { get; set; } = "";
    public string Username { get; set; } = "";

    private string _role = "member";
    public string Role
    {
        get => _role;
        set => SetProperty(ref _role, value);
    }

    public string GithubId { get; set; } = "";
    public string CreatedAt { get; set; } = "";
    public List<string> ServiceRules { get; set; } = new();
}

public class TokenRowItem : ObservableObject
{
    public string Id { get; set; } = "";
    public string Name { get; set; } = "";
    public string TokenType { get; set; } = "client";
    public string CreatedAt { get; set; } = "";
    public string ExpiresAt { get; set; } = "";
    public string LastUsed { get; set; } = "";
}

public sealed class TokenDialogContext
{
    public TokenDialogContext(AdminUsersViewModel owner) => Owner = owner;
    public AdminUsersViewModel Owner { get; }
}

public sealed class EditUserDialogContext
{
    public EditUserDialogContext(AdminUsersViewModel owner) => Owner = owner;
    public AdminUsersViewModel Owner { get; }
}

public partial class AdminUsersViewModel : ViewModelBase, INavigationAware
{
    private readonly AdminApiClient _api = AdminApiClient.Instance;
    private readonly NativeClientService _client = NativeClientService.Instance;

    private readonly List<UserRowItem> _allUsers = new();
    private readonly List<TokenRowItem> _allTokens = new();
    public ObservableCollection<UserRowItem> Users { get; } = new();
    public ObservableCollection<TokenRowItem> Tokens { get; } = new();

    [ObservableProperty] private string _searchQuery = "";
    [ObservableProperty] private string _sessionName = "";
    [ObservableProperty] private string _sessionDetail = "";
    [ObservableProperty] private bool _hasSession;
    [ObservableProperty] private bool _sessionIsAdmin;
    [ObservableProperty] private string _newTokenType = "client";
    public string[] TokenTypeValues { get; } = ["client", "connector", "admin"];

    private TokenDialogContext? _tokenDialog;
    private EditUserDialogContext? _editDialog;
    private static bool _dialogsRegistered;

    [ObservableProperty]
    private bool _isLoading;

    [ObservableProperty]
    private string? _errorMessage;

    [ObservableProperty]
    private AdminReadyState _readyState = AdminReadyState.Loading;

    [ObservableProperty]
    private bool _isReady;

    [ObservableProperty]
    private bool _autoRefresh = true;

    [ObservableProperty]
    private string _autoRefreshText = "";

    private CancellationTokenSource? _autoRefreshCts;

    [RelayCommand]
    public void GoToConnect() => NavigationService.Instance.NavigateTo("client.overview");

    [ObservableProperty]
    private bool _showTokenDialog;

    [ObservableProperty]
    private string _newTokenName = "";

    [ObservableProperty]
    private string _selectedUserId = "";

    [ObservableProperty]
    private int _selectedExpirationDays = 30;

    public static readonly int[] ExpirationOptions = [1, 7, 30, 90, 365];

    [ObservableProperty]
    private string? _createdRawToken;

    [ObservableProperty]
    private UserRowItem? _editingUser;

    [ObservableProperty]
    private string _editUserTitle = "";

    [ObservableProperty]
    private string _editRole = "member";

    [ObservableProperty]
    private string _editServiceRules = "";

    [ObservableProperty]
    private bool _showEditUserDialog;

    public static readonly string[] AvailableRoles = ["admin", "member", "disabled"];

    public AdminUsersViewModel()
    {
        EnsureDialogs();
        UpdateAutoRefreshText();
        _ = RefreshAsync();
    }

    private static void EnsureDialogs()
    {
        if (_dialogsRegistered) return;
        _dialogsRegistered = true;
        AppServices.DialogManager.Register<CreateTokenDialog, TokenDialogContext>();
        AppServices.DialogManager.Register<EditUserDialog, EditUserDialogContext>();
    }

    partial void OnSearchQueryChanged(string value) => ApplyUserFilter();

    public void OnNavigatedTo()
    {
        UpdateAutoRefreshText();
        if (_client.CurrentStatus?.Running == true)
        {
            _ = RefreshAsync();
        }
        if (AutoRefresh)
        {
            StartAutoRefresh();
        }
    }

    public void OnNavigatedFrom()
    {
        StopAutoRefresh();
    }

    partial void OnAutoRefreshChanged(bool value)
    {
        UpdateAutoRefreshText();
        if (value) StartAutoRefresh();
        else StopAutoRefresh();
    }

    protected override void OnLocaleChanged()
    {
        base.OnLocaleChanged();
        UpdateAutoRefreshText();
    }

    private void UpdateAutoRefreshText()
    {
        string stateStr = AutoRefresh
            ? Messages.AdminOn()
            : Messages.AdminOff();
        AutoRefreshText = Messages.AdminAutoRefresh(stateStr);
    }

    [RelayCommand]
    public void ToggleAutoRefresh() => AutoRefresh = !AutoRefresh;

    private void StartAutoRefresh()
    {
        AutoRefreshHelper.Stop(ref _autoRefreshCts);
        if (AutoRefresh)
        {
            _autoRefreshCts = AutoRefreshHelper.Start(RefreshAsync, TimeSpan.FromSeconds(5), () => _client.CurrentStatus?.Running == true && !IsLoading && !ShowEditUserDialog && !ShowTokenDialog);
        }
    }

    private void StopAutoRefresh() => AutoRefreshHelper.Stop(ref _autoRefreshCts);

    [RelayCommand]
    public async Task RefreshAsync()
    {
        if (_client.CurrentStatus?.Running != true)
        {
            ReadyState = AdminReadyState.Disconnected;
            IsReady = false;
            ErrorMessage = null;
            Users.Clear();
            Tokens.Clear();
            _allUsers.Clear();
            _allTokens.Clear();
            HasSession = false;
            return;
        }

        try
        {
            IsLoading = true;
            ErrorMessage = null;
            ReadyState = AdminReadyState.Ready;
            IsReady = true;

            var usersTask = _api.GetUsersAsync();
            var tokensTask = _api.GetTokensAsync();
            var sessionTask = _api.GetSessionAsync();

            await Task.WhenAll(usersTask, tokensTask, sessionTask);

            _allUsers.Clear();
            foreach (var u in await usersTask)
            {
                string created = u.CreatedAtUnixMs > 0
                    ? DateTimeOffset.FromUnixTimeMilliseconds(u.CreatedAtUnixMs).ToLocalTime().ToString("yyyy-MM-dd HH:mm")
                    : "";
                _allUsers.Add(new UserRowItem
                {
                    Id = u.Id,
                    Username = string.IsNullOrWhiteSpace(u.DisplayName) ? u.Username : $"{u.DisplayName} ({u.Username})",
                    Role = u.Role.ToUpperInvariant(),
                    GithubId = string.IsNullOrWhiteSpace(u.Id) ? u.Username : u.Id,
                    CreatedAt = created,
                    ServiceRules = u.ServiceRules ?? new List<string>()
                });
            }

            if (string.IsNullOrWhiteSpace(SelectedUserId) && _allUsers.Count > 0)
            {
                SelectedUserId = _allUsers[0].Id;
            }

            _allTokens.Clear();
            foreach (var t in await tokensTask)
            {
                string created = t.CreatedAtUnixMs > 0
                    ? DateTimeOffset.FromUnixTimeMilliseconds(t.CreatedAtUnixMs).ToLocalTime().ToString("yyyy-MM-dd HH:mm")
                    : "";
                string expires = t.ExpiresAtUnixMs.HasValue
                    ? DateTimeOffset.FromUnixTimeMilliseconds(t.ExpiresAtUnixMs.Value).ToLocalTime().ToString("yyyy-MM-dd HH:mm")
                    : Messages.CommonNever();
                string lastUsed = t.LastUsedUnixMs > 0
                    ? DateTimeOffset.FromUnixTimeMilliseconds(t.LastUsedUnixMs).ToLocalTime().ToString("yyyy-MM-dd HH:mm")
                    : Messages.UsersNever();

                _allTokens.Add(new TokenRowItem
                {
                    Id = t.Id,
                    Name = t.Name,
                    TokenType = t.TokenType.ToUpperInvariant(),
                    CreatedAt = created,
                    ExpiresAt = expires,
                    LastUsed = lastUsed
                });
            }

            var session = await sessionTask;
            HasSession = session.Authenticated;
            SessionIsAdmin = session.IsAdmin;
            SessionName = session.DisplayName ?? session.Username ?? "";
            SessionDetail = session.Username ?? "";
            ApplyUserFilter();
        }
        catch (Exception ex)
        {
            ErrorMessage = Messages.AdminLoadFailed(ex.Message);
        }
        finally
        {
            IsLoading = false;
        }
    }

    private void ApplyUserFilter()
    {
        Users.Clear();
        Tokens.Clear();
        var q = SearchQuery.Trim();
        foreach (var user in _allUsers)
        {
            if (string.IsNullOrWhiteSpace(q) ||
                user.Username.Contains(q, StringComparison.OrdinalIgnoreCase) ||
                user.Role.Contains(q, StringComparison.OrdinalIgnoreCase))
            {
                Users.Add(user);
            }
        }
        foreach (var token in _allTokens)
        {
            if (string.IsNullOrWhiteSpace(q) ||
                token.Name.Contains(q, StringComparison.OrdinalIgnoreCase) ||
                token.TokenType.Contains(q, StringComparison.OrdinalIgnoreCase))
            {
                Tokens.Add(token);
            }
        }
    }

    [RelayCommand]
    public void OpenCreateTokenDialog()
    {
        ShowTokenDialog = true;
        NewTokenName = "";
        NewTokenType = "client";
        CreatedRawToken = null;
        if (_allUsers.Count > 0 && string.IsNullOrWhiteSpace(SelectedUserId))
        {
            SelectedUserId = _allUsers[0].Id;
        }
        _tokenDialog = new TokenDialogContext(this);
        AppServices.DialogManager
            .CreateDialog(_tokenDialog)
            .Dismissible()
            .WithCancelCallback(() => ShowTokenDialog = false)
            .WithMinWidth(520)
            .WithMaxWidth(680)
            .Show();
    }

    [RelayCommand]
    public void CloseCreateTokenDialog()
    {
        ShowTokenDialog = false;
        if (_tokenDialog != null)
        {
            AppServices.DialogManager.Close(_tokenDialog);
            _tokenDialog = null;
        }
    }

    [RelayCommand]
    public async Task SubmitCreateTokenAsync()
    {
        if (string.IsNullOrWhiteSpace(NewTokenName)) return;

        try
        {
            ErrorMessage = null;
            if (string.IsNullOrWhiteSpace(SelectedUserId))
            {
                ErrorMessage = Messages.CommonError();
                return;
            }
            string uid = SelectedUserId;
            var resp = await _api.CreateTokenAsync(NewTokenName.Trim(), uid, NewTokenType, SelectedExpirationDays > 0 ? SelectedExpirationDays : null);
            CreatedRawToken = resp.RawToken;

            var t = resp.Token;
            string created = t.CreatedAtUnixMs > 0
                ? DateTimeOffset.FromUnixTimeMilliseconds(t.CreatedAtUnixMs).ToLocalTime().ToString("yyyy-MM-dd HH:mm")
                : "";
            string expires = t.ExpiresAtUnixMs.HasValue
                ? DateTimeOffset.FromUnixTimeMilliseconds(t.ExpiresAtUnixMs.Value).ToLocalTime().ToString("yyyy-MM-dd HH:mm")
                : Messages.CommonNever();
            string lastUsed = t.LastUsedUnixMs > 0
                ? DateTimeOffset.FromUnixTimeMilliseconds(t.LastUsedUnixMs).ToLocalTime().ToString("yyyy-MM-dd HH:mm")
                : Messages.UsersNever();

            var row = new TokenRowItem
            {
                Id = t.Id,
                Name = t.Name,
                TokenType = string.IsNullOrWhiteSpace(t.TokenType) ? NewTokenType.ToUpperInvariant() : t.TokenType.ToUpperInvariant(),
                CreatedAt = created,
                ExpiresAt = expires,
                LastUsed = lastUsed
            };
            _allTokens.Insert(0, row);
            ApplyUserFilter();

            AppServices.ShowSuccess(Messages.TokenCreatedDetail(t.Name), Messages.TokenCreated());
        }
        catch (Exception ex)
        {
            ErrorMessage = Messages.AdminLoadFailed(ex.Message);
            AppServices.ShowError(ex.Message, Messages.TokenCreateFailed());
        }
    }

    [RelayCommand]
    public async Task ToggleUserRoleAsync(UserRowItem? item)
    {
        if (item == null) return;
        string newRole = item.Role == "ADMIN" ? "member" : "admin";
        try
        {
            await _api.PutUserAsync(item.Id, newRole, item.ServiceRules);
            item.Role = newRole.ToUpperInvariant();
            AppServices.ShowSuccess(
                Messages.UsersRoleUpdated(item.Username, item.Role),
                Messages.UsersRoleUpdateTitle());
        }
        catch (Exception ex)
        {
            ErrorMessage = Messages.AdminLoadFailed(ex.Message);
            AppServices.ShowError(ex.Message, Messages.UsersRoleUpdateFailed());
        }
    }

    [RelayCommand]
    public async Task RevokeTokenAsync(TokenRowItem? item)
    {
        if (item == null) return;
        if (!await AppServices.ConfirmAsync(
                Messages.CommonConfirm(),
                Messages.ConfirmRevokeToken(),
                Messages.CommonDelete(),
                destructive: true))
        {
            return;
        }

        try
        {
            ErrorMessage = null;
            await _api.RevokeTokenAsync(item.Id);
            _allTokens.Remove(item);
            Tokens.Remove(item);
            AppServices.ShowSuccess(Messages.TokenRevokedDetail(item.Name), Messages.TokenRevoked());
        }
        catch (Exception ex)
        {
            ErrorMessage = Messages.AdminLoadFailed(ex.Message);
            AppServices.ShowError(ex.Message, Messages.TokenRevokeFailed());
        }
    }

    [RelayCommand]
    public async Task CopyRawTokenAsync()
    {
        if (!string.IsNullOrWhiteSpace(CreatedRawToken) &&
            Application.Current?.ApplicationLifetime is Avalonia.Controls.ApplicationLifetimes.IClassicDesktopStyleApplicationLifetime desktop &&
            desktop.MainWindow?.Clipboard != null)
        {
            await desktop.MainWindow.Clipboard.SetTextAsync(CreatedRawToken);
            AppServices.ShowSuccess(Messages.TokenCopied(), Messages.CommonCopied());
        }
    }

    [RelayCommand]
    public void OpenEditUserDialog(UserRowItem? item)
    {
        if (item == null) return;
        EditingUser = item;
        EditUserTitle = Messages.UsersEditTitle(item.Username);
        EditRole = item.Role.ToLowerInvariant();
        EditServiceRules = string.Join(Environment.NewLine, item.ServiceRules);
        ShowEditUserDialog = true;
        _editDialog = new EditUserDialogContext(this);
        AppServices.DialogManager
            .CreateDialog(_editDialog)
            .Dismissible()
            .WithCancelCallback(() => ShowEditUserDialog = false)
            .WithMinWidth(480)
            .WithMaxWidth(640)
            .Show();
    }

    [RelayCommand]
    public void CloseEditUserDialog()
    {
        ShowEditUserDialog = false;
        EditingUser = null;
        if (_editDialog != null)
        {
            AppServices.DialogManager.Close(_editDialog);
            _editDialog = null;
        }
    }

    [RelayCommand]
    public async Task SaveUserChangesAsync()
    {
        if (EditingUser == null) return;

        try
        {
            ErrorMessage = null;
            var rules = EditServiceRules
                .Split(new[] { "\r\n", "\r", "\n" }, StringSplitOptions.RemoveEmptyEntries)
                .Select(r => r.Trim())
                .Where(r => !string.IsNullOrWhiteSpace(r))
                .ToList();

            await _api.PutUserAsync(EditingUser.Id, EditRole, rules);

            EditingUser.Role = EditRole.ToUpperInvariant();
            EditingUser.ServiceRules = rules;

            AppServices.ShowSuccess(
                Messages.UserUpdated(EditingUser.Username),
                Messages.UserSaved());
            CloseEditUserDialog();
        }
        catch (Exception ex)
        {
            ErrorMessage = Messages.AdminLoadFailed(ex.Message);
            AppServices.ShowError(ex.Message, Messages.CommonSaveFailed());
        }
    }
}
