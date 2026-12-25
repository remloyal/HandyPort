use std::path::{Path, PathBuf};
use std::time::SystemTime;

use cpui::{FileDialog, Ui};

use crate::i18n::tr;
use crate::session::{EntryKind, Session};
use crate::text_utils::parse_log_time;

struct SavedLog {
    path: PathBuf,
    name: String,
    size: u64,
    modified: String,
    modified_at: SystemTime,
}

fn list_saved_logs(dir: &Path) -> Vec<SavedLog> {
    let mut files = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return files;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let modified_at = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let modified = chrono::DateTime::<chrono::Local>::from(modified_at)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
        files.push(SavedLog {
            name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path,
            size: meta.len(),
            modified,
            modified_at,
        });
    }
    files.sort_by(|a, b| b.modified_at.cmp(&a.modified_at));
    files.truncate(100);
    files
}

fn format_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

pub(crate) fn log_history_dialog_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    pending_range_text: &mut Option<(usize, Option<i64>, Option<i64>)>,
    pending_range_csv: &mut Option<(usize, Option<i64>, Option<i64>)>,
    range_start: &mut String,
    range_end: &mut String,
    refresh: &mut bool,
) {
    if !ui.is_dialog_open("log_history") {
        return;
    }
    let dir = crate::storage::data_dir().join("logs");
    let mut files = list_saved_logs(&dir);
    ui.dialog("log_history")
        .title(tr("日志历史", "Log History"))
        .children(|ui| {
            // 自动保存的日志文件列表
            ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                ui.text(dir.display().to_string())
                    .text_sm()
                    .muted()
                    .w_fill()
                    .truncate();
                if ui
                    .button(tr("打开日志目录", "Open Log Folder"))
                    .small()
                    .clicked()
                {
                    let _ = std::fs::create_dir_all(&dir);
                    #[cfg(windows)]
                    {
                        let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                    }
                }
                if ui.button(tr("刷新", "Refresh")).small().clicked() {
                    files = list_saved_logs(&dir);
                }
            });
            if files.is_empty() {
                ui.text(tr("暂无自动保存日志", "No auto-saved logs yet"))
                    .text_sm()
                    .muted();
            }
            let mut import_path: Option<PathBuf> = None;
            let mut remove_path: Option<PathBuf> = None;
            for file in &files {
                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                    ui.text(&file.name)
                        .text_sm()
                        .w_fill()
                        .truncate();
                    ui.text(format_size(file.size)).text_sm().mono().muted();
                    ui.text(&file.modified).text_sm().mono().muted();
                    if ui.button(tr("导入", "Import")).small().clicked() {
                        import_path = Some(file.path.clone());
                    }
                    if ui.button(tr("删除", "Delete")).small().clicked() {
                        remove_path = Some(file.path.clone());
                    }
                });
            }
            if let Some(path) = import_path {
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        let text = String::from_utf8_lossy(&bytes);
                        let (total, rx) = session.import_log_text(&text);
                        session.push_note(
                            format!(
                                "{} {}: {total} {} (RX {rx}, {})",
                                tr("已导入日志", "Imported log"),
                                path.display(),
                                tr("条", "entries"),
                                tr("已重新解析", "re-parsed")
                            ),
                            EntryKind::Note,
                        );
                        session.toast = Some(format!(
                            "{} {total} {}",
                            tr("已导入", "Imported"),
                            tr("条日志", "log entries")
                        ));
                        ui.close_dialog("log_history");
                    }
                    Err(e) => {
                        session.toast = Some(format!(
                            "{}: {e}",
                            tr("读取日志文件失败", "Failed to read log file")
                        ));
                    }
                }
            }
            if let Some(path) = remove_path {
                match std::fs::remove_file(&path) {
                    Ok(()) => *refresh = true,
                    Err(e) => {
                        session.toast = Some(format!(
                            "{}: {e}",
                            tr("删除日志失败", "Failed to delete log")
                        ));
                    }
                }
            }

            // 按时间段导出当前会话日志
            ui.separator();
            ui.text(tr(
                "按时间段导出当前日志",
                "Export Current Log by Time Range",
            ))
            .font_semibold();
            ui.text(tr(
                "时间格式 YYYY-MM-DD HH:MM:SS / YYYY-MM-DD / HH:MM:SS（留空表示不限）",
                "Time format YYYY-MM-DD HH:MM:SS / YYYY-MM-DD / HH:MM:SS (empty = unlimited)",
            ))
            .text_sm()
            .muted();
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.text(tr("开始", "Start")).text_sm().muted();
                ui.text_input(range_start)
                    .mono()
                    .w_fill()
                    .placeholder("YYYY-MM-DD HH:MM:SS");
                ui.text(tr("结束", "End")).text_sm().muted();
                ui.text_input(range_end)
                    .mono()
                    .w_fill()
                    .placeholder("YYYY-MM-DD HH:MM:SS");
            });
            ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                if ui.button(tr("导出文本", "Export Text")).small().clicked() {
                    match (parse_log_time(range_start), parse_log_time(range_end)) {
                        (Ok(start), Ok(end)) => {
                            *pending_range_text = Some((session.id, start, end));
                            ui.show_file_dialog(
                                "export_range_text",
                                FileDialog::save_file()
                                    .filter(tr("文本日志", "Text logs"), &["txt", "log"])
                                    .file_name("serial_log_range.txt"),
                            );
                        }
                        (Err(e), _) | (_, Err(e)) => session.toast = Some(e),
                    }
                }
                if ui.button(tr("导出 CSV", "Export CSV")).small().clicked() {
                    match (parse_log_time(range_start), parse_log_time(range_end)) {
                        (Ok(start), Ok(end)) => {
                            *pending_range_csv = Some((session.id, start, end));
                            ui.show_file_dialog(
                                "export_range_csv",
                                FileDialog::save_file()
                                    .filter(tr("CSV 文件", "CSV files"), &["csv"])
                                    .file_name("serial_log_range.csv"),
                            );
                        }
                        (Err(e), _) | (_, Err(e)) => session.toast = Some(e),
                    }
                }
                ui.spacer();
                if ui.button(tr("关闭", "Close")).small().clicked() {
                    ui.close_dialog("log_history");
                }
            });
        });
}
