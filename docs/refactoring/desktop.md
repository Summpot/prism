# Desktop state and activation

[Change guide](../refactoring.md)

## Profiles and settings

- The native patch is a presence map. The Rust declaration in `client_config` also generates the empty check. A test walks every serialized field and checks explicit zero, false or empty against absence. Desktop callers edit `ClientConfigChanges.Empty` with named properties.
- `ClientProfilesViewModel` owns selection and the live draft subscription. `EditableProfile` owns conversion and sharing. `IProfileStore` keeps the legacy list fallback in the real service and lets `ProfileEditingTests` run without starting a tunnel. A selection change must detach the old draft.
- `PrismLinkService` owns profile transport choices and aliases. The overview has a separate, smaller shortcut list. The callback partial keeps HTTP path and query handling separate from custom-scheme fragments. Preserve legacy Base64 fragment matching and ordinary profile fallback. The share API still accepts the optional token and does not put it into links. For the changes through this point 25,377 synthetic inputs across three cultures matched the original parser and encoder.
- `ProfileDefaults.ListenAddress` is shared by the link codec, form, overview and editor hint. `ClientOverviewViewModel.Address.cs` keeps stored custom schemes, limits pasted shortcuts to the menu and composes one address for copy and connect. Keep `GetProfiles()` for legacy JSON fallback. Check `OverviewAddressTests`, `PrismLinkTests` and `ProfileEditingTests`.
- `IClientConfigStore` keeps settings and optimizer edits separate from profile selection. Save only changed fields. The startup command uses both startup flags, and an optimizer preset replaces the whole tuning group. The optimizer page drains pending slider edits on exit. Select `SettingsChangesTests` and `OptimizerEditingTests` for these rules without writing OS preferences.

- Save the profile list before changing the selected row. Only mark a draft clean after both writes succeed. If preferences fail, list fields can already be durable. Keep the previous AutoConnect value on the row and leave the draft available for retry. Imports report success after both writes. Check `ProfileEditingTests`.

## Application and locale

- `DesktopActivation` owns pending links, process-lifetime case-insensitive deduplication and handler snapshots. Startup accepts the registered scheme. Subsequent launches can also forward recognized URLs. `DesktopPreferences` serializes file updates in one process. A 220-case comparison found identical file bytes and readbacks. One paired run lost changes in 79 of 80 concurrent updates before and zero after. The file is still shared with any other processes.
- `DesktopTheme` resolves stored choices at startup and on edits. `LocaleOption` produces independent mutable rows for the two selectors. The default locale comes from ZeroI18n. Static AXAML menu layouts still need review when adding a theme or language.
- `DesktopRoutes` defines page IDs for AXAML, the monitor and shortcuts. `DesktopPages` owns cached instances, fallback and aliases. Sidebar commands use each item's route and tooltips follow the caption. A local headless probe compared both languages, management visibility, all 15 commands and the footer. Use `DesktopPagesTests` and `NativeMonitorTests` for route behavior without loading the window.
- `DesktopService.SelectUiLocale` changes the active language and writes once. The two selectors follow that language. `SettingsViewModel.Updates.cs` retains the last operation and its arguments across locale changes. With controlled replies the previous logic failed five of eight `UpdateStatusTests`, including an offline error rendered as up to date.
- Keep `messages/<locale>.json` flat. A nested folder changed both the generated method names and the lookup keys in a local generator probe. Use typed `Messages` calls in C#. AXAML indexer bindings require plain labels. The middleware template passes the default value through its converter. The tray still replaces the literal `{0}`.

- The channel owns its offer, version and changelog. A channel switch invalidates older checks. Checks that overlap an installation cannot replace its message. Use `UpdateStatusTests` and `UpdateChannelTests`.

## Observation and display

- The monitor partial of `NativeClientService` owns status, throughput and logs. Manual reads return their own response. Only successful, newer snapshots replace the cache. Native clear invalidates older log reads on success. A pending log poll does not suppress status. Check with `dotnet test tests/Prism.Tests --filter FullyQualifiedName~NativeMonitorTests`. Select `DesktopActivationTests`, `DesktopPreferencesTests`, `DesktopOptionsTests`, `DeepLinkTests` or `PrismLinkTests` for the other boundaries.
- `LogWindow` reconciles the longest overlapping rows of two polls, including the level and repeated messages. The visible history is bounded to 400. Identical fixed-size pages have no sequence number to distinguish new occurrences. The monitor supplies a fresh snapshot at dispatch. `ClientLogsView` owns one pending scroll per attached view. Use `LogWindowTests`, `LogDisplayTests` and `NativeMonitorTests`.
- `Converters.Logs.cs` keeps wrapping and horizontal scrolling paired and resolves badge colors. `AppServices.Clipboard` finds the clipboard for each command. Page code owns text and feedback. A stale avatar response cannot replace a newer request or a cleared address.

## Management and session changes

- Admin view models live by page in `src/ViewModels/Admin`. Update RPC methods and their wire types together in `src/Services/Admin`. The public namespace and client stay the same. New JSON roots also need `AdminJsonContext.cs`. Splitting its attributes across partial declarations caused duplicate generated hint names.
- `AdminRefreshViewModel` owns overlapping reads for seven pages. Capture `CurrentRefresh` and call `CanPublish` after the last asynchronous read. `AdminMiddlewareViewModel` also tracks writes. Select `AdminRefreshTests` and `AdminMiddlewareTests`. The local and remote forms share `MiddlewareValueEditor` while the local switch, modified badge and defaults keep their own layout.
- `AdminApiClient` distinguishes an individual request from a profile or connection change. Only the current request may update the snapshot. An explicit clear invalidates delayed work too. Overview reads and provider replies also check the context. `AdminApiClientTests`, `OverviewSessionTests` and `SessionRefreshTests` use controlled replies. None change the policy for stored credentials.

- `DesktopConnection` advances the session context before startup, tray and page connection commands, and after a successful profile selection. Signing out explicitly clears the snapshot. A currently displayed session remains until its replacement or an explicit clear. Check `OverviewSessionTests` and `ProfileEditingTests`.

- `AccountRows` converts users and tokens before replacing either list. Save replies belong to the submitted row. Only the matching dialog receives an error or closes after a save. Check `AdminAccountRowsTests` and `AdminRefreshTests`.
