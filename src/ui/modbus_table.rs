use cpui::Ui;

use crate::i18n::tr;
use crate::session::Session;

pub(crate) fn modbus_table_dialog_ui(ui: &mut Ui<'_>, session: &mut Session) {
    let theme = ui.theme();
    ui.dialog("modbus_table")
        .title(tr("Modbus 批量轮询", "Modbus Batch Poll"))
        .children(|ui| {
            if ui
                .checkbox(
                    &mut session.modbus_table_poll,
                    tr("启用批量轮询", "Enable batch polling"),
                )
                .tooltip(tr(
                    "按顺序轮询下方每条读请求，结果显示在列表中",
                    "Poll each read request below in order and show results in the list",
                ))
                .changed()
            {
                if session.modbus_table_poll {
                    session.modbus_poll = false;
                    session.reset_modbus_poll();
                    session.modbus_slave = false;
                    session.reset_modbus_slave();
                }
                session.modbus_table_next = None;
                session.modbus_table_index = 0;
                session.modbus_table_pending = None;
            }
            ui.row().w_fill().gap(8.0).items_center().flex_wrap().children(|ui| {
                ui.text(tr("轮询间隔", "Poll Interval")).text_sm().muted();
                if ui
                    .number_input(&mut session.modbus_table_ms, 50..=600_000)
                    .step(50)
                    .w(86)
                    .tooltip(tr(
                        "整张表的轮询周期（毫秒）",
                        "Polling cycle for the whole table (ms)",
                    ))
                    .changed()
                {
                    session.modbus_table_next = None;
                }
                ui.text("ms").text_sm().muted();
            });
            ui.text(tr(
                "每行一条：从机 功能码 起始 数量（如 1 3 0 10），功能码支持 01/02/03/04",
                "One per line: slave function start quantity (e.g. 1 3 0 10); functions 01/02/03/04",
            ))
            .text_sm()
            .muted();
            ui.textarea(&mut session.modbus_table_text)
                .mono()
                .w_fill()
                .multiline(6)
                .placeholder(tr("1 3 0 10\n2 1 0 8", "1 3 0 10\n2 1 0 8"));
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if ui.button(tr("应用", "Apply")).small().clicked() {
                    session.apply_modbus_table();
                }
                if ui.button(tr("清空结果", "Clear Results")).small().clicked() {
                    for values in &mut session.modbus_table_values {
                        values.clear();
                    }
                    for status in &mut session.modbus_table_status {
                        status.clear();
                    }
                }
                ui.spacer();
                if ui.button(tr("关闭", "Close")).small().clicked() {
                    ui.close_dialog("modbus_table");
                }
            });
            if let Some(err) = &session.modbus_table_error {
                ui.text(err).text_sm().text_color(theme.danger);
            }
            for index in 0..session.modbus_table_entries.len() {
                let label = {
                    let entry = &session.modbus_table_entries[index];
                    format!(
                        "{} {} · FC{:02} · 0x{:04X} × {}",
                        tr("从站", "Slave"),
                        entry.addr,
                        entry.fc,
                        entry.start,
                        entry.quantity
                    )
                };
                ui.text(label).text_sm().mono().muted();
                let status = session.modbus_table_status.get(index);
                if let Some(status) = status.filter(|s| !s.is_empty()) {
                    ui.text(status).text_sm().text_color(theme.danger);
                } else if let Some(values) = session
                    .modbus_table_values
                    .get(index)
                    .filter(|v| !v.is_empty())
                {
                    let mut text = values.join(" ");
                    if text.chars().count() > 200 {
                        text = text.chars().take(197).collect::<String>() + "…";
                    }
                    ui.text(text).mono().text_sm().w_fill();
                } else {
                    ui.text(tr("暂无数据", "No data")).text_sm().muted();
                }
            }
        });
}
