use cpui::Ui;

use crate::i18n::tr;
use crate::session::{Kind, Protocol, Session};
use crate::storage::{ConfigTemplate, save_config_templates};

fn template_summary(template: &ConfigTemplate) -> String {
    let protocol = match template.state.protocol {
        Protocol::Raw => tr("原始数据", "Raw"),
        Protocol::ModbusRtu => "Modbus RTU",
        Protocol::Custom => tr("自定义解析", "Custom Parse"),
    };
    let kind = match template.state.kind {
        Kind::Com => tr("串口", "COM"),
        Kind::Net => tr("网络", "Network"),
        Kind::Hid => "HID",
    };
    format!("{protocol} · {kind}")
}

pub(crate) fn config_templates_dialog_ui(
    ui: &mut Ui<'_>,
    session: &mut Session,
    templates: &mut Vec<ConfigTemplate>,
    name: &mut String,
) {
    if !ui.is_dialog_open("config_templates") {
        return;
    }
    let mut persist = false;
    let mut apply_idx: Option<usize> = None;
    let mut remove_idx: Option<usize> = None;
    ui.dialog("config_templates")
        .title(tr("配置模板", "Config Templates"))
        .children(|ui| {
            ui.text(tr(
                "保存当前会话的连接、显示、自定义解析、Modbus 与可视化等设置；应用模板时保留当前会话标题。",
                "Save the current session's connection, display, custom parser, Modbus and visualization settings; applying a template keeps the current session title.",
            ))
            .text_sm()
            .muted();
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.text_input(name)
                    .w_fill()
                    .placeholder(tr("模板名称", "Template name"));
                if ui.button(tr("保存当前", "Save Current")).small().clicked() {
                    let trimmed = name.trim();
                    let template_name = if trimmed.is_empty() {
                        tr("未命名", "Untitled").to_string()
                    } else {
                        trimmed.to_string()
                    };
                    let state = session.to_state();
                    if let Some(existing) = templates.iter_mut().find(|t| t.name == template_name) {
                        existing.state = state;
                    } else {
                        templates.push(ConfigTemplate {
                            name: template_name,
                            state,
                        });
                    }
                    name.clear();
                    persist = true;
                    session.toast = Some(tr("模板已保存", "Template saved").to_string());
                }
            });
            ui.separator();
            if templates.is_empty() {
                ui.text(tr("暂无模板", "No templates yet")).text_sm().muted();
            }
            let summaries: Vec<String> = templates.iter().map(template_summary).collect();
            for index in 0..templates.len() {
                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                    ui.text(&templates[index].name)
                        .text_sm()
                        .w_fill()
                        .truncate();
                    ui.text(&summaries[index]).text_sm().muted();
                    if ui.button(tr("应用", "Apply")).small().clicked() {
                        apply_idx = Some(index);
                    }
                    if ui.button(tr("删除", "Delete")).small().clicked() {
                        remove_idx = Some(index);
                    }
                });
            }
            ui.row().w_fill().justify_end().children(|ui| {
                if ui.button(tr("关闭", "Close")).small().clicked() {
                    ui.close_dialog("config_templates");
                }
            });
        });
    if let Some(index) = apply_idx {
        if let Some(template) = templates.get(index) {
            let template_name = template.name.clone();
            session.apply_template(&template.state);
            session.toast = Some(format!(
                "{} {template_name}",
                tr("已应用模板", "Applied template")
            ));
            ui.close_dialog("config_templates");
        }
    }
    if let Some(index) = remove_idx {
        if index < templates.len() {
            templates.remove(index);
            persist = true;
        }
    }
    if persist {
        let _ = save_config_templates(templates);
    }
}
