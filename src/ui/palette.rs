//! 命令面板（Ctrl+K）：按名称筛选并执行常用操作。

use cpui::Ui;

use crate::i18n::tr;
use crate::shortcuts::{ShortcutAction, ShortcutConfig};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteAction {
    NewSession,
    DuplicateSession,
    RenameSession,
    ToggleConnection,
    ClearLog,
    TogglePause,
    OpenSaveLog,
    OpenExportHtml,
    OpenExportLogCsv,
    UploadLog,
    OpenSettings,
    OpenCommands,
    OpenConfigTemplates,
    OpenSendTemplates,
    OpenHistory,
    OpenAutoReply,
    OpenScript,
    OpenHighlight,
    OpenModbusTable,
    OpenModbusSlave,
    ToggleAlwaysOnTop,
    ToggleFullscreen,
    ToggleSendCollapsed,
    SwitchVizLog,
    SwitchVizCurve,
    SwitchVizValues,
    SwitchVizSpectrum,
    SwitchVizImage,
    ProtocolRaw,
    ProtocolModbus,
    ProtocolCustom,
}

const MAX_PALETTE_RESULTS: usize = 14;

/// 面板全部条目：(动作, 名称, 快捷键提示)。
pub(crate) fn palette_entries() -> Vec<(PaletteAction, &'static str, &'static str)> {
    vec![
        (PaletteAction::NewSession, tr("新建会话", "New Session"), ""),
        (PaletteAction::DuplicateSession, tr("复制当前会话", "Duplicate Session"), ""),
        (PaletteAction::RenameSession, tr("重命名当前会话", "Rename Session"), ""),
        (PaletteAction::ToggleConnection, tr("打开/关闭连接", "Open/Close Connection"), "Ctrl+Q"),
        (PaletteAction::ClearLog, tr("清空当前日志", "Clear Log"), ""),
        (PaletteAction::TogglePause, tr("暂停/继续采集", "Pause/Resume Capture"), ""),
        (PaletteAction::OpenSaveLog, tr("保存文本日志", "Save Text Log"), ""),
        (PaletteAction::OpenExportHtml, tr("导出 HTML 日志", "Export HTML Log"), ""),
        (PaletteAction::OpenExportLogCsv, tr("导出日志 CSV", "Export Log CSV"), ""),
        (PaletteAction::UploadLog, tr("上传日志", "Upload Log"), ""),
        (PaletteAction::OpenSettings, tr("打开设置", "Open Settings"), ""),
        (PaletteAction::OpenCommands, tr("编辑快捷命令", "Edit Quick Commands"), ""),
        (PaletteAction::OpenConfigTemplates, tr("配置模板", "Config Templates"), ""),
        (PaletteAction::OpenSendTemplates, tr("发送模板", "Send Templates"), ""),
        (PaletteAction::OpenHistory, tr("发送历史", "Send History"), ""),
        (PaletteAction::OpenAutoReply, tr("自动应答规则", "Auto Reply Rules"), ""),
        (PaletteAction::OpenScript, tr("Lua 脚本", "Lua Script"), ""),
        (PaletteAction::OpenHighlight, tr("高亮关键字规则", "Highlight Rules"), ""),
        (PaletteAction::OpenModbusTable, tr("Modbus 批量轮询", "Modbus Batch Poll"), ""),
        (PaletteAction::OpenModbusSlave, tr("Modbus 从站模拟", "Modbus Slave Sim"), ""),
        (PaletteAction::ToggleAlwaysOnTop, tr("切换窗口置顶", "Toggle Always on Top"), "Alt+T"),
        (PaletteAction::ToggleFullscreen, tr("切换全屏", "Toggle Fullscreen"), "Alt+Q"),
        (PaletteAction::ToggleSendCollapsed, tr("收起/展开发送栏", "Collapse/Expand Send Panel"), "Ctrl+T"),
        (PaletteAction::SwitchVizLog, tr("切换到日志视图", "Switch to Log View"), ""),
        (PaletteAction::SwitchVizCurve, tr("切换到曲线绘图器", "Switch to Curve Plotter"), ""),
        (PaletteAction::SwitchVizValues, tr("切换到数值显示", "Switch to Values View"), ""),
        (PaletteAction::SwitchVizSpectrum, tr("切换到频谱图", "Switch to Spectrum View"), ""),
        (PaletteAction::SwitchVizImage, tr("切换到图像调试", "Switch to Image Debug"), ""),
        (PaletteAction::ProtocolRaw, tr("协议：原始数据", "Protocol: Raw"), ""),
        (PaletteAction::ProtocolModbus, tr("协议：Modbus RTU", "Protocol: Modbus RTU"), ""),
        (PaletteAction::ProtocolCustom, tr("协议：自定义解析", "Protocol: Custom Parse"), ""),
    ]
}

