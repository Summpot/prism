using Prism.I18n;
using Prism.Native;
using Prism.ViewModels;
using Xunit;

namespace Prism.Tests;

[Trait("Category", "Contract")]
public class UpdateStatusTests
{
    private readonly SettingsViewModel _settings = new(new RecordingConfigStore(), (_, _) => { });

    [Fact]
    public async Task CheckingAndFailingKeepTheirOwnMessageAcrossLanguages()
    {
        var reply = new TaskCompletionSource<UpdateCheckResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        var check = _settings.CheckForUpdateAsync(_ => reply.Task);
        Assert.True(_settings.IsCheckingUpdate);
        _settings.RefreshUpdateStatus("en");
        var checking = _settings.UpdateStatusMessage;
        reply.SetException(new IOException("offline"));
        await check;
        Assert.False(_settings.IsCheckingUpdate);
        Assert.Equal(Messages.ClientUpdateCheckingForLocale("en"), checking);
        _settings.RefreshUpdateStatus("zh-CN");
        Assert.Equal(Messages.ClientUpdateCheckFailedForLocale("zh-CN", "offline"), _settings.UpdateStatusMessage);
    }

    [Theory]
    [InlineData(true, "other")]
    [InlineData(false, "v3.2.1")]
    [InlineData(false, " ")]
    public async Task ChangingLanguageKeepsTheVersionReturnedByTheSelectedChannel(bool available, string current)
    {
        _settings.UpdateChannel = "dev";
        string? requested = null;
        await _settings.CheckForUpdateAsync(channel =>
        {
            requested = channel;
            return Task.FromResult(new UpdateCheckResponse(available, current, "preview", null, "notes", channel!));
        });
        Assert.Equal("dev", requested);
        Assert.Equal(available, _settings.UpdateAvailable);
        Assert.Equal("notes", _settings.UpdateChangelog);
        var version = string.IsNullOrWhiteSpace(current) ? _settings.AppVersion : current;
        foreach (var locale in Messages.SupportedLocales)
        {
            _settings.RefreshUpdateStatus(locale);
            Assert.Equal(available
                ? Messages.ClientUpdateFoundForLocale(locale, "preview")
                : Messages.ClientUpdateUpToDateForLocale(locale, version), _settings.UpdateStatusMessage);
        }
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task InstallationProgressAndResultsTakePrecedenceOverAvailability(bool succeeds)
    {
        _settings.UpdateAvailable = true;
        var done = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var install = _settings.InstallAsync(_ => done.Task);
        Assert.True(_settings.IsInstallingUpdate);
        _settings.RefreshUpdateStatus("en");
        var installing = _settings.UpdateStatusMessage;
        if (succeeds) done.SetResult();
        else done.SetException(new IOException("failed"));
        await install;

        Assert.False(_settings.IsInstallingUpdate);
        Assert.Equal(Messages.ClientUpdateInstallingForLocale("en"), installing);
        _settings.RefreshUpdateStatus("zh-CN");
        Assert.Equal(succeeds
            ? Messages.ClientUpdatePromptUpdatingForLocale("zh-CN")
            : Messages.ClientUpdateFailedForLocale("zh-CN", "failed"), _settings.UpdateStatusMessage);
    }

    [Fact]
    public async Task RetryFailureKeepsItsOwnReasonEvenAfterAFailedCheckOrAnAvailableRelease()
    {
        await _settings.CheckForUpdateAsync(_ => Task.FromException<UpdateCheckResponse>(new IOException("offline")));
        _settings.RefreshUpdateStatus("en");
        Assert.Equal(Messages.ClientUpdateCheckFailedForLocale("en", "offline"), _settings.UpdateStatusMessage);
        _settings.UpdateAvailable = true;
        await _settings.CheckForUpdateAsync(_ => Task.FromException<UpdateCheckResponse>(new IOException("timeout")));
        _settings.RefreshUpdateStatus("en");
        Assert.Equal(Messages.ClientUpdateCheckFailedForLocale("en", "timeout"), _settings.UpdateStatusMessage);
    }

    [Fact]
    public async Task ClearingThePublicMessageDoesNotRestoreAPreviousErrorOnLocaleChange()
    {
        await _settings.CheckForUpdateAsync(_ => Task.FromException<UpdateCheckResponse>(new IOException("offline")));
        _settings.UpdateStatusMessage = null;
        _settings.RefreshUpdateStatus("en");
        Assert.Null(_settings.UpdateStatusMessage);
    }

    private static UpdateCheckResponse Available(string channel, string version) =>
        new(true, "current", version, null, "notes " + version, channel);

    [Fact]
    public async Task SwitchingChannelsClearsTheOfferedVersionAndItsTranslations()
    {
        await _settings.CheckForUpdateAsync(channel => Task.FromResult(Available(channel!, "v1")));
        Assert.True(_settings.UpdateAvailable);
        _settings.UpdateChannel = "dev";
        _settings.RefreshUpdateStatus("en");

        Assert.False(_settings.UpdateAvailable);
        Assert.Null(_settings.LatestVersion);
        Assert.Null(_settings.UpdateChangelog);
        Assert.Null(_settings.UpdateStatusMessage);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task ReturningToAChannelDoesNotRevalidateAnOldReply(bool failure)
    {
        var pending = new TaskCompletionSource<UpdateCheckResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        var old = _settings.CheckForUpdateAsync(_ => pending.Task);
        _settings.UpdateChannel = "dev";
        _settings.UpdateChannel = "release";
        if (failure) pending.SetException(new IOException("old"));
        else pending.SetResult(Available("release", "obsolete"));
        await old;

        _settings.RefreshUpdateStatus("zh-CN");
        Assert.False(_settings.IsCheckingUpdate);
        Assert.False(_settings.UpdateAvailable);
        Assert.Null(_settings.UpdateStatusMessage);
        Assert.Null(_settings.LatestVersion);
        Assert.Null(_settings.UpdateChangelog);
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task EarlierChecksCannotPublishOrEndANewerCheck(bool oldFinishesFirst)
    {
        var pending = new TaskCompletionSource<UpdateCheckResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        var next = new TaskCompletionSource<UpdateCheckResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        var old = _settings.CheckForUpdateAsync(_ => pending.Task);
        var current = _settings.CheckForUpdateAsync(_ => next.Task);
        if (!oldFinishesFirst)
        {
            next.SetResult(Available("release", "v2"));
            await current;
        }
        pending.SetResult(Available("release", "v1"));
        await old;

        Assert.Equal(oldFinishesFirst, _settings.IsCheckingUpdate);
        if (oldFinishesFirst)
        {
            Assert.Null(_settings.LatestVersion);
            next.SetResult(Available("release", "v2"));
            await current;
        }

        _settings.RefreshUpdateStatus("en");
        Assert.False(_settings.IsCheckingUpdate);
        Assert.Equal("v2", _settings.LatestVersion);
        Assert.Equal("notes v2", _settings.UpdateChangelog);
        Assert.Equal(Messages.ClientUpdateFoundForLocale("en", "v2"), _settings.UpdateStatusMessage);
    }

    [Theory]
    [InlineData(true, false)]
    [InlineData(false, false)]
    [InlineData(false, true)]
    public async Task OverlappingChecksCannotHideAnInstallationOrItsFailure(bool checkFirst, bool failCheck)
    {
        var checkedVersion = new TaskCompletionSource<UpdateCheckResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        var installed = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        Task Check() => _settings.CheckForUpdateAsync(_ => checkedVersion.Task);
        var check = checkFirst ? Check() : null;
        var install = _settings.InstallAsync(_ => installed.Task);
        check ??= Check();

        _settings.RefreshUpdateStatus("en");
        var during = _settings.UpdateStatusMessage;
        installed.SetException(new IOException("install failed"));
        await install;
        if (failCheck) checkedVersion.SetException(new IOException("check failed"));
        else checkedVersion.SetResult(Available("release", "v2"));
        await check;

        Assert.Equal(Messages.ClientUpdateInstallingForLocale("en"), during);
        _settings.RefreshUpdateStatus("zh-CN");
        Assert.Equal(Messages.ClientUpdateFailedForLocale("zh-CN", "install failed"), _settings.UpdateStatusMessage);
        Assert.Equal(!failCheck, _settings.UpdateAvailable);
        Assert.False(_settings.IsCheckingUpdate || _settings.IsInstallingUpdate);

        await _settings.CheckForUpdateAsync(_ => Task.FromResult(Available("release", "v3")));
        _settings.RefreshUpdateStatus("en");
        Assert.Equal(Messages.ClientUpdateFoundForLocale("en", "v3"), _settings.UpdateStatusMessage);
    }
}
