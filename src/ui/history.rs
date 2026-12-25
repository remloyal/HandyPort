use cpui::Ui;

use crate::i18n::tr;
use crate::session::Session;
use crate::storage::SendHistory;

pub(crate) fn history_dialog_ui(
    ui: &mut Ui<'_>,
    history: &mut SendHistory,
    session: &mut Session,
    search: &mut String,
) {
    ui.dialog("history").title(tr("发送历史", "Send History")).children(|ui| {
        ui.text(tr(
            "所有会话共享并保存在本地；点击“使用”把内容填入当前发送框。",
            "Shared across sessions and saved locally; click “Use” to fill the current send box.",
        ))
        .text_sm()
        .muted();
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            ui.text(tr("搜索", "Search")).text_sm().muted();
            ui.text_input(search)
                .w_fill()
                .placeholder(tr("按内容过滤", "Filter by content"))
                .clearable();
            if ui.button(tr("清空全部", "Clear All")).small().danger().clicked() {
                history.clear();
            }
        });
        let needle = search.trim().to_lowercase();
        let indices: Vec<usize> = history
            .entries()
            .iter()
            .enumerate()
            .filter(|(_, item)| needle.is_empty() || item.to_lowercase().contains(&needle))
            .map(|(index, _)| index)
            .collect();
        if indices.is_empty() {
            ui.text(tr("暂无匹配记录", "No matching entries")).text_sm().muted();
        }
        let mut remove: Option<usize> = None;
        let mut use_text: Option<String> = None;
        for index in indices {
            let text = history.entries()[index].clone();
            ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                let mut label = text.replace(['\r', '\n'], " ");
                if label.chars().count() > 60 {
                    label = label.chars().take(57).collect::<String>() + "…";
                }
                ui.text(label).mono().text_sm().w_fill().truncate();
                if ui.button(tr("使用", "Use")).small().clicked() {
                    use_text = Some(text.clone());
                }
                if ui.button(tr("删除", "Delete")).small().clicked() {
                    remove = Some(index);
                }
            });
        }
        if let Some(index) = remove {
            history.remove(index);
        }
        if let Some(text) = use_text {
            session.send_text = text;
            session.history_index = 0;
            ui.close_dialog("history");
        }
        ui.row().w_fill().justify_end().children(|ui| {
            if ui.button(tr("关闭", "Close")).small().clicked() {
                ui.close_dialog("history");
            }
        });
    });
}