/// 按名称做不区分大小写的包含筛选，最多保留前 14 条。
pub(crate) fn filter_palette(
    query: &str,
    entries: &[(PaletteAction, &'static str, &'static str)],
) -> Vec<(PaletteAction, &'static str, &'static str)> {
    let needle = query.trim().to_lowercase();
    entries
        .iter()
        .copied()
        .filter(|(_, label, _)| needle.is_empty() || label.to_lowercase().contains(&needle))
        .take(MAX_PALETTE_RESULTS)
        .collect()
}

/// 命令面板条目显示当前生效的快捷键提示。
fn palette_hint(action: PaletteAction, hint: &str, shortcuts: &ShortcutConfig) -> String {
    let shortcut_action = match action {
        PaletteAction::ToggleConnection => Some(ShortcutAction::ToggleConnection),
        PaletteAction::ToggleAlwaysOnTop => Some(ShortcutAction::AlwaysOnTop),
        PaletteAction::ToggleFullscreen => Some(ShortcutAction::Fullscreen),
        PaletteAction::ToggleSendCollapsed => Some(ShortcutAction::ToggleSendPanel),
        _ => None,
    };
    match shortcut_action {
        Some(action) => shortcuts.get(action).display(),
        None => hint.to_string(),
    }
}

/// 渲染命令面板；点击条目或按 Enter 执行第一项。
pub(crate) fn command_palette_ui(
    ui: &mut Ui<'_>,
    query: &mut String,
    shortcuts: &ShortcutConfig,
) -> Option<PaletteAction> {
    if !ui.is_dialog_open("command_palette") {
        return None;
    }
    let entries = palette_entries();
    let matches = filter_palette(query, &entries);
    let mut chosen: Option<PaletteAction> = None;
    let mut submitted = false;
    ui.dialog("command_palette")
        .title(tr("命令面板", "Command Palette"))
        .children(|ui| {
            submitted = ui
                .text_input(query)
                .w_fill()
                .autofocus()
                .placeholder(tr("输入命令名称筛选…", "Type to filter commands…"))
                .submitted();
            if matches.is_empty() {
                ui.text(tr("没有匹配的命令", "No matching commands"))
                    .text_sm()
                    .muted();
            }
            for (action, label, hint) in &matches {
                let hint = palette_hint(*action, hint, shortcuts);
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    if ui.button(*label).small().ghost().w_fill().clicked() {
                        chosen = Some(*action);
                    }
                    ui.text(hint).text_sm().muted().w(96.0);
                });
            }
            ui.text(tr(
                "Enter 执行第一项 / 点击执行，Esc 关闭",
                "Enter runs first match / click to run, Esc closes",
            ))
            .text_sm()
            .muted();
        });
    if chosen.is_none() && submitted {
        chosen = matches.first().map(|(action, _, _)| *action);
    }
    if chosen.is_some() {
        ui.close_dialog("command_palette");
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_palette_matches_and_limits() {
        let entries = [
            (PaletteAction::ClearLog, "Clear Log", ""),
            (PaletteAction::OpenExportHtml, "Export HTML", ""),
            (PaletteAction::UploadLog, "Upload Log", ""),
        ];
        let all = filter_palette("", &entries);
        assert_eq!(all.len(), 3);
        let matched = filter_palette("LOG", &entries);
        assert_eq!(matched.len(), 2);
        assert_eq!(matched[0].0, PaletteAction::ClearLog);
        assert_eq!(matched[1].0, PaletteAction::UploadLog);
        assert!(filter_palette("missing", &entries).is_empty());

        let many: Vec<(PaletteAction, &'static str, &'static str)> =
            (0..20).map(|_| (PaletteAction::ClearLog, "Log", "")).collect();
        assert_eq!(filter_palette("", &many).len(), MAX_PALETTE_RESULTS);
    }
}
