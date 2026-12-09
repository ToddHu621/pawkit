//! 舞台与百宝袋命令总分发入口（按领域穷举路由至各子模块处理函数）。

use super::CompanionApp;
use crate::ui::stage_view::StageCommand;
use chrono::Local;

mod assist_plugins;
mod paw_tools;
mod pet_care;
mod stock_ai;

impl CompanionApp {
    pub fn execute_command(&mut self, now: chrono::DateTime<Local>, cmd: StageCommand) {
        if !self.daily_pet_actions()
            && matches!(
                cmd,
                StageCommand::RequestActivity(_)
                    | StageCommand::RequestSittingAction(_)
                    | StageCommand::RequestWakeStrollShowcase
                    | StageCommand::TriggerCatStretchOnly
                    | StageCommand::RequestGroom
            )
        {
            return;
        }
        self.interrupt_bag_command(&cmd);
        if self.intercept_perch_command(&cmd) {
            return;
        }
        match cmd {
            cmd @ (StageCommand::RequestActivity(_)
            | StageCommand::RequestSittingAction(_)
            | StageCommand::RequestWakeStrollShowcase
            | StageCommand::TriggerCatStretchOnly
            | StageCommand::RequestGroom
            | StageCommand::ResumeAutoSchedule
            | StageCommand::ToggleCompactMode
            | StageCommand::SetPetDisplayMode(_)
            | StageCommand::SetStageScalePercent(_)
            | StageCommand::ZoomPetAtPointer { .. }
            | StageCommand::SetEdgeDock(_)
            | StageCommand::ToggleEdgeDock
            | StageCommand::GenerateShareCard
            | StageCommand::SwitchPetPack(_)
            | StageCommand::TriggerPreview(_)) => self.handle_pet_cmd(now, cmd),

            cmd @ (StageCommand::RequestStretch
            | StageCommand::ConfirmUserStretched
            | StageCommand::RecordSedentaryStand
            | StageCommand::UndoSedentaryStand
            | StageCommand::StartFocus(_)
            | StageCommand::StartBreak(_)
            | StageCommand::StopFocus
            | StageCommand::ToggleFocusPause
            | StageCommand::SetFocusDuration { .. }
            | StageCommand::DrinkWater
            | StageCommand::UndoDrinkWater
            | StageCommand::SetWaterEnabled(_)
            | StageCommand::SetSedentaryEnabled(_)
            | StageCommand::MarkCareDone(_)
            | StageCommand::CompleteTodo(_)
            | StageCommand::ResetFoodBag) => self.handle_care_cmd(now, cmd),

            cmd @ (StageCommand::OpenLocalPath(_)
            | StageCommand::SetSafeClipboardEnabled(_)
            | StageCommand::OpenSettings(_)
            | StageCommand::OpenSettingsSection(_)
            | StageCommand::OpenPluginSettings(_)
            | StageCommand::PickShelfFiles
            | StageCommand::NotifyCopied(_)
            | StageCommand::RestoreClipboardImage { .. }
            | StageCommand::PasteBackClipboard(_)
            | StageCommand::TogglePawPanel
            | StageCommand::TogglePureCapsuleMode
            | StageCommand::OpenPawPanel(_)
            | StageCommand::ClosePawPanel
            | StageCommand::SetPawTab(_)
            | StageCommand::SetPawEnabledTab { .. }
            | StageCommand::ApplyPawTabPreset(_)
            | StageCommand::SetPawTopPosition { .. }
            | StageCommand::ReturnPawToCat
            | StageCommand::SnapPawToTop
            | StageCommand::SnapPawToTaskbar
            | StageCommand::ToggleWirelessPin(_)
            | StageCommand::UpdateToolboxConfig(_)
            | StageCommand::AudioMixer(_)
            | StageCommand::StartScreenshot { .. }
            | StageCommand::ManagePinWindows { .. }
            | StageCommand::WindowPinAction(_)
            | StageCommand::ToggleGameMode
            | StageCommand::ExecuteContextAction(_)
            | StageCommand::DownloadOfflineTranslateModel
            | StageCommand::ClearOfflineTranslateModel
            | StageCommand::CyclePerfTrafficPeriod
            | StageCommand::TogglePerfShowRemaining
            | StageCommand::PreviewIslandSound
            | StageCommand::OpenSoundsFolder) => self.handle_paw_cmd(cmd),

            cmd @ (StageCommand::ReviewPetReminder(_)
            | StageCommand::ResolveReminder { .. }
            | StageCommand::SnoozeActiveBubble
            | StageCommand::DismissActiveReminder
            | StageCommand::SnoozeReminder { .. }
            | StageCommand::AcknowledgeReminder { .. }
            | StageCommand::DismissReminder { .. }) => self.handle_reminder_cmd(now, cmd),

            cmd @ (StageCommand::SetWeatherEnabled(_)
            | StageCommand::SetCalendarEnabled(_)
            | StageCommand::OpenMessenger(_)
            | StageCommand::IgnoreMessenger(_)
            | StageCommand::MediaControl(_)
            | StageCommand::SetMusicPinnedSource(_)
            | StageCommand::ToggleMusicIgnoredSource(_)
            | StageCommand::RefreshWeather
            | StageCommand::CopyOtp(_)
            | StageCommand::TestMailConnection(_)
            | StageCommand::PollMailNow
            | StageCommand::SetLyricsOffsetMs(_)
            | StageCommand::RetryLyricsLookup
            | StageCommand::EnableOnlineLyricsAndRetry
            | StageCommand::RefreshCalendar
            | StageCommand::UpsertLocalCalendarEvent { .. }
            | StageCommand::RemoveLocalCalendarEvent(_)) => self.handle_assist_cmd(cmd),

            cmd @ (StageCommand::RegenerateNoticeApiToken
            | StageCommand::RegenerateScriptNotifyToken
            | StageCommand::RegenerateMcpToken
            | StageCommand::CreateNamedApiToken { .. }
            | StageCommand::SetNamedApiTokenPaused { .. }
            | StageCommand::UpdateNamedApiTokenCaps { .. }
            | StageCommand::RegenerateNamedApiToken(_)
            | StageCommand::RevokeNamedApiToken(_)
            | StageCommand::TestMcpConnection
            | StageCommand::ExportConfigBackup
            | StageCommand::ImportConfigBackup
            | StageCommand::ExportDiagnosticsZip
            | StageCommand::SetPluginEnabled { .. }
            | StageCommand::ReloadPlugins
            | StageCommand::OpenPluginPanel(_)
            | StageCommand::InvokePluginAction { .. }
            | StageCommand::SelectThemePack(_)
            | StageCommand::ReloadThemePacks
            | StageCommand::ExportSampleThemePack) => self.handle_plugin_cmd(now, cmd),

            cmd @ (StageCommand::CheckForUpdates
            | StageCommand::StartUpdateDownload
            | StageCommand::CancelUpdateDownload
            | StageCommand::InstallDownloadedUpdate) => self.handle_updater_cmd(cmd),

            cmd @ (StageCommand::RefreshAiQuota
            | StageCommand::DiscoverAiQuotaAccounts
            | StageCommand::SelectAiQuotaAccount(_)
            | StageCommand::SelectAiQuotaWindow { .. }
            | StageCommand::ToggleAiQuotaDisplayMode
            | StageCommand::SeedAiQuotaVerified(_, _)
            | StageCommand::SetStockWatchEnabled(_)
            | StageCommand::RefreshStockWatch
            | StageCommand::RequestStockKline(_)
            | StageCommand::RequestStockKlinePeriod(_, _)
            | StageCommand::RequestStockIntraday(_)
            | StageCommand::SearchStockSecurities(_)
            | StageCommand::AddStockWatchlist(_)
            | StageCommand::RemoveStockWatchlist(_)
            | StageCommand::UpsertStockHolding(_)
            | StageCommand::RemoveStockHolding(_)
            | StageCommand::MoveStockWatchlist { .. }
            | StageCommand::PinStockToCapsule(_)
            | StageCommand::SetStockColorScheme(_)
            | StageCommand::OpenAiSession { .. }
            | StageCommand::RefreshAiSessions
            | StageCommand::CopyAiSessionId(_)
            | StageCommand::SendTestAiReminder) => self.handle_stock_ai_cmd(now, cmd),
        }
    }
}
