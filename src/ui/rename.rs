use cpui::Ui;

use crate::session::Session;

pub(crate) fn rename_session_dialog_ui(
    ui: &mut Ui<'_>,
    sessions: &mut [Session],
    target: &mut Option<usize>,
    text: &mut String,
) {
    if !ui.is_dialog_open("rename_session") {
        // 弹窗被右上角 X 关闭时清理待重命名目标
        *target = None;
        return;
    }
    let mut save = false;
    let mut cancel = false;
    ui.dialog("rename_session")
        .title("重命名会话")
        .children(|ui| {
            ui.text("输入新的会话名称，留空则保持原名").text_sm().muted();
            if ui.text_input(text).w_fill().autofocus().submitted() {
                save = true;
            }
            ui.row().w_fill().gap(8.0).justify_end().children(|ui| {
                if ui.button("取消").small().clicked() {
                    cancel = true;
                }
                if ui.button("保存").small().primary().clicked() {
                    save = true;
                }
            });
        });
    if save || cancel {
        if save {
            let name = text.trim().to_string();
            if !name.is_empty() {
                if let Some(id) = *target {
                    if let Some(session) = sessions.iter_mut().find(|s| s.id == id) {
                        session.title = name;
                        session.custom_title = true;
                    }
                }
            }
        }
        *target = None;
        ui.close_dialog("rename_session");
    }
}
