use cpui::Ui;

use crate::session::Session;
use crate::storage::SendHistory;

pub(crate) fn history_dialog_ui(
    ui: &mut Ui<'_>,
    history: &mut SendHistory,
    session: &mut Session,
    search: &mut String,
) {
    ui.dialog("history").title("发送历史").children(|ui| {
        ui.text("所有会话共享并保存在本地；点击“使用”把内容填入当前发送框。")
            .text_sm()
            .muted();
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            ui.text("搜索").text_sm().muted();
            ui.text_input(search)
                .w_fill()
                .placeholder("按内容过滤")
                .clearable();
            if ui.button("清空全部").small().danger().clicked() {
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
            ui.text("暂无匹配记录").text_sm().muted();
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
                if ui.button("使用").small().clicked() {
                    use_text = Some(text.clone());
                }
                if ui.button("删除").small().clicked() {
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
            if ui.button("关闭").small().clicked() {
                ui.close_dialog("history");
            }
        });
    });
}
