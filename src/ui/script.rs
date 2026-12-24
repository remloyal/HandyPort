use cpui::Ui;

use crate::script::SCRIPT_EXAMPLE;
use crate::session::Session;

pub(crate) fn script_dialog_ui(ui: &mut Ui<'_>, session: &mut Session) {
    let theme = ui.theme();
    let mut apply = false;
    ui.dialog("script").title("Lua 脚本").children(|ui| {
        ui.text("启用后，每次收到数据执行 _after_receive(data)，每次发送前执行 _before_send(data)。")
            .text_sm()
            .muted();
        ui.text("钩子返回字符串会替换数据，返回 nil 保持原样；_after_receive 中可调用 log(text) 写日志、send(data) 发送数据。")
            .text_sm()
            .muted();
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            ui.checkbox(&mut session.script_enabled, "启用脚本");
            if ui.button("插入示例").small().clicked() {
                session.script_source = SCRIPT_EXAMPLE.to_string();
                apply = true;
            }
            ui.spacer();
            if ui.button("应用脚本").small().clicked() {
                apply = true;
            }
            if ui.button("关闭").small().clicked() {
                ui.close_dialog("script");
            }
        });
        if ui
            .textarea(&mut session.script_source)
            .mono()
            .w_fill()
            .multiline(10)
            .placeholder("-- 在这里编写 Lua 脚本")
            .changed()
        {
            apply = true;
        }
        if let Some(err) = &session.script_error {
            ui.text(err).text_sm().text_color(theme.danger);
        }
        if session.script_enabled && session.script_engine.is_none() && session.script_error.is_none()
        {
            ui.text("尚未编写脚本，启用后不会产生效果").text_sm().muted();
        }
    });
    if apply {
        session.apply_script();
    }
}
