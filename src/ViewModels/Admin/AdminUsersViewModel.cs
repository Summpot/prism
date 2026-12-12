using System.Collections.ObjectModel;
using Avalonia.Input.Platform;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Prism.I18n;
using Prism.Services;
using Prism.Views;
using ShadUI;

namespace Prism.ViewModels;

public sealed class TokenDialogContext
{
    internal AdminTarget Target { get; init; }
    public TokenDialogContext(AdminUsersViewModel owner) => Owner = owner;
    public AdminUsersViewModel Owner { get; }
}

public sealed class EditUserDialogContext
{
    public EditUserDialogContext(AdminUsersViewModel owner) => Owner = owner;
    public AdminUsersViewModel Owner { get; }
}

public partial class AdminUsersViewModel : AdminRefreshViewModel
{
    private AdminTarget _accountTarget;
    private List<UserRowItem> _allUsers = new();
    private List<TokenRowItem> _allTokens = new();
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

    internal AdminUsersViewModel(AdminApiClient api) : base(api) { }

    public AdminUsersViewModel() : this(AdminApiClient.Instance)
    {
        EnsureDialogs();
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

    protected override TimeSpan RefreshInterval => TimeSpan.FromSeconds(5);
    protected override bool PauseAutoRefresh => ShowEditUserDialog || ShowTokenDialog;

    protected override Task ClearWhenNotReadyAsync()
    {
        Users.Clear();
        Tokens.Clear();
        _allUsers.Clear();
        _allTokens.Clear();
        HasSession = false;
        return Task.CompletedTask;
    }

    protected override async Task RefreshCoreAsync()
    {
        var refresh = CurrentRefresh;
        var usersTask = Management.GetUsersAsync();
        var tokensTask = Management.GetTokensAsync();
        var sessionTask = Management.GetSessionAsync();

        await Task.WhenAll(usersTask, tokensTask, sessionTask);
        var session = await sessionTask;
        if (!CanPublish(refresh) || !Management.IsCurrentSession(session)) return;

        // Stage both lists before replacing the rows used by search. A bad
        // date in either response must not partially replace the last page.
        var target = new AdminTarget(Management);
        var users = (await usersTask).ConvertAll(user => AccountRows.User(user, target));
        var tokens = (await tokensTask).ConvertAll(token => AccountRows.Token(token, target: target));
        var switched = !_accountTarget.IsCurrent(Management);
        _accountTarget = target;
        _allUsers = users;
        _allTokens = tokens;
        if (string.IsNullOrWhiteSpace(SelectedUserId) || (switched && !users.Exists(u => u.Id == SelectedUserId)))
        {
            SelectedUserId = users.FirstOrDefault()?.Id ?? "";
        }

        HasSession = session.Authenticated;
        SessionIsAdmin = session.IsAdmin;
        SessionName = session.DisplayName ?? session.Username ?? "";
        SessionDetail = session.Username ?? "";
        ApplyUserFilter();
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
        if (!_accountTarget.CanSubmit(Management)) return;
        ShowTokenDialog = true;
        NewTokenName = "";
        NewTokenType = "client";
        CreatedRawToken = null;
        if (_allUsers.Count > 0 && string.IsNullOrWhiteSpace(SelectedUserId))
        {
            SelectedUserId = _allUsers[0].Id;
        }
        _tokenDialog = new TokenDialogContext(this) { Target = new AdminTarget(Management) };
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
        if (!(_tokenDialog?.Target ?? _accountTarget).CanSubmit(Management)) return;
        var target = new AdminTarget(Management);

        try
        {
            ErrorMessage = null;
            if (string.IsNullOrWhiteSpace(SelectedUserId))
            {
                ErrorMessage = Messages.CommonError();
                return;
            }
            string uid = SelectedUserId;
            var requestedType = NewTokenType;
            var resp = await Management.CreateTokenAsync(NewTokenName.Trim(), uid, requestedType, SelectedExpirationDays > 0 ? SelectedExpirationDays : null);
            // Keep the original one-time delivery. The row and feedback
            // belong only to the account list that issued the request.
            CreatedRawToken = resp.RawToken;
            if (!target.IsCurrent(Management)) return;

            _allTokens.Insert(0, AccountRows.Token(resp.Token, requestedType, target));
            ApplyUserFilter();

            AppServices.ShowSuccess(Messages.TokenCreatedDetail(resp.Token.Name), Messages.TokenCreated());
        }
        catch (Exception ex)
        {
            if (!target.IsCurrent(Management)) return;
            ErrorMessage = Messages.AdminLoadFailed(ex.Message);
            AppServices.ShowError(ex.Message, Messages.TokenCreateFailed());
        }
    }

    private async Task<bool> UpdateUserAsync(UserRowItem user, string role, List<string> rules)
    {
        if (!user.Target.CanSubmit(Management)) return false;
        var context = Management.SessionContext;
        try
        {
            await Management.PutUserAsync(user.Id, role, rules);
        }
        catch (Exception) when (context != Management.SessionContext)
        {
            return false;
        }
        if (context != Management.SessionContext) return false;
        user.Role = role.ToUpperInvariant();
        return true;
    }

    [RelayCommand]
    public async Task ToggleUserRoleAsync(UserRowItem? item)
    {
        if (item == null) return;
        string newRole = item.Role == "ADMIN" ? "member" : "admin";
        try
        {
            if (!await UpdateUserAsync(item, newRole, item.ServiceRules)) return;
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
        if (item == null || !item.Target.CanSubmit(Management)) return;

        Task RevokeAsync()
        {
            ErrorMessage = null;
            return Management.RevokeTokenAsync(item.Id);
        }

        try
        {
            if (!await ConfirmAndRemoveAsync(Messages.ConfirmRevokeToken(), Messages.CommonDelete(), RevokeAsync))
                return;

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
            AppServices.Clipboard is { } clipboard)
        {
            await clipboard.SetTextAsync(CreatedRawToken);
            AppServices.ShowSuccess(Messages.TokenCopied(), Messages.CommonCopied());
        }
    }

    [RelayCommand]
    public void OpenEditUserDialog(UserRowItem? item)
    {
        if (item == null || !item.Target.CanSubmit(Management)) return;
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
        var user = EditingUser;
        if (user == null) return;

        var dialog = _editDialog;
        var role = EditRole;
        bool IsCurrentDraft() => ReferenceEquals(dialog, _editDialog) && ReferenceEquals(user, EditingUser);

        try
        {
            ErrorMessage = null;
            var rules = EditServiceRules
                .Split(new[] { "\r\n", "\r", "\n" }, StringSplitOptions.RemoveEmptyEntries)
                .Select(r => r.Trim())
                .Where(r => !string.IsNullOrWhiteSpace(r))
                .ToList();

            if (!await UpdateUserAsync(user, role, rules)) return;
            user.ServiceRules = rules;

            AppServices.ShowSuccess(
                Messages.UserUpdated(user.Username),
                Messages.UserSaved());
            if (IsCurrentDraft()) CloseEditUserDialog();
        }
        catch (Exception ex)
        {
            if (IsCurrentDraft()) ErrorMessage = Messages.AdminLoadFailed(ex.Message);
            AppServices.ShowError(ex.Message, Messages.CommonSaveFailed());
        }
    }
}
