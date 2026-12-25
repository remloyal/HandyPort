use cpui::Ui;

use crate::i18n::tr;
use crate::script::SCRIPT_EXAMPLE;
use crate::session::Session;

pub(crate) fn script_dialog_ui(ui: &mut Ui<'_>, session: &mut Session) {
    let theme = ui.theme();
    let mut apply = false;
    ui.dialog("script").title(tr("Lua 脚本", "Lua Script")).children(|ui| {
        ui.text(tr(
            "启用后，每次收到数据执行 _after_receive(data)，每次发送前执行 _before_send(data)。",
            "When enabled, runs _after_receive(data) on each receive and _before_send(data) before each send.",
        ))
        .text_sm()
        .muted();
        ui.text(tr(
            "钩子返回字符串会替换数据，返回 nil 保持原样；_after_receive 中可调用 log(text) 写日志、send(data) 发送数据。",
            "Returning a string from a hook replaces the data; nil keeps it unchanged. In _after_receive, call log(text) to write a log entry and send(data) to send data.",
        ))
        .text_sm()
        .muted();
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            ui.checkbox(&mut session.script_enabled, tr("启用脚本", "Enable Script"));
            if ui.button(tr("插入示例", "Insert Example")).small().clicked() {
                session.script_source = SCRIPT_EXAMPLE.to_string();
                apply = true;
            }
            ui.spacer();
            if ui.button(tr("应用脚本", "Apply Script")).small().clicked() {
                apply = true;
            }
            if ui.button(tr("关闭", "Close")).small().clicked() {
                ui.close_dialog("script");
            }
        });
        if ui
            .textarea(&mut session.script_source)
            .mono()
            .w_fill()
            .multiline(10)
            .placeholder(tr("-- 在这里编写 Lua 脚本", "-- Write your Lua script here"))
            .changed()
        {
            apply = true;
        }
        if let Some(err) = &session.script_error {
            ui.text(err).text_sm().text_color(theme.danger);
        }
        if session.script_enabled && session.script_engine.is_none() && session.script_error.is_none()
        {
            ui.text(tr(
                "尚未编写脚本，启用后不会产生效果",
                "No script written yet; enabling will have no effect",
            ))
            .text_sm()
            .muted();
        }
    });
    if apply {
        session.apply_script();
    }
}
