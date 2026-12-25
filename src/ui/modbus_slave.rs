use cpui::Ui;

use crate::i18n::tr;
use crate::session::Session;

pub(crate) fn modbus_slave_dialog_ui(ui: &mut Ui<'_>, session: &mut Session) {
    let theme = ui.theme();
    ui.dialog("modbus_slave")
        .title(tr("Modbus 从站模拟", "Modbus Slave Simulator"))
        .children(|ui| {
            ui.text(tr(
                "启用后自动解析收到的 Modbus RTU 请求，并按下方线圈/寄存器数据回复匹配从机地址的请求。",
                "When enabled, parses incoming Modbus RTU requests and replies to matching slave addresses using the coil/register data below.",
            ))
            .text_sm()
            .muted();
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if ui
                    .checkbox(&mut session.modbus_slave, tr("启用从站模拟", "Enable Slave Sim"))
                    .changed()
                {
                    if session.modbus_slave {
                        session.modbus_poll = false;
                        session.reset_modbus_poll();
                        session.modbus_table_poll = false;
                        session.modbus_table_next = None;
                        session.modbus_table_pending = None;
                        session.modbus_table_index = 0;
                    }
                    session.reset_modbus_slave();
                }
                ui.text(tr("从机地址", "Slave Address")).text_sm().muted();
                ui.number_input(&mut session.modbus_slave_addr, 1..=247)
                    .w(70)
                    .no_steppers()
                    .tooltip(tr(
                        "1..=247，仅响应地址匹配的请求",
                        "1..=247; only requests with a matching address are answered",
                    ));
            });
            ui.text(tr(
                "线圈（01/02/05/0F，逗号分隔 1/0）",
                "Coils (01/02/05/0F, comma-separated 1/0)",
            ))
            .text_sm()
            .muted();
            ui.text_input(&mut session.modbus_slave_coils_text)
                .w_fill()
                .mono()
                .placeholder(tr(
                    "如 1,0,1,1；留空重置为 256 个 OFF",
                    "e.g. 1,0,1,1; empty resets to 256 OFF",
                ));
            ui.text(tr(
                "寄存器（03/04/06/10，逗号/空格分隔，支持 0x）",
                "Registers (03/04/06/10, comma/space-separated, 0x supported)",
            ))
            .text_sm()
            .muted();
            ui.text_input(&mut session.modbus_slave_regs_text)
                .w_fill()
                .mono()
                .placeholder(tr(
                    "如 0x1234, 5, 100；留空重置为 256 个 0",
                    "e.g. 0x1234, 5, 100; empty resets to 256 zeros",
                ));
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if ui.button(tr("应用数据", "Apply Data")).small().clicked() {
                    session.apply_modbus_slave_data();
                }
                ui.text(format!(
                    "{} {} / {} {}",
                    tr("线圈", "Coils"),
                    session.modbus_slave_store.coils.len(),
                    tr("寄存器", "Registers"),
                    session.modbus_slave_store.registers.len()
                ))
                .text_sm()
                .muted();
                ui.spacer();
                if ui.button(tr("关闭", "Close")).small().clicked() {
                    ui.close_dialog("modbus_slave");
                }
            });
            if let Some(err) = &session.modbus_slave_error {
                ui.text(err).text_sm().text_color(theme.danger);
            }
        });
}
