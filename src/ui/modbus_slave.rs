use cpui::Ui;

use crate::session::Session;

pub(crate) fn modbus_slave_dialog_ui(ui: &mut Ui<'_>, session: &mut Session) {
    let theme = ui.theme();
    ui.dialog("modbus_slave")
        .title("Modbus 从站模拟")
        .children(|ui| {
            ui.text("启用后自动解析收到的 Modbus RTU 请求，并按下方线圈/寄存器数据回复匹配从机地址的请求。")
                .text_sm()
                .muted();
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if ui
                    .checkbox(&mut session.modbus_slave, "启用从站模拟")
                    .changed()
                {
                    if session.modbus_slave {
                        session.modbus_poll = false;
                        session.reset_modbus_poll();
                    }
                    session.reset_modbus_slave();
                }
                ui.text("从机地址").text_sm().muted();
                ui.number_input(&mut session.modbus_slave_addr, 1..=247)
                    .w(70)
                    .no_steppers()
                    .tooltip("1..=247，仅响应地址匹配的请求");
            });
            ui.text("线圈（01/02/05/0F，逗号分隔 1/0）").text_sm().muted();
            ui.text_input(&mut session.modbus_slave_coils_text)
                .w_fill()
                .mono()
                .placeholder("如 1,0,1,1；留空重置为 256 个 OFF");
            ui.text("寄存器（03/04/06/10，逗号/空格分隔，支持 0x）")
                .text_sm()
                .muted();
            ui.text_input(&mut session.modbus_slave_regs_text)
                .w_fill()
                .mono()
                .placeholder("如 0x1234, 5, 100；留空重置为 256 个 0");
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if ui.button("应用数据").small().clicked() {
                    session.apply_modbus_slave_data();
                }
                ui.text(format!(
                    "线圈 {} 点 / 寄存器 {} 个",
                    session.modbus_slave_store.coils.len(),
                    session.modbus_slave_store.registers.len()
                ))
                .text_sm()
                .muted();
                ui.spacer();
                if ui.button("关闭").small().clicked() {
                    ui.close_dialog("modbus_slave");
                }
            });
            if let Some(err) = &session.modbus_slave_error {
                ui.text(err).text_sm().text_color(theme.danger);
            }
        });
}
